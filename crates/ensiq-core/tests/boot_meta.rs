//! Boot metadata, root slot #5, Zulu create/export.

use ensiq_core::{
    audit_zulu_images, create_zulu_hd_image, export_zulu_card,
    format_asr_image, Advisory, CapacityClass, DirId, EnsoniqName, FileType, Force, Volume,
    ZuluCard, ZuluCreateOptions, DEFAULT_FORMAT_SIZE_BYTES,
};
use std::fs;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 512;
const DIR_ENTRY: usize = 26;

fn minimal_raw_asr_volume_image() -> Vec<u8> {
    let blocks = 6usize;
    let mut img = vec![0u8; blocks * BLOCK];
    let b1 = &mut img[BLOCK..2 * BLOCK];
    b1[0x26] = b'I';
    b1[0x27] = b'D';
    b1[30] = 0xFF;
    b1[31..38].copy_from_slice(b"TESTVOL");
    img[2 * BLOCK..2 * BLOCK + 4].copy_from_slice(&100u32.to_be_bytes());
    let fat = &mut img[5 * BLOCK..6 * BLOCK];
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
    raw[2..2 + name_bytes.len()].copy_from_slice(name_bytes);
    for b in &mut raw[2 + name_bytes.len()..14] {
        *b = b' ';
    }
    raw[14..16].copy_from_slice(&size_blocks.to_be_bytes());
    raw[16..18].copy_from_slice(&contiguous_blocks.to_be_bytes());
    raw[18..22].copy_from_slice(&first_block.to_be_bytes());
    raw
}

fn plant_root_dir_slot(img: &mut [u8], slot: usize, entry: &[u8; DIR_ENTRY]) {
    let root_off = 3 * BLOCK + slot * DIR_ENTRY;
    img[root_off..root_off + DIR_ENTRY].copy_from_slice(entry);
}

fn write_volume(path: &Path, mutate: impl FnOnce(&mut Vec<u8>)) {
    let mut img = minimal_raw_asr_volume_image();
    mutate(&mut img);
    fs::write(path, &img).expect("write volume");
}

#[test]
fn test_boot_meta_os_present_from_signature_and_dir_entry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("os-meta.img");

    write_volume(&path, |img| {
        img[2 * BLOCK + 28] = b'O';
        img[2 * BLOCK + 29] = b'S';
        img[2 * BLOCK + 4] = 3;
        img[2 * BLOCK + 5] = 53;
        img[2 * BLOCK + 6] = 1;
        img[2 * BLOCK + 7] = 50;
        let os = pack_dir_entry(0x01, "ASR-OS", 10, 10, 20);
        plant_root_dir_slot(img, 0, &os);
    });

    let vol = Volume::open(&path).expect("open");
    let meta = vol.boot_meta().expect("boot_meta");
    assert!(meta.os_present);
    assert_eq!(meta.disk_os_version, Some((3, 53)));
    assert_eq!(meta.rom_os_version, Some((1, 50)));
}

#[test]
fn test_boot_meta_os_present_dir_entry_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("os-dir-only.img");
    write_volume(&path, |img| {
        let os = pack_dir_entry(0x01, "ASR-OS", 5, 5, 6);
        plant_root_dir_slot(img, 0, &os);
    });

    let vol = Volume::open(&path).expect("open");
    let meta = vol.boot_meta().expect("boot_meta");
    assert!(meta.os_present);
    assert_eq!(meta.disk_os_version, None);
}

#[test]
fn test_boot_meta_root_slot5_bank_advisory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("slot5-bank.img");
    write_volume(&path, |img| {
        let bank = pack_dir_entry(0x04, "SESSION", 8, 8, 30);
        plant_root_dir_slot(img, 5, &bank);
    });

    let vol = Volume::open(&path).expect("open");
    let meta = vol.boot_meta().expect("boot_meta");
    let slot5 = meta.root_slot5.as_ref().expect("slot5");
    assert_eq!(slot5.name.as_str(), "SESSION");
    assert_eq!(slot5.file_type, FileType::Bank);
    assert!(slot5.is_presentation_slot);
    assert_eq!(meta.presentation.index, 5);
    assert_eq!(
        meta.presentation.role,
        ensiq_core::PresentationRole::PostLoadPrompt
    );
    assert_eq!(meta.presentation.badge_label(), "#5 presentation");
    assert!(!meta.presentation.ensoniq_macro_autoload);
    assert!(
        meta.advisories
            .iter()
            .any(|a| matches!(a, Advisory::RootSlot5NotMacro)),
        "bank at #5 should emit macro-autoload advisory"
    );
    assert!(
        meta.advisories
            .iter()
            .any(|a| matches!(a, Advisory::RootSlot5PresentationOccupied)),
        "bank at #5 is still a valuable post-load presentation"
    );

    let listing = vol.read_dir(DirId::ROOT).expect("list");
    let marked = listing
        .entries
        .iter()
        .find(|e| e.index == 5)
        .expect("slot5 in listing");
    assert!(marked.is_presentation_slot);
}

