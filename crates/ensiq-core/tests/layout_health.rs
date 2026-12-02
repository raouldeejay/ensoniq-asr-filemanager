//! A disk the ASR can read has a real block count, directory and allocation
//! trailers, and every file in one run after the allocation table.

use ensiq_core::{
    format_asr_image, inspect_layout, repair_layout, DirId, EnsoniqName, Force, Volume, BLOCK_SIZE,
    DIR_ENTRY_LEN,
};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

#[test]
fn test_formatted_image_is_readable_and_a_new_file_is_one_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("fresh.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");

    let vol = Volume::open(&img).expect("open");
    let health = inspect_layout(&vol).expect("inspect");
    assert!(health.readable, "{health:?}");

    let mut vol = Volume::open_rw(&img).expect("rw");
    let efe = dir.path().join("TONE.efe");
    write_efe(&efe, "TONE", 0x03, 0xBEEF_0000, 3);
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("TONE"), &efe)
        .expect("put");
    let entry = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "TONE")
        .expect("tone");
    assert!(entry.first_block >= 9, "file landed in the allocation table");
    assert_eq!(fat_at(&img, entry.first_block), entry.first_block + 1);
    assert_eq!(fat_at(&img, entry.first_block + 1), entry.first_block + 2);
    assert_eq!(fat_at(&img, entry.first_block + 2), 1);
    let health = inspect_layout(&vol).expect("inspect after add");
    assert!(health.readable, "{health:?}");
}

#[test]
fn test_repair_moves_a_file_out_of_the_table_and_fixes_the_parent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("broken.img");
    write_broken_image(&img);

    let vol = Volume::open(&img).expect("open");
    let health = inspect_layout(&vol).expect("inspect");
    assert!(!health.readable);
    assert!(health.size_missing);
    assert!(health.directory_mark_missing);
    assert!(health.files_inside_table);
    assert!(health.bad_parents >= 1);

    let mut vol = Volume::open_rw(&img).expect("rw");
    let report = repair_layout(&mut vol).expect("repair");
    assert!(report.relocated >= 1);
    assert!(report.parents >= 1);

    let health = inspect_layout(&vol).expect("inspect repaired");
    assert!(health.readable, "{health:?}");

    let root = vol.read_dir(DirId::ROOT).expect("root");
    let folder = root
        .entries
        .iter()
        .find(|e| e.name.as_str() == "WAVEBOY FX")
        .expect("folder");
    assert!(folder.first_block >= 9);
    let block = block_at(&img, folder.first_block);
    let pointed = u32::from_be_bytes([block[18], block[19], block[20], block[21]]);
    assert_eq!(pointed, 3, "folder up-pointer");

    let kids = vol
        .read_dir(vol.open_dir(DirId::ROOT, &EnsoniqName::new("WAVEBOY FX")).expect("open folder"))
        .expect("kids");
    let tone = kids
        .entries
        .iter()
        .find(|e| e.name.as_str() == "TONE")
        .expect("tone");
    assert_eq!(
        block_at(&img, tone.first_block)[..4],
        0xBEEF_0000u32.to_be_bytes()
    );
}

fn fat_at(path: &std::path::Path, block: u32) -> u32 {
    let sector = block_at(path, 5 + block / 170);
    let i = (block % 170) as usize * 3;
    ((sector[i] as u32) << 16) | ((sector[i + 1] as u32) << 8) | sector[i + 2] as u32
}

fn block_at(path: &std::path::Path, block: u32) -> [u8; 512] {
    use std::io::Read;
    let mut file = File::open(path).expect("open image");
    file.seek(SeekFrom::Start(block as u64 * BLOCK_SIZE)).expect("seek");
    let mut buf = [0u8; 512];
    file.read_exact(&mut buf).expect("read");
    buf
}

fn write_efe(path: &std::path::Path, name: &str, file_type: u8, tag: u32, blocks: usize) {
    let mut out = File::create(path).expect("efe");
    let mut header = [0u8; 512];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = file_type;
    let label = format!("ASR File: {name} ");
    header[2..2 + label.len()].copy_from_slice(label.as_bytes());
    out.write_all(&header).expect("header");
    for i in 0..blocks {
        let mut blk = [0u8; 512];
        blk[..4].copy_from_slice(&(tag + i as u32).to_be_bytes());
        out.write_all(&blk).expect("block");
    }
}

