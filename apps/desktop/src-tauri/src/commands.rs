//! Tauri command surface — mirrors `ensiq` CLI JSON shapes.

use ensiq_core::{
    build_cross_volume_path_remap, copy_disk_entries, copy_entry, create_zulu_card_at, create_zulu_hd_image,
    export_zulu_card, format_asr_image, import_host_path, inspect_bank_paths, install_os_on_root,
    apply_slot_replacements, move_disk_entries,     place_asr_image_on_card, place_root_slot5, repair_directory,
    inspect_layout, repair_layout,
    remove_disk_entries, reorder_entry, reset_banks_with_roots, unmatched_bank_labels, retarget_bank_labels,
    retarget_banks_from_label, audit_zulu_images,
    sort_directory_by_name,
    open_ensoniq_source, Advisory, CapacityClass, CopyOpts, DirEntry, DirId, EnsoniqName, FileType,
    FolderDepth,
    ASR_MAX_FOLDER_DEPTH,
    Force, MediaKind, OpenSource, PresentationRole, SourceWritePolicy, Volume, ZuluCard,
    ZuluCreateOptions, DEFAULT_FORMAT_SIZE_BYTES, LayoutWatch, SourceGuard,
};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The image the user copies from. Every write command opens its target through this.
static GUARD: SourceGuard = SourceGuard::new();

#[tauri::command]
pub fn vol_set_source(image: Option<String>) {
    GUARD.set(image.as_deref().map(Path::new));
}

macro_rules! cmd {
    ($expr:expr) => {
        $expr.map_err(|e| e.to_string())
    };
}

#[derive(Serialize)]
pub struct ZuluImageRow {
    pub id: u8,
    pub kind: String,
    pub path: String,
    pub label_hint: Option<String>,
    pub device_id: Option<u8>,
    pub volume_label: Option<String>,
    pub expected_device: u8,
    pub notes: Vec<String>,
}

#[tauri::command]
pub fn zulu_list(card_dir: String) -> Result<Vec<ZuluImageRow>, String> {
    let card = cmd!(ZuluCard::open(Path::new(&card_dir)))?;
    let notes = audit_zulu_images(card.images());
    Ok(card
        .images()
        .iter()
        .map(|img| {
            let note = notes.iter().find(|n| n.path == img.path.display().to_string());
            ZuluImageRow {
                id: img.id,
                kind: media_kind_str(img.kind).to_string(),
                path: img.path.display().to_string(),
                label_hint: img.label_hint.clone(),
                device_id: note.and_then(|n| n.device_id),
                volume_label: note.and_then(|n| n.label7.clone()),
                expected_device: img.id.saturating_add(1),
                notes: note.map(|n| n.messages.clone()).unwrap_or_default(),
            }
        })
        .collect())
}

#[derive(Serialize)]
pub struct CreateHdRow {
    pub path: String,
    pub capacity_class: String,
    pub contiguous: bool,
}

#[tauri::command]
pub async fn zulu_create_hd(
    card_dir: String,
    id: u8,
    size: Option<u64>,
    label: Option<String>,
    allocate_only: Option<bool>,
    seed_dirs: Option<bool>,
    force: Option<bool>,
) -> Result<CreateHdRow, String> {
    tauri::async_runtime::spawn_blocking(move || zulu_create_hd_blocking(card_dir, id, size, label, allocate_only, seed_dirs, force))
        .await
        .map_err(|err| err.to_string())?
}

fn zulu_create_hd_blocking(
    card_dir: String,
    id: u8,
    size: Option<u64>,
    label: Option<String>,
    allocate_only: Option<bool>,
    seed_dirs: Option<bool>,
    force: Option<bool>,
) -> Result<CreateHdRow, String> {
    let size = size.unwrap_or(DEFAULT_FORMAT_SIZE_BYTES);
    let label = label.unwrap_or_else(|| "LIBRARY".into());
    let opts = ZuluCreateOptions {
        format_image: !allocate_only.unwrap_or(false),
        force: Force(force.unwrap_or(false)),
        label: EnsoniqName::new(&label),
        seed_default_dirs: seed_dirs.unwrap_or(false),
    };
    let report = cmd!(create_zulu_hd_image(
        Path::new(&card_dir),
        id,
        size,
        &opts
    ))?;
    Ok(CreateHdRow {
        path: Path::new(&card_dir)
            .join(format!("HD{id}.img"))
            .display()
            .to_string(),
        capacity_class: capacity_class_str(report.capacity_class).to_string(),
        contiguous: report.contiguous,
    })
}

#[derive(Serialize)]
pub struct CreateCardRow {
    pub path: String,
    pub image: String,
    pub capacity_class: String,
    pub contiguous: bool,
}

#[tauri::command]
pub async fn zulu_create_card(
    card_dir: String,
    id: u8,
    size: Option<u64>,
    label: Option<String>,
    force: Option<bool>,
) -> Result<CreateCardRow, String> {
    tauri::async_runtime::spawn_blocking(move || zulu_create_card_blocking(card_dir, id, size, label, force))
        .await
        .map_err(|err| err.to_string())?
}