#[test]
fn test_boot_meta_root_slot5_macro_no_advisory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("slot5-macro.img");
    write_volume(&path, |img| {
        let mac = pack_dir_entry(0x09, "MACROFILE", 1, 1, 40);
        plant_root_dir_slot(img, 5, &mac);
    });

    let vol = Volume::open(&path).expect("open");
    let meta = vol.boot_meta().expect("boot_meta");
    assert_eq!(meta.root_slot5.unwrap().file_type, FileType::Macro);
    assert_eq!(
        meta.presentation.role,
        ensiq_core::PresentationRole::MacroAutoload
    );
    assert_eq!(meta.presentation.badge_label(), "#5 macro (boot)");
    assert!(meta.presentation.ensoniq_macro_autoload);
    assert!(
        !meta
            .advisories
            .iter()
            .any(|a| matches!(a, Advisory::RootSlot5NotMacro))
    );
}

#[test]
fn test_set_root_slot5_swaps_with_existing_bank() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("swap5.img");
    let size = 256 * 1024;
    format_asr_image(&path, size, &EnsoniqName::new("SWAP"), Force::NO).expect("format");

    let mut vol = Volume::open_rw(&path).expect("open rw");
    let bank_efe = dir.path().join("SESS.efe");
    write_minimal_efe(&bank_efe, "SESSION", 0x04, 0xAA00, 2);
    let inst_efe = dir.path().join("LEAD.efe");
    write_minimal_efe(&inst_efe, "LEAD", 0x03, 0xBB00, 1);

    let at3 = vol
        .put_efe(DirId::ROOT, &EnsoniqName::new("SESSION"), &bank_efe)
        .expect("put bank");
    assert_eq!(at3, 0);
    let at4 = vol
        .put_efe(DirId::ROOT, &EnsoniqName::new("LEAD"), &inst_efe)
        .expect("put inst");

    vol.set_root_slot5(DirId::ROOT, at3).expect("set slot5");

    let listing = vol.read_dir(DirId::ROOT).expect("list");
    let by_index: std::collections::HashMap<u8, _> =
        listing.entries.iter().map(|e| (e.index, e)).collect();
    assert_eq!(by_index.get(&5).unwrap().name.as_str(), "SESSION");
    assert_eq!(by_index.get(&5).unwrap().file_type, FileType::Bank);
    assert!(by_index.get(&5).unwrap().is_presentation_slot);

    // Easy switch: swap presentation bank with another root file, then clear #5.
    vol.swap_root_entries(5, at4).expect("swap presentation out");
    let after_swap = vol.read_dir(DirId::ROOT).expect("list2");
    let by2: std::collections::HashMap<u8, _> =
        after_swap.entries.iter().map(|e| (e.index, e)).collect();
    assert_eq!(by2.get(&5).unwrap().name.as_str(), "LEAD");
    vol.clear_root_slot5().expect("clear");
    assert!(vol.entry_at(DirId::ROOT, 5).is_err());
}

fn write_minimal_efe(path: &Path, name: &str, file_type: u8, payload_tag: u32, blocks: usize) {
    let mut out = fs::File::create(path).expect("create efe");
    let mut header = [0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {} ", name);
    let lb = label.as_bytes();
    let n = lb.len().min(0x2D);
    header[2..2 + n].copy_from_slice(&lb[..n]);
    header[0x32] = file_type;
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).expect("header");
    for i in 0..blocks {
        let mut blk = [0u8; BLOCK];
        blk[..4].copy_from_slice(&(payload_tag + i as u32).to_be_bytes());
        out.write_all(&blk).expect("payload");
    }
}

