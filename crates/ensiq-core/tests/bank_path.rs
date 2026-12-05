//! Bank path remapping and cross-volume copy (synthetic bank layout).

use ensiq_core::{
    build_cross_volume_path_remap, copy_disk_entries, copy_entry, format_asr_image, inspect_bank_paths,
    apply_slot_replacements, move_disk_entries, place_root_slot5, remap_bank_paths, reorder_entry,
    reset_banks_in_folder,
    retarget_bank_labels, retarget_banks_from_label, retarget_banks_under, sort_directory_by_name, CopyError, CopyOpts, DirId,
    EnsoniqName,
    FileType, Force, PathRemap, RemapReport, Volume, BLOCK_SIZE,
};
use std::fs::File;
use std::io::Write;
use std::path::Path;

const PATH_RECORD_MAGIC: &[u8; 4] = b"IPTH";
/// Documented synthetic table offset inside bank *payload* (first 512-byte data block).
const PATH_TABLE_OFF: usize = 0x40;
const PATH_RECORD_STRIDE: usize = 32;

fn write_path_record(buf: &mut [u8], off: usize, device: u8, volume: &str, path: &[u8]) {
    buf[off..off + 4].copy_from_slice(PATH_RECORD_MAGIC);
    buf[off + 4] = device;
    let vb = volume.as_bytes();
    let n = vb.len().min(12);
    buf[off + 5..off + 5 + n].copy_from_slice(&vb[..n]);
    for b in &mut buf[off + 5 + n..off + 17] {
        *b = b' ';
    }
    let depth = path.len().min(8) as u8;
    buf[off + 17] = depth;
    for (i, &slot) in path.iter().enumerate().take(8) {
        buf[off + 18 + i] = slot;
    }
    for b in &mut buf[off + 18 + path.len().min(8)..off + 26] {
        *b = 0xFF;
    }
}

fn build_bank_payload(device: u8, volume: &str, paths: &[&[u8]]) -> Vec<u8> {
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    for (i, p) in paths.iter().enumerate() {
        write_path_record(&mut payload, PATH_TABLE_OFF + i * PATH_RECORD_STRIDE, device, volume, p);
    }
    payload
}

fn write_bank_efe(path: &Path, name: &str, payload: &[u8]) {
    let blocks = payload.len().div_ceil(BLOCK_SIZE as usize);
    let mut out = File::create(path).expect("create bank efe");
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {} ", name);
    let lb = label.as_bytes();
    let n = lb.len().min(0x2D);
    header[2..2 + n].copy_from_slice(&lb[..n]);
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).expect("header");
    let mut padded = payload.to_vec();
    padded.resize(blocks * BLOCK_SIZE as usize, 0);
    out.write_all(&padded).expect("payload");
}

fn read_path_record(payload: &[u8], index: usize) -> (u8, String, Vec<u8>) {
    let off = PATH_TABLE_OFF + index * PATH_RECORD_STRIDE;
    let device = payload[off + 4];
    let vol = String::from_utf8_lossy(&payload[off + 5..off + 17])
        .trim_end()
        .to_string();
    let depth = payload[off + 17] as usize;
    let path: Vec<u8> = payload[off + 18..off + 18 + depth.min(8)].to_vec();
    (device, vol, path)
}

#[test]
fn test_remap_bank_paths_updates_device_volume_and_slot_path() {
    let device = 4u8;
    let volume = "SRCVOL";
    let mut bank = build_bank_payload(device, volume, &[&[1, 2], &[1, 5]]);

    let mut dst_label = [b' '; 12];
    let dl = b"DSTVOL";
    dst_label[..dl.len()].copy_from_slice(dl);

    let mut map = PathRemap::new(6, dst_label);
    map.insert_path(vec![1, 2], vec![2, 3]);
    map.insert_path(vec![1, 5], vec![2, 7]);

    let report = remap_bank_paths(&mut bank, &map).expect("remap");
    assert_eq!(report, RemapReport { patched: 2, unmatched: 0 });

    let (d0, v0, p0) = read_path_record(&bank, 0);
    assert_eq!(d0, 6);
    assert_eq!(v0, "DSTVOL");
    assert_eq!(p0, vec![2, 3]);

    let (d1, v1, p1) = read_path_record(&bank, 1);
    assert_eq!(d1, 6);
    assert_eq!(v1, "DSTVOL");
    assert_eq!(p1, vec![2, 7]);
}

#[test]
fn test_remap_bank_paths_counts_unmatched() {
    let mut bank = build_bank_payload(2, "OLD", &[&[3, 1]]);
    let mut label = [b' '; 12];
    label[..3].copy_from_slice(b"NEW");
    let map = PathRemap::new(1, label);

    let report = remap_bank_paths(&mut bank, &map).expect("remap");
    assert_eq!(report.patched, 0);
    assert_eq!(report.unmatched, 1);
}

