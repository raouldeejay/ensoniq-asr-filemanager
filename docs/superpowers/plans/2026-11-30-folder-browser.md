# Folder browser, multi-copy, and disk sort

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Browse Mac folders of EFE/EFA files, copy a multi-selection disk-to-disk or folder-to-disk recursively, and sort a directory on disk without moving root slot 5.

**Architecture:** `ensiq-core` owns catalog names, depth limits, recursive import/copy, and slot sort. The Tauri shell lists a host folder and sends the selected paths or slot indexes to those functions.

**Tech Stack:** Rust, Tauri 2, Vite TypeScript.

**Spec:** `docs/superpowers/specs/2026-11-30-folder-browser-design.md`

## Global Constraints

- Catalog names are at most 12 characters.
- A directory holds at most 38 entries.
- ASR-10 folder depth limit is 11. EPS and EPS-16 Plus limit is 5.
- Root slot 5 stays put when sorting.
- Images formatted by this app are ASR-10.

## Tasks

### Task 1: Names, depth, import, copy, sort

- [ ] Failing tests for catalog names, `~N` collisions, depth refusal, recursive host import, disk-to-disk directory copy, and root sort that keeps slot 5.
- [ ] Implement in `crates/ensiq-core/src/ops/transfer.rs`.
- [ ] `cargo test -p ensiq-core --test transfer` passes.

### Task 2: Desktop browser

- [ ] Commands `host_ls`, `vol_import`, `vol_copy_many`, `vol_sort`.
- [ ] Pane can open a folder. Multi-select. Copy and Sort by name call the commands.
- [ ] `npx tsc --noEmit` in `apps/desktop` passes.
