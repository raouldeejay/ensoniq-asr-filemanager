//! Repair directory up-pointers and filler slots on an existing volume.

use crate::fs::{DirId, Volume, VolumeError, BLOCK_SIZE, DIR_ENTRY_LEN, DIR_MAX_ENTRIES};

/// How many directory slots [`repair_directory`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryRepair {
    pub parents: usize,
    pub junk_slots: usize,
    /// Folders whose empty slots were cleared and whose `DR` end mark was restored.
    pub directories: usize,
}

/// Point each folder back at its parent, and clear filler slots.
///
/// A filler slot has type `0x01` and no letter in its name. A real OS file,
/// whose name has a letter, stays. The file map is not rewritten.
///
/// Parent-link bytes 16–17 mean different things by link shape (volume metadata only;
/// not import source):
/// - name `..` (ASR-HD): parent directory length (`2`) — leave contiguous alone
/// - any other name (CDR/ISO): this folder's slot index in its parent
///
/// The parent-link **name** is normalized to the parent folder's catalog name, or the
/// volume's 7-character disk label when the parent is the volume root, so the link
/// shows location on both HD and CD trees.
pub fn repair_directory(vol: &mut Volume) -> Result<DirectoryRepair, VolumeError> {
    let mut report = DirectoryRepair {
        parents: 0,
        junk_slots: 0,
        directories: 0,
    };
    let root_name = root_parent_name(vol)?;
    let mut seen = Vec::new();
    walk(
        vol,
        DirId::ROOT,
        DirId::ROOT.0,
        &root_name,
        &root_name,
        None,
        &mut seen,
        &mut report,
    )?;
    Ok(report)
}

/// Seven-character volume label used as the parent-link name for root children.
fn root_parent_name(vol: &Volume) -> Result<String, VolumeError> {
    let identity = vol.identity()?;
    Ok(String::from_utf8_lossy(&identity.volume_label[..7])
        .trim_end_matches([' ', '\0'])
        .to_string())
}

fn walk(
    vol: &mut Volume,
    dir: DirId,
    parent_block: u32,
    // Catalog name written into this folder's parent link (parent folder, or disk label at root).
    parent_name: &str,
    // This folder's catalog name — passed to children as their parent-link name.
    this_name: &str,
    child_slot: Option<u8>,
    seen: &mut Vec<u32>,
    report: &mut DirectoryRepair,
) -> Result<(), VolumeError> {
    if seen.contains(&dir.0) {
        return Ok(());
    }
    seen.push(dir.0);
    let mut slots = read_slots(vol, dir)?;
    if dir != DirId::ROOT {
        let raw = slot(&slots, 0);
        if raw[1] == 0x08 {
            if let Some(fixed) =
                repair_parent_link(&raw, parent_block, parent_name, child_slot.expect("child slot"))
            {
                vol.write_dir_entry_raw(dir, 0, &fixed)?;
                write_slot(&mut slots, 0, &fixed);
                report.parents += 1;
            }
        }
    }
    for index in 0..DIR_MAX_ENTRIES as usize + 1 {
        let raw = slot(&slots, index);
        if is_filler(&raw) {
            vol.write_dir_entry_raw(dir, index as u8, &[0; DIR_ENTRY_LEN])?;
            write_slot(&mut slots, index, &[0; DIR_ENTRY_LEN]);
            report.junk_slots += 1;
            continue;
        }
        if raw[1] == 0x02 {
            let child = u32::from_be_bytes([raw[18], raw[19], raw[20], raw[21]]);
            if child != 0 {
                let child_name = name_from_raw(&raw);
                walk(
                    vol,
                    DirId(child),
                    dir.0,
                    this_name,
                    &child_name,
                    Some(index as u8),
                    seen,
                    report,
                )?;
            }
        }
    }
    if !directory_is_clean(&slots) {
        sanitize(&mut slots);
        vol.write_block_into(dir.0, &slots[..BLOCK_SIZE as usize])?;
        vol.write_block_into(dir.0 + 1, &slots[BLOCK_SIZE as usize..])?;
        report.directories += 1;
    }
    Ok(())
}

fn name_from_raw(raw: &[u8; DIR_ENTRY_LEN]) -> String {
    String::from_utf8_lossy(&raw[2..14])
        .trim_end_matches([' ', '\0'])
        .to_string()
}

