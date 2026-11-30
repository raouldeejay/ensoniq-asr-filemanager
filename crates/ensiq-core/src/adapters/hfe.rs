//! HxC `.hfe` — detect only in v1; decode hooks for later (read-only source).

use super::{AdapterError, SourceWritePolicy};
use std::path::{Path, PathBuf};

/// Future: decode HFE into a read-only raw floppy view (no write-back to `.hfe`).
pub trait HfeDecodeHook: Send + Sync {
  fn decode_to_raw_floppy(&self, path: &Path) -> Result<PathBuf, AdapterError>;
}

pub fn open(path: &Path) -> Result<(), AdapterError> {
    let _ = SourceWritePolicy::ReadOnlySource;
    Err(AdapterError::HfeDecodeNotYet {
        path: path.to_path_buf(),
    })
}