//! EPS `.gkh` — TDDF/I tag header then raw floppy/sector image.

use super::AdapterError;
use crate::Volume;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const GKH_SIG: &[u8] = b"TDDF";
const DEFAULT_PAYLOAD_OFF: u64 = 58;

pub fn image_payload_offset(path: &Path) -> Result<u64, AdapterError> {
    let mut file = File::open(path)?;
    let mut head = [0u8; 58];
    let n = file.read(&mut head)?;
    if n < 8 || &head[0..4] != GKH_SIG || head[4] != b'I' {
        return Err(AdapterError::GkhInvalid("missing TDDF/I signature".into()));
    }

    let tag_count = u16::from_le_bytes([head[6], head[7]]);
    let mut offset = 8usize;
    let mut image_off = None;
    for _ in 0..tag_count {
        if offset + 10 > n {
            break;
        }
        if head[offset] == 0x0B && head[offset + 1] == 0x0B {
            let file_off = u32::from_le_bytes([
                head[offset + 6],
                head[offset + 7],
                head[offset + 8],
                head[offset + 9],
            ]);
            image_off = Some(file_off as u64);
        }
        offset += 10;
    }

    Ok(image_off.unwrap_or(DEFAULT_PAYLOAD_OFF))
}

pub fn open_volume(path: &Path) -> Result<Volume, AdapterError> {
    let base = image_payload_offset(path)?;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if base >= len {
        return Err(AdapterError::GkhInvalid(
            "image offset past end of file".into(),
        ));
    }
    file.seek(SeekFrom::Start(base + 512 + 0x26))?;
    let mut mark = [0u8; 2];
    file.read_exact(&mut mark)?;
    if &mark != b"ID" {
        return Err(AdapterError::GkhInvalid(
            "payload at header offset is not a raw Ensoniq volume".into(),
        ));
    }
    Volume::open_at_byte_offset(path, base).map_err(AdapterError::Volume)
}