#[test]
fn test_copy_entry_bank_with_rewrite_remaps_paths() {
    let td = tempfile::tempdir().expect("tempdir");

    let src_path = td.path().join("src.img");
    format_asr_image(&src_path, 256 * 1024, &EnsoniqName::new("SRCVOL"), Force::NO).expect("fmt src");
    let mut src = Volume::open_rw(&src_path).expect("open src");
    src.set_volume_identity(4, &EnsoniqName::new("SRCVOL"))
        .expect("id");

    let lib = src.create_dir(DirId::ROOT, &EnsoniqName::new("LIB")).expect("libdir");
    let root_list = src.read_dir(DirId::ROOT).expect("root");
    let lib_root_slot = root_list
        .entries
        .iter()
        .find(|e| e.name.as_str() == "LIB")
        .expect("LIB entry")
        .index;
    let tone_efe = td.path().join("TONE.efe");
    write_bank_efe(&tone_efe, "TONE", &vec![0u8; BLOCK_SIZE as usize]); // instrument stub
    let mut tone_header = File::open(&tone_efe).expect("open");
    let mut hdr = [0u8; BLOCK_SIZE as usize];
    std::io::Read::read_exact(&mut tone_header, &mut hdr).expect("hdr");
    hdr[0x32] = FileType::Instrument.as_u8();
    let mut f = File::create(&tone_efe).expect("recreate");
    f.write_all(&hdr).expect("hdr write");
    f.write_all(&[0u8; BLOCK_SIZE as usize]).expect("body");

    let tone_slot = src
        .put_efe(lib, &EnsoniqName::new("TONE"), &tone_efe)
        .expect("put tone");

    let bank_payload =
        build_bank_payload(4, "SRCVOL", &[&[lib_root_slot, tone_slot]]);
    let bank_efe = td.path().join("SESSION.efe");
    write_bank_efe(&bank_efe, "SESSION", &bank_payload);
    let bank_slot = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("SESSION"), &bank_efe)
        .expect("put bank");

    let dst_path = td.path().join("dst.img");
    format_asr_image(&dst_path, 256 * 1024, &EnsoniqName::new("DSTVOL"), Force::NO).expect("fmt dst");
    let mut dst = Volume::open_rw(&dst_path).expect("open dst");
    dst.set_volume_identity(6, &EnsoniqName::new("DSTVOL"))
        .expect("id");

    let dst_lib = dst
        .create_dir(DirId::ROOT, &EnsoniqName::new("LIB"))
        .expect("dst lib");
    let dst_root = dst.read_dir(DirId::ROOT).expect("dst root");
    let dst_lib_root_slot = dst_root
        .entries
        .iter()
        .find(|e| e.name.as_str() == "LIB")
        .expect("dst LIB")
        .index;

    copy_entry(
        &src,
        lib,
        tone_slot,
        &mut dst,
        dst_lib,
        &EnsoniqName::new("TONE"),
        CopyOpts::default(),
    )
    .expect("copy instrument");

    let dst_tone_listing = dst.read_dir(dst_lib).expect("dst lib");
    let dst_tone_slot = dst_tone_listing.entries[0].index;

    let mut dst_label = [b' '; 12];
    let dl = b"DSTVOL";
    dst_label[..dl.len()].copy_from_slice(dl);
    let mut map = PathRemap::new(6, dst_label);
    map.insert_path(
        vec![lib_root_slot, tone_slot],
        vec![dst_lib_root_slot, dst_tone_slot],
    );

    let new_slot = copy_entry(
        &src,
        DirId::ROOT,
        bank_slot,
        &mut dst,
        DirId::ROOT,
        &EnsoniqName::new("SESSION"),
        CopyOpts {
            rewrite_banks: true,
            path_remap: Some(map),
        },
    )
    .expect("copy bank with rewrite");

    assert!(new_slot > 0);

    let out = td.path().join("extracted_bank.efe");
    dst.extract_efe(DirId::ROOT, new_slot, &out).expect("extract");
    let data = std::fs::read(&out).expect("read");
    let payload = &data[BLOCK_SIZE as usize..];
    let (dev, vol, path) = read_path_record(payload, 0);
    assert_eq!(dev, 6);
    assert_eq!(vol, "DSTVOL");
    assert_eq!(path, vec![dst_lib_root_slot, dst_tone_slot]);
}

#[test]
fn test_copy_entry_without_rewrite_preserves_source_paths() {
    let td = tempfile::tempdir().expect("tempdir");
    let src_path = td.path().join("src2.img");
    format_asr_image(&src_path, 128 * 1024, &EnsoniqName::new("SRC2"), Force::NO).expect("fmt");
    let mut src = Volume::open_rw(&src_path).expect("open");
    src.set_volume_identity(3, &EnsoniqName::new("SRC2"))
        .expect("id");

    let bank_payload = build_bank_payload(3, "SRC2", &[&[5, 1]]);
    let bank_efe = td.path().join("B.efe");
    write_bank_efe(&bank_efe, "B", &bank_payload);
    let slot = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("B"), &bank_efe)
        .expect("put");

    let dst_path = td.path().join("dst2.img");
    format_asr_image(&dst_path, 128 * 1024, &EnsoniqName::new("D2"), Force::NO).expect("fmt dst");
    let mut dst = Volume::open_rw(&dst_path).expect("open");

    copy_entry(
        &src,
        DirId::ROOT,
        slot,
        &mut dst,
        DirId::ROOT,
        &EnsoniqName::new("B"),
        CopyOpts::default(),
    )
    .expect("copy");

    let out = td.path().join("out.efe");
    let listing = dst.read_dir(DirId::ROOT).expect("list");
    dst.extract_efe(DirId::ROOT, listing.entries[0].index, &out)
        .expect("extract");
    let payload = &std::fs::read(&out).expect("read")[BLOCK_SIZE as usize..];
    let (dev, vol, path) = read_path_record(payload, 0);
    assert_eq!(dev, 3);
    assert_eq!(vol, "SRC2");
    assert_eq!(path, vec![5, 1]);
}

