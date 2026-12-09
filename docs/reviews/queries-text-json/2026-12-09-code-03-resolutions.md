# Queries text and JSON code review resolutions (slice 3)

Resolutions of [2026-12-09-code-03.md](2026-12-09-code-03.md). Append-only: each update is dated and keeps the earlier ones. A claimed fix stays
unverified until a follow-up review confirms it.

## 2026-12-09

Review record: [2026-12-09-code-03.md](2026-12-09-code-03.md), wrapper status `findings`, thread `01a25a47-10f2-7803-b66b-4c0202483ceb`; coordinator gpt-6.1-sol/high,
reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Range `e1dc4e20..db231cb9`, one of six slices of `bf84602d..b5f9a9ef` run
because the whole range was refused by OpenAI's cybersecurity filter (execution Log L63, L64).

Fix commits: `23accce6`.

### R1 — blocker: Explaining a text filter on a projected extraction panics

- Disposition: fixed.
- Fix: `23accce6`. `condition_rows` (`crates/krummi/src/query/diagnose.rs`) looks the position up with
  `plan.columns.get`: a projected extraction's position is past the table's columns, so it has no statistics and its
  filter is `upper_bound` with its input's rows (TJ15).
- Test: `tj15_a_text_filter_on_a_projected_extraction_is_an_upper_bound_of_its_input_s_rows`
  (`crates/krummi-query/tests/text_ranges.rs`), `prefix` and `like` with `x`, `1%` and null, explained with and
  without values. RED before the fix: `index out of bounds: the len is 6 but the index is 6`.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: Long prefixes are incorrectly estimated as empty on unindexed columns

- Disposition: fixed.
- Fix: `23accce6`. `key.rs` splits `starts_bounds` into `starts_up_to(.., max)`; `value_starts_bounds` has no
  length limit. `check_prefix` (`crates/krummi/src/table/estimate.rs`) uses the unlimited bounds for a column in no
  key (ST2: values have no size limit). A column in the primary key or an index key keeps the limit: none of its
  values can be longer than a key (IX10), so an empty estimate is exact there; removing the limit for it changed the
  index-scan estimate of a prefix over 2,048 bytes from 0 to 2 rows.
- Tests: `tj15_a_prefix_longer_than_any_key_keeps_the_large_values_of_an_unindexed_column` (the report's scenario,
  `prefix` and `like` `x…x%`; RED before the fix: `("estimated", 0.0, 1)`) and
  `tj15_an_index_prefix_interval_longer_than_any_key_is_estimated_empty` (prefixes of 2,100 and 2,501 bytes on
  `ix_b`: 0 rows), both in `crates/krummi-query/tests/text_ranges.rs`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-09 (checks before the follow-up)

At `637a7d5a`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38 ignored. Every reproduction named above passes in
that run. RDD reviews of the fix commits approved (execution Log L66). The follow-up's fix range is
`b5f9a9ef..HEAD`: every commit up to `b5f9a9ef` was reviewed by one of the six slices, and the whole branch range was
refused by OpenAI's filter (L63).

## 2026-12-09 (verification)

Review record: [2026-12-09-code-09.md](2026-12-09-code-09.md), wrapper status `findings`, thread `01a25b0a-eeb9-7770-bafc-05db7c0f31aa`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Fix range `b5f9a9ef..fd4c8c57`.

- R1: verified resolved.
- R2: partially resolved, still open: a column in the key of a multi-entry index kept the key limit, but a row with
  no elements has no entry (TJ16) and may hold a longer value.

### R2 — major: Long prefixes still estimate zero when a multi-entry index has no entry for the row

- Disposition: fixed.
- Fix: `2598fb64`: `in_a_key` (`crates/krummi/src/table/estimate.rs`) counts only the primary key and the keys of
  indexes that are not multi-entry.
- Test: `tj15_a_prefix_longer_than_any_key_keeps_the_large_values_of_a_multi_entry_key_column`
  (`crates/krummi-query/tests/text_ranges.rs`, sharing its body with the unindexed case): the report's index and row
  with `[]`; `prefix` and trailing-`%` `like` are estimated as the interval they start. RED before the fix:
  `("estimated", 0.0, 1)`.
- Status: claimed fixed, unverified until a follow-up review.

Checks at `0e10bfba`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,864 passed, 0 failed, 38 ignored. RDD of the fix commits approved (execution
Log L67).

## 2026-12-09 (verification, round 3)

Review record: [2026-12-09-code-14.md](2026-12-09-code-14.md), wrapper status `approved`, thread `01a25b51-5d9c-7800-a52c-8bed3912acf8`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Fix range `fd4c8c57..bda19cba`.

- R2: verified resolved; no finding open in the report's scope.
