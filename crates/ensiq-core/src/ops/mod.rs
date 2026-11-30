//! Cross-volume operations (copy, bank path rewrite).

mod bank_path;
mod copy;

pub use bank_path::{
    remap_bank_paths, BankPathError, PathRemap, RemapReport, BANK_PATH_RECORD_LEN,
    BANK_PATH_RECORD_MAGIC, BANK_PATH_TABLE_OFF, BANK_PATH_TABLE_STRIDE,
};
pub use copy::{copy_entry, CopyError, CopyOpts};