fn zulu_create_card_blocking(
    card_dir: String,
    id: u8,
    size: Option<u64>,
    label: Option<String>,
    force: Option<bool>,
) -> Result<CreateCardRow, String> {
    let size = size.unwrap_or(DEFAULT_FORMAT_SIZE_BYTES);
    let label = label.unwrap_or_else(|| "LIBRARY".into());
    let opts = ZuluCreateOptions {
        format_image: true,
        force: Force(force.unwrap_or(false)),
        label: EnsoniqName::new(&label),
        seed_default_dirs: false,
    };
    let (card, report) = create_zulu_card_at(Path::new(&card_dir), id, size, &opts)
        .map_err(|e| e.to_string())?;
    Ok(CreateCardRow {
        path: card.display().to_string(),
        image: card.join(format!("HD{id}.img")).display().to_string(),
        capacity_class: capacity_class_str(report.capacity_class).to_string(),
        contiguous: report.contiguous,
    })
}

#[derive(Serialize)]
pub struct PlaceHdRow {
    pub path: String,
    pub scsi_id: u8,
    pub device_id: u8,
    pub label: String,
    pub banks: usize,
    pub contiguous: bool,
    pub repaired: bool,
}

#[tauri::command]
pub async fn zulu_place_hd(
    card_dir: String,
    image: String,
    id: u8,
    label: Option<String>,
) -> Result<PlaceHdRow, String> {
    tauri::async_runtime::spawn_blocking(move || zulu_place_hd_blocking(card_dir, image, id, label))
        .await
        .map_err(|err| err.to_string())?
}

fn zulu_place_hd_blocking(
    card_dir: String,
    image: String,
    id: u8,
    label: Option<String>,
) -> Result<PlaceHdRow, String> {
    let card = Path::new(&card_dir);
    let source = Path::new(&image);
    if GUARD.is_source(&card.join(format!("HD{id}.img"))) {
        return Err("That image is the source and is read-only.".into());
    }
    // Placing a file already on the card renames and rewrites it in place.
    let same_folder = match (source.parent().and_then(|p| p.canonicalize().ok()), card.canonicalize().ok()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };
    if GUARD.is_source(source) && same_folder {
        return Err("The source is read-only; copy it to the card from another folder.".into());
    }
    let report = place_asr_image_on_card(
        Path::new(&card_dir),
        Path::new(&image),
        id,
        label.as_deref().unwrap_or(""),
    )
    .map_err(|e| e.to_string())?;
    Ok(PlaceHdRow {
        path: report.path.display().to_string(),
        scsi_id: report.scsi_id,
        device_id: report.device_id,
        label: report.label,
        banks: report.banks,
        contiguous: report.contiguous,
        repaired: report.repaired,
    })
}

#[tauri::command]
pub fn zulu_export(src: String, dest: String) -> Result<(), String> {
    cmd!(export_zulu_card(Path::new(&src), Path::new(&dest)))
}

#[derive(Serialize)]
pub struct EntryRow {
    pub index: u8,
    pub name: String,
    pub file_type: String,
    pub size_blocks: u32,
    pub is_presentation_slot: bool,
    pub badge: Option<String>,
}

#[derive(Serialize)]
pub struct VolLsJson {
    pub path: String,
    pub dir: String,
    pub used: u8,
    pub max: u8,
    pub presentation_badge: Option<String>,
    pub entries: Vec<EntryRow>,
}

#[tauri::command]
pub fn vol_ls(
    image: String,
    dir: Option<String>,
    dir_path: Option<Vec<String>>,
) -> Result<VolLsJson, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let dir_label_path = dir_path.clone();
    let dir_id = if let Some(ref parts) = dir_path {
        resolve_dir_path(&vol, parts)?
    } else {
        resolve_dir(&vol, dir.as_deref())?
    };
    let listing = vol
        .read_dir(dir_id)
        .map_err(|e| e.to_string())?;
    let presentation_badge = if dir_id == DirId::ROOT {
        vol.boot_meta()
            .ok()
            .map(|m| m.presentation.badge_label().to_string())
    } else {
        None
    };
    let entries: Vec<EntryRow> = listing
        .entries
        .iter()
        .map(|e| entry_row(e, presentation_badge.as_deref()))
        .collect();
    Ok(VolLsJson {
        path: image,
        dir: display_dir(dir.as_deref(), dir_label_path.as_ref()),
        used: listing.used,
        max: listing.max,
        presentation_badge,
        entries,
    })
}

#[derive(Serialize)]
pub struct CpRow {
    pub dst_index: u8,
    pub name: String,
}

#[tauri::command]
pub async fn vol_cp(
    src: String,
    dst: String,
    src_index: u8,
    src_dir: Option<String>,
    dst_dir: Option<String>,
    src_dir_path: Option<Vec<String>>,
    dst_dir_path: Option<Vec<String>>,
    name: String,
    rewrite_banks: bool,
) -> Result<CpRow, String> {
    tauri::async_runtime::spawn_blocking(move || {
        vol_cp_blocking(
            src,
            dst,
            src_index,
            src_dir,
            dst_dir,
            src_dir_path,
            dst_dir_path,
            name,
            rewrite_banks,
        )
    })
    .await
    .map_err(|err| err.to_string())?
}

