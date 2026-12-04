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
| T1 | S2, S5 | inline | measuring | `174e1b4e`, `ed7874ca` |
| T2 | S3, S5 | inline | measuring | `730a6900` (measurement), `503c5257` |
| T3 | S4, S5 | inline | pending | only if T2 pays |
| T4 | S6 | inline | pending | |

## Log

- **L1 (user request, 2026-12-04).** To «Entre 4 y 7 horas. ¿Arranco?» for the specializations, after a fix of the CI:
  «Sí, arreglalo y fusiona con main, luego arranca las especializaciones». CI fixed in `1be012bf` and merged into `main`.
- **L2 (T1).** `174e1b4e`: `Candidates` knows when the statement is prepared whether the query is a lookup by the primary
  key; the cursor looks the row up at its first read. `tests/key_lookup.rs` (then `point_lookup.rs`) compares each
  execution with the same path forced by the test hook, read by read; the five tests pass also on `1be012bf`. Suite 1555
  passed, 0 failed, 38 ignored.
- **L3 (T1 measured).** Windows, bench power plan and performance cores, twelve rounds of base, the same binary (A/A) and
  branch (`work/specialized/rounds.tsv`): W33 2,710.8 → 2,156.4 ns/op (**1.257**, faster in 12 of 12; A/A 0.994), W26 1.016
  (A/A 1.010), W34 0.986 (faster in 3 of 12; A/A 0.998). An earlier run under the Balanced plan is discarded: the machine
  was three times slower than in the morning. Kubuntu, cycles (`work/runner/20261204T115016.310Z-174e1b4ee209-run`): W33
  query 29,676 → 25,577 Mcycles (-13.8 %; A/A 30,086), query/direct 0.634 → **0.723**; W35 unchanged (0.916, 0.914); but
  **W34 24,339 → 26,239 (+7.8 %)**, A/A 24,282, in both rounds: a regression of a load that does not use the lookup.
- **L4 (W34's fix).** `ed7874ca`: each stage of the cursor is read in a function of its own, so that the lookup does not
  weigh on the stream's. Not measured yet.
- **L5 (T2).** `730a6900`: `query_overhead` times `id in ?` with 1, 10 and 100 keys. At reduced scale on Windows, without the
  bench plan, a list of 100 keys gives 0.69 M rows/s and one query per key (W33) 1.31 M: lists cost more per row.
  `503c5257`: the lookup takes also a list of values of the only column of the key. The cursor walks the execution's
  list, already sorted and without repeated values, which `ranges` sorted again encoding two keys per comparison; the
  execution no longer copies the list twice; against the full scan it chooses with the planner's costs, now in functions
  that `choose` shares. Five tests more. `krummi-query` 142 passed.
