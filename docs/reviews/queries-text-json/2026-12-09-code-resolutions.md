# Queries text and JSON code review resolutions (slice 1)

Resolutions of [2026-12-09-code.md](2026-12-09-code.md). Append-only: each update is dated and keeps the earlier ones. A claimed fix stays
unverified until a follow-up review confirms it.

## 2026-12-09

Review record: [2026-12-09-code.md](2026-12-09-code.md), wrapper status `findings`, thread `01a25a04-a146-7b51-abe8-e7e092e49489`; coordinator gpt-6.1-sol/high,
reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Range `bf84602d..18811961`, one of six slices of `bf84602d..b5f9a9ef` run
because the whole range was refused by OpenAI's cybersecurity filter (execution Log L63, L64).

Fix commits: `f706cf59` (R1), `bf25f8cc` and `0ffaad5a` (R2).

### R1 — major: LIKE scratch bypasses the execution memory budget and outlives the cursor

- Disposition: fixed.
- Fix: `f706cf59`. The thread-local scratch is gone; a `like` pattern is tokenized once per execution into a
  `Pattern` reserved fallibly and charged through the execution's `Held`/`Control` at the filter's path, and released
  when the cursor ends or is dropped. Per row only the value is folded, as before.
- Test: `ac_cs6_the_pattern_of_like_is_kept_in_the_memory_budget_of_its_execution`
  (`crates/krummi-query/tests/text_ops.rs`): the report's reproduction (100,000-character pattern, `memory_bytes = 0`)
  now fails the first `next()` with `LimitExceeded` (`memory_bytes`) for `query/1.1` and `plan/1.1` and the `b`, `ci`
  and `ai` columns; with 1 MiB the rows match the reference model. RED before the fix: the cursor ended with no rows.
- Note: with a zero budget any `like` now fails, because its tokens take memory (CU16: «`0` es cero»).
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: Multi-entry index lists bypass fallible allocation handling

- Disposition: fixed.
- Fix: the outer element list was already reserved in `bf25f8cc` (as the slice 2 report says). The rest in
  `0ffaad5a`: `RowEntries::difference` returns its removed, added and both lists reserved through
  `krummi_tree::reserve`, also for the old-only and new-only cases, and `maintain.rs` lost its infallible `collect`s.
- Test: `codex_r2_memory_for_the_difference_of_an_update_fails_with_out_of_memory`
  (`crates/krummi/tests/table_multi_entry.rs`) sweeps injected allocation failures over an update from 37 to 41
  entries: every failure is `OutOfMemory`, the commit fails with it and the stored entries are unchanged. RED before
  the fix: the removed list's reservation (296 bytes) was never requested.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-09 (checks before the follow-up)

At `637a7d5a`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38 ignored. Every reproduction named above passes in
that run. RDD reviews of the fix commits approved (execution Log L66). The follow-up's fix range is
`b5f9a9ef..HEAD`: every commit up to `b5f9a9ef` was reviewed by one of the six slices, and the whole branch range was
refused by OpenAI's filter (L63).

Added evidence for R2: `3c9517e6` ends `codex_r2_memory_for_the_difference_of_an_update_fails_with_out_of_memory`
with the same update committed after the sweep, leaving the 41 entries (the store stays usable). For R1: `42a50b91`
and `637a7d5a` check that a cursor whose pattern passed the budget fails again as misused, never reaching the `like`.

## 2026-12-09 (verification)

Review record: [2026-12-09-code-07.md](2026-12-09-code-07.md), wrapper status `findings`, thread `01a25b00-e77d-7d63-8c5d-d83b8b46c96d`; coordinator gpt-6.1-sol/high, reviewer krummi-review-critical gpt-6-astra/xhigh (from the wrapper's telemetry). Fix range `b5f9a9ef..fd4c8c57`.

- R2: verified resolved.
- R1: partially resolved, still open: the list of the execution's patterns grew through an unreserved, uncharged
  `push`, so an empty pattern passed a zero budget.

### R1 — major: LIKE's pattern registry still bypasses the execution memory budget

- Disposition: fixed.
- Fix: `6cecb9c2`, then `ddcd28bc` and `0e10bfba` after the RDD reviews of the fix: `Patterns::room`
  (`crates/krummi/src/query/exec.rs`) keeps the room the list grows by (its capacity, at least four places) in the
  execution's budget before reserving it with `krummi_tx::try_reserve`, so a failed charge reserves nothing.
- Tests: `ac_cs6_an_empty_like_pattern_still_fails_a_zero_memory_budget` (`crates/krummi-query/tests/text_ops.rs`):
  an empty pattern with `memory_bytes = 0` fails its first read with `LimitExceeded` (`memory_bytes`) for `query/1.1`
  and `plan/1.1`, and reads with 1 MiB; RED before the fix: the read succeeded. Unit test
  `the_patterns_list_keeps_the_room_it_grows_by_before_reserving_it` (`exec.rs`): the charged memory equals the list's
  capacity at every growth, and a budget one byte short fails before reserving.
- On the lifetime note of the verification: the patterns are released when the cursor or its operator is dropped,
  not when it ends; the earlier "ends or is dropped" wording was too broad.
- Status: claimed fixed, unverified until a follow-up review.

Checks at `0e10bfba`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 109 suites, 1,864 passed, 0 failed, 38 ignored. RDD of the fix commits approved (execution
Log L67).

## 2026-12-09 (verification, round 3)

Review record: [2026-12-09-code-12.md](2026-12-09-code-12.md), wrapper status `approved`, thread `01a25b4a-2133-7ee0-855c-c7f7fa61c6c3`; coordinator gpt-6.1-sol/high, reviewer krummi-review gpt-6.1-sol/high (from the wrapper's telemetry). Fix range `fd4c8c57..bda19cba`.

- R1: verified resolved; no finding open in the report's scope.
