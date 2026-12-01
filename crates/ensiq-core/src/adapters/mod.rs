//! Read adapters for wrapped Ensoniq library formats (HFE/DMG are source-only).

mod dmg;
mod giebler;
mod gkh;
mod hfe;
mod iso;
mod translator;

pub use dmg::DmgAttachHelper;
pub use giebler::GieblerDiskStore;
pub use hfe::{decode_hfe, HfeDecodeHook};
pub(crate) use translator::payload_offset as translator_payload_offset;
pub use iso::IsoSource;

use crate::{Volume, VolumeError};
use crate::image_kind::{sniff_image, ImageKind, ImageSniffError};
use std::fs::File;
use std::path::{Path, PathBuf};

pub const BLOCK_SIZE: u64 = 512;

/// Whether persisting changes can target this open source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceWritePolicy {
    /// Raw Ensoniq SCSI/floppy image (normal write target).
    WritableRaw,
    /// Wrapper format — never write back into HFE/DMG/ISO container in v1.
    ReadOnlySource,
}

#[derive(Debug, Clone)]
pub struct SingleFileSource {
    path: PathBuf,
    header_len: u64,
    file_len: u64,
}

impl SingleFileSource {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn header_len(&self) -> u64 {
        self.header_len
    }

    pub fn payload_len(&self) -> u64 {
        self.file_len.saturating_sub(self.header_len)
    }
}

#[derive(Debug)]
pub enum OpenSource {
    Volume(Volume),
    /// Decoded floppy or other source that must not be written back.
    ReadOnlyVolume(Volume),
    SingleFile(SingleFileSource),
    Iso(IsoSource),
}

impl OpenSource {
    pub fn write_policy(&self) -> SourceWritePolicy {
        match self {
            OpenSource::Volume(_) => SourceWritePolicy::WritableRaw,
            OpenSource::ReadOnlyVolume(_) => SourceWritePolicy::ReadOnlySource,
            OpenSource::SingleFile(_) => SourceWritePolicy::ReadOnlySource,
            OpenSource::Iso(_) => SourceWritePolicy::ReadOnlySource,
        }
    }

    pub fn into_volume(self) -> Result<Volume, AdapterError> {
        match self {
            OpenSource::Volume(v) | OpenSource::ReadOnlyVolume(v) => Ok(v),
            _ => Err(AdapterError::NotAVolume),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sniff(#[from] ImageSniffError),
    #[error(transparent)]
    Volume(#[from] VolumeError),
    #[error("Translator virtual image requires an adapter; use the raw payload offset")]
    TranslatorNeedsAdapter,
    #[error("Translator image: {0}")]
    TranslatorInvalid(String),
    #[error("opened source is not a disk volume (single-file or ISO)")]
    NotAVolume,
    #[error("Giebler disk image invalid: {0}")]
    GieblerInvalid(String),
    #[error("GKH image invalid: {0}")]
    GkhInvalid(String),
    #[error(
        "DMG opening requires a platform attach helper (e.g. hdiutil on macOS); no write-back to DMG"
    )]
    DmgNeedsHelper { path: PathBuf },
    #[error("HFE decode failed: {0}")]
    HfeInvalid(String),
    #[error("unsupported or unrecognized Ensoniq source: {0}")]
    Unsupported(String),
}

impl AdapterError {
    pub fn write_policy(&self) -> Option<SourceWritePolicy> {
        match self {
            AdapterError::DmgNeedsHelper { .. } | AdapterError::HfeInvalid(_) => {
                Some(SourceWritePolicy::ReadOnlySource)
            }
            _ => None,
        }
    }
}

/// Classify `path` and unwrap into a volume, single-file Giebler handle, or ISO handle.
pub fn open_ensoniq_source(path: &Path) -> Result<OpenSource, AdapterError> {
    let sniff = sniff_image(path)?;
    match sniff.kind {
        ImageKind::RawEnsoniq => Ok(OpenSource::Volume(Volume::open(path)?)),
        ImageKind::Gkh => Ok(OpenSource::Volume(gkh::open_volume(path)?)),
        ImageKind::GieblerEde => Ok(OpenSource::Volume(giebler::open_disk_volume(path)?)),
        ImageKind::GieblerEfe => Ok(OpenSource::SingleFile(open_single_file(path)?)),
        ImageKind::Iso9660OrCd => Ok(iso::open(path)),
        ImageKind::Hfe => Ok(OpenSource::ReadOnlyVolume(hfe::open_readonly_volume(path)?)),
        ImageKind::Dmg => {
            dmg::open(path)?;
            unreachable!()
        }
        ImageKind::TranslatorVirtual => {
            let (vol, writable) = translator::open_volume(path)?;
            if writable {
                Ok(OpenSource::Volume(vol))
            } else {
                Ok(OpenSource::ReadOnlyVolume(vol))
            }
        },
        ImageKind::Unknown => Err(AdapterError::Unsupported(format!(
            "unknown image kind for {}",
            path.display()
        ))),
    }
}

fn open_single_file(path: &Path) -> Result<SingleFileSource, AdapterError> {
    let len = File::open(path)?.metadata()?.len();
    if len < BLOCK_SIZE {
        return Err(AdapterError::GieblerInvalid(
            "Giebler single-file image too small".into(),
        ));
    }
    Ok(SingleFileSource {
        path: path.to_path_buf(),
        header_len: BLOCK_SIZE,
        file_len: len,
    })
}
