# Task 8 report — Boot metadata, OS on root, root #5, Zulu create/export (R2 gate)

**Date:** 2026-11-30  
**Verification:** `PATH=$HOME/.cargo/bin:$PATH cargo test -p ensiq-core` (all pass)

## Delivered API

| Item | Location |
|------|----------|
| `BootMeta`, `Advisory` | `crates/ensiq-core/src/fs/boot_meta.rs` |
| `Volume::boot_meta`, `Volume::set_root_slot5` | same |
| `install_os_on_root` | `crates/ensiq-core/src/ops/os_root.rs` |
| `create_zulu_hd_image`, `export_zulu_card`, `ZuluCreateOptions` | `crates/ensiq-core/src/ops/zulu_create.rs` |
| Integration tests | `tests/boot_meta.rs`, `tests/os_root.rs` |

## OS-present predicate (documented choice)

`os_present` is **true** when **either**:

1. Logical block 2 bytes 28–29 are the EpsLin `"OS"` signature, **or**
2. Root directory contains a listed entry with file type `OperatingSystem` (`0x01`).

Disk and ROM version tuples are reported from block 2 only when the `"OS"` signature is present (bytes 4–7); otherwise those fields stay `None` even if a root OS file exists.

## Root slot #5

- `boot_meta.root_slot5` is the entry at physical root index 5 when set.
- `Advisory::RootSlot5NotMacro` when slot 5 is not a Macro (bank-at-#5 allowed).
- `set_root_slot5` swaps/moves a root entry into index 5.

## Zulu

- `create_zulu_hd_image` rejects SCSI ID **3**; capacity policy; optional `seed_default_dirs`.
- `export_zulu_card` copies `zuluscsi.ini` and `HD*`/`CD*` files.

## Install OS

- Sources: user `.efa`/`.efe` or donor raw `.img`; OS at root slot **0**; block 2 from donor or `ASR353…`-style filename heuristic.

## R2 gate

`cargo test -p ensiq-core` green — controller may proceed past R2 after review; Task 9+ (CLI) paused per instructions.