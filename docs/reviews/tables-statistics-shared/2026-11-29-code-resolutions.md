# Shared statistics code review resolutions

Resolutions of [2026-11-29-code.md](2026-11-29-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-29

Artifact versions: reviewed range `13d7898..c0f02fe`; fixes `4b76bf2` (R2), `de3436c` (R1) and `3b59690` (R3).

### R1 — blocker: a failed durable commit publishes newly analyzed statistics

Disposition: fixed. Reproduced first: `ac_ec8_a_durable_commit_that_fails_shares_nothing`
(`crates/krummi/src/table/estimate_tests.rs`) failed before the fix with `left: Some(200)`, `right: Some(100)`.
A durable commit now retires what it removed at its point of no return, as before, and shares the statistics it saved
only after `wait_durable` succeeds, before it returns (`StatsMemory::share_saved`, called from
`WriteTransaction::commit` in `crates/krummi/src/lib.rs`). A deferred commit still does both at its point of no
return, so AC-EC8's sharing before durability holds. A later writer may commit between the point of no return and the
late share: `MemoryState::share` already bars removed targets and emptied tables and keeps newer counters, and
`a_durable_commit_shares_late_behind_later_commits` pins both cases.

Scope note: the retirement of removed columns, indexes and emptied tables still happens at the point of no return, as
in the base. Codex scoped it out of R1, and moving it after the wait would let it overwrite what a later commit set.

Status: claimed, unverified until a follow-up review.

### R2 — major: EqualColumns repeatedly samples statistics already retained as its own

Disposition: fixed. Reproduced first: `ac_ec3_an_equality_of_columns_uses_its_own_statistics` failed before the fix
with 3 samples instead of 2. `Source::lookup` now returns the own-statistics flag with the statistics, and
`estimate_columns` keeps them with `own || !too_small(...)`, as the single-column path does. The test covers a
column and an index prefix.

Status: claimed, unverified until a follow-up review.

### R3 — major: sharing a successful sample has no allocation-failure fallback

Disposition: fixed. `StatsMemory::publish` reserves its output and the slots map with `try_reserve` before sharing
anything, and returns `None` when memory runs out. `share_sample` then shares nothing, asks to save nothing and keeps
the whole build as the transaction's own (EC3). `publish` no longer returns deep copies: it returns the shared
targets, and `request_save` takes the save request by value, so the copy for the save is made once, as in the base.
`ac_ec6_a_sample_that_memory_cannot_share_is_its_own` uses a test-only hook (`MemoryState::fail_share`): before the fix
it failed on "nothing shared".

Limit: the `Arc` of each shared statistic and its copy existed in the base, and they stay infallible allocations.
Rust's global allocator aborts on them, as on every allocation outside the store's fallible reservations (P13,
`projection.rs:148`).

Status: claimed, unverified until a follow-up review.

Review record: [2026-11-29-code.md](2026-11-29-code.md), wrapper status `findings` (R1, R2, R3), `threadId`
`01a22913-f8e1-71b0-9252-d3b4b04218ca`. Telemetry: coordinator `gpt-6.1-sol`, effort `high`; reviewer
`krummi-review-critical`, `gpt-6-astra`, effort `xhigh`.

### Checks before the follow-up

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test -p krummi --lib`: 229 passed, 0 failed, 5 ignored. `cargo test -p krummi --test table_statistics`: 59
  passed.
- `cargo test --workspace` at `3b59690`: 1517 passed, 0 failed, 38 ignored.

## 2026-11-29 (verification)

Follow-up [2026-11-29-code-02.md](2026-11-29-code-02.md), wrapper status `findings` (R3, R4), `threadId`
`01a2293c-11f3-7212-b48a-d0f7e8c59e96`. Telemetry: coordinator `gpt-6.1-sol`, effort `high`; reviewer
`krummi-review-critical`, `gpt-6-astra`, effort `xhigh`. Per-ID outcome, quoted: R1 «Verified resolved for the
original failure»; R2 «Verified resolved»; R3 «Still open, partially fixed»; R4 new, «A delayed durable publication
resurrects statistics removed by a later emptying». The L14 dismissal of the RDD share-window findings: «dismissal
confirmed for the failed-durability scenario».

## 2026-11-29 (round 2)

Artifact versions: reviewed fix range `c0f02fe..b7b5b0a`; fixes `a7fee8e` (R4) and `a101fcb` (R3).

### R4 — major: a delayed durable publication resurrects statistics removed by a later emptying

Disposition: fixed. Reproduced first: the new case of `a_durable_commit_shares_late_behind_later_commits` (an emptying
with the same counter as the late share) failed with "emptied with the same counter" before the fix.
`StatsMemory::share_saved` now takes the durable commit's id, and it shares nothing of a table that a later commit
emptied or deleted (`valid(&state, table, txid)`, the same check `publish` uses), whatever the counters. The commit
passes the id it got at its point of no return (`crates/krummi/src/lib.rs`).

Status: claimed, unverified until a follow-up review.

### R3 — major: the sharing fallback still allocates infallibly after memory runs out

Disposition: fixed. A build now holds its statistics as `Arc<ColumnStats>`, made when the sample is built
(`statistics.rs`). Sharing them and keeping them as the transaction's own take the same `Arc` with no deep copy
(`StatsMemory::publish`, `Shared::share_sample` and the write's own path in `estimate.rs`). `share_sample` inserts the
own statistics into the transaction's map only after `try_reserve` succeeds. Without that memory, the estimate still
uses the sample it built and returns. The slots map and the shared-target list were already reserved with
`try_reserve` (`3b59690`). The estimate's answer comes from the build's `Arc`, so no step after a failed reservation
allocates.

Limit, stated as fact: when the own map cannot be reserved either, nothing is kept, so a later estimate samples again.
Keeping something needs memory to keep it in. The save request (ST6) built after a successful share still allocates
as in the base.

Status: claimed, unverified until a follow-up review.

### Checks before the follow-up

- `cargo fmt --all --check`: clean. `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test -p krummi --lib`: 229 passed, 0 failed, 5 ignored. `cargo test -p krummi --test table_statistics`: 59
  passed.
- `cargo test --workspace` at `a101fcb`: 1517 passed, 0 failed, 38 ignored.

### RDD review of round 2 and its follow-ups

The RDD review of `555e5f0..e941738` (lineage `review-d9ec4c1`) approved, with advisory findings. `3d16f8f` addresses
them:

- `ReadTransaction::sample` held the transaction's own-statistics lock while it shared. Sharing (`share_sample`, which
  now returns the shared targets) and keeping (`keep_own`) are now separate. The lock covers only the reservation and
  the insertion.
- A durable commit that applies nothing shares nothing, instead of sharing with id 0.
- `ac_ec6_a_sample_that_memory_can_neither_share_nor_keep_serves_its_estimate` injects the own map's reservation
  failure (`StatsMemory::fail_keep`, test only): each estimate still answers from its sample.
- `a_durable_commit_shares_what_it_saved_after_its_own_emptying` pins the boundary: a commit's own emptying does not
  bar its late share.
- The R2 test now uses a two-column index prefix (`ix_n_id`), as the follow-up noted its one-key index formed no prefix
  group.

Checks at `3d16f8f`: fmt and clippy clean, `cargo test --workspace` 1519 passed, 0 failed, 38 ignored.

## 2026-11-29 (verification, round 3)

Follow-up [2026-11-29-code-03.md](2026-11-29-code-03.md), wrapper status `findings` (R3), `threadId`
`01a22966-19c3-7d31-b8fc-e17ddbb77562`. Per-ID outcome, quoted: R3 «Still open, partially fixed»; R4 «Verified
resolved». The L14 dismissal is «confirmed again for its original failed-durability scenario».

## 2026-11-29 (round 3)

Artifact versions: reviewed fix range `b7b5b0a..8b056f1`; fix `4bccad6`.

### R3 — major: allocation-failure recovery still loses the successful sample

Disposition: fixed. The report's scenario is a failed reservation in `publish` followed by a failed reservation in
`keep_own`. That order no longer exists. Before sharing, `reserve_own` reserves room in the transaction's own map for
every statistic of the build. `keep_own` then inserts the build's `Arc`s into that room, and `try_reserve` makes no
allocation when the room is there. A sharing that runs out of memory therefore keeps the sample with no further
allocation. `ac_ec6_a_sample_keeps_its_room_before_sharing` checks the room, then makes sharing fail
(`fail_share`): the second estimate does not sample, and the statistics read returns the kept sample (100 rows).

What remains is a reservation that fails before sharing starts (`fail_keep`, the renamed case of
`ac_ec6_a_sample_that_memory_can_neither_share_nor_keep_serves_its_estimate`). Memory then ran out before sharing,
which EC6 does not cover. The estimate still answers from its sample, and nothing is kept. The room can also be taken
by another estimate of the same read transaction on another thread. Then `keep_own` reserves again, and keeps nothing
if that reservation fails.

Status: claimed, unverified until a follow-up review.

### Checks before the follow-up

- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace` at `4bccad6`: 1520 passed, 0 failed, 38 ignored.

## 2026-11-29 (verification, round 4)

Follow-up [2026-11-29-code-04.md](2026-11-29-code-04.md), wrapper status `findings` (R3), `threadId`
`01a22981-3322-7720-bd9f-4de6f9431385`. Per-ID outcome, quoted: R3 «A failed early reservation still discards the
successful sample». The report confirms that the previous case is fixed: «This confirms the partial fix independently
of the synthetic hooks».

## 2026-11-29 (round 4)

Artifact versions: reviewed fix range `8b056f1..2cf7b9d`; fix `877f36e`.

### R3 — major: a failed early reservation still discards the successful sample

Disposition: fixed. The report shows three paths:

1. The early reservation and then the sharing fail.
2. A write whose early reservation fails alone. It is a regression of `4bccad6`: its `if room` skipped keeping a sample
   that was shared but too small for the write.
3. Another estimate of the same read transaction takes the reserved room.

All three are now closed.

- **Before the sample.** The room is reserved before sampling, for the most statistics a sample of the table builds:
  one per column and one per prefix of an index key (`most_statistics`). The reservation adds to the room of the
  transaction's other samples in progress. `OwnStatistics` keeps that room next to the own map, under the same lock,
  so no other sample can take it.
- **When the room cannot be reserved.** The reservation is memory the sample needs. Without it, the estimate fails
  with `ErrorKind::OutOfMemory` before sampling, and a write fails as for any failed sample (T11). This is the failure
  the parent PRD gives a sample that runs out of memory (ST3). There is no sample to lose, and no path skips keeping a
  sample once it was built.
- **After sharing.** `keep_own` inserts the build's `Arc`s into the reserved room and allocates nothing, whether
  sharing succeeded, failed or stayed too small.

Tests:

- `ac_ec6_a_sample_without_room_to_keep_it_runs_out_of_memory`: no room means out of memory and no sample. The next
  estimate shares into failure and is kept: one sample for two estimates.
- `ac_ec6_a_sample_keeps_its_room_before_sharing`: two reservations at once both fit, and keeping one does not change
  the map's capacity.
- `ac_ec3_a_shared_sample_too_small_for_a_write_is_its_own`: case 2 with the room reserved.

Default taken, recorded in the execution log: an estimate that cannot reserve that room fails with out of memory
instead of answering without keeping its sample.

Status: claimed, unverified until a follow-up review.

### Checks before the follow-up

- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace` at `877f36e`: 1521 passed, 0 failed, 38 ignored.

## 2026-11-29 (verification, round 5)

Follow-up [2026-11-29-code-05.md](2026-11-29-code-05.md), wrapper status `approved`, `threadId`
`01a22996-f07e-7221-a1ff-40d5d7ce2ac8`. Telemetry: coordinator `gpt-6.1-sol`, effort `high`; reviewer
`krummi-review-critical`, `gpt-6-astra`, effort `xhigh`. Verdict, quoted: «Approved — R3 verified resolved; no open
findings in the requested follow-up scope.» The L14 dismissal «remains confirmed for its original failed-durability
scenario». No open product questions. The loop ends after five rounds; R1, R2, R3 and R4 are verified resolved.

## 2026-11-29 (round 6, after the approval)

`251c4e6` changed code after round 5's approval, as a fix of the last-slice RDD review: a write counts its rows before
it reserves room for its sample, and a test covers a write without room. Checks at `251c4e6`: fmt and clippy clean,
`cargo test --workspace` 1522 passed, 0 failed, 38 ignored.

Follow-up [2026-11-29-code-06.md](2026-11-29-code-06.md), wrapper status `approved`, `threadId`
`01a229ab-23cf-75b1-9523-bcca939c2da6`. Telemetry: coordinator `gpt-6.1-sol`, effort `high`; reviewer
`krummi-review-critical`, `gpt-6-astra`, effort `xhigh`. Verdict, quoted: «Approved — no open findings in the
requested follow-up scope.»
