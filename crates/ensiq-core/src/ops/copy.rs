//! Copy a directory entry from one volume to another (streaming).

use super::bank_path::{remap_bank_paths, BankPathError};
use super::PathRemap;
use crate::fs::read_fat_entry;
use crate::{
    DirEntry, DirId, EnsoniqName, FileType, Volume, VolumeError, BLOCK_SIZE, DIR_MAX_ENTRIES,
};
use std::collections::HashSet;

#[derive(Debug, Clone, Default)]
pub struct CopyOpts {
    pub rewrite_banks: bool,
    pub path_remap: Option<PathRemap>,
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error(transparent)]
    Volume(#[from] VolumeError),
    #[error(transparent)]
    BankPath(#[from] BankPathError),
    #[error("rewrite_banks requires path_remap")]
    PathRemapRequired,
    #[error("cannot copy entry type {:?}", _0)]
    NotCopyable(FileType),
}

/// Copy the file at `src_dir`/`src_index` on `src` into `dst_dir` as `dst_name`.
pub fn copy_entry(
    src: &Volume,
    src_dir: DirId,
    src_index: u8,
    dst: &mut Volume,
    dst_dir: DirId,
    dst_name: &EnsoniqName,
    opts: CopyOpts,
) -> Result<u8, CopyError> {
    copy_entry_at(src, src_dir, src_index, dst, dst_dir, dst_name, opts, None)
}

/// Like [`copy_entry`], but takes slot `preferred` in `dst_dir` when it is valid and free.
pub(crate) fn copy_entry_at(
    src: &Volume,
    src_dir: DirId,
    src_index: u8,
    dst: &mut Volume,
    dst_dir: DirId,
    dst_name: &EnsoniqName,
    opts: CopyOpts,
    preferred: Option<u8>,
) -> Result<u8, CopyError> {
    if opts.rewrite_banks && opts.path_remap.is_none() {
        return Err(CopyError::PathRemapRequired);
    }

    let entry = src.entry_at(src_dir, src_index)?;

    if matches!(
        entry.file_type,
        FileType::Empty | FileType::ParentLink | FileType::Directory
    ) {
        return Err(CopyError::NotCopyable(entry.file_type));
    }

    let listing = dst.read_dir(dst_dir)?;
    if listing.used >= DIR_MAX_ENTRIES {
        return Err(CopyError::Volume(VolumeError::DirectoryFull));
    }
    if listing.entries.iter().any(|e| e.name.as_str() == dst_name.as_str()) {
        return Err(CopyError::Volume(VolumeError::DuplicateName(
            dst_name.clone(),
        )));
    }

    let payload_blocks = entry.size_blocks;
    dst.ensure_writable()?;
    let first = dst.allocate_contiguous(payload_blocks)?;
    let result = write_copy(src, &entry, dst, dst_dir, dst_name, &opts, first, preferred);
    if result.is_err() {
        // Give the reserved blocks back; nothing points at them.
        let _ = dst.free_block_run(first, payload_blocks);
    }
    result
}

fn write_copy(
    src: &Volume,
    entry: &DirEntry,
    dst: &mut Volume,
    dst_dir: DirId,
    dst_name: &EnsoniqName,
    opts: &CopyOpts,
    first: u32,
    preferred: Option<u8>,
) -> Result<u8, CopyError> {
    let payload_blocks = entry.size_blocks;
    dst.ensure_run_writable(first, payload_blocks)?;

    let mut block_buf = [0u8; BLOCK_SIZE as usize];
    let cont = contiguous_count(entry);
    let mut blocks_written = 0u32;

    for i in 0..cont {
        if blocks_written >= payload_blocks {
            break;
        }
        src.read_block_into(entry.first_block + i, &mut block_buf)?;
        if opts.rewrite_banks && super::bank_path::is_bank_file(entry.file_type) {
            if let Some(map) = &opts.path_remap {
                remap_bank_paths(&mut block_buf, map)?;
            }
        }
        dst.write_block_into(first + blocks_written, &block_buf)?;
        blocks_written += 1;
    }

    if blocks_written < payload_blocks && cont > 0 {
        let last_contiguous = entry.first_block + cont - 1;
        let mut fat_val = read_fat_entry(src, last_contiguous)?;
        let mut visited = HashSet::new();
        while fat_val != 1 && blocks_written < payload_blocks {
            if !visited.insert(fat_val) {
                return Err(CopyError::Volume(VolumeError::FatChainCycle(fat_val)));
            }
            src.read_block_into(fat_val, &mut block_buf)?;
            dst.write_block_into(first + blocks_written, &block_buf)?;
            blocks_written += 1;
            if blocks_written >= payload_blocks {
                break;
            }
            fat_val = read_fat_entry(src, fat_val)?;
        }
    }

    let mut copied = DirEntry {
        name: dst_name.clone(),
        file_type: entry.file_type,
        index: 0,
        size_blocks: payload_blocks,
        contiguous_blocks: payload_blocks,
        first_block: first,
        is_presentation_slot: false,
    };

    dst.link_run(first, blocks_written)?;
    let slot = dst.pick_slot(dst_dir, preferred)?;
    copied.index = slot;
    dst.write_dir_entry(dst_dir, slot, &copied)?;

    Ok(slot)
}

fn contiguous_count(entry: &DirEntry) -> u32 {
    if entry.contiguous_blocks > 0 {
        entry.contiguous_blocks.min(entry.size_blocks)
    } else {
        entry.size_blocks
    }
}