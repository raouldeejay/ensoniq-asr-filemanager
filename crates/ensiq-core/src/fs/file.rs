//! Read file payloads from Ensoniq volumes and write Giebler EFE headers.

use super::dir::{DirEntry, EnsoniqName, FileType};
use super::volume::{Volume, VolumeError, BLOCK_SIZE};
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::Path;

pub(crate) const FAT_START_BLOCK: u64 = 5;
pub(crate) const FAT_ENTRIES_PER_BLOCK: u32 = 170;

/// Build a 512-byte Giebler single-file header (ASR-style markers for sniff compatibility).
pub(crate) fn giebler_efe_header(entry: &DirEntry) -> [u8; BLOCK_SIZE as usize] {
    let mut header = [0u8; BLOCK_SIZE as usize];
    header[0] = 0x0D;
    header[1] = 0x0A;
    let label = format!("ASR File: {} ", entry.name.as_str());
    let label_bytes = label.as_bytes();
    let n = label_bytes.len().min(0x2D);
    header[2..2 + n].copy_from_slice(&label_bytes[..n]);
    header[0x2F] = 0x0D;
    header[0x30] = 0x0A;
    header[0x31] = 0x1A;
    header[0x32] = entry.file_type.as_u8();
    header[0x34] = (entry.size_blocks >> 8) as u8;
    header[0x35] = (entry.size_blocks & 0xFF) as u8;
    header[0x36] = (entry.contiguous_blocks >> 8) as u8;
    header[0x37] = (entry.contiguous_blocks & 0xFF) as u8;
    header[0x38] = ((entry.first_block >> 8) & 0xFF) as u8;
    header[0x39] = (entry.first_block & 0xFF) as u8;
    header
}

pub(crate) fn read_fat_entry(volume: &Volume, block: u32) -> Result<u32, VolumeError> {
    let fat_sector = FAT_START_BLOCK + (block / FAT_ENTRIES_PER_BLOCK) as u64;
    let entry_index = block % FAT_ENTRIES_PER_BLOCK;
    let offset = fat_sector * BLOCK_SIZE + (entry_index as u64) * 3;
    if offset + 3 > volume.image_len() {
        return Err(VolumeError::Truncated(block));
    }
    let block_index = (offset / BLOCK_SIZE) as u32;
    let in_block = (offset % BLOCK_SIZE) as usize;
    let mut block_buf = [0u8; BLOCK_SIZE as usize];
    volume.read_block_into(block_index, &mut block_buf)?;
    let raw = &block_buf[in_block..in_block + 3];
    Ok(((raw[0] as u32) << 16) | ((raw[1] as u32) << 8) | (raw[2] as u32))
}

fn contiguous_count(entry: &DirEntry) -> u32 {
    if entry.contiguous_blocks > 0 {
        entry.contiguous_blocks.min(entry.size_blocks)
    } else {
        entry.size_blocks
    }
}

pub(crate) fn extract_efe(volume: &Volume, entry: &DirEntry, dest: &Path) -> Result<(), VolumeError> {
    if matches!(
        entry.file_type,
        FileType::Empty | FileType::ParentLink | FileType::Directory
    ) {
        return Err(VolumeError::NotExtractable(entry.file_type));
    }

    let mut out = File::create(dest)?;
    let header = giebler_efe_header(entry);
    out.write_all(&header)?;

    let start = entry.first_block;
    let cont = contiguous_count(entry);
    let payload_blocks = entry.size_blocks;
    let mut block_buf = [0u8; BLOCK_SIZE as usize];
    let mut blocks_written = 0u32;

    for i in 0..cont {
        if blocks_written >= payload_blocks {
            break;
        }
        volume.read_block_into(start + i, &mut block_buf)?;
        out.write_all(&block_buf)?;
        blocks_written += 1;
    }

    if blocks_written >= payload_blocks {
        return Ok(());
    }

    if cont > 0 {
        let last_contiguous = start + cont - 1;
        let mut fat_val = read_fat_entry(volume, last_contiguous)?;
        let mut visited = HashSet::new();
        while fat_val != 1 && blocks_written < payload_blocks {
            if !visited.insert(fat_val) {
                return Err(VolumeError::FatChainCycle(fat_val));
            }
            volume.read_block_into(fat_val, &mut block_buf)?;
            out.write_all(&block_buf)?;
            blocks_written += 1;
            if blocks_written >= payload_blocks {
                break;
            }
            fat_val = read_fat_entry(volume, fat_val)?;
        }
    }

    Ok(())
}

pub(crate) fn open_dir_by_name(
    volume: &Volume,
    parent: super::dir::DirId,
    name: &EnsoniqName,
) -> Result<super::dir::DirId, VolumeError> {
    let listing = volume.read_dir(parent)?;
    let entry = listing
        .entries
        .iter()
        .find(|e| e.name.as_str() == name.as_str() && e.file_type == FileType::Directory)
        .ok_or_else(|| VolumeError::DirNotFound(name.clone()))?;
    Ok(super::dir::DirId(entry.first_block))
}