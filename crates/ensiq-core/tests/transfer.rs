//! Host import, recursive disk copy, catalog names, and directory sort.

use ensiq_core::{
    catalog_name, copy_disk_entries, format_asr_image, import_host_path, remove_disk_entries,
    sort_directory_by_name, unique_catalog_name, CopyOpts, DirId, EnsoniqName, FileType, FolderDepth,
    Force, Volume, ASR_MAX_FOLDER_DEPTH, EPS_MAX_FOLDER_DEPTH, BLOCK_SIZE,
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

fn write_efe(path: &Path, name: &str, file_type: u8) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("dir");
    }
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {name} ");
    let bytes = label.as_bytes();
    header[2..2 + bytes.len().min(0x2D)].copy_from_slice(&bytes[..bytes.len().min(0x2D)]);
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = file_type;
    header[0x34] = 0;
    header[0x35] = 1;
    header[0x36] = 0;
    header[0x37] = 1;
    let mut f = File::create(path).expect("efe");
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();
}

#[test]
fn test_catalog_name_prefers_giebler_header_and_caps_at_12() {
    let mut header = [0u8; 64];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let line = b"Eps File:        SOUNDS  1- 8EXTRA";
    header[2..2 + line.len()].copy_from_slice(line);
    let name = catalog_name(&header, "ignored.efe");
    assert_eq!(name, "SOUNDS  1- 8");
    assert!(name.chars().count() <= 12);
}

#[test]
fn test_catalog_name_falls_back_to_filename_stem() {
    let name = catalog_name(&[], "piano patch.efa");
    assert_eq!(name, "PIANO PATCH");
}

#[test]
fn test_catalog_name_keeps_star_and_plus_from_factory_names() {
    assert_eq!(catalog_name(&[], "MOVE ME*8MB.efe"), "MOVE ME*8MB");
    assert_eq!(catalog_name(&[], "STBS+HITS 1-.efe"), "STBS+HITS 1-");
}

#[test]
fn test_unique_catalog_name_adds_suffix_inside_12_chars() {
    let mut taken = HashSet::new();
    let first = unique_catalog_name(&mut taken, "PIANO").unwrap();
    let second = unique_catalog_name(&mut taken, "PIANO").unwrap();
    assert_eq!(first, "PIANO");
    assert_eq!(second, "PIANO~1");
    assert!(second.chars().count() <= 12);
}

#[test]
fn test_folder_depth_limits_are_asr_11_and_eps_5() {
    assert_eq!(ASR_MAX_FOLDER_DEPTH, 11);
    assert_eq!(EPS_MAX_FOLDER_DEPTH, 5);
}

#[test]
fn test_import_host_folder_stops_past_max_depth_and_copies_the_rest() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("dst.img");
    format_asr_image(&img, 512 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let host = td.path().join("host");
    write_efe(&host.join("A.efe"), "ALPHA", FileType::Instrument.as_u8());
    write_efe(
        &host.join("NEST").join("INNER").join("DEEP.efe"),
        "DEEP",
        FileType::Instrument.as_u8(),
    );
    write_efe(
        &host.join("NEST").join("SHALLOW.efe"),
        "SHALLOW",
        FileType::Instrument.as_u8(),
    );

    let mut vol = Volume::open_rw(&img).unwrap();
    let file_report = import_host_path(&mut vol, DirId::ROOT, &host.join("A.efe"), 0, 1).unwrap();
    let nest_report = import_host_path(&mut vol, DirId::ROOT, &host.join("NEST"), 0, 1).unwrap();
    assert_eq!(file_report.copied, 1);
    assert!(nest_report.copied >= 2, "folder and the file inside it");
    assert!(
        nest_report.notes.iter().any(|n| n.reason.contains("depth")),
        "deeper folder should be named in notes: {:?}",
        nest_report.notes
    );

    let root = vol.read_dir(DirId::ROOT).unwrap();
    assert!(root.entries.iter().any(|e| e.name.as_str() == "ALPHA"));
    assert!(root.entries.iter().any(|e| e.name.as_str() == "NEST"));
    let nest_id = vol.open_dir(DirId::ROOT, &EnsoniqName::new("NEST")).unwrap();
    let inside = vol.read_dir(nest_id).unwrap();
    assert!(inside.entries.iter().any(|e| e.name.as_str() == "SHALLOW"));
    assert!(inside.entries.iter().all(|e| e.name.as_str() != "INNER"));
}

