//! Bank path remapping and cross-volume copy (synthetic bank layout).

use ensiq_core::{
    build_cross_volume_path_remap, copy_entry, format_asr_image, remap_bank_paths, CopyError,
    CopyOpts, DirId, EnsoniqName, FileType, Force, PathRemap, RemapReport, Volume, BLOCK_SIZE,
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