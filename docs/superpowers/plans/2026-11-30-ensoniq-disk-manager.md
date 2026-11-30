# Ensoniq ASR Disk Manager Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship an Intel Mac app (plus CLI) that manages ZuluSCSI SD layouts and Ensoniq ASR disk images in one workspace—browse/copy with 38-slot awareness, OS-on-root, root-#5 presentation slot, capacity/ROM honesty, multi-format sources, and bank path rewrite—using direct filesystem access.

**Architecture:** Rust workspace (`ensiq-core` library + `ensiq` CLI) owns all disk/ZuluSCSI logic with streaming I/O. Source adapters unwrap HFE/DMG/Giebler/GKH/ISO into a raw Ensoniq view. Tauri 2 desktop shell provides dual-pane UI over the same core. No Mac-only APIs in the core (DMG may use a macOS helper behind a trait).

**Tech Stack:** Rust 2021, Tauri 2, TypeScript + Vite (frontend), cargo workspaces, MIT/Apache-2.0 (no GPL code pasted from EnsoniqFS/EpsLin/dudumil).

**Spec:** `docs/superpowers/specs/2026-11-30-ensoniq-disk-manager-design.md`  
**Addendum (Approved):** `docs/superpowers/specs/2026-11-30-ensoniq-disk-manager-addendum-boot-formats.md`  
**Research notes:** `docs/superpowers/specs/research/`

## Global Constraints

