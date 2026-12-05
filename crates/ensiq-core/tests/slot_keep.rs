//! Copies keep each entry's slot when the destination slot is valid and free.
//! Banks name files by slot, so a copy that keeps slots keeps the bank paths true.

use ensiq_core::{
    copy_disk_entries, format_asr_image, remove_disk_entries, CopyOpts, DirId, EnsoniqName, Force,
    FolderDepth, Volume, ASR_MAX_FOLDER_DEPTH,
};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

const BLOCK: usize = 512;

fn write_efe(path: &Path, file_type: u8, blocks: usize) {
    let mut out = File::create(path).expect("create");
    let mut header = [0u8; BLOCK];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x32] = file_type;
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).unwrap();
    for _ in 0..blocks {
        out.write_all(&[0x55u8; BLOCK]).unwrap();
    }
}

fn disk(dir: &Path, name: &str) -> (PathBuf, Volume) {
    let path = dir.join(name);
    format_asr_image(&path, 8 * 1024 * 1024, &EnsoniqName::new(name), Force::NO).unwrap();
    let vol = Volume::open_rw(&path).unwrap();
    (path, vol)
}

fn slots(vol: &Volume, dir: DirId) -> Vec<(String, u8)> {
    let mut v: Vec<(String, u8)> = vol
        .read_dir(dir)
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.file_type != ensiq_core::FileType::ParentLink)
        .map(|e| (e.name.as_str().to_string(), e.index))
        .collect();
    v.sort();
    v
}

/// Source root: A at 0, hole at 1, C at 2, D at 3.
fn source_with_a_hole(dir: &Path) -> Volume {
    let (_, mut src) = disk(dir, "src.img");
    for name in ["A", "B", "C", "D"] {
        let efe = dir.join(format!("{name}.efe"));
        write_efe(&efe, 0x03, 2);
        src.put_efe(DirId::ROOT, &EnsoniqName::new(name), &efe).unwrap();
    }
    remove_disk_entries(&mut src, DirId::ROOT, &[1]).unwrap();
    src
}

fn copy_all(src: &Volume, dst: &mut Volume, dst_dir: DirId, indexes: &[u8]) {
    copy_disk_entries(
        src,
        DirId::ROOT,
        indexes,
        dst,
        dst_dir,
        &[],
        &[],
        FolderDepth { current: 0, max: ASR_MAX_FOLDER_DEPTH },
        CopyOpts { rewrite_banks: false, path_remap: None },
    )
    .unwrap();
}

#[test]
fn a_disk_copy_into_an_empty_root_keeps_every_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source_with_a_hole(tmp.path());
    let (_, mut dst) = disk(tmp.path(), "dst.img");

    copy_all(&src, &mut dst, DirId::ROOT, &[0, 2, 3]);

    assert_eq!(
        slots(&dst, DirId::ROOT),
        vec![("A".into(), 0), ("C".into(), 2), ("D".into(), 3)]
    );
}

#[test]
fn a_disk_copied_into_a_folder_keeps_slots_except_the_one_a_folder_cannot_hold() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source_with_a_hole(tmp.path());
    let (_, mut dst) = disk(tmp.path(), "dst.img");
    let folder = dst.create_dir(DirId::ROOT, &EnsoniqName::new("FLOPPY")).unwrap();

    copy_all(&src, &mut dst, folder, &[0, 2, 3]);

    // Slot 0 of a folder is the parent link, so A moves to the first free slot.
    assert_eq!(
        slots(&dst, folder),
        vec![("A".into(), 1), ("C".into(), 2), ("D".into(), 3)]
    );
}

#[test]
fn a_taken_slot_is_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source_with_a_hole(tmp.path());
    let (_, mut dst) = disk(tmp.path(), "dst.img");
    let other = tmp.path().join("other.efe");
    for name in ["X0", "X1", "X2"] {
        write_efe(&other, 0x03, 3);
        dst.put_efe(DirId::ROOT, &EnsoniqName::new(name), &other).unwrap();
    }

    // C wants slot 2, which X2 holds.
    copy_all(&src, &mut dst, DirId::ROOT, &[2]);

    let list = slots(&dst, DirId::ROOT);
    assert!(list.contains(&("X2".into(), 2)));
    assert!(list.contains(&("C".into(), 3)));
}

#[test]
fn copied_folders_keep_their_slot_and_the_slots_inside() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, mut src) = disk(tmp.path(), "src.img");
    let efe = tmp.path().join("f.efe");
    write_efe(&efe, 0x03, 2);
    src.put_efe(DirId::ROOT, &EnsoniqName::new("PAD"), &efe).unwrap();
    let folder = src.create_dir(DirId::ROOT, &EnsoniqName::new("SOUNDS")).unwrap();
    for name in ["ONE", "TWO", "THREE"] {
        src.put_efe(folder, &EnsoniqName::new(name), &efe).unwrap();
    }
    remove_disk_entries(&mut src, folder, &[2]).unwrap();

    let (_, mut dst) = disk(tmp.path(), "dst.img");
    copy_all(&src, &mut dst, DirId::ROOT, &[1]);

    assert_eq!(slots(&dst, DirId::ROOT), vec![("SOUNDS".into(), 1)]);
    let inner = dst.open_dir(DirId::ROOT, &EnsoniqName::new("SOUNDS")).unwrap();
    assert_eq!(
        slots(&dst, inner),
        vec![("ONE".into(), 1), ("THREE".into(), 3)]
    );
}

/// Source root: OS at slot 0, then B at 1 and C at 2.
fn source_with_os(dir: &Path) -> Volume {
    let (_, mut src) = disk(dir, "src.img");
    let os = dir.join("os.efe");
    write_efe(&os, 0x20, 4);
    src.put_efe(DirId::ROOT, &EnsoniqName::new("ASR-10 OS"), &os).unwrap();
    for name in ["B", "C"] {
        let efe = dir.join(format!("{name}.efe"));
        write_efe(&efe, 0x03, 2);
        src.put_efe(DirId::ROOT, &EnsoniqName::new(name), &efe).unwrap();
    }
    src
}

#[test]
fn the_os_keeps_slot_zero_when_a_disk_is_copied_to_a_root() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source_with_os(tmp.path());
    let (_, mut dst) = disk(tmp.path(), "dst.img");

    copy_all(&src, &mut dst, DirId::ROOT, &[0, 1, 2]);

    assert_eq!(
        slots(&dst, DirId::ROOT),
        vec![("ASR-10 OS".into(), 0), ("B".into(), 1), ("C".into(), 2)]
    );
}

#[test]
fn the_os_is_left_behind_when_a_disk_is_copied_into_a_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let src = source_with_os(tmp.path());
    let (_, mut dst) = disk(tmp.path(), "dst.img");
    let folder = dst.create_dir(DirId::ROOT, &EnsoniqName::new("FLOPPY")).unwrap();

    let report = copy_disk_entries(
        &src,
        DirId::ROOT,
        &[0, 1, 2],
        &mut dst,
        folder,
        &[],
        &[],
        FolderDepth { current: 0, max: ASR_MAX_FOLDER_DEPTH },
        CopyOpts { rewrite_banks: false, path_remap: None },
    )
    .unwrap();

    // Slot 0 of a folder is the parent link. The rest keep their slots.
    assert_eq!(slots(&dst, folder), vec![("B".into(), 1), ("C".into(), 2)]);
    assert_eq!(report.copied, 2);
    assert!(
        report.notes.iter().any(|n| n.path == "ASR-10 OS"),
        "the skipped OS is reported: {:?}",
        report.notes
    );
}
