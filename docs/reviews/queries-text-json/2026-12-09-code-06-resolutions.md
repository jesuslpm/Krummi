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