#[test]
fn test_copy_entry_rewrite_without_map_errors() {
    let td = tempfile::tempdir().expect("tempdir");
    let src_path = td.path().join("s.img");
    format_asr_image(&src_path, 128 * 1024, &EnsoniqName::new("S"), Force::NO).expect("fmt");
    let mut src = Volume::open_rw(&src_path).expect("open");
    let bank_payload = build_bank_payload(1, "S", &[&[1]]);
    let bank_efe = td.path().join("x.efe");
    write_bank_efe(&bank_efe, "X", &bank_payload);
    let slot = src.put_efe(DirId::ROOT, &EnsoniqName::new("X"), &bank_efe).expect("put");

    let dst_path = td.path().join("d.img");
    format_asr_image(&dst_path, 128 * 1024, &EnsoniqName::new("D"), Force::NO).expect("fmt");
    let mut dst = Volume::open_rw(&dst_path).expect("open");

    let err = copy_entry(
        &src,
        DirId::ROOT,
        slot,
        &mut dst,
        DirId::ROOT,
        &EnsoniqName::new("X"),
        CopyOpts {
            rewrite_banks: true,
            path_remap: None,
        },
    )
    .expect_err("needs map");
    assert!(matches!(err, CopyError::PathRemapRequired));
}

#[test]
fn test_build_cross_volume_path_remap_rewrites_bank_ipt_record() {
    let td = tempfile::tempdir().expect("tempdir");

    let src_path = td.path().join("src_auto.img");
    format_asr_image(&src_path, 256 * 1024, &EnsoniqName::new("SRCVOL"), Force::NO).expect("fmt src");
    let mut src = Volume::open_rw(&src_path).expect("open src");
    src.set_volume_identity(4, &EnsoniqName::new("SRCVOL"))
        .expect("id");

    let lib = src.create_dir(DirId::ROOT, &EnsoniqName::new("LIB")).expect("libdir");
    let lib_root_slot = src
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .iter()
        .find(|e| e.name.as_str() == "LIB")
        .expect("LIB")
        .index;
    let tone_efe = td.path().join("TONE2.efe");
    write_bank_efe(&tone_efe, "TONE2", &vec![0u8; BLOCK_SIZE as usize]);
    let tone_slot = src
        .put_efe(lib, &EnsoniqName::new("TONE2"), &tone_efe)
        .expect("put tone");

    let bank_payload = build_bank_payload(4, "SRCVOL", &[&[lib_root_slot, tone_slot]]);
    let bank_efe = td.path().join("AUTO.efe");
    write_bank_efe(&bank_efe, "AUTO", &bank_payload);
    let bank_slot = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("AUTO"), &bank_efe)
        .expect("put bank");

    let dst_path = td.path().join("dst_auto.img");
    format_asr_image(&dst_path, 256 * 1024, &EnsoniqName::new("DSTVOL"), Force::NO).expect("fmt dst");
    let mut dst = Volume::open_rw(&dst_path).expect("open dst");
    dst.set_volume_identity(6, &EnsoniqName::new("DSTVOL"))
        .expect("id");
    let dst_lib = dst
        .create_dir(DirId::ROOT, &EnsoniqName::new("LIB"))
        .expect("dst lib");
    let dst_lib_root_slot = dst
        .read_dir(DirId::ROOT)
        .expect("dst root")
        .entries
        .iter()
        .find(|e| e.name.as_str() == "LIB")
        .expect("dst LIB")
        .index;

    copy_entry(
        &src,
        lib,
        tone_slot,
        &mut dst,
        dst_lib,
        &EnsoniqName::new("TONE2"),
        CopyOpts::default(),
    )
    .expect("copy tone");
    let dst_tone_slot = dst.read_dir(dst_lib).expect("dst lib").entries[0].index;

    let map = build_cross_volume_path_remap(&src, &dst).expect("build map");
    let new_slot = copy_entry(
        &src,
        DirId::ROOT,
        bank_slot,
        &mut dst,
        DirId::ROOT,
        &EnsoniqName::new("AUTO"),
        CopyOpts {
            rewrite_banks: true,
            path_remap: Some(map),
        },
    )
    .expect("copy bank");

    let out = td.path().join("auto_out.efe");
    dst.extract_efe(DirId::ROOT, new_slot, &out).expect("extract");
    let payload = &std::fs::read(&out).expect("read")[BLOCK_SIZE as usize..];
    let (dev, vol, path) = read_path_record(payload, 0);
    assert_eq!(dev, 6);
    assert_eq!(vol, "DSTVOL");
    assert_eq!(path, vec![dst_lib_root_slot, dst_tone_slot]);
}

