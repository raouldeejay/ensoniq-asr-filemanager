//! Placing and creating ZuluSCSI images: ids follow the firmware, nothing half-written is left.

use ensiq_core::{
    audit_zulu_images, create_zulu_hd_image, format_asr_image, inspect_layout,
    place_asr_image_on_card, EnsoniqName, Force, Volume, ZuluCard, ZuluCreateError,
    ZuluCreateOptions,
};
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn source_image(dir: &Path) -> PathBuf {
    let img = dir.join("library.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    img
}

fn card(dir: &Path) -> PathBuf {
    let card = dir.join("card");
    fs::create_dir_all(&card).expect("card");
    fs::write(card.join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    card
}

#[test]
fn test_firmware_takes_one_character_after_hd_as_the_scsi_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    fs::write(card.join("HD01.img"), b"").expect("a");
    fs::write(card.join("HD12.img"), b"").expect("b");
    let found = ZuluCard::open(&card).expect("open");
    let ids: Vec<(String, u8)> = found
        .images()
        .iter()
        .map(|i| (i.path.file_name().unwrap().to_string_lossy().into_owned(), i.id))
        .collect();
    assert!(ids.contains(&("HD01.img".into(), 0)), "{ids:?}");
    assert!(ids.contains(&("HD12.img".into(), 1)), "{ids:?}");
}

#[test]
fn test_place_refuses_an_id_another_image_on_the_card_already_claims() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    fs::write(card.join("HD1-LIBRARY.img"), b"keep").expect("existing");
    let src = source_image(dir.path());
    let err = place_asr_image_on_card(&card, &src, 1, "LIBRARY").unwrap_err();
    assert!(matches!(err, ZuluCreateError::IdTaken { id: 1, .. }), "{err:?}");
    assert!(!card.join("HD1.img").exists());
    assert_eq!(fs::read(card.join("HD1-LIBRARY.img")).unwrap(), b"keep");
}

#[test]
fn test_place_repairs_the_copy_and_leaves_the_source_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    let src = source_image(dir.path());
    let mut file = OpenOptions::new().write(true).open(&src).expect("open");
    file.seek(SeekFrom::Start(4 * 512 + 510)).expect("seek");
    file.write_all(&[0, 0]).expect("break");
    drop(file);
    let before = fs::read(&src).expect("read");
    assert!(!inspect_layout(&Volume::open(&src).unwrap()).unwrap().readable);

    let report = place_asr_image_on_card(&card, &src, 1, "LIBRARY").expect("place");
    assert!(report.repaired);
    assert_eq!(fs::read(&src).unwrap(), before, "source changed");
    let placed = Volume::open(&card.join("HD1.img")).expect("open copy");
    assert!(inspect_layout(&placed).unwrap().readable);
    let names: Vec<_> = fs::read_dir(&card)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| n == "HD1.img" || n == "zuluscsi.ini"), "{names:?}");
}

#[test]
fn test_failed_place_leaves_no_image_for_the_firmware_to_mount() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    let src = dir.path().join("not-a-disk.img");
    fs::write(&src, vec![7u8; 1024 * 1024]).expect("junk");
    assert!(place_asr_image_on_card(&card, &src, 1, "LIBRARY").is_err());
    let names: Vec<_> = fs::read_dir(&card)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["zuluscsi.ini".to_string()]);
}

#[test]
fn test_create_hd_never_truncates_an_existing_image() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    fs::write(card.join("HD1.img"), b"precious").expect("existing");
    let opts = ZuluCreateOptions {
        format_image: false,
        force: Force::NO,
        label: EnsoniqName::new("LIBRARY"),
        seed_default_dirs: false,
    };
    let err = create_zulu_hd_image(&card, 1, 1024 * 1024, &opts).unwrap_err();
    assert!(matches!(err, ZuluCreateError::ImageExists(_)), "{err:?}");
    assert_eq!(fs::read(card.join("HD1.img")).unwrap(), b"precious");
}

#[test]
fn test_audit_flags_two_images_claiming_one_id_and_an_unreadable_layout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    let good = card.join("HD1.img");
    format_asr_image(&good, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let other = card.join("HD1-OTHER.img");
    fs::copy(&good, &other).expect("copy");
    let mut file = OpenOptions::new().write(true).open(&other).expect("open");
    file.seek(SeekFrom::Start(4 * 512 + 510)).expect("seek");
    file.write_all(&[0, 0]).expect("break");
    drop(file);

    let found = ZuluCard::open(&card).expect("open");
    let notes = audit_zulu_images(found.images());
    let text: Vec<String> = notes.iter().flat_map(|n| n.messages.clone()).collect();
    assert!(text.iter().any(|m| m.contains("also claims SCSI id 1")), "{text:?}");
    assert!(text.iter().any(|m| m.contains("cannot read this disk")), "{text:?}");
}

#[test]
fn test_ini_ignores_semicolon_comments_when_setting_keys() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    fs::write(card.join("zuluscsi.ini"), "[SCSI]\n;EnableSCSI2 = 0\n").expect("ini");
    let src = source_image(dir.path());
    place_asr_image_on_card(&card, &src, 1, "LIBRARY").expect("place");
    let ini = fs::read_to_string(card.join("zuluscsi.ini")).unwrap();
    assert!(ini.contains(";EnableSCSI2 = 0"), "{ini}");
    assert!(ini.lines().any(|l| l.trim() == "EnableSCSI2 = 1"), "{ini}");
}

#[test]
fn test_place_checks_free_space_before_copying_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    let card = card(dir.path());
    let src = dir.path().join("huge.img");
    fs::File::create(&src).unwrap().set_len(1 << 46).expect("sparse");
    let err = place_asr_image_on_card(&card, &src, 1, "LIBRARY").unwrap_err();
    assert!(matches!(err, ZuluCreateError::NoRoom { .. }), "{err:?}");
    assert!(err.to_string().contains("free"), "{err}");
    let names: Vec<_> = fs::read_dir(&card)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["zuluscsi.ini".to_string()]);
}
