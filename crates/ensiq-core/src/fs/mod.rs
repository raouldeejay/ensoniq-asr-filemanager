//! Ensoniq EPS/ASR-family filesystem (raw block images).

mod boot_meta;
mod capacity;
mod dir;
mod extent;
mod file;
mod format;
mod guard;
mod volume;

pub use boot_meta::{
    boot_advisories_for_slot5, Advisory, BootMeta, PresentationRole, PresentationSlot,
};
pub use capacity::{
    check_capacity, classify_capacity, CapacityClass, CapacityPolicyError, Force,
    DEFAULT_FORMAT_SIZE_BYTES,
};
pub use dir::{
    DirEntry, DirId, DirListing, EnsoniqName, FileType, DIR_ENTRY_LEN, DIR_MAX_ENTRIES,
    DIR_SLOT_COUNT, ROOT_PRESENTATION_SLOT,
};
pub(crate) use format::{fat_sector_count, first_file_block};
pub use format::{
    format_asr_image, format_asr_image_with_available, AvailableSpace, FormatError, FormatReport,
};
pub use guard::SourceGuard;
pub use volume::{DiskFacts, Volume, VolumeError, VolumeIdentity, BLOCK_SIZE};
pub(crate) use extent::{file_is_one_extent, reserve_one_extent};
pub(crate) use file::read_fat_entry;
pub(crate) use volume::{StagedFile, VolumeBacking};
