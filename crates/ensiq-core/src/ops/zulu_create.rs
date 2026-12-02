//! Create formatted ZuluSCSI HD images and export full card layouts.

use super::bank_path::retarget_banks_from_label;
use crate::{
    check_capacity, format_asr_image, inspect_layout, repair_layout, DirId, EnsoniqName, Force,
    FormatError, FormatReport, Volume, VolumeError, ZuluCard,
};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom};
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
    #[error("the card has {available} bytes free but the image needs {needed} bytes")]
    NoRoom { available: u64, needed: u64 },
    #[error("SCSI id {id} is already claimed by {path}; the firmware mounts only one image per id")]
    IdTaken { id: u8, path: PathBuf },
    #[error("card folder name cannot be empty or contain a path")]
    BadFolderName,
    #[error("SCSI ID {0} does not fit in a bank device byte; use 0–2 or 4–7")]
    BadScsiId(u8),
    #[error("not a file: {0}")]
    NotAFile(PathBuf),
    #[error(transparent)]
    Bank(#[from] super::bank_path::BankPathError),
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
    if img_path.exists() {
        return Err(ZuluCreateError::ImageExists(img_path));
    }
    if let Some(path) = claiming_image(card_dir, id, None) {
        return Err(ZuluCreateError::IdTaken { id, path });
    }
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
        let reserved = crate::fs::reserve_one_extent(&file, size_bytes);
        file.set_len(size_bytes)?;
        let class = check_capacity(size_bytes, opts.force).map_err(|_| FormatError::CapacityRefused)?;
        FormatReport {
            capacity_class: class,
            contiguous: reserved || crate::fs::file_is_one_extent(&img_path),
        }
    };
    ensure_asr_zulu_ini(&card_dir.join(ZULU_INI))?;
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
        if let Some(vol) = &opened {
            if inspect_layout(vol).is_ok_and(|health| !health.readable) {
                messages.push("the ASR cannot read this disk until it is repaired".into());
            }
        }
        for other in images.iter().filter(|o| o.id == image.id && o.path != image.path) {
            let name = other
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            messages.push(format!(
                "{name} also claims SCSI id {}; the firmware mounts only one",
                image.id
            ));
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

/// Host-compatibility keys from the ZuluSCSI template. Firmware 24.05.17 applies these
/// when the lines are commented; the card ini stores them as active settings.
///
/// `SectorsPerTrack` and `HeadsPerCylinder` are 0 so the firmware derives a geometry
/// that divides the image. The template's 63 × 255 is only the fallback after that
/// search fails; writing those numbers skips the search. `Type` 0 is a fixed disk,
/// which uses 512-byte sectors. `BlockSize` 512 is that sector size. Firmware
/// 24.05.17 still takes 512 from the HD name; later firmware reads the key.
const ASR_ZULU_INI: &[(&str, &str)] = &[
    ("SelectionDelay", "255"),
    ("Quirks", "0"),
    ("EnableUnitAttention", "0"),
    ("EnableSCSI2", "1"),
    ("EnableSelLatch", "0"),
    ("MapLunsToIDs", "0"),
    ("EnableParity", "1"),
    ("Type", "0"),
    ("BlockSize", "512"),
    ("SectorsPerTrack", "0"),
    ("HeadsPerCylinder", "0"),
];

#[derive(Debug, Clone)]
pub struct PlaceHdReport {
    pub path: PathBuf,
    pub scsi_id: u8,
    pub device_id: u8,
    pub label: String,
    pub banks: usize,
    pub contiguous: bool,
    /// The copy failed the layout check and was repaired on the card.
    pub repaired: bool,
}

/// Copy an existing ASR image onto a card as `HD{id}.img`, set its device byte and
/// label, retarget banks that used the previous name, and write the ASR ini keys.
pub fn place_asr_image_on_card(
    card: &Path,
    src: &Path,
    id: u8,
    label: &str,
) -> Result<PlaceHdReport, ZuluCreateError> {
    if id == 3 {
        return Err(ZuluCreateError::ReservedId3);
    }
    if id > 7 {
        return Err(ZuluCreateError::BadScsiId(id));
    }
    if !card.is_dir() {
        return Err(ZuluCreateError::NotADirectory(card.to_path_buf()));
    }
    if !src.is_file() {
        return Err(ZuluCreateError::NotAFile(src.to_path_buf()));
    }
    let dest = card.join(format!("HD{id}.img"));
    let same = same_file(src, &dest);
    if !same {
        if dest.exists() {
            return Err(ZuluCreateError::ImageExists(dest));
        }
        if let Some(path) = claiming_image(card, id, Some(src)) {
            return Err(ZuluCreateError::IdTaken { id, path });
        }
    }

    // A copy is finished under a name the firmware ignores (leading underscore) and
    // only renamed to HD{id}.img once it is complete, so a failure never leaves a
    // half-written disk for the board to mount.
    let (work, contiguous) = if same {
        (dest.clone(), crate::fs::file_is_one_extent(&dest))
    } else if is_hd_image(src) && same_parent(src, card) {
        fs::rename(src, &dest)?;
        let contiguous = crate::fs::file_is_one_extent(&dest);
        (dest.clone(), contiguous)
    } else {
        let tmp = card.join("_ensiq-placing.img");
        let _ = fs::remove_file(&tmp);
        let needed = fs::metadata(src)?.len();
        let available = crate::AvailableSpace::at(card)?;
        if available < needed {
            return Err(ZuluCreateError::NoRoom { available, needed });
        }
        match copy_one_extent(src, &tmp) {
            Ok(contiguous) => (tmp, contiguous),
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                return Err(err.into());
            }
        }
    };

    let prepared = prepare_placed(&work, id, label);
    let (stored, banks, repaired) = match prepared {
        Ok(done) => done,
        Err(err) => {
            if work != dest {
                let _ = fs::remove_file(&work);
            }
            return Err(err);
        }
    };
    if work != dest {
        fs::rename(&work, &dest)?;
    }
    ensure_asr_zulu_ini(&card.join(ZULU_INI))?;
    Ok(PlaceHdReport {
        path: dest,
        scsi_id: id,
        device_id: id + 1,
        label: stored,
        banks,
        contiguous,
        repaired,
    })
}

