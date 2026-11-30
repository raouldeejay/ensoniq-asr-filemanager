use std::fs;
use std::path::{Path, PathBuf};

const ZULU_INI: &str = "zuluscsi.ini";

/// SCSI media kind inferred from a ZuluSCSI image filename prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    HardDisk,
    CdRom,
    Other,
}

/// One discovered image on a ZuluSCSI SD card or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZuluImage {
    pub id: u8,
    pub kind: MediaKind,
    pub path: PathBuf,
    pub label_hint: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ZuluError {
    #[error("not a directory: {0}")]
    NotADirectory(PathBuf),
    #[error("missing {ZULU_INI} in {0} (use open_as_folder to skip)")]
    MissingIni(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Inventory of ZuluSCSI image files in a card root directory.
#[derive(Debug)]
pub struct ZuluCard {
    root: PathBuf,
    images: Vec<ZuluImage>,
}

impl ZuluCard {
    /// Open a folder that contains `zuluscsi.ini`.
    pub fn open(path: &Path) -> Result<Self, ZuluError> {
        if !path.is_dir() {
            return Err(ZuluError::NotADirectory(path.to_path_buf()));
        }
        if !path.join(ZULU_INI).is_file() {
            return Err(ZuluError::MissingIni(path.to_path_buf()));
        }
        Self::discover(path)
    }

    /// Open a folder as a ZuluSCSI layout without requiring `zuluscsi.ini`.
    pub fn open_as_folder(path: &Path) -> Result<Self, ZuluError> {
        if !path.is_dir() {
            return Err(ZuluError::NotADirectory(path.to_path_buf()));
        }
        Self::discover(path)
    }

    pub fn images(&self) -> &[ZuluImage] {
        &self.images
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn discover(path: &Path) -> Result<Self, ZuluError> {
        let mut images = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if !file_type.is_file() {
                continue;
            }
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            if let Some(parsed) = parse_zulu_image_name(&name) {
                images.push(ZuluImage {
                    id: parsed.id,
                    kind: parsed.kind,
                    path: entry.path(),
                    label_hint: parsed.label_hint,
                });
            }
        }
        images.sort_by(|a, b| {
            a.id
                .cmp(&b.id)
                .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(Self {
            root: path.to_path_buf(),
            images,
        })
    }
}

/// Default SCSI IDs to offer when creating ASR-oriented ZuluSCSI images (ID 3 is the sampler).
pub fn default_asr_ids() -> &'static [u8] {
    &[0, 1, 2, 4, 5, 6, 7]
}

struct ParsedName {
    id: u8,
    kind: MediaKind,
    label_hint: Option<String>,
}

fn kind_rank(kind: MediaKind) -> u8 {
    match kind {
        MediaKind::HardDisk => 0,
        MediaKind::CdRom => 1,
        MediaKind::Other => 2,
    }
}

/// Parse ZuluSCSI-style `HDn` / `CDn` filenames (`HD0.img`, `HD1-LABEL.img`, `CD5.iso`).
fn parse_zulu_image_name(name: &str) -> Option<ParsedName> {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let (prefix, kind) = if stem.len() >= 3 && stem.as_bytes()[0..2].eq_ignore_ascii_case(b"HD") {
        (2, MediaKind::HardDisk)
    } else if stem.len() >= 3 && stem.as_bytes()[0..2].eq_ignore_ascii_case(b"CD") {
        (2, MediaKind::CdRom)
    } else {
        return None;
    };

    let rest = &stem[prefix..];
    let mut digits_end = 0;
    for (i, ch) in rest.char_indices() {
        if ch.is_ascii_digit() {
            digits_end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if digits_end == 0 {
        return None;
    }
    let id: u8 = rest[..digits_end].parse().ok()?;
    let label_hint = if rest.len() > digits_end && rest.as_bytes()[digits_end] == b'-' {
        let label = &rest[digits_end + 1..];
        if label.is_empty() {
            None
        } else {
            Some(label.to_string())
        }
    } else {
        None
    };

    Some(ParsedName {
        id,
        kind,
        label_hint,
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn parse_names() {
        let p = parse_zulu_image_name("HD0.img").unwrap();
        assert_eq!(p.id, 0);
        assert_eq!(p.kind, MediaKind::HardDisk);
        assert_eq!(p.label_hint, None);

        let p = parse_zulu_image_name("HD1-LIBRARY.img").unwrap();
        assert_eq!(p.id, 1);
        assert_eq!(p.label_hint.as_deref(), Some("LIBRARY"));

        let p = parse_zulu_image_name("CD5.iso").unwrap();
        assert_eq!(p.id, 5);
        assert_eq!(p.kind, MediaKind::CdRom);
    }
}