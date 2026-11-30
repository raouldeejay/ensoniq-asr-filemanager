# Ensoniq ASR Disk Manager — Design

**Date:** 2026-11-30  
**Status:** Approved 2026-11-30  
**Primary platform:** Intel Mac (first ship)  
**Later platforms:** Windows, Linux, Raspberry Pi, mobile (as client)

## Intent and why

Replace outdated Ensoniq disk tools (Total Commander EnsoniqFS, Translator workflows, AI Studio experiment) that do not run well on a modern Intel Mac. Give an ASR-10 / ASR-88 owner one place to manage **ZuluSCSI SD layouts and Ensoniq disk images together**, with fast direct file access for large libraries, and ASR-aware library operations (OS on root, directory limits, bank/macro path rewrite).

## Who and success

- **Who:** Owner of ASR-10R and ASR-88 using ZuluSCSI Mini (RP2040) plus image libraries on disk/SD.
- **Success (v1):** On an Intel Mac, open a ZuluSCSI SD (or a folder of images), browse Ensoniq volumes inside `HDx.img`, copy instruments/banks from floppy/CD/EPS sources onto an ASR SCSI image with sensible layout and rewritten bank paths, and place a bootable ASR OS at the disk root—without a separate "SCSI manager" and "image manager."

## Goals (v1)

1. **Unified workspace:** ZuluSCSI card (`zuluscsi.ini`, `HDx.img` / `CDx.iso`, IDs) and Ensoniq filesystem inside those images are one UI/navigation model.
2. **Direct file/image access first:** Open images and SD volumes via normal filesystem paths (SD reader, local copies). Bulk work must not depend on ZuluSCSI USB mass-storage (USB 1.1 is too slow for large libraries).
3. **Optional Zulu USB:** When the Mini presents the SD over microUSB (reader mode XOR SCSI), treat it as another volume—same code path.
4. **Ensoniq FS operations:** Browse, copy, move, rename, delete files/dirs; create directories; respect ~38 entries per directory.
5. **ASR-oriented helpers:**
   - Place bootable ASR OS on image root.
   - Layout guidance / packing that accounts for file and folder counts (SCSI-friendly trees).
   - Rewrite bank (and macro) path pointers when copying between volumes so banks still resolve after placement.
6. **Format coverage (v1):**
   - **Target:** ASR-10 / ASR-88 SCSI and floppy images.
   - **Sources:** EPS / EPS16+ instruments, effects, banks, etc. copied as-is when ASR-native compatible; image types commonly used with EnsoniqFS/EpsLin (raw IMG, GKH, EDE/EDA, ISO as applicable).
7. **Storage honesty:** Streaming/random-access I/O for multi-GB images; no "mount everything into RAM." Warn when free disk space is tight.
8. **CLI sibling:** Same core usable headless (Pi, scripting, CI).

## Non-goals (v1)

- Sample-format conversion (WAV/Akai/Mirage→ASR, etc.). Mirage requires convert—**later**.
- ASR OS bugfixing (e.g. sequence loop lag)—**later** (service manuals as reference then).
- Audio Track import/export—**later**.
- Full MIDI SysEx remote control UI—**later**, but architecture leaves an entrypoint based on the External Command Specification.
- Phone as primary editor of multi-GB SCSI images—**later** (mobile as client/agent companion).
- Physical OmniFlop / real SCSI HBA on the Mac—out of scope; images and SD are enough.

## Anti-goals

- Shipping a Windows-only or TC-plugin-only solution.
- Forcing ZuluSCSI USB for library management.
- Silent "looks wired" controls that don't write real Ensoniq metadata.
- Loading entire multi-GB images into memory.

## Constraints

- Ensoniq proprietary FS: ~38 files per directory; nested dirs; banks store device/label/index paths (ASR paths deeper than EPS).
- ASR SCSI ID 3 is the sampler itself—do not create `HD3.img` for ZuluSCSI ASR setups by default.
- Practical SCSI image size often ~≤2 GB per image for ASR responsiveness (document; allow larger with warning).
- ZuluSCSI USB MSC and SCSI emulation are mutually exclusive—document safe workflow.
- Reference implementations are GPL (EnsoniqFS, EpsLin): learn behavior; do not paste GPL code into a proprietary app without a deliberate license decision. **Builder call:** default new code to a permissive license (MIT/Apache-2.0) unless the user chooses otherwise; isolate any GPL dependency as a separate optional binary.

