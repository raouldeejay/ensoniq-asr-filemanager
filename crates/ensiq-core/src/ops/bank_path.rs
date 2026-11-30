//! Remap instrument path references inside bank payloads.
//!
//! # Layout assumptions (synthetic, testable)
//!
//! Public Thoralt/ChickenSys descriptions agree that ASR banks store **device ID**,
//! **12-character volume label**, and a **sequence of directory slot indices**
//! (EPS paths are shallower; ASR may use more depth). Exact on-disk FIB offsets for
//! production banks are not vendored here (GPL). This module uses a **documented
//! synthetic table** so remapping logic is unit-tested without pasting external
//! source.
//!
//! Within the bank file payload (bytes after the 512-byte Giebler header when stored
//! on-volume, or offset 0 inside the raw payload blob):
//!
//! | Field | Offset | Size |
//! |-------|--------|------|
//! | Path record table | `BANK_PATH_TABLE_OFF` (0x40) | stride `BANK_PATH_TABLE_STRIDE` (32) |
//! | Record magic | +0 | 4 (`b"IPTH"`) |
//! | SCSI device id | +4 | 1 |
//! | Volume label | +5 | 12 (space padded) |
//! | Path depth | +17 | 1 (count of active slots) |
//! | Slot indices | +18 | 8 (0xFF = unused) |
//!
//! Records are scanned until magic is not `IPTH` or `off + stride > len`.

use crate::{DirId, FileType, Volume, VolumeError};
use std::collections::HashMap;

pub const BANK_PATH_RECORD_MAGIC: &[u8; 4] = b"IPTH";
pub const BANK_PATH_TABLE_OFF: usize = 0x40;
pub const BANK_PATH_TABLE_STRIDE: usize = 32;
pub const BANK_PATH_RECORD_LEN: usize = 26;

#[derive(Debug, thiserror::Error)]
pub enum BankPathError {
    #[error("bank buffer too small for path table at offset {0}")]
    TableOutOfBounds(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemapReport {
    pub patched: usize,
    pub unmatched: usize,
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

/// Scan the synthetic path table and rewrite matching records per `map`.
pub fn remap_bank_paths(bank: &mut [u8], map: &PathRemap) -> Result<RemapReport, BankPathError> {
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
    let mut map = PathRemap::new(dst_id.device_id, dst_id.volume_label);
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