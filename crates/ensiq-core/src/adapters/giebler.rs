//! Giebler `.eda` / `.ede` disk images — bitmap → logical 512-byte blocks.

use super::AdapterError;
use crate::fs::VolumeBacking;
use crate::Volume;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const HEADER_LEN: u64 = 512;
const DD_BLOCKS: u32 = 1600;
const HD_BLOCKS: u32 = 3200;
const DD_BITMAP_OFF: usize = 0xA0;
const HD_BITMAP_OFF: usize = 0x60;
const DD_BITMAP_LEN: usize = 200;
const HD_BITMAP_LEN: usize = 400;

#[derive(Debug)]
pub struct GieblerDiskStore {
    file: File,
    data_base: u64,
    total_blocks: u32,
    bitmap: Vec<u8>,
    /// `stored_prefix[b]` = count of non-sparse blocks before logical block `b`.
    stored_prefix: Vec<u32>,
}

impl GieblerDiskStore {
    pub fn open(path: &Path) -> Result<Self, AdapterError> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < HEADER_LEN + 512 {
            return Err(AdapterError::GieblerInvalid(
                "file too small for Giebler disk header".into(),
            ));
        }

        let mut header = vec![0u8; HEADER_LEN as usize];
        file.read_exact(&mut header)?;

        if !(header[0] == 0x0D && header[1] == 0x0A) {
            return Err(AdapterError::GieblerInvalid(
                "missing Giebler CR/LF prefix".into(),
            ));
        }

        let disk_type = header[0x1FF];
        let (bitmap_off, bitmap_len, total_blocks) = if matches!(disk_type, 0xCB | 0xCC) {
            (HD_BITMAP_OFF, HD_BITMAP_LEN, HD_BLOCKS)
        } else {
            (DD_BITMAP_OFF, DD_BITMAP_LEN, DD_BLOCKS)
        };

        if header.len() < bitmap_off + bitmap_len {
            return Err(AdapterError::GieblerInvalid(
                "header too short for bitmap".into(),
            ));
        }

        let bitmap = header[bitmap_off..bitmap_off + bitmap_len].to_vec();
        let data_base = HEADER_LEN;
        let stored_prefix = build_stored_prefix(&bitmap, total_blocks);

        Ok(Self {
            file,
            data_base,
            total_blocks,
            bitmap,
            stored_prefix,
        })
    }

    pub fn logical_len_bytes(&self) -> u64 {
        self.total_blocks as u64 * super::BLOCK_SIZE
    }

    fn block_is_sparse(&self, block: u32) -> bool {
        if block >= self.total_blocks {
            return true;
        }
        let idx = block as usize / 8;
        let bit = 7 - (block as usize % 8);
        (self.bitmap[idx] >> bit) & 1 == 1
    }

    fn stored_index_before(&self, block: u32) -> u32 {
        self.stored_prefix[block as usize]
    }

    pub fn read_logical_block(
        &mut self,
        block: u32,
        dest: &mut [u8],
    ) -> Result<(), std::io::Error> {
        dest.fill(0);
        if block >= self.total_blocks {
            return Ok(());
        }
        if self.block_is_sparse(block) {
            return Ok(());
        }
        let phys = self.stored_index_before(block);
        let offset = self.data_base + phys as u64 * super::BLOCK_SIZE;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(dest)?;
        Ok(())
    }
}

fn build_stored_prefix(bitmap: &[u8], total_blocks: u32) -> Vec<u32> {
    let mut prefix = Vec::with_capacity(total_blocks as usize + 1);
    prefix.push(0);
    for b in 0..total_blocks {
        let idx = b as usize / 8;
        let bit = 7 - (b as usize % 8);
        let sparse = (bitmap[idx] >> bit) & 1 == 1;
        let prev = *prefix.last().unwrap();
        prefix.push(prev + u32::from(!sparse));
    }
    prefix
}

pub fn open_disk_volume(path: &Path) -> Result<Volume, AdapterError> {
    let store = GieblerDiskStore::open(path)?;
    let len = store.logical_len_bytes();
    Volume::open_with_backing(
        path.to_path_buf(),
        len,
        VolumeBacking::Giebler(std::cell::RefCell::new(store)),
    )
    .map_err(AdapterError::Volume)
}