## Approaches considered

| Approach | Summary | Tradeoff |
|----------|---------|----------|
| **A — Rust core + CLI + Tauri desktop (chosen)** | Shared Ensoniq/ZuluSCSI library; Tauri UI on Mac first; Win/Linux/Pi from same core | Best FS + multi-platform prep; Rust investment |
| B — Electron + shell out to EpsLin | Faster UI spike | Heavy runtime; Pi/mobile weak; custom features still ours |
| C — Browser UI + local agent | Good for LAN/mobile-as-remote | Two processes; weaker huge-file UX on Mac |

**Chosen:** A. Direct path access and unified ZuluSCSI+image model live in the core; UI stays thin.

## Architecture

```
┌─────────────────────────────────────────────┐
│  Desktop shell (Tauri) — Mac first          │
│  Win / Linux later from same project        │
└─────────────────┬───────────────────────────┘
                  │ IPC / commands
┌─────────────────▼───────────────────────────┐
│  ensiq_core (Rust)                          │
│  - StorageProvider (path / volume)          │
│  - ZuluScsiCard (ini, image inventory)      │
│  - EnsoniqVolume (dirs, files, FAT/blocks)  │
│  - Ops: copy, layout, OS install, path fix  │
│  - (later) RemoteControl, Convert           │
└─────────────────┬───────────────────────────┘
                  │
         ┌────────┴────────┐
         ▼                 ▼
   ensiq CLI           tests / Pi
```

### Storage providers

- **LocalPath:** any directory or image file the OS can open.
- **MountedVolume:** SD card / USB volume (including Zulu in reader mode).
- **(Later) RemoteAgent:** phone or LAN client talks to a machine that has the card.

Bulk library work always prefers LocalPath / fast MountedVolume, not USB 1.1.

### Unified navigation model (UI sketch)

```
Workspace
├── [SD: ZULU]  or  [Folder: ~/ASR-libs]
│   ├── zuluscsi.ini
│   ├── HD0-LIBRARY.img     ← ASR SCSI ID 0
│   ├── HD1-…img
│   ├── HD2-…img
│   ├── (no HD3 by default)
│   ├── HD4-…img
│   └── CD5-….iso (optional)
│
└── open HD0-LIBRARY.img
    ├── [OS] ASR OS 3.53          ← root
    ├── SOUNDS/   (n/38)
    ├── BANKS/
    └── …
```

One tree: card/folder → images → Ensoniq dirs. Actions (copy, place OS, rewrite paths) available in context of that tree.

### v1 feature detail

**ZuluSCSI management (required, integrated)**  
Detect `zuluscsi.ini` (or offer "treat as ZuluSCSI folder"); list images by SCSI ID/type; create empty image files with naming conventions; edit basic ini Dir/settings as needed; never require a separate tool for "SCSI vs images."

**Create / format (builder call)**  
"Create image" = allocate the file **and** optionally write a fresh Ensoniq filesystem into it (EpsLin-style), so an empty `HDx.img` is usable without requiring the ASR to format first. Document that formatting on the ASR remains valid. Skip ID 3 by default for ASR ZuluSCSI cards.

