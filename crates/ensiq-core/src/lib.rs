//! Core library for Ensoniq ASR disk management (ZuluSCSI + Ensoniq FS).

mod adapters;
mod fs;
mod image_kind;
mod ops;
mod storage;
mod zulu;

pub use adapters::{
    decode_hfe, open_ensoniq_source, AdapterError, DmgAttachHelper, GieblerDiskStore, HfeDecodeHook,
    IsoSource,
    OpenSource, SingleFileSource, SourceWritePolicy,
};
pub use fs::{
    boot_advisories_for_slot5, check_capacity, classify_capacity, format_asr_image,
    format_asr_image_with_available, Advisory,
    AvailableSpace, BootMeta, CapacityClass, CapacityPolicyError, DirEntry, DirId, DirListing,
    EnsoniqName, FileType, Force, FormatError, FormatReport, PresentationRole, PresentationSlot,
    DiskFacts, SourceGuard, Volume, VolumeError, VolumeIdentity, BLOCK_SIZE, DEFAULT_FORMAT_SIZE_BYTES, DIR_ENTRY_LEN,
    DIR_MAX_ENTRIES,
    ROOT_PRESENTATION_SLOT,
};
pub use ops::{
    copy_entry, create_zulu_card, create_zulu_card_at, create_zulu_hd_image, export_zulu_card,
    repair_directory, DirectoryRepair, inspect_layout, repair_layout, LayoutHealth, LayoutRepair, LayoutWatch,
    place_asr_image_on_card, PlaceHdReport, install_os_on_root, patch_os_block_on_file,
    build_cross_volume_path_remap, inspect_bank_paths, remap_bank_paths, reset_banks_in_folder,
    retarget_bank_labels, retarget_banks_from_label, retarget_banks_under, audit_zulu_images,
    apply_slot_replacements, place_root_slot5, reorder_entry,
    BankResetReport, reset_banks_with_roots, unmatched_bank_labels, BankLabelUse,
    catalog_name, copy_disk_entries, BankInspection, BankTrack,
    import_host_path, move_disk_entries, remove_disk_entries, sort_directory_by_name,
    unique_catalog_name,
    bank_effect_name, clear_effect_flags_in_folder, clear_track_effect_flags, embed_effect_into_bank,
    embed_effects_in_folder, match_demo_effect_name, zero_effect_pad_in_folder,
    zero_nonconformant_effect_pad,
    BankEffectError, BankEffectReport, BANK_EFFECT_OFF,
    BankPathError, CopyError,
    FolderDepth,
    CopyOpts, OsInstallError, PathRemap, RemapReport, TransferNote, TransferReport,
    ZuluCreateError, ZuluCreateOptions, ZuluIdentityNote, ASR_MAX_FOLDER_DEPTH, BANK_PATH_RECORD_LEN,
    BANK_PATH_RECORD_MAGIC, BANK_PATH_TABLE_OFF, BANK_PATH_TABLE_STRIDE, EPS_MAX_FOLDER_DEPTH,
};
pub use image_kind::{sniff_image, ImageKind, ImageSniffError, SniffResult};
pub use storage::{StorageError, StorageRoot};
pub use zulu::{default_asr_ids, MediaKind, ZuluCard, ZuluError, ZuluImage};
