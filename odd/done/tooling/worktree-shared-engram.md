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
| T1 | S1–S5 | inline | done (L4) | `b8cf3233` |
| T2 | checks, reviews, closing report, archiving of this execution | inline | done (L5–L10) | `0c5b70f0`, `2a3f360d`, `66effe5d` |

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
- **L5** (2026-12-10) RDD of `5fb62693..b8cf3233` (assess: `medium`, `under_budget`; reviewed as the last slice).
  Lenses readability and reliability; lineage `review-95cd1a4418700220`; result approved, acknowledged
  (`authority: burned`). Five informational findings: R2-001 WARNING (script headers cite the chicago-crime PRD
  whose AC-W6 is superseded): fixed, `WorktreeCommon.psm1` names the replacement. R2-002 SUGGESTION
  (`Get-EngramProjectList` dead): dismissed, still used by `Get-State` and the cleanup (lines 269, 949, 963).
  R2-003 SUGGESTION (Claude memory deletion lost its explicit `-Discard` guard): fixed. R3-001 WARNING (copies made
  before this change keep orphaned `krummi-<n>` projects): documented in `docs/worktrees.md`; the real store has
  `krummi-queries-single-table` (37 obs), left for the user. R3-002 SUGGESTION (plain removal not run with the fake
  Engram): fixed in the AC-W10 test. Fixes in `0c5b70f0`.
- **L6** (2026-12-10) Codex R1 ([report](../../../docs/reviews/worktree-shared-engram/2026-12-10-code.md),
  [resolutions](../../../docs/reviews/worktree-shared-engram/2026-12-10-code-resolutions.md)): `findings`, R1 major
  (a base without `.engram/config.json` creates a copy outside the shared project) → fixed in `0c5b70f0`, test
  first (RED 44/1, GREEN 45/0). Default taken without asking (run rule): refuse such a base rather than write the
  config into the copy, which would leave it dirty. Codex's reproduction folder
  `%LOCALAPPDATA%\Temp\krummi-review-00767a0e` was removed by the parent.
- **L7** (2026-12-10) RDD of `b8cf3233..2a3f360d` (assess: `medium`, `under_budget`; last slice). Lenses
  readability and reliability; lineage `review-d957be86efada8b0`; approved, acknowledged (`authority: burned`).
  Five informational findings: R2-001 WARNING (the module header points at `odd/done/tooling/…`, not there yet):
  dismissed, the archiving step of this run moves the document to that exact path. R2-002 WARNING and R3-001
  SUGGESTION (the `sinconfig` branch is deleted outside `finally`): fixed. R2-003 SUGGESTION (`$engramConfig`
  names a probe): renamed `$baseHasEngramConfig`. R3-002 SUGGESTION (the `-Discard` guard of the Claude memory
  is not asserted): dismissed, `Test-Worktree.ps1:686` asserts a plain removal keeps it and `:736` that a discard
  deletes it. Suite after the fixes: 45 passed, 0 failed.
- **L8** (2026-12-10) RDD of `2a3f360d..66effe5d` (assess: `medium`, `under_budget`; last slice). Lens
  reliability; lineage `review-a3d903332ea9c0b5`; approved with no findings, acknowledged (`authority: burned`).
- **L9** (2026-12-10) Codex R2, follow-up ([report](../../../docs/reviews/worktree-shared-engram/2026-12-10-code-02.md)):
  `approved`, R1 verified resolved, no regressions. The loop ends after two rounds.
- **L10** (2026-12-10) Closing: [closing report](worktree-shared-engram-report.md); 10 catalog rows in
  `docs/methodology/review-findings.tsv` (`review_patterns.py check`: valid, 1473 findings); every repeated
  pattern already has a rule. Active time 29 min 18 s against an estimate of 45 min – 1 h 30 min.
