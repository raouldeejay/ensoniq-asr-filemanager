//! Core library for Ensoniq ASR disk management (ZuluSCSI + Ensoniq FS).

mod zulu;

pub use zulu::{default_asr_ids, MediaKind, ZuluCard, ZuluError, ZuluImage};