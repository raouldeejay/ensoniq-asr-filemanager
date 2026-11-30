//! Extract EFE to host and open subdirectories on synthetic volumes.

use ensiq_core::{DirId, EnsoniqName, FileType, Volume, VolumeError};
use std::fs;
use std::path::Path;

const BLOCK: usize = 512;
const DIR_ENTRY: usize = 26;
const FAT_START: usize = 5;
const FAT_ENTRIES_PER_BLOCK: usize = 170;

fn minimal_raw_asr_volume_image(block_count: usize) -> Vec<u8> {
    let mut img = vec![0u8; block_count * BLOCK];

    let b1 = &mut img[BLOCK..2 * BLOCK];
    b1[0x26] = b'I';
    b1[0x27] = b'D';
    b1[30] = 0xFF;
    b1[31..38].copy_from_slice(b"TESTVOL");

    img[2 * BLOCK..2 * BLOCK + 4].copy_from_slice(&200u32.to_be_bytes());

    let fat = &mut img[FAT_START * BLOCK..(FAT_START + 1) * BLOCK];
    for i in 0..6 {
        let off = i * 3;
        fat[off + 2] = 1;
    }
    fat[510] = b'F';
    fat[511] = b'B';

    img
}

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
    assert!(name_bytes.len() <= 12);
    raw[2..2 + name_bytes.len()].copy_from_slice(name_bytes);
    for b in &mut raw[2 + name_bytes.len()..14] {
        *b = b' ';
    }
    raw[14..16].copy_from_slice(&size_blocks.to_be_bytes());
    raw[16..18].copy_from_slice(&contiguous_blocks.to_be_bytes());
    raw[18..22].copy_from_slice(&first_block.to_be_bytes());
    raw
}

fn plant_dir_slot(img: &mut [u8], dir_first_block: u32, slot: usize, entry: &[u8; DIR_ENTRY]) {
    let root_off = dir_first_block as usize * BLOCK + slot * DIR_ENTRY;
    img[root_off..root_off + DIR_ENTRY].copy_from_slice(entry);
}

fn put_fat_entry(img: &mut [u8], block: u32, value: u32) {
    let fat_block = FAT_START + block as usize / FAT_ENTRIES_PER_BLOCK;
    let pos = (block as usize % FAT_ENTRIES_PER_BLOCK) * 3;
    let off = fat_block * BLOCK + pos;
    img[off] = ((value >> 16) & 0xFF) as u8;
    img[off + 1] = ((value >> 8) & 0xFF) as u8;
    img[off + 2] = (value & 0xFF) as u8;
}

fn plant_block_payload(img: &mut [u8], block: u32, tag: u32) {
    let off = block as usize * BLOCK;
    img[off..off + 4].copy_from_slice(&tag.to_be_bytes());
    img[off + 4..off + 8].copy_from_slice(b"PAYL");
}

fn write_volume(path: &Path, img: &[u8]) -> std::io::Result<()> {
    fs::write(path, img)
}

#[test]
fn test_open_dir_resolves_subdirectory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("subdir.img");
    let mut img = minimal_raw_asr_volume_image(40);

    // Root: folder "LIB" -> dir blocks 7–8.
    let folder = pack_dir_entry(0x02, "LIB", 0, 2, 7);
    plant_dir_slot(&mut img, 3, 0, &folder);

    // Subdir block 7: parent link (slot 0) + instrument slot 1.
    let parent = pack_dir_entry(0x08, "..", 0, 0, 3);
    plant_dir_slot(&mut img, 7, 0, &parent);
    let tone = pack_dir_entry(0x03, "TONE", 2, 2, 30);
    plant_dir_slot(&mut img, 7, 1, &tone);

    write_volume(&path, &img).expect("write");

    let vol = Volume::open(&path).expect("open");
    let sub = vol
        .open_dir(DirId::ROOT, &EnsoniqName::new("LIB"))
        .expect("open LIB");
    assert_eq!(sub.block_number(), 7);

    let listing = vol.read_dir(sub).expect("list sub");
    assert_eq!(listing.used, 1);
    assert_eq!(listing.entries[0].name.as_str(), "TONE");
    assert_eq!(listing.entries[0].file_type, FileType::Instrument);
}

