//! Open workspace storage roots (folders or image files).

use crate::image_kind::{sniff_image, SniffResult};
use crate::zulu::{ZuluCard, ZuluError};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("path does not exist: {0}")]
    NotFound(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Zulu(#[from] ZuluError),
    #[error(transparent)]
    Sniff(#[from] crate::image_kind::ImageSniffError),
}

/// A host path opened as either a workspace directory or a single image file.
#[derive(Debug)]
pub enum StorageRoot {
    Directory {
        path: PathBuf,
        zulu: Option<ZuluCard>,
    },
    Image {
        path: PathBuf,
        sniff: SniffResult,
    },
}

impl StorageRoot {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if !path.exists() {
            return Err(StorageError::NotFound(path.to_path_buf()));
        }
        if path.is_dir() {
            let zulu = if path.join("zuluscsi.ini").is_file() {
                Some(ZuluCard::open(path)?)
            } else {
                None
            };
            Ok(StorageRoot::Directory {
                path: path.to_path_buf(),
                zulu,
            })
        } else {
            let sniff = sniff_image(path)?;
            Ok(StorageRoot::Image {
                path: path.to_path_buf(),
                sniff,
            })
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            StorageRoot::Directory { path, .. } | StorageRoot::Image { path, .. } => path,
        }
    }

    pub fn is_directory(&self) -> bool {
        matches!(self, StorageRoot::Directory { .. })
    }

    pub fn zulu_card(&self) -> Option<&ZuluCard> {
        match self {
            StorageRoot::Directory { zulu, .. } => zulu.as_ref(),
            StorageRoot::Image { .. } => None,
        }
    }

    pub fn image_sniff(&self) -> Option<&SniffResult> {
        match self {
            StorageRoot::Image { sniff, .. } => Some(sniff),
            StorageRoot::Directory { .. } => None,
        }
    }
}