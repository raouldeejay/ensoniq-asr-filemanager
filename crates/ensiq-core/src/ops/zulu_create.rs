//! Create formatted ZuluSCSI HD images and export full card layouts.

use crate::{
    check_capacity, format_asr_image, DirId, EnsoniqName, Force, FormatError, FormatReport, Volume,
    VolumeError,
};
use std::fs;
use std::path::{Path, PathBuf};

const ZULU_INI: &str = "zuluscsi.ini";

#[derive(Debug, Clone)]
pub struct ZuluCreateOptions {
    pub format_image: bool,
    pub force: Force,
    pub label: EnsoniqName,
    pub seed_default_dirs: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ZuluCreateError {
    #[error("SCSI ID 3 is reserved for the ASR sampler; use HD0/1/2/4+ instead")]
    ReservedId3,
    #[error(transparent)]
    Format(#[from] FormatError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Volume(#[from] VolumeError),
    #[error("card path is not a directory: {0}")]
    NotADirectory(PathBuf),
    #[error("export destination already exists and is not empty: {0}")]
    DestNotEmpty(PathBuf),
    #[error("HD image already exists: {0}")]
    ImageExists(PathBuf),
    #[error("card folder name cannot be empty or contain a path")]
    BadFolderName,
}

pub fn create_zulu_hd_image(
    card_dir: &Path,
    id: u8,
    size_bytes: u64,
    opts: &ZuluCreateOptions,
) -> Result<FormatReport, ZuluCreateError> {
    if id == 3 {
        return Err(ZuluCreateError::ReservedId3);
    }
    if !card_dir.is_dir() {
        return Err(ZuluCreateError::NotADirectory(card_dir.to_path_buf()));
    }

    let img_path = card_dir.join(format!("HD{id}.img"));
    let report = if opts.format_image {
        let rep = format_asr_image(&img_path, size_bytes, &opts.label, opts.force)?;
        let mut vol = Volume::open_rw(&img_path)?;
        vol.set_volume_identity(id.saturating_add(1), &opts.label)?;
        if opts.seed_default_dirs {
            seed_default_library_dirs(&img_path)?;
        }
        rep
    } else {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&img_path)?;
        file.set_len(size_bytes)?;
        let class = check_capacity(size_bytes, opts.force).map_err(|_| FormatError::CapacityRefused)?;
        FormatReport { capacity_class: class }
    };
    Ok(report)
}

/// Create a ZuluSCSI card folder, `zuluscsi.ini`, and one formatted HD image.
pub fn create_zulu_card(
    parent: &Path,
    folder_name: &str,
    id: u8,
    size_bytes: u64,
    opts: &ZuluCreateOptions,
) -> Result<(PathBuf, FormatReport), ZuluCreateError> {
    if folder_name.is_empty()
        || folder_name == "."
        || folder_name == ".."
        || folder_name.contains('/')
        || folder_name.contains('\\')
    {
        return Err(ZuluCreateError::BadFolderName);
    }
    if !parent.is_dir() {
        return Err(ZuluCreateError::NotADirectory(parent.to_path_buf()));
    }
    create_zulu_card_at(&parent.join(folder_name), id, size_bytes, opts)
}

/// Write `zuluscsi.ini` and one formatted HD image into a folder the user already chose.
pub fn create_zulu_card_at(
    card: &Path,
    id: u8,
    size_bytes: u64,
    opts: &ZuluCreateOptions,
) -> Result<(PathBuf, FormatReport), ZuluCreateError> {
    if card.exists() && !card.is_dir() {
        return Err(ZuluCreateError::NotADirectory(card.to_path_buf()));
    }
    fs::create_dir_all(card)?;
    let ini = card.join(ZULU_INI);
    if !ini.is_file() {
        fs::write(&ini, "[SCSI]\n")?;
    }
    let img = card.join(format!("HD{id}.img"));
    if img.exists() {
        return Err(ZuluCreateError::ImageExists(img));
    }
    let report = create_zulu_hd_image(card, id, size_bytes, opts)?;
    Ok((card.to_path_buf(), report))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZuluIdentityNote {
    pub scsi_id: u8,
    pub path: String,
    pub device_id: Option<u8>,
    pub label7: Option<String>,
    pub expected_device: u8,
    pub messages: Vec<String>,
}

/// Device byte and 7-character label for every image on a card.
/// A hard-disk or CD image named with SCSI id `n` should use bank device `n + 1`.
pub fn audit_zulu_images(images: &[crate::ZuluImage]) -> Vec<ZuluIdentityNote> {
    let mut notes = Vec::new();
    for image in images {
        let expected = image.id.saturating_add(1);
        let opened = Volume::open(&image.path).ok();
        let (device_id, label7) = match &opened {
            Some(vol) => match vol.identity() {
                Ok(id) => {
                    let text = String::from_utf8_lossy(&id.volume_label[..7])
                        .trim_end_matches([' ', '\0'])
                        .to_string();
                    (Some(id.device_id), Some(text))
                }
                Err(_) => (None, None),
            },
            None => (None, None),
        };
        let mut messages = Vec::new();
        if opened.is_none() {
            messages.push("could not read an Ensoniq volume".into());
        }
        if image.id == 3 {
            messages.push("SCSI id 3 is the sampler itself".into());
        } else if image.id > 7 {
            messages.push(format!(
                "SCSI id {} does not fit in a bank device byte",
                image.id
            ));
        } else if device_id.is_some_and(|device| device != expected) {
            messages.push(format!(
                "device {} does not match SCSI id {} (expected {})",
                device_id.unwrap_or(0),
                image.id,
                expected
            ));
        }
        if label7.as_deref().is_some_and(str::is_empty) {
            messages.push("disk label is blank".into());
        }
        notes.push(ZuluIdentityNote {
            scsi_id: image.id,
            path: image.path.display().to_string(),
            device_id,
            label7,
            expected_device: expected,
            messages,
        });
    }
    let mut by_label: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
    for note in &notes {
        if let Some(label) = note.label7.as_ref().filter(|s| !s.is_empty()) {
            by_label.entry(label.clone()).or_default().push(note.scsi_id);
        }
    }
    for note in &mut notes {
        let Some(label) = note.label7.clone().filter(|s| !s.is_empty()) else {
            continue;
        };
        let ids = by_label.get(&label).cloned().unwrap_or_default();
        if ids.len() > 1 {
            let others: Vec<String> = ids
                .iter()
                .filter(|id| **id != note.scsi_id)
                .map(|id| format!("HD{id}"))
                .collect();
            note.messages
                .push(format!("label {label} is also on {}", others.join(", ")));
        }
    }
    notes
}

fn seed_default_library_dirs(img_path: &Path) -> Result<(), ZuluCreateError> {
    let mut vol = Volume::open_rw(img_path)?;
    for name in ["BANKS", "MACROS", "SEQUENCES"] {
        let _ = vol.create_dir(DirId::ROOT, &EnsoniqName::new(name));
    }
    Ok(())
}

pub fn export_zulu_card(src_dir: &Path, dest_dir: &Path) -> Result<(), ZuluCreateError> {
    if !src_dir.is_dir() {
        return Err(ZuluCreateError::NotADirectory(src_dir.to_path_buf()));
    }
    fs::create_dir_all(dest_dir)?;
    if dest_dir.read_dir()?.next().is_some() {
        return Err(ZuluCreateError::DestNotEmpty(dest_dir.to_path_buf()));
    }

    let ini_src = src_dir.join(ZULU_INI);
    if ini_src.is_file() {
        fs::copy(&ini_src, dest_dir.join(ZULU_INI))?;
    }

    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if is_zulu_media_name(&s) {
            fs::copy(entry.path(), dest_dir.join(name))?;
        }
    }
    Ok(())
}

fn is_zulu_media_name(name: &str) -> bool {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    (stem.len() >= 3 && stem[..2].eq_ignore_ascii_case("HD"))
        || (stem.len() >= 3 && stem[..2].eq_ignore_ascii_case("CD"))
}