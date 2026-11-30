//! Core library for Ensoniq ASR disk management (ZuluSCSI + Ensoniq FS).

mod adapters;
mod fs;
mod image_kind;
mod ops;
mod storage;
mod zulu;

pub use adapters::{
    open_ensoniq_source, AdapterError, DmgAttachHelper, GieblerDiskStore, HfeDecodeHook, IsoSource,
    OpenSource, SingleFileSource, SourceWritePolicy,
};
pub use fs::{
    boot_advisories_for_slot5, check_capacity, classify_capacity, format_asr_image,
    format_asr_image_with_available, Advisory,
    AvailableSpace, BootMeta, CapacityClass, CapacityPolicyError, DirEntry, DirId, DirListing,
    EnsoniqName, FileType, Force, FormatError, FormatReport, PresentationRole, PresentationSlot,
    Volume, VolumeError, VolumeIdentity, BLOCK_SIZE, DEFAULT_FORMAT_SIZE_BYTES, DIR_MAX_ENTRIES,
    ROOT_PRESENTATION_SLOT,
};
pub use ops::{
    copy_entry, create_zulu_hd_image, export_zulu_card, install_os_on_root, patch_os_block_on_file,
    build_cross_volume_path_remap, remap_bank_paths, BankPathError, CopyError, CopyOpts,
    OsInstallError, PathRemap, RemapReport,
    ZuluCreateError, ZuluCreateOptions, BANK_PATH_RECORD_LEN, BANK_PATH_RECORD_MAGIC,
    BANK_PATH_TABLE_OFF, BANK_PATH_TABLE_STRIDE,
};
pub use image_kind::{sniff_image, ImageKind, ImageSniffError, SniffResult};
pub use storage::{StorageError, StorageRoot};
pub use zulu::{default_asr_ids, MediaKind, ZuluCard, ZuluError, ZuluImage};
