//! Embed standalone ASR effect payloads into thin Thoralt banks (EpsLin blocks>3 rule).

use ensiq_core::{
    bank_effect_name, clear_track_effect_flags, embed_effect_into_bank, embed_effects_in_folder,
    format_asr_image, match_demo_effect_name, zero_nonconformant_effect_pad, DirId, EnsoniqName,
    FileType, Force, Volume, BLOCK_SIZE,
};
use std::fs::File;
use std::io::Write;
use std::path::Path;

const THORALT_CORE: usize = 0x60 << 4; // 1536
const EFFECT_OFF: usize = 0x600;

fn write_efe(path: &Path, name: &str, file_type: FileType, payload: &[u8]) {
    let blocks = payload.len().div_ceil(BLOCK_SIZE as usize);
    let mut out = File::create(path).expect("create efe");
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {name} ");
    let lb = label.as_bytes();
    let n = lb.len().min(0x2D);
    header[2..2 + n].copy_from_slice(&lb[..n]);
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = file_type.as_u8();
    header[0x34] = (blocks >> 8) as u8;
    header[0x35] = (blocks & 0xFF) as u8;
    header[0x36] = (blocks >> 8) as u8;
    header[0x37] = (blocks & 0xFF) as u8;
    out.write_all(&header).unwrap();
    let mut padded = payload.to_vec();
    padded.resize(blocks * BLOCK_SIZE as usize, 0);
    out.write_all(&padded).unwrap();
}

fn thin_asr_bank(name: &str) -> Vec<u8> {
    let mut buf = vec![0u8; THORALT_CORE];
    buf[0..4].copy_from_slice(&0x60u32.to_le_bytes());
    buf[4..8].copy_from_slice(&0x0000_c034u32.to_le_bytes());
    for (i, b) in name.as_bytes().iter().take(12).enumerate() {
        buf[0x08 + i * 2] = *b;
    }
    buf[0x20] = 0xff;
    buf[0x21] = 0xfe;
    // Empty-ish effect stub in the last 114 bytes (Dance-like).
    for off in (0x58e..THORALT_CORE).step_by(2) {
        buf[off] = 0x00;
        if off + 1 < THORALT_CORE {
            buf[off + 1] = 0xff;
        }
    }
    buf
}

fn effect_payload(display_name: &str) -> Vec<u8> {
    // Minimal ASR effect-shaped block: spaced name at the same offsets EpsLin reads.
    let mut buf = vec![0u8; 4 * BLOCK_SIZE as usize];
    buf[0] = 0x80;
    buf[4] = 0xe9;
    buf[5] = 0x60;
    for (i, b) in display_name.as_bytes().iter().take(12).enumerate() {
        buf[10 + i * 2] = *b;
    }
    buf
}

#[test]
fn embed_appends_effect_at_0x600_and_keeps_thoralt_core() {
    let bank = thin_asr_bank("NIGHTMRE*2MB");
    let fx = effect_payload("NIGHTMARE FX");
    let out = embed_effect_into_bank(&bank, &fx).expect("embed");
    assert_eq!(out.len(), THORALT_CORE + fx.len());
    assert_eq!(&out[..THORALT_CORE], &bank[..THORALT_CORE]);
    assert_eq!(&out[EFFECT_OFF..EFFECT_OFF + fx.len()], fx.as_slice());
    assert_eq!(bank_effect_name(&out).as_deref(), Some("NIGHTMARE FX"));
}

#[test]
fn embed_rejects_bank_shorter_than_thoralt_core() {
    let err = embed_effect_into_bank(&[0u8; 100], &effect_payload("X")).unwrap_err();
    assert!(err.to_string().contains("1536") || err.to_string().contains("core"));
}

#[test]
fn clear_track_effect_flag_keeps_pan() {
    let mut bank = thin_asr_bank("NIGHTMRE2MB");
    // Track 1: pan 0x0180, fx-control 0x0180. Track 2: pan 0x0180, fx-control already off (0x0080).
    bank[0x13E..0x146].copy_from_slice(&[0x80, 0x01, 0x80, 0x01, 0x80, 0x01, 0x80, 0x00]);
    let cleared = clear_track_effect_flags(&mut bank);
    assert_eq!(cleared, 1);
    assert_eq!(&bank[0x13E..0x146], &[0x80, 0x01, 0x80, 0x00, 0x80, 0x01, 0x80, 0x00]);
}

