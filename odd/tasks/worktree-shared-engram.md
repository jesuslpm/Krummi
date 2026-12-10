# Worktree shared Engram project — execution document

Objective: worktree copies use the main copy's Engram project `krummi` instead of their own `krummi-<n>`, so the
tracked `.engram/config.json` stays clean in a copy and its memories reach the git export after the merge. Branch
`feat/worktree-shared-engram` from `main` at `5fb62693`. Tooling only, no PRD (`CLAUDE.md`). Tests:
`scripts/worktree/tests/Test-Worktree.ps1`. Estimate: 45 min – 1 h 30 min; start 2026-12-10 06:36:30 +0000.

## Specs

- **S1** — Creating a copy does not touch `.engram/config.json`: the copy keeps the tracked file with
  `"project_name": "krummi"` and its git status is clean (L1, L2). Creation no longer needs or queries Engram.
- **S2** — A memory saved in a copy is stored in the project `krummi`, visible from the main copy and from other
  copies (L2). This replaces AC-W6 of the chicago-crime worktrees PRD (one Engram project per copy), by the user's
  decision (L2).
- **S3** — Removing or discarding a copy, and discarding a rehearsal, delete no Engram project and never touch the
  memories of `krummi`; they no longer need or query Engram (L2). The memories of a discarded experiment stay in
  `krummi` (accepted cost, L2).
- **S4** — The listing drops its Engram project column (L2).
- **S5** — `.gitignore` tracks `.engram/config.json` with the chunks and the manifest; the docs (`docs/worktrees.md`,
  `docs/methodology/prompts-worktrees.md`, the `worktree` skill) describe the shared project.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1–S5 | inline | done (L4) | (this commit) |
| T2 | checks, reviews, closing report, archiving of this execution | inline | pending | |

## Log

- **L1** (2026-12-10, user, verbatim): "Cual es el problema con "Queda pendiente, por fuera de lo que pediste: desde
  el commit cfef9095, .engram/config.json está versionado con krummi""
- **L2** (2026-12-10, user, verbatim): "y no sería mejor no tocar .engram/config.json que siga diciendo krummi en los
  worktrees?" — after the trade-offs (memories of discarded experiments stay in `krummi`; copies see each other's
  memories): "sí, impleméntalo".
- **L3** (2026-12-10) Probe in a throwaway Engram store: `engram sync --import` in a git worktree of a repository
  whose chunks were already imported from the main copy says `No new chunks to import`, and a memory saved in the
  copy goes to project `krummi`. Sharing the project therefore does not duplicate memories when the Engram plugin
  auto-imports at session start in a copy.
- **L4** (2026-12-10) T1. RED: `Test-Worktree.ps1` 34 passed, 10 failed (the copy's config said
  `krummi-<n>`, the listing kept the Engram column, creation queried Engram, the editor step was not reached).
  GREEN: 44 passed, 0 failed. The failing-step test now fails the editor step (`code.cmd` fake), since the
  Engram step is gone. `.gitignore` also tracks `.engram/config.json` (`!.engram/config.json`), so a fixture or
  a fresh clone carries it. No Rust changed: the cargo checks do not apply.
