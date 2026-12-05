//! Catalog names, recursive copy, host import, and directory sort.

use super::bank_path::rewrite_bank_slot_paths;
use super::copy::{CopyError, CopyOpts};
use crate::{
    DirEntry, DirId, EnsoniqName, FileType, Volume, VolumeError, DIR_ENTRY_LEN, DIR_MAX_ENTRIES,
    ROOT_PRESENTATION_SLOT,
};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Folders under the root on an ASR-10. A file may still sit in the deepest folder.
pub const ASR_MAX_FOLDER_DEPTH: u8 = 11;
/// Folders under the root on an EPS or EPS-16 Plus.
pub const EPS_MAX_FOLDER_DEPTH: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferNote {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferReport {
    pub copied: usize,
    pub notes: Vec<TransferNote>,
}

/// 12-character catalog name from a Giebler header, or from a filename stem.
pub fn catalog_name(header: &[u8], filename: &str) -> String {
    if let Some(from_header) = name_from_header(header) {
        return fit_name(&from_header);
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    fit_name(stem)
}

fn name_from_header(header: &[u8]) -> Option<String> {
    if header.len() < 8 || header[0] != 0x0D || header[1] != 0x0A {
        return None;
    }
    let end = header
        .iter()
        .position(|&b| b == 0x1A)
        .unwrap_or(header.len().min(0x2F));
    let text = String::from_utf8_lossy(&header[2..end]);
    let after = text.split("File:").nth(1)?.trim_start();
    if after.trim().is_empty() {
        return None;
    }
    Some(after.chars().take(12).collect())
}

fn fit_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.chars().count() >= 12 {
            break;
        }
        if ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_uppercase());
        } else if ch.is_ascii_digit() || ch == ' ' || ch == '-' || ch == '_' || ch == '*' || ch == '+'
        {
            // `*` / `+` appear in factory catalog names (e.g. MOVE ME*8MB, STBS+HITS).
            out.push(ch);
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        "UNTITLED".into()
    } else {
        trimmed
    }
}

/// Reserve `desired` in `taken`, adding `~N` when the name is already used.
pub fn unique_catalog_name(taken: &mut HashSet<String>, desired: &str) -> Option<String> {
    let base = fit_name(desired);
    if !taken.contains(&base) {
        taken.insert(base.clone());
        return Some(base);
    }
    for n in 1..100 {
        let suffix = format!("~{n}");
        let room = 12usize.saturating_sub(suffix.chars().count());
        if room == 0 {
            continue;
        }
        let stem: String = base.chars().take(room).collect::<String>().trim_end().to_string();
        if stem.is_empty() {
            continue;
        }
        let candidate = format!("{stem}{suffix}");
        if candidate.chars().count() <= 12 && !taken.contains(&candidate) {
            taken.insert(candidate.clone());
            return Some(candidate);
        }
    }
    None
}

fn taken_names(vol: &Volume, dir: DirId) -> Result<HashSet<String>, VolumeError> {
    let listing = vol.read_dir(dir)?;
    Ok(listing
        .entries
        .iter()
        .map(|e| e.name.as_str().to_string())
        .collect())
}

fn note(report: &mut TransferReport, path: &Path, reason: impl Into<String>) {
    report.notes.push(TransferNote {
        path: path.display().to_string(),
        reason: reason.into(),
    });
}

/// Copy one host file or folder onto `dst_dir`. `folder_depth` is how many folders
/// already sit between the volume root and `dst_dir` (0 at root).
pub fn import_host_path(
    dst: &mut Volume,
    dst_dir: DirId,
    src: &Path,
    folder_depth: u8,
    max_folder_depth: u8,
) -> Result<TransferReport, VolumeError> {
    let mut report = TransferReport {
        copied: 0,
        notes: Vec::new(),
    };
    let mut seen = HashSet::new();
    import_host_inner(
        dst,
        dst_dir,
        src,
        folder_depth,
        max_folder_depth,
        &mut report,
        &mut seen,
    )?;
    Ok(report)
}

