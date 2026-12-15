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

## 2026-12-15 (RDD review of the R1 fix)

RDD review of `21680947..ceabe7e0`, lenses reliability and resilience, lineage `review-db24cf30ad008bbf`: approved
and acknowledged, with two advisories.

- R3-test-weak-value-assertions (SUGGESTION): the test checked only the row count and the text. Accepted in `f187d167`: it
  asserts the whole row, so `max(id)`, at the position of the nearest's vector copy, is proved kept as itself.
- R3-topk-aggregate-unproved (WARNING): no test drives a `top_k` over an aggregate over a `nearest`. Not added: a
  `top_k` gives only its key columns, so over an aggregate the sort keeps only the key results, and the guard is the
  one `Builder::kept` that all three sort sites call, which the plain-sort test exercises.

Status: claimed, unverified until a follow-up review.

## 2026-12-15 (verification)

Follow-up [2026-12-15-code-02.md](2026-12-15-code-02.md), wrapper status `findings`, threadId
`01a27760-5337-7311-97c4-bfe8ddb01c13`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
(`gpt-6.1-sol` / `high`). Verdict: "Changes required."

- R1: "verified resolved".
- R2 (new, minor): "The resolution justifies a missing test using an unreachable execution path".

### R2 — minor: The resolution justifies a missing test using an unreachable execution path

Disposition: fixed, by this correction. The rationale recorded for `R3-topk-aggregate-unproved` in the section above
is wrong: a `top_k` over an aggregate never reaches execution. Preparing it fails with `missing_key` ("the {} at {}
does not give the primary key column {name} of the table", `crates/krummi/src/query/bind_plan.rs:765`), as PE5
requires: an aggregate's column is not the table's key, even with the key's name and type. The same holds for a
`nearest` over an aggregate, which also needs the primary key. So the plain `sort` is the only sort over an
aggregate's rows that can execute, and the test that drives it, `a_sort_over_an_aggregate_over_a_nearest_measures_its_results`,
covers the reachable path. No test of a `top_k` over an aggregate is added, because no such plan prepares.

Status: claimed, unverified until a follow-up review.

## 2026-12-15 (verification, round 3)

Follow-up [2026-12-15-code-03.md](2026-12-15-code-03.md), wrapper status `approved`, threadId
`01a27765-5ea9-7492-854e-808b1385c912`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
(`gpt-6.1-sol` / `high`). Verdict: "Approved within the requested follow-up scope."

- R2: "verified resolved".
