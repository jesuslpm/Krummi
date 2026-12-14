# coverage-gate

Objective: a coverage gate that checks an ODD execution document against its PRD before the first code commit:
every acceptance criterion reaches a spec and every spec a task (GAP), and nothing cites what does not exist (DRIFT).
Idea from the *analyze* stage of ASDD ([rsc-harness](https://github.com/ericrisco/rsc-harness)). Tooling, no PRD.
Branch `feat/coverage-gate` from `caa7652e`, delivery `ask-on-risk`, runner
`python3 -m unittest discover -s scripts/docs -p "test_*.py"` (Linux; `python` on Windows). Estimate 1 h to 2 h;
start 2026-12-11 07:52:12 UTC.

## Specs

- **S1** — What the gate is, from the proposal the user accepted («¿Arrancamos con la compuerta de cobertura?», answered
  "SÍ en una nueva rama"): "Compuerta de cobertura antes del código (el *analyze* de ASDD): cruza en los dos
  sentidos los criterios de aceptación del PRD con las tareas del documento ODD: *GAP*, un criterio sin ninguna
  tarea; *DRIFT*, una tarea sin ningún criterio que la justifique."
- **S2** — The check, as the user's question defined it: "La compuerta de cobertura revisa, antes del primer commit de
  código, el documento ODD contra su PRD. Un criterio de aceptación del PRD sin spec, o una spec sin tarea, es un
  GAP; una tarea que cita una spec inexistente, o una spec que cita un criterio que el PRD no tiene, es un DRIFT."
- **S3** — What it does on a finding, chosen by the user: "Bloquea, con excepción (Recommended)": "Termina con
  código 1 y la ejecución no empieza hasta corregir el documento. Un criterio puede excluirse a propósito con una
  línea `Not covered: AC-X — motivo` en el documento ODD; esa exclusión va al informe de cierre."
- **S4** — Where it runs: in the ODD flow of `CLAUDE.md`, after the execution document is written and before the
  first code commit, and again at the close (tasks added during the run), with the exclusions listed in the closing
  report (`closing-report` skill).
- **S5** — Repository rules: CLI messages in Spanish, code and docs in English; tests through the public interface;
  works on Windows (`python`, UTF-8 output on cp1252 consoles, files with a byte order mark), reusing
  `review_patterns.py`'s helpers.

Defaults taken without asking (CLAUDE.md, *Questions first*):

- D1 — The gate reads ODD execution documents only. Vibe coding has no execution document and SDD keeps its own
  artifacts, so neither is checked.
- D2 — The PRD is the first `*.prd.md` named before the document's first `##` heading, as a Markdown link (relative
  to the document) or a code path (relative to the repository root, the form many archived documents use);
  `--prd <path>` overrides it, and a document with neither fails. The gate is for executions that implement a PRD:
  a bug fix whose header only mentions a PRD is not checked.
- D3 — The PRD's criteria are the numbered items `N. **<ID>** — …` of its `## Criterios de aceptación` section (the
  format of every PRD in `docs/prd/`). Criteria inherited from ancestors are not required: a spec may cite them, and
  citing any criterion ID that appears somewhere in the PRD is not DRIFT.
- D4 — A spec is an item `- **S<n>…**` of `## Specs`; it covers the criteria cited in its text, ranges included
  (`AC-Y1–AC-Y7` with the en dash spaced or not, `AC-Y1-AC-Y7`, `AC-Y1 to AC-Y7`, and `AC-Y1 a AC-Y7` as Spanish PRDs
  write them; never an em dash or a spaced hyphen, which separate clauses, L5–L6). A task is a row of `## Tasks` whose
  first cell is `T…`; it covers the specs of its second cell, ranges included. A task whose specs cell is only `—` is
  a process task (checks, review, close) and is not DRIFT; one with other text and no spec is.
- D5 — `Not covered: <criteria> — <reason>` lines may be anywhere in the document; the reason is required. Excluding a
  criterion the PRD does not define, or one a spec also cites, is DRIFT.
- D6 — Exit codes: 0 with no finding, 1 with findings or an unreadable document (each finding on its own line in
  stderr), 2 for bad usage (argparse).
- D7 — A spec that cites no criterion is DRIFT (Codex R1, from S1's "una tarea sin ningún criterio que la justifique"
  and S2's "una spec sin tarea, es un GAP": with both, a spec without criteria cannot be exempt). Process work
  (checks, reviews, docs, close) goes in a task whose specs cell is `—`, not in a spec. Archived documents written
  before the gate are not expected to pass (4 of the 36 that name a PRD do).

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S2, S3, S5 | inline: `scripts/docs/coverage_gate.py` + tests | done | `f9900026`; L3 |
| T2 | S4, S5 | inline: `CLAUDE.md`, `closing-report` skill and template, methodology docs | done | `0db13f27`; L4 |
| T3 | — | close: checks, archived documents as a sample, RDD, Codex review, closing report, archive | done | `3807077f`, `0be1cc01`; L8–L11; [closing report](coverage-gate-report.md) |

## Log

- **L1** (2026-12-11) — User request: "SÍ en una nueva rama", answering «¿Arrancamos con la compuerta de cobertura?»
  after the summary of what was left to adopt from RSC Harness and ASDD. Decision on findings: "Bloquea, con
  excepción (Recommended)". Estimate 1 h to 2 h; the user said "sí, empieza".
- **L2** (2026-12-11) — Exploration before the start: a prototype over the 14 archived executions that link a PRD found
  9 without gaps; the other 5 cite ranges (`AC-Y1–AC-Y7`) the prototype did not expand (D4). Under `python -I` a
  script cannot import its sibling module (`sys.flags.safe_path`), so the gate adds its own folder to `sys.path`.
- **L3** (2026-12-11) — T1 done. `scripts/docs/coverage_gate.py` with 30 tests in `test_coverage_gate.py`: RED (module
  missing, then the two code-path tests), GREEN. `review_patterns.py` gains `use_utf8_output()`, shared by both
  scripts (RR7). Mutation check: 9 mutations of the gate's rules (spec extent, `Not covered` inside a spec, unknown
  criterion, process task, backwards range, excluded and cited, exclusion counting, `-I` import, UTF-8 output) each
  fail at least one test. `scripts/docs` suite: OK. Sample over the 36 archived executions whose header names a PRD:
  10 pass; the rest use conventions this gate replaces (closing task written `all`, tasks `P1`, specs `C1–C8`, PRD
  paths from before the rename to Krummi) or have real gaps, such as `tables-indexes` S5, an instruction of the user
  no task cites. `transfer-background-thread` is a bug fix whose header mentions a PRD in passing (D2).
