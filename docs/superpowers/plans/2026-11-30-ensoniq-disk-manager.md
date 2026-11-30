# Ensoniq ASR Disk Manager Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship an Intel Mac app (plus CLI) that manages ZuluSCSI SD layouts and Ensoniq ASR disk images in one workspace—browse/copy with 38-slot awareness, OS-on-root, and bank path rewrite—using direct filesystem access.

**Architecture:** Rust workspace (`ensiq-core` library + `ensiq` CLI) owns all disk/ZuluSCSI logic with streaming I/O. Tauri 2 desktop shell provides dual-pane UI over the same core. No Mac-only APIs in the core.

**Tech Stack:** Rust 2021, Tauri 2, TypeScript + Vite (frontend), cargo workspaces, MIT/Apache-2.0 (no GPL code pasted from EnsoniqFS/EpsLin).

**Spec:** `docs/superpowers/specs/2026-11-30-ensoniq-disk-manager-design.md`

## Global Constraints

- Intel Mac first; core must also build on Linux (Pi/CLI path).
- Direct path / SD-reader access is primary; Zulu USB MSC is optional same provider.
- Do not create `HD3.img` by default for ASR ZuluSCSI cards.
- Stream multi-GB images; never load whole image into RAM.
- ASR OS files are user-supplied only (never redistribute).
- Learn from EnsoniqFS/EpsLin behavior; do not copy GPL sources into this tree.
- Commit only when the user asks (per project AGENTS.md).

## Review Focus

- Translator-wrapped `floppy.img` (text header before payload) must not be misread as raw Ensoniq at offset 0—detect and skip/locate payload or report clear error.
- Directory at 38 entries: copy/create must fail with a clear error before corrupting the volume.
- Bank path rewrite after cross-volume copy: destination load path must match new indices/device/label; wrong guess leaves “working” banks that fail on the ASR.
- Partial write / crash mid-copy: volume must remain mountable (temp + commit or documented abort leaving no half FAT).
- Free disk space below image size on create/copy: refuse with a clear message before truncating the host volume.

## File map

| Path | Responsibility |
|------|----------------|
| `Cargo.toml` | Workspace root |
| `crates/ensiq-core/` | ZuluSCSI + Ensoniq FS + ops |
| `crates/ensiq-cli/` | Thin CLI over core |
| `apps/desktop/` | Tauri 2 + Vite UI |
| `testdata/` | Tiny synthetic fixtures + README pointing at user library paths |
| `docs/superpowers/specs/…` | Approved design (already) |

---

### Task 1: Workspace scaffold + ZuluSCSI card inventory

**Files:**
- Create: `Cargo.toml`, `crates/ensiq-core/Cargo.toml`, `crates/ensiq-core/src/lib.rs`, `crates/ensiq-core/src/zulu.rs`, `crates/ensiq-core/tests/zulu_card.rs`, `.gitignore`, `README.md`, `LICENSE-MIT`, `LICENSE-APACHE`
- Test: `crates/ensiq-core/tests/zulu_card.rs`

**Interfaces:**
- Produces: `ZuluCard::open(path: &Path) -> Result<ZuluCard>`; `ZuluCard::images(&self) -> &[ZuluImage]`; `ZuluImage { id: u8, kind: MediaKind, path: PathBuf, label_hint: Option<String> }`; `MediaKind::{HardDisk, CdRom, Other}`

- [ ] **Step 1: Write the failing test** `test_zulu_card_lists_hd_images_skips_hd3_suggestion`

Assert: given a temp dir with `zuluscsi.ini` and files `HD0.img`, `HD1-LIBRARY.img`, `CD5.iso`, parse yields IDs 0,1,5 with kinds HardDisk/HardDisk/CdRom; helper `default_asr_ids()` does not include 3.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p ensiq-core --test zulu_card test_zulu_card_lists_hd_images -- --nocapture`  
Expected: FAIL (crate/module missing)

- [ ] **Step 3: Implement `ZuluCard` / `ZuluImage` in `crates/ensiq-core/src/zulu.rs`**

Parse filename prefix at fixed offsets per ZuluSCSI rules (`HD`/`CD` + ID). Treat folder with `zuluscsi.ini` OR explicit “as ZuluSCSI folder” flag the same for discovery.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p ensiq-core --test zulu_card`  
Expected: PASS

- [ ] **Step 5: Commit** (only if user asked)

```bash
git add Cargo.toml crates/ensiq-core .gitignore README.md LICENSE-MIT LICENSE-APACHE
git commit -m "feat: scaffold core and ZuluSCSI card inventory"
```

---

### Task 2: Storage provider + image kind sniff

**Files:**
- Create: `crates/ensiq-core/src/storage.rs`, `crates/ensiq-core/src/image_kind.rs`, `crates/ensiq-core/tests/image_kind.rs`
- Modify: `crates/ensiq-core/src/lib.rs`

