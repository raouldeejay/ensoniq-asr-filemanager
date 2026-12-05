//! Embed standalone ASR effect files into thin bank payloads.
//!
//! EpsLin and on-disk working banks treat directory size **> 3 blocks** as “has bank
//! effect”, with the effect name at payload offset [`BANK_EFFECT_OFF`] (`0x600`).
//! CDR-16 Dance demo banks are exactly 3 blocks and keep their algorithms as sibling
//! type-`0x21` files; grafting those payloads after the Thoralt core makes the bank
//! match the Tutorial / Waveboy layout.

use crate::fs::read_fat_entry;
use crate::{DirId, DirEntry, FileType, Volume, VolumeError, BLOCK_SIZE};
use std::collections::HashMap;

/// Start of the bank-effect body (EpsLin reads the display name here).
pub const BANK_EFFECT_OFF: usize = 0x600;
const THORALT_CORE: usize = 0x60 << 4; // 1536

#[derive(Debug, thiserror::Error)]
pub enum BankEffectError {
    #[error("bank shorter than Thoralt core ({THORALT_CORE} bytes)")]
    ShortBank,
    #[error("effect payload empty")]
    EmptyEffect,
    #[error(transparent)]
    Volume(#[from] VolumeError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankEffectReport {
    pub embedded: usize,
    pub skipped: usize,
    pub already_had_effect: usize,
}

fn is_bank_type(file_type: FileType) -> bool {
    matches!(
        file_type,
        FileType::Bank | FileType::Other(0x17) | FileType::Other(0x1E)
    )
}

fn is_effect_type(file_type: FileType) -> bool {
    matches!(file_type, FileType::Other(0x18) | FileType::Other(0x21))
}

/// Drop an Ensoniq size tag before matching.
///
/// `NIGHTMRE*2MB` and the star-stripped `NIGHTMRE2MB` both become `NIGHTMRE`.
fn strip_size_tag(name: &str) -> &str {
    let head = match name.find('*') {
        Some(i) => name[..i].trim_end(),
        None => name,
    };
    strip_trailing_mb(head)
}

fn strip_trailing_mb(name: &str) -> &str {
    let bytes = name.as_bytes();
    if bytes.len() < 3 {
        return name;
    }
    let end = bytes.len();
    let mb = bytes[end - 2].eq_ignore_ascii_case(&b'M') && bytes[end - 1].eq_ignore_ascii_case(&b'B');
    if !mb || !bytes[end - 3].is_ascii_digit() {
        return name;
    }
    let mut i = end - 2;
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    name[..i].trim_end()
}

/// Letters-only uppercase key for fuzzy Dance bank ↔ DEMO FX pairing.
fn alpha_key(name: &str) -> String {
    strip_size_tag(name)
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn strip_fx_suffix(key: &str) -> &str {
    key.strip_suffix("FX").unwrap_or(key)
}

/// Known CDR-16 Dance SOUNDBANKS → DEMO FX- catalog names.
fn dance_effect_alias(bank_alpha: &str) -> Option<&'static str> {
    match bank_alpha {
        "MOVEME" => Some("MOVEME"),
        "OFLOVE" => Some("OFLOVE"),
        "DESIRE" => Some("DESIRE"),
        "TRANCIT" => Some("TRANCIT"),
        "NIGHTMRE" | "NIGHTMARE" => Some("NIGHTMARE"),
        "MERCNARY" | "MERCENARY" => Some("MERCENARY"),
        "SAVEHART" => Some("SAVEHART"),
        "WAKESCAN" => Some("SCAN"),
        "COMMANDR" | "COMMAND" => Some("COMMAND"),
        _ => None,
    }
}

/// Pick the DEMO FX file name that belongs with `bank_name`.
pub fn match_demo_effect_name(bank_name: &str, effect_names: &[impl AsRef<str>]) -> Option<String> {
    let bank_alpha = alpha_key(bank_name);
    let want = dance_effect_alias(&bank_alpha).unwrap_or(strip_fx_suffix(&bank_alpha));
    let mut best: Option<(usize, String)> = None;
    for name in effect_names {
        let name = name.as_ref();
        let fx_alpha = alpha_key(name);
        let fx_stem = strip_fx_suffix(&fx_alpha);
        let score = if fx_stem == want {
            0
        } else if fx_stem.starts_with(want) || want.starts_with(fx_stem) {
            1 + fx_stem.len().abs_diff(want.len())
        } else {
            continue;
        };
        match &best {
            None => best = Some((score, name.to_string())),
            Some((s, _)) if score < *s => best = Some((score, name.to_string())),
            _ => {}
        }
    }
    best.map(|(_, n)| n)
}

/// Empty effect pad inside a 3-block bank: repeating `0000 ffff` from here to [`BANK_EFFECT_OFF`].
pub const EFFECT_PAD_OFF: usize = 0x58E;

/// Set bytes in the effect pad that are not `0000 ffff` to zero. Matching pad bytes stay.
///
/// On the Dance soundbanks this is four bytes: `bf`, `3a`, `20`, `b0` at `0x5F1` and `0x5F5..0x5F8`.
pub fn zero_nonconformant_effect_pad(bank: &mut [u8]) -> usize {
    if bank.len() < BANK_EFFECT_OFF {
        return 0;
    }
    let mut zeroed = 0;
    for i in 0..(BANK_EFFECT_OFF - EFFECT_PAD_OFF) {
        let expected = if i % 4 < 2 { 0x00 } else { 0xFF };
        let at = EFFECT_PAD_OFF + i;
        if bank[at] != expected {
            bank[at] = 0;
            zeroed += 1;
        }
    }
    zeroed
}

/// Zero non-conforming effect-pad bytes on every bank in `dir`.
pub fn zero_effect_pad_in_folder(vol: &mut Volume, dir: DirId) -> Result<usize, BankEffectError> {
    let banks = vol.read_dir(dir)?;
    let mut files = 0;
    for bank_ent in banks.entries {
        if !is_bank_type(bank_ent.file_type) || bank_ent.size_blocks < 3 {
            continue;
        }
        let mut block = [0u8; BLOCK_SIZE as usize];
        let block_index = (EFFECT_PAD_OFF / BLOCK_SIZE as usize) as u32;
        vol.read_block_into(bank_ent.first_block + block_index, &mut block)?;
        let local = EFFECT_PAD_OFF % BLOCK_SIZE as usize;
        let n = {
            let mut window = [0u8; BANK_EFFECT_OFF];
            window[EFFECT_PAD_OFF..BANK_EFFECT_OFF].copy_from_slice(&block[local..local + (BANK_EFFECT_OFF - EFFECT_PAD_OFF)]);
            let n = zero_nonconformant_effect_pad(&mut window);
            block[local..local + (BANK_EFFECT_OFF - EFFECT_PAD_OFF)]
                .copy_from_slice(&window[EFFECT_PAD_OFF..BANK_EFFECT_OFF]);
            n
        };
        if n == 0 {
            continue;
        }
        vol.write_block_into(bank_ent.first_block + block_index, &block)?;
        files += 1;
    }
    Ok(files)
}

/// Pan/fx-control table: 8 tracks × (pan u16, fx-control u16), little-endian.
pub const TRACK_PAN_FX_OFF: usize = 0x13E;

/// Clear the high byte of each track's fx-control word. Pan is left as stored.
///
/// `0x0180` (bytes `80 01`) becomes `0x0080` (bytes `80 00`). A zero high byte is left alone.
pub fn clear_track_effect_flags(bank: &mut [u8]) -> usize {
    if bank.len() < TRACK_PAN_FX_OFF + 32 {
        return 0;
    }
    let mut cleared = 0;
    for track in 0..8 {
        let hi = TRACK_PAN_FX_OFF + track * 4 + 3;
        if bank[hi] != 0 {
            bank[hi] = 0;
            cleared += 1;
        }
    }
    cleared
}

/// Clear fx-control on every bank in `dir`. Rewrites the first block only.
pub fn clear_effect_flags_in_folder(vol: &mut Volume, dir: DirId) -> Result<usize, BankEffectError> {
    let banks = vol.read_dir(dir)?;
    let mut tracks = 0;
    for bank_ent in banks.entries {
        if !is_bank_type(bank_ent.file_type) || bank_ent.size_blocks == 0 {
            continue;
        }
        let mut block = [0u8; BLOCK_SIZE as usize];
        vol.read_block_into(bank_ent.first_block, &mut block)?;
        let n = clear_track_effect_flags(&mut block);
        if n == 0 {
            continue;
        }
        vol.write_block_into(bank_ent.first_block, &block)?;
        tracks += n;
    }
    Ok(tracks)
}

/// Spaced 12-char effect name at [`BANK_EFFECT_OFF`], if the bank is longer than 3 blocks.
pub fn bank_effect_name(bank: &[u8]) -> Option<String> {
    if bank.len() <= BANK_EFFECT_OFF {
        return None;
    }
    let mut name = String::new();
    for i in 0..12 {
        let at = BANK_EFFECT_OFF + 10 + i * 2;
        if at >= bank.len() {
            break;
        }
        let b = bank[at];
        if b == 0 {
            break;
        }
        if (32..127).contains(&b) {
            name.push(b as char);
        }
    }
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Keep the Thoralt 1536-byte core and append `effect` at [`BANK_EFFECT_OFF`].
pub fn embed_effect_into_bank(bank: &[u8], effect: &[u8]) -> Result<Vec<u8>, BankEffectError> {
    if bank.len() < THORALT_CORE {
        return Err(BankEffectError::ShortBank);
    }
    if effect.is_empty() {
        return Err(BankEffectError::EmptyEffect);
    }
    let mut out = Vec::with_capacity(THORALT_CORE + effect.len());
    out.extend_from_slice(&bank[..THORALT_CORE]);
    out.extend_from_slice(effect);
    Ok(out)
}

fn read_file_payload(vol: &Volume, first_block: u32, size_blocks: u32, contiguous: u32) -> Result<Vec<u8>, VolumeError> {
    let mut out = vec![0u8; size_blocks as usize * BLOCK_SIZE as usize];
    let cont = if contiguous > 0 {
        contiguous.min(size_blocks)
    } else {
        size_blocks
    };
    let mut written = 0u32;
    let mut block_buf = [0u8; BLOCK_SIZE as usize];
    for i in 0..cont {
        if written >= size_blocks {
            break;
        }
        vol.read_block_into(first_block + i, &mut block_buf)?;
        let dest = (written as usize) * BLOCK_SIZE as usize;
        out[dest..dest + BLOCK_SIZE as usize].copy_from_slice(&block_buf);
        written += 1;
    }
    if written >= size_blocks {
        return Ok(out);
    }
    if cont == 0 {
        return Ok(out);
    }
    let mut fat_val = read_fat_entry(vol, first_block + cont - 1)?;
    let mut visited = std::collections::HashSet::new();
    while fat_val != 1 && written < size_blocks {
        if !visited.insert(fat_val) {
            return Err(VolumeError::FatChainCycle(fat_val));
        }
        vol.read_block_into(fat_val, &mut block_buf)?;
        let dest = (written as usize) * BLOCK_SIZE as usize;
        out[dest..dest + BLOCK_SIZE as usize].copy_from_slice(&block_buf);
        written += 1;
        if written >= size_blocks {
            break;
        }
        fat_val = read_fat_entry(vol, fat_val)?;
    }
    Ok(out)
}

fn replace_file_payload(
    vol: &mut Volume,
    dir: DirId,
    index: u8,
    payload: &[u8],
) -> Result<(), VolumeError> {
    if payload.len() % BLOCK_SIZE as usize != 0 || payload.is_empty() {
        return Err(VolumeError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "payload must be a non-empty multiple of 512",
        )));
    }
    let blocks = (payload.len() / BLOCK_SIZE as usize) as u32;
    let old = vol.entry_at(dir, index)?;
    let first = vol.allocate_contiguous(blocks)?;
    let write = (|| -> Result<(), VolumeError> {
        vol.ensure_run_writable(first, blocks)?;
        for i in 0..blocks {
            let off = i as usize * BLOCK_SIZE as usize;
            vol.write_block_into(first + i, &payload[off..off + BLOCK_SIZE as usize])?;
        }
        vol.link_run(first, blocks)
    })();
    if let Err(e) = write {
        let _ = vol.free_block_run(first, blocks);
        return Err(e);
    }
    let mut entry = old.clone();
    entry.size_blocks = blocks;
    entry.contiguous_blocks = blocks;
    entry.first_block = first;
    // Keep type/name/index; refresh presentation flag from listing semantics.
    vol.write_dir_entry(dir, index, &entry)?;
    if old.size_blocks > 0 {
        vol.free_block_run(old.first_block, old.size_blocks)?;
    }
    Ok(())
}

