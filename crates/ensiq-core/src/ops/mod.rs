//! Cross-volume operations (copy, bank path rewrite).

mod bank_path;
mod copy;
mod os_root;
mod zulu_create;

pub use bank_path::{
    build_cross_volume_path_remap, remap_bank_paths, BankPathError, PathRemap, RemapReport,
    BANK_PATH_RECORD_LEN, BANK_PATH_RECORD_MAGIC, BANK_PATH_TABLE_OFF, BANK_PATH_TABLE_STRIDE,
};
pub use copy::{copy_entry, CopyError, CopyOpts};
pub use os_root::{install_os_on_root, patch_os_block_on_file, OsInstallError};
pub use zulu_create::{create_zulu_hd_image, export_zulu_card, ZuluCreateError, ZuluCreateOptions};