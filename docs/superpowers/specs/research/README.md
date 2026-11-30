# Research spike notes (Approach C)

Gate: no Task 4+ until `../2026-11-30-ensoniq-disk-manager-addendum-boot-formats.md` is Approved and findings here are folded into the plan.

## Confirmed so far

- Root **#5**: Ensoniq auto-loads a **Macro File** there (shortcut table only). User prefers a **Bank at #5** for v1; true boot RAM-autoload → later `os_patch`.
- OS block (block 2): free blocks; disk OS version; ROM OS version; `"OS"` signature (EpsLin).
- Capacity: ≤2 GB recommended; 8 GB FAT ceiling; ASR self-format bugs above ~2 GB; >8/16 GB dangerous.
- Source-only: HFE, DMG. Write: raw SCSI IMG + full ZuluSCSI card.
- Format oracle: https://archive.org/details/ensoniq-all-files-convertors
- Boot/SCSI oracle: https://github.com/dudumil/Ensoniq-ASR-10-Emulator (GPL; external only; macOS; Zulu-style `HDx.img`, create ≤2 GB formatted HD, img/ede/eda/hfe)

## TODO in spike

- [ ] Diff OS-present vs empty images (local fixtures once materialised)
- [ ] Root slots 0–5 on default-dirs SCSI image
- [ ] ROM version fields across ASR353 / ASR161 / bootable CD
- [ ] GKH / HFE / DMG adapter notes
- [ ] Map DAB919 tools → acceptance checks
- [ ] dudumil: boot OS 3.53; confirm root #5 macro autoload; round-trip an image written by us