/// Repair the layout when the ASR could not read it, then set device byte, label and banks.
fn prepare_placed(path: &Path, id: u8, label: &str) -> Result<(String, usize, bool), ZuluCreateError> {
    let mut vol = Volume::open_rw(path)?;
    let repaired = if inspect_layout(&vol)?.readable {
        false
    } else {
        repair_layout(&mut vol)?;
        true
    };
    let previous = vol.identity()?;
    let previous_label = seven_char_label(&previous.volume_label);
    let stored = {
        let trimmed = label.trim();
        if trimmed.is_empty() {
            previous_label.clone()
        } else {
            trimmed.chars().take(7).collect()
        }
    };
    vol.set_volume_identity(id + 1, &EnsoniqName::new(&stored))?;
    let banks = retarget_banks_from_label(&mut vol, &previous_label)?;
    Ok((stored, banks, repaired))
}

/// Another HD/CD image on the card that the firmware would bind to `id`.
fn claiming_image(card: &Path, id: u8, except: Option<&Path>) -> Option<PathBuf> {
    let found = ZuluCard::open_as_folder(card).ok()?;
    found
        .images()
        .iter()
        .filter(|image| image.id == id)
        .find(|image| except.is_none_or(|skip| !same_file(&image.path, skip)))
        .map(|image| image.path.clone())
}

fn seven_char_label(label: &[u8; 12]) -> String {
    String::from_utf8_lossy(&label[..7])
        .trim_end_matches([' ', '\0'])
        .to_string()
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn same_parent(file: &Path, dir: &Path) -> bool {
    match (file.parent().and_then(|p| p.canonicalize().ok()), dir.canonicalize().ok()) {
        (Some(parent), Some(dir)) => parent == dir,
        _ => false,
    }
}

fn is_hd_image(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    stem.len() >= 3 && stem[..2].eq_ignore_ascii_case("hd") && stem.as_bytes()[2].is_ascii_digit()
}

fn ensure_asr_zulu_ini(path: &Path) -> io::Result<()> {
    let existing = if path.is_file() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let mut lines: Vec<String> = existing.lines().map(|line| line.to_string()).collect();
    if !lines.iter().any(|line| line.trim() == "[SCSI]") {
        lines.insert(0, "[SCSI]".to_string());
    }
    let start = lines.iter().position(|line| line.trim() == "[SCSI]").unwrap_or(0);
    let mut end = lines
        .iter()
        .skip(start + 1)
        .position(|line| {
            let trimmed = line.trim();
            trimmed.starts_with('[') && trimmed.ends_with(']')
        })
        .map(|index| start + 1 + index)
        .unwrap_or(lines.len());
    for (key, value) in ASR_ZULU_INI {
        let found = lines[start + 1..end].iter().position(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('#') || trimmed.starts_with(';') {
                return false;
            }
            trimmed.split('=').next().is_some_and(|name| name.trim() == *key)
        });
        if let Some(rel) = found {
            lines[start + 1 + rel] = format!("{key} = {value}");
        } else {
            lines.insert(end, format!("{key} = {value}"));
            end += 1;
        }
    }
    fs::write(path, lines.join("\n") + "\n")
}

fn copy_one_extent(src: &Path, dst: &Path) -> io::Result<bool> {
    let len = fs::metadata(src)?.len();
    let mut input = File::open(src)?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(dst)?;
    let contig = crate::fs::reserve_one_extent(&output, len);
    if contig {
        output.set_len(len)?;
        output.seek(SeekFrom::Start(0))?;
    }
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(contig || crate::fs::file_is_one_extent(dst))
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