/// For each bank in `banks_dir` that is ≤3 blocks, embed the matching effect from `fx_dir`.
pub fn embed_effects_in_folder(
    vol: &mut Volume,
    banks_dir: DirId,
    fx_dir: DirId,
) -> Result<BankEffectReport, BankEffectError> {
    let fx_listing = vol.read_dir(fx_dir)?;
    let effects: Vec<_> = fx_listing
        .entries
        .iter()
        .filter(|e| is_effect_type(e.file_type))
        .cloned()
        .collect();
    let effect_names: Vec<String> = effects.iter().map(|e| e.name.as_str().to_string()).collect();
    let mut by_name: HashMap<String, DirEntry> = HashMap::new();
    for e in &effects {
        by_name.insert(e.name.as_str().to_string(), e.clone());
    }

    let mut report = BankEffectReport {
        embedded: 0,
        skipped: 0,
        already_had_effect: 0,
    };

    let banks = vol.read_dir(banks_dir)?;
    for bank_ent in banks.entries {
        if !is_bank_type(bank_ent.file_type) {
            continue;
        }
        if bank_ent.size_blocks > 3 {
            report.already_had_effect += 1;
            continue;
        }
        let Some(fx_name) = match_demo_effect_name(bank_ent.name.as_str(), &effect_names) else {
            report.skipped += 1;
            continue;
        };
        let Some(fx_ent) = by_name.get(&fx_name) else {
            report.skipped += 1;
            continue;
        };
        let bank_bytes = read_file_payload(
            vol,
            bank_ent.first_block,
            bank_ent.size_blocks,
            bank_ent.contiguous_blocks,
        )?;
        let fx_bytes = read_file_payload(
            vol,
            fx_ent.first_block,
            fx_ent.size_blocks,
            fx_ent.contiguous_blocks,
        )?;
        let grafted = embed_effect_into_bank(&bank_bytes, &fx_bytes)?;
        replace_file_payload(vol, banks_dir, bank_ent.index, &grafted)?;
        report.embedded += 1;
    }
    Ok(report)
}
