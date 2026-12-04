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
| T1 | S2, S5 | inline | done | `174e1b4e`, `ed7874ca`; L3, L6 |
| T2 | S3, S5 | inline | done | `730a6900` (measurement), `503c5257`, `ee8df98b`; L6 |
| T3 | S4, S5 | inline | dropped | not written: the profile leaves it about 1.3 % (L7) |
| T4 | S6 | inline | done | N11 L11, RDD L8 and L12, Codex L10 and L12, [closing report](queries-specialized-report.md) |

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
- **L6 (T1 and T2 measured).** Kubuntu, cycles of the query side in Mcycles
  (`work/runner/20261204T120944.482Z-503c525755cc-run`): the base `1be012bf`, its copy (A/A), `ed7874ca` (T1 and the split
  stages) and `503c5257` (T2), rotated. Means of five rounds: W33 29,837 (A/A 29,909), 25,390, 25,511 (-14.5 %; query/direct
  0.632 → 0.722); W34 25,158 (A/A 24,236), 23,073, 24,231: L3's regression is gone, but the same binary under another name
  differs by 3 to 4 % in every round, so smaller differences of W34 say nothing; W35, two rounds, 183,192 (180,872),
  179,793, 179,977. Lists, three rounds of `ed7874ca` against `503c5257`: 1 key 30,526 → 25,514 (-16.4 %), 10 keys 29,374 →
  20,066 (-31.7 %), 100 keys 29,012 → 19,476 (-32.9 %). With 100 keys, `choose` was 30 % of the cycles before and is gone.
- **L7 (T3 dropped).** In the profile of one-key lists at `ed7874ca`, `choose`, `ranges` and the source are about 10 % of
  30,526 Mcycles over 6 million executions, some 500 cycles each. W34 makes 600,000 executions: about 300 Mcycles of 24,231,
  1.3 %, and 3 % if the whole of `execute` cost nothing. Both are within what W34 varies by the name of the file.
- **L8 (RDD).** `33c6db42..36e3861b`, assess high, lenses reliability, resilience and readability: approved, lineage
  `review-df312bff199009ff`, acknowledged. R4-001 and R3-001 WARNING (keys of variable length and past the maximum, untested):
  the lookup takes only types of a fixed size; pinned by `keys_of_every_kind_are_looked_up` in `ee8df98b`. R2-001 SUGGESTION
  (`Candidates::lookup` repeats the rules of `choose` without saying so): comments in both, in `ee8df98b`. Suite at
  `503c5257`: 1560 passed, 0 failed, 38 ignored.
- **L9 (lists on Windows).** Bench power plan and performance cores, five rounds of `ed7874ca` (split), its copy (A/A) and
  `ee8df98b`, rotated (`work/specialized/lists.tsv`), rows/s: 1 key 318,490 → 407,855 (1.281; A/A 1.008), 10 keys 292,037 →
  621,097 (**2.127**; 0.994), 100 keys 281,731 → 675,448 (**2.397**; 1.008), each better in 5 of 5. W33 468,300 → 454,275
  (0.970, better in 0 of 5; A/A 0.983): T2 costs W33 a little of what T1 gave it.
- **L10 (Codex, round 1).** [Report](../../../docs/reviews/queries-specialized/2026-12-04-code.md) of `1be012bf..6e25051f`:
  `findings`, R1 (major, a key of many columns past the maximum made the lookup fail) and R2 (major, a list ignored a budget
  of planning of zero), both reproduced with a failing test and fixed in `6fc0126b`
  ([resolutions](../../../docs/reviews/queries-specialized/2026-12-04-code-resolutions.md)). `krummi-query` 145 passed.
- **L11 (N11, Kubuntu).** `work/runner/20261204T124212.579Z-29ed3d3e4662-run`, base `1be012bf` against `29ed3d3e` (before the
  Codex fixes). Ten rounds: W33 945.4 → 817.3 ns/op (**1.157**), W34 72.8 → 72.5 (1.004), W35 589.6 → 586.1 (1.006), no round
  slower than the base's slowest. One round of every load, more than 3 % apart besides W33: W1 1.047, W4 0.957, W10 1.055,
  W11 1.037; none runs `crate::query`. Ten rounds of those four and of W33 to W35 with the final code are running.
- **L12 (last reviews).** Suite at `6fc0126b`: 1563 passed, 0 failed, 38 ignored. RDD of `36e3861b` to the logs of `6fc0126b`,
  lenses reliability and resilience: approved, no findings, lineage `review-9692d96f0ef9369c`, acknowledged. Codex, round 2
  ([report](../../../docs/reviews/queries-specialized/2026-12-04-code-02.md)) of `6e25051f..c2b1279b`: `approved`, R1 and R2
  verified resolved.
