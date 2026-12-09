# Queries text and JSON code review resolutions (slice 6)

Resolutions of [2026-12-09-code-06.md](2026-12-09-code-06.md). Append-only: each update is dated and keeps the earlier ones. A claimed fix stays
unverified until a follow-up review confirms it.

## 2026-12-09

Review record: [2026-12-09-code-06.md](2026-12-09-code-06.md), wrapper status `findings`, thread `01a25a97-c528-78f0-a8b1-38037944cffb`; coordinator gpt-6.1-sol/high,
reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Range `2e301fcf..b5f9a9ef`, one of six slices of `bf84602d..b5f9a9ef` run
because the whole range was refused by OpenAI's cybersecurity filter (execution Log L63, L64).

Fix commits: `0ffaad5a`.

### R1 — major: D1 construction bypasses fallible allocation handling for index payloads

- Disposition: fixed.
- Fix: `0ffaad5a`. The D1 build (`crates/krummi/src/table/json/nav_index.rs`) has a fallible mode
  (`try_build`, through `krummi_tx::try_reserve`); `RowLayout::try_prepare(tx, ..)` (`row.rs`) maps its failures
  through `tx.fail`; index entries (`index.rs`, `included_value`) and, beyond the report, row inserts and updates
  (`rows.rs`, `Reader::encode`) use it. The stored bytes do not change.
- Tests: `no_memory_for_the_navigation_index_of_an_included_json_fails_the_creation`
  (`crates/krummi/tests/table_indexes.rs`, the report's index creation with an included JSON array) and
  `codex_06_r1_memory_for_the_navigation_index_of_a_row_fails_with_out_of_memory`
  (`crates/krummi/tests/table_multi_entry.rs`, an insert and an update): every injected failure is `OutOfMemory`,
  the commit fails and nothing is applied; afterwards the operation succeeds with the same text and
  `has_navigation_index()`. RED before the fix: the D1 reservation (1,204 bytes) was never requested.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-09 (checks before the follow-up)

At `637a7d5a`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38 ignored. Every reproduction named above passes in
that run. RDD reviews of the fix commits approved (execution Log L66). The follow-up's fix range is
`b5f9a9ef..HEAD`: every commit up to `b5f9a9ef` was reviewed by one of the six slices, and the whole branch range was
refused by OpenAI's filter (L63).

Added evidence for R1: `the_fallible_build_stores_the_same_index_as_the_infallible_one`
(`crates/krummi/src/table/json/nav_index_tests.rs`, `3c9517e6`) compares the fallible and infallible builds over
1,500 random documents and the row room below, at and above each index's length: same bytes. An independent
verifier ran the same differential against the previous build of `23accce6` (3,000 documents, threshold, width and
row-room cases): identical (execution Log L65).

## 2026-12-09 (verification)

Review record: [2026-12-09-code-11.md](2026-12-09-code-11.md), wrapper status `approved`, thread `01a25b13-8265-72f1-ad4e-e1c8f77b6ff8`; coordinator gpt-6.1-sol/high, reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Fix range `b5f9a9ef..fd4c8c57`.

- R1: verified resolved; the follow-up approved the report's scope.
