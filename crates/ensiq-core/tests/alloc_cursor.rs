//! Sequential copies must not rescan the whole FAT from the data origin for every file.

use ensiq_core::{format_asr_image, DirId, EnsoniqName, Force, Volume};
use std::fs::File;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;

fn efe(path: &Path, blocks: u16) {
    let mut header = [0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = 3;
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    let mut f = File::create(path).unwrap();
    f.write_all(&header).unwrap();
    for _ in 0..blocks {
        f.write_all(&[0xABu8; BLOCK]).unwrap();
    }
}

#[test]
fn later_files_do_not_rescan_already_used_fat_entries() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("disk.img");
    format_asr_image(&img, 2 * 1024 * 1024, &EnsoniqName::new("FAST"), Force::NO).unwrap();
    let mut vol = Volume::open_rw(&img).unwrap();

    let big = td.path().join("big.efe");
    efe(&big, 500);
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("BIG"), &big)
        .unwrap();

    let tiny = td.path().join("tiny.efe");
    efe(&tiny, 1);
    vol.reset_fat_probe_count();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("NEXT"), &tiny)
        .unwrap();
    let probes = vol.fat_probe_count();
    // Cursor: a handful of FAT reads at the free tip.
    // Cold rescan would probe each of the 500 used blocks before the free run.
    assert!(
        probes < 40,
        "expected a short search after the used run, got {probes} FAT probes"
    );
}
