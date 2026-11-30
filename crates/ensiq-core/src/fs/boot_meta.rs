//! Boot block metadata, OS presence, and root presentation slot #5.

use super::dir::{DirEntry, DirId, FileType};
use super::volume::{Volume, VolumeError, OS_BLOCK};

pub const OS_SIGNATURE_OFF: usize = 28;
pub const OS_SIGNATURE: &[u8; 2] = b"OS";

/// User-visible boot / autoload notices (never hard errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advisory {
    /// Root slot 5 is not a Macro File — Ensoniq boot will not auto-load macro shortcuts.
    RootSlot5NotMacro,
    /// Disk OS 3.50+ typically needs ROM ≥ 1.50 on ASR-10R-class hardware.
    RomMayBeTooOldForDiskOs,
}

impl Advisory {
    pub fn from_root_slot5(file_type: Option<FileType>) -> Vec<Advisory> {
        let Some(ft) = file_type else {
            return Vec::new();
        };
        if ft == FileType::Macro {
            Vec::new()
        } else {
            vec![Advisory::RootSlot5NotMacro]
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootMeta {
    pub os_present: bool,
    pub disk_os_version: Option<(u8, u8)>,
    pub rom_os_version: Option<(u8, u8)>,
    pub root_slot5: Option<DirEntry>,
    pub advisories: Vec<Advisory>,
}

impl Volume {
    /// Inspect OS block (logical block 2), root OS entry, and root slot #5.
    pub fn boot_meta(&self) -> Result<BootMeta, VolumeError> {
        let mut block = [0u8; super::volume::BLOCK_SIZE as usize];
        self.read_block_into(OS_BLOCK, &mut block)?;

        let has_sig = block[OS_SIGNATURE_OFF..OS_SIGNATURE_OFF + 2] == *OS_SIGNATURE;
        let disk_ver = version_pair(&block[4..6]);
        let rom_ver = version_pair(&block[6..8]);

        let root = self.read_dir(DirId::ROOT)?;
        let root_os = root
            .entries
            .iter()
            .find(|e| e.file_type == FileType::OperatingSystem);
        let has_root_os = root_os.is_some();

        let os_present = has_sig || has_root_os;

        let root_slot5 = self.entry_at(DirId::ROOT, 5).ok();

        let mut advisories = Advisory::from_root_slot5(root_slot5.as_ref().map(|e| e.file_type));

        if let (Some((d_maj, d_min)), Some((r_maj, r_min))) = (disk_ver, rom_ver) {
            if d_maj > 3 || (d_maj == 3 && d_min >= 50) {
                if r_maj < 1 || (r_maj == 1 && r_min < 50) {
                    advisories.push(Advisory::RomMayBeTooOldForDiskOs);
                }
            }
        }

        Ok(BootMeta {
            os_present,
            disk_os_version: if has_sig { disk_ver } else { None },
            rom_os_version: if has_sig { rom_ver } else { None },
            root_slot5,
            advisories,
        })
    }

    /// Move or swap a root directory entry into physical slot 5 (presentation autoload slot).
    pub fn set_root_slot5(&mut self, dir: DirId, index: u8) -> Result<(), VolumeError> {
        self.swap_root_slots_in(dir, index, 5)
    }

    pub(crate) fn swap_root_slots(&mut self, a: u8, b: u8) -> Result<(), VolumeError> {
        self.swap_root_slots_in(DirId::ROOT, a, b)
    }

    fn swap_root_slots_in(&mut self, dir: DirId, from: u8, to: u8) -> Result<(), VolumeError> {
        if dir != DirId::ROOT {
            return Err(VolumeError::BadDirId(dir));
        }
        if from == to {
            return Ok(());
        }
        self.ensure_writable()?;

        let src = self.dir_entry_at(dir, from)?;
        let dst = self.dir_entry_at(dir, to).ok();

        let mut at_to = src;
        at_to.index = to;
        self.write_dir_entry(dir, to, &at_to)?;

        match dst {
            Some(mut displaced) => {
                displaced.index = from;
                self.write_dir_entry(dir, from, &displaced)?;
            }
            None => self.clear_dir_slot(dir, from)?,
        }
        Ok(())
    }

    pub(crate) fn clear_dir_slot(&mut self, dir: DirId, slot: u8) -> Result<(), VolumeError> {
        let empty = [0u8; super::dir::DIR_ENTRY_LEN];
        self.write_dir_entry_raw(dir, slot, &empty)
    }

    /// Patch logical OS block versions and signature after installing OS payload.
    pub(crate) fn write_os_block_meta(
        &mut self,
        disk_os: Option<(u8, u8)>,
        rom_os: Option<(u8, u8)>,
        set_signature: bool,
    ) -> Result<(), VolumeError> {
        self.ensure_writable()?;
        let mut block = [0u8; super::volume::BLOCK_SIZE as usize];
        self.read_block_into(OS_BLOCK, &mut block)?;
        if let Some((maj, min)) = disk_os {
            block[4] = maj;
            block[5] = min;
        }
        if let Some((maj, min)) = rom_os {
            block[6] = maj;
            block[7] = min;
        }
        if set_signature {
            block[OS_SIGNATURE_OFF] = OS_SIGNATURE[0];
            block[OS_SIGNATURE_OFF + 1] = OS_SIGNATURE[1];
        }
        self.write_block_into(OS_BLOCK, &block)
    }

    pub(crate) fn read_os_block_raw(&self, dest: &mut [u8; 512]) -> Result<(), VolumeError> {
        self.read_block_into(OS_BLOCK, dest)
    }
}

fn version_pair(bytes: &[u8]) -> Option<(u8, u8)> {
    if bytes.len() < 2 || (bytes[0] == 0 && bytes[1] == 0) {
        None
    } else {
        Some((bytes[0], bytes[1]))
    }
}

/// Re-export for tests that inspect advisory logic without a volume.
pub fn boot_advisories_for_slot5(file_type: Option<FileType>) -> Vec<Advisory> {
    Advisory::from_root_slot5(file_type)
}