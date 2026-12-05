//! Floppy compilations: each folder stands in for one original floppy. A bank track names
//! the floppy by label, so the user says which folder is the root for each unmatched label.

use ensiq_core::{
    format_asr_image, inspect_bank_paths, reset_banks_with_roots, unmatched_bank_labels, DirId,
    EnsoniqName, FileType, Force, Volume, BLOCK_SIZE,
};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;

fn instrument(path: &Path) {
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x32] = FileType::Instrument.as_u8();
    header[0x35] = 1;
    header[0x37] = 1;
    let mut f = File::create(path).unwrap();
    f.write_all(&header).unwrap();
    f.write_all(&[0u8; BLOCK_SIZE as usize]).unwrap();
}

fn bank_file(path: &Path, tracks: &[(&[u8; 7], &[u8])]) {
    let mut payload = vec![0u8; BLOCK_SIZE as usize];
    payload[0..4].copy_from_slice(&0x60u32.to_le_bytes());
    payload[4..8].copy_from_slice(&0x0000_C034u32.to_le_bytes());
    for (n, (disk, slots)) in tracks.iter().enumerate() {
        let off = 0x22 + n * 28;
        payload[off..off + 2].copy_from_slice(&0xFF00u16.to_le_bytes());
        for i in 0..13usize {
            let lo = if i == 0 { 0 } else { slots.get(i - 1).copied().unwrap_or(0) };
            let hi = if i < 7 { disk[i] } else { 0xFE };
            let word = u16::from(lo) | (u16::from(hi) << 8);
            let at = off + 2 + i * 2;
            payload[at..at + 2].copy_from_slice(&word.to_le_bytes());
        }
    }
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    header[0x32] = FileType::Bank.as_u8();
    let mut file = File::create(path).unwrap();
    file.write_all(&header).unwrap();
    file.write_all(&payload).unwrap();
}

struct Compilation {
    _dir: tempfile::TempDir,
    vol: Volume,
    wb103: DirId,
    wb103_slot: u8,
    wb104_slot: u8,
    bank_slot: u8,
    in_103: u8,
    in_104: u8,
}

