//! Apple `.dmg` — payload attach is platform-specific (read-only source).

use super::AdapterError;
use std::path::{Path, PathBuf};

/// macOS helper to attach and return a path to the SCSI/raw payload inside a DMG.
pub trait DmgAttachHelper: Send + Sync {
    fn attach_payload_path(&self, dmg: &Path) -> Result<PathBuf, AdapterError>;
}

#[cfg(target_os = "macos")]
pub fn default_dmg_helper() -> Option<&'static dyn DmgAttachHelper> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn default_dmg_helper() -> Option<&'static dyn DmgAttachHelper> {
    None
}

pub fn open(path: &Path) -> Result<(), AdapterError> {
    if let Some(_helper) = default_dmg_helper() {
        // Reserved for Task 6+ / optional `hdiutil` wiring behind the trait.
    }
    Err(AdapterError::DmgNeedsHelper {
        path: path.to_path_buf(),
    })
}