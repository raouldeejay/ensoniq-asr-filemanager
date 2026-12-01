//! Open supported Ensoniq source formats via adapters.

use ensiq_core::{
    open_ensoniq_source, sniff_image, AdapterError, ImageKind, OpenSource, SourceWritePolicy,
    Volume,
};
use std::fs;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;

fn minimal_raw_asr_volume_image() -> Vec<u8> {
    let blocks = 6usize;
    let mut img = vec![0u8; blocks * BLOCK];
    let b1 = &mut img[BLOCK..2 * BLOCK];
    b1[0x26] = b'I';
    b1[0x27] = b'D';
    b1[30] = 0xFF;
    b1[31..38].copy_from_slice(b"GKHWRAP");
    let fat = &mut img[5 * BLOCK..6 * BLOCK];
    fat[510] = b'F';
    fat[511] = b'B';
    img
}

fn synthetic_gkh_header(image_offset: u32, image_len: u32) -> [u8; 58] {
    let mut h = [0u8; 58];
    h[0..4].copy_from_slice(b"TDDF");
    h[4] = b'I';
    h[5] = 0x01;
    h[6..8].copy_from_slice(&5u16.to_le_bytes());
    h[8..18].copy_from_slice(&[
        0x01, 0x04, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ]);
    h[18..28].copy_from_slice(&[
        0x0A, 0x05, 0x00, 0x50, 0x00, 0x02, 0x00, 0x0A, 0x00, 0x02,
    ]);
    h[28] = 0x0B;
    h[29] = 0x0B;
    h[30..34].copy_from_slice(&image_len.to_le_bytes());
    h[34..38].copy_from_slice(&image_offset.to_le_bytes());
    h[38..48].copy_from_slice(&[0x14, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    h[48..58].copy_from_slice(&[0x15, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    h
}

fn write_synthetic_gkh_disk(path: &Path) {
    let raw = minimal_raw_asr_volume_image();
    let header = synthetic_gkh_header(58, raw.len() as u32);
    let mut file = fs::File::create(path).expect("create gkh");
    file.write_all(&header).expect("header");
    file.write_all(&raw).expect("payload");
}

fn write_synthetic_giebler_disk(path: &Path) {
    let raw = minimal_raw_asr_volume_image();
    let mut header = vec![0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = b"ASR-10 Disk";
    header[2..2 + label.len()].copy_from_slice(label);
    header[0x4E] = 0x0D;
    header[0x4F] = 0x0A;
    header[0x50] = 0x1A;
  // HD ASR bitmap at 0x60 — blocks 0..6 stored; higher blocks sparse (all-zero).
    let bitmap_off = 0x60;
    let bitmap_len = 400;
    header[bitmap_off..bitmap_off + bitmap_len].fill(0xFF);
    for b in 0..6u32 {
        let bit = 7 - (b as usize % 8);
        let byte = bitmap_off + b as usize / 8;
        header[byte] &= !(1 << bit);
    }
    header[0x1FF] = 0xCB;

    let mut file = fs::File::create(path).expect("create eda");
    file.write_all(&header).expect("header");
    file.write_all(&raw).expect("payload");
    file.write_all(&[0x1A]).expect("eof");
}

fn synthetic_giebler_single_file_header() -> Vec<u8> {
    let mut buf = vec![0u8; BLOCK];
    buf[0] = 0x0D;
    buf[1] = 0x0A;
    let text = b"ASR File: TESTBANK ";
    buf[2..2 + text.len()].copy_from_slice(text);
    buf[0x2F] = 0x0D;
    buf[0x30] = 0x0A;
    buf[0x31] = 0x1A;
    buf
}

#[test]
fn test_sniff_and_open_gkh_raw_volume() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tiny.gkh");
    write_synthetic_gkh_disk(&path);

    let sniff = sniff_image(&path).expect("sniff");
    assert_eq!(sniff.kind, ImageKind::Gkh);

    let src = open_ensoniq_source(&path).expect("open");
    assert_eq!(src.write_policy(), SourceWritePolicy::WritableRaw);
    let vol = src.into_volume().expect("volume");
    let listing = vol.read_dir(ensiq_core::DirId::ROOT).expect("list");
    assert_eq!(listing.max, 38);
    assert_eq!(listing.used, 0);
}

#[test]
fn test_open_giebler_disk_volume() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tiny.eda");
    write_synthetic_giebler_disk(&path);

    let sniff = sniff_image(&path).expect("sniff");
    assert_eq!(sniff.kind, ImageKind::GieblerEde);

    let src = open_ensoniq_source(&path).expect("open");
    let vol = src.into_volume().expect("volume");
    vol.read_dir(ensiq_core::DirId::ROOT).expect("list");
}

#[test]
fn test_open_single_file_efe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("file.efe");
    let mut data = synthetic_giebler_single_file_header();
    data.extend_from_slice(&[0xAA; 64]);
    fs::write(&path, &data).expect("write");

    let src = open_ensoniq_source(&path).expect("open");
    match src {
        OpenSource::SingleFile(single) => {
            assert_eq!(single.header_len(), BLOCK as u64);
            assert!(single.payload_len() >= 64);
        }
        _ => panic!("expected SingleFile, got {src:?}"),
    }
}

#[test]
fn test_open_iso_typed_variant() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("boot.iso");
    let mut img = vec![0u8; 0x9000];
    img[0x8001..0x8006].copy_from_slice(b"CD001");
    fs::write(&path, &img).expect("write");

    let sniff = sniff_image(&path).expect("sniff");
    assert_eq!(sniff.kind, ImageKind::Iso9660OrCd);

    let src = open_ensoniq_source(&path).expect("open");
    assert!(matches!(src, OpenSource::Iso(_)));
    assert_eq!(src.write_policy(), SourceWritePolicy::ReadOnlySource);
}

#[test]
fn test_hfe_detect_no_writeback() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("disk.hfe");
    let mut hfe = b"HXCPICFE".to_vec();
    hfe.extend_from_slice(&[0u8; 256]);
    fs::write(&path, &hfe).expect("write");

    assert_eq!(
        sniff_image(&path).expect("sniff").kind,
        ImageKind::Hfe
    );

    let before = fs::read(&path).expect("read");
    let err = open_ensoniq_source(&path).expect_err("header-only hfe");
    assert!(matches!(err, AdapterError::HfeInvalid(_)));
    assert_eq!(err.write_policy(), Some(SourceWritePolicy::ReadOnlySource));
    assert_eq!(fs::read(&path).expect("unchanged"), before);
}

