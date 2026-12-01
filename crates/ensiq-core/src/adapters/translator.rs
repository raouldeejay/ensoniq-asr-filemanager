//! Chicken Systems Translator virtual disks.
//!
//! The banner lives in the first sector. The Ensoniq device id is normally still
//! at logical block 1. A longer prefix is accepted when that id sits on a
//! 512-byte boundary.

use super::AdapterError;
use crate::Volume;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const SCAN_LIMIT: u64 = 1024 * 1024;
const ID_OFF: u64 = 0x226;

pub(crate) fn payload_offset(path: &Path) -> Result<u64, AdapterError> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let scan = len.min(SCAN_LIMIT);
    let mut buf = vec![0u8; scan as usize];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    let mut base = 0u64;
    while base + ID_OFF + 2 <= buf.len() as u64 {
        let at = (base + ID_OFF) as usize;
        if &buf[at..at + 2] == b"ID" {
            return Ok(base);
        }
        base += 512;
    }
    Err(AdapterError::TranslatorInvalid(
        "no Ensoniq volume in the first megabyte".into(),
    ))
}

pub fn open_volume(path: &Path) -> Result<(Volume, bool), AdapterError> {
    let base = payload_offset(path)?;
    if let Ok(vol) = Volume::open_at_byte_offset_rw(path, base) {
        return Ok((vol, true));
    }
    Ok((Volume::open_at_byte_offset(path, base)?, false))
}