- Intel Mac first; core must also build on Linux (Pi/CLI path).
- Direct path / SD-reader access is primary; Zulu USB MSC is optional same provider.
- Do not create `HD3.img` by default for ASR ZuluSCSI cards.
- Stream multi-GB images; never load whole image into RAM.
- ASR OS files are user-supplied only (never redistribute).
- Learn from EnsoniqFS/EpsLin/dudumil **behavior**; do not copy GPL sources into this tree.
- HFE and DMG are **source-only**; write targets are raw SCSI `.img` and full ZuluSCSI card layouts.
- Default new HD image size ≤ **2 GB**; warn above 2 GB; refuse or strong-confirm above **8 GB**.
- Root #5: v1 prefers **Bank** as presentation slot; Macro File still supported (Ensoniq boot table). True RAM autoload on boot → later `os_patch`.
- Commit only when the user asks (per project AGENTS.md).
- External oracles (not vendored): [dudumil ASR-10 Emulator](https://github.com/dudumil/Ensoniq-ASR-10-Emulator), [DAB919 convertors](https://archive.org/details/ensoniq-all-files-convertors).

## Review Focus

- Translator-wrapped `floppy.img` must not be misread as raw Ensoniq at offset 0.
- Directory at 38 entries: copy/create must fail clearly before corrupting the volume.
- Bank path rewrite after cross-volume copy must match destination indices/device/label.
- Partial write / crash mid-copy: volume remains mountable.
- Free disk space below image size: refuse before truncating the host volume.
- Root #5 type mismatch: advisory when bank occupies Ensoniq’s macro slot — never corrupt; user’s bank-at-#5 choice wins.
- Capacity: creating >8 GB must not silently look “fine.”
- HFE/DMG open must not claim write-back to those containers.

## File map

| Path | Responsibility |
|------|----------------|
| `Cargo.toml` | Workspace root |
| `crates/ensiq-core/` | ZuluSCSI + Ensoniq FS + adapters + ops |
| `crates/ensiq-core/src/adapters/` | GKH, Giebler, HFE, ISO, DMG → raw view |
| `crates/ensiq-core/src/fs/boot_meta.rs` | OS present, disk/ROM versions, root #5 |
| `crates/ensiq-core/src/fs/capacity.rs` | Size policy helpers |
| `crates/ensiq-cli/` | Thin CLI over core |
| `apps/desktop/` | Tauri 2 + Vite UI |
| `testdata/` | Tiny synthetic fixtures + README → user library |
| `docs/superpowers/specs/…` | Design + Approved addendum |
| `docs/superpowers/specs/research/` | Spike notes / oracle checklist |

## Rest / evaluation windows

| Window | After task | Check |
|--------|------------|--------|
| **R1** | Task 3 | Done — `cargo test -p ensiq-core` |
| **R2** | Task 8 | format + copy + bank rewrite + boot meta / root #5 |
| **R3** | Task 11 | Tauri dual-pane smoke |
| **R4** | Task 12 | full workspace tests + README |

---

### Task 1: Workspace scaffold + ZuluSCSI card inventory — DONE

### Task 2: Storage provider + image kind sniff — DONE

### Task 3: Open raw Ensoniq volume + list directory — DONE

---

### Task 4: Extract file to host + navigate subdirectory

**Files:**
- Modify: `crates/ensiq-core/src/fs/volume.rs`
- Create: `crates/ensiq-core/src/fs/file.rs`, `crates/ensiq-core/tests/extract_file.rs`

**Interfaces:**
- Produces: `Volume::open_dir(&self, parent: DirId, name: &EnsoniqName) -> Result<DirId>`; `Volume::extract_efe(&self, dir: DirId, index: u8, dest: &Path) -> Result<()>` (512-byte Giebler header + contiguous/FAT-walked blocks)

- [ ] **Step 1: Failing tests** for subdir open and extract round-trip against synthetic volume

- [ ] **Step 2: Run — FAIL**

- [ ] **Step 3: Implement FAT/block walk + EFE header write**

- [ ] **Step 4: Run — PASS**; Review Focus: extract does not load entire SCSI image into RAM

- [ ] **Step 5: Commit** (if user asked)

---

### Task 5: Source format adapters (read)

**Files:**
- Create: `crates/ensiq-core/src/adapters/mod.rs`, `gkh.rs`, `giebler.rs`, `hfe.rs`, `iso.rs`, `dmg.rs`
- Modify: `image_kind.rs` (add `Gkh`, `Hfe`, `Dmg` as needed)
- Test: `crates/ensiq-core/tests/adapters_open.rs`

**Interfaces:**
- Produces: `open_ensoniq_source(path: &Path) -> Result<OpenSource>` where `OpenSource` yields a `Volume` (raw/`Read+Seek` view) or a single-file EFE/EFA handle
- GKH: skip 58-byte header → raw
- Giebler EDA/EDE: header bitmap → logical block map (streaming)
- EFE/EFA: single-file source for put/copy
- ISO: browse Ensoniq volumes / files inside when present
- HFE: decode to raw floppy view (**read-only**; no write-back)
- DMG: locate/attach payload on macOS via helper trait; Linux may error clearly (**read-only**)

- [ ] **Step 1: Failing tests** with tiny synthetic GKH header+ID, minimal Giebler header stub, HFE magic reject/parse stub

- [ ] **Step 2–4: TDD**; document fixture paths in `testdata/README.md` for real EDA/HFE/DMG when local

- [ ] **Step 5: Commit** (if user asked)

---

### Task 6: Format new ASR image + capacity policy + create dir / put file

**Files:**
- Create: `crates/ensiq-core/src/fs/format.rs`, `crates/ensiq-core/src/fs/capacity.rs`, `crates/ensiq-core/tests/format_rw.rs`
- Modify: volume write paths

**Interfaces:**
- Produces: `format_asr_image(path: &Path, size_bytes: u64, label: &EnsoniqName) -> Result<()>`; `Volume::create_dir`; `Volume::put_efe`; refuse if `used >= 38`
- `CapacityClass::{Recommended, WarnLarge, RefuseOrConfirm}` from size; default create **2 GiB**; refuse unsigned >8 GiB unless `Force` flag

- [ ] **Step 1: Failing tests**

`test_format_asr_image_lists_empty_root`  
`test_create_dir_and_put_efe_roundtrip`  
`test_put_efe_fails_when_directory_full`  
`test_format_refuses_insufficient_host_space`  
`test_capacity_warns_above_2gib_refuses_above_8gib_without_force`

- [ ] **Step 2–4: TDD cycle**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 7: Cross-volume copy + bank path rewrite

**Files:**
- Create: `crates/ensiq-core/src/ops/copy.rs`, `crates/ensiq-core/src/ops/bank_path.rs`, `crates/ensiq-core/tests/bank_path.rs`

**Interfaces:**
- Produces: `remap_bank_paths(bank: &mut [u8], map: &PathRemap) -> Result<RemapReport>`; `copy_entry(..., opts: CopyOpts { rewrite_banks: bool })`

- [ ] **Step 1: Failing tests** remap + copy-with-rewrite

- [ ] **Step 2–4: TDD**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 8: Boot metadata + OS on root + root #5 slot + Zulu create/export → **R2**

**Files:**
- Create: `crates/ensiq-core/src/fs/boot_meta.rs`, `crates/ensiq-core/src/ops/os_root.rs`, `crates/ensiq-core/src/ops/zulu_create.rs`, `crates/ensiq-core/tests/boot_meta.rs`, `crates/ensiq-core/tests/os_root.rs`
- Modify: format/create paths to optionally seed default dirs

**Interfaces:**
- `BootMeta { os_present: bool, disk_os_version: Option<(u8,u8)>, rom_os_version: Option<(u8,u8)>, root_slot5: Option<DirEntry>, advisories: Vec<Advisory> }`
- `Volume::boot_meta(&self) -> Result<BootMeta>`
- `Volume::set_root_slot5` / `swap_root_entries` / `clear_root_slot5` — easy switch of presentation slot #5
- `BootMeta.presentation` + `DirEntry.is_presentation_slot` — always identify #5 (bank post-load prompt is valuable; macro boot optional); badge labels for CLI/UI
- `install_os_on_root(vol, os_source)` — user `.EFA`/image only
- `create_zulu_hd_image(card_dir, id, size_bytes, format)` — reject id 3; apply capacity policy
- `export_zulu_card(src_dir, dest_dir)` — copy ini + images (full card layout save)

- [ ] **Step 1: Failing tests** OS present predicate on synthetic OS block; root #5 bank vs macro advisory; create rejects id 3; capacity on create

- [ ] **Step 2–4: TDD**; spike note: compare with dudumil when fixtures local

- [ ] **Step 5: Commit** (if user asked)

---

### Task 9: CLI (`ensiq`)

**Files:**
- Create: `crates/ensiq-cli/Cargo.toml`, `crates/ensiq-cli/src/main.rs`
- Modify: workspace `Cargo.toml` members

**Interfaces:**
- Commands: `ensiq zulu list|create-hd|export`, `ensiq vol ls|cp|format|install-os|boot-meta|set-slot5`, `ensiq open` (any supported source) — `--json` optional

- [ ] **Step 1: Failing CLI smoke** via `assert_cmd` / `cargo run -p ensiq-cli`

- [ ] **Step 2–4: Wire clap to core; PASS**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 10: (reserved numbering — absorbed into 8/9)

*(No separate task — kept so older notes referring to “Task 10 hardening” map to Task 12.)*

---

### Task 11: Tauri desktop shell — dual-pane MVP → **R3**

**Files:**
- Create: `apps/desktop/` Tauri 2 + Vite TS
- Commands: mirror CLI including `boot_meta`, `set_slot5`, open multi-format sources; show capacity warnings; badge root #5

- [ ] **Step 1: Scaffold + SMOKE.md checklist**

- [ ] **Step 2: Dual-pane UI + commands**

- [ ] **Step 3: Smoke on Intel Mac**

- [ ] **Step 4: Commit** (if user asked)

---

### Task 12: Hardening pass → **R4**

- [ ] **Step 1: Cover remaining Review Focus** (Translator, dir-full, bank remap, free-space, HFE/DMG no write-back, capacity, slot5 advisory)

- [ ] **Step 2: `cargo test --workspace`; `cargo clippy -D warnings` on core/cli**

- [ ] **Step 3: README** — Mac build, CLI, Zulu USB vs SD-reader, oracles (dudumil / DAB919), format matrix

- [ ] **Step 4: Commit** (if user asked)

---

## Spec coverage checklist

| Spec / addendum item | Task |
|----------------------|------|
| Unified ZuluSCSI + images | 1, 8, 11 |
| Direct path primary | 2, 11 |
| Browse/copy/dirs/38 | 3–7 |
| Source formats HFE/EFE/ISO/IMG/GKH/EFA/EDA/DMG | 5 |
| Write raw SCSI + full Zulu card | 6, 8 |
| Capacity 2 GB / 8 GB policy | 6, 8 |
| OS on root + OS-present / ROM fields | 8 |
| Root #5 bank (v1) / macro (Ensoniq) | 8 |
| Bank path rewrite | 7 |
| Dual-pane | 11 |
| CLI | 9 |
| Later true boot RAM-autoload | `os_patch` (not this plan) |
| Oracles dudumil / DAB919 | research + manual acceptance |

## Self-review notes

- Tasks 1–3 complete at plan amend time (`14c60af`).
- iCloud fixtures often dataless — prefer synthetic tests; real-oracle checks when files materialize.
- HFE decode: prefer pure Rust or thin binding; subprocess oracle OK for spike, not required in CI.
- DMG: macOS `hdiutil` behind trait; no GPL paste from dudumil.
