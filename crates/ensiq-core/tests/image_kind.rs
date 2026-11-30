use ensiq_core::{sniff_image, ImageKind, StorageRoot};
use std::fs;
use std::path::PathBuf;

const EFA_LIBRARY: &str = "/Users/raoul/Library/Mobile Documents/com~apple~CloudDocs/Ensoniq ASR files/ASR353OS.EFA";
const FLOPPY_LIBRARY: &str = "/Users/raoul/Library/Mobile Documents/com~apple~CloudDocs/Ensoniq ASR files/floppy.img";

/// First 512 bytes of Giebler EFA/EFE with signature bytes at 0x00–0x01 and 0x2F–0x31 (ASR353OS-style).
fn synthetic_giebler_efa_header() -> Vec<u8> {
    let mut buf = vec![0u8; 512];
    buf[0] = 0x0D;
    buf[1] = 0x0A;
    let text = b"ASR File: ASR353OS ";
    buf[2..2 + text.len()].copy_from_slice(text);
    buf[0x2F] = 0x0D;
    buf[0x30] = 0x0A;
    buf[0x31] = 0x1A;
    buf
}

fn write_fixture_or_embed(dir: &std::path::Path, name: &str, embed: &[u8], library: &str) -> PathBuf {
    let dest = dir.join(name);
    if let Ok(data) = fs::read(library) {
        let take = data.len().min(512).max(embed.len());
        let mut prefix = data;
        prefix.truncate(take);
        if prefix.len() < embed.len() {
            prefix = embed.to_vec();
        }
        fs::write(&dest, &prefix).expect("write fixture");
    } else {
        fs::write(&dest, embed).expect("write embedded fixture");
    }
    dest
}

#[test]
fn test_sniff_asr353os_efa_is_giebler_efe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write_fixture_or_embed(
        dir.path(),
        "ASR353OS.EFA",
        &synthetic_giebler_efa_header(),
        EFA_LIBRARY,
    );
    let result = sniff_image(&path).expect("sniff");
    assert_eq!(result.kind, ImageKind::GieblerEfe);
}

#[test]
fn test_sniff_translator_binary_after_header_still_virtual() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut data = b"mFormatted with Translator".to_vec();
    data.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x80, 0xD0, 0xD1]);
    let path = dir.path().join("translator-binary-tail.img");
    fs::write(&path, &data).expect("write");
    let result = sniff_image(&path).expect("sniff");
    assert_eq!(result.kind, ImageKind::TranslatorVirtual);
}

#[test]
fn test_sniff_translator_floppy_img_not_raw() {
    let dir = tempfile::tempdir().expect("tempdir");
    let header = b"mFormatted with Translator";
    let path = write_fixture_or_embed(dir.path(), "floppy.img", header, FLOPPY_LIBRARY);

    let result = sniff_image(&path).expect("sniff");
    assert_ne!(result.kind, ImageKind::RawEnsoniq);
    assert_eq!(result.kind, ImageKind::TranslatorVirtual);
}

#[test]
fn test_sniff_refuses_missing_path() {
    let missing = PathBuf::from("/tmp/ensiq-core-missing-image-efa-00000000.EFA");
    assert!(!missing.exists());
    let err = sniff_image(&missing).expect_err("missing path");
    let _ = err.to_string();
}

#[test]
fn test_storage_root_opens_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(root.join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    let storage = StorageRoot::open(root).expect("open");
    assert!(storage.is_directory());
    assert!(storage.zulu_card().is_some());
}