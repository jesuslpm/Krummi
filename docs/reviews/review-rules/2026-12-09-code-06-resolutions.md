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

## 2026-12-09 (verification)

Follow-up report: `docs/reviews/review-rules/2026-12-09-code-07.md`, over `783216aa..37e1ae16`. Its verdict:
"findings — R3 remains open (minor); R1 and R2 verified resolved; no new regressions identified."

- R1: "verified resolved".
- R2: "verified resolved".
- R3: "still open; the fix range leaves these messages unchanged". Codex holds that translating the three new
  messages "does not require changing all older errors or making a product decision". It stays pending for the
  user, who decides whether the wrapper's messages, the three new ones or all of them, move to Spanish.

Between the rounds, `37e1ae16` narrowed R2's split to a comma after an open `:(` (RDD `review-7b07c00a86bbff80`:
a comma before a later `)` was not split, as in `docs,x)y`); Codex reviewed it in this follow-up.

Review record: `docs/reviews/review-rules/2026-12-09-code-07.md`, wrapper status `findings` (R3 open; no open
questions), `threadId` `01a25c68-efc2-76a2-bba2-a0134a378b71`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.

## 2026-12-09 (R3, after the user's decision)

Fix commits: `1591738e` (messages), `1f4916b0` (tests of the `approved` and `findings` messages).

### R3 — minor: new path-validation messages violate the CLI language rule

- Disposition: fixed.
- Decision: the user, "Pasa todos los mensajes del wrapper a español". All of the wrapper's messages move to
  Spanish, not only the three new ones, so the script speaks one language.
- Fix: every `throw`, problem and status message of `Invoke-CodexReview.ps1` is Spanish, for example
  `-Paths no indica ninguna ruta.`, `La ruta '../x' debe ser relativa a la raíz del repositorio y estar dentro de
  él.`, `No hay cambios en <range> bajo '<path>'.`, `Ningún hallazgo abierto en el alcance.` and
  `Hallazgos abiertos: <n>.`; the JSON `status` values do not change. The Pester helper decodes the wrapper's
  stdout as UTF-8, the encoding the wrapper sets.
- Verification: RED, 9 tests failed with the Spanish expectations before the fix; GREEN, 24 passed.
- Status: claimed fixed, unverified until a follow-up review.

Checks: `pwsh -NoProfile -Command "Invoke-Pester .claude/skills/codex-review/scripts/tests"` 24 passed, 0 failed.

## 2026-12-09 (verification)

Follow-up report: `docs/reviews/review-rules/2026-12-09-code-08.md`, over `37e1ae16..8779fcce`. Its verdict:
"**approved** — R3 verified resolved; no findings remain open in scope and no correction-caused regressions
identified."

- R1, R2: keep their verified-resolved status from code-07.
- R3: "verified resolved".

The chain is closed.

Review record: `docs/reviews/review-rules/2026-12-09-code-08.md`, wrapper status `approved` (no open findings or
questions), `threadId` `01a25c8a-676e-7e30-8eb9-aef487981329`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.
