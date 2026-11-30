//! CLI smoke tests (`assert_cmd` + synthetic volumes).

use assert_cmd::Command;
use ensiq_core::{format_asr_image, DirId, EnsoniqName, Force, Volume};
use predicates::prelude::*;
use std::path::Path;

const BLOCK: usize = 512;
const DIR_ENTRY: usize = 26;

fn minimal_raw_asr_volume_with_bank_at_slot5(path: &Path) {
    let blocks = 8usize;
    let mut img = vec![0u8; blocks * BLOCK];
    let b1 = &mut img[BLOCK..2 * BLOCK];
    b1[0x26] = b'I';
    b1[0x27] = b'D';
    b1[30] = 0xFF;
    b1[31..38].copy_from_slice(b"TESTVOL");
    img[2 * BLOCK..2 * BLOCK + 4].copy_from_slice(&200u32.to_be_bytes());
    let fat = &mut img[5 * BLOCK..6 * BLOCK];
    for i in 0..8 {
        let off = i * 3;
        fat[off + 2] = 1;
    }
    fat[510] = b'F';
    fat[511] = b'B';

    let bank = pack_dir_entry(0x04, "MYBANK", 1, 1, 40);
    plant_root_dir_slot(&mut img, 5, &bank);

    std::fs::write(path, &img).expect("write img");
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
    raw[2..2 + name_bytes.len()].copy_from_slice(name_bytes);
    for b in &mut raw[2 + name_bytes.len()..14] {
        *b = b' ';
    }
    raw[14..16].copy_from_slice(&size_blocks.to_be_bytes());
    raw[16..18].copy_from_slice(&contiguous_blocks.to_be_bytes());
    raw[18..22].copy_from_slice(&first_block.to_be_bytes());
    raw
}

fn plant_root_dir_slot(img: &mut [u8], slot: u8, entry: &[u8; DIR_ENTRY]) {
    let off = 3 * BLOCK + (slot as usize) * DIR_ENTRY;
    img[off..off + DIR_ENTRY].copy_from_slice(entry);
}

fn ensiq() -> Command {
    Command::cargo_bin("ensiq").unwrap()
}

#[test]
fn help_exits_zero() {
    ensiq().arg("--help").assert().success();
}

#[test]
fn vol_format_then_ls_empty_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("vol.img");

    ensiq()
        .args([
            "vol",
            "format",
            img.to_str().expect("utf8"),
            "--size",
            "262144",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("formatted"));

    ensiq()
        .args(["vol", "ls", img.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("used 0/38"));
}

#[test]
fn vol_boot_meta_and_ls_show_slot5_presentation_badge() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("slot5.img");
    minimal_raw_asr_volume_with_bank_at_slot5(&img);

    ensiq()
        .args(["vol", "boot-meta", img.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("#5 presentation"));

    ensiq()
        .args(["vol", "ls", img.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("#5 presentation"));
}

#[test]
fn zulu_list_reports_hd_images() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    std::fs::write(root.join("HD0.img"), b"").expect("hd0");

    ensiq()
        .args(["zulu", "list", root.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("HD0.img"));
}

#[test]
fn zulu_create_hd_and_open_raw() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = dir.path().join("card");
    std::fs::create_dir(&card).expect("mkdir");
    std::fs::write(card.join("zuluscsi.ini"), "[]").expect("ini");

    ensiq()
        .args([
            "zulu",
            "create-hd",
            card.to_str().expect("utf8"),
            "--id",
            "0",
            "--size",
            "262144",
        ])
        .assert()
        .success();

    let hd0 = card.join("HD0.img");
    assert!(hd0.is_file());

    ensiq()
        .args(["open", hd0.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("volume"));

    let vol = Volume::open(&hd0).expect("open");
    vol.read_dir(DirId::ROOT).expect("list");
}

#[test]
fn vol_json_boot_meta() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("json.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("J"), Force::NO).expect("fmt");

    ensiq()
        .args(["--json", "vol", "boot-meta", img.to_str().expect("utf8")])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"presentation_badge\""));
}