#[test]
fn test_copy_disk_directory_is_recursive() {
    let td = tempfile::tempdir().unwrap();
    let src_path = td.path().join("src.img");
    let dst_path = td.path().join("dst.img");
    format_asr_image(&src_path, 512 * 1024, &EnsoniqName::new("SRC"), Force::NO).unwrap();
    format_asr_image(&dst_path, 512 * 1024, &EnsoniqName::new("DST"), Force::NO).unwrap();

    let tone = td.path().join("TONE.efe");
    write_efe(&tone, "TONE", FileType::Instrument.as_u8());
    let mut src = Volume::open_rw(&src_path).unwrap();
    let folder = src.create_dir(DirId::ROOT, &EnsoniqName::new("KIT")).unwrap();
    src.put_efe(folder, &EnsoniqName::new("TONE"), &tone).unwrap();
    let kit_slot = src
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "KIT")
        .unwrap()
        .index;

    let mut dst = Volume::open_rw(&dst_path).unwrap();
    let report = copy_disk_entries(
        &src,
        DirId::ROOT,
        &[kit_slot],
        &mut dst,
        DirId::ROOT,
        &[],
        &[],
        FolderDepth {
            current: 0,
            max: ASR_MAX_FOLDER_DEPTH,
        },
        CopyOpts::default(),
    )
    .unwrap();
    assert_eq!(report.copied, 2);

    let root = dst.read_dir(DirId::ROOT).unwrap();
    assert!(root.entries.iter().any(|e| e.name.as_str() == "KIT"));
    let kit_id = dst.open_dir(DirId::ROOT, &EnsoniqName::new("KIT")).unwrap();
    let inside = dst.read_dir(kit_id).unwrap();
    assert!(inside.entries.iter().any(|e| e.name.as_str() == "TONE"));
}

#[test]
fn test_sort_root_by_name_keeps_slot_5() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("sort.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("X.efe");
    write_efe(&tone, "X", FileType::Instrument.as_u8());
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("ZEBRA"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("ALPHA"), &tone).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("HOLD"), &tone).unwrap();
    let hold = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "HOLD")
        .unwrap()
        .index;
    vol.set_root_slot5(DirId::ROOT, hold).unwrap();

    sort_directory_by_name(&mut vol, DirId::ROOT, &[]).unwrap();
    let listing = vol.read_dir(DirId::ROOT).unwrap();
    let slot5 = listing.entries.iter().find(|e| e.index == 5).unwrap();
    assert_eq!(slot5.name.as_str(), "HOLD");
    let others: Vec<_> = listing
        .entries
        .iter()
        .filter(|e| e.index != 5)
        .map(|e| e.name.as_str())
        .collect();
    let mut sorted = others.clone();
    sorted.sort();
    assert_eq!(others, sorted);
}

#[test]
fn test_remove_file_and_folder_from_disk() {
    let td = tempfile::tempdir().unwrap();
    let img = td.path().join("rm.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = td.path().join("T.efe");
    write_efe(&tone, "T", FileType::Instrument.as_u8());
    let mut vol = Volume::open_rw(&img).unwrap();
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("KEEP"), &tone).unwrap();
    let folder = vol.create_dir(DirId::ROOT, &EnsoniqName::new("GONE")).unwrap();
    vol.put_efe(folder, &EnsoniqName::new("INSIDE"), &tone).unwrap();
    let gone = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "GONE")
        .unwrap()
        .index;

    remove_disk_entries(&mut vol, DirId::ROOT, &[gone]).unwrap();
    let listing = vol.read_dir(DirId::ROOT).unwrap();
    assert!(listing.entries.iter().any(|e| e.name.as_str() == "KEEP"));
    assert!(listing.entries.iter().all(|e| e.name.as_str() != "GONE"));
    assert!(listing.entries.iter().all(|e| e.name.as_str() != "INSIDE"));
}
