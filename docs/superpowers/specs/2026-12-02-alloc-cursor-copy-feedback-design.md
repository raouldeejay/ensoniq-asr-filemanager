# Allocation cursor + copy UI feedback

## Intent
Make whole-disk / CD copies finish in near-linear time and keep the desktop responsive with clear busy status.

## Goals
- Sequential allocates do not rescan the FAT from the data origin each time.
- FAT sector reads during allocate/link/free reuse a one-block cache.
- `vol_copy_many` (and similar long copies) run off the UI thread.
- The status bar shows that a copy is in progress and clears when done/failed.

## Non-goals
- Fine-grained per-file progress percent (can follow later via events).
- Rewriting the on-disk allocator format.

## Approach
Allocation cursor + one FAT-sector cache on `Volume`; `spawn_blocking` for copy; status “Copying…” before await.

## Builder notes
- On `free_block_run`, if `start < cursor`, set `cursor = start`.
- Allocate searches `[cursor, end)` then wraps `[origin, cursor)` once.
- Invalidate FAT cache on any write to that sector.
