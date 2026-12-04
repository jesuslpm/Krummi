# queries-specialized

Objective: give the reads by the primary key code of their own, shape by shape, where it pays: `id = ?`, then
`id in (...)`, then a range. Branch `feat/queries-single-table`, base `1be012bf`, delivery `ask-on-risk`, runner
`cargo test --workspace`; measurements on Kubuntu (`scripts/runner/Invoke-Linux.ps1`) and Windows. No PRD: optimization
with no product change. Estimate 4 to 7 h; start 2026-12-04 10:20:43 UTC.

## Specs

- **S1 (the idea).** User: «Yo creo que debería hacerse para cada caso concreto id = ?, id IN (...) y rango. No una cosa
  que sirva para todo, la especialización es optimización. Habría que medirlo, pero es una idea.» Each shape is decided
  once, when the statement is prepared, and measured on its own; it stays only if it improves beyond the noise.
- **S2 (`id = ?`).** A filter that is exactly an equality on every column of the primary key looks its row up without the
  list of keys and bounds, the choice of path and the source that walks the list.
- **S3 (`id in (...)`).** The same for a list on a primary key of one column. It needs a measurement first: lists of 1, 10
  and 100 keys in `query_overhead`.
- **S4 (range).** The same for a range of the primary key. Expected gain small: an execution's fixed cost is shared by
  its rows, and a loop of its own without the call per row made W34 1 to 2 % slower (queries-performance, T3).
- **S5 (nothing visible changes).** Rows, order, errors and their order (CU14), limits, cancellation (CU16, CF4), rows
  examined (CF3), and the paths the planner considers and its test hook; any other shape keeps the general path.
- **S6 (evidence and closing).** Cycles and N11 against `1be012bf` with an A/A of the base; `CLAUDE.md` checks, RDD, Codex,
  closing report.

Out of scope: a reusable execution (`sqlite3_reset`), discarded with the user; indexes, unions and intersections; the
planner's costs (queued apart); any change of the API.

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S2, S5 | inline | in progress | |
| T2 | S3, S5 | inline | pending | only if T1 pays |
| T3 | S4, S5 | inline | pending | only if T2 pays |
| T4 | S6 | inline | pending | |

## Log

- **L1 (user request, 2026-12-04).** To «Entre 4 y 7 horas. ¿Arranco?» for the specializations, after a fix of the CI:
  «Sí, arreglalo y fusiona con main, luego arranca las especializaciones». CI fixed in `1be012bf` and merged into `main`.