#[test]
fn test_dmg_detect_needs_helper() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("ENSDISK.dmg");
    fs::write(&path, b"<?xml version=\"1.0\"?><plist").expect("write");

    assert_eq!(
        sniff_image(&path).expect("sniff").kind,
        ImageKind::Dmg
    );

    let err = open_ensoniq_source(&path).expect_err("dmg");
    assert!(matches!(err, AdapterError::DmgNeedsHelper { .. }));
    assert_eq!(err.write_policy(), Some(SourceWritePolicy::ReadOnlySource));
}

#[test]
fn test_raw_still_volume_open() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("raw.img");
    fs::write(&path, minimal_raw_asr_volume_image()).expect("write");
    let vol = Volume::open(&path).expect("raw open");
    vol.read_dir(ensiq_core::DirId::ROOT).expect("list");

    let src = open_ensoniq_source(&path).expect("adapter");
    src.into_volume().expect("into volume");
}

#[test]
fn test_translator_banner_opens_at_standard_payload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("floppy.img");
    let mut image = minimal_raw_asr_volume_image();
    let banner = b"mFormatted with Translator 7 Free";
    image[..banner.len()].copy_from_slice(banner);
    fs::write(&path, &image).expect("write");

    assert_eq!(sniff_image(&path).expect("sniff").kind, ImageKind::TranslatorVirtual);
    let src = open_ensoniq_source(&path).expect("translator payload");
    let vol = src.into_volume().expect("volume");
    vol.read_dir(ensiq_core::DirId::ROOT).expect("list");
}

#[test]
fn test_translator_prefix_before_payload_is_skipped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("wrapped.iso");
    let mut file = b"mFormatted with Translator".to_vec();
    file.resize(512, b' ');
    file.extend(minimal_raw_asr_volume_image());
    fs::write(&path, &file).expect("write");

    let src = open_ensoniq_source(&path).expect("shifted translator");
    src.into_volume().expect("volume").read_dir(ensiq_core::DirId::ROOT).expect("list");
}

#[test]
fn test_translator_without_payload_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("floppy.img");
    fs::write(&path, b"mFormatted with Translator").expect("write");
    let err = open_ensoniq_source(&path).expect_err("no payload");
    assert!(matches!(err, AdapterError::TranslatorInvalid(_)));
}