/// 512-block image whose only file sits inside the allocation table and whose
/// folder points at block 259.
fn write_broken_image(path: &std::path::Path) {
    let blocks = 512u32;
    let mut file = File::create(path).expect("img");
    file.set_len(blocks as u64 * BLOCK_SIZE).expect("len");
    let mut id = [0u8; 512];
    id[0x1e] = 0xff;
    id[0x1f..0x26].copy_from_slice(b"LIBRARY");
    id[0x26] = b'I';
    id[0x27] = b'D';
    write_at(&mut file, 1, &id);
    let mut os = [0u8; 512];
    os[28] = b'O';
    os[29] = b'S';
    write_at(&mut file, 2, &os);

    let mut root = [0u8; 512];
    let mut entry = [0u8; DIR_ENTRY_LEN];
    entry[1] = 0x02;
    entry[2..14].copy_from_slice(b"WAVEBOY FX  ");
    entry[16] = 0;
    entry[17] = 2;
    entry[18..22].copy_from_slice(&6u32.to_be_bytes());
    root[..DIR_ENTRY_LEN].copy_from_slice(&entry);
    write_at(&mut file, 3, &root);

    let mut dir = [0u8; 512];
    let mut parent = [0u8; DIR_ENTRY_LEN];
    parent[1] = 0x08;
    parent[2] = b'.';
    parent[3] = b'.';
    parent[18..22].copy_from_slice(&259u32.to_be_bytes());
    dir[..DIR_ENTRY_LEN].copy_from_slice(&parent);
    let mut tone = [0u8; DIR_ENTRY_LEN];
    tone[1] = 0x03;
    tone[2..6].copy_from_slice(b"TONE");
    for b in &mut tone[6..14] {
        *b = b' ';
    }
    tone[14] = 0;
    tone[15] = 2;
    tone[16] = 0;
    tone[17] = 2;
    tone[18..22].copy_from_slice(&8u32.to_be_bytes());
    dir[DIR_ENTRY_LEN..DIR_ENTRY_LEN * 2].copy_from_slice(&tone);
    write_at(&mut file, 6, &dir);

    let mut payload = [0u8; 512];
    payload[..4].copy_from_slice(&0xBEEF_0000u32.to_be_bytes());
    write_at(&mut file, 8, &payload);
}

fn write_at(file: &mut File, block: u32, data: &[u8]) {
    file.seek(SeekFrom::Start(block as u64 * BLOCK_SIZE)).expect("seek");
    file.write_all(data).expect("write");
}

#[test]
fn test_formatted_device_block_carries_the_byte_both_loading_disks_have() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("fresh.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    assert_eq!(block_at(&img, 1)[1], 0x80, "fresh disk");

    let broken = dir.path().join("broken.img");
    write_broken_image(&broken);
    let mut vol = Volume::open_rw(&broken).expect("rw");
    repair_layout(&mut vol).expect("repair");
    assert_eq!(block_at(&broken, 1)[1], 0x80, "repaired disk");
}

#[test]
fn test_new_folder_parent_link_records_the_parent_length_like_the_reference_disks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("fresh.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let mut vol = Volume::open_rw(&img).expect("rw");
    vol.create_dir(DirId::ROOT, &EnsoniqName::new("DRUMS")).expect("folder");
    let drums = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "DRUMS")
        .expect("drums");
    let first = block_at(&img, drums.first_block);
    assert_eq!(first[1], 0x08);
    assert_eq!(u16::from_be_bytes([first[14], first[15]]), 0, "size");
    assert_eq!(u16::from_be_bytes([first[16], first[17]]), 2, "contiguous");
    assert_eq!(u32::from_be_bytes([first[18], first[19], first[20], first[21]]), 3);
}