fn vol_cp_blocking(
    src: String,
    dst: String,
    src_index: u8,
    src_dir: Option<String>,
    dst_dir: Option<String>,
    src_dir_path: Option<Vec<String>>,
    dst_dir_path: Option<Vec<String>>,
    name: String,
    rewrite_banks: bool,
) -> Result<CpRow, String> {
    let src_vol = cmd!(Volume::open(Path::new(&src)))?;
    let mut dst_vol = cmd!(GUARD.open_rw(Path::new(&dst)))?;
    let watch = LayoutWatch::start(&dst_vol);
    let src_id = if let Some(parts) = src_dir_path {
        resolve_dir_path(&src_vol, &parts)?
    } else {
        resolve_dir(&src_vol, src_dir.as_deref())?
    };
    let dst_id = if let Some(parts) = dst_dir_path {
        resolve_dir_path(&dst_vol, &parts)?
    } else {
        resolve_dir(&dst_vol, dst_dir.as_deref())?
    };
    let path_remap = if rewrite_banks {
        Some(cmd!(build_cross_volume_path_remap(&src_vol, &dst_vol))?)
    } else {
        None
    };
    let opts = CopyOpts {
        rewrite_banks,
        path_remap,
    };
    let new_index = copy_entry(
        &src_vol,
        src_id,
        src_index,
        &mut dst_vol,
        dst_id,
        &EnsoniqName::new(&name),
        opts,
    )
    .map_err(|e| e.to_string())?;
    cmd!(watch.finish(&dst_vol))?;
    Ok(CpRow {
        dst_index: new_index,
        name,
    })
}

#[derive(Serialize)]
pub struct FormatRow {
    pub path: String,
    pub size: u64,
    pub capacity_class: String,
    pub contiguous: bool,
}

#[tauri::command]
pub async fn vol_format(
    path: String,
    size: Option<u64>,
    label: Option<String>,
    force: Option<bool>,
) -> Result<FormatRow, String> {
    tauri::async_runtime::spawn_blocking(move || vol_format_blocking(path, size, label, force))
        .await
        .map_err(|err| err.to_string())?
}

fn vol_format_blocking(
    path: String,
    size: Option<u64>,
    label: Option<String>,
    force: Option<bool>,
) -> Result<FormatRow, String> {
    if GUARD.is_source(Path::new(&path)) {
        return Err("That image is the source and is read-only.".into());
    }
    let size = size.unwrap_or(DEFAULT_FORMAT_SIZE_BYTES);
    let label = label.unwrap_or_else(|| "VOLUME".into());
    let report = format_asr_image(
        Path::new(&path),
        size,
        &EnsoniqName::new(&label),
        Force(force.unwrap_or(false)),
    )
    .map_err(|e| e.to_string())?;
    Ok(FormatRow {
        path,
        size,
        capacity_class: capacity_class_str(report.capacity_class).to_string(),
        contiguous: report.contiguous,
    })
}

#[derive(Serialize)]
pub struct DirectoryRepairRow {
    pub parents: usize,
    pub junk_slots: usize,
}

#[derive(Serialize)]
pub struct LayoutHealthRow {
    pub readable: bool,
    pub size_missing: bool,
    pub directory_mark_missing: bool,
    pub fat_mark_missing: bool,
    pub files_inside_table: bool,
    pub broken_chains: u32,
    pub bad_parents: u32,
}

#[tauri::command]
pub fn vol_layout_health(image: String) -> Result<LayoutHealthRow, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let health = inspect_layout(&vol).map_err(|e| e.to_string())?;
    Ok(LayoutHealthRow {
        readable: health.readable,
        size_missing: health.size_missing,
        directory_mark_missing: health.directory_mark_missing,
        fat_mark_missing: health.fat_mark_missing,
        files_inside_table: health.files_inside_table,
        broken_chains: health.broken_chains,
        bad_parents: health.bad_parents,
    })
}

#[derive(Serialize)]
pub struct LayoutRepairRow {
    pub relocated: u32,
    pub parents: usize,
    pub junk_slots: usize,
    pub directories: usize,
}

#[tauri::command]
pub fn vol_repair_layout(image: String) -> Result<LayoutRepairRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let report = repair_layout(&mut vol).map_err(|e| e.to_string())?;
    Ok(LayoutRepairRow {
        relocated: report.relocated,
        parents: report.parents,
        junk_slots: report.junk_slots,
        directories: report.directories,
    })
}

#[tauri::command]
pub fn vol_repair_directory(image: String) -> Result<DirectoryRepairRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let report = repair_directory(&mut vol).map_err(|e| e.to_string())?;
    Ok(DirectoryRepairRow {
        parents: report.parents,
        junk_slots: report.junk_slots,
    })
}

#[tauri::command]
pub fn install_os(volume: String, os_source: String) -> Result<(), String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&volume)))?;
    let watch = LayoutWatch::start(&vol);
    install_os_on_root(&mut vol, Path::new(&os_source)).map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))
}

#[derive(Serialize)]
pub struct BootMetaRow {
    pub os_present: bool,
    pub disk_os_version: Option<(u8, u8)>,
    pub rom_os_version: Option<(u8, u8)>,
    pub presentation_badge: String,
    pub presentation_role: String,
    pub root_slot5: Option<EntryRow>,
    pub advisories: Vec<String>,
}

