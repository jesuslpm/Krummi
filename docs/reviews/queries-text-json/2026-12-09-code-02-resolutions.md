# Queries text and JSON code review resolutions (slice 2)

Resolutions of [2026-12-09-code-02.md](2026-12-09-code-02.md). Append-only: each update is dated and keeps the earlier ones. A claimed fix stays
unverified until a follow-up review confirms it.

## 2026-12-09

Review record: [2026-12-09-code-02.md](2026-12-09-code-02.md), wrapper status `findings`, thread `01a25a27-5118-7880-bcf8-c53ee352475f`; coordinator gpt-6.1-sol/high,
reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Range `18811961..e1dc4e20`, one of six slices of `bf84602d..b5f9a9ef` run
because the whole range was refused by OpenAI's cybersecurity filter (execution Log L63, L64).

Fix commits: `ddbcb2e3` (R1), `23accce6` (R2), `0c404601` (R3).

### R1 — blocker: IN over a JSON extraction panics during admission

- Disposition: fixed.
- Fix: `ddbcb2e3`, already in the branch: admission reads an IN operand's kind from `bound.kinds`.
- Evidence: the slice 3 report ([2026-12-09-code-03.md](2026-12-09-code-03.md), "Earlier findings") verified it
  resolved: the reproduction `extraction_in_list_executes` passes on that head and returns only `id=1`.
- Status: verified by the slice 3 review.

### R2 — blocker: TOP_K replaces an already projected scalar with its source JSON document

- Disposition: fixed.
- Fix: `23accce6`. The executor chooses the top-k output columns with the binder's own `bind_plan::top_k_column`:
  a key that specifies an extraction still gives its source JSON column (TJ14); a plain input column, an extraction a
  `project` made included, stays itself.
- Test: `tj14_a_top_k_over_a_projected_extraction_gives_the_projected_column`
  (`crates/krummi-query/tests/json_ops.rs`), the report's plan from a real explain: columns, rows and typed reads.
  RED before the fix: the rows held the whole JSON document. The direct-extraction case stays covered by
  `ac_tj14_plans_project_sort_and_aggregate_extractions_and_top_k_gives_the_json_column_once`.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: JSON null bypasses list validation and causes an execution panic

- Disposition: fixed.
- Fix: `0c404601`, already in the branch: `Args::set_list` checks for null after normalizing each element.
- Evidence: the slice 4 report ([2026-12-09-code-04.md](2026-12-09-code-04.md), "Earlier findings") verified it
  resolved with `tj10_a_json_null_in_a_list_fails_as_a_null_element`.
- Status: verified by the slice 4 review.

## 2026-12-09 (checks before the follow-up)

At `637a7d5a`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38 ignored. Every reproduction named above passes in
that run. RDD reviews of the fix commits approved (execution Log L66). The follow-up's fix range is
`b5f9a9ef..HEAD`: every commit up to `b5f9a9ef` was reviewed by one of the six slices, and the whole branch range was
refused by OpenAI's filter (L63).

## 2026-12-09 (verification)

Review record: [2026-12-09-code-08.md](2026-12-09-code-08.md), wrapper status `findings`, thread `01a25b05-c557-7212-bc61-c5fdebd12568`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Fix range `b5f9a9ef..fd4c8c57`.

- R2: partially resolved, still open: two projected columns that read the same extraction under different names were
  merged by the executor, which deduplicated physical positions.

### R2 — blocker: TOP_K still collapses distinct projected aliases of one extraction

- Disposition: fixed.
- Fix: `aeefdccd`: `bind_plan::top_k_output` chooses the input columns a `top_k` gives (its keys, the column of an
  extraction key once, then the primary key's other columns) and both binding and execution use it; the executor
  maps that choice to positions afterwards, so two columns sharing a position stay two.
- Test: `tj14_a_top_k_keeps_two_projected_columns_of_one_extraction` (`crates/krummi-query/tests/json_ops.rs`): the
  report's plan; columns `a`, `again`, `id`, the exact rows `["1","1","0"]`, `["1","1","1"]`, `["1","1","2"]` (pinned in
  `ddcd28bc`), and a parent `project` of `id` reading the same ids. RED before the fix: rows of 2 values.
- Status: claimed fixed, unverified until a follow-up review.

Checks at `0e10bfba`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,864 passed, 0 failed, 38 ignored. RDD of the fix commits approved (execution
Log L67).

## 2026-12-09 (verification, round 3)

Review record: [2026-12-09-code-13.md](2026-12-09-code-13.md), wrapper status `approved`, thread `01a25b4d-d153-7f02-abe8-d0954eabc6c4`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Fix range `fd4c8c57..bda19cba`.

- R2: verified resolved; no finding open in the report's scope.
