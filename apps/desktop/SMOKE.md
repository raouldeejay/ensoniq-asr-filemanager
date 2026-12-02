# Ensiq desktop — Intel Mac smoke checklist (R3)

Environment: macOS on Intel (or Apple Silicon with Rosetta build if needed), Rust + Node from project README, `PATH=$HOME/.cargo/bin:$PATH`.

## Build

- [ ] From repo root: `cargo check -p ensiq-desktop` (no errors)
- [ ] `cd apps/desktop && npm install && npm run build` (Vite/TS OK)
- [ ] Optional full loop: `cd apps/desktop && npm run tauri build` (requires Xcode CLI tools)

## Dev run

- [ ] `cd apps/desktop && npm run tauri dev` opens an **Ensoniq File Manager** window
- [ ] Status bar shows messages; no immediate panic in terminal

## Dual-pane browse

- [ ] **Open image…** on Source: pick a synthetic or local `*.img` from `testdata/` (after materialized) or create via CLI `ensiq vol format`
- [ ] Root listing shows **used/38** in pane meta
- [ ] Slot **#5** row highlighted; **badge** column shows presentation label when boot metadata available
- [ ] Double-click a **dir** entry drills in; **ROOT** breadcrumb returns to root

## Zulu card

- [ ] **Open Zulu card…** on either pane: folder with `zuluscsi.ini` and `HDn.img`
- [ ] HD dropdown lists images; switching selection reloads listing
- [ ] **Create HD on card** with default 2 GiB shows capacity class in status (CLI parity)

## Copy

- [ ] Open writable destination `.img` on right
- [ ] Select a file on left; **Rewrite bank paths** toggles; **Copy →** completes and refreshes destination
- [ ] Copy fails clearly when destination directory is full (38 entries) — use nearly-full fixture if available

## Boot / root #5

- [ ] With root visible, **Set root #5** on selected entry updates presentation badge after refresh
- [ ] Advisories (if any) appear in pane meta when listing root

## Capacity policy UI

- [ ] Set **Size (GiB)** to `3` → hint shows **warn_large**
- [ ] Set to `9` without **Force >8 GiB** → format/create errors with clear message
- [ ] With **Force** checked, format/create proceeds (`refuse_or_confirm` path)

## Multi-format open (read)

- [ ] **Open image…** on a read-only source (e.g. `.GKH` / `.HFE` if fixtures present) summarizes kind; listing requires backing `.img` (expect guided error)

## Parity spot-check (optional)

- [ ] Same volume: `ensiq vol ls --json` vs UI entry count and slot indices match
- [ ] `ensiq vol boot-meta --json` vs UI root meta lines

## Sign-off

- [ ] All checked items pass on target Intel Mac
- [ ] Note any blockers in `docs/superpowers/reports/task-11-report.md`