# Worktree shared Engram project code review resolutions

Resolutions of [2026-12-10-code.md](2026-12-10-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-10

Artifact versions: reviewed range `5fb62693..b8cf3233`; fix commit `0c5b70f0`.

### R1 — major: older supported bases silently create copies without the shared Engram project

Disposition: fixed. Reproduced first with the public interface: the new test `create: a base that does not track
.engram/config.json is refused (S1, Codex R1)` in `scripts/worktree/tests/Test-Worktree.ps1` failed before the fix
(`exit code: expected 1, got 0`, 44 passed, 1 failed). `New-Worktree.ps1` now checks, among the checks that create
nothing, that the base tracks `.engram/config.json` (`git cat-file -e refs/heads/<base>:.engram/config.json`), and
refuses otherwise with `La base '<base>' no tiene .engram/config.json, así que la copia no compartiría el proyecto
Engram de la copia principal. Incorpora main en la base y repite. No se ha creado nada.`, documented in
`docs/worktrees.md` (step 1 and the messages table). After the fix: 45 passed, 0 failed; `git diff --check` clean.

Status: claimed, unverified until a follow-up review.

Review record: [2026-12-10-code.md](2026-12-10-code.md), wrapper status `findings`, `threadId`
`01a25eb3-f316-70a1-9f70-cc412ff9588c`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`.