/// Thoralt Franz, *The Ensoniq Bank Format* 0.7: FIB words are little-endian.
/// Pointer 0 low byte is the device; high bytes of the first seven pointers are the
/// 7-character disk name. Later pointer low bytes are directory indices, ended by 0.
fn write_thoralt_header(buf: &mut [u8], machine_id: u32) {
    buf[0..4].copy_from_slice(&0x60u32.to_le_bytes()); // 0x60 << 4 = 1536 bytes
    buf[4..8].copy_from_slice(&machine_id.to_le_bytes());
}

fn write_thoralt_fib(buf: &mut [u8], off: usize, asr: bool, device: u8, disk: &[u8; 7], path: &[u8]) {
    let nptr = if asr { 13 } else { 7 };
    buf[off..off + 2].copy_from_slice(&0xFF00u16.to_le_bytes());
    for i in 0..nptr {
        let lo = if i == 0 {
            device
        } else if i - 1 < path.len() {
            path[i - 1]
        } else {
            0
        };
        let hi = if i < 7 { disk[i] } else { 0xFE };
        let word = u16::from(lo) | (u16::from(hi) << 8);
        let at = off + 2 + i * 2;
        buf[at..at + 2].copy_from_slice(&word.to_le_bytes());
    }
}

fn read_thoralt_fib(buf: &[u8], off: usize, asr: bool) -> (u8, [u8; 7], Vec<u8>) {
    let n_idx = if asr { 12 } else { 6 };
    let device = buf[off + 2];
    let mut disk = [0u8; 7];
    for i in 0..7 {
        disk[i] = buf[off + 2 + i * 2 + 1];
    }
    let mut path = Vec::new();
    for i in 0..n_idx {
        let lo = buf[off + 4 + i * 2];
        if lo == 0 || lo > 38 {
            break;
        }
        path.push(lo);
    }
    (device, disk, path)
}

#[test]
fn test_remap_thoralt_asr_fib_rewrites_device_disk_name_and_indices() {
    let mut bank = vec![0u8; 512];
    write_thoralt_header(&mut bank, 0x0000_C034);
    let src_disk = *b"SRCVOL ";
    write_thoralt_fib(&mut bank, 0x22, true, 4, &src_disk, &[1, 2]);
    write_thoralt_fib(&mut bank, 0x22 + 28, true, 4, &src_disk, &[1, 5]);

    let mut dst_label = [b' '; 12];
    dst_label[..6].copy_from_slice(b"DSTVOL");
    let mut map = PathRemap::new(6, dst_label);
    map.insert_path(vec![1, 2], vec![3, 4]);
    map.insert_path(vec![1, 5], vec![3, 8]);

    let report = remap_bank_paths(&mut bank, &map).expect("remap");
    assert_eq!(report, RemapReport { patched: 2, unmatched: 0 });

    let (d0, disk0, p0) = read_thoralt_fib(&bank, 0x22, true);
    assert_eq!(d0, 6);
    assert_eq!(&disk0, b"DSTVOL ");
    assert_eq!(p0, vec![3, 4]);

    let (d1, disk1, p1) = read_thoralt_fib(&bank, 0x22 + 28, true);
    assert_eq!(d1, 6);
    assert_eq!(&disk1, b"DSTVOL ");
    assert_eq!(p1, vec![3, 8]);
    // ASR-only pointer high bytes (undocumented) stay 0xFE.
    assert_eq!(bank[0x22 + 0x10 + 1], 0xFE);
}

#[test]
fn test_remap_thoralt_eps_fibs_use_16_byte_stride() {
    let mut bank = vec![0u8; 512];
    write_thoralt_header(&mut bank, 0xC0FF_2079);
    let src_disk = *b"OLDDISK";
    write_thoralt_fib(&mut bank, 0x22, false, 0, &src_disk, &[2]);
    write_thoralt_fib(&mut bank, 0x22 + 16, false, 0, &src_disk, &[9]);

    let mut dst_label = [b' '; 12];
    dst_label[..7].copy_from_slice(b"NEWDISK");
    let mut map = PathRemap::new(1, dst_label);
    map.insert_path(vec![2], vec![4]);

    let report = remap_bank_paths(&mut bank, &map).expect("remap");
    assert_eq!(report.patched, 1);
    assert_eq!(report.unmatched, 1);

    let (d0, disk0, p0) = read_thoralt_fib(&bank, 0x22, false);
    assert_eq!(d0, 1);
    assert_eq!(&disk0, b"NEWDISK");
    assert_eq!(p0, vec![4]);

    let (d1, disk1, p1) = read_thoralt_fib(&bank, 0x22 + 16, false);
    assert_eq!(d1, 0);
    assert_eq!(&disk1, b"OLDDISK");
    assert_eq!(p1, vec![9]);
}

