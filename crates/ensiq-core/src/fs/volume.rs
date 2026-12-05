//! Open raw Ensoniq block images and read directories via Seek+Read.

use super::dir::{
    parse_dir_entry, parse_directory_blocks, DirId, DirListing, EnsoniqName, DIR_ENTRY_LEN,
    DIR_MAX_ENTRIES, DIR_SLOT_COUNT,
};
use super::file::{extract_efe as extract_efe_impl, open_dir_by_name};
use crate::GieblerDiskStore;
use crate::image_kind::{sniff_image, ImageKind};
use std::cell::{Cell, RefCell};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const BLOCK_SIZE: u64 = 512;
const DEVICE_ID_MARK: &[u8; 2] = b"ID";
const DEVICE_ID_OFF: u64 = 0x26;
const DEVICE_ID_BLOCK: u32 = 1;
const ROOT_DIR_BLOCKS: u32 = 2;
const FAT_TRAILER: &[u8; 2] = b"FB";
pub(crate) const OS_BLOCK: u32 = 2;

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
    #[error("directory already has the maximum of 38 entries")]
    DirectoryFull,
    #[error("no free space on volume for {0} blocks")]
    OutOfSpace(u32),
    #[error("entry named '{0}' already exists in this directory")]
    DuplicateName(EnsoniqName),
    #[error("image is not writable (wrapped or read-only source)")]
    NotWritable,
    #[error("the file in slot {0} is stored in more than one piece; layout repair would break it")]
    SplitFile(u8),
    #[error("this disk is the source and is read-only; open it on the destination side to change it")]
    ReadOnlySource,
    #[error("the write finished but the disk no longer passes the layout check ({0}); use Repair disk")]
    LayoutRegressed(String),
    #[error("block {0} is in the header or allocation table, or already holds a file; refusing to write file data there")]
    BlockNotFree(u32),
    #[error("EFE source too small or invalid header")]
    BadEfeSource,
}

