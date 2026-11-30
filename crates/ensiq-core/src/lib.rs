//! Core library for Ensoniq ASR disk management (ZuluSCSI + Ensoniq FS).

mod image_kind;
mod storage;
mod zulu;

pub use image_kind::{sniff_image, ImageKind, ImageSniffError, SniffResult};
pub use storage::{StorageRoot, StorageError};
pub use zulu::{default_asr_ids, MediaKind, ZuluCard, ZuluError, ZuluImage};