#[test]
fn test_inspect_bank_resolves_slots_on_this_disk() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("piano.efe");
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Instrument.as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let mut f = File::create(&tone).unwrap();
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();

    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;

    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, b"OLDDISK", &[piano]);
    let bank_path = td.path().join("bank.efe");
    header[0x32] = FileType::Bank.as_u8();
    let mut bank_file = File::create(&bank_path).unwrap();
    bank_file.write_all(&header).unwrap();
    bank_file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KIT"), &bank_path).unwrap();
    let bank = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;

    let view = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(view.this_disk, "LIBRARY");
    let track1 = &view.tracks[0];
    assert_eq!(track1.label, "Track 1");
    assert_eq!(track1.device, 0);
    assert_eq!(track1.disk_name, "OLDDISK");
    assert_eq!(track1.slots, vec![piano]);
    assert_eq!(track1.resolved.as_deref(), Some("PIANO"));
    assert!(view.tracks[1].slots.is_empty());
    assert!(view.tracks[1].resolved.is_none());

    let patched = retarget_bank_labels(&mut vol, DirId::ROOT, &[bank]).unwrap();
    assert_eq!(patched, 1);
    let fixed = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(fixed.tracks[0].disk_name, "LIBRARY");
    assert_eq!(fixed.tracks[0].slots, vec![piano]);
    assert_eq!(fixed.tracks[0].resolved.as_deref(), Some("PIANO"));
}

#[test]
fn test_retarget_banks_from_label_updates_matching_name_only() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("piano.efe");
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Instrument.as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let mut f = File::create(&tone).unwrap();
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, b"LIBRARY", &[piano]);
    header[0x32] = FileType::Bank.as_u8();
    let bank_path = td.path().join("bank.efe");
    let mut bank_file = File::create(&bank_path).unwrap();
    bank_file.write_all(&header).unwrap();
    bank_file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KIT"), &bank_path).unwrap();
    let mut foreign = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut foreign, 0x0000_C034);
    write_thoralt_fib(&mut foreign, 0x22, true, 4, b"OLDDISK", &[piano]);
    let foreign_path = td.path().join("other.efe");
    let mut foreign_file = File::create(&foreign_path).unwrap();
    foreign_file.write_all(&header).unwrap();
    foreign_file.write_all(&foreign).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("OTHER"), &foreign_path).unwrap();
    vol.set_volume_identity(5, &EnsoniqName::new("STUDIO")).unwrap();
    let patched = retarget_banks_from_label(&mut vol, "LIBRARY").unwrap();
    assert_eq!(patched, 1);
    let kit = vol.read_dir(DirId::ROOT).unwrap().entries.iter().find(|e| e.name.as_str() == "KIT").unwrap().index;
    let fixed = inspect_bank_paths(&vol, DirId::ROOT, kit).unwrap();
    assert_eq!(fixed.tracks[0].device, 5);
    assert_eq!(fixed.tracks[0].disk_name, "STUDIO");
    let other = vol.read_dir(DirId::ROOT).unwrap().entries.iter().find(|e| e.name.as_str() == "OTHER").unwrap().index;
    let left = inspect_bank_paths(&vol, DirId::ROOT, other).unwrap();
    assert_eq!(left.tracks[0].device, 4);
    assert_eq!(left.tracks[0].disk_name, "OLDDISK");
}

#[test]
fn test_move_file_into_new_folder_updates_bank_path() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("piano.efe");
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Instrument.as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let mut f = File::create(&tone).unwrap();
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();

    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, b"LIBRARY", &[piano]);
    let bank_path = td.path().join("bank.efe");
    header[0x32] = FileType::Bank.as_u8();
    let mut bank_file = File::create(&bank_path).unwrap();
    bank_file.write_all(&header).unwrap();
    bank_file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KIT"), &bank_path).unwrap();
    let mut foreign = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut foreign, 0x0000_C034);
    write_thoralt_fib(&mut foreign, 0x22, true, 4, b"OLDDISK", &[piano]);
    let foreign_path = td.path().join("other.efe");
    let mut foreign_file = File::create(&foreign_path).unwrap();
    foreign_file.write_all(&header).unwrap();
    foreign_file.write_all(&foreign).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("OTHER"), &foreign_path).unwrap();

    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("KEYS")).unwrap();
    let folder_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    let moved = move_disk_entries(&mut vol, DirId::ROOT, &[], &[piano], folder, &[folder_slot]).unwrap();
    assert_eq!(moved, 1);
    assert!(vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .all(|e| e.name.as_str() != "PIANO"));
    let inside = vol.read_dir(folder).unwrap();
    assert_eq!(inside.entries.len(), 1);
    assert_eq!(inside.entries[0].name.as_str(), "PIANO");

    let bank = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(view.tracks[0].disk_name, "LIBRARY");
    assert_eq!(view.tracks[0].slots, vec![folder_slot, inside.entries[0].index]);
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("KEYS / PIANO"));

    let other = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "OTHER")
        .unwrap()
        .index;
    let foreign = inspect_bank_paths(&vol, DirId::ROOT, other).unwrap();
    assert_eq!(foreign.tracks[0].device, 4);
    assert_eq!(foreign.tracks[0].disk_name, "OLDDISK");
    assert_eq!(foreign.tracks[0].slots, vec![piano]);
}

fn tiny_instrument(path: &Path) {
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Instrument.as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let mut f = File::create(path).unwrap();
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();
}

fn put_bank(vol: &mut Volume, name: &str, disk: &[u8; 7], slot: u8, dir: &Path) {
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, disk, &[slot]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = dir.join(format!("{name}.efe"));
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new(name), &path).unwrap();
}

