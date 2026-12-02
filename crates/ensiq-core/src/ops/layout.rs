//! Detect a disk the ASR cannot read, and rebuild it on a writable target.

use super::directory::repair_directory;
use crate::fs::{
    fat_sector_count, first_file_block, read_fat_entry, DirId, Volume, VolumeError, BLOCK_SIZE,
    DIR_ENTRY_LEN, DIR_SLOT_COUNT,
};

/// What is wrong with a volume, measured against a SCSI disk the ASR can mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutHealth {
    pub readable: bool,
    pub size_missing: bool,
    pub directory_mark_missing: bool,
    pub fat_mark_missing: bool,
    pub files_inside_table: bool,
    pub broken_chains: u32,
    pub bad_parents: u32,
    /// Folders (root included) without the `DR` end mark, or with garbage in empty slots.
    pub bad_directories: u32,
    /// Files whose blocks are also claimed by another file. Writing one changes the other.
    pub overlapping_files: u32,
}

/// What a repair changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutRepair {
    pub relocated: u32,
    pub parents: usize,
    pub junk_slots: usize,
    /// Folders whose empty slots were cleared and whose end mark was restored.
    pub directories: usize,
}

#[derive(Clone)]
struct Run {
    parent_dir: u32,
    slot: u8,
    old_start: u32,
    start: u32,
    count: u32,
    is_dir: bool,
    /// Size is larger than the contiguous count, so part of it follows the FAT.
    split: bool,
}

/// Takes the layout health before a write and compares it afterwards, so a write
/// that leaves the disk less readable is reported instead of passing silently.
pub struct LayoutWatch {
    before: Option<LayoutHealth>,
}

impl LayoutWatch {
    pub fn start(vol: &Volume) -> Self {
        Self {
            before: inspect_layout(vol).ok(),
        }
    }

    pub fn finish(&self, vol: &Volume) -> Result<(), VolumeError> {
        let (Some(before), Ok(after)) = (&self.before, inspect_layout(vol)) else {
            return Ok(());
        };
        let mut why = Vec::new();
        if before.readable && !after.readable {
            why.push("the disk was readable before".to_string());
        }
        if after.broken_chains > before.broken_chains {
            why.push(format!("{} more broken chains", after.broken_chains - before.broken_chains));
        }
        if after.bad_directories > before.bad_directories {
            why.push(format!(
                "{} more damaged folders",
                after.bad_directories - before.bad_directories
            ));
        }
        if after.bad_parents > before.bad_parents {
            why.push(format!("{} more bad folder pointers", after.bad_parents - before.bad_parents));
        }
        if after.overlapping_files > before.overlapping_files {
            why.push(format!(
                "{} files now share blocks with another file",
                after.overlapping_files - before.overlapping_files
            ));
        }
        if why.is_empty() {
            Ok(())
        } else {
            Err(VolumeError::LayoutRegressed(why.join(", ")))
        }
    }
}

/// Report whether `vol` has the block count, trailers, and chains a hard disk needs.
pub fn inspect_layout(vol: &Volume) -> Result<LayoutHealth, VolumeError> {
    let total = file_blocks(vol);
    let declared = declared_blocks(vol)?;
    let first_data = first_file_block(total);
    let mut runs = Vec::new();
    let mut seen = Vec::new();
    collect(vol, DirId::ROOT.0, &mut seen, &mut runs)?;
    let bad_parents = count_bad_parents(vol, &runs)?;
    let bad_directories = count_bad_directories(vol, &runs)?;
    let overlapping_files = count_overlaps(&runs);
    let files_inside_table = runs.iter().any(|run| run.start < first_data);
    let broken_chains = count_broken_chains(vol, &runs)?;
    let size_missing = declared == 0;
    let directory_mark_missing = !has_directory_mark(vol)?;
    let fat_mark_missing = !fat_marks_present(vol, total)?;
    let readable = !size_missing
        && !directory_mark_missing
        && !fat_mark_missing
        && !files_inside_table
        && broken_chains == 0
        && bad_parents == 0
        && bad_directories == 0
        && overlapping_files == 0;
    Ok(LayoutHealth {
        readable,
        size_missing,
        directory_mark_missing,
        fat_mark_missing,
        files_inside_table,
        broken_chains,
        bad_parents,
        bad_directories,
        overlapping_files,
    })
}

