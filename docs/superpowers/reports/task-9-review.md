# Task 9 review — CLI (`ensiq`)

**Base:** `77ff0f3ddb3145d88608781eb565d970d90da151` (`task-9-base.txt`)  
**Head:** `e861180024c85b565b3807f08af307585659db76`  
**Scope:** `git diff 77ff0f3..HEAD` (+1242 / −1 across 7 files; includes Task 9 CLI commit `e861180` plus docs research notes `38de78c`)  
**Brief:** `.superpowers/sdd/2026-11-30-ensoniq-disk-manager/task-9-brief.md` · **Report:** `task-9-report.md` (claims 6 `ensiq-cli` tests pass)

**Gate checklist (controller)**

| Gate | Verdict | Evidence |
|------|---------|----------|
| Commands (brief/plan CLI surface) | Pass | `main.rs` clap: `zulu list|create-hd|export`, `vol ls|cp|format|install-os|boot-meta|set-slot5`, `open` |
| `--json` optional | Pass | Global `#[arg(long, global = true)] json` `main.rs:18-20`; success stdout JSON; errors `JsonError` on stderr `main.rs:148-157` |
| Presentation badge (`vol ls` / `boot-meta` / `set-slot5`) | Pass | Root `ls`: header + per-row `badge` `main.rs:289-322`, `506-519`; `boot-meta` / `set-slot5` via `boot_meta_row` `main.rs:406-452`, `522-536`; smoke asserts `#5 presentation` on `ls` + `boot-meta` `cli_smoke.rs:93-108` |
| Tests | Pass | Reviewer: `PATH=$HOME/.cargo/bin:$PATH cargo test -p ensiq-cli` — 6/6 passed |
| PathRemap CLI builder | Deferred (LOW) | `vol cp` sets `path_remap: None` always `main.rs:343-346`; core requires `path_remap` when `rewrite_banks` — no CLI flags to build `PathRemap` (report acknowledges) |

---

### Spec Compliance

- **✅ Spec compliant** for Task 9 brief: new `ensiq-cli` crate, workspace member, clap wiring to existing core APIs, and the command list in the brief (including extensions beyond the older plan Task 8 line items: `boot-meta`, `set-slot5`, `zulu export`, `open`).

- **⚠️ Cannot verify from diff alone:**
  - End-to-end `vol cp` / `install-os` / `zulu export` against real user fixtures (smoke tests do not exercise these paths).
  - Whether `--json` on every subcommand stays schema-stable for future Tauri mirror (only `vol boot-meta` JSON is smoke-tested).

- **Missing (LOW — per controller):** Interactive or flag-driven `PathRemap` construction for `vol cp --rewrite-banks`; enabling that flag today would hit `CopyError::PathRemapRequired` in core. Appropriate deferral to a later task.

- **Extra (acceptable):** `zulu create-hd` exposes `allocate_only`, `seed_dirs`, `force`, and `label` beyond minimal brief wording; aligns with `ZuluCreateOptions` from core. Diff also carries unrelated research doc commits (`38de78c`) — not CLI logic but in the same `task-9-base..HEAD` range.

---

### Strengths

- Single-file CLI (`main.rs`) with consistent human + JSON row types; global `--json` avoids duplicating serializers per command.
- Root #5 UX matches Task 8 presentation model: `badge_label()` header on root `vol ls`, column badges via `is_presentation_slot`, full `BootMeta` projection on `boot-meta` and post-mutation `set-slot5`.
- Smoke suite uses `assert_cmd::Command::cargo_bin("ensiq")` and synthetic volumes — no dependency on iCloud oracles.
- Workspace wiring minimal: `Cargo.toml` member + lockfile for clap/assert_cmd stack.

---

### Issues

#### Critical (Must Fix)

*(none)*

#### Important (Should Fix)

*(none for Task 9 gates)*

#### Minor (Nice to Have)

1. **`cli_smoke.rs`** — No smoke coverage for `vol set-slot5` (badge text), `vol cp`, `vol install-os`, `zulu export`, or `--json` on `vol ls` / `set-slot5` (only `boot-meta` JSON tested).
2. **`main.rs:343-346`** — `--rewrite-banks` advertises behavior that cannot succeed without a future PathRemap CLI; consider hiding the flag or documenting until builder exists (LOW priority).
3. **Diff hygiene** — Task 9 review range includes `docs/superpowers/specs/research/*` from a separate commit; harmless but blurs task boundary in changelog narrative.
4. **`ensiq-core`** — Pre-existing `unused_mut` in `zulu_create.rs` still warns during CLI tests (inherits from core build, not introduced by CLI).

---

### Assessment

**Task quality:** **Approved**

**Reasoning:** All controller gates pass: commanded surface is present, `--json` is global and structured, presentation badges are implemented and partially smoke-tested on the two primary read paths (`vol ls`, `vol boot-meta`), and the dedicated CLI test crate is green. Gaps are coverage and the deferred PathRemap builder — explicitly LOW and called out in the implementer report — not blockers for marking Task 9 done or starting Tauri command mirroring.

---

## Reviewer verification note

Re-ran `cargo test -p ensiq-cli` on head `e861180` with `PATH=$HOME/.cargo/bin:$PATH`: **6 passed**, 0 failed. One inherited `ensiq-core` warning only.