fn is_dot_dot_name(raw: &[u8; DIR_ENTRY_LEN]) -> bool {
    name_from_raw(raw) == ".."
}

/// Returns a rewritten parent-link entry when something needs fixing.
fn repair_parent_link(
    raw: &[u8; DIR_ENTRY_LEN],
    parent_block: u32,
    parent_name: &str,
    child_slot: u8,
) -> Option<[u8; DIR_ENTRY_LEN]> {
    let current = u32::from_be_bytes([raw[18], raw[19], raw[20], raw[21]]);
    let contiguous = u16::from_be_bytes([raw[16], raw[17]]);
    let hd_style = is_dot_dot_name(raw);
    let want_contiguous = if hd_style {
        2u16
    } else {
        child_slot as u16
    };
    let want_name = parent_name;
    let name_ok = name_from_raw(raw) == want_name;
    let contiguous_ok = contiguous == want_contiguous;
    let block_ok = current == parent_block;
    if name_ok && contiguous_ok && block_ok {
        return None;
    }
    let mut fixed = *raw;
    write_parent_name(&mut fixed, want_name);
    fixed[16..18].copy_from_slice(&want_contiguous.to_be_bytes());
    fixed[18..22].copy_from_slice(&parent_block.to_be_bytes());
    Some(fixed)
}

fn write_parent_name(raw: &mut [u8; DIR_ENTRY_LEN], name: &str) {
    let bytes = name.as_bytes();
    let n = bytes.len().min(12);
    raw[2..2 + n].copy_from_slice(&bytes[..n]);
    for b in &mut raw[2 + n..14] {
        *b = b' ';
    }
}

/// An empty slot is all zero, nothing follows the last slot, and the directory ends in `DR`.
pub(crate) fn directory_is_clean(slots: &[u8; 1024]) -> bool {
    let slots_ok = (0..DIR_MAX_ENTRIES as usize + 1).all(|index| {
        let raw = slot(slots, index);
        if raw[1] == 0 {
            raw.iter().all(|b| *b == 0)
        } else {
            raw[0] == 0 && raw[22..].iter().all(|b| *b == 0)
        }
    });
    let end = (DIR_MAX_ENTRIES as usize + 1) * DIR_ENTRY_LEN;
    slots_ok && slots[end..1022].iter().all(|b| *b == 0) && &slots[1022..] == b"DR"
}

fn sanitize(slots: &mut [u8; 1024]) {
    for index in 0..DIR_MAX_ENTRIES as usize + 1 {
        let off = index * DIR_ENTRY_LEN;
        if slots[off + 1] == 0 {
            write_slot(slots, index, &[0; DIR_ENTRY_LEN]);
        } else {
            // Byte 0 and bytes 22-25 are zero in every entry on the reference disks.
            slots[off] = 0;
            slots[off + 22..off + DIR_ENTRY_LEN].fill(0);
        }
    }
    let end = (DIR_MAX_ENTRIES as usize + 1) * DIR_ENTRY_LEN;
    slots[end..].fill(0);
    slots[1022] = b'D';
    slots[1023] = b'R';
}

fn is_filler(raw: &[u8; DIR_ENTRY_LEN]) -> bool {
    if raw[1] != 0x01 {
        return false;
    }
    !raw[2..14].iter().any(|byte| byte.is_ascii_alphabetic())
}

fn read_slots(vol: &Volume, dir: DirId) -> Result<[u8; 1024], VolumeError> {
    let mut slots = [0u8; 1024];
    vol.read_block_into(dir.0, &mut slots[..BLOCK_SIZE as usize])?;
    vol.read_block_into(dir.0 + 1, &mut slots[BLOCK_SIZE as usize..])?;
    Ok(slots)
}

fn slot(slots: &[u8; 1024], index: usize) -> [u8; DIR_ENTRY_LEN] {
    let off = index * DIR_ENTRY_LEN;
    let mut raw = [0u8; DIR_ENTRY_LEN];
    raw.copy_from_slice(&slots[off..off + DIR_ENTRY_LEN]);
    raw
}

fn write_slot(slots: &mut [u8; 1024], index: usize, raw: &[u8; DIR_ENTRY_LEN]) {
    let off = index * DIR_ENTRY_LEN;
    slots[off..off + DIR_ENTRY_LEN].copy_from_slice(raw);
}
