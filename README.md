# Ensoniq ASR Disk Manager

Rust workspace for managing **ZuluSCSI** SD card layouts and **Ensoniq ASR** disk images on modern desktops (Intel Mac first; core builds on Linux).

## Build (Intel Mac)

Prerequisites: [Rust](https://rustup.rs/) (`cargo`), Node.js for the desktop shell.

```bash
# Library + CLI tests
cargo test --workspace

# CLI
cargo run -p ensiq-cli -- --help

# Desktop (Tauri 2 + Vite)
cd apps/desktop && npm install && npm run tauri dev
```

Run `cargo clippy -D warnings -p ensiq-core -p ensiq-cli` before shipping changes to core/CLI.

## Storage access: SD reader vs Zulu USB

- **Primary:** copy `zuluscsi.ini` and `HD*.img` (or open a standalone `.img`) from the SD card via a **direct path** (built-in reader, USB reader, or Finder mount).
- **Optional:** ZuluSCSI **USB mass-storage** exposes the same files, but USB 1.1 transfers are often too slow for multi‑gigabyte libraries; treat direct SD access as the default workflow.

## CLI examples

List a ZuluSCSI card folder:

```bash
ensiq zulu list /Volumes/ZULUSCSI
```

Create a formatted HD image on a card directory (rejects SCSI id 3):

```bash
ensiq zulu create-hd ./card --id 0 --size 2147483648
```

Browse a raw volume (used/max entries, root **#5 presentation** badge):

```bash
ensiq vol ls ./HD0.img
ensiq vol boot-meta ./HD0.img
```

Set root slot 5 presentation entry by index:

```bash
ensiq vol set-slot5 ./HD0.img --index 5
```

Cross-volume copy with bank path rewrite (device id + volume label + matched directory paths):

```bash
ensiq vol cp --src ./src.img --dst ./dst.img --src-index 3 --name MYBANK --rewrite-banks
```

Format a new raw SCSI image (default size 2 GiB):

```bash
ensiq vol format ./new.img --label MYVOL
```

JSON output: add `--json` before the subcommand.

## Capacity policy

| Size | Policy |
|------|--------|
| ≤ 2 GiB | Recommended default |
| > 2 GiB | Warn (large image) |
| > 8 GiB | Refuse unless `--force` on format/create |

Host free space is checked before truncating/writing a new image.

## Root slot #5

ASR boot metadata treats **slot 5** as the presentation entry. v1 prefers a **Bank** in that slot for the post-load prompt; **Macro** at #5 is still valid Ensoniq boot-table behavior and surfaced as advisories in `vol boot-meta`.

## Source / write format matrix

| Format | Role |
|--------|------|
| Raw `.img` / Zulu `HD*.img` | **Read/write** — primary target |
| `.EFE` / `.EFA` | Single-file read; install OS / put file |
| `.EDA` / `.EDE` | Giebler read (streaming) |
| `.GKH` | Skip header → raw read |
| `.ISO` | Browse when Ensoniq layout present |
| `.HFE` | **Read-only** HxC `HXCPICFE` floppy (list and copy off); no write-back |
| `.DMG` | **Detect + read-only** source (macOS attach helper); no write-back |

**Deferred (not in this tree):** DMG attach via `hdiutil`, OS RAM autoload on boot (`os_patch`). `HXCHFEV3` floppies are refused. Bank path rewrite follows Thoralt’s file info blocks (7-character disk name, directory indices). A real ASR-10 bank from a mounted disk image has not been checked in CI; the HD images under iCloud are still dataless.

## External oracles (not vendored)

Use these for manual acceptance only — not linked in CI:

- [dudumil ASR-10 Emulator](https://github.com/dudumil/Ensoniq-ASR-10-Emulator)
- [DAB919 Ensoniq convertors](https://archive.org/details/ensoniq-all-files-convertors)

## Crates

- `ensiq-core` — ZuluSCSI inventory, Ensoniq filesystem, adapters, copy/format ops
- `ensiq-cli` — `ensiq` command-line tool
- `apps/desktop` — Tauri dual-pane UI over the same core

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.

See [docs/LICENSING.md](docs/LICENSING.md) for credits, prior-art notes, and commercial/open-core intent. The desktop app **About** control shows the same summary.