/// Root holds folders WB103 and WB104. A bank in WB103 asks for slot `in_103` of floppy
/// WBOY103 and slot `in_104` of floppy WBOY104 (slots as they were on the floppies).
fn compilation() -> Compilation {
    let dir = tempfile::tempdir().unwrap();
    let img = dir.path().join("hd.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("COMPILE"), Force::NO).unwrap();
    let tone = dir.path().join("tone.efe");
    instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();

    let slot_of = |vol: &Volume, parent: DirId, name: &str| {
        vol.read_dir(parent)
            .unwrap()
            .entries
            .iter()
            .find(|e| e.name.as_str() == name)
            .unwrap()
            .index
    };
    // Slot 0 ends a bank path, so no folder may sit there.
    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let wb103 = vol.create_dir(DirId::ROOT, &EnsoniqName::new("WB103")).unwrap();
    let wb104 = vol.create_dir(DirId::ROOT, &EnsoniqName::new("WB104")).unwrap();
    vol.put_efe(wb103, &EnsoniqName::new("PWM SYNTH"), &tone).unwrap();
    vol.put_efe(wb104, &EnsoniqName::new("HAI QU"), &tone).unwrap();
    vol.put_efe(wb104, &EnsoniqName::new("REZ CLOVIS"), &tone).unwrap();
    vol.put_efe(wb104, &EnsoniqName::new("WARM BASS"), &tone).unwrap();
    let in_103 = slot_of(&vol, wb103, "PWM SYNTH");
    let in_104 = slot_of(&vol, wb104, "WARM BASS");

    let bank = dir.path().join("bank.efe");
    bank_file(&bank, &[(b"WBOY103", &[in_103]), (b"WBOY104", &[in_104])]);
    vol.put_efe(wb103, &EnsoniqName::new("XWAV DEMO"), &bank).unwrap();
    let bank_slot = slot_of(&vol, wb103, "XWAV DEMO");
    Compilation {
        wb103_slot: slot_of(&vol, DirId::ROOT, "WB103"),
        wb104_slot: slot_of(&vol, DirId::ROOT, "WB104"),
        _dir: dir,
        vol,
        wb103,
        bank_slot,
        in_103,
        in_104,
    }
}

#[test]
fn labels_that_are_not_this_disk_are_listed_with_their_track_counts() {
    let c = compilation();
    let labels = unmatched_bank_labels(&c.vol, DirId::ROOT).unwrap();
    let found: Vec<(String, usize)> = labels.into_iter().map(|l| (l.label, l.tracks)).collect();
    assert_eq!(found, vec![("WBOY103".into(), 1), ("WBOY104".into(), 1)]);
}

#[test]
fn a_chosen_root_folder_resolves_each_label_and_names_this_disk() {
    let mut c = compilation();
    let roots = HashMap::from([
        ("WBOY103".to_string(), vec![c.wb103_slot]),
        ("WBOY104".to_string(), vec![c.wb104_slot]),
    ]);
    let report =
        reset_banks_with_roots(&mut c.vol, DirId::ROOT, &[], false, &roots).unwrap();
    assert_eq!(report.patched, 2);
    assert!(report.other_labels.is_empty());

    let tracks = inspect_bank_paths(&c.vol, c.wb103, c.bank_slot).unwrap().tracks;
    assert_eq!(tracks[0].disk_name, "COMPILE");
    assert_eq!(tracks[0].slots, vec![c.wb103_slot, c.in_103]);
    assert_eq!(tracks[0].resolved.as_deref(), Some("WB103 / PWM SYNTH"));
    assert_eq!(tracks[1].slots, vec![c.wb104_slot, c.in_104]);
    assert_eq!(tracks[1].resolved.as_deref(), Some("WB104 / WARM BASS"));
}

#[test]
fn a_label_without_a_root_is_left_untouched() {
    let mut c = compilation();
    let roots = HashMap::from([("WBOY103".to_string(), vec![c.wb103_slot])]);
    let report =
        reset_banks_with_roots(&mut c.vol, DirId::ROOT, &[], false, &roots).unwrap();
    assert_eq!(report.patched, 1);

    let tracks = inspect_bank_paths(&c.vol, c.wb103, c.bank_slot).unwrap().tracks;
    assert_eq!(tracks[1].disk_name, "WBOY104");
}

#[test]
fn a_root_that_does_not_hold_the_file_leaves_the_track_alone() {
    let mut c = compilation();
    // WBOY104 slot `in_104` is WARM BASS in WB104, but WB103 has nothing at that slot.
    let roots = HashMap::from([
        ("WBOY103".to_string(), vec![c.wb103_slot]),
        ("WBOY104".to_string(), vec![c.wb103_slot]),
    ]);
    let report =
        reset_banks_with_roots(&mut c.vol, DirId::ROOT, &[], false, &roots).unwrap();
    assert_eq!(report.patched, 1);
    assert_eq!(report.skipped, 1);

    let tracks = inspect_bank_paths(&c.vol, c.wb103, c.bank_slot).unwrap().tracks;
    assert_eq!(tracks[1].disk_name, "WBOY104");
    assert_eq!(tracks[1].slots, vec![c.in_104]);
}

/// Banks live in a nested folder, but their paths are relative to a parent that stands in
/// for the old disk. Remapping must accept that shallower folder as the root, not only the
/// folder we are scanning.
#[test]
fn remapping_root_may_be_shallower_than_the_folder_we_scan() {
    let dir = tempfile::tempdir().unwrap();
    let img = dir.path().join("hd.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = dir.path().join("tone.efe");
    instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();

    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let pack = vol.create_dir(DirId::ROOT, &EnsoniqName::new("PACK")).unwrap();
    let sub = vol.create_dir(pack, &EnsoniqName::new("BANKS")).unwrap();
    vol.put_efe(pack, &EnsoniqName::new("TONE"), &tone).unwrap();

    let pack_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PACK")
        .unwrap()
        .index;
    let tone_slot = vol
        .read_dir(pack)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "TONE")
        .unwrap()
        .index;
    let banks_slot = vol
        .read_dir(pack)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "BANKS")
        .unwrap()
        .index;

    // Path is relative to PACK (the stand-in disk root), not to BANKS.
    let bank = dir.path().join("bank.efe");
    bank_file(&bank, &[(b"OLDDISK", &[tone_slot])]);
    vol.put_efe(sub, &EnsoniqName::new("DEMO BNK"), &bank).unwrap();
    let bank_slot = vol
        .read_dir(sub)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "DEMO BNK")
        .unwrap()
        .index;

    let roots = HashMap::from([("OLDDISK".to_string(), vec![pack_slot])]);
    // Scan inside BANKS (deep) while the chosen root is PACK (shallower).
    let report =
        reset_banks_with_roots(&mut vol, sub, &[pack_slot, banks_slot], false, &roots).unwrap();
    assert_eq!(report.patched, 1, "shallower root must still remap banks found deeper");
    assert_eq!(report.skipped, 0);

    let tracks = inspect_bank_paths(&vol, sub, bank_slot).unwrap().tracks;
    assert_eq!(tracks[0].disk_name, "LIBRARY");
    assert_eq!(tracks[0].slots, vec![pack_slot, tone_slot]);
    assert_eq!(tracks[0].resolved.as_deref(), Some("PACK / TONE"));
}