**Interfaces:**
- Consumes: filesystem paths
- Produces: `ImageKind::{RawEnsoniq, TranslatorVirtual, GieblerEfe, GieblerEde, Iso9660OrCd, Unknown}`; `sniff_image(path: &Path) -> Result<SniffResult>`; `StorageRoot::open(path: &Path) -> Result<StorageRoot>`

- [ ] **Step 1: Write failing tests**

`test_sniff_asr353os_efa_is_giebler_efe` — fixture path or embedded first 512 bytes from `ASR353OS.EFA` header markers (`0x0D 0x0A` … `0x1A` at 0x31).  
`test_sniff_translator_floppy_img_not_raw` — header starts with `mFormatted with Translator`.  
`test_sniff_refuses_missing_path`

- [ ] **Step 2: Run tests — expect FAIL**

Run: `cargo test -p ensiq-core --test image_kind`

- [ ] **Step 3: Implement sniff + `StorageRoot`**

Read only a small prefix (≤4 KiB). Document user-library paths in `testdata/README.md` (do not commit multi‑MB binaries).

- [ ] **Step 4: Run tests — expect PASS**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 3: Open raw Ensoniq volume + list directory

**Files:**
- Create: `crates/ensiq-core/src/fs/mod.rs`, `crates/ensiq-core/src/fs/volume.rs`, `crates/ensiq-core/src/fs/dir.rs`, `crates/ensiq-core/tests/volume_list.rs`
- Add: tiny synthetic fixture under `testdata/` once format write exists (Task 5); until then use `ASR10353.EDA` / sniffed offsets or build minimal blocks in-test.

**Interfaces:**
- Produces: `Volume::open(path: &Path) -> Result<Volume>`; `Volume::read_dir(&self, dir_id: DirId) -> Result<DirListing>`; `DirEntry { name: EnsoniqName, file_type: FileType, index: u8, size_blocks: u32, … }`; `DirListing { entries: Vec<DirEntry>, used: u8, max: u8 }` with `max == 38`

- [ ] **Step 1: Write failing test** `test_list_root_reports_used_and_max_38`

- [ ] **Step 2: Run — expect FAIL**

- [ ] **Step 3: Implement block device mapping + directory parse for ASR/EPS family**

Derive layout from Docs FAQ / floppy format PDFs + behavioral checks against fixtures; random-access `Read + Seek` over the file.

- [ ] **Step 4: Run — expect PASS**; add `test_open_rejects_translator_header_without_adapter`

- [ ] **Step 5: Commit** (if user asked)

---

### Task 4: Extract file to host + navigate subdirectory

**Files:**
- Modify: `crates/ensiq-core/src/fs/volume.rs`
- Create: `crates/ensiq-core/src/fs/file.rs`, `crates/ensiq-core/tests/extract_file.rs`

**Interfaces:**
- Produces: `Volume::open_dir(&self, parent: DirId, name: &EnsoniqName) -> Result<DirId>`; `Volume::extract_efe(&self, dir: DirId, index: u8, dest: &Path) -> Result<()>` (512-byte Giebler header + contiguous/FAT-walked blocks)

- [ ] **Step 1: Failing tests** for subdir open and extract round-trip against fixture/synthetic volume

- [ ] **Step 2: Run — FAIL**

- [ ] **Step 3: Implement FAT/block walk + EFE header write**

- [ ] **Step 4: Run — PASS**; include Review Focus case: extract does not load entire SCSI image into RAM (assert read size / use streaming in implementation notes checked by reading ≤N bytes in test spy if needed)

- [ ] **Step 5: Commit** (if user asked)

---

### Task 5: Format new ASR image + create dir / put file

**Files:**
- Create: `crates/ensiq-core/src/fs/format.rs`, `crates/ensiq-core/tests/format_rw.rs`
- Modify: volume write paths

**Interfaces:**
- Produces: `format_asr_image(path: &Path, size_bytes: u64, label: &EnsoniqName) -> Result<()>`; `Volume::create_dir`; `Volume::put_efe`; refuse if `used >= 38`

- [ ] **Step 1: Failing tests**

`test_format_asr_image_lists_empty_root`  
`test_create_dir_and_put_efe_roundtrip`  
`test_put_efe_fails_when_directory_full` (38 entries)  
`test_format_refuses_insufficient_host_space` (mock or preflight check)

- [ ] **Step 2: Run — FAIL**

- [ ] **Step 3: Implement format + write ops**; preflight free space via `available_space(path)`

- [ ] **Step 4: Run — PASS**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 6: Cross-volume copy + bank path rewrite

**Files:**
- Create: `crates/ensiq-core/src/ops/copy.rs`, `crates/ensiq-core/src/ops/bank_path.rs`, `crates/ensiq-core/tests/bank_path.rs`
- Reference behavior: Thoralt bank doc + EnsoniqFS post-process *ideas* only