#[test]
fn test_create_zulu_hd_image_rejects_id_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("HD4"),
        seed_default_dirs: false,
    };
    let err = create_zulu_hd_image(dir.path(), 3, DEFAULT_FORMAT_SIZE_BYTES, &opts)
        .expect_err("id 3 must be rejected");
    assert!(
        err.to_string().contains("3"),
        "error should mention SCSI ID 3: {err}"
    );
}

#[test]
fn test_create_zulu_hd_image_capacity_refused_above_8gib() {
    let dir = tempfile::tempdir().expect("tempdir");
    let huge = 8 * 1024 * 1024 * 1024 + 512;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("BIG"),
        seed_default_dirs: false,
    };
  create_zulu_hd_image(dir.path(), 4, huge, &opts).expect_err("must refuse without force");
}

#[test]
fn test_create_zulu_hd_image_formats_hd4() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    let size = 512 * 1024;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("LIBRARY"),
        seed_default_dirs: false,
    };
    let report = create_zulu_hd_image(dir.path(), 4, size, &opts).expect("create");
    assert_eq!(report.capacity_class, CapacityClass::Recommended);
    let img = dir.path().join("HD4.img");
    assert!(img.is_file());
    let vol = Volume::open(&img).expect("valid ensoniq volume");
    assert_eq!(vol.identity().expect("identity").device_id, 5);
    let card = ZuluCard::open(dir.path()).expect("card");
    assert_eq!(card.images().len(), 1);
    assert_eq!(card.images()[0].id, 4);
}

#[test]
fn test_create_zulu_card_writes_ini_and_formatted_hd() {
    let parent = tempfile::tempdir().expect("tempdir");
    let size = 512 * 1024;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("LIBRARY"),
        seed_default_dirs: false,
    };
    let (card, _) = ensiq_core::create_zulu_card(parent.path(), "CARD", 0, size, &opts).expect("card");
    assert!(card.join("zuluscsi.ini").is_file());
    let img = card.join("HD0.img");
    assert!(img.is_file());
    let vol = Volume::open(&img).expect("volume");
    let id = vol.identity().expect("identity");
    assert_eq!(id.device_id, 1);
    let label = String::from_utf8_lossy(&id.volume_label[..7]);
    assert_eq!(label.trim_end(), "LIBRARY");
    let again = ensiq_core::create_zulu_card(parent.path(), "CARD", 0, size, &opts);
    assert!(again.is_err());
}

#[test]
fn test_create_zulu_card_at_uses_the_chosen_directory() {
    let parent = tempfile::tempdir().expect("tempdir");
    let card = parent.path().join("SD");
    fs::create_dir(&card).expect("dir");
    let size = 512 * 1024;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("LIBRARY"),
        seed_default_dirs: false,
    };
    let (path, _) = ensiq_core::create_zulu_card_at(&card, 0, size, &opts).expect("card");
    assert_eq!(path, card);
    assert!(card.join("zuluscsi.ini").is_file());
    let vol = Volume::open(&card.join("HD0.img")).expect("volume");
    assert_eq!(vol.identity().expect("identity").device_id, 1);
}

#[test]
fn test_disk_facts_report_size_and_free_blocks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("lib.img");
    let size = 256 * 1024;
    format_asr_image(&img, size, &EnsoniqName::new("LIBRARY"), Force::NO).expect("fmt");
    let vol = Volume::open(&img).expect("open");
    let facts = vol.disk_facts().expect("facts");
    assert_eq!(facts.size_bytes, size);
    assert_eq!(facts.total_blocks, 512);
    assert_eq!(facts.free_blocks, 512 - 9);
}

