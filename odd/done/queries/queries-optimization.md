# Query optimization: lent, typed rows and cheaper executions

Objective: close the gap of the single-table queries to their direct operations (W34/W27 at 0.33, W33/W26 at 0.62)
with no change of product behavior. Branch `feat/queries-single-table`, base `83e6bd7a`. Delivery `ask-on-risk`.
Runner: `cargo test --workspace`; measurements with `query_overhead` on Kubuntu. No PRD: optimization with no product
change (CLAUDE.md). Estimate 6–9 h; start 2026-11-30 05:58:41 (`date`).

## Specs

- **S1 (R1).** "Let the query result-row view hold the table projection bound to its raw row and reuse it across
  `value(at)` calls." (Codex, docs/reviews/queries-optimization/2026-11-30-code.md#R1). Values, column order,
  lifetimes (`Value<'c>`), older row layouts, schema-mismatch fallback and the entry, owned and aggregate rows keep
  their behavior.
- **S2 (R4).** "Add a query-internal fill operation for ordered, exact primary-key streams that writes directly into
  the cursor's batch and falls back for other shapes." (#R4). Every row of a batch stays readable at once; LIMIT,
  OFFSET, reverse ranges, examined-row counts, cancellation, deadline and budget precedence, and all-or-error
  batches keep their behavior; W27 and W32 keep their entry points.
- **S3 (W33).** "más el desglose del 17,6 % de W33": reduce the fixed cost of each execution (`Statement::execute`,
  ~211 ns of the 456 ns W33 spends over W26), including R2 ("Move the converted scalar straight into the single
  prefix after the existing size and exactness checks.") where it pays.
- **S4.** "medidas contra W27": each task measured on Kubuntu with `query_overhead --completa` against its direct
  operation; no regression of W1–W32 (N11 method, `scripts/bench/ab_loads.py`).
- **S5.** RDD on each work-unit commit; Codex cross review of the whole range at the end; closing report.

Out of scope: the two product questions of the Codex report (a text-bytes accessor; choosing `ix_n` without costing
it), R3, R5, R6, compiling queries to machine code.

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S1, S4 | inline | dropped (L4) | `7e38f374`, `7e8023e2` reverted in `5f1b90d6`; `41fda32c` reverted in `afb44748` |
| T2 | S2, S4 | inline | done | `17dbbc9b`, `38a5b28e`, test `0358d23f` (L7, L9) |
| T3 | S3, S4 | inline | dropped (L8) | R2 `a876ef24` reverted in `0661ebda` |
| T4 | S4, S5 | inline | done | `e0480dcd` (L11), RDD and Codex (L10–L12) |

Route: inline; the tasks share `cursor.rs`/`exec.rs` and depend on each other, so no Writer trigger holds.

## Log

- **L1 (2026-11-30, user).** «Sí, commiteá el informe y arrancá», answering: "una corrida ODD sin PRD, porque es
  optimización sin cambio de producto: R1 y R4 rediseñadas como una sola entrega de filas prestadas y tipadas,
  medidas contra W27, más el desglose del 17,6 % de W33. ¿Arranco con eso?". Estimate «Sí, arrancá» at 05:58:41.
- **L2.** Report committed in `83e6bd7a`. W33 breakdown from Codex's stacks (`work/runner/20261130T054243.135Z-3bd363d53420-run/stacks-W33.gz`):
  `get_row` ~680 ns on both sides; extra 456 ns = row reading through `Row::value` +127, `Statement::execute` ~211
  (choose 53, source 23, open 14, memmove 22, run self 62, `Cursor::new` 10), rest of the batch ~79, `Args::set` ~18,
  drops ~16. CU22's 0.80 needs −271 ns.
- **L3.** Exploration map (explorer): `Row` borrows `&RawRow`; bind once per `Row` fits (`Row::value` already returns
  `Value<'c>`); `ProjectedRow` cannot live in the batch's `Vec` (self-referential). `next_row`/`decode_into` lend one
  slot and are not reachable through `TableAccess::range` (`Box<dyn Iterator>`); reverse has no lending path.
- **L4 (T1, R1 dropped by measurement).** `query_overhead --completa` on Kubuntu (governor `powersave`) varies too
  much to see a few percent: W27, unchanged, gave 20.4 to 24.8 M rows/s between runs
  (`work/runner/20261130T060627.362Z-83e6bd7a7a51-run`, `work/runner/20261130T060826.234Z-7e38f3743bc4-run`). Method from
  here on: `perf record -e cycles:u -c 1000000 --call-graph fp`, samples counted inside each side's closure (W34
  direct `closure#7`, query `closure#8`), one sample per million cycles. Binding once per `Row` (`7e38f374`): W34
  query 75,922 to 78,626 Mcycles against 67,234 to 67,907 at the base, W27 21,913 to 27,930
  (`work/runner/20261130T061132.943Z-83e6bd7a7a51-run`, `work/runner/20261130T061314.187Z-7e38f3743bc4-run`): +15 %.
  The binding moved to `Columns::view` (2,687) and each value became a call of `ProjectedRow::value` (10,071) out of
  `Row::value` (16,631); inlining it (`7e8023e2`) still gave +5,927 (`work/runner/20261130T061758.936Z-7e8023e29c98-run`).
  Reverted in `5f1b90d6`. Inlining the public accessors of `Batch` and `Row` (`41fda32c`): −237 of 68,142 with the
  direct side at −1,016, noise (`work/runner/20261130T061911.880Z-41fda32c418e-run`); reverted in `afb44748`.
  Default taken: R1's premise (re-binding is costly) does not hold; binding is cheap, the cost is the `Value` of each
  column.
