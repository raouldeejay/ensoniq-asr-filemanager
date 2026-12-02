//! A disk action must never change the data of a file it was not asked to touch.
//!
//! Background: an earlier allocator started handing out blocks at block 6, inside the
//! allocation table. Files written there were overwritten by later table updates.

use ensiq_core::{
    format_asr_image, inspect_layout, install_os_on_root, DirId, EnsoniqName, Force, Volume,
};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

const BLOCK: usize = 512;
const FAT_ENTRIES_PER_BLOCK: u32 = 170;

/// A Giebler `.efe` whose payload is a repeating, non-zero pattern unique to `seed`.
fn write_efe(path: &Path, file_type: u8, blocks: usize, seed: u8) {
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
    for b in 0..blocks {
        let block: Vec<u8> = (0..BLOCK)
            .map(|i| seed.wrapping_add((b * 7 + i) as u8) | 0x80)
            .collect();
        out.write_all(&block).expect("block");
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    image: PathBuf,
}

fn fixture(bytes: u64) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let image = dir.path().join("disk.img");
    format_asr_image(&image, bytes, &EnsoniqName::new("NOOVERWRITE"), Force::NO).expect("format");
    Fixture { dir, image }
}

impl Fixture {
    fn efe(&self, name: &str, file_type: u8, blocks: usize, seed: u8) -> PathBuf {
        let path = self.dir.path().join(name);
        write_efe(&path, file_type, blocks, seed);
        path
    }
}

/// Payload bytes of the entry as stored on the volume.
fn payload(vol: &Volume, dir: DirId, name: &str) -> Vec<u8> {
    let listing = vol.read_dir(dir).expect("list");
    let entry = listing
        .entries
        .iter()
        .find(|e| e.name.as_str() == name)
        .unwrap_or_else(|| panic!("{name} missing"));
    let out = tempfile::NamedTempFile::new().expect("tmp");
    vol.extract_efe(dir, entry.index, out.path()).expect("extract");
    let bytes = std::fs::read(out.path()).expect("read");
    bytes[BLOCK..].to_vec()
}

#[test]
fn files_start_after_the_allocation_table() {
    let fx = fixture(32 * 1024 * 1024);
    let total = (32u32 * 1024 * 1024) / BLOCK as u32;
    let first_data = 5 + total.div_ceil(FAT_ENTRIES_PER_BLOCK);

    let mut vol = Volume::open_rw(&fx.image).expect("open");
    for (i, name) in ["ONE", "TWO", "THREE"].iter().enumerate() {
        let src = fx.efe(name, 0x03, 5 + i, i as u8);
        vol.put_efe(DirId::ROOT, &EnsoniqName::new(*name), &src).expect("put");
    }
    vol.create_dir(DirId::ROOT, &EnsoniqName::new("FOLDER")).expect("mkdir");

    for entry in vol.read_dir(DirId::ROOT).expect("list").entries {
        assert!(
            entry.first_block >= first_data,
            "{} starts at block {} inside the table (data begins at {})",
            entry.name.as_str(),
            entry.first_block,
            first_data
        );
    }
}

#[test]
fn existing_files_survive_every_later_action() {
    let fx = fixture(32 * 1024 * 1024);
    let mut vol = Volume::open_rw(&fx.image).expect("open");

    let mut expected: Vec<(&str, DirId, Vec<u8>)> = Vec::new();
    for (i, (name, blocks)) in [("ALPHA", 9usize), ("BRAVO", 31), ("CHARLIE", 3)].iter().enumerate() {
        let src = fx.efe(name, 0x03, *blocks, 10 + i as u8);
        vol.put_efe(DirId::ROOT, &EnsoniqName::new(*name), &src).expect("put");
        expected.push((*name, DirId::ROOT, payload(&vol, DirId::ROOT, name)));
    }

    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("FOLDER")).expect("mkdir");
    let src = fx.efe("inner", 0x03, 12, 40);
    vol.put_efe(folder, &EnsoniqName::new("INNER"), &src).expect("put inner");
    expected.push(("INNER", folder, payload(&vol, folder, "INNER")));

    // A small OS first, then a much larger one while the files above sit behind it.
    let small_os = fx.efe("ASR100OS.efa", 0x01, 4, 70);
    install_os_on_root(&mut vol, &small_os).expect("small os");
    let large_os = fx.efe("ASR353OS.efa", 0x01, 120, 90);
    install_os_on_root(&mut vol, &large_os).expect("large os");

    for (i, name) in ["DELTA", "ECHO", "FOXTROT"].iter().enumerate() {
        let src = fx.efe(name, 0x03, 17 + i * 5, 100 + i as u8);
        vol.put_efe(DirId::ROOT, &EnsoniqName::new(*name), &src).expect("put more");
    }

    let delta = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "DELTA")
        .unwrap()
        .index;
    ensiq_core::remove_disk_entries(&mut vol, DirId::ROOT, &[delta]).expect("remove");
    let src = fx.efe("golf", 0x03, 40, 130);
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("GOLF"), &src).expect("put after remove");

    for (name, dir, before) in &expected {
        assert_eq!(&payload(&vol, *dir, name), before, "{name} changed on disk");
    }
    let health = inspect_layout(&vol).expect("health");
    assert!(health.readable, "{health:?}");
    assert_eq!(health.overlapping_files, 0, "{health:?}");
}

