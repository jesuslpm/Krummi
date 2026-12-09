# Repeated review findings → rules — ODD execution document

Objective: turn review findings that repeat across features into written rules that Claude applies when writing
and Codex when reviewing, and keep that loop running at the close of every run. Tooling and methodology only, no
product change (no PRD). Idea taken from the ASDD learning stage of rsc-harness ("repeated finding → rule").
Branch: `feat/review-rules`, on the Linux machine. Delivery: one commit per task on the branch; no merge, no push.
Test runner: `python3 -m unittest discover -s scripts/docs`.
Estimate: 1 h 30 min – 2 h 30 min. Real start: 2026-12-09 09:34:52 +0000.

## Specs

- **S1** — Scope, chosen by the user: "Análisis + paso fijo (Recommended)": "Clasifico ahora los hallazgos
  históricos, saco los patrones repetidos y propongo reglas. Además, añado un paso al cierre de cada ejecución
  que clasifica los hallazgos nuevos y avisa cuando uno se repite. Es el bucle completo."
- **S2** — Where the rules live, chosen by the user: "Doc compartido (Recommended)": "Un fichero propio, p. ej.
  docs/methodology/review-rules.md, enlazado desde CLAUDE.md y AGENTS.md. Lo ven los dos agentes, CLAUDE.md no
  crece y cada regla lleva su evidencia (qué hallazgos la originaron)."
- **S3** — Machine, chosen by the user: "Aquí, en una rama (Recommended)": "Trabajo en una rama local, por
  ejemplo feat/review-rules, sin fusionar ni hacer push."
- **S4** — Sources (from the proposal the user accepted): the Codex findings in `docs/reviews/` with their
  dispositions in `*-resolutions.md`, and the RDD findings recorded in the execution documents (`odd/done/`) and
  vibe-coding reports (`docs/reports/`).

## Defaults taken

- A pattern counts as repeated when it appears in **3 or more distinct features** (taken before the start and
  told to the user).
- The recurring step lives in the `closing-report` skill, because the close is where every finding of the run
  (RDD and Codex) is already recorded.
- The user approves the rules by reviewing the branch; nothing is merged.
- Catalog: `docs/methodology/review-findings.tsv`, one row per finding, with a canonical `pattern` tag; the script
  `scripts/docs/review_patterns.py` counts distinct features per pattern and marks which ones a rule covers.
- Residual patterns (`misc-<area>`) and findings dismissed with evidence stay in the catalog but do not count
  toward a repeated pattern: neither is a mistake a rule can prevent (L6).
- Several patterns share one rule, so the rules stay few enough to read before every change: 80 repeated
  patterns, 19 rules (L7).

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1, S4 | delegated: 4 parallel read-only extraction workers into scratch (writer reason: parallel independent units, ~860 findings), then one normalization worker | done | see L8 |
| T2 | S1 | inline: `review_patterns.py` + tests | done | `bb58e74`, see L8 |
| T3 | S1, S2 | inline: `review-rules.md`, links from `CLAUDE.md` and `AGENTS.md` | done | see L8 |
| T4 | S1 | inline: recurring step in the `closing-report` skill | done | `a656e7c` |
| T5 | — | close: checks, RDD, Codex review, closing report, archive | pending | |

## Log

- **L1** (2026-12-09) — User request, verbatim: "empieza por el bucle de hallazgos repetidos → reglas". Answers
  recorded in S1–S3. Estimate given: "Entre 1 h 30 min y 2 h 30 min."; start confirmed: "sí, empieza".
- **L2** (2026-12-09) — The phase log starts at the confirmed start: the exploration before it (reading
  rsc-harness and ASDD, counting the sources) was not marked and is not measured.
- **L3** (2026-12-09) — Source sizes: 244 Codex reports with findings (165 code, 79 PRD), 644 finding anchors
  (427 code, 217 PRD), including follow-up reports; 71 execution documents and 20 `docs/reports/` files for RDD.
  Extraction split into four workers (code reviews in two halves by folder, PRD reviews, RDD) with one shared
  brief and a fixed area list, so their pattern tags can be merged.
- **L4** (2026-12-09) — T2 done: `review_patterns.py` with 11 tests, RED (module missing) then GREEN; suite
  `scripts/docs` 36 tests OK (`bb58e74`). T4 done: step 4 in `closing-report`, *Repeated findings* section in
  the template, later steps renumbered and the CLAUDE.md "step 6" reference updated (`a656e7c`).
- **L5** (2026-12-09) — Codex extraction: 264 findings (code A 93, code B 75, PRD 96) out of 644 anchors; the
  rest are follow-up restatements, counted once. Severities `major`/`minor` (Codex's own words, used by the PRD
  worker) mapped to `high`/`low` as the code workers did. 175 distinct tags, mostly single: they need a
  normalization pass into canonical patterns before counting.
- **L6** (2026-12-09) — RDD extraction: 1018 findings from 77 execution documents and reports. Normalization
  (one worker) merged both sources into 1282 rows and 95 tags: 82 specific patterns in 3+ features, 11 residual
  `misc-*` tags (106 rows), 2 below the threshold. One feature rename (RDD `table-projection` → Codex
  `tables-projection`). `misc-correctness` alone reached 23 features, so `report` now skips `misc-*` and
  `dismissed` rows (158 dismissed): test first (RED: listed), then GREEN. With them out, 80 repeated patterns.
- **L7** (2026-12-09) — Rules: 19 (`RR1`–`RR19`), every repeated pattern covered (`report` shows no `—`).
  Writing them exposed a bug: a `- Patterns:` line wrapped onto a second line lost its continuation (20 patterns
  showed `—`). Test first (RED), fixed, GREEN; suite `scripts/docs` 38 tests OK. A draft `RR20` for
  `reviewer-context-gap` was dropped: all its findings were dismissed, so by L6 it has no evidence. Evidence
  lines generated from the catalog by a scratch script (counts without dismissed and residual rows, one Codex
  and one RDD example by severity). Spot check of every example's summary: one misclassified row
  (`fork-safe-lock` "cleanup was tested only through a helper", `duplicated-logic` → `weak-test-assertion`)
  fixed. Summaries of some RDD rows are vague, so a few classifications are approximate; the catalog is meant
  to be corrected as runs add to it.
- **L8** (2026-12-09) — Checks: catalog refs all point to existing files; `move_docs.py check` lists the same 159
  broken links as before the change (pre-existing chicago-crime references), only shifted lines.
