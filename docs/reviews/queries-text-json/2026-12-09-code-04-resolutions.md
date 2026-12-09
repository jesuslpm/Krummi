# Queries text and JSON code review resolutions (slice 4)

Resolutions of [2026-12-09-code-04.md](2026-12-09-code-04.md). Append-only: each update is dated and keeps the earlier ones. A claimed fix stays
unverified until a follow-up review confirms it.

## 2026-12-09

Review record: [2026-12-09-code-04.md](2026-12-09-code-04.md), wrapper status `findings`, thread `01a25a61-6892-7b23-ad9b-f32cc08354f4`; coordinator gpt-6.1-sol/high,
reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Range `db231cb9..17d8fefc`, one of six slices of `bf84602d..b5f9a9ef` run
because the whole range was refused by OpenAI's cybersecurity filter (execution Log L63, L64).

Fix commits: `0ffaad5a` (R1, R2).

### R1 — major: An out-of-memory failure during analyze leaves the write committable

- Disposition: fixed.
- Fix: `0ffaad5a`. `EntryGathers::add` (`crates/krummi/src/table/statistics.rs`) passes the reservoir's
  reservation error through `tx.fail`.
- Test: `codex_04_r1_out_of_memory_in_analyze_fails_the_write` (`crates/krummi/tests/table_multi_entry.rs`), the
  report's scenario: every injected failure is `OutOfMemory`, the commit fails with it, nothing is applied (no row,
  no statistics, no entries), and a later write that inserts, analyzes and commits succeeds. RED before the fix: the
  commit returned `Ok(())`.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: Finishing entry statistics can abort on an allocation failure

- Disposition: fixed.
- Fix: `0ffaad5a`. `EntryGathers::finish(tx, ..) -> Result<Option<Vec<ColumnStats>>>` copies prefixes with
  `krummi_tree::copy(tx, ..)?`, and `build` propagates the error.
- Test: `codex_04_r2_memory_for_the_prefixes_of_the_entries_fails_with_out_of_memory`
  (`crates/krummi/tests/table_multi_entry.rs`), a three-column index swept over `analyze`: the prefix copy (504
  bytes) is requested, every failure is `OutOfMemory`, the commit fails and nothing is saved. RED before the fix: the
  504-byte request never appeared.
- Not covered: the infallible `Gather::add_element` in `stats.rs`, which existed at the base, as the report says.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: Bounded any conditions do not receive the confidence required by TJ23

- Disposition: pending.
- Reason: the entry statistics of a multi-entry index hold, per key prefix, the values of ST1 for one column and
  those of ST17 for two or more; nothing describes how a later column is spread within an equal prefix. An
  `"estimated"` figure for a bound after the first key column would be a guess, so the implementation keeps the
  prefix's entries as an `"upper_bound"`. TJ23's text does not cover this case; changing it or the confidence is a
  product decision, asked to the user after the loop.
- Status: pending.

## 2026-12-09 (checks before the follow-up)

At `637a7d5a`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38 ignored. Every reproduction named above passes in
that run. RDD reviews of the fix commits approved (execution Log L66). The follow-up's fix range is
`b5f9a9ef..HEAD`: every commit up to `b5f9a9ef` was reviewed by one of the six slices, and the whole branch range was
refused by OpenAI's filter (L63).

## 2026-12-09 (verification)

Review record: [2026-12-09-code-10.md](2026-12-09-code-10.md), wrapper status `findings`, thread `01a25b0e-f2a8-7d40-aafb-3eafbe55ce83`; coordinator gpt-6.1-sol/high, reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Fix range `b5f9a9ef..fd4c8c57`.

- R1 and R2: verified resolved.
- R3: still open, pending the user's product decision (asked after the loop); no further follow-up runs for it.

## 2026-12-09 (product decision)

### R3 — major: Bounded any conditions do not receive the confidence required by TJ23

- Disposition: fixed in the PRD, by the user's product decision.
- Fix: the user chose «Anotar TJ23 (Recomendado)». TJ23 of `docs/prd/krummi/queries/queries-text-json.prd.md` (v1.1,
  and its translation) now says that a bound or a prefix on a key column after the first does not narrow the
  estimate, which keeps every entry of the key prefix before it, with `"upper_bound"`, because the statistics do not
  say how that column is spread within each prefix. The implementation already behaves so and keeps its test
  `ac_tj12_a_bound_after_the_first_key_column_of_a_multi_entry_index_is_an_upper_bound`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-09 (verification of the product decision)

Review record: [2026-12-09-code-15.md](2026-12-09-code-15.md), wrapper status `approved`, thread
`01a25be6-ccab-7720-b6bd-17c141b027e7`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from
the wrapper's telemetry). Fix range `35522e9a..f447e317`.

- R3: verified resolved; no finding open in the report's scope.