#[test]
fn zero_nonconformant_pad_bytes_leaves_the_empty_marker() {
    let mut bank = thin_asr_bank("NIGHTMRE*2MB");
    // Factory pad is the word pair 0000, ffff. The helper fills 00ff instead.
    for i in 0..(0x600 - 0x58E) {
        bank[0x58E + i] = if i % 4 < 2 { 0x00 } else { 0xFF };
    }
    // Factory Dance tail: only bf, 3a, and b0 20 break that pad.
    bank[0x5F1] = 0xBF;
    bank[0x5F5] = 0x3A;
    bank[0x5F6] = 0x20;
    bank[0x5F7] = 0xB0;
    let flags = bank[0x13E..0x15E].to_vec();
    let zeroed = zero_nonconformant_effect_pad(&mut bank);
    assert_eq!(zeroed, 4);
    assert_eq!(bank[0x5F0], 0xFF);
    assert_eq!(bank[0x5F1], 0x00);
    assert_eq!(bank[0x5F4], 0xFF);
    assert_eq!(bank[0x5F5], 0x00);
    assert_eq!(&bank[0x5F6..0x5F8], &[0x00, 0x00]);
    assert_eq!(&bank[0x13E..0x15E], flags.as_slice());
}

#[test]
fn dance_bank_names_without_a_star_still_map_to_demo_fx() {
    assert_eq!(
        match_demo_effect_name("NIGHTMRE2MB", &["NIGHTMARE FX", "MOVE ME FX"]),
        Some("NIGHTMARE FX".into())
    );
    assert_eq!(
        match_demo_effect_name("MOVE ME8MB", &["NIGHTMARE FX", "MOVE ME FX"]),
        Some("MOVE ME FX".into())
    );
}

#[test]
fn dance_bank_names_map_to_demo_fx_names() {
    assert_eq!(
        match_demo_effect_name("NIGHTMRE*2MB", &["NIGHTMARE FX", "MOVE ME FX"]),
        Some("NIGHTMARE FX".into())
    );
    assert_eq!(
        match_demo_effect_name("MOVE ME*8MB", &["NIGHTMARE FX", "MOVE ME FX"]),
        Some("MOVE ME FX".into())
    );
    assert_eq!(
        match_demo_effect_name("WAKESCAN*6MB", &["SCAN FX", "COMMAND FX"]),
        Some("SCAN FX".into())
    );
}

#[test]
fn embed_effects_in_folder_grows_thin_banks_on_volume() {
    let dir = tempfile::tempdir().unwrap();
    let img = dir.path().join("lib.img");
    format_asr_image(&img, 8 * 1024 * 1024, &EnsoniqName::new("LIBRARY"), Force::NO).unwrap();
    let mut vol = Volume::open_rw(&img).unwrap();

    let banks = vol
        .create_dir(DirId::ROOT, &EnsoniqName::new("SOUNDBANKS"))
        .unwrap();
    let fxdir = vol
        .create_dir(DirId::ROOT, &EnsoniqName::new("DEMO FX"))
        .unwrap();

    let bank_efe = dir.path().join("night.efe");
    let fx_efe = dir.path().join("nightfx.efe");
    write_efe(
        &bank_efe,
        "NIGHTMRE*2MB",
        FileType::Bank,
        &thin_asr_bank("NIGHTMRE*2MB"),
    );
    write_efe(
        &fx_efe,
        "NIGHTMARE FX",
        FileType::Other(0x21),
        &effect_payload("NIGHTMARE FX"),
    );
    vol.put_efe(banks, &EnsoniqName::new("NIGHTMRE*2MB"), &bank_efe)
        .unwrap();
    vol.put_efe(fxdir, &EnsoniqName::new("NIGHTMARE FX"), &fx_efe)
        .unwrap();

    let before = vol
        .read_dir(banks)
        .unwrap()
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "NIGHTMRE*2MB")
        .unwrap();
    assert_eq!(before.size_blocks, 3);

    let report = embed_effects_in_folder(&mut vol, banks, fxdir).unwrap();
    assert_eq!(report.embedded, 1);
    assert_eq!(report.skipped, 0);

    let after = vol
        .read_dir(banks)
        .unwrap()
        .entries
        .into_iter()
        .find(|e| e.name.as_str() == "NIGHTMRE*2MB")
        .unwrap();
    assert_eq!(after.size_blocks, 7); // 3 + 4
    assert!(after.size_blocks > 3);

    let tmp = dir.path().join("out.efe");
    vol.extract_efe(banks, after.index, &tmp).unwrap();
    let bytes = std::fs::read(&tmp).unwrap();
    let payload = &bytes[BLOCK_SIZE as usize..];
    assert_eq!(bank_effect_name(payload).as_deref(), Some("NIGHTMARE FX"));
}
