//! The disk a user copies from is never opened for writing.

use super::{Volume, VolumeError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Remembers which image is the source so every write path can refuse it.
#[derive(Debug, Default)]
pub struct SourceGuard {
    source: Mutex<Option<PathBuf>>,
}

impl SourceGuard {
    pub const fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    pub fn set(&self, path: Option<&Path>) {
        let resolved = path.map(canonical);
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = resolved;
    }

    pub fn is_source(&self, path: &Path) -> bool {
        let guard = self.source.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_deref().is_some_and(|source| source == canonical(path))
    }

    /// Open `path` for writing unless it is the source.
    pub fn open_rw(&self, path: &Path) -> Result<Volume, VolumeError> {
        if self.is_source(path) {
            return Err(VolumeError::ReadOnlySource);
        }
        Volume::open_rw(path)
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
