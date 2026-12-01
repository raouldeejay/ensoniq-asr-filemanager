//! HxC `.hfe` (HXCPICFE) read-only decode to a raw Ensoniq floppy image.

use super::{AdapterError, SourceWritePolicy};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// Future hook kept for callers that want to supply their own decoder.
pub trait HfeDecodeHook: Send + Sync {
    fn decode_to_raw_floppy(&self, path: &Path) -> Result<PathBuf, AdapterError>;
}

/// Decode an HxC PIC floppy to a linear raw image (512-byte sectors).
pub fn decode_hfe(path: &Path) -> Result<Vec<u8>, AdapterError> {
    let _ = SourceWritePolicy::ReadOnlySource;
    let data = fs::read(path)?;
    if data.starts_with(b"HXCHFEV3") {
        return Err(AdapterError::HfeInvalid(
            "HXCHFEV3 is not supported; use an HXCPICFE floppy".into(),
        ));
    }
    if data.len() < 512 || !data.starts_with(b"HXCPICFE") {
        return Err(AdapterError::HfeInvalid("not an HXCPICFE image".into()));
    }
    if data[11] != 0 {
        return Err(AdapterError::HfeInvalid(format!(
            "track encoding {} is not ISO MFM",
            data[11]
        )));
    }
    let ntrack = data[9] as usize;
    let nsides = (data[10] as usize).max(1);
    let list_at = u16::from_le_bytes([data[18], data[19]]) as usize * 512;
    if list_at + ntrack * 4 > data.len() {
        return Err(AdapterError::HfeInvalid("track list is past the end of the file".into()));
    }

    let mut sectors: Vec<((u8, u8, u8), Vec<u8>)> = Vec::new();
    for track_index in 0..ntrack {
        let entry = list_at + track_index * 4;
        let block = u16::from_le_bytes([data[entry], data[entry + 1]]) as usize;
        let track_len = u16::from_le_bytes([data[entry + 2], data[entry + 3]]) as usize;
        let start = block * 512;
        if track_len == 0 || start + track_len > data.len() {
            continue;
        }
        let track = &data[start..start + track_len];
        for side in 0..nsides {
            decode_side(&side_bytes(track, side, nsides), &mut sectors);
        }
    }
    if sectors.is_empty() {
        return Err(AdapterError::HfeInvalid("no MFM sectors in this HFE".into()));
    }

    let max_sec = sectors.iter().map(|((_, _, sec), _)| *sec).max().unwrap_or(0) as usize;
    let max_cyl = sectors.iter().map(|((cyl, _, _), _)| *cyl).max().unwrap_or(0) as usize;
    let max_head = sectors.iter().map(|((_, head, _), _)| *head).max().unwrap_or(0) as usize;
    let spt = max_sec + 1;
    let sides = max_head + 1;
    let blocks = (max_cyl + 1) * sides * spt;
    let mut image = vec![0u8; blocks * 512];
    for ((cyl, head, sec), payload) in sectors {
        let block = cyl as usize * sides * spt + head as usize * spt + sec as usize;
        let at = block * 512;
        if at + 512 <= image.len() && payload.len() == 512 {
            image[at..at + 512].copy_from_slice(&payload);
        }
    }
    Ok(image)
}

/// Decode to a temp raw image and open it. The `.hfe` itself is never written.
pub fn open_readonly_volume(path: &Path) -> Result<crate::Volume, AdapterError> {
    let image = decode_hfe(path)?;
    let dir = std::env::temp_dir().join("ensiq-hfe");
    fs::create_dir_all(&dir)?;
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let dest = dir.join(format!("{:016x}.img", hasher.finish()));
    fs::write(&dest, &image)?;
    Ok(crate::Volume::open(&dest)?)
}

fn side_bytes(track: &[u8], side: usize, nsides: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = 0usize;
    let mut at = 0usize;
    while at + 256 <= track.len() {
        if index % nsides == side {
            out.extend(track[at..at + 256].iter().copied().map(|b| b.reverse_bits()));
        }
        at += 256;
        index += 1;
    }
    out
}

fn decode_side(buf: &[u8], sectors: &mut Vec<((u8, u8, u8), Vec<u8>)>) {
    let mut bits = Vec::with_capacity(buf.len() * 8);
    for byte in buf {
        for shift in (0..8).rev() {
            bits.push((byte >> shift) & 1);
        }
    }
    let mut marks = Vec::new();
    let mut acc = 0u16;
    for (n, bit) in bits.iter().copied().enumerate() {
        acc = (acc << 1) | bit as u16;
        if n >= 15 && acc == 0x4489 {
            marks.push(n + 1);
        }
    }
    let mut i = 0usize;
    while i < marks.len() {
        let mut group_end = marks[i];
        let mut j = i + 1;
        while j < marks.len() && marks[j] - group_end < 40 {
            group_end = marks[j];
            j += 1;
        }
        if mfm_bytes(&bits, group_end, 1).as_deref() == Some(&[0xFE]) {
            if let Some(hdr) = mfm_bytes(&bits, group_end, 5) {
                let cyl = hdr[1];
                let head = hdr[2];
                let sec = hdr[3];
                let size_code = hdr[4];
                if size_code == 2 {
                    let mut k = j;
                    while k < marks.len() && marks[k] - group_end < 4000 {
                        let mut data_at = marks[k];
                        let mut t = k + 1;
                        while t < marks.len() && marks[t] - data_at < 40 {
                            data_at = marks[t];
                            t += 1;
                        }
                        if mfm_bytes(&bits, data_at, 1).as_deref() == Some(&[0xFB]) {
                            if let Some(payload) = mfm_bytes(&bits, data_at + 16, 512) {
                                let key = (cyl, head, sec);
                                if !sectors.iter().any(|(have, _)| *have == key) {
                                    sectors.push((key, payload));
                                }
                            }
                            break;
                        }
                        k = t;
                    }
                }
            }
        }
        i = j;
    }
}

fn mfm_bytes(bits: &[u8], start: usize, count: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(count);
    let mut i = start;
    for _ in 0..count {
        if i + 16 > bits.len() {
            return None;
        }
        let mut value = 0u8;
        for _ in 0..8 {
            value = (value << 1) | bits[i + 1];
            i += 2;
        }
        out.push(value);
    }
    Some(out)
}