#[test]
fn a_larger_os_does_not_run_into_the_files_behind_the_old_one() {
    let fx = fixture(32 * 1024 * 1024);
    let mut vol = Volume::open_rw(&fx.image).expect("open");

    let small_os = fx.efe("ASR100OS.efa", 0x01, 4, 1);
    install_os_on_root(&mut vol, &small_os).expect("small os");

    let mut before = Vec::new();
    for (i, name) in ["X", "Y", "Z"].iter().enumerate() {
        let src = fx.efe(name, 0x03, 30, 20 + i as u8);
        vol.put_efe(DirId::ROOT, &EnsoniqName::new(*name), &src).expect("put");
        before.push((*name, payload(&vol, DirId::ROOT, name)));
    }

    let large_os = fx.efe("ASR353OS.efa", 0x01, 200, 2);
    install_os_on_root(&mut vol, &large_os).expect("large os");

    for (name, bytes) in &before {
        assert_eq!(&payload(&vol, DirId::ROOT, name), bytes, "{name} was overwritten");
    }
    let os = vol.read_dir(DirId::ROOT).unwrap().entries.into_iter()
        .find(|e| e.file_type.is_operating_system())
        .expect("os");
    assert_eq!(os.size_blocks, 200);
    assert_eq!(os.index, 0);
    assert_eq!(inspect_layout(&vol).unwrap().overlapping_files, 0);
}

#[test]
fn replacing_the_os_gives_the_old_blocks_back() {
    let fx = fixture(32 * 1024 * 1024);
    let mut vol = Volume::open_rw(&fx.image).expect("open");

    let os = fx.efe("ASR353OS.efa", 0x01, 50, 3);
    install_os_on_root(&mut vol, &os).expect("first install");
    let free_after_first = vol.disk_facts().unwrap().free_blocks;

    install_os_on_root(&mut vol, &os).expect("second install");
    assert_eq!(vol.disk_facts().unwrap().free_blocks, free_after_first);
}

#[test]
fn a_failed_os_install_keeps_the_old_os() {
    let fx = fixture(512 * 1024);
    let mut vol = Volume::open_rw(&fx.image).expect("open");

    let os = fx.efe("ASR353OS.efa", 0x01, 30, 4);
    install_os_on_root(&mut vol, &os).expect("install");
    let before = payload(&vol, DirId::ROOT, "ASR-OS");

    let too_big = fx.efe("ASR999OS.efa", 0x01, 3000, 5);
    assert!(install_os_on_root(&mut vol, &too_big).is_err());

    assert_eq!(payload(&vol, DirId::ROOT, "ASR-OS"), before);
    assert!(vol.boot_meta().unwrap().os_present);
}

#[test]
fn two_entries_sharing_blocks_are_reported() {
    let fx = fixture(32 * 1024 * 1024);
    {
        let mut vol = Volume::open_rw(&fx.image).expect("open");
        for (i, name) in ["ONE", "TWO"].iter().enumerate() {
            let src = fx.efe(name, 0x03, 8, i as u8);
            vol.put_efe(DirId::ROOT, &EnsoniqName::new(*name), &src).expect("put");
        }
    }
    let first_block_of_one = {
        let vol = Volume::open(&fx.image).expect("open");
        vol.read_dir(DirId::ROOT).unwrap().entries.iter()
            .find(|e| e.name.as_str() == "ONE").unwrap().first_block
    };
    // Point TWO (slot 1 of the root directory, block 3) at the blocks of ONE.
    let mut bytes = std::fs::read(&fx.image).unwrap();
    let entry = 3 * BLOCK + 26;
    bytes[entry + 18..entry + 22].copy_from_slice(&first_block_of_one.to_be_bytes());
    std::fs::write(&fx.image, bytes).unwrap();

    let vol = Volume::open(&fx.image).expect("open");
    let health = inspect_layout(&vol).expect("health");
    assert!(health.overlapping_files >= 1, "{health:?}");
    assert!(!health.readable);
}
