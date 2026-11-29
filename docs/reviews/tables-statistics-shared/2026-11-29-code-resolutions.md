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