#[test]
fn test_sort_and_slot5_keep_bank_aimed_at_this_disk() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    for name in ["0PAD", "C", "B", "A"] {
        vol.put_efe(DirId::ROOT, &EnsoniqName::new(name), &tone).unwrap();
    }
    let c_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "C")
        .unwrap()
        .index;
    put_bank(&mut vol, "KIT", b"LIBRARY", c_slot, td.path());
    sort_directory_by_name(&mut vol, DirId::ROOT, &[]).unwrap();
    let bank = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("C"));

    let a_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "A")
        .unwrap()
        .index;
    assert_ne!(a_slot, 0);
    place_root_slot5(&mut vol, a_slot).unwrap();
    let view = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("C"));
    let a_now = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "A")
        .unwrap()
        .index;
    assert_eq!(a_now, 5);
}

#[test]
fn test_retarget_banks_under_folder_keeps_slots() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("BANKS")).unwrap();
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, b"OLDDISK", &[piano]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = td.path().join("nested.efe");
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(folder, &EnsoniqName::new("NEST"), &path).unwrap();
    let patched = retarget_banks_under(&mut vol, DirId::ROOT).unwrap();
    assert_eq!(patched, 1);
    let nest = vol.read_dir(folder).unwrap().entries.into_iter().next().unwrap();
    let view = inspect_bank_paths(&vol, folder, nest.index).unwrap();
    assert_eq!(view.tracks[0].disk_name, "LIBRARY");
    assert_eq!(view.tracks[0].slots, vec![piano]);
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("PIANO"));
}

#[test]
fn test_reset_banks_in_folder_accepts_other_label_and_reroots() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("KEYS")).unwrap();
    let folder_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    vol.put_efe(folder, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(folder)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;

    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 4, b"OLDDISK", &[piano]);
    write_thoralt_fib(&mut payload, 0x22 + 28, true, 4, b"OLDDISK", &[37]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = td.path().join("kit.efe");
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(folder, &EnsoniqName::new("KIT"), &path).unwrap();

    let report = reset_banks_in_folder(&mut vol, folder, &[folder_slot], false).unwrap();
    assert_eq!(report.patched, 0);
    assert_eq!(report.skipped, 1);
    assert_eq!(report.other_labels, vec!["OLDDISK".to_string()]);
    let held = inspect_bank_paths(&vol, folder, {
        vol.read_dir(folder)
            .unwrap()
            .entries
            .iter()
            .find(|e| e.name.as_str() == "KIT")
            .unwrap()
            .index
    })
    .unwrap();
    assert_eq!(held.tracks[0].disk_name, "OLDDISK");
    assert_eq!(held.tracks[0].slots, vec![piano]);

    let report = reset_banks_in_folder(&mut vol, folder, &[folder_slot], true).unwrap();
    assert_eq!(report.patched, 1);
    assert_eq!(report.skipped, 1);
    let kit = vol
        .read_dir(folder)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, folder, kit).unwrap();
    assert_eq!(view.tracks[0].device, 0);
    assert_eq!(view.tracks[0].disk_name, "LIBRARY");
    assert_eq!(view.tracks[0].slots, vec![folder_slot, piano]);
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("KEYS / PIANO"));
    assert_eq!(view.tracks[1].disk_name, "OLDDISK");
    assert_eq!(view.tracks[1].slots, vec![37]);

    let root = reset_banks_in_folder(&mut vol, DirId::ROOT, &[], true).unwrap();
    assert_eq!(root.patched, 1);
    assert_eq!(root.skipped, 1);
    let again = inspect_bank_paths(&vol, folder, kit).unwrap();
    assert_eq!(again.tracks[0].disk_name, "LIBRARY");
}

#[test]
fn test_inspect_stops_path_at_the_file() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("KEYS")).unwrap();
    let folder_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    vol.put_efe(folder, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(folder)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(
        &mut payload,
        0x22,
        true,
        0,
        b"LIBRARY",
        &[folder_slot, piano, 9, 1],
    );
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = td.path().join("kit.efe");
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KIT"), &path).unwrap();
    let bank = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, DirId::ROOT, bank).unwrap();
    assert_eq!(view.tracks[0].slots, vec![folder_slot, piano]);
    assert_eq!(view.tracks[0].resolved.as_deref(), Some("KEYS / PIANO"));
}

#[test]
fn test_reset_replaces_old_root_slot_with_path_to_new_root() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let outer = vol.create_dir(DirId::ROOT, &EnsoniqName::new("OUTER")).unwrap();
    let outer_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "OUTER")
        .unwrap()
        .index;
    let keys = vol.create_dir(outer, &EnsoniqName::new("KEYS")).unwrap();
    let keys_slot = vol
        .read_dir(outer)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    vol.put_efe(keys, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;

    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    // Old path starts with KEYS's own slot. The folder now lives at OUTER → KEYS,
    // so only OUTER's slot is prepended. The 9 is leftover after the file.
    write_thoralt_fib(
        &mut payload,
        0x22,
        true,
        4,
        b"OLDDISK",
        &[keys_slot, piano, 9],
    );
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = td.path().join("kit.efe");
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(keys, &EnsoniqName::new("KIT"), &path).unwrap();

    let report = reset_banks_in_folder(&mut vol, keys, &[outer_slot, keys_slot], true).unwrap();
    assert_eq!(report.patched, 1);
    let kit = vol
        .read_dir(keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, keys, kit).unwrap();
    assert_eq!(view.tracks[0].device, 0);
    assert_eq!(view.tracks[0].disk_name, "LIBRARY");
    assert_eq!(view.tracks[0].slots, vec![outer_slot, keys_slot, piano]);
    assert_eq!(
        view.tracks[0].resolved.as_deref(),
        Some("OUTER / KEYS / PIANO")
    );
}

