# Coverage gate code review resolutions

Resolutions of [2026-12-11-code.md](2026-12-11-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-11

Reviewed range `caa7652e..034ab10f`. Fix commits: `376c0034` (R3), `f93b6be5` (R2), `a97f3cd3` (R1).

### R1 — major: Tasks can pass without any criterion justifying their spec

- Disposition: fixed.
- Fix: `a97f3cd3`. A spec that cites no criterion is reported as `DRIFT: la spec S<n> no cita ningún criterio del
  PRD.` (unless it already reports a bad range). Process work (checks, reviews, docs, close) goes in a task whose
  specs cell is `—`, not in a spec. The rule follows the run's specs: S1 asks for "*DRIFT*, una tarea sin ningún
  criterio que la justifique", and S2 makes "una spec sin tarea" a GAP, so a spec without criteria cannot be exempt.
  Recorded as default D7 in `odd/tasks/coverage-gate.md`. `CLAUDE.md` and `desarrollo-asistido-por-ia.md` §8.2 list
  the new DRIFT.
- Evidence: `test_spec_citing_no_criterion_is_drift` reproduces the report's scenario through the CLI (exit 1, only
  that line in stderr); `test_each_finding_is_reported_in_order` pins its place in the output. Against `034ab10f`
  the first fails (exit 0). Side effect, accepted: of the 36 archived execution documents that name a PRD, 10 passed
  before the fix and 4 after. The other six have process, documentation or decision specs with no criterion; they
  were written before the gate existed and are not checked.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: Invalid task ranges disappear when another valid citation remains

- Disposition: fixed.
- Fix: `f93b6be5`. Task cells now report each invalid range (`DRIFT: la tarea T<n> cita el rango no válido …`), as
  spec texts and exclusions already did, whatever else the cell cites. A cell with only a bad range reports the
  range and not also "no cita ninguna spec".
- Evidence: `test_a_bad_task_range_is_drift_beside_a_valid_citation` (`S1, S9–S2`: exit 1, only the range line);
  it fails against `034ab10f` (exit 0).
- Status: claimed fixed, unverified until a follow-up review.

### R3 — minor: The new CLI help is authored in English

- Disposition: fixed.
- Fix: `376c0034`. The parser description and both argument helps are Spanish.
- Evidence: `test_help_is_in_spanish` runs `--help` with `python -I` and checks the three texts; it fails against
  `034ab10f`.
- Status: claimed fixed, unverified until a follow-up review.

### Checks after the fixes

- `python3 -m unittest discover -s scripts/docs -p 'test_*.py'`: 86 tests OK.
- `python3 -m unittest discover -s .claude/skills/closing-report/scripts -p 'test_*.py'`: OK.
- No Rust file changed, so the cargo checks do not apply.

Review record: `docs/reviews/coverage-gate/2026-12-11-code.md`, wrapper status `findings` ("Changes required."),
`threadId` `01a2641f-ae28-7040-8bc7-2ab19eb69727`; telemetry: coordinator gpt-6.1-sol / high, reviewer
`krummi-review` gpt-6.1-sol / high.

## 2026-12-11 (verification)

Follow-up [2026-12-11-code-02.md](2026-12-11-code-02.md) of the fixes in `034ab10f..7e309219`, including the
citation-parser refactor `e0424bd0` that followed the RDD review. Verdict: "Approved for the requested follow-up
scope. R1, R2 and R3 are verified resolved; no findings or product questions remain open in scope."

- R1: "verified resolved".
- R2: "verified resolved".
- R3: "verified resolved".
- Regressions: "Findings, successful reports and `Problem` errors were identical" over 1,152 fixture combinations
  between `3807077f` and the reviewed head.

Review record: `docs/reviews/coverage-gate/2026-12-11-code-02.md`, wrapper status `approved`, `threadId`
`01a2642a-fac6-7a31-a7f5-c61d38a72d7d`; telemetry: coordinator gpt-6.1-sol / high, reviewer `krummi-review`
gpt-6.1-sol / high.
