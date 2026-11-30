# Task 11 review — Tauri dual-pane MVP (R3)

**Base:** `e861180024c85b565b3807f08af307585659db76` (`task-11-base.txt`, Task 9 CLI head)  
**Head:** `dc86a246d9135c0bbfd4495801da8b1c2129727a`  
**Scope:** `git diff e861180..HEAD` (+7720 / −224; single commit `dc86a24`)  
**Brief:** `.superpowers/sdd/2026-11-30-ensoniq-disk-manager/task-11-brief.md` · **Report:** `docs/superpowers/reports/task-11-report.md`

**Gate checklist (controller)**

| Gate | Verdict | Evidence |
|------|---------|----------|
| `apps/desktop` Tauri 2 + Vite | Pass | `@tauri-apps/*` ^2 in `package.json`; `tauri.conf.json` schema 2; `vite.config.ts`; workspace member `apps/desktop/src-tauri` (`Cargo.toml`) |
| Commands mirror core / CLI | Pass | `lib.rs` invoke handler: `zulu_list`, `zulu_create_hd`, `zulu_export`, `vol_ls`, `vol_cp`, `vol_format`, `install_os`, `boot_meta`, `set_slot5`, `open_source`; `commands.rs` uses same `ensiq-core` ops and JSON row shapes as `ensiq-cli/src/main.rs` |
| Dual-pane UI | Pass | `index.html` `#pane-left` / `#pane-right`; independent open/card/drill-down per pane; footer **Copy →** left→right |
| used/38 in UI | Pass | `VolLsJson.used`/`max` from core listing; `main.ts` meta `entries ${used}/${max}`; SMOKE.md line 19 |
| Root #5 badge / presentation | Pass | `entry_row` + `is_presentation_slot`; `tbody tr.slot5`; badge column + `presentation_badge` in pane meta; **Set root #5** → `set_slot5` |
| `apps/desktop/SMOKE.md` | Pass | Intel Mac R3 checklist (build, dev, dual-pane, Zulu, copy, slot5, capacity, multi-format open) |
| `cargo check` | Pass | Reviewer: `PATH=$HOME/.cargo/bin:$PATH cargo check -p ensiq-desktop` — finished OK (inherited `ensiq-core` `unused_mut` warning only) |

**Deferred (LOW — per controller)**

| Item | Verdict | Evidence |
|------|---------|----------|
| `install_os` UI button | Deferred (LOW) | `commands::install_os` registered in `lib.rs`; not exposed in `index.html` / `api.ts` — report documents CLI-parity hook |
| HFE / read-only listing in panes | Deferred (LOW) | `open_source` + `open_ensoniq_core`; `openImageOnPane` errors for non-`volume` kinds (`main.ts` ~164–165); SMOKE.md expects guided error — command surface exists, full adapter browse deferred to R3 smoke / Task 12 |

---

### Spec Compliance

**✅ Spec compliant** for Task 11 brief and plan § Task 11: new `apps/desktop/` Tauri 2 + Vite TypeScript shell, dual-pane browse/copy, capacity hints, root #5 presentation UX, command layer mirroring CLI (including `boot_meta`, `set_slot5`, multi-format `open_source`), `ensiq-core` path dependency, and `SMOKE.md` for Intel Mac sign-off.

**⚠️ Cannot verify from diff / static review alone:**

- Step 3 **on-machine** R3 smoke (`npm run tauri dev`, checklist tick-through on Intel Mac) — not run in implementer session; appropriately left to SMOKE.md.
- `vol_cp` with **Rewrite bank paths** checked against real bank fixtures (`path_remap: None` in `commands.rs:173–176`, same limitation as Task 9 CLI).
- `zulu_export` parity — command exists, no UI affordance (acceptable for MVP; CLI parity at invoke layer).

**Extra (acceptable):** `capacity_preview` command + footer GiB/`Force >8 GiB` UX beyond minimal brief wording; aligns with plan capacity policy. Default-create `seed_dirs: true` in `api.ts` for Zulu HD.

---

### Strengths

- `commands.rs` header and row types explicitly track CLI JSON shapes — low friction for future `--json` diff tests.
- UI wires the highest-value R3 flows: open `.img`/Zulu card, directory drill + breadcrumbs, cross-pane copy with rewrite toggle, format/create HD with capacity class feedback, root #5 set + advisories in meta.
- Workspace integration is minimal and correct: single commit, `ensiq-desktop` crate name, dialog plugin for native picks.
- Reviewer re-ran `npm run build` on head: **tsc + vite build OK** (~72ms bundle).

---

### Issues

#### Critical (Must Fix)

*(none for Task 11 gates)*

#### Important (Should Fix)

*(none for Task 11 gates — R3 manual smoke remains operator-owned)*

#### Minor (Nice to Have)

1. **`vol_cp`** — UI exposes rewrite checkbox but `path_remap` is always `None`; copy with `rewrite_banks: true` may fail at runtime until PathRemap builder lands (inherited from Task 9; LOW).
2. **Coverage** — No Rust/TS automated tests for invoke handlers; R3 depends on SMOKE.md manual pass.
3. **`zulu_export`** — No menu/button; only needed if card export is in R3 scope for non-CLI users.
4. **`install_os`** — Invoke only; follow-up button when OS install is part of desktop UX.
5. **Crate metadata** — `tauri.conf.json` `identifier` `com.raoul.desktop` is placeholder-ish before distribution.

---

### Assessment

**Task quality:** **Approved**

**Reasoning:** All controller gates pass on head `dc86a24`: scaffold is Tauri 2 + Vite, invoke surface mirrors the CLI command set, dual-pane MVP implements browse/copy/slot5/capacity called out in the brief, used/max and #5 presentation are visible in the UI, `SMOKE.md` is present for Intel Mac R3, and `cargo check -p ensiq-desktop` is green. Gaps are manual R3 execution, PathRemap parity, and UI hooks for `install_os` / read-only adapter listing — explicitly LOW when commands exist, per controller. Appropriate stop line before Task 12 hardening.

---

## Reviewer verification note

On head `dc86a246d9135c0bbfd4495801da8b1c2129727a`:

- `PATH=$HOME/.cargo/bin:$PATH cargo check -p ensiq-desktop` — **OK**
- `cd apps/desktop && npm run build` — **OK** (Vite 8.4.0 production build)

`npm run tauri dev` / SMOKE checklist execution not run in this review (environment gate for R3 sign-off).