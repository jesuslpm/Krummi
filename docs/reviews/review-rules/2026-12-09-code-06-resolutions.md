# Codex review `-Paths` code review resolutions

Resolutions of [2026-12-09-code-06.md](2026-12-09-code-06.md). Append-only: each update is dated and keeps the
earlier ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-09

Reviewed range `9ef2ea78..783216aa` on `feat/review-rules`. Fix commit: `26816100` (R1, R2).

### R1 — minor: an explicitly empty `-Paths` silently becomes an unrestricted review

- Disposition: fixed.
- Verification: reproduced. `refuses a -Paths that names no path` with `-Paths ''` printed `approved` before the
  fix: `if ($Paths)` reads an empty string as an omitted parameter.
- Fix: the wrapper checks `$PSBoundParameters.ContainsKey('Paths')`, so a bound empty value reaches
  `Resolve-ReviewPaths` and fails with `-Paths names no path.`. The report's probe (`-Paths ''` with
  `-CodexPath __missing_review_probe__`) now prints that message instead of `Codex CLI not found`.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — minor: comma splitting rejects valid Git pathspecs

- Disposition: fixed.
- Verification: reproduced. `limits a code review to the paths given, named in the request` with
  `-Paths ':(top,literal)a.txt,docs'` failed before the fix with Git's `Missing ')' at the end of pathspec magic`.
- Fix: the list is split on a comma only when it is not inside pathspec magic (`,(?![^(]*\))`), and the help says
  so. The report's probe with `:(top,literal).claude/skills/codex-review/SKILL.md` now passes validation and reaches
  CLI discovery.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — minor: new path-validation messages violate the CLI language rule

- Disposition: pending, for the user.
- Evidence: every other message of `Invoke-CodexReview.ps1` is English (`Range '…' must be <base>..<head>.`,
  `File not found`, `A code follow-up needs -FixRange …`, `Codex CLI not found`, and the rest), the wrapper prints
  them in the JSON result the `codex-review` skill reads, and the tests pin them. Translating only the three new
  messages would leave the script in two languages; whether the wrapper's JSON messages count as CLI messages under
  `CLAUDE.md`, and so whether all of them move to Spanish, is the user's decision.
- Status: pending.

Checks: `pwsh -NoProfile -Command "Invoke-Pester .claude/skills/codex-review/scripts/tests"` 24 passed, 0 failed.

Review record: `docs/reviews/review-rules/2026-12-09-code-06.md`, wrapper status `findings` (R1, R2, R3 open; no
open questions), `threadId` `01a25c5e-235e-7421-bdab-a0749962c82d`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.
