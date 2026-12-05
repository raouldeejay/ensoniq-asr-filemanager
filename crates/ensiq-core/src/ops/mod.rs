//! Cross-volume operations (copy, bank path rewrite).

mod bank_effect;
mod bank_path;
mod copy;
mod directory;
mod layout;
mod os_root;
mod transfer;
mod zulu_create;

pub use bank_effect::{
    bank_effect_name, clear_effect_flags_in_folder, clear_track_effect_flags, embed_effect_into_bank,
    embed_effects_in_folder, match_demo_effect_name, zero_effect_pad_in_folder,
    zero_nonconformant_effect_pad,
    BankEffectError, BankEffectReport, BANK_EFFECT_OFF,
};
pub use bank_path::{
    build_cross_volume_path_remap, inspect_bank_paths, remap_bank_paths, reset_banks_in_folder,
    retarget_bank_labels, retarget_banks_from_label, retarget_banks_under, BankResetReport,
    reset_banks_with_roots, unmatched_bank_labels, BankLabelUse,
    BankInspection, BankPathError,
    BankTrack, PathRemap, RemapReport, BANK_PATH_RECORD_LEN, BANK_PATH_RECORD_MAGIC,
    BANK_PATH_TABLE_OFF, BANK_PATH_TABLE_STRIDE,
};
pub use copy::{copy_entry, CopyError, CopyOpts};
pub use directory::{repair_directory, DirectoryRepair};
pub use layout::{inspect_layout, repair_layout, LayoutHealth, LayoutRepair, LayoutWatch};
pub use transfer::{
    apply_slot_replacements, catalog_name, copy_disk_entries, import_host_path, move_disk_entries,
    place_root_slot5, reorder_entry,
    remove_disk_entries, sort_directory_by_name,
    unique_catalog_name,
    FolderDepth,
    TransferNote, TransferReport, ASR_MAX_FOLDER_DEPTH, EPS_MAX_FOLDER_DEPTH,
};
pub use os_root::{install_os_on_root, patch_os_block_on_file, OsInstallError};
pub use zulu_create::{
    audit_zulu_images, create_zulu_card, create_zulu_card_at, create_zulu_hd_image, export_zulu_card,
    place_asr_image_on_card, PlaceHdReport, ZuluCreateError, ZuluCreateOptions,
    ZuluIdentityNote,
};