#[test]
fn test_copy_into_folder_reroots_banks_that_name_the_source_disk() {
    let td = tempfile::tempdir().unwrap();
    let src_path = td.path().join("src.img");
    let dst_path = td.path().join("dst.img");
    format_asr_image(&src_path, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    format_asr_image(&dst_path, 256 * 1024, &EnsoniqName::new("STUDIO"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut src = Volume::open_rw(&src_path).unwrap();
    src.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let keys = src.create_dir(DirId::ROOT, &EnsoniqName::new("KEYS")).unwrap();
    let keys_slot = src
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    src.put_efe(keys, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = src
        .read_dir(keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(
        &mut payload,
        0x22,
        true,
        0,
        b"LIBRARY",
        &[keys_slot, piano, 9],
    );
    // Foreign track: path is not among the files we copy, so it must stay OLDDISK.
    write_thoralt_fib(&mut payload, 0x22 + 28, true, 4, b"OLDDISK", &[30]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let bank_path = td.path().join("kit.efe");
    let mut bank_file = File::create(&bank_path).unwrap();
    bank_file.write_all(&header).unwrap();
    bank_file.write_all(&payload).unwrap();
    src.put_efe(keys, &EnsoniqName::new("KIT"), &bank_path).unwrap();

    let mut dst = Volume::open_rw(&dst_path).unwrap();
    dst.set_volume_identity(2, &EnsoniqName::new("STUDIO")).unwrap();
    dst.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let outer = dst.create_dir(DirId::ROOT, &EnsoniqName::new("OUTER")).unwrap();
    let outer_slot = dst
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "OUTER")
        .unwrap()
        .index;
    copy_disk_entries(
        &src,
        DirId::ROOT,
        &[keys_slot],
        &mut dst,
        outer,
        &[],
        &[outer_slot],
        ensiq_core::FolderDepth {
            current: 1,
            max: 11,
        },
        CopyOpts::default(),
    )
    .unwrap();

    let copied_keys = dst.open_dir(outer, &EnsoniqName::new("KEYS")).unwrap();
    let keys_on_dst = dst
        .read_dir(outer)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    let piano_on_dst = dst
        .read_dir(copied_keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let kit = dst
        .read_dir(copied_keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&dst, copied_keys, kit).unwrap();
    assert_eq!(view.tracks[0].device, 2);
    assert_eq!(view.tracks[0].disk_name, "STUDIO");
    assert_eq!(view.tracks[0].slots, vec![outer_slot, keys_on_dst, piano_on_dst]);
    assert_eq!(
        view.tracks[0].resolved.as_deref(),
        Some("OUTER / KEYS / PIANO")
    );
    assert_eq!(view.tracks[1].disk_name, "OLDDISK");
    assert_eq!(view.tracks[1].slots, vec![30]);
}

#[test]
fn test_reset_includes_banks_nested_under_the_selected_root() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let outer = vol.create_dir(DirId::ROOT, &EnsoniqName::new("OUTER")).unwrap();
    let outer_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "OUTER")
        .unwrap()
        .index;
    let keys = vol.create_dir(outer, &EnsoniqName::new("KEYS")).unwrap();
    let keys_slot = vol
        .read_dir(outer)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KEYS")
        .unwrap()
        .index;
    let sub = vol.create_dir(keys, &EnsoniqName::new("SUB")).unwrap();
    vol.put_efe(keys, &EnsoniqName::new("PIANO"), &tone).unwrap();
    let piano = vol
        .read_dir(keys)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PIANO")
        .unwrap()
        .index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 4, b"OLDDISK", &[keys_slot, piano]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let path = td.path().join("kit.efe");
    let mut file = File::create(&path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
    vol.put_efe(sub, &EnsoniqName::new("KIT"), &path).unwrap();

    let report = reset_banks_in_folder(&mut vol, keys, &[outer_slot, keys_slot], true).unwrap();
    assert_eq!(report.patched, 1);
    let kit = vol
        .read_dir(sub)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&vol, sub, kit).unwrap();
    assert_eq!(view.tracks[0].disk_name, "LIBRARY");
    assert_eq!(view.tracks[0].slots, vec![outer_slot, keys_slot, piano]);
    assert_eq!(
        view.tracks[0].resolved.as_deref(),
        Some("OUTER / KEYS / PIANO")
    );
}

#[test]
fn test_reorder_entry_moves_a_file_and_leaves_banks_until_applied() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("lib.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("PIANO"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("DRUM"), &tone).unwrap();
    let listing = vol.read_dir(DirId::ROOT).unwrap();
    let piano = listing.entries.iter().find(|e| e.name.as_str() == "PIANO").unwrap().index;
    let drum = listing.entries.iter().find(|e| e.name.as_str() == "DRUM").unwrap().index;
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 0, b"LIBRARY", &[piano]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Bank.as_u8();
    let bank_path = td.path().join("kit.efe");
    let mut bank_file = File::create(&bank_path).unwrap();
    bank_file.write_all(&header).unwrap();
    bank_file.write_all(&payload).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KIT"), &bank_path).unwrap();

    let moves = reorder_entry(&mut vol, DirId::ROOT, &[], drum, piano).unwrap();
    let after = vol.read_dir(DirId::ROOT).unwrap();
    let piano_now = after.entries.iter().find(|e| e.name.as_str() == "PIANO").unwrap().index;
    assert!(piano_now > piano);
    let kit = after.entries.iter().find(|e| e.name.as_str() == "KIT").unwrap().index;
    let stale = inspect_bank_paths(&vol, DirId::ROOT, kit).unwrap();
    assert_eq!(stale.tracks[0].slots, vec![piano]);

    let patched = apply_slot_replacements(&mut vol, &moves).unwrap();
    assert_eq!(patched, 1);
    let fixed = inspect_bank_paths(&vol, DirId::ROOT, kit).unwrap();
    assert_eq!(fixed.tracks[0].slots, vec![piano_now]);
    assert_eq!(fixed.tracks[0].disk_name, "LIBRARY");
}

/// Banks often still name an old floppy (ASRBOOT) while sitting on another volume
/// (ENSDISK). A copy with rewrite must retarget those FIBs — including Song — when
/// the pointed-at files are part of the copy.
#[test]
fn test_copy_rewrites_song_fib_that_still_names_an_old_floppy_label() {
    let td = tempfile::tempdir().unwrap();
    let src_path = td.path().join("ensdisk.img");
    let dst_path = td.path().join("test4.img");
    format_asr_image(&src_path, 256 * 1024, &EnsoniqName::new("ENSDISK"), Force::NO).unwrap();
    format_asr_image(&dst_path, 256 * 1024, &EnsoniqName::new("TEST4"), Force::NO).unwrap();
    let tone = td.path().join("tone.efe");
    tiny_instrument(&tone);

    let mut src = Volume::open_rw(&src_path).unwrap();
    src.set_volume_identity(0, &EnsoniqName::new("ENSDISK")).unwrap();
    // Slot 0 ends a bank path, so real files start at 1+.
    src.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone)
        .unwrap();
    let inst = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("MOOG"), &tone)
        .unwrap();
    let mut song_header = [0u8; BLOCK_SIZE as usize];
    song_header[0] = 0x0D;
    song_header[1] = 0x0A;
    song_header[0x2F] = 0x0D;
    song_header[0x30] = 0x0A;
    song_header[0x31] = 0x1A;
    song_header[0x32] = FileType::Other(0x1D).as_u8();
    song_header[0x35] = 1;
    song_header[0x37] = 1;
    let song_path = td.path().join("song.efe");
    {
        let mut f = File::create(&song_path).unwrap();
        f.write_all(&song_header).unwrap();
        f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();
    }
    let song = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("TUT SONG"), &song_path)
        .unwrap();

    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    write_thoralt_header(&mut payload, 0x0000_C034);
    write_thoralt_fib(&mut payload, 0x22, true, 5, b"ASRBOOT", &[inst]);
    // Song is the 9th FIB (tracks 1–8 then song).
    write_thoralt_fib(&mut payload, 0x22 + 8 * 28, true, 5, b"ASRBOOT", &[song]);
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = FileType::Other(0x1E).as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let bank_path = td.path().join("tut.efe");
    {
        let mut f = File::create(&bank_path).unwrap();
        f.write_all(&header).unwrap();
        f.write_all(&payload).unwrap();
    }
    let bank = src
        .put_efe(DirId::ROOT, &EnsoniqName::new("TUT BANK"), &bank_path)
        .unwrap();

    let mut dst = Volume::open_rw(&dst_path).unwrap();
    dst.set_volume_identity(5, &EnsoniqName::new("TEST4")).unwrap();
    // Keep slot 0 occupied so copied paths never land on the path terminator.
    dst.put_efe(DirId::ROOT, &EnsoniqName::new("PAD"), &tone)
        .unwrap();
    copy_disk_entries(
        &src,
        DirId::ROOT,
        &[inst, song, bank],
        &mut dst,
        DirId::ROOT,
        &[],
        &[],
        ensiq_core::FolderDepth {
            current: 0,
            max: 11,
        },
        CopyOpts::default(),
    )
    .unwrap();

    let dst_bank = dst
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "TUT BANK")
        .unwrap()
        .index;
    let view = inspect_bank_paths(&dst, DirId::ROOT, dst_bank).unwrap();
    assert_eq!(view.tracks[0].disk_name, "TEST4");
    assert_eq!(view.tracks[0].device, 5);
    assert_eq!(view.tracks[8].label, "Song");
    assert_eq!(view.tracks[8].disk_name, "TEST4", "song FIB must leave ASRBOOT");
    assert_eq!(view.tracks[8].device, 5);
    assert_eq!(
        view.tracks[8].resolved.as_deref(),
        Some("TUT SONG"),
        "song FIB must still resolve to the copied song"
    );
}