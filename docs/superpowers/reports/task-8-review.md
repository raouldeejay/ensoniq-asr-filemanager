# Task 8 review — Boot meta + OS root + slot5 + Zulu create/export

**Base:** `2a52f7cbd8586794d4b55ceaf72e29ca01ca9bc0` (`task-8-base.txt`)  
**Head:** `e56d0bf07bee30c3e6f312f0176a6239e2bf403c`  
**Scope:** `git diff 2a52f7c..HEAD` (+879 / −10 across 10 files)  
**Brief:** `task-8-brief.md` · **Report:** `task-8-report.md` (claims `cargo test -p ensiq-core` all pass)

**Gate checklist (controller)**

| Gate | Verdict | Evidence |
|------|---------|----------|
| BootMeta API | Pass | `BootMeta`, `Advisory`, `Volume::boot_meta` in `boot_meta.rs:31-77`; re-exported `lib.rs:15-16` |
| `set_root_slot5` + non-macro advisory | Pass | Swap `boot_meta.rs:80-112`; `RootSlot5NotMacro` when slot 5 ≠ Macro `boot_meta.rs:18-27`, `59-61`; tests `boot_meta.rs:104-143`, `146-176` |
| `install_os_on_root` | Pass | `os_root.rs:27-134`; tests `os_root.rs:29-88` |
| Create rejects id 3 + capacity | Pass | `zulu_create.rs:42-44`, `63`; tests `boot_meta.rs:201-228` |
| `export_zulu_card` | Pass | `zulu_create.rs:77-102`; test `boot_meta.rs:251-273` |
| Tests | Pass (with gaps) | 12 new integration tests; full `ensiq-core` suite green (47 tests) — see Minor |

---

### Spec Compliance

- **✅ Spec compliant** for Task 8 / R2 interfaces and plan file list. All brief-listed create/modify paths appear in the diff; public surface matches brief fields and operations with `ZuluCreateOptions` as the planned `format` knob (documented extension, not a missing API).

- **⚠️ Cannot verify from diff alone:**
  - dudumil / real-ROM oracle for root #5 autoload and formatted images (brief Step 2–4 spike; report correctly defers).
  - `seed_default_dirs` behavior (`zulu_create.rs:52-54`, `69-74`) — implemented but no test asserts `BANKS` / `MACROS` / `SEQUENCES` after create.
  - Whether OS payload FAT layout from `copy_os_payload` (`os_root.rs:110-117`) matches hardware for large OS images — only small synthetic donors exercised.

- **Missing (minor vs brief wording):** `set_root_slot5` does not return advisories inline; advisories appear only via a subsequent `boot_meta()` call. Matches report and addendum UX (presentation slot), but differs from a literal read of “emit advisory” on the setter.

- **Extra (acceptable):** `RomMayBeTooOldForDiskOs` (`boot_meta.rs:15-16`, `63-68`); exported `patch_os_block_on_file` (`os_root.rs:156-169`) for tests/donor setup; `boot_advisories_for_slot5` test hook.

---

### Strengths

- Clear module split: boot inspection on `Volume` (`boot_meta.rs`), OS install (`os_root.rs`), Zulu card ops (`zulu_create.rs`).
- `os_present` dual predicate (OS block signature OR root `OperatingSystem` entry) is documented in report and covered by `boot_meta.rs:66-101`.
- Slot #5 policy aligns with addendum: bank allowed; `RootSlot5NotMacro` is advisory-only, not a hard error.
- Zulu create reuses Task 6 capacity policy; ID 3 rejection is explicit and tested.
- Synthetic fixtures keep CI independent of iCloud dataless oracles; `set_root_slot5` integration uses real `format_asr_image` + `put_efe` path.
- Prior-task regression: full `cargo test -p ensiq-core` passes (verified in review).

---

### Issues

#### Critical (Must Fix)

*(none)*

#### Important (Should Fix)

*(none for R2 gate — no incorrect or untrusted behavior found in gated paths)*

#### Minor (Nice to Have)

1. **`boot_meta.rs:63-68`** — `RomMayBeTooOldForDiskOs` has zero test coverage; add one synthetic volume with disk ≥ 3.50 and ROM &lt; 1.50 in block 2.
2. **`zulu_create.rs:69-74`** — `seed_default_dirs` untested; brief calls out optional default dirs on create.
3. **`boot_meta.rs:146-176`** — `test_set_root_slot5_swaps_with_existing_bank` does not assert post-swap `boot_meta().advisories` contains `RootSlot5NotMacro` (static slot-5 tests already cover advisory logic).
4. **`zulu_create.rs:57`** — `unused_mut` on `file`; **`boot_meta.rs:4`**, **`os_root.rs:13`** — unused import/variable; report omits warnings though suite passes (3 lib/test warnings).
5. **`os_root.rs:9-10`** — duplicates `OS_BLOCK` / signature offset already in `volume`/`boot_meta` (small DRY nit).
6. **`zulu_create.rs:56-64`** — `format_image: false` truncates raw `HD{n}.img` without Ensoniq format; acceptable escape hatch but undocumented in report.

---

### Assessment

**Task quality:** **Approved**

**Reasoning:** R2 gates are implemented, exported, and covered by focused integration tests; design choices (dual `os_present`, advisory-only slot 5, capacity + ID 3 on Zulu create) match brief and boot addendum. Residual risk is oracle/deferred spike coverage and a few untested option paths — appropriate to park until Task 9 CLI / Task 12 hardening, not block this task.

---

## Reviewer verification note

Re-ran `cargo test -p ensiq-core` on head `e56d0bf`: all tests passed; same compiler warnings as above (not in implementer report).