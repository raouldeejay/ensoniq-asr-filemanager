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

    write_formatted_image(path, size_bytes, total_blocks, label)?;

    Ok(FormatReport { capacity_class })
}

fn write_formatted_image(
    path: &Path,
    size_bytes: u64,
    total_blocks: u32,
    label: &EnsoniqName,
) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.set_len(size_bytes)?;
    file.seek(SeekFrom::Start(0))?;

    // Block 0 left zeroed (boot/reserved on hardware).

    // Block 1: device ID + volume label.
    let mut dev = [0u8; BLOCK_SIZE as usize];
    dev[0x26] = b'I';
    dev[0x27] = b'D';
    dev[30] = 0xFF;
    let name = label.as_str();
    let name_bytes = name.as_bytes();
    let n = name_bytes.len().min(12);
    dev[31..31 + n].copy_from_slice(&name_bytes[..n]);
    write_block(&mut file, DEVICE_ID_BLOCK, &dev)?;

    // Block 2: OS / free-block count.
    let free = total_blocks.saturating_sub(RESERVED_BLOCKS);
    let mut os_blk = [0u8; BLOCK_SIZE as usize];
    os_blk[0..4].copy_from_slice(&free.to_be_bytes());
    write_block(&mut file, OS_BLOCK, &os_blk)?;

    // Blocks 3–4: empty root directory.
    let empty_dir = [0u8; BLOCK_SIZE as usize];
    write_block(&mut file, ROOT_DIR_BLOCK, &empty_dir)?;
    write_block(&mut file, ROOT_DIR_BLOCK + 1, &empty_dir)?;

    // FAT: mark system blocks EOF, zero = free data blocks.
    let fat_blocks_needed = fat_sector_count(total_blocks);
    let mut fat_buf = vec![0u8; (fat_blocks_needed as usize) * BLOCK_SIZE as usize];
    for b in 0..RESERVED_BLOCKS {
        put_fat_in_buffer(&mut fat_buf, b, 1);
    }
    // Trailer on first FAT sector.
    let first = fat_buf.len().min(BLOCK_SIZE as usize);
    if first >= 512 {
        fat_buf[510] = FAT_TRAILER[0];
        fat_buf[511] = FAT_TRAILER[1];
    }
    for i in 0..fat_blocks_needed {
        let off = (i as usize) * BLOCK_SIZE as usize;
        let chunk = &fat_buf[off..off + BLOCK_SIZE as usize];
        write_block(&mut file, FAT_START_BLOCK as u32 + i, chunk)?;
    }

    file.sync_all()?;
    Ok(())
}

pub(crate) fn fat_sector_count(total_blocks: u32) -> u32 {
    let entries = total_blocks.max(1);
    entries.div_ceil(FAT_ENTRIES_PER_BLOCK)
}

pub(crate) fn put_fat_in_buffer(fat: &mut [u8], block: u32, value: u32) {
    let fat_start = FAT_START_BLOCK as usize;
    let fat_block = fat_start + block as usize / FAT_ENTRIES_PER_BLOCK as usize;
    let pos = (block as usize % FAT_ENTRIES_PER_BLOCK as usize) * 3;
    let off = fat_block * BLOCK_SIZE as usize + pos;
    if off + 3 > fat.len() {
        return;
    }
    fat[off] = ((value >> 16) & 0xFF) as u8;
    fat[off + 1] = ((value >> 8) & 0xFF) as u8;
    fat[off + 2] = (value & 0xFF) as u8;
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
