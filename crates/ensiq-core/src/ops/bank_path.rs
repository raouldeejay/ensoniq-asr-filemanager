//! Remap instrument path references inside bank payloads.
//!
//! # Thoralt file info blocks
//!
//! Production banks follow Thoralt Franz, *The Ensoniq EPS/EPS16+/ASR-10 Bank Format*
//! (document 0.7). Offsets below are into the bank payload (the bytes after a 512-byte
//! Giebler header, which is what a volume stores). Words are little-endian.
//!
//! | Field | Offset | Notes |
//! |-------|--------|-------|
//! | Size dword | `0x0000` | Value `0x60`; `<< 4` is 1536 bytes |
//! | Machine id | `0x0004` | `0x0000C034` ASR-10, `0x000020A8` EPS-16 Plus, `0xC0FFxxxx` EPS |
//! | File info blocks | `0x0022` | 9 blocks: tracks 1–8 then the song |
//!
//! Each FIB starts with a copy word, then file pointers. Pointer 0’s low byte is the
//! device (`0` floppy, `1`–`8` SCSI 0–7). The high bytes of the first seven pointers
//! are the 7-character disk name. Following pointer low bytes are directory slot
//! indices. A `0` or a value above 38 ends the stored list, but the sampler does not
//! clear the pointers after the file. It stops walking when a slot is not a directory,
//! so bytes after that file are leftover and are not more folders. EPS/EPS-16 Plus FIBs are 16 bytes
//! (6 indices). ASR-10 FIBs are 28 bytes (12 indices). High bytes past the disk name
//! are left unchanged.
//!
//! # Synthetic `IPTH` table
//!
//! Buffers that are not a 1536-byte Thoralt bank are scanned for the older test table
//! at `BANK_PATH_TABLE_OFF` (`b"IPTH"`, 12-byte label, explicit depth). That table is
//! not present in sampler banks.

use crate::{DirId, FileType, Volume, VolumeError};
use std::collections::HashMap;

pub const BANK_PATH_RECORD_MAGIC: &[u8; 4] = b"IPTH";
pub const BANK_PATH_TABLE_OFF: usize = 0x40;
pub const BANK_PATH_TABLE_STRIDE: usize = 32;
pub const BANK_PATH_RECORD_LEN: usize = 26;

const THORALT_SIZE_UNITS: u32 = 0x60;
const THORALT_FIB_OFF: usize = 0x22;
const THORALT_FIB_COUNT: usize = 9;
const MACHINE_ASR10: u32 = 0x0000_C034;
const FIB_LEN_EPS: usize = 16;
const FIB_LEN_ASR: usize = 28;
const DISK_NAME_LEN: usize = 7;

#[derive(Debug, thiserror::Error)]
pub enum BankPathError {
    #[error("bank buffer too small for path table at offset {0}")]
    TableOutOfBounds(usize),
    #[error("directory slot {0} is not a bank")]
    NotABank(u8),
    #[error("bank has no file-info blocks")]
    NotThoralt,
    #[error(transparent)]
    Volume(#[from] VolumeError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemapReport {
    pub patched: usize,
    pub unmatched: usize,
}

/// One of the nine bank load slots (tracks 1–8, then the song).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankTrack {
    pub label: &'static str,
    pub device: u8,
    pub disk_name: String,
    pub slots: Vec<u8>,
    pub resolved: Option<String>,
}

/// What a bank file points at, plus this disk's device and 7-character name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankInspection {
    pub this_device: u8,
    pub this_disk: String,
    pub tracks: Vec<BankTrack>,
}

const TRACK_LABELS: [&str; 9] = [
    "Track 1", "Track 2", "Track 3", "Track 4", "Track 5", "Track 6", "Track 7", "Track 8", "Song",
];

pub(crate) fn is_bank_file(file_type: FileType) -> bool {
    matches!(
        file_type,
        FileType::Bank | FileType::Other(0x17) | FileType::Other(0x1E)
    )
}