#[test]
fn test_extract_efe_contiguous_payload_and_giebler_header() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("extract-contig.img");
    let out = dir.path().join("TONE.efe");
    let mut img = minimal_raw_asr_volume_image(35);

    let tone = pack_dir_entry(0x03, "TONE", 3, 0, 20);
    plant_dir_slot(&mut img, 3, 0, &tone);
    for blk in 20..23 {
        put_fat_entry(&mut img, blk, 1);
        plant_block_payload(&mut img, blk, blk);
    }

    write_volume(&path, &img).expect("write");

    let vol = Volume::open(&path).expect("open");
    vol.extract_efe(DirId::ROOT, 0, &out).expect("extract");

    let data = fs::read(&out).expect("read efe");
    assert_eq!(data.len(), BLOCK + 3 * BLOCK, "512-byte header + 3 data blocks");
    assert_eq!(&data[0..2], &[0x0D, 0x0A]);
    assert_eq!(&data[0x2F..0x32], &[0x0D, 0x0A, 0x1A]);
    assert!(data[2..].windows(4).any(|w| w == 20u32.to_be_bytes()));
    assert!(data[2..].windows(4).any(|w| w == 22u32.to_be_bytes()));
}

#[test]
fn test_extract_efe_follows_fat_after_contiguous_prefix() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("extract-fat.img");
    let out = dir.path().join("CHAIN.efe");
    let mut img = minimal_raw_asr_volume_image(40);

    // 4 blocks total: 2 contiguous @30, then FAT 30->31->32->33->EOF
    let chain = pack_dir_entry(0x03, "CHAIN", 4, 2, 30);
    plant_dir_slot(&mut img, 3, 0, &chain);
    put_fat_entry(&mut img, 30, 31);
    put_fat_entry(&mut img, 31, 32);
    put_fat_entry(&mut img, 32, 33);
    put_fat_entry(&mut img, 33, 1);
    for blk in 30..34 {
        plant_block_payload(&mut img, blk, 0xA000 + blk);
    }

    write_volume(&path, &img).expect("write");

    let vol = Volume::open(&path).expect("open");
    vol.extract_efe(DirId::ROOT, 0, &out).expect("extract");

    let data = fs::read(&out).expect("read efe");
    assert_eq!(data.len(), BLOCK + 4 * BLOCK);
    let payload = &data[BLOCK..];
    assert_eq!(&payload[0..4], &(0xA000u32 + 30).to_be_bytes());
    assert_eq!(&payload[BLOCK..BLOCK + 4], &(0xA000u32 + 31).to_be_bytes());
    assert_eq!(&payload[2 * BLOCK..2 * BLOCK + 4], &(0xA000u32 + 32).to_be_bytes());
    assert_eq!(&payload[3 * BLOCK..3 * BLOCK + 4], &(0xA000u32 + 33).to_be_bytes());
}

#[test]
fn test_extract_efe_stops_at_size_blocks_despite_longer_fat_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("extract-cap.img");
    let out = dir.path().join("SHORT.efe");
    let mut img = minimal_raw_asr_volume_image(40);

    let entry = pack_dir_entry(0x03, "SHORT", 2, 1, 30);
    plant_dir_slot(&mut img, 3, 0, &entry);
    put_fat_entry(&mut img, 30, 31);
    put_fat_entry(&mut img, 31, 32);
    put_fat_entry(&mut img, 32, 1);
    for blk in 30..33 {
        plant_block_payload(&mut img, blk, blk);
    }

    write_volume(&path, &img).expect("write");

    let vol = Volume::open(&path).expect("open");
    vol.extract_efe(DirId::ROOT, 0, &out).expect("extract");

    let data = fs::read(&out).expect("read efe");
    assert_eq!(data.len(), BLOCK + 2 * BLOCK, "payload capped at size_blocks");
}

#[test]
fn test_extract_efe_rejects_fat_chain_cycle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("extract-cycle.img");
    let out = dir.path().join("LOOP.efe");
    let mut img = minimal_raw_asr_volume_image(40);

    let entry = pack_dir_entry(0x03, "LOOP", 8, 1, 30);
    plant_dir_slot(&mut img, 3, 0, &entry);
    put_fat_entry(&mut img, 30, 31);
    put_fat_entry(&mut img, 31, 30);
    plant_block_payload(&mut img, 30, 30);
    plant_block_payload(&mut img, 31, 31);

    write_volume(&path, &img).expect("write");

    let vol = Volume::open(&path).expect("open");
    let err = vol
        .extract_efe(DirId::ROOT, 0, &out)
        .expect_err("cycle");
    assert!(matches!(err, VolumeError::FatChainCycle(31)));
}