fn import_host_inner(
    dst: &mut Volume,
    dst_dir: DirId,
    src: &Path,
    folder_depth: u8,
    max_folder_depth: u8,
    report: &mut TransferReport,
    seen: &mut HashSet<std::path::PathBuf>,
) -> Result<(), VolumeError> {
    let canon = src.canonicalize().unwrap_or_else(|_| src.to_path_buf());
    if !seen.insert(canon) {
        note(report, src, "already visited");
        return Ok(());
    }
    let meta = match fs::metadata(src) {
        Ok(m) => m,
        Err(e) => {
            note(report, src, e.to_string());
            return Ok(());
        }
    };
    if meta.is_dir() {
        if folder_depth >= max_folder_depth {
            note(
                report,
                src,
                format!("depth: folder would pass the limit of {max_folder_depth}"),
            );
            return Ok(());
        }
        let listing = dst.read_dir(dst_dir)?;
        if listing.used >= DIR_MAX_ENTRIES {
            note(report, src, "directory is full (38 entries)");
            return Ok(());
        }
        let mut taken = taken_names(dst, dst_dir)?;
        let desired = src
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("FOLDER");
        let Some(name) = unique_catalog_name(&mut taken, desired) else {
            note(report, src, "could not make a 12-character name");
            return Ok(());
        };
        let child = dst.create_dir(dst_dir, &EnsoniqName::new(&name))?;
        report.copied += 1;
        let mut kids: Vec<_> = fs::read_dir(src)?.filter_map(|e| e.ok()).collect();
        kids.sort_by_key(|e| e.file_name());
        for kid in kids {
            let path = kid.path();
            let is_dir = kid.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let is_efe = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("efe") || e.eq_ignore_ascii_case("efa"));
            if is_dir || is_efe {
                import_host_inner(
                    dst,
                    child,
                    &path,
                    folder_depth + 1,
                    max_folder_depth,
                    report,
                    seen,
                )?;
            }
        }
        return Ok(());
    }

    let ext_ok = src
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("efe") || e.eq_ignore_ascii_case("efa"));
    if !ext_ok {
        note(report, src, "not an .efe or .efa file");
        return Ok(());
    }
    let listing = dst.read_dir(dst_dir)?;
    if listing.used >= DIR_MAX_ENTRIES {
        note(report, src, "directory is full (38 entries)");
        return Ok(());
    }
    let mut header = [0u8; 64];
    if let Ok(bytes) = fs::read(src) {
        let n = bytes.len().min(header.len());
        header[..n].copy_from_slice(&bytes[..n]);
    }
    let filename = src.file_name().and_then(|s| s.to_str()).unwrap_or("FILE");
    let mut taken = taken_names(dst, dst_dir)?;
    let Some(name) = unique_catalog_name(&mut taken, &catalog_name(&header, filename)) else {
        note(report, src, "could not make a 12-character name");
        return Ok(());
    };
    dst.put_efe(dst_dir, &EnsoniqName::new(&name), src)?;
    report.copied += 1;
    Ok(())
}

/// Copy the selected entries. Directories are copied with their contents.
pub struct FolderDepth {
    pub current: u8,
    pub max: u8,
}

pub fn copy_disk_entries(
    src: &Volume,
    src_dir: DirId,
    indexes: &[u8],
    dst: &mut Volume,
    dst_dir: DirId,
    src_chain: &[u8],
    dst_chain: &[u8],
    depth: FolderDepth,
    opts: CopyOpts,
) -> Result<TransferReport, CopyError> {
    let mut report = TransferReport {
        copied: 0,
        notes: Vec::new(),
    };
    let source_label = src.identity()?.volume_label;
    let mut ctx = DiskCopy {
        src,
        dst,
        max_folder_depth: depth.max,
        opts: &opts,
        report: &mut report,
        replacements: Vec::new(),
        banks: Vec::new(),
    };
    let mut chosen = Vec::new();
    for index in indexes {
        chosen.push(ctx.src.entry_at(src_dir, *index)?);
    }
    for entry in slot_keeping_first(chosen, dst_dir) {
        copy_disk_entry(
            &mut ctx,
            src_dir,
            &entry,
            dst_dir,
            src_chain,
            dst_chain,
            depth.current,
        )?;
    }
    if !ctx.banks.is_empty() {
        super::bank_path::rewrite_copied_banks(
            ctx.dst,
            &ctx.banks,
            &ctx.replacements,
            &source_label,
        )?;
    }
    Ok(report)
}

struct DiskCopy<'a> {
    src: &'a Volume,
    dst: &'a mut Volume,
    max_folder_depth: u8,
    opts: &'a CopyOpts,
    report: &'a mut TransferReport,
    replacements: Vec<(Vec<u8>, Vec<u8>)>,
    banks: Vec<(DirId, u8)>,
}