fn disk_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches([' ', '\0'])
        .to_string()
}

fn read_disk_name(fib: &[u8]) -> String {
    let mut name = [b' '; DISK_NAME_LEN];
    for i in 0..DISK_NAME_LEN {
        let at = 3 + i * 2;
        if at < fib.len() {
            name[i] = fib[at];
        }
    }
    disk_text(&name)
}

fn resolve_slots(vol: &Volume, slots: &[u8]) -> Option<String> {
    if slots.is_empty() {
        return None;
    }
    let mut dir = DirId::ROOT;
    let mut names = Vec::new();
    for (step, &slot) in slots.iter().enumerate() {
        let listing = vol.read_dir(dir).ok()?;
        let entry = listing.entries.iter().find(|e| e.index == slot)?;
        names.push(entry.name.as_str().to_string());
        if step + 1 == slots.len() {
            return Some(names.join(" / "));
        }
        if entry.file_type != FileType::Directory {
            return None;
        }
        dir = DirId(entry.first_block);
    }
    None
}

/// Read the file-info blocks of a bank in `dir` and resolve each slot chain on `vol`.
pub fn inspect_bank_paths(
    vol: &Volume,
    dir: DirId,
    index: u8,
) -> Result<BankInspection, BankPathError> {
    let entry = vol.entry_at(dir, index)?;
    if !is_bank_file(entry.file_type) {
        return Err(BankPathError::NotABank(index));
    }
    let mut block = [0u8; 512];
    vol.read_block_into(entry.first_block, &mut block)?;
    let Some(fib_len) = thoralt_fib_len(&block) else {
        return Err(BankPathError::NotThoralt);
    };
    let index_slots = if fib_len == FIB_LEN_ASR { 12 } else { 6 };
    let identity = vol.identity()?;
    let mut tracks = Vec::with_capacity(THORALT_FIB_COUNT);
    for n in 0..THORALT_FIB_COUNT {
        let off = THORALT_FIB_OFF + n * fib_len;
        if off + fib_len > block.len() {
            break;
        }
        let fib = &block[off..off + fib_len];
        let slots = path_through_file(vol, &read_fib_path(fib, index_slots));
        let resolved = resolve_slots(vol, &slots);
        tracks.push(BankTrack {
            label: TRACK_LABELS[n],
            device: fib[2],
            disk_name: if slots.is_empty() {
                String::new()
            } else {
                read_disk_name(fib)
            },
            slots,
            resolved,
        });
    }
    Ok(BankInspection {
        this_device: identity.device_id,
        this_disk: disk_text(&identity.volume_label[..DISK_NAME_LEN]),
        tracks,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankResetReport {
    pub patched: usize,
    pub skipped: usize,
    /// Labels that differ from this disk and were left unchanged.
    pub other_labels: Vec<String>,
}

/// A disk label that banks name and that is not this disk's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankLabelUse {
    pub label: String,
    /// Used tracks, over every bank under the folder, that name this label.
    pub tracks: usize,
}

/// Labels named by banks in `dir` and below that differ from this disk's label, with the
/// number of tracks that name each. The user picks a root folder for each before a reset.
pub fn unmatched_bank_labels(vol: &Volume, dir: DirId) -> Result<Vec<BankLabelUse>, BankPathError> {
    let (_, disk) = this_disk(vol)?;
    let mine = disk_text(&disk);
    let mut banks = Vec::new();
    collect_banks(vol, dir, &mut banks)?;
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (bank_dir, index) in banks {
        let entry = vol.entry_at(bank_dir, index)?;
        let mut block = [0u8; 512];
        vol.read_block_into(entry.first_block, &mut block)?;
        let Some(fib_len) = thoralt_fib_len(&block) else {
            continue;
        };
        let index_slots = if fib_len == FIB_LEN_ASR { 12 } else { 6 };
        for n in 0..THORALT_FIB_COUNT {
            let off = THORALT_FIB_OFF + n * fib_len;
            if off + fib_len > block.len() {
                break;
            }
            let fib = &block[off..off + fib_len];
            if read_fib_path(fib, index_slots).is_empty() {
                continue;
            }
            let stored = read_disk_name(fib);
            if !stored.is_empty() && stored != mine {
                *counts.entry(stored).or_default() += 1;
            }
        }
    }
    Ok(counts
        .into_iter()
        .map(|(label, tracks)| BankLabelUse { label, tracks })
        .collect())
}

/// Point every bank in `dir` and its subfolders at this disk.
/// `chain` is the path from the volume root to `dir`, the folder those banks treat as their root.
/// A track that already starts with that folder's own slot keeps it and gains only the
/// folders above it: path `6 → …` with the folder at `14 → 6` becomes `14 → 6 → …`.
/// A track that does not start with that slot is tried with the whole chain in front,
/// and is left unchanged when that does not find a file. The stored disk label does not
/// have to match. When `override_labels` is false, a track whose label names another disk
/// is left unchanged and that label is reported in [`BankResetReport::other_labels`].
pub fn reset_banks_in_folder(
    vol: &mut Volume,
    dir: DirId,
    chain: &[u8],
    override_labels: bool,
) -> Result<BankResetReport, BankPathError> {
    reset_banks_with_roots(vol, dir, chain, override_labels, &HashMap::new())
}

/// [`reset_banks_in_folder`] with a root folder per disk label. A track whose label is in
/// `roots` has its slots counted from that folder (given as slots from the volume root).
/// It is rewritten only when that folder holds a file at the path; otherwise it is counted
/// as skipped and left as it was. Labels without a root behave as before.
pub fn reset_banks_with_roots(
    vol: &mut Volume,
    dir: DirId,
    chain: &[u8],
    override_labels: bool,
    roots: &HashMap<String, Vec<u8>>,
) -> Result<BankResetReport, BankPathError> {
    let (device, disk) = this_disk(vol)?;
    let mut banks = Vec::new();
    collect_banks(vol, dir, &mut banks)?;
    let mut report = BankResetReport {
        patched: 0,
        skipped: 0,
        other_labels: Vec::new(),
    };
    for (bank_dir, index) in banks {
        let (patched, skipped) = reset_one(
            vol,
            bank_dir,
            index,
            device,
            &disk,
            chain,
            override_labels,
            roots,
            &mut report.other_labels,
        )?;
        report.patched += patched;
        report.skipped += skipped;
    }
    report.other_labels.sort();
    Ok(report)
}

fn reset_one(
    vol: &mut Volume,
    dir: DirId,
    index: u8,
    device: u8,
    disk: &[u8; DISK_NAME_LEN],
    chain: &[u8],
    override_labels: bool,
    roots: &HashMap<String, Vec<u8>>,
    other_labels: &mut Vec<String>,
) -> Result<(usize, usize), BankPathError> {
    let entry = vol.entry_at(dir, index)?;
    if !is_bank_file(entry.file_type) {
        return Ok((0, 0));
    }
    let mut block = [0u8; 512];
    vol.read_block_into(entry.first_block, &mut block)?;
    let Some(fib_len) = thoralt_fib_len(&block) else {
        return Ok((0, 1));
    };
    let index_slots = if fib_len == FIB_LEN_ASR { 12 } else { 6 };
    let mut patched = 0usize;
    let mut skipped = 0usize;
    for n in 0..THORALT_FIB_COUNT {
        let off = THORALT_FIB_OFF + n * fib_len;
        if off + fib_len > block.len() {
            break;
        }
        let path = read_fib_path(&block[off..off + fib_len], index_slots);
        if path.is_empty() {
            continue;
        }
        let stored = read_disk_name(&block[off..off + fib_len]);
        if let Some(root) = roots.get(&stored) {
            // The user named the folder that stands in for this disk label.
            let rooted = reroot_path(&path, root, true);
            let Some(found) = path_ending_on_file(vol, &rooted, index_slots) else {
                skipped += 1;
                continue;
            };
            write_fib_target(&mut block[off..off + fib_len], index_slots, device, disk, &found);
            patched += 1;
            continue;
        }
        let Some(chosen) = choose_reset_path(vol, &path, chain, index_slots) else {
            skipped += 1;
            continue;
        };
        if !override_labels && !stored.is_empty() && stored != disk_text(disk) {
            if !other_labels.iter().any(|label| label == &stored) {
                other_labels.push(stored);
            }
            continue;
        }
        let fib = &mut block[off..off + fib_len];
        write_fib_target(fib, index_slots, device, disk, &chosen);
        patched += 1;
    }
    if patched > 0 {
        vol.write_block_into(entry.first_block, &block)?;
    }
    Ok((patched, skipped))
}

fn choose_reset_path(vol: &Volume, path: &[u8], chain: &[u8], index_slots: usize) -> Option<Vec<u8>> {
    let mut candidates = Vec::new();
    // Path `6 → …` and this folder at `14 → 6`: write `14` in front of the existing `6`.
    if chain.last().is_some_and(|slot| path.first() == Some(slot)) {
        candidates.push(reroot_path(path, chain, false));
    }
    if !chain.is_empty() {
        candidates.push(reroot_path(path, chain, true));
    }
    candidates.push(path.to_vec());
    for candidate in &candidates {
        if let Some(found) = path_ending_on_file(vol, candidate, index_slots) {
            return Some(found);
        }
    }
    // The stored path names this folder. Keep the folders above it even if the file is missing.
    if chain.last().is_some_and(|slot| path.first() == Some(slot)) {
        let rooted = reroot_path(path, chain, false);
        if rooted.len() <= index_slots {
            return Some(rooted);
        }
    }
    None
}

/// `whole` prepends every slot of `chain`. Otherwise only the folders above this one are prepended.
fn reroot_path(path: &[u8], chain: &[u8], whole: bool) -> Vec<u8> {
    if chain.is_empty() {
        return path.to_vec();
    }
    let prefix = if whole {
        chain
    } else {
        &chain[..chain.len() - 1]
    };
    let mut out = prefix.to_vec();
    out.extend_from_slice(path);
    out
}

fn path_ending_on_file(vol: &Volume, slots: &[u8], index_slots: usize) -> Option<Vec<u8>> {
    if slots.is_empty() {
        return None;
    }
    let trimmed = path_through_file(vol, slots);
    if trimmed.is_empty() || trimmed.len() > index_slots {
        return None;
    }
    if trimmed.len() < slots.len() {
        return Some(trimmed);
    }
    let mut dir = DirId::ROOT;
    for (step, &slot) in trimmed.iter().enumerate() {
        let listing = vol.read_dir(dir).ok()?;
        let entry = listing.entries.iter().find(|entry| entry.index == slot)?;
        if entry.file_type != FileType::Directory {
            return Some(trimmed);
        }
        if step + 1 == trimmed.len() {
            return None;
        }
        dir = DirId(entry.first_block);
    }
    None
}

/// After this volume's device byte or label changes, rewrite tracks that still
/// name `previous_label` (the 7 characters a bank stores). Other disk names stay.
pub fn retarget_banks_from_label(
    vol: &mut Volume,
    previous_label: &str,
) -> Result<usize, BankPathError> {
    let (device, disk) = this_disk(vol)?;
    let mut banks = Vec::new();
    collect_banks(vol, DirId::ROOT, &mut banks)?;
    let mut patched = 0usize;
    for (dir, index) in banks {
        patched += retarget_one(
            vol,
            dir,
            index,
            device,
            &disk,
            &[],
            true,
            Some(previous_label),
        )?;
    }
    Ok(patched)
}

/// Stamp this disk's device and 7-character name onto every bank in `dir` and below.
/// Slot numbers stay counted from the volume root.
pub fn retarget_banks_under(vol: &mut Volume, dir: DirId) -> Result<usize, BankPathError> {
    let (device, disk) = this_disk(vol)?;
    let mut banks = Vec::new();
    collect_banks(vol, dir, &mut banks)?;
    let mut patched = 0usize;
    for (bank_dir, index) in banks {
        patched += retarget_one(vol, bank_dir, index, device, &disk, &[], false, None)?;
    }
    Ok(patched)
}

/// Point every used track in the selected banks at this disk's device and 7-character name.
/// Slot numbers stay as they are.
pub fn retarget_bank_labels(
    vol: &mut Volume,
    dir: DirId,
    indexes: &[u8],
) -> Result<usize, BankPathError> {
    let (device, disk) = this_disk(vol)?;
    let mut patched = 0usize;
    for index in indexes {
        patched += retarget_one(vol, dir, *index, device, &disk, &[], false, None)?;
    }
    Ok(patched)
}

/// Replace slot chains in every bank on the volume whose 7-character name is this disk's.
pub(crate) fn rewrite_bank_slot_paths(
    vol: &mut Volume,
    replacements: &[(Vec<u8>, Vec<u8>)],
) -> Result<usize, BankPathError> {
    if replacements.is_empty() {
        return Ok(0);
    }
    let (device, disk) = this_disk(vol)?;
    let mut banks = Vec::new();
    collect_banks(vol, DirId::ROOT, &mut banks)?;
    let mut patched = 0usize;
    for (dir, index) in banks {
        patched += retarget_one(
            vol,
            dir,
            index,
            device,
            &disk,
            replacements,
            true,
            None,
        )?;
    }
    Ok(patched)
}

/// Banks copied onto `vol`. A track whose path was part of the copy is rewritten to
/// name `vol` (even when the FIB still says an old floppy label such as ASRBOOT).
/// A track that names another disk and whose path was not copied is left alone.
pub(crate) fn rewrite_copied_banks(
    vol: &mut Volume,
    banks: &[(DirId, u8)],
    replacements: &[(Vec<u8>, Vec<u8>)],
    source_label: &[u8; 12],
) -> Result<usize, BankPathError> {
    let (device, disk) = this_disk(vol)?;
    let expected = disk_text(&source_label[..DISK_NAME_LEN]);
    let mut patched = 0usize;
    for &(dir, index) in banks {
        patched += retarget_one(
            vol,
            dir,
            index,
            device,
            &disk,
            replacements,
            true,
            Some(expected.as_str()),
        )?;
    }
    Ok(patched)
}

fn this_disk(vol: &Volume) -> Result<(u8, [u8; DISK_NAME_LEN]), BankPathError> {
    let identity = vol.identity()?;
    let mut disk = [b' '; DISK_NAME_LEN];
    disk.copy_from_slice(&identity.volume_label[..DISK_NAME_LEN]);
    Ok((identity.device_id, disk))
}

fn collect_banks(vol: &Volume, dir: DirId, out: &mut Vec<(DirId, u8)>) -> Result<(), BankPathError> {
    let listing = vol.read_dir(dir)?;
    for entry in listing.entries {
        if is_bank_file(entry.file_type) {
            out.push((dir, entry.index));
        } else if entry.file_type == FileType::Directory {
            collect_banks(vol, DirId(entry.first_block), out)?;
        }
    }
    Ok(())
}

fn retarget_one(
    vol: &mut Volume,
    dir: DirId,
    index: u8,
    device: u8,
    disk: &[u8; DISK_NAME_LEN],
    replacements: &[(Vec<u8>, Vec<u8>)],
    only_matches: bool,
    expected_label: Option<&str>,
) -> Result<usize, BankPathError> {
    let entry = vol.entry_at(dir, index)?;
    if !is_bank_file(entry.file_type) {
        return Ok(0);
    }
    let mut block = [0u8; 512];
    vol.read_block_into(entry.first_block, &mut block)?;
    let Some(fib_len) = thoralt_fib_len(&block) else {
        if only_matches {
            return Ok(0);
        }
        return Err(BankPathError::NotThoralt);
    };
    let index_slots = if fib_len == FIB_LEN_ASR { 12 } else { 6 };
    let this_name = disk_text(disk);
    let expected = expected_label.unwrap_or(this_name.as_str());
    let mut patched = 0usize;
    for n in 0..THORALT_FIB_COUNT {
        let off = THORALT_FIB_OFF + n * fib_len;
        if off + fib_len > block.len() {
            break;
        }
        let raw = read_fib_path(&block[off..off + fib_len], index_slots);
        if raw.is_empty() {
            continue;
        }
        // Banks often still name an old floppy (ASRBOOT) while the files live on the
        // volume we copied from. On a cross-disk copy (`expected_label` set), a path we
        // just brought along is retargeted even when the FIB label differs. Same-volume
        // slot rewrites still require the FIB to name this disk, so a track that truly
        // points at another disk is left alone.
        let fib_name = read_disk_name(&block[off..off + fib_len]);
        let replaced = apply_replacements(&raw, replacements);
        let from_other_disk = expected_label.is_some();
        let path = match replaced {
            Some(next) if from_other_disk || fib_name == expected || !only_matches => next,
            Some(_) => continue,
            None if only_matches && fib_name != expected => continue,
            None if only_matches && !replacements.is_empty() => continue,
            None => path_through_file(vol, &raw),
        };
        let trimmed = path_through_file(vol, &path);
        let path = if trimmed.len() < path.len() { trimmed } else { path };
        if path.len() > index_slots {
            continue;
        }
        let fib = &mut block[off..off + fib_len];
        write_fib_target(fib, index_slots, device, disk, &path);
        patched += 1;
    }
    if patched > 0 {
        vol.write_block_into(entry.first_block, &block)?;
    }
    Ok(patched)
}

fn apply_replacements(path: &[u8], replacements: &[(Vec<u8>, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut ordered: Vec<_> = replacements.iter().collect();
    ordered.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
    for (old, new) in ordered {
        if old.is_empty() {
            continue;
        }
        if path == old.as_slice() {
            return Some(new.clone());
        }
        if path.starts_with(old) {
            let mut next = new.clone();
            next.extend_from_slice(&path[old.len()..]);
            return Some(next);
        }
    }
    None
}

/// Destination identity plus per-source-path slot remaps.
#[derive(Debug, Clone)]
pub struct PathRemap {
    pub dst_device_id: u8,
    pub dst_volume_label: [u8; 12],
    paths: HashMap<Vec<u8>, Vec<u8>>,
}

impl PathRemap {
    pub fn new(dst_device_id: u8, dst_volume_label: [u8; 12]) -> Self {
        Self {
            dst_device_id,
            dst_volume_label,
            paths: HashMap::new(),
        }
    }

    /// Map a source directory path (slot indices from volume root) to the destination path.
    pub fn insert_path(&mut self, src: Vec<u8>, dst: Vec<u8>) {
        self.paths.insert(src, dst);
    }
}

fn read_record(data: &[u8], off: usize) -> Option<(u8, [u8; 12], u8, [u8; 8])> {
    if off + BANK_PATH_RECORD_LEN > data.len() {
        return None;
    }
    if &data[off..off + 4] != BANK_PATH_RECORD_MAGIC {
        return None;
    }
    let device = data[off + 4];
    let mut vol = [0u8; 12];
    vol.copy_from_slice(&data[off + 5..off + 17]);
    let depth = data[off + 17];
    let mut slots = [0xFFu8; 8];
    slots.copy_from_slice(&data[off + 18..off + 26]);
    Some((device, vol, depth, slots))
}

fn write_record(
    data: &mut [u8],
    off: usize,
    device: u8,
    vol: &[u8; 12],
    depth: u8,
    slots: &[u8; 8],
) {
    data[off..off + 4].copy_from_slice(BANK_PATH_RECORD_MAGIC);
    data[off + 4] = device;
    data[off + 5..off + 17].copy_from_slice(vol);
    data[off + 17] = depth;
    data[off + 18..off + 26].copy_from_slice(slots);
}

fn source_path(slots: &[u8; 8], depth: u8) -> Vec<u8> {
    let n = depth.min(8) as usize;
    slots[..n].to_vec()
}

fn thoralt_fib_len(bank: &[u8]) -> Option<usize> {
    if bank.len() < 8 {
        return None;
    }
    let size_units = u32::from_le_bytes(bank[0..4].try_into().ok()?);
    if size_units != THORALT_SIZE_UNITS {
        return None;
    }
    let machine = u32::from_le_bytes(bank[4..8].try_into().ok()?);
    if machine == MACHINE_ASR10 {
        Some(FIB_LEN_ASR)
    } else {
        Some(FIB_LEN_EPS)
    }
}

fn disk_name_from_label(label: &[u8; 12]) -> [u8; DISK_NAME_LEN] {
    let mut name = [b' '; DISK_NAME_LEN];
    name.copy_from_slice(&label[..DISK_NAME_LEN]);
    name
}

/// Drop pointer bytes that follow the file. The sampler stops when the slot is not a directory.
fn path_through_file(vol: &Volume, slots: &[u8]) -> Vec<u8> {
    let mut dir = DirId::ROOT;
    let mut out = Vec::new();
    for &slot in slots {
        let Ok(listing) = vol.read_dir(dir) else {
            return slots.to_vec();
        };
        let Some(entry) = listing.entries.iter().find(|entry| entry.index == slot) else {
            return slots.to_vec();
        };
        out.push(slot);
        if entry.file_type != FileType::Directory {
            return out;
        }
        dir = DirId(entry.first_block);
    }
    out
}

fn read_fib_path(fib: &[u8], index_slots: usize) -> Vec<u8> {
    let mut path = Vec::new();
    for i in 0..index_slots {
        let lo = fib[4 + i * 2];
        if lo == 0 || lo > 38 {
            break;
        }
        path.push(lo);
    }
    path
}

fn write_fib_target(fib: &mut [u8], index_slots: usize, device: u8, disk: &[u8; DISK_NAME_LEN], path: &[u8]) {
    let pointer_count = 1 + index_slots;
    for i in 0..pointer_count {
        let at = 2 + i * 2;
        let lo = if i == 0 {
            device
        } else if i - 1 < path.len() {
            path[i - 1]
        } else {
            0
        };
        let hi = if i < DISK_NAME_LEN {
            disk[i]
        } else {
            fib[at + 1]
        };
        fib[at] = lo;
        fib[at + 1] = hi;
    }
}

fn remap_thoralt_fibs(bank: &mut [u8], map: &PathRemap, fib_len: usize) -> RemapReport {
    let index_slots = if fib_len == FIB_LEN_ASR { 12 } else { 6 };
    let disk = disk_name_from_label(&map.dst_volume_label);
    let mut report = RemapReport {
        patched: 0,
        unmatched: 0,
    };
    for n in 0..THORALT_FIB_COUNT {
        let off = THORALT_FIB_OFF + n * fib_len;
        if off + fib_len > bank.len() {
            break;
        }
        let path = read_fib_path(&bank[off..off + fib_len], index_slots);
        if path.is_empty() {
            continue;
        }
        if let Some(dst_path) = map.paths.get(&path) {
            let fib = &mut bank[off..off + fib_len];
            write_fib_target(fib, index_slots, map.dst_device_id, &disk, dst_path);
            report.patched += 1;
        } else {
            report.unmatched += 1;
        }
    }
    report
}

/// Rewrite bank file pointers for `map`.
///
/// A Thoralt 1536-byte bank is updated in its file info blocks. Any other buffer
/// is scanned for the synthetic `IPTH` table.
pub fn remap_bank_paths(bank: &mut [u8], map: &PathRemap) -> Result<RemapReport, BankPathError> {
    if let Some(fib_len) = thoralt_fib_len(bank) {
        return Ok(remap_thoralt_fibs(bank, map, fib_len));
    }
    if BANK_PATH_TABLE_OFF >= bank.len() {
        return Err(BankPathError::TableOutOfBounds(BANK_PATH_TABLE_OFF));
    }

    let mut report = RemapReport {
        patched: 0,
        unmatched: 0,
    };

    let mut off = BANK_PATH_TABLE_OFF;
    while off + 4 <= bank.len() && &bank[off..off + 4] == BANK_PATH_RECORD_MAGIC {
        if off + BANK_PATH_RECORD_LEN > bank.len() {
            break;
        }
        let (_dev, _vol, depth, slots) = read_record(bank, off).expect("magic matched");
        let src_path = source_path(&slots, depth);
        if let Some(dst_path) = map.paths.get(&src_path) {
            let depth = dst_path.len().min(8) as u8;
            let mut new_slots = [0xFFu8; 8];
            for (i, &s) in dst_path.iter().enumerate().take(8) {
                new_slots[i] = s;
            }
            write_record(
                bank,
                off,
                map.dst_device_id,
                &map.dst_volume_label,
                depth,
                &new_slots,
            );
            report.patched += 1;
        } else {
            report.unmatched += 1;
        }
        off = off.saturating_add(BANK_PATH_TABLE_STRIDE);
        if off >= bank.len() {
            break;
        }
    }

    Ok(report)
}

/// Build a [`PathRemap`] for copying banks from `src` to `dst`.
///
/// Destination device id and volume label come from `dst`'s ID block. Path slot
/// mappings are inferred by matching directory entry names at parallel paths on
/// both volumes (same relative folder/file names from root).
pub fn build_cross_volume_path_remap(
    src: &Volume,
    dst: &Volume,
) -> Result<PathRemap, VolumeError> {
    let dst_id = dst.identity()?;
    // Bytes 31–37 are the bank-visible name. Bytes 38–39 are the "ID" marker.
    let mut label = [b' '; 12];
    label[..DISK_NAME_LEN].copy_from_slice(&dst_id.volume_label[..DISK_NAME_LEN]);
    let mut map = PathRemap::new(dst_id.device_id, label);
    map_matching_tree(src, dst, DirId::ROOT, DirId::ROOT, &[], &[], &mut map)?;
    Ok(map)
}

fn map_matching_tree(
    src: &Volume,
    dst: &Volume,
    src_dir: DirId,
    dst_dir: DirId,
    src_prefix: &[u8],
    dst_prefix: &[u8],
    map: &mut PathRemap,
) -> Result<(), VolumeError> {
    let src_list = src.read_dir(src_dir)?;
    let dst_list = dst.read_dir(dst_dir)?;
    for se in &src_list.entries {
        let Some(de) = dst_list
            .entries
            .iter()
            .find(|e| e.name.as_str() == se.name.as_str())
        else {
            continue;
        };
        let mut sp = src_prefix.to_vec();
        sp.push(se.index);
        let mut dp = dst_prefix.to_vec();
        dp.push(de.index);
        map.insert_path(sp.clone(), dp.clone());
        if se.file_type == FileType::Directory && de.file_type == FileType::Directory {
            map_matching_tree(
                src,
                dst,
                DirId(se.first_block),
                DirId(de.first_block),
                &sp,
                &dp,
                map,
            )?;
        }
    }
    Ok(())
}