- **L4** (2026-12-11) — T2 done. The step lives in `CLAUDE.md` (*During the run*, *Coverage gate*): what the
  document cites, when the gate runs, what blocks, the `Not covered` exception, and the second run before the closing
  report. The `closing-report` skill (1.5) reruns it in step 1 and puts its output and exclusions in *Acceptance
  criteria coverage*, as its template says; `AGENTS.md` (Methodology) and `desarrollo-asistido-por-ia.md` (8.2) point to
  the script.
- **L5** (2026-12-11) — RDD review of `caa7652e..818c8808` (lenses readability and reliability, lineage
  `review-442e1bb75f707f6a`): approved and acknowledged, with five advisory findings, all fixed in the T3 fix commit:
  R3-001 WARNING (a spaced em dash between two criteria read as a range, covering the ones between and hiding a real
  GAP: the range separator is now an en dash, spaced or not, a bare hyphen, `to` or `a`); R2-001 WARNING and R3-003
  SUGGESTION (the two `Not covered` errors did not name the document, against `Problem`'s docstring: both now do);
  R2-002 and R3-002 WARNING (the code-path test read a real repository PRD: it now patches `ROOT` to its temporary
  folder). The 5 changed tests fail against `818c8808` and pass after the fix; `scripts/docs` suite 82 tests OK; the
  archived sample still gives 10 of 36.
- **L6** (2026-12-11) — RDD review of `818c8808..e5e81e41` (lens reliability, lineage
  `review-9a966487ae4c707d`): approved and acknowledged, two advisory findings. R3-001 WARNING: the fix also stopped
  reading a spaced hyphen as a range. Kept on purpose and now stated in the docstring and D4: ` - ` separates clauses
  too, and a missed range shows as a GAP the writer fixes with an en dash, while a false range hides a real one.
  R3-002 SUGGESTION: no test of a bare em dash. Both pinned by `test_a_spaced_hyphen_or_a_bare_em_dash_is_not_a_range`.
- **L7** (2026-12-11) — RDD review of `e5e81e41..41ce2147` (lens reliability, lineage `review-2b051afd3011875e`):
  approved and acknowledged with no findings. Every commit of the run has been through RDD.
- **L8** (2026-12-11) — Codex code review, round 1, of `caa7652e..034ab10f`
  ([report](../../../docs/reviews/coverage-gate/2026-12-11-code.md),
  [resolutions](../../../docs/reviews/coverage-gate/2026-12-11-code-resolutions.md)): `findings`, "Changes required.".
  R1 major (a spec citing no criterion passed) → fixed in `a97f3cd3`, default D7; R2 major (a bad task range hidden
  by a valid citation) → fixed in `f93b6be5`; R3 minor (English help) → fixed in `376c0034`. Suite: 86 tests OK.
- **L9** (2026-12-11) — RDD review of `034ab10f..3807077f` (lenses readability and reliability, lineage
  `review-1d7bf3c84adcf07a`): approved and acknowledged with four advisory findings, all addressed in `e0424bd0`.
  R2-001 SUGGESTION: task and spec cells were parsed twice, once dropping the range diagnostics → `cited()` now
  returns IDs and bad ranges from one parse (no output change over the 36 archived documents). R3-001 and R3-002
  WARNING: the guards that keep a lone bad range from also reporting "no cita ninguna spec/ningún criterio" were
  untested → `test_a_bad_range_alone_is_reported_once`; removing either guard fails it. R3-003 SUGGESTION: the help
  test depended on `COLUMNS` → fixed at 200. Suite: 87 tests OK.
- **L10** (2026-12-11) — Codex follow-up, round 2, of `034ab10f..7e309219`
  ([report](../../../docs/reviews/coverage-gate/2026-12-11-code-02.md)): `approved`, R1–R3 verified resolved, no
  regression over 1,152 fixture combinations. The Codex loop ends.
- **L11** (2026-12-11) — RDD review of `3807077f..0be1cc01` (lens reliability, lineage `review-1c845e87b2d3188d`):
  approved and acknowledged with no findings. Every commit of the run has been through RDD.
- **L12** (2026-12-11) — Closed: [closing report](coverage-gate-report.md); 14 findings catalogued in
  `docs/methodology/review-findings.tsv` (every repeated pattern already has a rule). Active time 28 min 48 s
  against an estimate of 1 h to 2 h.