**OS install (builder call)**  
ASR OS bits are **always user-supplied** (paths into the user's OS bundle / `.EFA` / floppy img). The app does not redistribute Ensoniq OS files.

**Copy UX (builder call)**  
Support **two sources in one session** (dual-pane or explicit source → destination), so copying from a CD/floppy/EPS library folder onto a SCSI image matches the Total Commander mental model—not a single-root-only browser.

**CLI (builder call)**  
v1 CLI exposes the same core ops as the Mac UI (list/browse, copy, path-rewrite, OS-on-root, Zulu create/format)—thin flags/JSON, not a second product. Desktop polish can lead; CLI tracks core capability.

**Ensoniq FS**  
Read/write support prioritized for raw SCSI/floppy IMG used with ASR; read (and write where safe) for formats needed as sources (GKH, EDE/EDA, ISO). Match EnsoniqFS honesty: some formats read-only until proven.

**OS on root**  
Copy known-good ASR OS file/image content onto volume root with correct file type; optional "make bootable SCSI" helper using user's OS bundle references.

**Layout / counts**  
Show per-directory entry counts (x/38); warn before overflow; optional pack/split helpers when copying trees; prefer shallow trees for SCSI load patterns (document heuristics; tune with real use).

**Path rewrite**  
On copy of banks (and macros as applicable), remap device/label/directory index paths to the destination volume (same problem EnsoniqFS `bank.c` post-process and Disk Tools bank mapping solve). Preview remaps before commit when ambiguity exists.

**EPS / EPS16+ as sources**  
Copy compatible files as-is onto ASR volumes. No Mirage/foreign convert in v1; catalog Mirage as unsupported-for-load with a clear message.

### Later modules (hooks only in v1)

- `remote`: External Command Spec SysEx.
- `convert`: Mirage and foreign sample formats.
- `os_patch`: sequence loop lag and related.
- `audio_tracks`: DiskTracks/RAMTracks import-export.
- Mobile client → RemoteAgent.

## Multi-platform preparation

- Core has **zero** Mac-only APIs.
- CLI ships with desktop so Pi/Linux can manage images headlessly early.
- Tauri targets: macOS (Intel + later Apple Silicon), Windows, Linux; Pi may be CLI-first if GUI is heavy.
- Mobile: not a second FS implementation—control or browse via agent when needed.
- CI: unit tests on core (format fixtures); no hardware required for FS tests.

## References (do not vendor large binaries into git)

- User Docs: `…/Ensoniq ASR files/Docs/` (formats, bank format by Thoralt, v3 OS companion).
- Manuals: ASR-10 Musician's Manual, ASR-88 Handbook, Ext Cmd Spec, service manuals (later).
- Prior art: EnsoniqFS (GPL), EpsLin / EpsLinNeo (GPL), ensoniq-remote (Electron+EpsLin), ASR emulators for testing.
- AI Studio app: intent-only; code not leading. Export still welcome if available.

### Test assets (user library; outside git)

**Local as of 2026-11-30:**

- `zuluscsi.ini`, `ASR353OS.EFA`, `asr161os.efa`, `ASR10353.EDA`, `BLADERUTGER.[03].EFE`
- `floppy.img` — Translator 7 Free–tagged image (not raw Ensoniq at byte 0; parse accordingly)
- `Libraries/CD's/AS Archive CDR-4 Vol.1[…].iso` (~211 MB)
- `Libraries/EPS-Ensemble-FX` (GKH/EFE/HFE), `Libraries/WAVEBOY FX` (EFE/EDE/EFA)

**Still iCloud/dataless (download when needed):**

- Bootable `CD0-…OS v3.53….iso`
- OS bundle `.img` floppies under `Ensoniq ASR-10 OS Bundle…`

## Testing strategy

- Fixture images (small ASR floppy + tiny SCSI image) checked into `testdata/` or downloaded via script—not multi-GB libraries.
- Golden tests for directory parse, bank path rewrite, ZuluSCSI ini/image discovery.
- Manual: ZuluSCSI SD via reader; optional USB reader mode smoke.
- Optional later: dudumil / OpenASR emulator for OS boot checks without hardware.

## What's left to the builder

- Exact Rust crate layout, Tauri version, frontend framework choice within web UI.
- Precise Ensoniq on-disk structures (derive from docs + fixtures + reference tools' *behavior*, not copy-paste of GPL sources).
- Heuristics for "optimal" layout beyond 38-count warnings.
- Packaging/signing for macOS distribution.

## Open decisions for the human (if any remain)

Resolved in conversation: platform Mac-first; stack A; unified ZuluSCSI+images; direct path primary; ASR target; EPS as compatible sources; convert/remote/OS-patch later.

Builder-check follow-ups settled as builder calls above (create+format, user-supplied OS, dual-source copy UX, CLI parity with core ops).

Builder may assume those unless approval revises them.
