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

## 2026-12-06 (verification)

Follow-up report: [2026-12-06-code-02.md](2026-12-06-code-02.md), fix range `e27adee1..e1344568`, wrapper status
`findings` (R1, R2, R5), threadId `01a24c0c-ad61-7630-b6ff-e6eb782bee7b`. Telemetry: coordinator `gpt-6.1-sol` with
`high` effort, reviewer `krummi-review-critical` on `gpt-6-astra` with `xhigh` effort. Verdict quoted: "Changes
required." Per-ID outcome quoted from its table: R3 "Original false executed-explanation failure verified resolved";
R4 "Verified resolved, including generated-tree depth changes and `/statement` prefixes"; R6 "Verified resolved";
R1 "still open for final top-k truncation"; R2 "still open for original collated text read from a covering index";
R5 "correction introduces the zero-quota regression above, so the finding remains open". Open product question Q1
(zero `in_list` and replaying an explained full scan): pending for the user, asked after the loop.

## 2026-12-06 (round 2 fixes)

Fix commits: `976c43b9` (R1), `43714a59` (R2, R5). Each reproduced first by a public-interface test that failed on
`e1344568`.

### R1 — major: final top-k truncation leaves discarded rows charged

- Disposition: fixed.
- Fix: `976c43b9`. `Sorter::cut` gives back the memory of the rows it drops, for the periodic cut, the spill cut and
  the final in-memory cut of `merge` alike (the two earlier explicit releases moved into it).
- Evidence: `plan_execution.rs::pe4_a_dropped_input_gives_back_the_memory_of_its_sort` now also runs the report's
  `top_k` union (ids 1–100, k 60): it returned `LimitExceeded` at 40,000 bytes before the fix and 100 rows after it.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: comparison size measurement still copies large index text before admission

- Disposition: fixed.
- Fix: `43714a59`. A hidden `Row::value_len(at)` measures text, bytes, vector and JSON values through the borrowing
  `Columns::held` / `IndexEntry::value_held`, without copying; `Keys::admitted` uses it.
