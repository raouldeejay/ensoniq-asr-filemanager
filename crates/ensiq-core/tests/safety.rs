//! Sources stay read-only, and a write that breaks the disk layout is reported.

use ensiq_core::{
    format_asr_image, DirId, EnsoniqName, Force, LayoutWatch, SourceGuard, Volume, VolumeError,
};
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};

fn fresh(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let img = dir.join(name);
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    img
}

#[test]
fn test_guard_refuses_to_open_the_source_for_writing_and_allows_others() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = fresh(dir.path(), "source.img");
    let target = fresh(dir.path(), "target.img");

    let guard = SourceGuard::new();
    guard.set(Some(&source));
    assert!(matches!(guard.open_rw(&source), Err(VolumeError::ReadOnlySource)));
    // The same file reached through another spelling is still the source.
    let alias = dir.path().join(".").join("source.img");
    assert!(matches!(guard.open_rw(&alias), Err(VolumeError::ReadOnlySource)));
    assert!(guard.open_rw(&target).is_ok());

    guard.set(None);
    assert!(guard.open_rw(&source).is_ok());
}

#[test]
fn test_layout_watch_accepts_a_normal_write_and_flags_a_breaking_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = fresh(dir.path(), "disk.img");

    let mut vol = Volume::open_rw(&img).expect("rw");
    let watch = LayoutWatch::start(&vol);
    vol.create_dir(DirId::ROOT, &EnsoniqName::new("DRUMS")).expect("folder");
    watch.finish(&vol).expect("a normal write passes");

    let watch = LayoutWatch::start(&vol);
    let mut file = OpenOptions::new().write(true).open(&img).expect("open");
    file.seek(SeekFrom::Start(4 * 512 + 510)).expect("seek");
    file.write_all(&[0, 0]).expect("erase the DR mark");
    let vol = Volume::open(&img).expect("reopen");
    assert!(matches!(
        watch.finish(&vol),
        Err(VolumeError::LayoutRegressed(_))
    ));
}
