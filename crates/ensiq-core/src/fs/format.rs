//! Create a fresh raw Ensoniq ASR-family SCSI image (EpsLin-style layout).

use super::capacity::{check_capacity, CapacityClass, Force};
use super::dir::EnsoniqName;
use super::file::{FAT_ENTRIES_PER_BLOCK, FAT_START_BLOCK};
use super::volume::BLOCK_SIZE;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

/// Minimum logical blocks for device/OS/root/FAT bootstrap.
const RESERVED_BLOCKS: u32 = 6;
const DEVICE_ID_BLOCK: u32 = 1;
const OS_BLOCK: u32 = 2;
const ROOT_DIR_BLOCK: u32 = 3;
const FAT_TRAILER: &[u8; 2] = b"FB";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatReport {
    pub capacity_class: CapacityClass,
    /// The host kept the new file in one extent, or could not say.
    pub contiguous: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("image size must be a multiple of {BLOCK_SIZE} bytes")]
    UnalignedSize,
    #[error("image too small (need at least {RESERVED_BLOCKS} blocks)")]
    TooSmall,
    #[error(transparent)]
    Capacity(#[from] super::capacity::CapacityPolicyError),
    #[error("host has {available} bytes free but {needed} bytes are required")]
    InsufficientHostSpace { available: u64, needed: u64 },
    #[error("image size exceeds 8 GiB without force confirmation")]
    CapacityRefused,
}

/// Host free space at `path` (file or directory).
pub struct AvailableSpace;

impl AvailableSpace {
    pub fn at(path: &Path) -> std::io::Result<u64> {
        host_available_bytes(path)
    }
}

/// Write a fresh formatted Ensoniq volume to `path` with capacity `size_bytes`.
pub fn format_asr_image(
    path: &Path,
    size_bytes: u64,
    label: &EnsoniqName,
    force: Force,
) -> Result<FormatReport, FormatError> {
    format_asr_image_with_available(path, size_bytes, label, force, None)
}

/// Like [`format_asr_image`], but `host_available` overrides free-space on the host
/// (`None` = `statvfs` on the output file's parent directory).
pub fn format_asr_image_with_available(
    path: &Path,
    size_bytes: u64,
    label: &EnsoniqName,
    force: Force,
    host_available: Option<u64>,
) -> Result<FormatReport, FormatError> {
    if size_bytes % BLOCK_SIZE != 0 {
        return Err(FormatError::UnalignedSize);
    }
    let total_blocks = (size_bytes / BLOCK_SIZE) as u32;
    if total_blocks < RESERVED_BLOCKS {
        return Err(FormatError::TooSmall);
    }

    let capacity_class = check_capacity(size_bytes, force).map_err(|_| FormatError::CapacityRefused)?;

    let available = match host_available {
        Some(n) => n,
        None => {
            if let Some(parent) = path.parent() {
                let parent = if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                };
                host_available_bytes(parent)?
            } else {
                u64::MAX
            }
        }
    };
    if available < size_bytes {
        return Err(FormatError::InsufficientHostSpace {
            available,
            needed: size_bytes,
        });
    }

    let contiguous = write_formatted_image(path, size_bytes, total_blocks, label)?;

    Ok(FormatReport {
        capacity_class,
        contiguous,
    })
}