#[tauri::command]
pub fn boot_meta(image: String) -> Result<BootMetaRow, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let meta = vol.boot_meta().map_err(|e| e.to_string())?;
    Ok(boot_meta_row(&meta))
}

#[tauri::command]
pub fn set_slot5(image: String, index: u8) -> Result<BootMetaRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    place_root_slot5(&mut vol, index).map_err(|e| e.to_string())?;
    let meta = vol.boot_meta().map_err(|e| e.to_string())?;
    Ok(boot_meta_row(&meta))
}

#[derive(Serialize)]
pub struct OpenRow {
    pub path: String,
    pub kind: String,
    pub write_policy: String,
    pub used: Option<u8>,
    pub max: Option<u8>,
    pub payload: Option<u64>,
    /// Resolved backing image path for volumes (same as input for raw `.img`).
    pub volume_path: Option<String>,
}

#[tauri::command]
pub fn open_source(path: String) -> Result<OpenRow, String> {
    let path_buf = PathBuf::from(&path);
    let opened = open_ensoniq_source(&path_buf).map_err(|e| e.to_string())?;
    let row = match &opened {
        OpenSource::Volume(vol) | OpenSource::ReadOnlyVolume(vol) => {
            let listing = vol.read_dir(DirId::ROOT).map_err(|e| e.to_string())?;
            OpenRow {
                path,
                kind: "volume".into(),
                write_policy: policy_str(opened.write_policy()).into(),
                used: Some(listing.used),
                max: Some(listing.max),
                payload: None,
                volume_path: Some(vol.path().display().to_string()),
            }
        }
        OpenSource::SingleFile(sf) => OpenRow {
            path,
            kind: "single_file".into(),
            write_policy: policy_str(opened.write_policy()).into(),
            used: None,
            max: None,
            payload: Some(sf.payload_len()),
            volume_path: None,
        },
        OpenSource::Iso(iso) => OpenRow {
            path: iso.path.display().to_string(),
            kind: "iso".into(),
            write_policy: policy_str(opened.write_policy()).into(),
            used: None,
            max: None,
            payload: None,
            volume_path: None,
        },
    };
    Ok(row)
}

#[derive(Serialize)]
pub struct CapacityPreview {
    pub size_bytes: u64,
    pub capacity_class: String,
    pub message: String,
}

#[tauri::command]
pub fn capacity_preview(size_bytes: u64) -> CapacityPreview {
    let class = ensiq_core::classify_capacity(size_bytes);
    let capacity_class = capacity_class_str(class).to_string();
    let message = match class {
        CapacityClass::Recommended => "Within recommended size (≤ 2 GiB).".into(),
        CapacityClass::WarnLarge => {
            "Above 2 GiB — warn user; Zulu/ASR may be slow or impractical.".into()
        }
        CapacityClass::RefuseOrConfirm => {
            "Above 8 GiB — requires explicit force/confirm before format or create.".into()
        }
    };
    CapacityPreview {
        size_bytes,
        capacity_class,
        message,
    }
}

fn resolve_dir(vol: &Volume, name: Option<&str>) -> Result<DirId, String> {
    match name {
        None | Some("ROOT") | Some("root") | Some("") => Ok(DirId::ROOT),
        Some(n) => vol
            .open_dir(DirId::ROOT, &EnsoniqName::new(n))
            .map_err(|e| e.to_string()),
    }
}

fn resolve_dir_path(vol: &Volume, parts: &[String]) -> Result<DirId, String> {
    let mut id = DirId::ROOT;
    for part in parts {
        if part.is_empty() || part.eq_ignore_ascii_case("ROOT") {
            continue;
        }
        id = vol
            .open_dir(id, &EnsoniqName::new(part))
            .map_err(|e| e.to_string())?;
    }
    Ok(id)
}

fn display_dir(dir: Option<&str>, dir_path: Option<&Vec<String>>) -> String {
    if let Some(parts) = dir_path {
        if parts.is_empty() {
            "ROOT".into()
        } else {
            format!("ROOT/{}", parts.join("/"))
        }
    } else {
        dir.unwrap_or("ROOT").to_string()
    }
}

fn entry_row(entry: &DirEntry, presentation_badge: Option<&str>) -> EntryRow {
    let badge = if entry.is_presentation_slot {
        presentation_badge.map(|s| s.to_string())
    } else {
        None
    };
    EntryRow {
        index: entry.index,
        name: entry.name.to_string(),
        file_type: file_type_str(entry.file_type).to_string(),
        size_blocks: entry.size_blocks,
        is_presentation_slot: entry.is_presentation_slot,
        badge,
    }
}

fn boot_meta_row(meta: &ensiq_core::BootMeta) -> BootMetaRow {
    BootMetaRow {
        os_present: meta.os_present,
        disk_os_version: meta.disk_os_version,
        rom_os_version: meta.rom_os_version,
        presentation_badge: meta.presentation.badge_label().to_string(),
        presentation_role: presentation_role_str(meta.presentation.role).to_string(),
        root_slot5: meta.root_slot5.as_ref().map(|e| entry_row(e, None)),
        advisories: meta
            .advisories
            .iter()
            .map(advisory_str)
            .map(String::from)
            .collect(),
    }
}

