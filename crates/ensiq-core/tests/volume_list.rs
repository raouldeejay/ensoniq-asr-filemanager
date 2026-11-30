//! Open raw Ensoniq volume and list root directory.

use ensiq_core::{DirId, FileType, Volume, VolumeError};
use std::fs;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;
const DIR_ENTRY: usize = 26;
const DIR_SLOTS: usize = 39;

/// Minimal raw ASR/EPS-family volume: device ID, empty root dir, stub FAT.
fn minimal_raw_asr_volume_image() -> Vec<u8> {
    // Enough blocks for device + OS + root dir + one FAT block.
    let blocks = 6usize;
    let mut img = vec![0u8; blocks * BLOCK];

    // Block 1: device ID — "ID" at offset 0x26, volume name after 0xFF at byte 30.
    let b1 = &mut img[BLOCK..2 * BLOCK];
    b1[0x26] = b'I';
    b1[0x27] = b'D';
    b1[30] = 0xFF;
    b1[31..38].copy_from_slice(b"TESTVOL");

    // Block 2: free-block count (big-endian u32) — unused for listing.
    img[2 * BLOCK..2 * BLOCK + 4].copy_from_slice(&100u32.to_be_bytes());

    // Blocks 3–4: empty root directory (all zero entries).
    // (Second empty-dir sector sometimes carries a trailer; zeros are valid for empty.)

    // Block 5: FAT — reserved blocks marked EOF (1); trailer "FB".
    let fat = &mut img[5 * BLOCK..6 * BLOCK];
    for i in 0..6 {
        let off = i * 3;
        fat[off] = 0;
        fat[off + 1] = 0;
        fat[off + 2] = 1; // end marker for system blocks
    }
    fat[510] = b'F';
    fat[511] = b'B';

    // Sanity: 39*26 = 1014 bytes in two dir blocks; last 10 bytes unused.
    assert_eq!(DIR_SLOTS * DIR_ENTRY, 1014);

    img
}

fn write_minimal_raw_asr_volume(path: &Path) -> std::io::Result<()> {
    let mut f = fs::File::create(path)?;
    f.write_all(&minimal_raw_asr_volume_image())
}

/// Pack one 26-byte Ensoniq directory slot (big-endian multi-byte fields).
fn pack_dir_entry(
    file_type: u8,
    name: &str,
    size_blocks: u16,
    contiguous_blocks: u16,
    first_block: u32,
) -> [u8; DIR_ENTRY] {
    let mut raw = [0u8; DIR_ENTRY];
    raw[1] = file_type;
    let name_bytes = name.as_bytes();
    assert!(name_bytes.len() <= 12, "Ensoniq names are at most 12 bytes");
    raw[2..2 + name_bytes.len()].copy_from_slice(name_bytes);
    for b in &mut raw[2 + name_bytes.len()..14] {
        *b = b' ';
    }
    raw[14..16].copy_from_slice(&size_blocks.to_be_bytes());
    raw[16..18].copy_from_slice(&contiguous_blocks.to_be_bytes());
    raw[18..22].copy_from_slice(&first_block.to_be_bytes());
    raw
}

fn plant_root_dir_slot(img: &mut [u8], slot: usize, entry: &[u8; DIR_ENTRY]) {
    let root_off = 3 * BLOCK + slot * DIR_ENTRY;
    img[root_off..root_off + DIR_ENTRY].copy_from_slice(entry);
}

fn write_raw_asr_volume_with_root_entries(
    path: &Path,
    slots: &[(usize, [u8; DIR_ENTRY])],
) -> std::io::Result<()> {
    let mut img = minimal_raw_asr_volume_image();
    for (slot, entry) in slots {
        plant_root_dir_slot(&mut img, *slot, entry);
    }
    fs::write(path, &img)
}

#[test]
fn test_list_root_reports_used_and_max_38() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty-asr.img");
    write_minimal_raw_asr_volume(&path).expect("write synthetic volume");

    let vol = Volume::open(&path).expect("open volume");
    let listing = vol.read_dir(DirId::ROOT).expect("list root");

    assert_eq!(listing.max, 38, "Ensoniq directories hold at most 38 user entries");
    assert_eq!(listing.used, 0, "empty root should report used == 0");
    assert!(listing.entries.is_empty());
}

#[test]
fn test_list_root_parses_populated_directory_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("populated-asr.img");
    let instrument = pack_dir_entry(0x03, "BASS", 10, 0, 20);
    let folder = pack_dir_entry(0x02, "FOLDER", 0, 2, 7);
    let os = pack_dir_entry(0x01, "OS3.5", 5, 0, 6);
    write_raw_asr_volume_with_root_entries(&path, &[(0, instrument), (1, folder), (2, os)])
        .expect("write synthetic volume");

    let vol = Volume::open(&path).expect("open volume");
    let listing = vol.read_dir(DirId::ROOT).expect("list root");

    assert_eq!(listing.max, 38);
    assert_eq!(listing.used, 3);
    assert_eq!(listing.entries.len(), 3);

    let bass = &listing.entries[0];
    assert_eq!(bass.index, 0);
    assert_eq!(bass.name.as_str(), "BASS");
    assert_eq!(bass.file_type, FileType::Instrument);
    assert_eq!(bass.size_blocks, 10);
    assert_eq!(bass.first_block, 20);

    let folder_entry = &listing.entries[1];
    assert_eq!(folder_entry.index, 1);
    assert_eq!(folder_entry.name.as_str(), "FOLDER");
    assert_eq!(folder_entry.file_type, FileType::Directory);
    assert_eq!(
        folder_entry.size_blocks, 2,
        "size 0 falls back to contiguous_blocks"
    );
    assert_eq!(folder_entry.contiguous_blocks, 2);
    assert_eq!(folder_entry.first_block, 7);

    let os_entry = &listing.entries[2];
    assert_eq!(os_entry.index, 2);
    assert_eq!(os_entry.name.as_str(), "OS3.5");
    assert_eq!(os_entry.file_type, FileType::OperatingSystem);
    assert_eq!(os_entry.size_blocks, 5);
    assert_eq!(os_entry.first_block, 6);
}

#[test]
fn test_open_rejects_translator_header_without_adapter() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("translator.img");
    let mut data = b"mFormatted with Translator".to_vec();
    data.resize(BLOCK * 6, 0);
    // Plant a fake ID past the text so a naive seek would still be wrong without adapter.
    data[BLOCK + 0x26] = b'I';
    data[BLOCK + 0x27] = b'D';
    fs::write(&path, &data).expect("write");

    let err = Volume::open(&path).expect_err("translator must be rejected");
    assert!(
        matches!(err, VolumeError::TranslatorNeedsAdapter),
        "expected TranslatorNeedsAdapter, got: {err}"
    );
}
