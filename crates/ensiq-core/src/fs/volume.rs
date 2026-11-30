//! Open raw Ensoniq block images and read directories via Seek+Read.

use super::dir::{
    parse_dir_entry, parse_directory_blocks, DirId, DirListing, EnsoniqName, DIR_ENTRY_LEN,
    DIR_SLOT_COUNT,
};
use super::file::{extract_efe as extract_efe_impl, open_dir_by_name};
use crate::GieblerDiskStore;
use crate::image_kind::{sniff_image, ImageKind};
use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const BLOCK_SIZE: u64 = 512;
const DEVICE_ID_MARK: &[u8; 2] = b"ID";
const DEVICE_ID_OFF: u64 = 0x26;
const ROOT_DIR_BLOCKS: u32 = 2;
const FAT_TRAILER: &[u8; 2] = b"FB";

#[derive(Debug, thiserror::Error)]
pub enum VolumeError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sniff(#[from] crate::image_kind::ImageSniffError),
    #[error("Translator virtual image requires an adapter; open the raw Ensoniq payload instead")]
    TranslatorNeedsAdapter,
    #[error("not a raw Ensoniq volume (missing device ID signature)")]
    NotRawEnsoniq,
    #[error("directory id {0:?} is out of range for this volume")]
    BadDirId(DirId),
    #[error("image too small for Ensoniq directory at block {0}")]
    Truncated(u32),
    #[error("no subdirectory named '{0}' under parent directory")]
    DirNotFound(EnsoniqName),
    #[error("directory slot {0} is empty or not a file")]
    EmptySlot(u8),
    #[error("cannot extract file type {:?} to EFE", _0)]
    NotExtractable(super::dir::FileType),
    #[error("FAT chain cycle at data block {0}")]
    FatChainCycle(u32),
}

#[derive(Debug)]
pub(crate) enum VolumeBacking {
    Linear(File),
    Giebler(RefCell<GieblerDiskStore>),
}

/// An open raw Ensoniq (EPS/ASR-family) volume backed by a host file.
#[derive(Debug)]
pub struct Volume {
    path: PathBuf,
    backing: VolumeBacking,
    /// Host-file offset where logical block 0 begins (GKH and similar wrappers).
    byte_offset: u64,
    /// Total size in bytes (for bounds checks; not loaded as content).
    len: u64,
}

impl Volume {
    /// Open a **raw** Ensoniq image at `path` (no Giebler/Translator wrapper).
    pub fn open(path: &Path) -> Result<Self, VolumeError> {
        let sniff = sniff_image(path)?;
        if sniff.kind == ImageKind::TranslatorVirtual {
            return Err(VolumeError::TranslatorNeedsAdapter);
        }

        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        validate_device_id(&mut file, len)?;

        Ok(Volume {
            path: path.to_path_buf(),
            backing: VolumeBacking::Linear(file),
            byte_offset: 0,
            len,
        })
    }

    pub(crate) fn open_at_byte_offset(path: &Path, base: u64) -> Result<Self, VolumeError> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let logical_len = len.saturating_sub(base);
        validate_device_id_at(&mut file, len, base)?;

