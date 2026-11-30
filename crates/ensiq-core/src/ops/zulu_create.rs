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
        if opts.seed_default_dirs {
            seed_default_library_dirs(&img_path)?;
        }
        rep
    } else {
        let mut file = std::fs::OpenOptions::new()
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