fn media_kind_str(k: MediaKind) -> &'static str {
    match k {
        MediaKind::HardDisk => "hd",
        MediaKind::CdRom => "cd",
        MediaKind::Other => "other",
    }
}

fn capacity_class_str(c: CapacityClass) -> &'static str {
    match c {
        CapacityClass::Recommended => "recommended",
        CapacityClass::WarnLarge => "warn_large",
        CapacityClass::RefuseOrConfirm => "refuse_or_confirm",
    }
}

fn file_type_str(ft: FileType) -> &'static str {
    match ft {
        FileType::Empty => "empty",
        FileType::OperatingSystem => "os",
        FileType::Directory => "dir",
        FileType::Instrument => "instrument",
        FileType::Bank => "bank",
        FileType::Sequence => "sequence",
        FileType::Song => "song",
        FileType::SysEx => "sysex",
        FileType::ParentLink => "parent",
        FileType::Macro => "macro",
        FileType::Other(_) => ft.label(),
    }
}

fn presentation_role_str(r: PresentationRole) -> &'static str {
    match r {
        PresentationRole::Empty => "empty",
        PresentationRole::MacroAutoload => "macro_autoload",
        PresentationRole::PostLoadPrompt => "post_load_prompt",
    }
}

fn advisory_str(a: &Advisory) -> &'static str {
    match a {
        Advisory::RootSlot5NotMacro => "root_slot5_not_macro",
        Advisory::RootSlot5PresentationOccupied => "root_slot5_presentation_occupied",
        Advisory::RomMayBeTooOldForDiskOs => "rom_may_be_too_old_for_disk_os",
    }
}

#[derive(Serialize)]
pub struct HostRow {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub file_type: String,
}

fn host_type_label(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "dir".into();
    }
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return "file".into(),
    };
    let mut header = [0u8; 0x33];
    if file.read(&mut header).ok() != Some(header.len()) {
        return "file".into();
    }
    if header[0x2F] != 0x0D || header[0x31] != 0x1A {
        return "file".into();
    }
    FileType::from_u8(header[0x32]).label().into()
}

#[tauri::command]
pub fn host_ls(path: String) -> Result<Vec<HostRow>, String> {
    let mut rows = Vec::new();
    for ent in std::fs::read_dir(&path).map_err(|e| e.to_string())? {
        let ent = ent.map_err(|e| e.to_string())?;
        let file_type = ent.file_type().map_err(|e| e.to_string())?;
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let is_dir = file_type.is_dir();
        let ext = name.rsplit('.').next();
        let is_efe = ext.is_some_and(|e| e.eq_ignore_ascii_case("efe") || e.eq_ignore_ascii_case("efa"));
        let is_image = ext.is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "img" | "iso" | "hfe" | "ede" | "eda" | "gkh" | "dmg" | "cdr"
            )
        });
        if is_dir || is_efe || is_image {
            let path = ent.path();
            let kind = if is_image && !is_dir {
                "image".to_string()
            } else {
                host_type_label(&path, is_dir)
            };
            rows.push(HostRow {
                file_type: kind,
                name,
                path: path.display().to_string(),
                is_dir,
            });
        }
    }
    rows.sort_by_key(|row| row.name.to_ascii_uppercase());
    Ok(rows)
}

#[derive(Serialize)]
pub struct TransferNoteRow {
    pub path: String,
    pub reason: String,
}

#[derive(Serialize)]
pub struct TransferRow {
    pub copied: usize,
    pub notes: Vec<TransferNoteRow>,
}

fn transfer_row(report: ensiq_core::TransferReport) -> TransferRow {
    TransferRow {
        copied: report.copied,
        notes: report
            .notes
            .into_iter()
            .map(|n| TransferNoteRow {
                path: n.path,
                reason: n.reason,
            })
            .collect(),
    }
}

#[tauri::command]
pub async fn vol_import(
    volume: String,
    dir_path: Vec<String>,
    sources: Vec<String>,
    folder_depth: u8,
) -> Result<TransferRow, String> {
    tauri::async_runtime::spawn_blocking(move || {
        vol_import_blocking(volume, dir_path, sources, folder_depth)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn vol_import_blocking(
    volume: String,
    dir_path: Vec<String>,
    sources: Vec<String>,
    folder_depth: u8,
) -> Result<TransferRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&volume)))?;
    let watch = LayoutWatch::start(&vol);
    let dir = resolve_dir_path(&vol, &dir_path)?;
    let mut combined = ensiq_core::TransferReport {
        copied: 0,
        notes: Vec::new(),
    };
    for source in sources {
        let report = import_host_path(
            &mut vol,
            dir,
            Path::new(&source),
            folder_depth,
            ASR_MAX_FOLDER_DEPTH,
        )
        .map_err(|e| e.to_string())?;
        combined.copied += report.copied;
        combined.notes.extend(report.notes);
    }
    cmd!(watch.finish(&vol))?;
    Ok(transfer_row(combined))
}