        Ok(Volume {
            path: path.to_path_buf(),
            backing: VolumeBacking::Linear(file),
            byte_offset: base,
            len: logical_len,
        })
    }

    pub(crate) fn open_with_backing(
        path: PathBuf,
        len: u64,
        backing: VolumeBacking,
    ) -> Result<Self, VolumeError> {
        match &backing {
            VolumeBacking::Linear(file) => {
                let mut probe = file.try_clone()?;
                validate_device_id(&mut probe, len)?;
            }
            VolumeBacking::Giebler(store) => {
                let mut probe = [0u8; BLOCK_SIZE as usize];
                store
                    .borrow_mut()
                    .read_logical_block(1, &mut probe)
                    .map_err(VolumeError::Io)?;
                if &probe[0x26..0x28] != DEVICE_ID_MARK {
                    return Err(VolumeError::NotRawEnsoniq);
                }
            }
        }

        Ok(Volume {
            path,
            backing,
            byte_offset: 0,
            len,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// List directory entries. Root is [`DirId::ROOT`]; `max` is always 38.
    pub fn read_dir(&self, dir_id: DirId) -> Result<DirListing, VolumeError> {
        let start_block = dir_id.0;
        let bytes_needed = (ROOT_DIR_BLOCKS as u64) * BLOCK_SIZE;
        let offset = (start_block as u64) * BLOCK_SIZE;
        if offset.saturating_add(bytes_needed) > self.len {
            return Err(VolumeError::Truncated(start_block));
        }

        let mut buf = vec![0u8; bytes_needed as usize];
        let block = start_block;
        for (i, chunk) in buf.chunks_mut(BLOCK_SIZE as usize).enumerate() {
            self.read_block_into(block + i as u32, chunk)?;
        }

        // Optional FAT sanity for root only: first FAT block should end in "FB".
        if dir_id == DirId::ROOT {
            let _ = self.validate_fat_trailer();
        }

        Ok(parse_directory_blocks(&buf))
    }

    /// Resolve a subdirectory under `parent` by Ensoniq name (12-char catalog name).
    pub fn open_dir(&self, parent: DirId, name: &EnsoniqName) -> Result<DirId, VolumeError> {
        open_dir_by_name(self, parent, name)
    }

    /// Extract the file in `dir` at physical slot `index` to a Giebler `.efe` at `dest`.
    pub fn extract_efe(&self, dir: DirId, index: u8, dest: &Path) -> Result<(), VolumeError> {
        let entry = self.dir_entry_at(dir, index)?;
        extract_efe_impl(self, &entry, dest)
    }

    pub(crate) fn image_len(&self) -> u64 {
        self.len
    }

    pub(crate) fn read_block_into(&self, block: u32, dest: &mut [u8]) -> Result<(), VolumeError> {
        let offset = block as u64 * BLOCK_SIZE;
        if offset.saturating_add(BLOCK_SIZE) > self.len {
            return Err(VolumeError::Truncated(block));
        }
        match &self.backing {
            VolumeBacking::Linear(file) => {
                let mut file = file.try_clone()?;
                file.seek(SeekFrom::Start(self.byte_offset + offset))?;
                file.read_exact(dest)?;
            }
            VolumeBacking::Giebler(store) => store
                .borrow_mut()
                .read_logical_block(block, dest)
                .map_err(VolumeError::Io)?,
        }
        Ok(())
    }

    fn validate_fat_trailer(&self) -> Result<(), VolumeError> {
        let mut block = [0u8; BLOCK_SIZE as usize];
        self.read_block_into(5, &mut block)?;
        if block[510..512] == *FAT_TRAILER {
            Ok(())
        } else {
            Ok(())
        }
    }

    fn dir_entry_at(&self, dir_id: DirId, index: u8) -> Result<super::dir::DirEntry, VolumeError> {
        if index as usize >= DIR_SLOT_COUNT {
            return Err(VolumeError::EmptySlot(index));
        }
        let start_block = dir_id.0;
        let bytes_needed = (ROOT_DIR_BLOCKS as u64) * BLOCK_SIZE;
        let offset = (start_block as u64) * BLOCK_SIZE;
        if offset.saturating_add(bytes_needed) > self.len {
            return Err(VolumeError::Truncated(start_block));
        }

        let mut buf = vec![0u8; bytes_needed as usize];
        for (i, chunk) in buf.chunks_mut(BLOCK_SIZE as usize).enumerate() {
            self.read_block_into(start_block + i as u32, chunk)?;
        }

        let off = index as usize * DIR_ENTRY_LEN;
        parse_dir_entry(&buf[off..off + DIR_ENTRY_LEN], index)
            .ok_or(VolumeError::EmptySlot(index))
    }
}

fn validate_device_id(file: &mut File, len: u64) -> Result<(), VolumeError> {
    validate_device_id_at(file, len, 0)
}

fn validate_device_id_at(file: &mut File, len: u64, base: u64) -> Result<(), VolumeError> {
    let id_pos = base + BLOCK_SIZE + DEVICE_ID_OFF;
    if len < id_pos + 2 {
        return Err(VolumeError::NotRawEnsoniq);
    }
    file.seek(SeekFrom::Start(id_pos))?;
    let mut mark = [0u8; 2];
    file.read_exact(&mut mark)?;
    if &mark != DEVICE_ID_MARK {
        return Err(VolumeError::NotRawEnsoniq);
    }
    Ok(())
}
