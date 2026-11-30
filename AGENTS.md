# Ensoniq ASR File Manager — Agent Instructions

## Skills (required)

This repo vendors **Superpowers** under `.cursor/skills/superpowers/`, software-engineering under `.cursor/skills/software-engineering/`, and front-end design under `.cursor/skills/frontend-design/`.

Before acting on a task, check and **read the matching `SKILL.md`**, then follow it.

| Situation | Skill |
|-----------|--------|
| Starting work / unclear request | `superpowers/using-superpowers`, then `superpowers/brainstorming` |
| New feature or behavior change | `brainstorming` → design → `writing-plans` → implement |
| Bug / unexpected behavior | `systematic-debugging` |
| Implementation | `test-driven-development` |
| About to claim done / PR | `verification-before-completion` |
| Multi-step plan execution | `executing-plans` or `subagent-driven-development` |
| Review before merge | `requesting-code-review` |
| General engineering quality bar | `software-engineering/engineering-standards` |
| UI / visual design / front-end craft | `frontend-design` |

Announce briefly: `Using [skill] to [purpose]`.

## Project map

- `crates/ensiq-core/` — Ensoniq FS + ZuluSCSI library
- `crates/ensiq-cli/` — CLI
- `apps/desktop/` — Tauri UI
- `docs/superpowers/` — designs and plans

## Engineering defaults

- Prefer TDD for core logic; unit-test pure UI math.
- Commit only when the user asks (except when executing an approved SDD plan that includes commit steps — then commit per task).
- Prefer small, reviewable changes.
- UI that looks wired must work, or be labeled stub/disabled.
- Work from `~/Developer/ensoniq-asr-filemanager` (local disk); iCloud copy is backup only.