fn copy_disk_entry(
    ctx: &mut DiskCopy<'_>,
    src_dir: DirId,
    entry: &DirEntry,
    dst_dir: DirId,
    src_chain: &[u8],
    dst_chain: &[u8],
    folder_depth: u8,
) -> Result<(), CopyError> {
    if entry.file_type == FileType::Directory {
        if folder_depth >= ctx.max_folder_depth {
            ctx.report.notes.push(TransferNote {
                path: entry.name.as_str().to_string(),
                reason: format!("depth: folder would pass the limit of {}", ctx.max_folder_depth),
            });
            return Ok(());
        }
        let listing = ctx.dst.read_dir(dst_dir)?;
        if listing.used >= DIR_MAX_ENTRIES {
            ctx.report.notes.push(TransferNote {
                path: entry.name.as_str().to_string(),
                reason: "directory is full (38 entries)".into(),
            });
            return Ok(());
        }
        let mut taken = taken_names(ctx.dst, dst_dir)?;
        let Some(name) = unique_catalog_name(&mut taken, entry.name.as_str()) else {
            ctx.report.notes.push(TransferNote {
                path: entry.name.as_str().to_string(),
                reason: "could not make a 12-character name".into(),
            });
            return Ok(());
        };
        let child = ctx
            .dst
            .create_dir_at(dst_dir, &EnsoniqName::new(&name), Some(entry.index))?;
        let slot = ctx
            .dst
            .read_dir(dst_dir)?
            .entries
            .iter()
            .find(|placed| placed.name.as_str() == name)
            .map(|placed| placed.index)
            .expect("created folder");
        let mut src_path = src_chain.to_vec();
        src_path.push(entry.index);
        let mut dst_path = dst_chain.to_vec();
        dst_path.push(slot);
        ctx.replacements.push((src_path.clone(), dst_path.clone()));
        ctx.report.copied += 1;
        let src_child = DirId(entry.first_block);
        let kids = ctx.src.read_dir(src_child)?;
        let kids: Vec<DirEntry> = kids
            .entries
            .into_iter()
            .filter(|kid| kid.file_type != FileType::ParentLink)
            .collect();
        for kid in slot_keeping_first(kids, child) {
            copy_disk_entry(ctx, src_child, &kid, child, &src_path, &dst_path, folder_depth + 1)?;
        }
        return Ok(());
    }

    if matches!(entry.file_type, FileType::Empty | FileType::ParentLink) {
        return Ok(());
    }
    // The OS sits in slot 0 of a disk's root. A folder's slot 0 is its parent link, and
    // the ASR only boots an OS from a root, so it stays behind when a disk goes into a folder.
    if src_dir == DirId::ROOT
        && entry.index == 0
        && entry.file_type.is_operating_system()
        && dst_dir != DirId::ROOT
    {
        ctx.report.notes.push(TransferNote {
            path: entry.name.as_str().to_string(),
            reason: "operating system: it stays on the root of a disk, not in a folder".into(),
        });
        return Ok(());
    }
    let listing = ctx.dst.read_dir(dst_dir)?;
    if listing.used >= DIR_MAX_ENTRIES {
        ctx.report.notes.push(TransferNote {
            path: entry.name.as_str().to_string(),
            reason: "directory is full (38 entries)".into(),
        });
        return Ok(());
    }
    let mut taken = taken_names(ctx.dst, dst_dir)?;
    let Some(name) = unique_catalog_name(&mut taken, entry.name.as_str()) else {
        ctx.report.notes.push(TransferNote {
            path: entry.name.as_str().to_string(),
            reason: "could not make a 12-character name".into(),
        });
        return Ok(());
    };
    let slot = super::copy::copy_entry_at(
        ctx.src,
        src_dir,
        entry.index,
        ctx.dst,
        dst_dir,
        &EnsoniqName::new(&name),
        ctx.opts.clone(),
        Some(entry.index),
    )?;
    let mut src_path = src_chain.to_vec();
    src_path.push(entry.index);
    let mut dst_path = dst_chain.to_vec();
    dst_path.push(slot);
    ctx.replacements.push((src_path, dst_path));
    if super::bank_path::is_bank_file(entry.file_type) {
        ctx.banks.push((dst_dir, slot));
    }
    ctx.report.copied += 1;
    Ok(())
}

/// Entries that can keep their slot in `dst_dir` go first, in slot order, so one that cannot
/// (slot 0 of a folder is its parent link) never takes a slot another entry wants.
fn slot_keeping_first(mut entries: Vec<DirEntry>, dst_dir: DirId) -> Vec<DirEntry> {
    entries.sort_by_key(|e| (dst_dir != DirId::ROOT && e.index == 0, e.index));
    entries
}

