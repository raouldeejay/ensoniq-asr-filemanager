//! Install user-supplied ASR OS onto a volume root.

use crate::image_kind::{sniff_image, ImageKind};
use crate::{DirEntry, DirId, EnsoniqName, FileType, Volume, VolumeError, BLOCK_SIZE};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const OS_BLOCK: u32 = 2;
const OS_SIGNATURE_OFF: usize = 28;

#[derive(Debug, thiserror::Error)]
pub enum OsInstallError {
    #[error(transparent)]
    Volume(#[from] VolumeError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("OS source must be a .efa/.efe file or raw Ensoniq image")]
    UnsupportedSource,
    #[error("no operating-system entry found on source volume")]
    NoOsOnSource,
    #[error("source is not a writable/raw Ensoniq volume")]
    SourceOpen,
}

/// Copy ASR OS from a user `.EFA`/`.EFE` or donor image onto root (slot 0 when possible).
pub fn install_os_on_root(vol: &mut Volume, os_source: &Path) -> Result<(), OsInstallError> {
    let is_efa = matches!(
        os_source.extension().and_then(|e| e.to_str()),
        Some(ext) if ext.eq_ignore_ascii_case("efa") || ext.eq_ignore_ascii_case("efe")
    );
    if is_efa {
        install_from_efa(vol, os_source)
    } else {
        install_from_volume(vol, os_source)
    }
}

fn install_from_efa(vol: &mut Volume, path: &Path) -> Result<(), OsInstallError> {
    let listing = vol.read_dir(DirId::ROOT)?;
    let os_name = if listing.entries.iter().any(|e| e.file_type == FileType::OperatingSystem) {
        listing
            .entries
            .iter()
            .find(|e| e.file_type == FileType::OperatingSystem)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| EnsoniqName::new("ASR-OS"))
    } else {
        EnsoniqName::new("ASR-OS")
    };

    for e in listing
        .entries
        .iter()
        .filter(|e| e.file_type == FileType::OperatingSystem)
    {
        vol.clear_dir_slot(DirId::ROOT, e.index)?;
    }

    let slot = vol.put_efe(DirId::ROOT, &os_name, path)?;
    if slot != 0 {
        vol.swap_root_slots(0, slot)?;
    }

    let disk_rom = parse_os_versions_from_source_name(path);
    vol.write_os_block_meta(disk_rom.0, disk_rom.1, true)?;
    Ok(())
}

fn install_from_volume(vol: &mut Volume, path: &Path) -> Result<(), OsInstallError> {
    let sniff = sniff_image(path).map_err(|_| OsInstallError::UnsupportedSource)?;
    if sniff.kind == ImageKind::TranslatorVirtual {
        return Err(OsInstallError::UnsupportedSource);
    }

    let donor = Volume::open(path).map_err(|_| OsInstallError::SourceOpen)?;
    let listing = donor.read_dir(DirId::ROOT)?;
    let os_entry = listing
        .entries
        .iter()
        .find(|e| e.file_type == FileType::OperatingSystem)
        .ok_or(OsInstallError::NoOsOnSource)?;

    let mut os_block = [0u8; BLOCK_SIZE as usize];
    donor.read_os_block_raw(&mut os_block)?;
    let has_sig = os_block[OS_SIGNATURE_OFF..OS_SIGNATURE_OFF + 2] == *b"OS";
    let disk_ver = if has_sig {
        Some((os_block[4], os_block[5]))
    } else {
        None
    };
    let rom_ver = if has_sig {
        Some((os_block[6], os_block[7]))
    } else {
        None
    };

    for e in vol.read_dir(DirId::ROOT)?.entries {
        if e.file_type == FileType::OperatingSystem {
            vol.clear_dir_slot(DirId::ROOT, e.index)?;
        }
    }

    copy_os_payload(vol, &donor, os_entry)?;

    vol.write_os_block_meta(disk_ver, rom_ver, true)?;
    Ok(())
}

fn copy_os_payload(vol: &mut Volume, donor: &Volume, entry: &DirEntry) -> Result<(), OsInstallError> {
    let blocks = entry.size_blocks;
    let first = vol.allocate_contiguous(blocks)?;
    let mut block = [0u8; BLOCK_SIZE as usize];
    for i in 0..blocks {
        donor.read_block_into(entry.first_block + i, &mut block)?;
        vol.write_block_into(first + i, &block)?;
        vol.write_fat_entry(first + i, 1)?;
    }

    let slot = vol.find_empty_slot(DirId::ROOT, false)?;
    let new_entry = DirEntry {
        name: entry.name.clone(),
        file_type: FileType::OperatingSystem,
        index: slot,
        size_blocks: blocks,
        contiguous_blocks: blocks,
        first_block: first,
        is_presentation_slot: false,
    };
    vol.write_dir_entry(DirId::ROOT, slot, &new_entry)?;
    if slot != 0 {
        vol.swap_root_slots(0, slot)?;
    }
    Ok(())
}

type OsVersionPair = (Option<(u8, u8)>, Option<(u8, u8)>);

fn parse_os_versions_from_source_name(path: &Path) -> OsVersionPair {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if let Some(rest) = stem.strip_prefix("ASR") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 3 {
            let maj: u8 = digits[..1].parse().unwrap_or(0);
            let min: u8 = digits[1..].parse().unwrap_or(0);
            if maj > 0 {
                return (Some((maj, min)), None);
            }
        }
    }
    (None, None)
}

/// Patch OS block version fields on a host image file.
pub fn patch_os_block_on_file(path: &Path, disk: (u8, u8), rom: (u8, u8)) -> std::io::Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    file.seek(SeekFrom::Start(OS_BLOCK as u64 * BLOCK_SIZE))?;
    let mut block = [0u8; BLOCK_SIZE as usize];
    file.read_exact(&mut block)?;
    block[4] = disk.0;
    block[5] = disk.1;
    block[6] = rom.0;
    block[7] = rom.1;
    block[28] = b'O';
    block[29] = b'S';
    file.seek(SeekFrom::Start(OS_BLOCK as u64 * BLOCK_SIZE))?;
    file.write_all(&block)?;
    file.sync_all()
}