/// Runs that start before the previous run (by start block) has ended.
fn count_overlaps(runs: &[Run]) -> u32 {
    let mut spans: Vec<(u32, u32)> = runs
        .iter()
        .filter(|run| run.count > 0)
        .map(|run| (run.start, run.start.saturating_add(run.count)))
        .collect();
    spans.sort_unstable();
    let mut overlaps = 0;
    let mut reach = 0u32;
    for (start, end) in spans {
        if start < reach {
            overlaps += 1;
        }
        reach = reach.max(end);
    }
    overlaps
}

/// Rebuild the header and the allocation table, move runs out of the table, and
/// point each folder at its parent. The source of a copy is never passed here.
pub fn repair_layout(vol: &mut Volume) -> Result<LayoutRepair, VolumeError> {
    vol.ensure_writable()?;
    let total = file_blocks(vol);
    let first_data = first_file_block(total);
    let mut runs = Vec::new();
    let mut seen = Vec::new();
    collect(vol, DirId::ROOT.0, &mut seen, &mut runs)?;

    if let Some(run) = runs.iter().find(|run| run.split) {
        return Err(VolumeError::SplitFile(run.slot));
    }

    let mut occupied: Vec<(u32, u32)> = runs.iter().map(|run| (run.start, run.count)).collect();
    let mut relocated = 0u32;
    for index in 0..runs.len() {
        if runs[index].start >= first_data {
            continue;
        }
        let count = runs[index].count;
        let old = runs[index].start;
        let others: Vec<(u32, u32)> = occupied
            .iter()
            .copied()
            .filter(|(start, _)| *start != old)
            .collect();
        let dest = find_gap(&others, first_data, count, total)
            .ok_or(VolumeError::OutOfSpace(count))?;
        copy_run(vol, old, dest, count)?;
        occupied.retain(|(start, _)| *start != old);
        occupied.push((dest, count));
        runs[index].start = dest;
        relocated += 1;
    }

    for run in &runs {
        let parent = final_dir(&runs, run.parent_dir);
        patch_first_block(vol, parent, run.slot, run.start)?;
    }

    let directory = repair_directory(vol)?;
    write_table(vol, total, first_data, &runs)?;
    write_header(vol, total, first_data, &runs)?;
    Ok(LayoutRepair {
        relocated,
        parents: directory.parents,
        junk_slots: directory.junk_slots,
        directories: directory.directories,
    })
}

fn file_blocks(vol: &Volume) -> u32 {
    (vol.image_len() / BLOCK_SIZE) as u32
}

fn declared_blocks(vol: &Volume) -> Result<u32, VolumeError> {
    let mut block = [0u8; BLOCK_SIZE as usize];
    vol.read_block_into(1, &mut block)?;
    Ok(u32::from_be_bytes([block[14], block[15], block[16], block[17]]))
}

fn has_directory_mark(vol: &Volume) -> Result<bool, VolumeError> {
    let mut block = [0u8; BLOCK_SIZE as usize];
    vol.read_block_into(4, &mut block)?;
    Ok(&block[510..512] == b"DR")
}

fn fat_marks_present(vol: &Volume, total: u32) -> Result<bool, VolumeError> {
    let fat_blocks = fat_sector_count(total.max(1));
    for index in [0, fat_blocks.saturating_sub(1)] {
        let mut block = [0u8; BLOCK_SIZE as usize];
        vol.read_block_into(5 + index, &mut block)?;
        if &block[510..512] != b"FB" {
            return Ok(false);
        }
    }
    Ok(read_fat_entry(vol, 0)? == 1)
}