/// Move entries into `dst`. A folder's parent link is updated. Banks that pointed at a
/// moved file follow it, and their disk name becomes this volume's name.
pub fn move_disk_entries(
    vol: &mut Volume,
    src: DirId,
    src_chain: &[u8],
    indexes: &[u8],
    dst: DirId,
    dst_chain: &[u8],
) -> Result<usize, VolumeError> {
    vol.ensure_writable()?;
    if src == dst {
        return Ok(0);
    }
    let mut replacements = Vec::new();
    let mut moved = 0usize;
    for index in indexes {
        let entry = match vol.entry_at(src, *index) {
            Ok(entry) => entry,
            Err(VolumeError::EmptySlot(_)) => continue,
            Err(err) => return Err(err),
        };
        if matches!(entry.file_type, FileType::Empty | FileType::ParentLink) {
            continue;
        }
        if entry.file_type == FileType::Directory && DirId(entry.first_block) == dst {
            continue;
        }
        let old_path = {
            let mut path = src_chain.to_vec();
            path.push(*index);
            path
        };
        if dst_chain.starts_with(&old_path) {
            return Err(VolumeError::DuplicateName(entry.name));
        }
        let dest_listing = vol.read_dir(dst)?;
        if dest_listing.entries.iter().any(|e| e.name.as_str() == entry.name.as_str()) {
            return Err(VolumeError::DuplicateName(entry.name));
        }
        if dest_listing.used >= DIR_MAX_ENTRIES {
            return Err(VolumeError::DirectoryFull);
        }
        let slot = vol.find_empty_slot(dst, dst != DirId::ROOT)?;
        let placed = DirEntry {
            index: slot,
            ..entry
        };
        vol.write_dir_entry(dst, slot, &placed)?;
        if entry.file_type == FileType::Directory {
            let parent = DirEntry {
                name: EnsoniqName::new(".."),
                file_type: FileType::ParentLink,
                index: 0,
                size_blocks: 0,
                contiguous_blocks: 2,
                first_block: dst.0,
                is_presentation_slot: false,
            };
            vol.write_dir_entry(DirId(entry.first_block), 0, &parent)?;
        }
        vol.clear_dir_slot(src, *index)?;
        let mut new_path = dst_chain.to_vec();
        new_path.push(slot);
        replacements.push((old_path, new_path));
        moved += 1;
    }
    rewrite_bank_slot_paths(vol, &replacements).map_err(|e| VolumeError::Io(std::io::Error::other(e.to_string())))?;
    Ok(moved)
}

/// Remove the selected entries. A folder is removed with everything inside it.
pub fn remove_disk_entries(vol: &mut Volume, dir: DirId, indexes: &[u8]) -> Result<(), VolumeError> {
    for index in indexes {
        remove_one(vol, dir, *index)?;
    }
    Ok(())
}

fn remove_one(vol: &mut Volume, dir: DirId, index: u8) -> Result<(), VolumeError> {
    let entry = vol.entry_at(dir, index)?;
    if matches!(entry.file_type, FileType::Empty | FileType::ParentLink) {
        return Ok(());
    }
    if entry.file_type == FileType::Directory {
        let child = DirId(entry.first_block);
        let nested: Vec<u8> = vol
            .read_dir(child)?
            .entries
            .iter()
            .map(|e| e.index)
            .collect();
        for nested_index in nested {
            remove_one(vol, child, nested_index)?;
        }
    }
    if entry.size_blocks > 0 {
        vol.free_block_run(entry.first_block, entry.size_blocks)?;
    }
    vol.clear_dir_slot(dir, index)
}

/// Move a root file into slot 5 and point banks on this disk at the new slots.
pub fn place_root_slot5(vol: &mut Volume, index: u8) -> Result<(), VolumeError> {
    if index == ROOT_PRESENTATION_SLOT {
        return Ok(());
    }
    let five_occupied = vol.entry_at(DirId::ROOT, ROOT_PRESENTATION_SLOT).is_ok();
    vol.set_root_slot5(DirId::ROOT, index)?;
    let mut replacements = vec![(vec![index], vec![ROOT_PRESENTATION_SLOT])];
    if five_occupied {
        replacements.push((vec![ROOT_PRESENTATION_SLOT], vec![index]));
    }
    rewrite_bank_slot_paths(vol, &replacements)
        .map_err(|e| VolumeError::Io(std::io::Error::other(e.to_string())))?;
    Ok(())
}

