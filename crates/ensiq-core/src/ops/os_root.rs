//! Install user-supplied ASR OS onto a volume root.

use crate::fs::StagedFile;
use crate::{DirEntry, DirId, EnsoniqName, Volume, VolumeError, BLOCK_SIZE};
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
    let name = existing_os_name(vol)?;
    let staged = vol.stage_efe(path)?;
    swap_in_os(vol, staged, name)?;

    let disk_rom = parse_os_versions_from_source_name(path);
    vol.write_os_block_meta(disk_rom.0, disk_rom.1, true)?;
    Ok(())
}

fn install_from_volume(vol: &mut Volume, path: &Path) -> Result<(), OsInstallError> {
    let donor = Volume::open(path).map_err(|_| OsInstallError::SourceOpen)?;
    let listing = donor.read_dir(DirId::ROOT)?;
    let os_entry = listing
        .entries
        .iter()
        .find(|e| e.file_type.is_operating_system())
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

    let staged = stage_donor_os(vol, &donor, os_entry)?;
    swap_in_os(vol, staged, os_entry.name.clone())?;

    vol.write_os_block_meta(disk_ver, rom_ver, true)?;
    Ok(())
}

fn existing_os_name(vol: &Volume) -> Result<EnsoniqName, VolumeError> {
    Ok(vol
        .read_dir(DirId::ROOT)?
        .entries
        .iter()
        .find(|e| e.file_type.is_operating_system())
        .map(|e| e.name.clone())
        .unwrap_or_else(|| EnsoniqName::new("ASR-OS")))
}

/// Write the donor's OS into free blocks. The OS already on the disk stays where it is.
fn stage_donor_os(
    vol: &mut Volume,
    donor: &Volume,
    entry: &DirEntry,
) -> Result<StagedFile, OsInstallError> {
    let blocks = entry.size_blocks;
    let first = vol.allocate_contiguous(blocks)?;
    let staged = StagedFile {
        first_block: first,
        blocks,
        file_type: entry.file_type,
    };
    let written = (|| -> Result<(), OsInstallError> {
        vol.ensure_run_writable(first, blocks)?;
        let mut block = [0u8; BLOCK_SIZE as usize];
        for i in 0..blocks {
            donor.read_block_into(entry.first_block + i, &mut block)?;
            vol.write_block_into(first + i, &block)?;
        }
        vol.link_run(first, blocks)?;
        Ok(())
    })();
    if let Err(e) = written {
        vol.discard_staged(&staged)?;
        return Err(e);
    }
    Ok(staged)
}

/// Point the OS entry at the staged data, then free what the old OS entries held.
/// The new data exists before the old entry is touched, so a failure leaves the old OS.
fn swap_in_os(vol: &mut Volume, staged: StagedFile, name: EnsoniqName) -> Result<(), OsInstallError> {
    let old: Vec<DirEntry> = vol
        .read_dir(DirId::ROOT)?
        .entries
        .into_iter()
        .filter(|e| e.file_type.is_operating_system())
        .collect();

    let slot = match old.first() {
        Some(entry) => entry.index,
        None => match vol.find_empty_slot(DirId::ROOT, false) {
            Ok(slot) => slot,
            Err(e) => {
                vol.discard_staged(&staged)?;
                return Err(e.into());
            }
        },
    };
    let entry = DirEntry {
        name,
        file_type: staged.file_type,
        index: slot,
        size_blocks: staged.blocks,
        contiguous_blocks: staged.blocks,
        first_block: staged.first_block,
        is_presentation_slot: false,
    };
    vol.write_dir_entry(DirId::ROOT, slot, &entry)?;

    for previous in &old {
        if previous.index != slot {
            vol.clear_dir_slot(DirId::ROOT, previous.index)?;
        }
        // Only a single run can be freed safely; anything else stays marked as used.
        if previous.size_blocks > 0 && previous.contiguous_blocks == previous.size_blocks {
            vol.free_block_run(previous.first_block, previous.size_blocks)?;
        }
    }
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