**Interfaces:**
- Produces: `remap_bank_paths(bank: &mut [u8], map: &PathRemap) -> Result<RemapReport>`; `copy_entry(src: &Volume, …, dst: &Volume, …, opts: CopyOpts) -> Result<()>` with `CopyOpts { rewrite_banks: bool }`

- [ ] **Step 1: Failing tests**

`test_remap_asr_bank_fib_updates_device_label_and_indices` (bytes from bank format doc / synthetic FIB)  
`test_copy_bank_rewrites_paths_when_enabled`

- [ ] **Step 2: Run — FAIL**

- [ ] **Step 3: Implement remap + copy orchestration**; preview report structure `RemapReport { entries: Vec<…> }`

- [ ] **Step 4: Run — PASS**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 7: OS on root + Zulu create-image helper

**Files:**
- Create: `crates/ensiq-core/src/ops/os_root.rs`, `crates/ensiq-core/src/ops/zulu_create.rs`, `crates/ensiq-core/tests/os_root.rs`

**Interfaces:**
- Produces: `install_os_on_root(vol: &mut Volume, os_source: &Path) -> Result<()>` where `os_source` is user `.EFA`/image; `create_zulu_hd_image(card_dir: &Path, id: u8, size_bytes: u64, format: bool) -> Result<PathBuf>` refusing id 3 by default

- [ ] **Step 1: Failing tests** for OS file type on root; `create_zulu_hd_image` rejects id 3; optional format true calls Task 5

- [ ] **Step 2–4: TDD cycle as above**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 8: CLI (`ensiq`)

**Files:**
- Create: `crates/ensiq-cli/Cargo.toml`, `crates/ensiq-cli/src/main.rs`
- Modify: workspace `Cargo.toml` members

**Interfaces:**
- Commands: `ensiq zulu list <dir>`, `ensiq vol ls <image> [path]`, `ensiq vol cp …`, `ensiq vol format …`, `ensiq zulu create-hd …`, `ensiq vol install-os …` — JSON optional via `--json`

- [ ] **Step 1: Failing CLI smoke** via `assert_cmd` / `cargo run -p ensiq-cli -- zulu list <tmpdir>`

- [ ] **Step 2–4: Wire clap to core; PASS**

- [ ] **Step 5: Commit** (if user asked)

---

### Task 9: Tauri desktop shell — dual-pane MVP

**Files:**
- Create: `apps/desktop/` Tauri 2 + Vite TS app
- Create: `apps/desktop/src-tauri/src/lib.rs` commands calling `ensiq-core`
- UI: two panes, open folder/card, drill into image, copy selection with rewrite checkbox, show `used/38`

**Interfaces:**
- Tauri commands mirror CLI ops: `zulu_list`, `vol_ls`, `vol_cp`, `vol_format`, `zulu_create_hd`, `install_os`

- [ ] **Step 1: Scaffold Tauri app; failing invoker test or manual checklist doc in `apps/desktop/SMOKE.md`**

- [ ] **Step 2: Implement commands + dual-pane UI** (functional, ASR-instrument aesthetic later via frontend-design)

- [ ] **Step 3: Smoke on Intel Mac** with user fixtures (`zuluscsi.ini` folder simulation + format small image + copy EFE)

- [ ] **Step 4: Commit** (if user asked)

---

### Task 10: Hardening pass

**Files:** modify core as needed; add tests listed in Review Focus not yet covered

- [ ] **Step 1: Add/confirm tests** for Translator sniff, dir-full, bank remap, free-space preflight, interrupted-copy policy (document + test abort leaves readable volume)

- [ ] **Step 2: `cargo test --workspace` PASS; `cargo clippy -D warnings` on core/cli

- [ ] **Step 3: Update README** with Mac build, CLI examples, Zulu USB vs SD-reader warning

- [ ] **Step 4: Commit** (if user asked)

---

## Spec coverage checklist

| Spec item | Task |
|-----------|------|
| Unified ZuluSCSI + images | 1, 7, 9 |
| Direct path primary | 2, 9 |
| Browse/copy/dirs/38 | 3–6 |
| OS on root | 7 |
| Bank path rewrite | 6 |
| EPS as sources / EFE | 4–6 |
| Format create image | 5, 7 |
| Dual-pane | 9 |
| CLI | 8 |
| Multi-platform core | 1–8 (no Mac-only APIs) |
| Later remote/convert | not in this plan (hooks only) |

## Self-review notes

- Plan stays at signatures/tests; on-disk block layouts left to implementers + docs/fixtures (not GPL paste).
- Translator image full read support may be a follow-up if payload offset is non-trivial—Task 2 must at least detect and error clearly.