#[tauri::command]
pub async fn vol_copy_many(
    src: String,
    dst: String,
    indexes: Vec<u8>,
    src_dir_path: Vec<String>,
    dst_dir_path: Vec<String>,
    folder_depth: u8,
    rewrite_banks: bool,
) -> Result<TransferRow, String> {
    tauri::async_runtime::spawn_blocking(move || {
        vol_copy_many_blocking(
            src,
            dst,
            indexes,
            src_dir_path,
            dst_dir_path,
            folder_depth,
            rewrite_banks,
        )
    })
    .await
    .map_err(|err| err.to_string())?
}

fn vol_copy_many_blocking(
    src: String,
    dst: String,
    indexes: Vec<u8>,
    src_dir_path: Vec<String>,
    dst_dir_path: Vec<String>,
    folder_depth: u8,
    rewrite_banks: bool,
) -> Result<TransferRow, String> {
    let src_vol = cmd!(Volume::open(Path::new(&src)))?;
    let mut dst_vol = cmd!(GUARD.open_rw(Path::new(&dst)))?;
    let watch = LayoutWatch::start(&dst_vol);
    let (src_id, src_chain) = resolve_chain(&src_vol, &src_dir_path)?;
    let (dst_id, dst_chain) = resolve_chain(&dst_vol, &dst_dir_path)?;
    let path_remap = if rewrite_banks {
        Some(cmd!(build_cross_volume_path_remap(&src_vol, &dst_vol))?)
    } else {
        None
    };
    let opts = CopyOpts {
        rewrite_banks,
        path_remap,
    };
    let report = copy_disk_entries(
        &src_vol,
        src_id,
        &indexes,
        &mut dst_vol,
        dst_id,
        &src_chain,
        &dst_chain,
        FolderDepth {
            current: folder_depth,
            max: ASR_MAX_FOLDER_DEPTH,
        },
        opts,
    )
    .map_err(|e| e.to_string())?;
    cmd!(watch.finish(&dst_vol))?;
    Ok(transfer_row(report))
}

#[derive(Serialize)]
pub struct BankTrackRow {
    pub label: String,
    pub device: u8,
    pub disk_name: String,
    pub slots: Vec<u8>,
    pub resolved: Option<String>,
}

#[derive(Serialize)]
pub struct BankMapRow {
    pub this_device: u8,
    pub this_disk: String,
    pub tracks: Vec<BankTrackRow>,
}

#[tauri::command]
pub fn vol_bank_map(image: String, dir_path: Vec<String>, index: u8) -> Result<BankMapRow, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let dir = resolve_dir_path(&vol, &dir_path)?;
    let view = inspect_bank_paths(&vol, dir, index).map_err(|e| e.to_string())?;
    Ok(BankMapRow {
        this_device: view.this_device,
        this_disk: view.this_disk,
        tracks: view
            .tracks
            .into_iter()
            .map(|track| BankTrackRow {
                label: track.label.to_string(),
                device: track.device,
                disk_name: track.disk_name,
                slots: track.slots,
                resolved: track.resolved,
            })
            .collect(),
    })
}

fn resolve_chain(vol: &Volume, parts: &[String]) -> Result<(DirId, Vec<u8>), String> {
    let mut id = DirId::ROOT;
    let mut chain = Vec::new();
    for part in parts {
        if part.is_empty() || part.eq_ignore_ascii_case("ROOT") {
            continue;
        }
        let listing = vol.read_dir(id).map_err(|e| e.to_string())?;
        let entry = listing
            .entries
            .iter()
            .find(|e| e.name.as_str() == part && e.file_type == FileType::Directory)
            .ok_or_else(|| format!("no folder named {part}"))?;
        chain.push(entry.index);
        id = vol
            .open_dir(id, &EnsoniqName::new(part.clone()))
            .map_err(|e| e.to_string())?;
    }
    Ok((id, chain))
}

fn folder_name(raw: &str) -> Result<EnsoniqName, String> {
    let name = raw.trim().to_ascii_uppercase();
    if name.is_empty() {
        return Err("Type a folder name (12 characters or fewer).".into());
    }
    if name.len() > 12 {
        return Err("Folder name is longer than 12 characters.".into());
    }
    if let Some(bad) = name.chars().find(|ch| {
        !ch.is_ascii_alphanumeric() && *ch != ' ' && *ch != '-' && *ch != '_'
    }) {
        return Err(format!(
            "The sampler name cannot contain '{bad}'. Use letters, digits, space, hyphen, or underscore."
        ));
    }
    Ok(EnsoniqName::new(name))
}

fn is_bank_type(file_type: FileType) -> bool {
    matches!(
        file_type,
        FileType::Bank | FileType::Other(0x17) | FileType::Other(0x1E)
    )
}

#[tauri::command]
pub fn vol_fix_bank_labels(
    image: String,
    dir_path: Vec<String>,
    indexes: Vec<u8>,
) -> Result<usize, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let dir = resolve_dir_path(&vol, &dir_path)?;
    let indexes = if indexes.is_empty() {
        vol.read_dir(dir)
            .map_err(|e| e.to_string())?
            .entries
            .iter()
            .filter(|e| is_bank_type(e.file_type))
            .map(|e| e.index)
            .collect()
    } else {
        indexes
    };
    retarget_bank_labels(&mut vol, dir, &indexes).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn vol_mkdir(image: String, dir_path: Vec<String>, name: String) -> Result<String, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let watch = LayoutWatch::start(&vol);
    let dir = resolve_dir_path(&vol, &dir_path)?;
    let name = folder_name(&name)?;
    vol.create_dir(dir, &name).map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))?;
    Ok(name.to_string())
}

