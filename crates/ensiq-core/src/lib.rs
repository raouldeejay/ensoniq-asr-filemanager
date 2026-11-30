//! Core library for Ensoniq ASR disk management (ZuluSCSI + Ensoniq FS).

mod adapters;
mod fs;
mod image_kind;
mod storage;
mod zulu;

pub use adapters::{
    open_ensoniq_source, AdapterError, DmgAttachHelper, GieblerDiskStore, HfeDecodeHook, IsoSource,
    OpenSource, SingleFileSource, SourceWritePolicy,
};
pub use fs::{
    classify_capacity, format_asr_image, AvailableSpace, CapacityClass, CapacityPolicyError, DirEntry,
    DirId, DirListing, EnsoniqName, FileType, Force, FormatError, FormatReport, Volume,
    VolumeError, DEFAULT_FORMAT_SIZE_BYTES, DIR_MAX_ENTRIES,
};
pub use image_kind::{sniff_image, ImageKind, ImageSniffError, SniffResult};
pub use storage::{StorageError, StorageRoot};
pub use zulu::{default_asr_ids, MediaKind, ZuluCard, ZuluError, ZuluImage};
