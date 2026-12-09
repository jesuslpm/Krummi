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

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1, S4 | delegated: 4 parallel read-only extraction workers into scratch (writer reason: parallel independent units, ~860 findings), then normalization | in progress | |
| T2 | S1 | inline: `review_patterns.py` + tests | pending | |
| T3 | S1, S2 | inline: `review-rules.md`, links from `CLAUDE.md` and `AGENTS.md` | pending | |
| T4 | S1 | inline: recurring step in the `closing-report` skill | pending | |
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
