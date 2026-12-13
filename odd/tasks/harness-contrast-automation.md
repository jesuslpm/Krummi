# Harness contrast automation

Objective: apply the E1 lessons to the harness contrast design and automate its procedure (one script and one skill).
Branch: `feat/harness-contrast-pilot`. Delivery: `single-pr`, left unmerged. Test runner:
`python -I -m unittest discover -s scripts/harness`. Tooling change: no PRD, so no coverage gate.

## Specs

The lessons are quoted from `docs/methodology/harness-experiments.md`, entry E1, *Lecciones*; the script and skill
from the proposal the user accepted on 2026-12-13 (L1).

- **S1** — Lesson 1: "La adjudicación manual es demasiado cara para el usuario. Debe hacerla un agente sin acceso a la
  clave, que cite evidencia comprobable, y el usuario debe recibir solo un resumen y una decisión."
- **S2** — Lesson 2: "Un caso por variante no separa el efecto del candidato del ruido. Una decisión de adopción
  necesitará varias ejecuciones por caso."
- **S3** — Lesson 3: "Las comprobaciones mecánicas de cada ejecución deben buscar cualquier fallo del entorno, no un
  único mensaje, y los casos no pueden construirse en `/tmp`."
- **S4** — Lesson 4: "La clave no debe mostrarse nunca al orquestador. La debe escribir un script que no la imprima."
- **S5** — Lesson 5: "Volver a revisar rangos antiguos con el harness actual encuentra defectos que se escaparon,
  aunque no se contraste nada." Assumption: an experiment with no candidate runs only variant A, which is that
  re-review (and the variability measurement of the design's next steps).
- **S6** — Proposal: "`scripts/harness/run_experiment.py`" that joins the pilot's ad hoc scripts (run, rerun and
  package) in one script kept in the repository, and "una skill `harness-contrast`" that puts the whole procedure one
  phrase away.
- **S7** — The design (`docs/methodology/harness-contrast.md`) and the experiment log describe the new procedure, and
  the log records what became of E1's open points (the journal defect, `project_doc_max_bytes`) without rewriting E1
  (RR4; the log is append-only).

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S2, S3, S4, S5, S6 | inline (one unit, no parallel unit: no writer reason) | done | see L4 |
| T2 | S1, S6, S7 | inline | pending | |
| T3 | — | inline: checks, RDD review, Codex review | pending | |
| T4 | — | inline: closing report | pending | |

## Log

- **L1** (2026-12-13, user, verbatim): "sí, aplícalas en esa rama" — answering "¿Aplico esas lecciones al diseño y
  construyo `run_experiment.py` y la skill en esa rama?", after the proposal: one script that joins the pilot's ad hoc
  run, rerun and package scripts; a key the script writes and never prints; adjudication by an agent without the key
  that cites checkable evidence, with only a summary and a decision for the user; per-run checks that look for any
  environment failure and cases never built in `/tmp`; a `harness-contrast` skill. Then the branch's Codex review and
  closing report.
- **L2** (2026-12-13) Estimate 1 h 30 min to 3 h; start confirmed, run started 2026-12-13T10:00:35Z (`date -u`). The
  exploration before the estimate was not timed.
- **L3** (2026-12-13) Defaults taken without asking (listed in the closing report):
  - Work folder `~/.cache/krummi-harness/<experiment>/`; the script refuses a folder under `/tmp` and one with less
    than 20 GiB free, since a review's `target/` builds filled 16 GB in E1.
  - The experiment is described by `docs/methodology/harness-experiments/<experiment>/experiment.json` (frozen harness
    commit, optional candidate patch, bench case IDs, runs per variant).
  - Each review runs from a case built just before it, so a rerun always starts from a fresh case.
  - An environment failure is a failed command (non-zero exit) whose output names one (disk full, out of memory, too
    many open files, killed), or a wrapper result of `error`. Plain text is not enough: Krummi's code and tests name
    `DiskFull` and `ENOSPC` themselves.
  - The adjudicator is a Claude subagent (`sonnet`, General delegation), briefed by the skill, writing
    `adjudication.tsv` in the experiment folder; `reveal` joins it with the key only once every report is adjudicated.
- **L4** (2026-12-13) T1: `scripts/harness/run_experiment.py` (prepare, run, status, package, reveal) with
  `test_run_experiment.py`. RED: the 21 new tests failed to import the missing module; GREEN: 34 harness tests pass
  (`python3 -I -m unittest discover -s scripts/harness`). Mutation check of the new tests: ignoring the exit code,
  printing the variant, allowing `/tmp` or tmpfs, keeping abbreviated hashes, no retry, dropping the kill pattern,
  copying nested `[agents]` tables and revealing an incomplete adjudication each fail a test (the abbreviated-hash and
  nested-table cases were added after the first mutation pass missed them). `E1/experiment.json` describes the pilot;
  a real `build_case` call for P2 with the candidate rebuilt the pilot's exact case commits (`8850f9`). Not run end to
  end with Codex: the first experiment run with the script will be the first real use.