/// Rewrite the directory so files are in name order. Root slot 5 stays in slot 5.
/// `chain` is the slot path from the volume root to `dir`. Banks on this disk follow the new slots.
pub fn sort_directory_by_name(vol: &mut Volume, dir: DirId, chain: &[u8]) -> Result<(), VolumeError> {
    let listing = vol.read_dir(dir)?;
    let pinned = listing
        .entries
        .iter()
        .find(|e| dir == DirId::ROOT && e.index == ROOT_PRESENTATION_SLOT)
        .cloned();
    let mut movable: Vec<DirEntry> = listing
        .entries
        .into_iter()
        .filter(|e| pinned.as_ref().map(|p| p.index) != Some(e.index))
        .collect();
    movable.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    for entry in &movable {
        vol.write_dir_entry_raw(dir, entry.index, &[0u8; DIR_ENTRY_LEN])?;
    }
    let start = if dir == DirId::ROOT { 0u8 } else { 1 };
    let mut slots = Vec::new();
    for slot in start..39 {
        if pinned.as_ref().is_some_and(|p| p.index == slot) {
            continue;
        }
        slots.push(slot);
    }
    let mut replacements = Vec::new();
    for (mut entry, slot) in movable.into_iter().zip(slots) {
        if entry.index != slot {
            let mut old_path = chain.to_vec();
            old_path.push(entry.index);
            let mut new_path = chain.to_vec();
            new_path.push(slot);
            replacements.push((old_path, new_path));
        }
        entry.index = slot;
        vol.write_dir_entry(dir, slot, &entry)?;
    }
    rewrite_bank_slot_paths(vol, &replacements)
        .map_err(|e| VolumeError::Io(std::io::Error::other(e.to_string())))?;
    Ok(())
}

/// Move `from_index` to the place of `before_index` in this directory.
/// The OS in root slot 0 stays put. Banks are not rewritten; the returned
/// slot paths are what [`apply_slot_replacements`] later writes.
pub fn reorder_entry(
    vol: &mut Volume,
    dir: DirId,
    chain: &[u8],
    from_index: u8,
    before_index: u8,
) -> Result<Vec<(Vec<u8>, Vec<u8>)>, VolumeError> {
    if from_index == before_index {
        return Ok(Vec::new());
    }
    let listing = vol.read_dir(dir)?;
    let Some(from) = listing.entries.iter().find(|e| e.index == from_index) else {
        return Err(VolumeError::EmptySlot(from_index));
    };
    if is_fixed_os(dir, from) {
        return Ok(Vec::new());
    }
    if listing
        .entries
        .iter()
        .any(|e| e.index == before_index && is_fixed_os(dir, e))
    {
        return Ok(Vec::new());
    }
    let mut movable: Vec<DirEntry> = listing
        .entries
        .into_iter()
        .filter(|e| !is_fixed_os(dir, e))
        .collect();
    let slots: Vec<u8> = movable.iter().map(|e| e.index).collect();
    let Some(from_pos) = movable.iter().position(|e| e.index == from_index) else {
        return Ok(Vec::new());
    };
    let item = movable.remove(from_pos);
    let insert_at = movable
        .iter()
        .position(|e| e.index == before_index)
        .unwrap_or(movable.len());
    movable.insert(insert_at, item);
    for slot in &slots {
        vol.write_dir_entry_raw(dir, *slot, &[0u8; DIR_ENTRY_LEN])?;
    }
    let mut replacements = Vec::new();
    for (mut entry, slot) in movable.into_iter().zip(slots) {
        if entry.index != slot {
            let mut old_path = chain.to_vec();
            old_path.push(entry.index);
            let mut new_path = chain.to_vec();
            new_path.push(slot);
            replacements.push((old_path, new_path));
        }
        entry.index = slot;
        vol.write_dir_entry(dir, slot, &entry)?;
    }
    Ok(replacements)
}

/// Write bank tracks on this disk to the slot paths gathered while reordering.
pub fn apply_slot_replacements(
    vol: &mut Volume,
    replacements: &[(Vec<u8>, Vec<u8>)],
) -> Result<usize, VolumeError> {
    rewrite_bank_slot_paths(vol, replacements)
        .map_err(|e| VolumeError::Io(std::io::Error::other(e.to_string())))
}

fn is_fixed_os(dir: DirId, entry: &DirEntry) -> bool {
    dir == DirId::ROOT && entry.index == 0 && entry.file_type.is_operating_system()
}