fn count_broken_chains(vol: &Volume, runs: &[Run]) -> Result<u32, VolumeError> {
    let mut broken = 0u32;
    for run in runs {
        if run.count == 0 || run.split {
            continue;
        }
        let probes = [0, run.count / 2, run.count - 1];
        let mut bad = false;
        for offset in probes {
            let block = run.start + offset;
            let expect = if offset + 1 == run.count { 1 } else { block + 1 };
            if read_fat_entry(vol, block)? != expect {
                bad = true;
                break;
            }
        }
        if bad {
            broken += 1;
        }
    }
    Ok(broken)
}

fn count_bad_parents(vol: &Volume, runs: &[Run]) -> Result<u32, VolumeError> {
    let mut bad = 0u32;
    for run in runs.iter().filter(|run| run.is_dir) {
        let slots = read_slots(vol, run.start)?;
        let raw = slot(&slots, 0);
        if raw[1] == 0x08 {
            let pointed = u32::from_be_bytes([raw[18], raw[19], raw[20], raw[21]]);
            if pointed != run.parent_dir {
                bad += 1;
            }
        }
    }
    Ok(bad)
}

fn count_bad_directories(vol: &Volume, runs: &[Run]) -> Result<u32, VolumeError> {
    let mut bad = 0u32;
    let mut starts = vec![DirId::ROOT.0];
    starts.extend(runs.iter().filter(|run| run.is_dir).map(|run| run.start));
    for start in starts {
        if !super::directory::directory_is_clean(&read_slots(vol, start)?) {
            bad += 1;
        }
    }
    Ok(bad)
}

fn collect(
    vol: &Volume,
    dir_block: u32,
    seen: &mut Vec<u32>,
    runs: &mut Vec<Run>,
) -> Result<(), VolumeError> {
    if seen.contains(&dir_block) {
        return Ok(());
    }
    seen.push(dir_block);
    let slots = read_slots(vol, dir_block)?;
    for index in 0..DIR_SLOT_COUNT {
        let raw = slot(&slots, index);
        let kind = raw[1];
        if kind == 0 || kind == 0x08 {
            continue;
        }
        let size = u16::from_be_bytes([raw[14], raw[15]]) as u32;
        let contig = u16::from_be_bytes([raw[16], raw[17]]) as u32;
        let start = u32::from_be_bytes([raw[18], raw[19], raw[20], raw[21]]);
        let count = if kind == 0x02 {
            if contig == 0 { 2 } else { contig }
        } else {
            size.max(contig)
        };
        if start == 0 || count == 0 {
            continue;
        }
        runs.push(Run {
            parent_dir: dir_block,
            slot: index as u8,
            old_start: start,
            start,
            count,
            is_dir: kind == 0x02,
            split: kind != 0x02 && size > contig,
        });
        if kind == 0x02 {
            collect(vol, start, seen, runs)?;
        }
    }
    Ok(())
}

fn final_dir(runs: &[Run], block: u32) -> u32 {
    runs.iter()
        .find(|run| run.is_dir && run.old_start == block)
        .map(|run| run.start)
        .unwrap_or(block)
}

fn find_gap(occupied: &[(u32, u32)], from: u32, count: u32, total: u32) -> Option<u32> {
    let mut start = from;
    while start.saturating_add(count) <= total {
        if let Some((at, len)) = occupied
            .iter()
            .find(|(at, len)| start < at.saturating_add(*len) && *at < start.saturating_add(count))
        {
            start = at.saturating_add(*len);
            continue;
        }
        return Some(start);
    }
    None
}

fn copy_run(vol: &mut Volume, src: u32, dest: u32, count: u32) -> Result<(), VolumeError> {
    if src == dest || count == 0 {
        return Ok(());
    }
    let mut buf = [0u8; BLOCK_SIZE as usize];
    if dest > src {
        for offset in (0..count).rev() {
            vol.read_block_into(src + offset, &mut buf)?;
            vol.write_block_into(dest + offset, &buf)?;
        }
    } else {
        for offset in 0..count {
            vol.read_block_into(src + offset, &mut buf)?;
            vol.write_block_into(dest + offset, &buf)?;
        }
    }
    Ok(())
}