/// Same-disk banks whose paths are relative to a parent folder: the remapping chain must be
/// allowed to be that parent, even when we scan banks in a child folder.
#[test]
fn same_disk_remapping_chain_may_be_shallower_than_scan_folder() {
    let dir = tempfile::tempdir().unwrap();
    let img = dir.path().join("hd.img");
    format_asr_image(&img, 256 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let tone = dir.path().join("tone.efe");
    instrument(&tone);
    let mut vol = Volume::open_rw(&img).unwrap();

    vol.put_efe(DirId::ROOT, &EnsoniqName::new("FILL"), &tone).unwrap();
    let pack = vol.create_dir(DirId::ROOT, &EnsoniqName::new("PACK")).unwrap();
    let sub = vol.create_dir(pack, &EnsoniqName::new("BANKS")).unwrap();
    vol.put_efe(pack, &EnsoniqName::new("TONE"), &tone).unwrap();

    let pack_slot = vol
        .read_dir(DirId::ROOT)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "PACK")
        .unwrap()
        .index;
    let tone_slot = vol
        .read_dir(pack)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "TONE")
        .unwrap()
        .index;
    let banks_slot = vol
        .read_dir(pack)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "BANKS")
        .unwrap()
        .index;

    // Already names this disk, path relative to PACK.
    let bank = dir.path().join("bank.efe");
    bank_file(&bank, &[(b"LIBRARY", &[tone_slot])]);
    vol.put_efe(sub, &EnsoniqName::new("DEMO BNK"), &bank).unwrap();
    let bank_slot = vol
        .read_dir(sub)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name.as_str() == "DEMO BNK")
        .unwrap()
        .index;

    let deep = [pack_slot, banks_slot];
    let shallow = [pack_slot];
    let deep_report =
        reset_banks_with_roots(&mut vol, sub, &deep, true, &HashMap::new()).unwrap();
    // Deep chain prepends BANKS and misses TONE sitting in PACK.
    assert_eq!(deep_report.patched, 0);

    // Re-read bank (unchanged) and remap with the shallower PACK chain.
    let report =
        reset_banks_with_roots(&mut vol, sub, &shallow, true, &HashMap::new()).unwrap();
    assert_eq!(report.patched, 1);

    let tracks = inspect_bank_paths(&vol, sub, bank_slot).unwrap().tracks;
    assert_eq!(tracks[0].slots, vec![pack_slot, tone_slot]);
    assert_eq!(tracks[0].resolved.as_deref(), Some("PACK / TONE"));
}
