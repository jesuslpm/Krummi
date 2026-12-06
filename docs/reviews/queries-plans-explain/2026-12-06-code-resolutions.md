# Queries plans and explain code review resolutions

Resolutions of [2026-12-06-code.md](2026-12-06-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-06

Review record: [2026-12-06-code.md](2026-12-06-code.md), range `6385e995..e27adee1`, wrapper status `findings`
(R1–R6), threadId `01a24bda-d3df-79d2-8ae9-55a73360433f`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort,
reviewer `krummi-review-critical` on `gpt-6-astra` with `xhigh` effort. Verdict quoted: "Changes required."

Fix commits: `de54d082` (R6), `36f37ca3` (R1), `7aae7f00` (R2), `59db8ded` (R3, R4, R5). Each finding was reproduced
first by a test through the public interface that failed on `e27adee1`, then passed after the fix.

### R1 — major: sorted-row reservations survive the branch that owned them

- Disposition: fixed.
- Fix: `36f37ca3`. Sorted rows kept in memory own their reservation (`HeldRows` holds a `Held`, released when the rows
  are dropped; `Control::holding`); `tree::Sort` drops its rows once consumed; the key set keeps its explicit release.
- Evidence: `plan_execution.rs::pe4_a_dropped_input_gives_back_the_memory_of_its_sort`, the report's union tree with
  `memory_bytes` 40,000, failed with `LimitExceeded` before the fix and returns 100 rows after it.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: comparison allocates a large row before admitting its size

- Disposition: fixed.
- Fix: `7aae7f00`. `Keys::admitted` sums the lengths of the string, bytes, vector and JSON values a kept row reads,
  plus the size of `Kept`; `run` takes that from the budget before building the row, then exchanges it for the kept
  row's real size. The admitted size is the raw value lengths, not a bound on the written form (escaping and folding
  can grow text a few times), so allocation stays within a constant factor of a size already checked (CS8).
- Evidence: a new section of `allocations.rs::ac_cs6_no_budget_allocates_in_proportion_to_a_size_it_has_not_checked`
  (four MiB string, 64 KiB budget) measured peak 12,534,087 and largest 8,388,610 bytes before the fix; after it the
  call fails with `LimitExceeded`/`memory_bytes` with peak and largest under one MiB.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: executed explanation rejects a list-free query with in_list zero

- Disposition: fixed.
- Fix: `59db8ded`. `CompiledPlan::admit` takes `in_list: Option<u64>`; an explained execution of a query passes
  `None` (its lists were admitted with the query, and PE8 says a query never fails by the intervals or points of its
  path), a plan statement keeps its budget.
- Evidence: `explain.rs::pe8_an_explained_query_is_not_admitted_again_against_the_points_of_its_plan` failed with
  `outcome: "failed"` and `limit_exceeded` `in_list` at `/plan/root` before the fix. Note: the explanation's own plan,
  prepared as a plan statement with `in_list` 0, still fails by its point (PE8 for plans), an edge of PE9's
  reproducibility at the zero budget.
- Status: claimed fixed, unverified until a follow-up review.

### R4 — major: explained execution errors lose their original document paths

- Disposition: fixed.
- Fix: `59db8ded`. `plan_of` records a `QueryPaths` map from each plan path to its query path (operators, aggregate
  entries, filter expressions); an explained execution's error is rewritten to the submitted statement's path (with
  its `/statement` prefix in an execution document), or to the plan statement's own path. Diagnostic `node` pointers
  are unchanged (PE11).
- Evidence: `explain.rs::pe8_an_explained_execution_fails_at_the_path_of_its_submitted_statement` (a query whose plan
  is shallower than the query, the same query under `/statement`, a plan statement with and without `/statement`, each
  compared with the ordinary execution's error path) got `/plan/root/input` instead of `/root/input/input` with the
  mapping disabled; `ac_pe7_an_execution_past_its_memory_...` now asserts `/root`.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — major: a fulfilled inner limit is reported as incomplete

- Disposition: fixed.
- Fix: `59db8ded`. `node_measures` takes a `limit` or `top_k` as completed when its input ended or it gave its `count`
  or `k` rows (PE13), on the measured and unmetered paths; explanations and records share it.
- Evidence: `explain.rs::pe13_an_inner_limit_or_top_k_that_gave_its_rows_is_completed_when_the_one_above_stops` (the
  report's nested limits and `limit(top_k)`, explanation and record) failed with the inner limit not completed.
- Status: claimed fixed, unverified until a follow-up review.

### R6 — minor: dropping a cursor during a recoverable panic loses its record

- Disposition: fixed.
- Fix: `de54d082`. `Cursor::drop` no longer skips the record while the thread panics; the whole record build and the
  sink call run inside `catch_unwind`, so nothing panics out of `Drop`, and a panicking sink still loses its record.
- Evidence: `records.rs::ac_pe21_a_lookup_by_the_whole_primary_key_is_not_planned` now expects one `dropped` record
  (0 before the fix); `ac_pe20_a_panicking_sink_during_an_unwinding_drop_loses_its_record_only` failed with 0 sink calls.
- Status: claimed fixed, unverified until a follow-up review.

Checks after the fixes: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass;
`cargo test --workspace --no-fail-fast` 1,686 passed, 0 failed (one unrelated `krummi-tx` fault-hook test failed once in
a parallel run and passed alone); focused `explain` 19, `records` 13, `plan_execution` 11, `allocations` 1 passed. RDD of
the fixes: approved, lineage `review-39db9be8e2818266`.
