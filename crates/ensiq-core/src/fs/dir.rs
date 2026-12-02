//! Directory entries and listings for Ensoniq volumes.

/// Maximum user-visible entries per directory (ASR/EPS UI numbering 1–38).
pub const DIR_MAX_ENTRIES: u8 = 38;

/// Physical slots in a two-block directory (indices 0..=38).
pub const DIR_SLOT_COUNT: usize = 39;

pub const DIR_ENTRY_LEN: usize = 26;

/// Handle to a directory on the volume.
///
/// Root uses blocks 3–4. Subdirectories use the first-block pointer from their
/// folder entry (implemented in later tasks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DirId(pub(crate) u32);

impl DirId {
    /// Root directory (device blocks 3 and 4).
    pub const ROOT: DirId = DirId(3);

    /// First directory block number on the volume.
    pub fn block_number(self) -> u32 {
        self.0
    }
}

/// 12-character Ensoniq file/directory name (space-padded on disk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsoniqName(String);

impl EnsoniqName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn from_disk_bytes(bytes: &[u8]) -> Self {
        let s = std::str::from_utf8(bytes).unwrap_or("");
        Self(s.trim_end_matches(' ').trim_end_matches('\0').to_string())
    }
}

impl std::fmt::Display for EnsoniqName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Ensoniq directory entry file type codes (EPS/ASR family).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileType {
    Empty = 0x00,
    OperatingSystem = 0x01,
    Directory = 0x02,
    Instrument = 0x03,
    Bank = 0x04,
    Sequence = 0x05,
    Song = 0x06,
    SysEx = 0x07,
    ParentLink = 0x08,
    Macro = 0x09,
    /// EPS-16+ / ASR extended types and unknown codes.
    Other(u8),
}

impl FileType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0x00 => Self::Empty,
            0x01 => Self::OperatingSystem,
            0x02 => Self::Directory,
            0x03 => Self::Instrument,
            0x04 => Self::Bank,
            0x05 => Self::Sequence,
            0x06 => Self::Song,
            0x07 => Self::SysEx,
            0x08 => Self::ParentLink,
            0x09 => Self::Macro,
            other => Self::Other(other),
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Empty => 0x00,
            Self::OperatingSystem => 0x01,
            Self::Directory => 0x02,
            Self::Instrument => 0x03,
            Self::Bank => 0x04,
            Self::Sequence => 0x05,
            Self::Song => 0x06,
            Self::SysEx => 0x07,
            Self::ParentLink => 0x08,
            Self::Macro => 0x09,
            Self::Other(v) => v,
        }
    }

    /// EPS (0x01), EPS-16+ (0x1B) and ASR-10 (0x20) operating-system files.
    pub fn is_operating_system(self) -> bool {
        matches!(self, Self::OperatingSystem | Self::Other(0x1B) | Self::Other(0x20))
    }

    /// User-facing file/folder (excludes empty slots and parent-directory links).
    pub fn is_listed(self) -> bool {
        !matches!(self, Self::Empty | Self::ParentLink)
    }

    /// Short name for listings. A directory stays `dir` so callers can navigate on that word.
    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::OperatingSystem => "os",
            Self::Directory => "dir",
            Self::Instrument => "instrument",
            Self::Bank => "bank",
            Self::Sequence => "sequence",
            Self::Song => "song",
            Self::SysEx => "sysex",
            Self::ParentLink => "parent",
            Self::Macro => "macro",
            Self::Other(0x17) => "eps-16 bank",
            Self::Other(0x18) | Self::Other(0x21) => "effect",
            Self::Other(0x1A) => "eps-16 song",
            Self::Other(0x1C) => "sequence",
            Self::Other(0x1D) => "asr song",
            Self::Other(0x1E) => "asr bank",
            Self::Other(0x20) => "os",
            Self::Other(0x22) => "macro",
            Self::Other(_) => "other",
        }
    }
}

/// Root directory index Ensoniq uses for boot macro autoload / post-load focus.
pub const ROOT_PRESENTATION_SLOT: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: EnsoniqName,
    pub file_type: FileType,
    /// Slot index within the directory (0..=38).
    pub index: u8,
    pub size_blocks: u32,
    pub contiguous_blocks: u32,
    pub first_block: u32,
    /// True when this is root slot [`ROOT_PRESENTATION_SLOT`] (post-OS LOAD focus / macro slot).
    pub is_presentation_slot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirListing {
    pub entries: Vec<DirEntry>,
    pub used: u8,
    pub max: u8,
}

/// Parse one 26-byte directory entry (big-endian multi-byte fields).
pub(crate) fn parse_dir_entry(raw: &[u8], index: u8) -> Option<DirEntry> {
    if raw.len() < DIR_ENTRY_LEN {
        return None;
    }
    // Layout (0-based): [0]=type-dep, [1]=file type, [2..14]=name,
    // [14..16]=size blocks BE, [16..18]=contiguous BE, [18..22]=first block BE.
    let file_type = FileType::from_u8(raw[1]);
    if !file_type.is_listed() {
        return None;
    }
    let name = EnsoniqName::from_disk_bytes(&raw[2..14]);
    let size_blocks = u16::from_be_bytes([raw[14], raw[15]]) as u32;
    let contiguous_blocks = u16::from_be_bytes([raw[16], raw[17]]) as u32;
    let first_block = u32::from_be_bytes([raw[18], raw[19], raw[20], raw[21]]);
    let size_blocks = if size_blocks == 0 {
        contiguous_blocks
    } else {
        size_blocks
    };
    Some(DirEntry {
        name,
        file_type,
        index,
        size_blocks,
        contiguous_blocks,
        first_block,
        // Set by [`crate::fs::volume::Volume::read_dir`] for root; default false for raw parse.
        is_presentation_slot: false,
    })
}

/// Pack one 26-byte directory entry for writing (big-endian).
pub(crate) fn serialize_dir_entry(entry: &DirEntry) -> [u8; DIR_ENTRY_LEN] {
    let mut raw = [0u8; DIR_ENTRY_LEN];
    raw[1] = entry.file_type.as_u8();
    let name_bytes = entry.name.as_str().as_bytes();
    let n = name_bytes.len().min(12);
    raw[2..2 + n].copy_from_slice(&name_bytes[..n]);
    for b in &mut raw[2 + n..14] {
        *b = b' ';
    }
    let size_blocks = entry.size_blocks.min(u16::MAX as u32) as u16;
    let contiguous = entry.contiguous_blocks.min(u16::MAX as u32) as u16;
    raw[14..16].copy_from_slice(&size_blocks.to_be_bytes());
    raw[16..18].copy_from_slice(&contiguous.to_be_bytes());
    raw[18..22].copy_from_slice(&entry.first_block.to_be_bytes());
    raw
}

pub(crate) fn parse_directory_blocks(data: &[u8]) -> DirListing {
    let mut entries = Vec::new();
    for i in 0..DIR_SLOT_COUNT {
        let off = i * DIR_ENTRY_LEN;
        if off + DIR_ENTRY_LEN > data.len() {
            break;
        }
        if let Some(entry) = parse_dir_entry(&data[off..off + DIR_ENTRY_LEN], i as u8) {
            entries.push(entry);
        }
    }
    let used = entries.len() as u8;
    DirListing {
        entries,
        used,
        max: DIR_MAX_ENTRIES,
    }
}
