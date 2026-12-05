use ensiq_core::{format_asr_image, repair_directory, DirId, EnsoniqName, Force, Volume};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};

fn parent_link_at(img: &std::path::Path, folder_block: u32) -> [u8; 26] {
    let mut file = std::fs::File::open(img).expect("open");
    let mut raw = [0u8; 26];
    file.seek(SeekFrom::Start(folder_block as u64 * 512)).expect("seek");
    file.read_exact(&mut raw).expect("read");
    raw
}

fn write_parent_link(img: &std::path::Path, folder_block: u32, raw: &[u8; 26]) {
    let mut file = OpenOptions::new().read(true).write(true).open(img).expect("poke");
    file.seek(SeekFrom::Start(folder_block as u64 * 512)).expect("seek");
    file.write_all(raw).expect("write");
}

fn pack_parent_link(name: &str, contiguous: u16, first_block: u32) -> [u8; 26] {
    let mut raw = [0u8; 26];
    raw[1] = 0x08;
    let bytes = name.as_bytes();
    let n = bytes.len().min(12);
    raw[2..2 + n].copy_from_slice(&bytes[..n]);
    for b in &mut raw[2 + n..14] {
        *b = b' ';
    }
    raw[16..18].copy_from_slice(&contiguous.to_be_bytes());
    raw[18..22].copy_from_slice(&first_block.to_be_bytes());
    raw
}

#[test]
fn test_repair_restores_cdr_style_parent_slot_instead_of_forcing_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("dance.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("DANCE"), Force::NO).expect("format");
    let mut vol = Volume::open_rw(&img).expect("open");
    for name in ["PERC", "BASS", "SYNTH", "KEYS", "FX", "SOUND DEMOS-"] {
        vol.create_dir(DirId::ROOT, &EnsoniqName::new(name)).expect("mkdir");
    }
    let sound = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "SOUND DEMOS-")
        .expect("sound demos");
    let slot = sound.index;
    let block = sound.first_block;
    assert!(slot != 2, "fixture must not sit in slot 2 or smash-to-2 is invisible");
    drop(vol);

    // CDR-style name with smashed contiguous=2 (the bug repair used to write).
    write_parent_link(&img, block, &pack_parent_link("ROOT", 2, 3));

    let mut vol = Volume::open_rw(&img).expect("reopen");
    repair_directory(&mut vol).expect("repair");
    drop(vol);

    let parent = parent_link_at(&img, block);
    assert_eq!(parent[1], 0x08);
    let name = String::from_utf8_lossy(&parent[2..14])
        .trim_end_matches(' ')
        .to_string();
    assert_eq!(name, "DANCE");
    assert_eq!(
        u16::from_be_bytes([parent[16], parent[17]]),
        slot as u16,
        "CDR parent-link contiguous is slot-in-parent, not 2"
    );
    assert_eq!(&parent[18..22], &3u32.to_be_bytes());
}

#[test]
fn test_repair_preserves_hd_style_parent_length_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("library.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).expect("format");
    let mut vol = Volume::open_rw(&img).expect("open");
    vol.create_dir(DirId::ROOT, &EnsoniqName::new("WAVEBOY")).expect("mkdir");
    let folder = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "WAVEBOY")
        .expect("waveboy");
    let block = folder.first_block;
    let slot = folder.index;
    drop(vol);

    // ASR-HD style: name .., contiguous 2, correct up-pointer.
    write_parent_link(&img, block, &pack_parent_link("..", 2, 3));

    let mut vol = Volume::open_rw(&img).expect("reopen");
    repair_directory(&mut vol).expect("repair");
    drop(vol);

    let parent = parent_link_at(&img, block);
    assert_eq!(parent[1], 0x08);
    let name = String::from_utf8_lossy(&parent[2..14])
        .trim_end_matches(' ')
        .to_string();
    // Prefer the volume label when parent is root (UX); nested folders use catalog names.
    assert_eq!(name, "LIBRARY");
    assert_eq!(
        u16::from_be_bytes([parent[16], parent[17]]),
        2,
        "HD-style contiguous length stays 2"
    );
    assert_eq!(&parent[18..22], &3u32.to_be_bytes());
    let _ = slot;
}

#[test]
fn test_repair_does_not_smash_a_correct_cdr_parent_slot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = dir.path().join("cdr.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("DANCE"), Force::NO).expect("format");
    let mut vol = Volume::open_rw(&img).expect("open");
    for name in ["A", "B", "C", "D", "E", "SOUND DEMOS-"] {
        vol.create_dir(DirId::ROOT, &EnsoniqName::new(name)).expect("mkdir");
    }
    let sound = vol
        .read_dir(DirId::ROOT)
        .expect("root")
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "SOUND DEMOS-")
        .expect("sound");
    let slot = sound.index;
    let block = sound.first_block;
    drop(vol);

    write_parent_link(&img, block, &pack_parent_link("ROOT", slot as u16, 3));

    let mut vol = Volume::open_rw(&img).expect("reopen");
    repair_directory(&mut vol).expect("repair");
    drop(vol);

    let parent = parent_link_at(&img, block);
    assert_eq!(u16::from_be_bytes([parent[16], parent[17]]), slot as u16);
}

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
