# Single-table query performance review resolutions

Resolutions of [2026-11-30-code.md](2026-11-30-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it. Execution:
[queries-optimization.md](../../../odd/done/queries/queries-optimization.md) (log L4 to L10).

## 2026-11-30

Artifact versions: branch `feat/queries-single-table`, base `83e6bd7a`; the only optimization kept is in
`17dbbc9b` and `38a5b28e`, with tests in `0358d23f`, `7a561719` and `40fe96b2`.

Method of every figure below: Kubuntu, `perf record -e cycles:u -c 1000000 --call-graph fp` of `query_overhead
--completa --solo <load>`, samples counted inside each side's closure, one sample per million user cycles. Base and
branch built side by side from `git archive` and alternated in one runner session. Throughput of single runs was not
used: W27, unchanged, varied from 20.4 to 24.8 M rows/s between runs with the governor at `powersave`.

### R1 — Bind the table projection once per result-row view

- Disposition: dismissed with evidence.
- Evidence: implemented in `7e38f374` (the `Row` held a `ProjectedRow` bound once in `Batch::row`, the predicate
  too). W34's query side took 75,922 to 78,626 Mcycles in 3 runs against 67,234 to 67,907 at the base, the direct
  side 22,926 to 27,930 against 21,913 to 22,761 (`work/runner/20261130T061132.943Z-83e6bd7a7a51-run`,
  `work/runner/20261130T061314.187Z-7e38f3743bc4-run`): about +15 %. The binding moved to `Columns::view` (2,687
  samples) and each value became a call of `ProjectedRow::value` (10,071) from `Row::value` (16,631), where the base
  inlined bind and read into one `Columns::value` (11,277). Forcing the inlining (`7e8023e2`) still gave +5,927
  (`work/runner/20261130T061758.936Z-7e8023e29c98-run`). Reverted in `5f1b90d6`. The binding is cheap; the cost of
  reading a column is building, matching and dropping its `Value`.
- Status: dismissed, unverified until a follow-up review.

### R2 — Remove the singleton value vector from primary-key equality planning

- Disposition: dismissed with evidence.
- Evidence: implemented in `a876ef24` (the converted scalar moved into the prefix, with the same size and count
  checks). W33's query side, 5 alternating rounds: median 52,223 Mcycles at `38a5b28e`, 52,042 with the change
  (−0.3 %), within the rounds' spread of 51,517 to 54,034 (`work/runner/20261130T065209.890Z-a876ef24d237-run`).
  Reverted in `0661ebda`: no gain above noise for more code.
- Status: dismissed, unverified until a follow-up review.

### R3 — Reuse the covering index's immutable entry layout

- Disposition: not addressed (out of the run's scope, `odd/done/queries/queries-optimization.md`, Specs).
- Status: open.

### R4 — Fill exact primary-key range batches directly

- Disposition: fixed.
- Fix: `17dbbc9b` and `38a5b28e`. `Source::next_into` reads each row of a stream in its place in the batch: into
  the row the previous batch left there, whose key and bytes a current-version row with a one-column key of the same
  reader takes (`Reader::decode_into`, now on a `&mut TableRow` and checking the reader), or into an empty place, so
  that no row moves through `Option`s and the vector's push. Table scans give `RefillRows::refill` from either end;
  the public `next_row` lends through the same path. Other shapes, compound keys, older versions and other stages
  keep their full decode. Tests: `a_batch_read_into_the_previous_one_gives_every_row_of_every_schema_version`,
  `a_batch_read_into_the_previous_one_gives_the_rows_of_a_compound_key`,
  `a_batch_read_into_the_previous_one_gives_the_rows_of_every_keyed_path`.
- Measured: W34's query side 40,994 → 37,713 Mcycles (median of 3 rounds, −8.0 %), query/direct 0.347 → 0.375; W27
  unchanged; W33 and the `ix_n` queries within noise (`work/runner/20261130T065903.564Z-0661ebda554c-run`). It does
  not reach CU22's 0.80 for W34.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — Reduce the cost of validating small schemas on fresh reads

- Disposition: not addressed (out of the run's scope).
- Status: open.

### R6 — Reuse ranges when the first candidate still needs costing

- Disposition: not addressed (out of the run's scope).
- Status: open.

### Open product questions 1 and 2

- Disposition: pending, for the user after the run. Measured context for both: of W34's 44,553 Mcycles over W27 at
  the base, about 22,000 are reading each column as a `Value` (dispatch, decoding, UTF-8 check, dropping it), which
  only typed accessors on query rows would avoid (`work/runner/20261130T061550.151Z-83e6bd7a7a51-run`).

## 2026-11-30 (verification)

- Review record: [2026-11-30-code-02.md](2026-11-30-code-02.md), code review of `83e6bd7a..d6ea3cf0`, wrapper status
  `approved`, thread `01a22bc1-42cf-7cc1-9ad0-0758dcf8689d`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
  `krummi-review` `gpt-6.1-sol` / `high`.
- Outcome quoted from the report: "No introduced defects found. There are no open defect findings in the requested
  scope." R1: "Verified that the proposed implementation was reverted (`5f1b90d6`)." R2: "Verified that the
  singleton-prefix implementation was reverted (`0661ebda`)." R4: "Verified implemented by `17dbbc9b` and
  `38a5b28e`, with the public lending-path adjustment in `e0480dcd` and added regression coverage. This verifies the
  implementation and its correctness evidence, not a new performance result for the final head." R3, R5, R6:
  "Outside the requested implementation scope". Verdict: Approved.
