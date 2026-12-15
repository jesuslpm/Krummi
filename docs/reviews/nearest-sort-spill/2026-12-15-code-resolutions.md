# Spilled sort over a nearest (nearest-sort-spill) code review resolutions

Resolutions of [2026-12-15-code.md](2026-12-15-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-15

Artifact versions: reviewed range `22bc2575..21680947` (the fix of the pre-existing defect that Codex excluded from
the second code review of tables-vector-kernels: a sort over a `nearest` that spilled gave null distances); fix
`0a616c40` (R1).

### R1 — major: Aggregate result positions are mistaken for nearest extractions

Disposition: fixed. Reproduced first with the report's scenario as the public-interface test
`a_sort_over_an_aggregate_over_a_nearest_measures_its_results` (`crates/krummi-query/tests/nearest.rs`): a table of
three columns, one row with a 40 KiB `name`, `sort(n) → aggregate(count, max(name), count(id), min(id), max(id)) →
key_lookup → nearest → table_scan` under a 64 KiB budget. With `count` first it failed with `LimitExceeded` at
`/root` ("the execution used up its budget memory_bytes of 65536"). `Builder::kept` now takes the sort's input and
leaves the positions of an aggregate's rows as they are; `Node::aggregated` says whether a node's rows are an
aggregate's, following `Filter`, `Limit` and `Sort` down to an `Aggregate`, as `Node::read_distances` does. Both
orders now give their row with the whole text.

Checks at `0a616c40`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass;
`cargo test --workspace --no-fail-fast`: 114 suites, 1,991 passed, 0 failed, 38 ignored; the `nearest` suite, with
the spill test of the range and the new test, 26 passed.

Status: claimed, unverified until a follow-up review.

Review record: [2026-12-15-code.md](2026-12-15-code.md), wrapper status `findings`, threadId
`01a2773f-bc1a-7e93-9c20-7bf6ac0e13b8`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
(`gpt-6.1-sol` / `high`).
