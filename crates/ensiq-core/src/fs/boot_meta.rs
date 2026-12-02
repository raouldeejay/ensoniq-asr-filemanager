//! Boot block metadata, OS presence, and root presentation slot #5.

use super::dir::{DirEntry, DirId, FileType, ROOT_PRESENTATION_SLOT};
use super::volume::{Volume, VolumeError, OS_BLOCK};

pub const OS_SIGNATURE_OFF: usize = 28;
pub const OS_SIGNATURE: &[u8; 2] = b"OS";

/// How root slot 5 behaves for the user / OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationRole {
    /// Nothing in the slot.
    Empty,
    /// Macro File — Ensoniq auto-loads the shortcut table at boot.
    MacroAutoload,
    /// Any other file (bank preferred): still the natural post-OS LOAD focus / prompt target.
    PostLoadPrompt,
}

/// First-class description of root file #5 for UI/CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationSlot {
    /// Always [`ROOT_PRESENTATION_SLOT`] (5).
    pub index: u8,
    pub entry: Option<DirEntry>,
    pub role: PresentationRole,
    /// True only when `role == MacroAutoload`.
    pub ensoniq_macro_autoload: bool,
}

impl PresentationSlot {
    pub fn from_entry(entry: Option<DirEntry>) -> Self {
        let role = match entry.as_ref().map(|e| e.file_type) {
            None => PresentationRole::Empty,
            Some(FileType::Macro) => PresentationRole::MacroAutoload,
            Some(_) => PresentationRole::PostLoadPrompt,
        };
        Self {
            index: ROOT_PRESENTATION_SLOT,
            entry,
            role,
            ensoniq_macro_autoload: role == PresentationRole::MacroAutoload,
        }
    }

    /// Short label for lists / badges ("#5 presentation", "#5 macro", "#5 empty").
    pub fn badge_label(&self) -> &'static str {
        match self.role {
            PresentationRole::Empty => "#5 empty",
            PresentationRole::MacroAutoload => "#5 macro (boot)",
            PresentationRole::PostLoadPrompt => "#5 presentation",
        }
    }
}

/// User-visible boot / presentation notices (never hard errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advisory {
    /// Root slot 5 is not a Macro File — Ensoniq will not auto-load macro shortcuts.
    /// The file still occupies the valuable post-load presentation position.
    RootSlot5NotMacro,
    /// Slot 5 holds a non-macro file used as the post-OS LOAD prompt / easy pick (often a bank).
    RootSlot5PresentationOccupied,
    /// Disk OS 3.50+ typically needs ROM ≥ 1.50 on ASR-10R-class hardware.
    RomMayBeTooOldForDiskOs,
}

impl Advisory {
    pub fn from_presentation(slot: &PresentationSlot) -> Vec<Advisory> {
        match slot.role {
            PresentationRole::Empty | PresentationRole::MacroAutoload => Vec::new(),
            PresentationRole::PostLoadPrompt => vec![
                Advisory::RootSlot5PresentationOccupied,
                Advisory::RootSlot5NotMacro,
            ],
        }
    }

    pub fn from_root_slot5(file_type: Option<FileType>) -> Vec<Advisory> {
        let entry = file_type.map(|ft| DirEntry {
            name: super::dir::EnsoniqName::new(""),
            file_type: ft,
            index: ROOT_PRESENTATION_SLOT,
            size_blocks: 0,
            contiguous_blocks: 0,
            first_block: 0,
            is_presentation_slot: true,
        });
        Self::from_presentation(&PresentationSlot::from_entry(entry))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootMeta {
    pub os_present: bool,
    pub disk_os_version: Option<(u8, u8)>,
    pub rom_os_version: Option<(u8, u8)>,
    /// Same as [`Self::presentation`].entry — kept for callers that only need the DirEntry.
    pub root_slot5: Option<DirEntry>,
    /// Identified root #5 presentation / post-load slot (always index 5).
    pub presentation: PresentationSlot,
    pub advisories: Vec<Advisory>,
}

impl Volume {
    /// Inspect OS block (logical block 2), root OS entry, and root presentation slot #5.
    pub fn boot_meta(&self) -> Result<BootMeta, VolumeError> {
        let mut block = [0u8; super::volume::BLOCK_SIZE as usize];
        self.read_block_into(OS_BLOCK, &mut block)?;

        let has_sig = block[OS_SIGNATURE_OFF..OS_SIGNATURE_OFF + 2] == *OS_SIGNATURE;
        let disk_ver = version_pair(&block[4..6]);
        let rom_ver = version_pair(&block[6..8]);

        let root = self.read_dir(DirId::ROOT)?;
        let has_root_os = root
            .entries
            .iter()
            .any(|e| e.file_type.is_operating_system());

        // The `OS` mark sits on every formatted volume; only an OS file counts.
        let os_present = has_root_os;

        let mut root_slot5 = self.entry_at(DirId::ROOT, ROOT_PRESENTATION_SLOT).ok();
        if let Some(ref mut e) = root_slot5 {
            e.is_presentation_slot = true;
        }
        let presentation = PresentationSlot::from_entry(root_slot5.clone());

        let mut advisories = Advisory::from_presentation(&presentation);

        if let (Some((d_maj, d_min)), Some((r_maj, r_min))) = (disk_ver, rom_ver) {
            if (d_maj > 3 || (d_maj == 3 && d_min >= 50))
                && (r_maj < 1 || (r_maj == 1 && r_min < 50))
            {
                advisories.push(Advisory::RomMayBeTooOldForDiskOs);
            }
        }

        Ok(BootMeta {
            os_present,
            disk_os_version: if has_sig { disk_ver } else { None },
            rom_os_version: if has_sig { rom_ver } else { None },
            root_slot5,
            presentation,
            advisories,
        })
    }

    /// Move or swap a root directory entry into slot 5 (post-load presentation / macro slot).
    ///
    /// The previous occupant of #5 is swapped into `index` (or the slot is cleared if it was empty).
    pub fn set_root_slot5(&mut self, dir: DirId, index: u8) -> Result<(), VolumeError> {
        self.swap_root_slots_in(dir, index, ROOT_PRESENTATION_SLOT)
    }

    /// Swap any two root slots (convenience for “pull #5 out” without choosing a destination first).
    pub fn swap_root_entries(&mut self, index_a: u8, index_b: u8) -> Result<(), VolumeError> {
        self.swap_root_slots_in(DirId::ROOT, index_a, index_b)
    }

    /// Clear root presentation slot #5 (moves nothing — empties the slot). Prefer
    /// [`Self::set_root_slot5`] to swap with another file when keeping the old bank.
    pub fn clear_root_slot5(&mut self) -> Result<(), VolumeError> {
        self.ensure_writable()?;
        self.clear_dir_slot(DirId::ROOT, ROOT_PRESENTATION_SLOT)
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
