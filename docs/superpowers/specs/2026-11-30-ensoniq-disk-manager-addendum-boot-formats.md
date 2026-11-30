# Design addendum — Boot metadata, capacity/ROM, source formats

**Date:** 2026-11-30  
**Status:** Approved 2026-11-30 (“let's go”)  
**Amends:** `2026-11-30-ensoniq-disk-manager-design.md`  
**Plan:** Folded into `docs/superpowers/plans/2026-11-30-ensoniq-disk-manager.md` (Tasks 4+). Research notes continue under `docs/superpowers/specs/research/` during spike-backed tasks.

## Intent and why

Extend v1 so the app can honestly manage **boot-side disk behavior** (OS present, ROM/OS pairing, root autoload macros, other discovered boot tricks), enforce **safe SCSI image sizes**, and **ingest the library formats you already keep**—while still **writing** only raw Ensoniq SCSI images and full ZuluSCSI card layouts.

## Approaches (this delta)

| Approach | Summary | Tradeoff |
|----------|---------|----------|
| A — Fold into Tasks 4/7 only | Thin OS install + sniff extensions | Misses capacity/ROM/preselect and HFE/DMG |
| B — Design amend + keep coding | Parallel research while implementing | Risk building on wrong OS-flag / autoload model |
| **C — Research spike, then plan amend (chosen)** | Spike fixtures + DAB919 convertors as oracle; amend plan; then resume SDD | Slower to Task 4; fewer wrong abstractions |

**Chosen:** C.

## Goals (additions)

1. **Boot / autoload management (in-app)**  
   - Detect and set whether an image has a bootable ASR OS (OS-block metadata + root OS directory entry).  
   - Manage **root file number 5** as the boot-time **macro file** autoload slot (ASR Musician’s Manual: a macro file at root index 5 is loaded automatically at boot).  
   - Discover and expose any **other** boot-side tricks found in the spike (Global Parameters defaults, DiskTracks prompts, default-dir layouts, LOAD presentation after boot)—user wants these manageable from the app, not only documented.  
2. **Capacity policy** grounded in ChickenSys KB + community Zulu practice (see Constraints).  
3. **ROM / model compatibility** reporting for ASR-10R vs ASR-88 (disk OS version + ROM OS version fields; warn on known-incompatible pairings).  
4. **Source formats (read):** `HFE`, `EFE`, `ISO`, `IMG`, `GKH`, `EFA`, `EDA`, `DMG` (and existing `EDE` where it appears).  
5. **Write targets:** raw SCSI Ensoniq `.img` and **full ZuluSCSI card** layouts (`zuluscsi.ini` + `HDx.img` set; skip ID 3 by default). **HFE and DMG are source-only.**

## Non-goals (this addendum)

- Redistributing Ensoniq OS binaries or DAB919 convertor binaries in git.  
- WAV↔EFE conversion, SuperDisk packing, or EFE2WAV (out of v1; convertors may be used as **external verification oracles** only).  
- Writing HFE or DMG as save formats.

## Constraints

### Autoload / “preselect” (root #5 + later OS tweak)

- **Confirmed (ASR + EPS-16+ SCSI manuals):** Root **file number 5** is special **only if it is a Macro File** — then the macro **table** (≤28 Load+# shortcuts) is loaded at boot. Default format puts `MACROFILE 1` there. Boot does **not** Enter•Yes a bank or fill Instrument•Tracks. Invoking a macro only **navigates**; you still need the number and Enter.  
- **User decision (v1 UX):** For day-to-day use, a **Bank at root #5** is preferred over a macro file — after boot, that bank is the obvious “load this session” target without memorizing macro numbers. Macros remain useful and supported, but they are **not** “proper autoload” of sounds.  
- **App behavior:** Treat root #5 as a **first-class presentation slot** (always identified in listings / `BootMeta.presentation`):  
  - Badge / flag on the entry (`is_presentation_slot`, labels like `#5 presentation` / `#5 macro (boot)`).  
  - **Value even when not a macro:** after OS load, that position is the natural LOAD focus / prompt target (e.g. bank) — surface that positively, not only as “macros won’t load.”  
  - **Easy switch:** `set_root_slot5` (swap into #5), `swap_root_entries`, `clear_root_slot5`.  
  - Soft advisories only; user’s bank-at-#5 choice wins.  
  - Still support macro-at-#5 for Ensoniq’s boot shortcut table.  
- **Proper RAM autoload on boot** (bank/instruments load without Enter): **out of v1** — candidate for later **`os_patch` / OS tweak** module (same bucket as other OS fixes). Spike may note whether any undocumented path exists; do not fake it in the FS layer.

### OS-on-image

- Block 2 (“OS block”) carries free-block count, **Disk OS version** (bytes 4–5), **ROM OS version** (bytes 6–7), and `"OS"` at 28–29 (EpsLin dump layout). Empty format often leaves versions at 0; installing OS fills them.  
- Root also needs a real ASR-OS directory entry (type `0x20`, commonly index 0). Spike must define the precise “has OS / bootable” predicate (signature vs versions vs dir entry vs all three).

### Max drive / image size

| Tier | Guidance |
|------|----------|
| **Recommended default (Zulu `HDx.img`)** | ≤ **2 GB** (responsiveness; community practice) |
| **Safe write ceiling** | **8 GB** (24-bit FAT) |
| **ASR self-format** | Often buggy above ~2 GB; prefer app/Translator-style format for large images |
| **Danger** | >8 GB and especially ≥16 GB: silent corruption / zero usable space if formatted poorly |

UI/CLI: warn above 2 GB; hard-refuse or strong confirm above 8 GB; never imply ASR self-format of huge media is safe.

### ROM compatibility

- ASR-10 / ASR-10R: modern OS (incl. 3.53) needs **ROM ≥ 1.50**; ROM 1.00 stuck on old disks (~1.25).  
- ASR-88: **different EPROMs**; **3.50 ROMs are ASR-88-only**.  
- Same OS disk family is often shared, but app should **report disk OS + recorded ROM fields** and warn on known mismatches. Spike: compare bootable OS CD / `ASR353OS.EFA` / `asr161os.efa` / empty images.

### Formats

| Format | Role in v1 |
|--------|------------|
| Raw `IMG` | Read + **write** (SCSI / floppy Ensoniq) |
| Zulu card folder | Read + **write** full layout |
| `EFE` / `EFA` | Source (single-file Giebler) |
| `EDA` / `EDE` | Source (disk Giebler) |
| `GKH` | Source (raw + 58-byte header) |
| `ISO` | Source (CD libraries / bootable OS CD) |
| `HFE` | **Source only** (unwrap to blocks) |
| `DMG` | **Source only** (open payload / mount path; e.g. `ENSDISK.dmg`, `HD4-Bootable-CD.dmg`) |

Prefer convert-to-raw-view adapters over N separate FS implementations. Streaming/random-access still required for multi-GB SCSI imgs.

## External verification oracles (not vendored)

### 1. dudumil ASR-10 Emulator (preferred for boot / SCSI behavior)

**[dudumil/Ensoniq-ASR-10-Emulator](https://github.com/dudumil/Ensoniq-ASR-10-Emulator)** — hardware-level ASR-10 (rack) emulator: original ROM + real OS (not faked), floppy + **ZuluSCSI-style SCSI** (`HD0.img`…, `CDx.iso`), boot OS from floppy or SCSI, Audio Tracks / DiskTracks.

| Why it matters for us | Detail |
|----------------------|--------|
| Platforms | **macOS** (Intel + Apple Silicon) and Windows; portable + installer; also VST3/AU |
| Disk formats it eats | raw `.img`, Giebler `.ede`/`.eda`, HxC `.hfe`; drag `.efa`/`.efe` onto a temp floppy |
| SCSI | Same naming as ZuluSCSI; Options can **Create HDn.img** already formatted like ASR (sizes **50 MB–2 GB**) |
| Spike / acceptance | Prove OS-present, root **#5 macro autoload**, ROM/OS pairing, our written raw SCSI imgs, and “full card” layouts without hardware |
| License | **GPL v3** — run as an **external oracle** only; do **not** copy emulator sources into this MIT/Apache tree |

User supplies their own ROM bins + OS disk (same rule as our app: we never redistribute Ensoniq OS/ROM).

Already foreshadowed in the base design (“Optional later: dudumil / OpenASR…”); this addendum promotes it to a **first-class verification path** for Approach C.

### 2. DAB919 convertors pack (preferred for format round-trips)

**[ENSONIQ ALL FILES CONVERTORS (Internet Archive)](https://archive.org/details/ensoniq-all-files-convertors)** — EpsLin Neo, Directory Listing Generator / Disk Extractor, EDA/EDE/GKH/EFE↔IMG/HFE convertors, etc.

- Use as **behavioral reference** for source adapters (list dirs, convert fixture → compare our parse).  
- Do **not** vendor convertor binaries/code into git; optional local install under gitignored `tools/oracles/`.  
- Prefer EpsLin Neo notes + our fixtures for CI; use closed convertors for manual/oracle diffs on the Mac.

## Research spike (before Task 4+)

Work product: `docs/superpowers/specs/research/` notes + updated plan tasks. No feature commits required until addendum Approved.

1. Materialize local fixtures (iCloud): OS EFA/EDA, bootable OS ISO, `empty8gb.img`, `HD1-LIBRARY.img`, HFE/GKH samples, one DMG.  
2. Hex/compare OS block + root slots 0–5 on: empty formatted, OS-installed floppy/SCSI, default-dirs SCSI. Confirm #5 macro autoload and OS-present predicate.  
3. Capacity: document ID-block total-blocks vs host file size for 2 GB / 8 GB stubs.  
4. ROM fields: table from real OS images vs service-manual matrix.  
5. Adapter spikes: GKH header strip; Giebler EDA→block map; HFE→raw (lib or subprocess oracle); DMG payload discovery on macOS.  
6. Catalog which DAB919 tools map to which acceptance checks.  
7. Install dudumil emulator locally (user ROMs/OS); boot a known-good OS image; verify root #5 macro autoload and that images we format/write mount and boot the same way.

## Architecture impact

```
Source adapters → EnsoniqVolume (raw view)
                      ├── BootMeta (OS present, disk/ROM versions, root#5 macro, …)
                      ├── CapacityPolicy
                      └── Ops: install OS, set autoload macro, save raw IMG / export Zulu card
```

CLI/UI gain commands for boot meta inspect/set, size warnings on create, and “open any supported source.”

## What’s left to the builder (after spike)

- Exact BootMeta API and which autoload tricks ship in v1 vs “detected but read-only.”  
- Whether HFE decode is pure Rust, `hxcfe` binding, or oracle-assisted import.  
- DMG: `hdiutil` attach vs parse UDIF when payload is raw/ISO inside.

## Open for human (only if spike cannot settle)

- Which extra boot tricks (beyond root #5 macros + OS install) are **must-write** in v1 vs display-only.  
- Default create size for new Zulu HD images (proposal: **2 GB**).

---

**Approval:** Reply **Approved** (or list edits). After approval → `writing-plans` amend of the implementation plan, then resume SDD from Task 4 with new spike-derived tasks inserted.