#[derive(Debug)]
pub(crate) enum VolumeBacking {
    Linear(RefCell<File>),
    Giebler(RefCell<GieblerDiskStore>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeIdentity {
    pub device_id: u8,
    pub volume_label: [u8; 12],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskFacts {
    pub total_blocks: u32,
    pub free_blocks: u32,
    pub size_bytes: u64,
}

/// File data written to free blocks that no directory entry points at yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StagedFile {
    pub first_block: u32,
    pub blocks: u32,
    pub file_type: super::dir::FileType,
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
    /// Next block to try when looking for a free run (0 → first data block).
    alloc_cursor: u32,
    /// Last FAT sector read or written through the cached helpers.
    fat_cache: RefCell<Option<(u32, [u8; BLOCK_SIZE as usize])>>,
    /// FAT entry reads during allocate/link (for tests and diagnostics).
    fat_probes: Cell<u64>,
}

impl Volume {
    /// Open a **raw** Ensoniq image read/write (linear host file only).
    pub fn open_rw(path: &Path) -> Result<Self, VolumeError> {
        let sniff = sniff_image(path)?;
        if sniff.kind == ImageKind::TranslatorVirtual {
            let base = crate::adapters::translator_payload_offset(path)
                .map_err(|_| VolumeError::TranslatorNeedsAdapter)?;
            return Self::open_at_byte_offset_mode(path, base, true);
        }

        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.metadata()?.len();
        validate_device_id_file(&mut file, len)?;

        Ok(Self::from_linear(path.to_path_buf(), file, 0, len))
    }

    /// Open a **raw** Ensoniq image at `path` (no Giebler/Translator wrapper).
    pub fn open(path: &Path) -> Result<Self, VolumeError> {
        let sniff = sniff_image(path)?;
        if sniff.kind == ImageKind::TranslatorVirtual {
            let base = crate::adapters::translator_payload_offset(path)
                .map_err(|_| VolumeError::TranslatorNeedsAdapter)?;
            return Self::open_at_byte_offset_mode(path, base, false);
        }

        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        validate_device_id(&mut file, len)?;

        Ok(Self::from_linear(path.to_path_buf(), file, 0, len))
    }

    pub(crate) fn open_at_byte_offset(path: &Path, base: u64) -> Result<Self, VolumeError> {
        Self::open_at_byte_offset_mode(path, base, false)
    }

    pub(crate) fn open_at_byte_offset_rw(path: &Path, base: u64) -> Result<Self, VolumeError> {
        Self::open_at_byte_offset_mode(path, base, true)
    }

    fn open_at_byte_offset_mode(path: &Path, base: u64, writable: bool) -> Result<Self, VolumeError> {
        let mut file = if writable {
            OpenOptions::new().read(true).write(true).open(path)?
        } else {
            File::open(path)?
        };
        let len = file.metadata()?.len();
        let logical_len = len.saturating_sub(base);
        validate_device_id_at(&mut file, len, base)?;

        Ok(Self::from_linear(path.to_path_buf(), file, base, logical_len))
    }

    fn from_linear(path: PathBuf, file: File, byte_offset: u64, len: u64) -> Self {
        Volume {
            path,
            backing: VolumeBacking::Linear(RefCell::new(file)),
            byte_offset,
            len,
            alloc_cursor: 0,
            fat_cache: RefCell::new(None),
            fat_probes: Cell::new(0),
        }
    }

    /// Test/diagnostic: FAT entry probes since the last reset.
    pub fn fat_probe_count(&self) -> u64 {
        self.fat_probes.get()
    }

    /// Test/diagnostic: clear the FAT probe counter.
    pub fn reset_fat_probe_count(&self) {
        self.fat_probes.set(0);
    }

    pub(crate) fn open_with_backing(
        path: PathBuf,
        len: u64,
        backing: VolumeBacking,
    ) -> Result<Self, VolumeError> {
        match &backing {
            VolumeBacking::Linear(file) => {
                let mut probe = file.borrow().try_clone()?;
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
            alloc_cursor: 0,
            fat_cache: RefCell::new(None),
            fat_probes: Cell::new(0),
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

        let mut listing = parse_directory_blocks(&buf);
        if dir_id == DirId::ROOT {
            for e in &mut listing.entries {
                e.is_presentation_slot = e.index == super::dir::ROOT_PRESENTATION_SLOT;
            }
        }
        Ok(listing)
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

    /// Directory entry at physical slot `index` (includes parent links and empty markers as errors).
    pub fn entry_at(&self, dir: DirId, index: u8) -> Result<super::dir::DirEntry, VolumeError> {
        let mut entry = self.dir_entry_at(dir, index)?;
        if dir == DirId::ROOT {
            entry.is_presentation_slot = index == super::dir::ROOT_PRESENTATION_SLOT;
        }
        Ok(entry)
    }

    /// SCSI device id (byte 29) and 12-character volume label (bytes 31–42 of block 1).
    /// Image size and the free-block count stored in the OS block.
    pub fn disk_facts(&self) -> Result<DiskFacts, VolumeError> {
        let mut block = [0u8; BLOCK_SIZE as usize];
        self.read_block_into(OS_BLOCK, &mut block)?;
        let free_blocks = u32::from_be_bytes([block[0], block[1], block[2], block[3]]);
        Ok(DiskFacts {
            total_blocks: (self.len / BLOCK_SIZE) as u32,
            free_blocks,
            size_bytes: self.len,
        })
    }

    pub fn identity(&self) -> Result<VolumeIdentity, VolumeError> {
        let mut b1 = [0u8; BLOCK_SIZE as usize];
        self.read_block_into(DEVICE_ID_BLOCK, &mut b1)?;
        let mut volume_label = [b' '; 12];
        volume_label.copy_from_slice(&b1[31..43]);
        Ok(VolumeIdentity {
            device_id: b1[29],
            volume_label,
        })
    }

    /// Patch SCSI device id (byte 29 of block 1) and 12-char label (bytes 31–42).
    pub fn set_volume_identity(
        &mut self,
        device_id: u8,
        label: &EnsoniqName,
    ) -> Result<(), VolumeError> {
        self.ensure_writable()?;
        let mut b1 = [0u8; BLOCK_SIZE as usize];
        self.read_block_into(DEVICE_ID_BLOCK, &mut b1)?;
        b1[29] = device_id;
        // Seven characters sit in front of the "ID" marker at bytes 38–39.
        // Writing past that marker makes the image unreadable.
        let name_bytes = label.as_str().as_bytes();
        let n = name_bytes.len().min(7);
        b1[31..31 + n].copy_from_slice(&name_bytes[..n]);
        for b in &mut b1[31 + n..38] {
            *b = b' ';
        }
        b1[0x26] = b'I';
        b1[0x27] = b'D';
        self.write_block_into(DEVICE_ID_BLOCK, &b1)
    }

    /// Create a subdirectory under `parent` and return its [`DirId`].
    pub fn create_dir(&mut self, parent: DirId, name: &EnsoniqName) -> Result<DirId, VolumeError> {
        self.create_dir_at(parent, name, None)
    }

    /// Like [`Volume::create_dir`], but takes slot `preferred` when it is valid and free.
    pub(crate) fn create_dir_at(
        &mut self,
        parent: DirId,
        name: &EnsoniqName,
        preferred: Option<u8>,
    ) -> Result<DirId, VolumeError> {
        self.ensure_writable()?;
        let listing = self.read_dir(parent)?;
        if listing.used >= DIR_MAX_ENTRIES {
            return Err(VolumeError::DirectoryFull);
        }
        if listing.entries.iter().any(|e| e.name.as_str() == name.as_str()) {
            return Err(VolumeError::DuplicateName(name.clone()));
        }

        let dir_first = self.allocate_contiguous(ROOT_DIR_BLOCKS)?;
        let dir_second = dir_first + 1;
        self.init_empty_dir_blocks(dir_first, dir_second, parent)?;

        let slot = self.pick_slot(parent, preferred)?;
        let folder = super::dir::DirEntry {
            name: name.clone(),
            file_type: super::dir::FileType::Directory,
            index: slot,
            size_blocks: ROOT_DIR_BLOCKS,
            contiguous_blocks: ROOT_DIR_BLOCKS,
            first_block: dir_first,
            is_presentation_slot: false,
        };
        self.write_dir_entry(parent, slot, &folder)?;

        Ok(DirId(dir_first))
    }

    /// Copy a Giebler `.efe` into `dir` as `name`; returns the directory slot used.
    pub fn put_efe(
        &mut self,
        dir: DirId,
        name: &EnsoniqName,
        src: &Path,
    ) -> Result<u8, VolumeError> {
        self.ensure_writable()?;
        let listing = self.read_dir(dir)?;
        if listing.used >= DIR_MAX_ENTRIES {
            return Err(VolumeError::DirectoryFull);
        }
        if listing.entries.iter().any(|e| e.name.as_str() == name.as_str()) {
            return Err(VolumeError::DuplicateName(name.clone()));
        }

        let staged = self.stage_efe(src)?;
        let slot = match self.find_empty_slot(dir, dir != DirId::ROOT) {
            Ok(slot) => slot,
            Err(e) => {
                self.discard_staged(&staged)?;
                return Err(e);
            }
        };
        let entry = super::dir::DirEntry {
            name: name.clone(),
            file_type: staged.file_type,
            index: slot,
            size_blocks: staged.blocks,
            contiguous_blocks: staged.blocks,
            first_block: staged.first_block,
            is_presentation_slot: false,
        };
        self.write_dir_entry(dir, slot, &entry)?;
        Ok(slot)
    }

    /// Write a Giebler `.efe` payload into free blocks and chain it, without a directory
    /// entry. Nothing that is already on the disk is touched.
    pub(crate) fn stage_efe(&mut self, src: &Path) -> Result<StagedFile, VolumeError> {
        self.ensure_writable()?;
        let file_len = std::fs::metadata(src)
            .map_err(VolumeError::Io)?
            .len();
        if file_len < BLOCK_SIZE {
            return Err(VolumeError::BadEfeSource);
        }
        let mut src_file = File::open(src).map_err(VolumeError::Io)?;

        let mut header = [0u8; BLOCK_SIZE as usize];
        src_file.read_exact(&mut header)?;
        let (file_type, _hdr_size, _hdr_contig) = parse_efe_header(&header)?;

        let payload_bytes = file_len - BLOCK_SIZE;
        let payload_blocks = payload_bytes.div_ceil(BLOCK_SIZE) as u32;
        if payload_blocks == 0 || file_len != BLOCK_SIZE + payload_blocks as u64 * BLOCK_SIZE {
            return Err(VolumeError::BadEfeSource);
        }

        let first = self.allocate_contiguous(payload_blocks)?;
        let written = (|| -> Result<(), VolumeError> {
            self.ensure_run_writable(first, payload_blocks)?;
            let mut block = [0u8; BLOCK_SIZE as usize];
            for i in 0..payload_blocks {
                src_file.read_exact(&mut block)?;
                self.write_block_into(first + i, &block)?;
            }
            self.link_run(first, payload_blocks)
        })();
        let staged = StagedFile {
            first_block: first,
            blocks: payload_blocks,
            file_type,
        };
        if let Err(e) = written {
            self.discard_staged(&staged)?;
            return Err(e);
        }
        Ok(staged)
    }

    /// Give back blocks of a staged file that never got a directory entry.
    pub(crate) fn discard_staged(&mut self, staged: &StagedFile) -> Result<(), VolumeError> {
        self.free_block_run(staged.first_block, staged.blocks)
    }

    /// File data may only go to blocks after the table whose table entry says free.
    pub(crate) fn ensure_run_writable(&self, first: u32, count: u32) -> Result<(), VolumeError> {
        let total = self.total_blocks();
        let origin = super::format::first_file_block(total);
        if first < origin || first.checked_add(count).map_or(true, |end| end > total) {
            return Err(VolumeError::BlockNotFree(first));
        }
        for block in first..first + count {
            if self.read_fat_entry(block)? != 0 {
                return Err(VolumeError::BlockNotFree(block));
            }
        }
        Ok(())
    }

    pub(crate) fn image_len(&self) -> u64 {
        self.len
    }

    pub(crate) fn write_block_into(&mut self, block: u32, data: &[u8]) -> Result<(), VolumeError> {
        if data.len() != BLOCK_SIZE as usize {
            return Err(VolumeError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "block buffer length",
            )));
        }
        let offset = block as u64 * BLOCK_SIZE;
        if offset.saturating_add(BLOCK_SIZE) > self.len {
            return Err(VolumeError::Truncated(block));
        }
        match &self.backing {
            VolumeBacking::Linear(file) => {
                let mut file = file.borrow_mut();
                file.seek(SeekFrom::Start(self.byte_offset + offset))?;
                file.write_all(data)?;
                file.flush()?;
            }
            VolumeBacking::Giebler(_) => return Err(VolumeError::NotWritable),
        }
        if let Ok(mut cache) = self.fat_cache.try_borrow_mut() {
            if cache.as_ref().is_some_and(|(b, _)| *b == block) {
                *cache = None;
            }
        }
        Ok(())
    }

    pub(crate) fn read_block_into(&self, block: u32, dest: &mut [u8]) -> Result<(), VolumeError> {
        let offset = block as u64 * BLOCK_SIZE;
        if offset.saturating_add(BLOCK_SIZE) > self.len {
            return Err(VolumeError::Truncated(block));
        }
        match &self.backing {
            VolumeBacking::Linear(file) => {
                let mut file = file.borrow_mut();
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
        let _has_trailer = block[510..512] == *FAT_TRAILER;
        Ok(())
    }

    pub(crate) fn dir_entry_at(
        &self,
        dir_id: DirId,
        index: u8,
    ) -> Result<super::dir::DirEntry, VolumeError> {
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

    pub(crate) fn ensure_writable(&self) -> Result<(), VolumeError> {
        match &self.backing {
            VolumeBacking::Linear(_) => Ok(()),
            VolumeBacking::Giebler(_) => Err(VolumeError::NotWritable),
        }
    }

    /// `preferred` when that slot can hold an entry here and is empty, else the first empty slot.
    /// Slot 0 of a folder is its parent link and is never offered.
    pub(crate) fn pick_slot(&self, dir_id: DirId, preferred: Option<u8>) -> Result<u8, VolumeError> {
        let skip_zero = dir_id != DirId::ROOT;
        if let Some(slot) = preferred {
            let usable = (slot as usize) < DIR_SLOT_COUNT && !(skip_zero && slot == 0);
            if usable {
                match self.dir_entry_at(dir_id, slot) {
                    Err(VolumeError::EmptySlot(_)) => return Ok(slot),
                    Ok(entry) if entry.file_type == super::dir::FileType::Empty => return Ok(slot),
                    Ok(_) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        self.find_empty_slot(dir_id, skip_zero)
    }

    pub(crate) fn find_empty_slot(&self, dir_id: DirId, skip_slot_zero: bool) -> Result<u8, VolumeError> {
        let start = if skip_slot_zero { 1 } else { 0 };
        let start_block = dir_id.0;
        let bytes_needed = (ROOT_DIR_BLOCKS as u64) * BLOCK_SIZE;
        let mut buf = vec![0u8; bytes_needed as usize];
        for (i, chunk) in buf.chunks_mut(BLOCK_SIZE as usize).enumerate() {
            self.read_block_into(start_block + i as u32, chunk)?;
        }
        for slot in start..DIR_SLOT_COUNT as u8 {
            let off = slot as usize * DIR_ENTRY_LEN;
            if buf[off + 1] == 0x00 {
                return Ok(slot);
            }
        }
        Err(VolumeError::DirectoryFull)
    }

    pub(crate) fn write_dir_entry(
        &mut self,
        dir_id: DirId,
        slot: u8,
        entry: &super::dir::DirEntry,
    ) -> Result<(), VolumeError> {
        let raw = super::dir::serialize_dir_entry(entry);
        self.write_dir_entry_raw(dir_id, slot, &raw)
    }

    pub(crate) fn write_dir_entry_raw(
        &mut self,
        dir_id: DirId,
        slot: u8,
        raw: &[u8; DIR_ENTRY_LEN],
    ) -> Result<(), VolumeError> {
        let byte_off =
            dir_id.0 as u64 * BLOCK_SIZE + slot as u64 * DIR_ENTRY_LEN as u64;
        let block0 = (byte_off / BLOCK_SIZE) as u32;
        let off0 = (byte_off % BLOCK_SIZE) as usize;
        if off0 + DIR_ENTRY_LEN <= BLOCK_SIZE as usize {
            let mut block = [0u8; BLOCK_SIZE as usize];
            self.read_block_into(block0, &mut block)?;
            block[off0..off0 + DIR_ENTRY_LEN].copy_from_slice(raw);
            self.write_block_into(block0, &block)
        } else {
            let first_len = BLOCK_SIZE as usize - off0;
            let second_len = DIR_ENTRY_LEN - first_len;
            let mut block = [0u8; BLOCK_SIZE as usize];
            self.read_block_into(block0, &mut block)?;
            block[off0..BLOCK_SIZE as usize].copy_from_slice(&raw[..first_len]);
            self.write_block_into(block0, &block)?;
            let mut next = [0u8; BLOCK_SIZE as usize];
            self.read_block_into(block0 + 1, &mut next)?;
            next[..second_len].copy_from_slice(&raw[first_len..]);
            self.write_block_into(block0 + 1, &next)
        }
    }

    fn init_empty_dir_blocks(
        &mut self,
        first: u32,
        second: u32,
        parent: DirId,
    ) -> Result<(), VolumeError> {
        let mut b0 = [0u8; BLOCK_SIZE as usize];
        let parent_link = super::dir::DirEntry {
            name: EnsoniqName::new(".."),
            file_type: super::dir::FileType::ParentLink,
            index: 0,
            size_blocks: 0,
            contiguous_blocks: 2,
            first_block: parent.0,
            is_presentation_slot: false,
        };
        let raw = super::dir::serialize_dir_entry(&parent_link);
        b0[..DIR_ENTRY_LEN].copy_from_slice(&raw);
        self.write_block_into(first, &b0)?;
        let mut empty = [0u8; BLOCK_SIZE as usize];
        empty[510] = b'D';
        empty[511] = b'R';
        self.write_block_into(second, &empty)?;
        self.write_fat_entry(first, second)?;
        self.write_fat_entry(second, 1)?;
        Ok(())
    }

    fn total_blocks(&self) -> u32 {
        (self.len / BLOCK_SIZE) as u32
    }

    fn read_fat_entry(&self, block: u32) -> Result<u32, VolumeError> {
        use super::file::{FAT_ENTRIES_PER_BLOCK, FAT_START_BLOCK};
        self.fat_probes.set(self.fat_probes.get().saturating_add(1));
        let fat_sector = FAT_START_BLOCK + (block / FAT_ENTRIES_PER_BLOCK) as u64;
        let entry_index = block % FAT_ENTRIES_PER_BLOCK;
        let offset = fat_sector * BLOCK_SIZE + (entry_index as u64) * 3;
        if offset + 3 > self.len {
            return Err(VolumeError::Truncated(block));
        }
        let block_index = (offset / BLOCK_SIZE) as u32;
        let in_block = (offset % BLOCK_SIZE) as usize;
        let hit = self
            .fat_cache
            .borrow()
            .as_ref()
            .filter(|(b, _)| *b == block_index)
            .map(|(_, bytes)| *bytes);
        let block_buf = if let Some(bytes) = hit {
            bytes
        } else {
            let mut block_buf = [0u8; BLOCK_SIZE as usize];
            self.read_block_into(block_index, &mut block_buf)?;
            *self.fat_cache.borrow_mut() = Some((block_index, block_buf));
            block_buf
        };
        let raw = &block_buf[in_block..in_block + 3];
        Ok(((raw[0] as u32) << 16) | ((raw[1] as u32) << 8) | (raw[2] as u32))
    }

    pub(crate) fn write_fat_entry(&mut self, block: u32, value: u32) -> Result<(), VolumeError> {
        use super::file::{FAT_ENTRIES_PER_BLOCK, FAT_START_BLOCK};
        let fat_sector = FAT_START_BLOCK + (block / FAT_ENTRIES_PER_BLOCK) as u64;
        let entry_index = block % FAT_ENTRIES_PER_BLOCK;
        let offset = fat_sector * BLOCK_SIZE + (entry_index as u64) * 3;
        if offset + 3 > self.len {
            return Err(VolumeError::Truncated(block));
        }
        let block_index = (offset / BLOCK_SIZE) as u32;
        let in_block = (offset % BLOCK_SIZE) as usize;
        let mut block_buf = [0u8; BLOCK_SIZE as usize];
        let hit = self
            .fat_cache
            .borrow()
            .as_ref()
            .filter(|(b, _)| *b == block_index)
            .map(|(_, bytes)| *bytes);
        if let Some(bytes) = hit {
            block_buf = bytes;
        } else {
            self.read_block_into(block_index, &mut block_buf)?;
        }
        block_buf[in_block] = ((value >> 16) & 0xFF) as u8;
        block_buf[in_block + 1] = ((value >> 8) & 0xFF) as u8;
        block_buf[in_block + 2] = (value & 0xFF) as u8;
        self.write_block_into(block_index, &block_buf)?;
        *self.fat_cache.borrow_mut() = Some((block_index, block_buf));
        Ok(())
    }

    pub(crate) fn free_block_run(&mut self, start: u32, count: u32) -> Result<(), VolumeError> {
        if count == 0 {
            return Ok(());
        }
        for offset in 0..count {
            self.write_fat_entry(start + offset, 0)?;
        }
        let origin = super::format::first_file_block(self.total_blocks());
        if start < self.alloc_cursor {
            self.alloc_cursor = start.max(origin);
        }
        self.adjust_free_blocks(count as i32)
    }

    pub(crate) fn link_run(&mut self, start: u32, count: u32) -> Result<(), VolumeError> {
        if count == 0 {
            return Ok(());
        }
        for offset in 0..count {
            let next = if offset + 1 == count { 1 } else { start + offset + 1 };
            self.write_fat_entry(start + offset, next)?;
        }
        Ok(())
    }

    pub(crate) fn allocate_contiguous(&mut self, need: u32) -> Result<u32, VolumeError> {
        let total = self.total_blocks();
        let origin = super::format::first_file_block(total);
        if total < origin + need {
            return Err(VolumeError::OutOfSpace(need));
        }
        let last_start = total - need;
        let mut cursor = self.alloc_cursor;
        if cursor < origin || cursor > last_start {
            cursor = origin;
        }

        if let Some(start) = self.find_free_run(cursor, last_start, need, total)? {
            self.alloc_cursor = start.saturating_add(need).min(total);
            self.adjust_free_blocks(-(need as i32))?;
            return Ok(start);
        }
        if cursor > origin {
            if let Some(start) = self.find_free_run(origin, cursor - 1, need, total)? {
                self.alloc_cursor = start.saturating_add(need).min(total);
                self.adjust_free_blocks(-(need as i32))?;
                return Ok(start);
            }
        }
        Err(VolumeError::OutOfSpace(need))
    }

    fn find_free_run(
        &self,
        from: u32,
        last_start: u32,
        need: u32,
        total: u32,
    ) -> Result<Option<u32>, VolumeError> {
        let mut start = from;
        while start <= last_start {
            let mut ok = true;
            let mut skip_to = start + 1;
            for off in 0..need {
                let b = start + off;
                if b >= total {
                    return Ok(None);
                }
                let fat = self.read_fat_entry(b)?;
                if fat != 0 {
                    ok = false;
                    skip_to = b + 1;
                    break;
                }
            }
            if ok {
                return Ok(Some(start));
            }
            start = skip_to;
        }
        Ok(None)
    }

    fn adjust_free_blocks(&mut self, delta: i32) -> Result<(), VolumeError> {
        let mut block = [0u8; BLOCK_SIZE as usize];
        self.read_block_into(OS_BLOCK, &mut block)?;
        let mut free = u32::from_be_bytes([block[0], block[1], block[2], block[3]]);
        if delta < 0 {
            free = free.saturating_sub((-delta) as u32);
        } else {
            free = free.saturating_add(delta as u32);
        }
        block[0..4].copy_from_slice(&free.to_be_bytes());
        self.write_block_into(OS_BLOCK, &block)
    }
}

fn parse_efe_header(header: &[u8]) -> Result<(super::dir::FileType, u32, u32), VolumeError> {
    if header.len() < 0x3A || header[0] != 0x0D || header[1] != 0x0A {
        return Err(VolumeError::BadEfeSource);
    }
    let file_type = super::dir::FileType::from_u8(header[0x32]);
    let size_blocks = u16::from_be_bytes([header[0x34], header[0x35]]) as u32;
    let contiguous = u16::from_be_bytes([header[0x36], header[0x37]]) as u32;
    Ok((file_type, size_blocks, contiguous))
}

fn validate_device_id(file: &mut File, len: u64) -> Result<(), VolumeError> {
    validate_device_id_at(file, len, 0)
}

pub(crate) fn validate_device_id_file(file: &mut File, len: u64) -> Result<(), VolumeError> {
    validate_device_id(file, len)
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