fn write_formatted_image(
    path: &Path,
    size_bytes: u64,
    total_blocks: u32,
    label: &EnsoniqName,
) -> std::io::Result<bool> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    let reserved = super::extent::reserve_one_extent(&file, size_bytes);
    file.set_len(size_bytes)?;
    file.seek(SeekFrom::Start(0))?;

    // Block 0 left zeroed. A hard disk's unused blocks stay zero; 6D B6 is the floppy filler.

    let fat_blocks_needed = fat_sector_count(total_blocks);
    let first_data = FAT_START_BLOCK as u32 + fat_blocks_needed;
    let free = total_blocks.saturating_sub(first_data);

    // Block 2 first, so the device block can carry the copy the ASR writes at 0x28.
    let mut os_blk = [0u8; BLOCK_SIZE as usize];
    os_blk[0..4].copy_from_slice(&free.to_be_bytes());
    os_blk[28] = b'O';
    os_blk[29] = b'S';
    write_block(&mut file, OS_BLOCK, &os_blk)?;

    // Block 1: version 2, 512-byte blocks, the real block count, 7-character label.
    let mut dev = [0u8; BLOCK_SIZE as usize];
    dev[1] = 0x80; // set on both reference disks and by EpsLin
    dev[2] = 0x02;
    dev[0x0a..0x0e].copy_from_slice(&512u32.to_be_bytes());
    dev[0x0e..0x12].copy_from_slice(&total_blocks.to_be_bytes());
    dev[0x1e] = 0xFF;
    let name_bytes = label.as_str().as_bytes();
    let n = name_bytes.len().min(7);
    dev[31..31 + n].copy_from_slice(&name_bytes[..n]);
    for byte in &mut dev[31 + n..38] {
        *byte = b' ';
    }
    dev[0x26] = b'I';
    dev[0x27] = b'D';
    dev[0x28..0x50].copy_from_slice(&os_blk[..0x28]);
    write_block(&mut file, DEVICE_ID_BLOCK, &dev)?;

    // Blocks 3–4: empty root. The second block ends in DR.
    let empty_dir = [0u8; BLOCK_SIZE as usize];
    write_block(&mut file, ROOT_DIR_BLOCK, &empty_dir)?;
    let mut root_tail = [0u8; BLOCK_SIZE as usize];
    root_tail[510] = b'D';
    root_tail[511] = b'R';
    write_block(&mut file, ROOT_DIR_BLOCK + 1, &root_tail)?;

    // Every allocation block ends in FB. The header and the table are marked in use.
    let mut fat_buf = vec![0u8; (fat_blocks_needed as usize) * BLOCK_SIZE as usize];
    for index in 0..fat_blocks_needed as usize {
        let off = index * BLOCK_SIZE as usize;
        fat_buf[off + 510] = FAT_TRAILER[0];
        fat_buf[off + 511] = FAT_TRAILER[1];
    }
    for block in 0..first_data {
        let off = (block as usize / FAT_ENTRIES_PER_BLOCK as usize) * BLOCK_SIZE as usize
            + (block as usize % FAT_ENTRIES_PER_BLOCK as usize) * 3;
        fat_buf[off + 2] = 1;
    }
    for i in 0..fat_blocks_needed {
        let off = (i as usize) * BLOCK_SIZE as usize;
        let chunk = &fat_buf[off..off + BLOCK_SIZE as usize];
        write_block(&mut file, FAT_START_BLOCK as u32 + i, chunk)?;
    }

    file.sync_all()?;
    Ok(reserved || super::extent::file_is_one_extent(path))
}

pub(crate) fn first_file_block(total_blocks: u32) -> u32 {
    FAT_START_BLOCK as u32 + fat_sector_count(total_blocks.max(1))
}

pub(crate) fn fat_sector_count(total_blocks: u32) -> u32 {
    let entries = total_blocks.max(1);
    entries.div_ceil(FAT_ENTRIES_PER_BLOCK)
}

fn write_block(file: &mut File, block: u32, data: &[u8]) -> std::io::Result<()> {
    assert_eq!(data.len(), BLOCK_SIZE as usize);
    file.seek(SeekFrom::Start(block as u64 * BLOCK_SIZE))?;
    file.write_all(data)
}

#[cfg(unix)]
fn host_available_bytes(path: &Path) -> std::io::Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let cpath = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path"))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(not(unix))]
fn host_available_bytes(path: &Path) -> std::io::Result<u64> {
    let _ = path;
    // Best-effort: assume plenty of space when statvfs is unavailable.
    Ok(u64::MAX / 4)
}
