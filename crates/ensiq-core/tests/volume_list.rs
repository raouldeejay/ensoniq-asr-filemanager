//! Open raw Ensoniq volume and list root directory.

use ensiq_core::{DirId, Volume};
use std::fs;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;
const DIR_ENTRY: usize = 26;
const DIR_SLOTS: usize = 39;

/// Minimal raw ASR/EPS-family volume: device ID, empty root dir, stub FAT.
fn write_minimal_raw_asr_volume(path: &Path) -> std::io::Result<()> {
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

    let mut f = fs::File::create(path)?;
    f.write_all(&img)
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
    let msg = err.to_string();
    assert!(
        msg.to_lowercase().contains("translator") || msg.to_lowercase().contains("adapter"),
        "error should mention translator/adapter, got: {msg}"
    );
}
