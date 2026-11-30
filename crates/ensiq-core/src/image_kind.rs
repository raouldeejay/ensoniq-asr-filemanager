//! Sniff Ensoniq-related image files from a small header prefix.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const PREFIX_LEN: usize = 4096;

/// Class of Ensoniq / vendor image on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    RawEnsoniq,
    TranslatorVirtual,
    GieblerEfe,
    GieblerEde,
    Iso9660OrCd,
    Unknown,
}

/// Outcome of [`sniff_image`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SniffResult {
    pub path: PathBuf,
    pub kind: ImageKind,
}

#[derive(Debug, thiserror::Error)]
pub enum ImageSniffError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Read at most 4 KiB from `path` and classify the image.
pub fn sniff_image(path: &Path) -> Result<SniffResult, ImageSniffError> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; PREFIX_LEN];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    let kind = classify_image(path, &buf);
    Ok(SniffResult {
        path: path.to_path_buf(),
        kind,
    })
}

fn classify_image(path: &Path, buf: &[u8]) -> ImageKind {
    if buf.is_empty() {
        return unknown_or_by_extension(path);
    }

    if is_translator_virtual(buf) {
        return ImageKind::TranslatorVirtual;
    }

    if buf.windows(5).any(|w| w == b"CD001") {
        return ImageKind::Iso9660OrCd;
    }

    if buf.len() >= 2 && buf[0] == 0x0D && buf[1] == 0x0A {
        if is_giebler_single_file(buf) {
            return ImageKind::GieblerEfe;
        }
        if is_giebler_disk(buf) {
            return ImageKind::GieblerEde;
        }
    }

    if is_raw_ensoniq(buf) {
        return ImageKind::RawEnsoniq;
    }

    unknown_or_by_extension(path)
}

const TRANSLATOR_LINE: &[u8] = b"mFormatted with Translator";
const TRANSLATOR_MARK: &[u8] = b"Formatted with Translator";

fn is_translator_virtual(buf: &[u8]) -> bool {
    if buf.starts_with(TRANSLATOR_LINE) {
        return true;
    }
    let scan_end = buf.len().min(512);
    let head = &buf[..scan_end];
    head.windows(TRANSLATOR_MARK.len())
        .any(|w| w == TRANSLATOR_MARK)
}

fn is_giebler_single_file(buf: &[u8]) -> bool {
    buf.len() > 0x31
        && buf[0x2F] == 0x0D
        && buf[0x30] == 0x0A
        && buf[0x31] == 0x1A
}

fn is_giebler_disk(buf: &[u8]) -> bool {
    if buf.len() < 512 {
        return false;
    }
    if is_giebler_single_file(buf) {
        return false;
    }
    let header = &buf[..512];
    if !(header[0] == 0x0D && header[1] == 0x0A) {
        return false;
    }
    let text = String::from_utf8_lossy(&header[2..0x60.min(header.len())]);
    if text.contains(" Disk") {
        return true;
    }
    header[0x1FF] != 0 && matches!(header[0x1FF], 0x02 | 0x03 | 0x04 | 0x07 | 0xCB | 0xCC)
}

fn is_raw_ensoniq(buf: &[u8]) -> bool {
    if buf.len() >= 0x228 {
        if &buf[0x226..0x228] == b"ID" {
            return true;
        }
    }
    if buf.len() >= 0x41E {
        if &buf[0x41C..0x41E] == b"OS" {
            return true;
        }
    }
    false
}

fn unknown_or_by_extension(path: &Path) -> ImageKind {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return ImageKind::Unknown;
    };
    if ext.eq_ignore_ascii_case("iso") || ext.eq_ignore_ascii_case("cdr") {
        ImageKind::Iso9660OrCd
    } else if ext.eq_ignore_ascii_case("ede") || ext.eq_ignore_ascii_case("eda") {
        ImageKind::GieblerEde
    } else if ext.eq_ignore_ascii_case("efe")
        || ext.eq_ignore_ascii_case("efa")
        || ext.eq_ignore_ascii_case("ins")
    {
        ImageKind::GieblerEfe
    } else {
        ImageKind::Unknown
    }
}