- Evidence: a new section of `allocations.rs::ac_cs6_no_budget_allocates_in_proportion_to_a_size_it_has_not_checked`
  (the report's covering `ix_pad` with a four MiB `ci_ai` value, 65,536-byte budget) measured largest 4,194,305 and
  peak 4,093,750 bytes before the fix; after it the call fails with `LimitExceeded` with both under one MiB.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — major: unstarted zero-sized limits are reported as completed

- Disposition: fixed.
- Fix: `43714a59`. Completion by a filled quota also requires that the operator was asked for at least one row:
  `NodeMeasure.started` is set on a read (`Measured::count`), not when the wrapper is built; `Tally.started` carries the
  cursor's own flag on the unmetered path; `node_measures` requires it on both (PE11).
- Evidence: `explain.rs::pe11_an_operator_never_asked_for_a_row_is_not_completed_even_with_a_quota_of_0` (the
  report's `limit(0, limit(0, ...))` and `limit(0, top_k(0, ...))`, explained and executed, cursors dropped before their
  first read, a query's `limit` 0) gave the inner limit completed before the fix; the count=1 test still passes.
- Status: claimed fixed, unverified until a follow-up review.

Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` pass; `cargo test --workspace
--no-fail-fast` 1,687 passed, 0 failed; focused `explain` 20 and `allocations` 1 rerun by the parent. RDD of
`cad1047e..43714a59`: approved, lineage `review-cfa8612f10b97fd9`.

## 2026-12-06 (verification, round 3)

Follow-up report: [2026-12-06-code-03.md](2026-12-06-code-03.md), fix range `e1344568..281c496c`, wrapper status
`approved`, threadId `01a24c29-ae2d-7783-8d04-1ebc252d171c`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort,
reviewer `krummi-review-critical` on `gpt-6-astra` with `xhigh` effort. Verdict quoted: "Approved within the requested
follow-up scope." Outcome quoted: "None. R1, R2 and R5 are verified resolved at the reviewed head. No demonstrated
regression caused by these corrections was found." R3, R4 and R6 were verified in round 2. The loop ends.

### Q1 — product question: zero `in_list` and replaying an explained full scan

- Disposition: pending, for the user. The user asked at the start of the run for no more questions and for the agent
  to decide; the agent kept the PRD's literal rule and did not change the product: PE6 counts one point for an interval
  without lists and PE8 checks a plan's points against `in_list`, so with `in_list` 0 every scan of a plan fails,
  including the plan an explanation of a query wrote, while the query and its executed explanation succeed (R3). This
  contradicts, at that edge only, PE8's "así que el plan de su explicación cabe en sus presupuestos". Documented in
  `docs/guides/queries.md` (*Executing*); listed in the closing report as an open product point for the user.

## 2026-12-06 (verification, round 4)

Artifact versions: after the approval of round 3, T8 measured W33 at 0.904 of `main` on Linux and changed the
per-execution path without changing behavior: `8a4c7366` (the memory count of an execution is shared only when an
operator holds memory, the R1 accounting unchanged; the cursor is returned alone; a `const` usage shard thread local),
`63e598d2` (a unit test of the count carried over when it is shared) and `ea93b6fe` (the execution log). Checks before
the follow-up: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test
--workspace` 1,687 passed and `cargo test -p krummi --features test-hooks` 905 passed (writer); `allocations` 1 passed
(parent). RDD of `8a4c7366`: approved, lineage `review-d33340f2333b3a04`.

Follow-up report: [2026-12-06-code-04.md](2026-12-06-code-04.md), fix range `281c496c..ea93b6fe`, wrapper status
`approved`, threadId `01a24d64-d26d-7ce2-9f62-671b3887a84b`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort,
reviewer `krummi-review-critical` on `gpt-6-astra` with `xhigh` effort. Outcome quoted: "None. No demonstrated
regression caused by the corrections was found. R1–R6 retain their previously verified resolved status." Q1 stays
pending for the user.

## 2026-12-07 (Q1 decided by the user)

Artifact versions: `8e7f44a7` (PRD v1.1: PE8 counts only the points of the ranges with lists; AC-PE6 adds the case of
`in_list` 0), `ae4beab0` (execution reopened), `8af207c4` (fix) and `cc296e7f` (tests from its RDD review).

### Q1 — product question: zero `in_list` and replaying an explained full scan

- Disposition: fixed, after the user's decision. To the recommendation that a range without lists counts no points
  against `in_list`, the user answered «Pero vamoscon la recomendación». The PRD amendment went through a Codex
  follow-up ([2026-12-07-prd.md](2026-12-07-prd.md), approved).
- Fix: `8af207c4` skips the ranges without lists when it counts the points of a plan's scan. The planner keeps its
  minimum of one tuple, the tuple of a prefix without lists, which counts no points; a non-empty `in` list fails its
  own check first with a budget of 0. Tests:
  - `pe8_an_explained_query_is_not_admitted_again_against_the_points_of_its_plan` executes the plan of the explanation
    with `in_list` 0 (RED observed: "the execution used up its budget in_list of 0"). Since `cc296e7f` it also
    explains that plan statement with execution.
  - `ac_pe6_the_budgets_and_the_values_an_execution_admits` moves its budgets from 7 and 9 to 6 and 8. Its `is_null`
    range without lists no longer counts, so the scan still reaches the budget exactly and exceeds it by one.
  - The guide (`docs/guides/queries.md`, *Executing*) states the new rule.
- Checks at `8af207c4`:
  - `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`: clean.
  - `cargo test --workspace`: 1,688 passed, 0 failed, 38 ignored.
  - `cargo test -p krummi --features test-hooks`: 906 passed.
- Checks at `cc296e7f`: the `explain` and `plan_execution` tests passed (20 and 11), fmt and the `krummi-query` clippy
  were clean.
- RDD of `1cea3107..8af207c4`: approved, lineage `review-0189f825603b243f`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-07 (verification, round 5)

Follow-up report: [2026-12-07-code.md](2026-12-07-code.md), fix range `ea93b6fe..450119cb`, wrapper status `approved`,
threadId `01a24f34-60c1-7bb3-8295-7adef852df34`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Outcome quoted: "None. Q1's implementation is verified resolved,
and no demonstrated regression caused by its correction was found. R1–R6 retain their previously verified resolved
status."

- Q1: "verified resolved". The review's temporary probe, `target/review_q1_v11_probe.rs` and its executable, was
  removed after the round.
- No finding open, no open question. The loop ends.