#[test]
fn test_place_asr_image_sets_scsi_id_label_and_card_ini() {
    let card = tempfile::tempdir().expect("card");
    fs::write(card.path().join("zuluscsi.ini"), "[SCSI]\n#EnableSCSI2 = 1\n").expect("ini");
    let src_dir = tempfile::tempdir().expect("src");
    let src = src_dir.path().join("made.img");
    format_asr_image(&src, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("fmt");
    let report = ensiq_core::place_asr_image_on_card(card.path(), &src, 4, "STUDIO").expect("place");
    assert_eq!(report.scsi_id, 4);
    assert_eq!(report.device_id, 5);
    assert!(report.contiguous);
    let vol = Volume::open(&card.path().join("HD4.img")).expect("volume");
    let id = vol.identity().expect("identity");
    assert_eq!(id.device_id, 5);
    assert_eq!(String::from_utf8_lossy(&id.volume_label[..7]).trim_end(), "STUDIO");
    let ini = fs::read_to_string(card.path().join("zuluscsi.ini")).expect("read ini");
    for key in [
        "SelectionDelay = 255",
        "Quirks = 0",
        "EnableUnitAttention = 0",
        "EnableSCSI2 = 1",
        "EnableSelLatch = 0",
        "MapLunsToIDs = 0",
        "EnableParity = 1",
        "Type = 0",
        "BlockSize = 512",
        "SectorsPerTrack = 0",
        "HeadsPerCylinder = 0",
    ] {
        assert!(ini.lines().any(|line| line.trim() == key), "{key} missing:\n{ini}");
    }
    let again = ensiq_core::place_asr_image_on_card(card.path(), &src, 3, "STUDIO");
    assert!(again.is_err());
}

#[test]
fn test_audit_flags_shared_label_and_wrong_device() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("zuluscsi.ini"), "[SCSI]\n").expect("ini");
    let size = 256 * 1024;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("LIBRARY"),
        seed_default_dirs: false,
    };
    create_zulu_hd_image(dir.path(), 0, size, &opts).expect("hd0");
    create_zulu_hd_image(dir.path(), 1, size, &opts).expect("hd1");
    let mut vol = Volume::open_rw(&dir.path().join("HD1.img")).unwrap();
    vol.set_volume_identity(0, &EnsoniqName::new("LIBRARY")).unwrap();
    let card = ZuluCard::open(dir.path()).unwrap();
    let notes = audit_zulu_images(card.images());
    let hd0 = notes.iter().find(|n| n.scsi_id == 0).unwrap();
    let hd1 = notes.iter().find(|n| n.scsi_id == 1).unwrap();
    assert!(hd0.messages.iter().any(|m| m.contains("also on")));
    assert!(hd0.messages.iter().all(|m| !m.contains("does not match")));
    assert!(hd1.messages.iter().any(|m| m.contains("does not match")));
    assert!(hd1.messages.iter().any(|m| m.contains("also on")));
}

#[test]
fn test_export_zulu_card_copies_layout() {
    let src = tempfile::tempdir().expect("tempdir");
    let dst = tempfile::tempdir().expect("tempdir2");
    fs::write(src.path().join("zuluscsi.ini"), "[SCSI]\nDevice = 0\n").expect("ini");
    let size = 256 * 1024;
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force::NO,
        label: EnsoniqName::new("HD0"),
        seed_default_dirs: false,
    };
    create_zulu_hd_image(src.path(), 0, size, &opts).expect("create hd0");

    export_zulu_card(src.path(), dst.path()).expect("export");
    assert!(dst.path().join("zuluscsi.ini").is_file());
    assert!(dst.path().join("HD0.img").is_file());
    let ini = fs::read_to_string(dst.path().join("zuluscsi.ini")).expect("read ini");
    assert!(ini.contains("Device"));

    let vol = Volume::open(&dst.path().join("HD0.img")).expect("exported img mounts");
    let _ = vol.read_dir(DirId::ROOT).expect("list");
}

#[test]
fn test_boot_advisories_for_slot5_unit() {
    let bank = Advisory::from_root_slot5(Some(FileType::Bank));
    assert_eq!(bank.len(), 2);
    assert!(bank
        .iter()
        .any(|a| matches!(a, Advisory::RootSlot5PresentationOccupied)));
    assert!(bank
        .iter()
        .any(|a| matches!(a, Advisory::RootSlot5NotMacro)));
    let mac = Advisory::from_root_slot5(Some(FileType::Macro));
    assert!(mac.is_empty());
}
#[test]
fn test_boot_meta_signature_alone_is_not_an_operating_system() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("os-sig-only.img");
    write_volume(&path, |img| {
        img[2 * BLOCK + 28] = b'O';
        img[2 * BLOCK + 29] = b'S';
    });
    let vol = Volume::open(&path).expect("open");
    assert!(!vol.boot_meta().expect("boot_meta").os_present);
}

#[test]
fn test_boot_meta_asr_os_file_type_counts_as_operating_system() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("os-asr.img");
    write_volume(&path, |img| {
        let os = pack_dir_entry(0x20, "ASR-10 OS", 5, 5, 6);
        plant_root_dir_slot(img, 0, &os);
    });
    let vol = Volume::open(&path).expect("open");
    assert!(vol.boot_meta().expect("boot_meta").os_present);
}
