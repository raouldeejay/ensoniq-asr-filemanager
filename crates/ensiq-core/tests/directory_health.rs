use ensiq_core::{format_asr_image, repair_directory, DirId, EnsoniqName, Force, Volume};
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};

#[test]
fn test_repair_directory_fixes_up_pointer_and_clears_filler_slot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("disk.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let mut vol = Volume::open_rw(&img).expect("open");
    let folder = vol
        .create_dir(DirId::ROOT, &EnsoniqName::new("WAVEBOY"))
        .expect("mkdir");
    let block = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .iter()
        .find(|entry| entry.name.as_str() == "WAVEBOY")
        .expect("folder")
        .first_block;
    drop(vol);

    let mut file = OpenOptions::new().read(true).write(true).open(&img).expect("poke");
    file.seek(SeekFrom::Start(block as u64 * 512 + 18)).expect("seek");
    file.write_all(&259u32.to_be_bytes()).expect("bad parent");
    let junk = [0x00u8, 0x01].repeat(13);
    file.seek(SeekFrom::Start(block as u64 * 512 + 2 * 26)).expect("seek junk");
    file.write_all(&junk).expect("junk");
    drop(file);

    let mut vol = Volume::open_rw(&img).expect("reopen");
    let fixed = repair_directory(&mut vol).expect("repair");
    assert_eq!(fixed.parents, 1);
    assert_eq!(fixed.junk_slots, 1);
    drop(vol);

    let bytes = std::fs::read(&img).expect("read");
    let parent = &bytes[block as usize * 512..block as usize * 512 + 26];
    assert_eq!(&parent[18..22], &3u32.to_be_bytes());
    let slot = &bytes[block as usize * 512 + 2 * 26..block as usize * 512 + 3 * 26];
    assert_eq!(slot, &[0u8; 26]);
    let _ = folder;
}