- **L5 (W34 against W27 at the base, `work/runner/20261130T061550.151Z-83e6bd7a7a51-run`).** Query 68,142 Mcycles,
  direct 23,589. Reading each column as a `Value` (dispatch, decoding, UTF-8, dropping the `Value`) ~+22,000;
  delivering the rows (`next_batch`, `KeyedScan`, decoding and moving each `TableRow` of ~100 bytes, `memmove` ~4 %)
  ~+18,400. 0.80 needs the query at ~29,500: about half of the gap is the public API's dynamic `Value` per column.
- **L6 (T2).** `17dbbc9b`: `Source::next_into` reads a stream's row into the row at its place in the previous batch
  (`Reader::decode_into` on a `&mut TableRow`, with the reader's identity checked); scans give `RefillRows::refill`
  from either end. New test `a_batch_read_into_the_previous_one_gives_every_row_of_every_schema_version` (two schema
  versions alternating in key order, a filter, an offset, both ends, batches of 1, 2, 3, 7, 64, and the full scan);
  removing `*row_bytes = bytes` in `decode_into` makes it fail. W34: −3,175 Mcycles, direct −798
  (`work/runner/20261130T063023.927Z-17dbbc9bee05-run`): W34's 100-row ranges fit in one batch of a new cursor, so
  there is no previous row to read into. `38a5b28e`: a new row is read into an empty place pushed into the batch,
  without moving it through `Option`s; one run gave +1,302, direct +486
  (`work/runner/20261130T063520.806Z-38a5b28e5afc-run`), with `Columns::value`, unchanged, at +5,177: single runs
  are within noise. Workspace suite at `17dbbc9b`: 1 failure, `ac_js11_7_a_million_properties_take_at_most_20_times_a_hundred_thousand`
  (a timing ratio of the JSON reader, not reached by the change), which passes alone (2 passed). Next: A/B of base
  and branch alternating in one runner session (`git archive` of the base, as N11 did), 4 rounds of W34 and W33.
- **L7 (T2, A/B in one runner session).** Base `83e6bd7a` and branch built from `git archive` side by side
  (scratch script `ab_cycles.sh`), alternating, `--repeticiones 10`: W34 query 66,248 to 68,683 Mcycles at the base
  against 61,423 to 62,644 on the branch in each of 4 rounds (−7.9 %), W27 22,259 to 24,543 against 22,441 to 23,360;
  W33 query/direct 1.64 against 1.62, noise (`work/runner/20261130T063716.341Z-38a5b28e5afc-run`).
- **L8 (T3).** W33's fixed cost of each execution is spread: allocations 2.4 % of its samples (~29 ns), the plan
  cache's mutex and `Arc`s (`statement.rs:473`, `sync.rs`) ~0.75 % of the process, moving the chosen plan
  (`statement.rs:418`) and the budgets (`statement.rs:57`) under 0.3 % each
  (`work/runner/20261130T064748.931Z-38a5b28e5afc-run/lines.txt`). R2 (`a876ef24`, the scalar moved into the
  prefix): W33 median 52,223 to 52,042 Mcycles over 5 rounds, −0.3 %, noise
  (`work/runner/20261130T065209.890Z-a876ef24d237-run`); reverted in `0661ebda`. Default taken: no change of
  `Statement::run` without a lever above noise; CU22 for W33 needs about −12,400 Mcycles of ~21,000 over W26.
- **L9 (T4).** Final A/B, 3 rounds, `--repeticiones 6`, medians base → branch
  (`work/runner/20261130T065903.564Z-0661ebda554c-run`): W34 query 40,994 → 37,713 (−8.0 %), query/direct 0.347 →
  0.375; W33 31,311 → 31,119, 0.598 → 0.605 (noise); W35 query/direct 0.835 → 0.853 (direct side 167,726 to 191,369,
  noisy); covered 42,579 → 42,485; estimated 70,494 → 68,247 (rounds ±6 %); estimated with a new read 114,219 →
  113,920. Workspace suite at `0661ebda`: 1523 passed, 0 failed, 38 ignored. Independent verifier (Risk: item 3,
  shared scan code under the public `next_row`): S2 met, no blocker; minor: no test pinned the fallback of a
  compound key read into the previous batch, now `a_batch_read_into_the_previous_one_gives_the_rows_of_a_compound_key`
  (`0358d23f`); advisory: an empty place can stay in the batch on an error, cleared by the error path. RDD of the
  run's range assessed `high` with item 3 escalated.
- **L10 (RDD reviews).** (1) `83e6bd7a..6ce0dda7`, lenses risk, resilience, reliability, item 3 escalated (shared scan
  code under the public `next_row`): approved, lineage `review-9b788201c369a3d8`. Findings: R3-stream-error-stale-slots
  (WARNING, informational) — dismissed: any `fill` error clears the rows and sets `Failed` at once
  (`crates/krummi/src/query/cursor.rs:220-223`), and `crates/krummi-query/tests/execution.rs:101-104` fails a later
  batch of a stream; R3-keyed-point-and-index-reuse-untested (SUGGESTION) — fixed by
  `a_batch_read_into_the_previous_one_gives_the_rows_of_every_keyed_path` (`7a561719`). (2) `6ce0dda7..7a561719`,
  lens reliability: approved, lineage `review-8ca7a931dd89c4a3`; R3-missing-and-null-keys and R3-shadowed-path
  (SUGGESTION) — fixed in `40fe96b2`. (3) `7a561719..40fe96b2`, lens reliability: approved, lineage
  `review-23152de3d5e89730`; R3-001 (SUGGESTION: the test does not assert that its chosen keys have a null `name`) —
  left as a follow-up.
- **L11 (N11 and its fix).** N11 on Kubuntu, base `83e6bd7a` against `0358d23f`
  (`work/runner/20261130T072328.722Z-0358d23f7335-run`): one round of W1–W32 (`ab-all.md`), all within ±3 % but W1
  0.828, W4 1.054, W7 1.130, W8 1.058, W18 1.063, W31 0.956 and W32 0.905; five rounds of W23–W32
  (`ab-w23-w32.md`): W31 0.951 and W32 0.979 with the branch slower than the base's slowest round in 4 of 5, W27 0.974.
  Cause: the public `next_row` took a scan's first row from `Scan::row` and moved it through `Option<Result<…>>`
  into its place, where the base decoded it there; W31 looks up one row per scan. Fix `e0480dcd`: `Scan::refill`
  decodes into a `Slot`, a `TableRow` read before or the scan's `Option` for its first row, as the base did. Six
  rounds of W1, W26–W29, W31, W32 (`work/runner/20261130T082232.565Z-e0480dcd2017-run`): W1 1.015, W26 1.025, W27
  0.995, W28 0.980, W29 1.014, W31 1.053, W32 0.984, each within ±3 % (W28 slower than the base's slowest round in 2
  of 6, W32 in 1). W4, W7, W8 and W18 (faster) and W1 are loads of trees the change does not reach. RDD of
  `40fe96b2..e0480dcd`, lenses risk and reliability, item 3 escalated: approved, no findings, lineage
  `review-b1f989974f264386`.
- **L12 (Codex).** Checks before it at `d6ea3cf0`: fmt and clippy clean, workspace suite 1525 passed, 0 failed, 38
  ignored. Round 1, code review of `83e6bd7a..d6ea3cf0`: approved, no findings
  ([report](../../../docs/reviews/queries-optimization/2026-11-30-code-02.md),
  [resolutions](../../../docs/reviews/queries-optimization/2026-11-30-code-resolutions.md)); notes that W34's −8 % was
  measured at `0661ebda`, before `e0480dcd`, which changes only the public `next_row`'s first row.
- **L13 (closing).** Closing report: [queries-optimization-report.md](queries-optimization-report.md).