#[derive(Serialize)]
pub struct MoveRow {
    pub moved: usize,
    pub folder: String,
}

#[tauri::command]
pub fn vol_move(
    image: String,
    dir_path: Vec<String>,
    indexes: Vec<u8>,
    folder: String,
) -> Result<MoveRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let watch = LayoutWatch::start(&vol);
    let (src, src_chain) = resolve_chain(&vol, &dir_path)?;
    let name = folder_name(&folder)?;
    let listing = vol.read_dir(src).map_err(|e| e.to_string())?;
    let existing = listing
        .entries
        .iter()
        .find(|e| e.name.as_str() == name.as_str());
    let (dst, dst_slot) = if let Some(entry) = existing {
        if entry.file_type != FileType::Directory {
            return Err(format!("{} is already a file in this folder.", name));
        }
        let slot = entry.index;
        let dst = vol.open_dir(src, &name).map_err(|e| e.to_string())?;
        (dst, slot)
    } else {
        vol.create_dir(src, &name).map_err(|e| e.to_string())?;
        let created = vol
            .read_dir(src)
            .map_err(|e| e.to_string())?
            .entries
            .into_iter()
            .find(|e| e.name.as_str() == name.as_str())
            .ok_or_else(|| format!("folder {name} was not created"))?;
        let dst = vol.open_dir(src, &name).map_err(|e| e.to_string())?;
        (dst, created.index)
    };
    let moving: Vec<u8> = indexes.into_iter().filter(|index| *index != dst_slot).collect();
    if moving.is_empty() {
        return Err("Select the files to move into the folder.".into());
    }
    let mut dst_chain = src_chain.clone();
    dst_chain.push(dst_slot);
    let moved = move_disk_entries(&mut vol, src, &src_chain, &moving, dst, &dst_chain)
        .map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))?;
    Ok(MoveRow {
        moved,
        folder: name.to_string(),
    })
}

#[tauri::command]
pub fn vol_remove(image: String, dir_path: Vec<String>, indexes: Vec<u8>) -> Result<(), String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let watch = LayoutWatch::start(&vol);
    let dir = resolve_dir_path(&vol, &dir_path)?;
    remove_disk_entries(&mut vol, dir, &indexes).map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))
}

#[derive(Serialize)]
pub struct VolFactsRow {
    pub label: String,
    pub device_id: u8,
    pub size_bytes: u64,
    pub free_bytes: u64,
    pub os_present: bool,
    pub disk_os_version: Option<(u8, u8)>,
    pub rom_os_version: Option<(u8, u8)>,
}

#[tauri::command]
pub fn vol_facts(image: String) -> Result<VolFactsRow, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let facts = vol.disk_facts().map_err(|e| e.to_string())?;
    let id = vol.identity().map_err(|e| e.to_string())?;
    let meta = vol.boot_meta().map_err(|e| e.to_string())?;
    Ok(VolFactsRow {
        label: disk_label7(&id.volume_label),
        device_id: id.device_id,
        size_bytes: facts.size_bytes,
        free_bytes: facts.free_blocks as u64 * 512,
        os_present: meta.os_present,
        disk_os_version: meta.disk_os_version,
        rom_os_version: meta.rom_os_version,
    })
}

#[derive(Serialize)]
pub struct SlotMoveRow {
    pub from: Vec<u8>,
    pub to: Vec<u8>,
}

#[derive(Deserialize)]
pub struct SlotMoveIn {
    pub from: Vec<u8>,
    pub to: Vec<u8>,
}

#[tauri::command]
pub fn vol_reorder(
    image: String,
    dir_path: Vec<String>,
    from_index: u8,
    before_index: u8,
) -> Result<Vec<SlotMoveRow>, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let watch = LayoutWatch::start(&vol);
    let (dir, chain) = resolve_chain(&vol, &dir_path)?;
    let moves = reorder_entry(&mut vol, dir, &chain, from_index, before_index)
        .map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))?;
    Ok(moves
        .into_iter()
        .map(|(from, to)| SlotMoveRow { from, to })
        .collect())
}

#[tauri::command]
pub fn vol_apply_slots(image: String, moves: Vec<SlotMoveIn>) -> Result<usize, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let pairs: Vec<(Vec<u8>, Vec<u8>)> = moves.into_iter().map(|m| (m.from, m.to)).collect();
    let watch = LayoutWatch::start(&vol);
    let applied = apply_slot_replacements(&mut vol, &pairs).map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))?;
    Ok(applied)
}

#[tauri::command]
pub fn vol_sort(image: String, dir_path: Vec<String>) -> Result<(), String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let (dir, chain) = resolve_chain(&vol, &dir_path)?;
    let watch = LayoutWatch::start(&vol);
    sort_directory_by_name(&mut vol, dir, &chain).map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))
}

