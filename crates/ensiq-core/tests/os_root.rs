//! Install ASR OS onto root from user EFA/image sources.

use ensiq_core::{
    format_asr_image, install_os_on_root, patch_os_block_on_file, DirId, EnsoniqName, FileType,
    Force, Volume, DEFAULT_FORMAT_SIZE_BYTES,
};
use std::fs::File;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;

fn write_minimal_efe(path: &Path, name: &str, file_type: u8, blocks: usize) {
    let mut out = File::create(path).expect("create efe");
    let mut header = [0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x32] = file_type;
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).expect("header");
    for _ in 0..blocks {
        out.write_all(&[0u8; BLOCK]).expect("blk");
    }
}

#[test]
fn test_install_os_on_root_from_efa_puts_operating_system_at_slot_zero() {
    let dir = tempfile::tempdir().expect("tempdir");
    let vol_path = dir.path().join("target.img");
    format_asr_image(
        &vol_path,
        DEFAULT_FORMAT_SIZE_BYTES.min(512 * 1024),
        &EnsoniqName::new("OSDISK"),
        Force::NO,
    )
    .expect("format");

    let os_efa = dir.path().join("ASR353OS.efa");
    write_minimal_efe(&os_efa, "ASR-OS", 0x01, 4);

    let mut vol = Volume::open_rw(&vol_path).expect("open");
    install_os_on_root(&mut vol, &os_efa).expect("install");

    let listing = vol.read_dir(DirId::ROOT).expect("list");
    assert!(!listing.entries.is_empty());
    let os = listing
        .entries
        .iter()
        .find(|e| e.file_type == FileType::OperatingSystem)
        .expect("OS entry on root");
    assert_eq!(os.index, 0);
    assert_eq!(os.name.as_str(), "ASR-OS");

    let meta = vol.boot_meta().expect("boot_meta");
    assert!(meta.os_present);
    assert_eq!(meta.disk_os_version, Some((3, 53)));
}

#[test]
fn test_install_os_on_root_from_image_copies_versions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src_path = dir.path().join("donor.img");
    let dst_path = dir.path().join("fresh.img");

    format_asr_image(&src_path, 512 * 1024, &EnsoniqName::new("DONOR"), Force::NO)
        .expect("format donor");
    {
        let mut donor = Volume::open_rw(&src_path).expect("open donor");
        let os_efa = dir.path().join("os.efe");
        write_minimal_efe(&os_efa, "ASR-OS", 0x01, 2);
        donor
            .put_efe(DirId::ROOT, &EnsoniqName::new("ASR-OS"), &os_efa)
            .expect("put os");
        patch_os_block_on_file(&src_path, (3, 50), (1, 50)).expect("patch os block");
    }

    format_asr_image(&dst_path, 512 * 1024, &EnsoniqName::new("TARGET"), Force::NO)
        .expect("format target");
    let mut target = Volume::open_rw(&dst_path).expect("open target");
    install_os_on_root(&mut target, &src_path).expect("install from image");

    let meta = target.boot_meta().expect("meta");
    assert!(meta.os_present);
    assert_eq!(meta.disk_os_version, Some((3, 50)));
    assert_eq!(meta.rom_os_version, Some((1, 50)));
}
#[test]
fn test_install_replaces_an_asr_10_os_file_instead_of_adding_a_second() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("target.img");
    format_asr_image(&img, 512 * 1024, &EnsoniqName::new("TARGET"), Force::NO).expect("format");
    let first = dir.path().join("OLD.efe");
    write_minimal_efe(&first, "ASR-10 OS", 0x20, 4);
    let mut vol = Volume::open_rw(&img).expect("open");
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("ASR-10 OS"), &first).expect("put old");

    let next = dir.path().join("NEW.efa");
    write_minimal_efe(&next, "ASR-10 OS", 0x20, 6);
    install_os_on_root(&mut vol, &next).expect("install");

    let systems: Vec<_> = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .filter(|e| e.file_type.is_operating_system())
        .collect();
    assert_eq!(systems.len(), 1, "{systems:?}");
    assert_eq!(systems[0].index, 0);
    assert_eq!(systems[0].size_blocks, 6);
}
