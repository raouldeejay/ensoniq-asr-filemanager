//! ISO9660 — typed source for later volume browse; v1 returns handle only.

use super::OpenSource;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct IsoSource {
    pub path: PathBuf,
}

pub fn open(path: &Path) -> OpenSource {
    OpenSource::Iso(IsoSource {
        path: path.to_path_buf(),
    })
}