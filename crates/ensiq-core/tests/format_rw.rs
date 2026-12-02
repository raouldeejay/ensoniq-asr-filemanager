//! Format new ASR images, capacity policy, create directory, put EFE.

use ensiq_core::{
    classify_capacity, format_asr_image, format_asr_image_with_available,
    CapacityClass, DirId, EnsoniqName, Force, FormatError, Volume, VolumeError,
    DEFAULT_FORMAT_SIZE_BYTES, DIR_MAX_ENTRIES,
};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;

fn write_minimal_efe(path: &Path, name: &str, file_type: u8, payload_tag: u32, blocks: usize) {
    let mut out = File::create(path).expect("create efe");
    let mut header = [0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {} ", name);
    let lb = label.as_bytes();
    let n = lb.len().min(0x2D);
    header[2..2 + n].copy_from_slice(&lb[..n]);
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = file_type;
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).expect("header");
    for i in 0..blocks {
        let mut blk = [0u8; BLOCK];
        blk[..4].copy_from_slice(&(payload_tag + i as u32).to_be_bytes());
        out.write_all(&blk).expect("payload block");
    }
}

#[test]
fn test_format_reserves_one_extent_when_the_disk_allows_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("new.img");
    let report = format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    assert!(report.contiguous);
}

#[test]
fn test_format_asr_image_lists_empty_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fresh.asr.img");
    let label = EnsoniqName::new("MYDISK");

    // Small synthetic image — not multi-GB.
    let size = 64 * 1024;
    let report = format_asr_image(&path, size, &label, Force::NO)
        .expect("format should succeed");
    assert_eq!(report.capacity_class, CapacityClass::Recommended);

    let vol = Volume::open(&path).expect("open formatted volume");
    let listing = vol.read_dir(DirId::ROOT).expect("list root");
    assert_eq!(listing.max, DIR_MAX_ENTRIES);
    assert_eq!(listing.used, 0);
    assert!(listing.entries.is_empty());
}

#[test]
fn test_create_dir_and_put_efe_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("rw.asr.img");
    let size = 256 * 1024;
    format_asr_image(&path, size, &EnsoniqName::new("RWTEST"), Force::NO).expect("format");

    let mut vol = Volume::open_rw(&path).expect("open rw");
    let lib = vol
        .create_dir(DirId::ROOT, &EnsoniqName::new("LIB"))
        .expect("create LIB");

    let efe = dir.path().join("TONE.efe");
    write_minimal_efe(&efe, "TONE", 0x03, 0xBEEF_0000, 2);

    let slot = vol
        .put_efe(lib, &EnsoniqName::new("TONE"), &efe)
        .expect("put efe");
    assert_eq!(slot, 1, "slot 0 is parent link in subdirectory");

    let listing = vol.read_dir(lib).expect("list LIB");
    assert_eq!(listing.used, 1);
    assert_eq!(listing.entries[0].name.as_str(), "TONE");

    let out = dir.path().join("out.efe");
    vol.extract_efe(lib, slot, &out).expect("extract roundtrip");

    let data = fs::read(&out).expect("read extracted");
    assert_eq!(data.len(), BLOCK + 2 * BLOCK);
    assert_eq!(&data[BLOCK..BLOCK + 4], &0xBEEF_0000u32.to_be_bytes());
    assert_eq!(&data[BLOCK + BLOCK..BLOCK + BLOCK + 4], &0xBEEF_0001u32.to_be_bytes());
}

#[test]
fn test_put_efe_fails_when_directory_full() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("full.asr.img");
    // Enough room for many files but we will fill slots first.
    format_asr_image(&path, 512 * 1024, &EnsoniqName::new("FULL"), Force::NO).expect("format");

    let mut vol = Volume::open_rw(&path).expect("open rw");
    let root = DirId::ROOT;

    for i in 0..DIR_MAX_ENTRIES {
        let name = format!("F{i:02}");
        let efe = dir.path().join(format!("{name}.efe"));
        write_minimal_efe(&efe, &name, 0x03, 0x1000 + i as u32, 1);
        vol.put_efe(root, &EnsoniqName::new(&name), &efe)
            .expect("put while room");
    }

    let listing = vol.read_dir(root).expect("list");
    assert_eq!(listing.used, DIR_MAX_ENTRIES);

    let extra = dir.path().join("EXTRA.efe");
    write_minimal_efe(&extra, "EXTRA", 0x03, 0xFFFF, 1);
    let err = vol
        .put_efe(root, &EnsoniqName::new("EXTRA"), &extra)
        .expect_err("directory full");
    assert!(matches!(err, VolumeError::DirectoryFull));
}

#[test]
fn test_format_refuses_insufficient_host_space() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("small.asr.img");
    const SIZE: u64 = 256 * 1024;
    let err = format_asr_image_with_available(
        &path,
        SIZE,
        &EnsoniqName::new("NOSPACE"),
        Force::NO,
        Some(SIZE - 1),
    )
    .expect_err("should refuse when host cannot hold image");
    assert!(matches!(err, FormatError::InsufficientHostSpace { .. }));
}

#[test]
fn test_capacity_warns_above_2gib_refuses_above_8gib_without_force() {
    const GIB: u64 = 1024 * 1024 * 1024;
    assert_eq!(classify_capacity(GIB), CapacityClass::Recommended);
    assert_eq!(classify_capacity(2 * GIB), CapacityClass::Recommended);
    assert_eq!(classify_capacity(2 * GIB + 1), CapacityClass::WarnLarge);
    assert_eq!(classify_capacity(8 * GIB), CapacityClass::WarnLarge);
    assert_eq!(classify_capacity(8 * GIB + 1), CapacityClass::RefuseOrConfirm);

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("huge.asr.img");
    let err =
        format_asr_image(&path, 9 * GIB, &EnsoniqName::new("HUGE"), Force::NO).expect_err(">8GiB");
    assert!(matches!(err, FormatError::CapacityRefused));

    let path2 = dir.path().join("big-ok.asr.img");
    // We only test policy acceptance — image stays tiny on disk is NOT what we want;
    // force allows the call; still need host space. Use small size with force for Refuse class:
    // Policy is evaluated on requested size, not file creation when testing classify only above.
    // For integration: 9 GiB would allocate — skip full allocation in CI by checking error only.
    let _ = path2;
    assert_eq!(DEFAULT_FORMAT_SIZE_BYTES, 2 * GIB);
}