#[derive(Serialize)]
pub struct IdentityRow {
    pub device_id: u8,
    pub label: String,
    pub banks: usize,
}

#[tauri::command]
pub fn vol_identity(image: String) -> Result<IdentityRow, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let id = vol.identity().map_err(|e| e.to_string())?;
    Ok(IdentityRow {
        device_id: id.device_id,
        label: disk_label7(&id.volume_label),
        banks: 0,
    })
}

fn disk_label7(label: &[u8; 12]) -> String {
    String::from_utf8_lossy(&label[..7])
        .trim_end_matches([' ', '\0'])
        .to_string()
}

#[tauri::command]
pub fn vol_set_identity(image: String, device_id: u8, label: String) -> Result<IdentityRow, String> {
    if device_id > 8 {
        return Err("Device byte is 0 for the floppy, or 1–8 for SCSI ids 0–7.".into());
    }
    let name = folder_name(&label)?;
    let stored: String = name.as_str().chars().take(7).collect();
    let stored_name = EnsoniqName::new(stored);
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let previous = vol.identity().map_err(|e| e.to_string())?;
    let previous_label = disk_label7(&previous.volume_label);
    vol.set_volume_identity(device_id, &stored_name)
        .map_err(|e| e.to_string())?;
    let banks = retarget_banks_from_label(&mut vol, &previous_label).map_err(|e| e.to_string())?;
    Ok(IdentityRow {
        device_id,
        label: stored_name.to_string(),
        banks,
    })
}

#[derive(Serialize)]
pub struct BankResetRow {
    pub patched: usize,
    pub skipped: usize,
    pub folder: String,
    pub other_labels: Vec<String>,
}

#[derive(Serialize)]
pub struct BankLabelRow {
    pub label: String,
    pub tracks: usize,
}

/// Disk labels that banks under `dir_path` name and that are not this disk's.
#[tauri::command]
pub fn vol_bank_labels(image: String, dir_path: Vec<String>) -> Result<Vec<BankLabelRow>, String> {
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let (dir, _) = resolve_chain(&vol, &dir_path)?;
    let labels = unmatched_bank_labels(&vol, dir).map_err(|e| e.to_string())?;
    Ok(labels
        .into_iter()
        .map(|l| BankLabelRow {
            label: l.label,
            tracks: l.tracks,
        })
        .collect())
}

/// Every folder on the disk, as name paths from the root, for choosing a replacement root.
/// Breadth-first so shallow roots stay available even when a deep branch hits the limit.
#[tauri::command]
pub fn vol_folder_paths(image: String) -> Result<Vec<Vec<String>>, String> {
    const LIMIT: usize = 600;
    let vol = cmd!(Volume::open(Path::new(&image)))?;
    let mut out = Vec::new();
    let mut queue: Vec<(DirId, Vec<String>)> = vec![(DirId::ROOT, Vec::new())];
    while let Some((dir, prefix)) = queue.first().cloned() {
        queue.remove(0);
        let listing = vol.read_dir(dir).map_err(|e| e.to_string())?;
        for entry in listing.entries {
            if entry.file_type != FileType::Directory || out.len() >= LIMIT {
                continue;
            }
            let mut path = prefix.clone();
            path.push(entry.name.as_str().to_string());
            out.push(path.clone());
            let child = vol.open_dir(dir, &entry.name).map_err(|e| e.to_string())?;
            queue.push((child, path));
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct LabelRoot {
    pub label: String,
    /// Folder names from the volume root that stand in for the disk with this label.
    pub path: Vec<String>,
}

/// `remap_root` is the folder bank paths are relative to. It may be shallower than
/// `dir_path` (or empty for the disk root). When omitted it defaults to `dir_path`.
#[tauri::command]
pub fn vol_reset_banks(
    image: String,
    dir_path: Vec<String>,
    override_labels: bool,
    label_roots: Vec<LabelRoot>,
    remap_root: Option<Vec<String>>,
) -> Result<BankResetRow, String> {
    let mut vol = cmd!(GUARD.open_rw(Path::new(&image)))?;
    let (dir, _) = resolve_chain(&vol, &dir_path)?;
    let remap_path = remap_root.unwrap_or_else(|| dir_path.clone());
    let (_, chain) = resolve_chain(&vol, &remap_path)?;
    let mut roots = std::collections::HashMap::new();
    for root in &label_roots {
        let (_, root_chain) = resolve_chain(&vol, &root.path)?;
        roots.insert(root.label.clone(), root_chain);
    }
    let watch = LayoutWatch::start(&vol);
    let report = reset_banks_with_roots(&mut vol, dir, &chain, override_labels, &roots)
        .map_err(|e| e.to_string())?;
    cmd!(watch.finish(&vol))?;
    let folder = dir_path
        .last()
        .cloned()
        .filter(|part| !part.is_empty())
        .unwrap_or_else(|| "ROOT".into());
    Ok(BankResetRow {
        patched: report.patched,
        skipped: report.skipped,
        folder,
        other_labels: report.other_labels,
    })
}

fn policy_str(p: SourceWritePolicy) -> &'static str {
    match p {
        SourceWritePolicy::WritableRaw => "writable_raw",
        SourceWritePolicy::ReadOnlySource => "read_only_source",
    }
}