fn patch_first_block(vol: &mut Volume, dir: u32, index: u8, block: u32) -> Result<(), VolumeError> {
    let slots = read_slots(vol, dir)?;
    let mut raw = slot(&slots, index as usize);
    raw[18..22].copy_from_slice(&block.to_be_bytes());
    vol.write_dir_entry_raw(DirId(dir), index, &raw)?;
    Ok(())
}

fn write_table(vol: &mut Volume, total: u32, first_data: u32, runs: &[Run]) -> Result<(), VolumeError> {
    let fat_blocks = fat_sector_count(total.max(1)) as usize;
    let mut fat = vec![0u8; fat_blocks * BLOCK_SIZE as usize];
    for index in 0..fat_blocks {
        let off = index * BLOCK_SIZE as usize;
        fat[off + 510] = b'F';
        fat[off + 511] = b'B';
    }
    for block in 0..first_data {
        set_fat(&mut fat, block, 1);
    }
    for run in runs {
        if run.count == 0 {
            continue;
        }
        for offset in 0..run.count - 1 {
            set_fat(&mut fat, run.start + offset, run.start + offset + 1);
        }
        set_fat(&mut fat, run.start + run.count - 1, 1);
    }
    for index in 0..fat_blocks {
        let off = index * BLOCK_SIZE as usize;
        vol.write_block_into((5 + index) as u32, &fat[off..off + BLOCK_SIZE as usize])?;
    }
    Ok(())
}

fn set_fat(fat: &mut [u8], block: u32, value: u32) {
    let off = (block as usize / 170) * BLOCK_SIZE as usize + (block as usize % 170) * 3;
    if off + 3 > fat.len() {
        return;
    }
    fat[off] = ((value >> 16) & 0xFF) as u8;
    fat[off + 1] = ((value >> 8) & 0xFF) as u8;
    fat[off + 2] = (value & 0xFF) as u8;
}

fn write_header(vol: &mut Volume, total: u32, first_data: u32, runs: &[Run]) -> Result<(), VolumeError> {
    let payload: u32 = runs.iter().map(|run| run.count).sum();
    let free = total.saturating_sub(first_data).saturating_sub(payload);

    let mut root = [0u8; BLOCK_SIZE as usize];
    vol.read_block_into(4, &mut root)?;
    root[510] = b'D';
    root[511] = b'R';
    vol.write_block_into(4, &root)?;

    let mut os = [0u8; BLOCK_SIZE as usize];
    vol.read_block_into(2, &mut os)?;
    os[0..4].copy_from_slice(&free.to_be_bytes());
    os[28] = b'O';
    os[29] = b'S';
    vol.write_block_into(2, &os)?;

    let mut id = [0u8; BLOCK_SIZE as usize];
    vol.read_block_into(1, &mut id)?;
    id[1] = 0x80;
    id[2] = 0x02;
    id[0x0a..0x0e].copy_from_slice(&512u32.to_be_bytes());
    id[0x0e..0x12].copy_from_slice(&total.to_be_bytes());
    id[0x1e] = 0xff;
    id[0x26] = b'I';
    id[0x27] = b'D';
    id[0x28..0x50].copy_from_slice(&os[..0x28]);
    vol.write_block_into(1, &id)?;
    Ok(())
}

fn read_slots(vol: &Volume, dir: u32) -> Result<[u8; 1024], VolumeError> {
    let mut slots = [0u8; 1024];
    vol.read_block_into(dir, &mut slots[..BLOCK_SIZE as usize])?;
    vol.read_block_into(dir + 1, &mut slots[BLOCK_SIZE as usize..])?;
    Ok(slots)
}

fn slot(slots: &[u8; 1024], index: usize) -> [u8; DIR_ENTRY_LEN] {
    let off = index * DIR_ENTRY_LEN;
    let mut raw = [0u8; DIR_ENTRY_LEN];
    raw.copy_from_slice(&slots[off..off + DIR_ENTRY_LEN]);
    raw
}
