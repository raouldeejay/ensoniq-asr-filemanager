//! `ensiq` — thin CLI over `ensiq-core`.

use clap::{Parser, Subcommand};
use ensiq_core::{
    build_cross_volume_path_remap, copy_entry, create_zulu_hd_image, export_zulu_card,
    format_asr_image, install_os_on_root, repair_directory,
    open_ensoniq_source, Advisory, CapacityClass, CopyOpts, DirEntry, DirId, EnsoniqName, FileType,
    Force, MediaKind, OpenSource, PresentationRole, SourceWritePolicy, Volume, ZuluCard,
    ZuluCreateOptions, DEFAULT_FORMAT_SIZE_BYTES,
};
use serde::Serialize;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(name = "ensiq", version, about = "Ensoniq ASR / ZuluSCSI disk manager")]
struct Cli {
    /// Emit JSON on stdout (errors still go to stderr unless --json with structured error).
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// ZuluSCSI card operations.
    Zulu {
        #[command(subcommand)]
        command: ZuluCommands,
    },
    /// Ensoniq volume operations (raw `.img` and friends).
    Vol {
        #[command(subcommand)]
        command: VolCommands,
    },
    /// Open any supported source and summarize.
    Open {
        path: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum ZuluCommands {
    /// List HD/CD images in a card folder.
    List {
        card_dir: PathBuf,
    },
    /// Create `HD{id}.img` on a card (rejects SCSI ID 3).
    CreateHd {
        card_dir: PathBuf,
        /// SCSI ID (0–7 except 3).
        #[arg(long)]
        id: u8,
        /// Image size in bytes (default 2 GiB).
        #[arg(long, default_value_t = DEFAULT_FORMAT_SIZE_BYTES)]
        size: u64,
        #[arg(long, default_value = "LIBRARY")]
        label: String,
        /// Only allocate bytes; do not write Ensoniq bootstrap.
        #[arg(long)]
        allocate_only: bool,
        /// After format, create BANKS/MACROS/SEQUENCES on the new volume.
        #[arg(long)]
        seed_dirs: bool,
        /// Allow images above 8 GiB (capacity policy).
        #[arg(long)]
        force: bool,
    },
    /// Copy `zuluscsi.ini` and HD*/CD* files to another folder.
    Export {
        src: PathBuf,
        dest: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum VolCommands {
    /// List a directory (root by default).
    Ls {
        image: PathBuf,
        /// Subdirectory name under root (e.g. LIB).
        #[arg(long)]
        dir: Option<String>,
    },
    /// Copy a file entry to another volume.
    Cp {
        #[arg(long)]
        src: PathBuf,
        #[arg(long)]
        dst: PathBuf,
        #[arg(long)]
        src_index: u8,
        #[arg(long)]
        src_dir: Option<String>,
        #[arg(long)]
        dst_dir: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long)]
        rewrite_banks: bool,
    },
    /// Format a fresh raw Ensoniq image.
    Format {
        path: PathBuf,
        #[arg(long, default_value_t = DEFAULT_FORMAT_SIZE_BYTES)]
        size: u64,
        #[arg(long, default_value = "VOLUME")]
        label: String,
        #[arg(long)]
        force: bool,
    },
    /// Install user OS from `.efa`/`.efe` or donor image onto root.
    InstallOs {
        volume: PathBuf,
        os_source: PathBuf,
    },
    /// Point folders back at their parents and clear filler slots.
    RepairDirectory {
        image: PathBuf,
    },
    /// Show OS block, versions, and root presentation slot #5.
    BootMeta {
        image: PathBuf,
    },
    /// Move/swap a root entry into presentation slot #5.
    SetSlot5 {
        image: PathBuf,
        /// Root directory slot index to place at #5.
        index: u8,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(out) => {
            if cli.json {
                match serde_json::to_string_pretty(&out.json) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("{e}");
                        return ExitCode::from(1);
                    }
                }
            } else if let Some(text) = out.human {
                print!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if cli.json {
                let err = JsonError {
                    error: e.to_string(),
                };
                if let Ok(s) = serde_json::to_string_pretty(&err) {
                    eprintln!("{s}");
                } else {
                    eprintln!("{e}");
                }
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::from(1)
        }
    }
}

#[derive(Serialize)]
struct JsonError {
    error: String,
}

struct RunOutput {
    human: Option<String>,
    json: serde_json::Value,
}

impl RunOutput {
    fn text_and_json(text: String, json: impl Serialize) -> Self {
        let value = serde_json::to_value(json).unwrap_or(serde_json::Value::Null);
        Self {
            human: Some(text),
            json: value,
        }
    }

    fn json_only(json: impl Serialize) -> Self {
        let value = serde_json::to_value(json).unwrap_or(serde_json::Value::Null);
        Self {
            human: None,
            json: value,
        }
    }
}

fn run(cli: &Cli) -> Result<RunOutput, Box<dyn std::error::Error>> {
    match &cli.command {
        Commands::Zulu { command } => run_zulu(cli, command),
        Commands::Vol { command } => run_vol(cli, command),
        Commands::Open { path } => run_open(cli, path),
    }
}

fn run_zulu(cli: &Cli, command: &ZuluCommands) -> Result<RunOutput, Box<dyn std::error::Error>> {
    match command {
        ZuluCommands::List { card_dir } => {
            let card = ZuluCard::open(card_dir)?;
            let rows: Vec<ZuluImageRow> = card
                .images()
                .iter()
                .map(|img| ZuluImageRow {
                    id: img.id,
                    kind: media_kind_str(img.kind).to_string(),
                    path: img.path.display().to_string(),
                    label_hint: img.label_hint.clone(),
                })
                .collect();
            let mut text = String::new();
            if rows.is_empty() {
                writeln!(text, "(no HD/CD images)")?;
            } else {
                writeln!(text, "id  kind      path")?;
                for r in &rows {
                    writeln!(
                        text,
                        "{:>2}  {:8}  {}",
                        r.id,
                        r.kind,
                        r.path
                    )?;
                }
            }
            Ok(if cli.json {
                RunOutput::json_only(serde_json::json!({ "images": rows }))
            } else {
                RunOutput::text_and_json(text, serde_json::json!({ "images": rows }))
            })
        }
        ZuluCommands::CreateHd {
            card_dir,
            id,
            size,
            label,
            allocate_only,
            seed_dirs,
            force,
        } => {
            let opts = ZuluCreateOptions {
                format_image: !allocate_only,
                force: Force(*force),
                label: EnsoniqName::new(label),
                seed_default_dirs: *seed_dirs,
            };
            let report = create_zulu_hd_image(card_dir, *id, *size, &opts)?;
            let row = CreateHdRow {
                path: card_dir.join(format!("HD{id}.img")).display().to_string(),
                capacity_class: capacity_class_str(report.capacity_class).to_string(),
            };
            let text = format!(
                "created {} (capacity: {})\n",
                row.path, row.capacity_class
            );
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        ZuluCommands::Export { src, dest } => {
            export_zulu_card(src, dest)?;
            let row = ExportRow {
                src: src.display().to_string(),
                dest: dest.display().to_string(),
            };
            let text = format!("exported {} -> {}\n", row.src, row.dest);
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
    }
}

fn run_vol(cli: &Cli, command: &VolCommands) -> Result<RunOutput, Box<dyn std::error::Error>> {
    match command {
        VolCommands::Ls { image, dir } => {
            let vol = Volume::open(image)?;
            let dir_id = resolve_dir(&vol, dir.as_deref())?;
            let listing = vol.read_dir(dir_id)?;
            let presentation_badge = if dir_id == DirId::ROOT {
                vol.boot_meta().ok().map(|m| m.presentation.badge_label().to_string())
            } else {
                None
            };
            let entries: Vec<EntryRow> = listing
                .entries
                .iter()
                .map(|e| entry_row(e, presentation_badge.as_deref()))
                .collect();
            let payload = LsJson {
                path: image.display().to_string(),
                dir: dir.clone().unwrap_or_else(|| "ROOT".into()),
                used: listing.used,
                max: listing.max,
                presentation_badge: presentation_badge.clone(),
                entries,
            };
            let mut text = String::new();
            if let Some(ref badge) = presentation_badge {
                writeln!(text, "root presentation: {badge}")?;
            }
            writeln!(text, "used {}/{}", listing.used, listing.max)?;
            writeln!(text, "slot  name          type         blocks  badge")?;
            for e in &payload.entries {
                writeln!(
                    text,
                    "{:>4}  {:12}  {:11}  {:>6}  {}",
                    e.index,
                    e.name,
                    e.file_type,
                    e.size_blocks,
                    e.badge.as_deref().unwrap_or("")
                )?;
            }
            Ok(if cli.json {
                RunOutput::json_only(payload)
            } else {
                RunOutput::text_and_json(text, payload)
            })
        }
        VolCommands::Cp {
            src,
            dst,
            src_index,
            src_dir,
            dst_dir,
            name,
            rewrite_banks,
        } => {
            let src_vol = Volume::open(src)?;
            let mut dst_vol = Volume::open_rw(dst)?;
            let src_id = resolve_dir(&src_vol, src_dir.as_deref())?;
            let dst_id = resolve_dir(&dst_vol, dst_dir.as_deref())?;
            let path_remap = if *rewrite_banks {
                Some(build_cross_volume_path_remap(&src_vol, &dst_vol)?)
            } else {
                None
            };
            let opts = CopyOpts {
                rewrite_banks: *rewrite_banks,
                path_remap,
            };
            let new_index = copy_entry(
                &src_vol,
                src_id,
                *src_index,
                &mut dst_vol,
                dst_id,
                &EnsoniqName::new(name),
                opts,
            )?;
            let row = CpRow {
                dst_index: new_index,
                name: name.clone(),
            };
            let text = format!("copied to slot {new_index} as {name}\n");
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        VolCommands::Format {
            path,
            size,
            label,
            force,
        } => {
            let report = format_asr_image(path, *size, &EnsoniqName::new(label), Force(*force))?;
            let row = FormatRow {
                path: path.display().to_string(),
                size: *size,
                capacity_class: capacity_class_str(report.capacity_class).to_string(),
            };
            let text = format!(
                "formatted {} ({} bytes, {})\n",
                row.path, row.size, row.capacity_class
            );
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        VolCommands::InstallOs { volume, os_source } => {
            let mut vol = Volume::open_rw(volume)?;
            install_os_on_root(&mut vol, os_source)?;
            let row = InstallOsRow {
                volume: volume.display().to_string(),
                source: os_source.display().to_string(),
            };
            let text = format!(
                "installed OS from {} onto {}\n",
                row.source, row.volume
            );
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        VolCommands::RepairDirectory { image } => {
            let mut vol = Volume::open_rw(&image)?;
            let report = repair_directory(&mut vol)?;
            let row = RepairDirectoryRow {
                image: image.display().to_string(),
                parents: report.parents,
                junk_slots: report.junk_slots,
            };
            let text = format!(
                "repaired {} up-pointers and cleared {} filler slots on {}\n",
                row.parents, row.junk_slots, row.image
            );
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        VolCommands::BootMeta { image } => {
            let vol = Volume::open(image)?;
            let meta = vol.boot_meta()?;
            let row = boot_meta_row(&meta);
            let mut text = String::new();
            writeln!(text, "os_present: {}", row.os_present)?;
            if let Some((a, b)) = row.disk_os_version {
                writeln!(text, "disk_os_version: {a}.{b}")?;
            }
            if let Some((a, b)) = row.rom_os_version {
                writeln!(text, "rom_os_version: {a}.{b}")?;
            }
            writeln!(
                text,
                "presentation: {} ({})",
                row.presentation_badge, row.presentation_role
            )?;
            if let Some(ref e) = row.root_slot5 {
                writeln!(
                    text,
                    "root_slot5: [{}] {} ({})",
                    e.index, e.name, e.file_type
                )?;
            }
            for adv in &row.advisories {
                writeln!(text, "advisory: {adv}")?;
            }
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
        VolCommands::SetSlot5 { image, index } => {
            let mut vol = Volume::open_rw(image)?;
            vol.set_root_slot5(DirId::ROOT, *index)?;
            let meta = vol.boot_meta()?;
            let row = boot_meta_row(&meta);
            let text = format!(
                "slot #5 is now: {}\n",
                row.presentation_badge
            );
            Ok(if cli.json {
                RunOutput::json_only(row)
            } else {
                RunOutput::text_and_json(text, row)
            })
        }
    }
}

fn run_open(cli: &Cli, path: &Path) -> Result<RunOutput, Box<dyn std::error::Error>> {
    let opened = open_ensoniq_source(path)?;
    let row = match &opened {
        OpenSource::Volume(vol) | OpenSource::ReadOnlyVolume(vol) => {
            let listing = vol.read_dir(DirId::ROOT)?;
            OpenRow {
                path: path.display().to_string(),
                kind: "volume".into(),
                write_policy: policy_str(opened.write_policy()).into(),
                used: Some(listing.used),
                max: Some(listing.max),
                payload: None,
            }
        }
        OpenSource::SingleFile(sf) => OpenRow {
            path: path.display().to_string(),
            kind: "single_file".into(),
            write_policy: policy_str(opened.write_policy()).into(),
            used: None,
            max: None,
            payload: Some(sf.payload_len()),
        },
        OpenSource::Iso(iso) => OpenRow {
            path: iso.path.display().to_string(),
            kind: "iso".into(),
            write_policy: policy_str(opened.write_policy()).into(),
            used: None,
            max: None,
            payload: None,
        },
    };
    let text = format!(
        "{}: {} ({})\n",
        row.path, row.kind, row.write_policy
    );
    Ok(if cli.json {
        RunOutput::json_only(row)
    } else {
        RunOutput::text_and_json(text, row)
    })
}

fn resolve_dir(vol: &Volume, name: Option<&str>) -> Result<DirId, Box<dyn std::error::Error>> {
    match name {
        None | Some("ROOT") | Some("root") => Ok(DirId::ROOT),
        Some(n) => Ok(vol.open_dir(DirId::ROOT, &EnsoniqName::new(n))?),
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

#[derive(Serialize)]
struct ZuluImageRow {
    id: u8,
    kind: String,
    path: String,
    label_hint: Option<String>,
}

#[derive(Serialize)]
struct CreateHdRow {
    path: String,
    capacity_class: String,
}

#[derive(Serialize)]
struct ExportRow {
    src: String,
    dest: String,
}

#[derive(Serialize)]
struct EntryRow {
    index: u8,
    name: String,
    file_type: String,
    size_blocks: u32,
    is_presentation_slot: bool,
    badge: Option<String>,
}

#[derive(Serialize)]
struct LsJson {
    path: String,
    dir: String,
    used: u8,
    max: u8,
    presentation_badge: Option<String>,
    entries: Vec<EntryRow>,
}

#[derive(Serialize)]
struct CpRow {
    dst_index: u8,
    name: String,
}

#[derive(Serialize)]
struct FormatRow {
    path: String,
    size: u64,
    capacity_class: String,
}

#[derive(Serialize)]
struct RepairDirectoryRow {
    image: String,
    parents: usize,
    junk_slots: usize,
}

#[derive(Serialize)]
struct InstallOsRow {
    volume: String,
    source: String,
}

#[derive(Serialize)]
struct BootMetaRow {
    os_present: bool,
    disk_os_version: Option<(u8, u8)>,
    rom_os_version: Option<(u8, u8)>,
    presentation_badge: String,
    presentation_role: String,
    root_slot5: Option<EntryRow>,
    advisories: Vec<String>,
}

#[derive(Serialize)]
struct OpenRow {
    path: String,
    kind: String,
    write_policy: String,
    used: Option<u8>,
    max: Option<u8>,
    payload: Option<u64>,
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

fn policy_str(p: SourceWritePolicy) -> &'static str {
    match p {
        SourceWritePolicy::WritableRaw => "writable_raw",
        SourceWritePolicy::ReadOnlySource => "read_only_source",
    }
}