#[test]
fn test_repair_refuses_a_file_stored_in_pieces_instead_of_relinking_it_wrongly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("fresh.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let efe = dir.path().join("TONE.efe");
    write_efe(&efe, "TONE", 0x03, 0xBEEF_0000, 3);
    {
        let mut vol = Volume::open_rw(&img).expect("rw");
        vol.put_efe(DirId::ROOT, &EnsoniqName::new("TONE"), &efe).expect("put");
    }
    // Claim 4 blocks but only 3 are contiguous, as a file split in two pieces would.
    let mut file = std::fs::OpenOptions::new().write(true).open(&img).expect("open");
    let mut root = block_at(&img, 3);
    root[14..16].copy_from_slice(&4u16.to_be_bytes());
    write_at(&mut file, 3, &root);

    let vol = Volume::open(&img).expect("open");
    let health = inspect_layout(&vol).expect("inspect");
    assert_eq!(health.broken_chains, 0, "a split file is not a broken chain: {health:?}");

    let mut vol = Volume::open_rw(&img).expect("rw");
    assert!(repair_layout(&mut vol).is_err(), "repair must not flatten a split file");
}

#[test]
fn test_repair_cleans_a_folder_the_asr_calls_a_bad_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("fresh.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let efe = dir.path().join("TONE.efe");
    write_efe(&efe, "TONE", 0x03, 0xBEEF_0000, 2);
    let folder_block = {
        let mut vol = Volume::open_rw(&img).expect("rw");
        vol.create_dir(DirId::ROOT, &EnsoniqName::new("FX")).expect("folder");
        let fx = vol.open_dir(DirId::ROOT, &EnsoniqName::new("FX")).expect("open");
        vol.put_efe(fx, &EnsoniqName::new("TONE"), &efe).expect("put");
        vol.read_dir(DirId::ROOT)
            .expect("root")
            .entries
            .into_iter()
            .find(|e| e.name.as_str() == "FX")
            .expect("fx")
            .first_block
    };
    assert!(inspect_layout(&Volume::open(&img).unwrap()).unwrap().readable);

    // What the broken library has: no DR mark, garbage in empty slots, parent length 1.
    let mut file = std::fs::OpenOptions::new().write(true).open(&img).expect("open");
    let mut first = block_at(&img, folder_block);
    first[16..18].copy_from_slice(&1u16.to_be_bytes());
    first[DIR_ENTRY_LEN + 24] = 0x01; // leftover filler inside TONE's entry
    for slot in 3..19 {
        first[slot * DIR_ENTRY_LEN + 5] = 0x01;
    }
    write_at(&mut file, folder_block, &first);
    let mut second = block_at(&img, folder_block + 1);
    for slot in 21..38 {
        second[slot * DIR_ENTRY_LEN - 512 + 5] = 0x01;
    }
    second[510] = 0;
    second[511] = 0;
    write_at(&mut file, folder_block + 1, &second);
    drop(file);

    let vol = Volume::open(&img).expect("open");
    let health = inspect_layout(&vol).expect("inspect");
    assert!(health.bad_directories >= 1, "{health:?}");
    assert!(!health.readable, "{health:?}");

    let mut vol = Volume::open_rw(&img).expect("rw");
    repair_layout(&mut vol).expect("repair");
    let health = inspect_layout(&vol).expect("inspect after");
    assert!(health.readable, "{health:?}");
    assert_eq!(health.bad_directories, 0);

    let first = block_at(&img, folder_block);
    let second = block_at(&img, folder_block + 1);
    assert_eq!(&second[510..512], b"DR");
    assert!(second[..510].iter().all(|b| *b == 0), "second block not clear");
    assert_eq!(u16::from_be_bytes([first[16], first[17]]), 2, "parent length");
    assert_eq!(&first[DIR_ENTRY_LEN + 22..DIR_ENTRY_LEN + 26], &[0, 0, 0, 0], "entry tail");
    let kids = vol
        .read_dir(vol.open_dir(DirId::ROOT, &EnsoniqName::new("FX")).unwrap())
        .unwrap();
    assert_eq!(kids.entries.len(), 1);
    assert_eq!(kids.entries[0].name.as_str(), "TONE");
}
