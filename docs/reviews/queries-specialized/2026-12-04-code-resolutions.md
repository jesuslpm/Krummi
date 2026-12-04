# Lookups by the primary key, code review resolutions

Resolutions of [2026-12-04-code.md](2026-12-04-code.md). Append-only: each update is dated and keeps the earlier ones. A
claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-04

Review record: [2026-12-04-code.md](2026-12-04-code.md), reviewed range `1be012bf..6e25051f`, wrapper status `findings` (R1,
R2 open), thread `01a2412a-a71c-71f0-820c-90cc9134aa44`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review` `gpt-6.1-sol` / `high`. Fixes in `6fc0126b`.

### R1 — major: composite-key lookup raises InvalidSize for valid query arguments

- Disposition: fixed.
- Evidence (RED): `key_lookup::a_key_of_many_columns_past_the_maximum_gives_no_row` (228 `i64` key columns, values 0, 1 and
  `i64::MAX`) failed at `6e25051f`: the execution chose the lookup where the planner chose the full scan.
- Fix: `key_lookup` takes a key only when its columns fit in `MAX_KEY` with the largest element of the types it accepts (17
  bytes, a `ulid`), decided when the statement is prepared; any other key keeps the general path, whose prefix stops
  before the maximum. The elements of the types accepted have at most 9 bytes but the `ulid`'s (`element_len`).
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: specialized list selection ignores a zero planning budget

- Disposition: fixed.
- Evidence (RED): `key_lookup::a_list_of_keys_respects_the_budget_of_planning` failed at `6e25051f` with a budget of 0 and two
  keys: the lookup was chosen where the planner keeps the full scan.
- Fix: `Candidates::lookup` takes the statement's budget of planning; with zero, a list that is not certainly the best leaves
  the choice to `choose`. One key at most, and the rows of a limit in their order, are still certain, as there.
- Status: claimed fixed, unverified until a follow-up review.

Checks before the follow-up, at `6fc0126b`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D
warnings`, exit 0 each; both regression tests pass; `cargo test --workspace` 1563 passed, 0 failed, 38 ignored. RDD of
`36e3861b..HEAD` (reliability, resilience): approved, no findings, lineage `review-9692d96f0ef9369c`.

## 2026-12-04 (verification)

Review record: [2026-12-04-code-02.md](2026-12-04-code-02.md), follow-up of `6e25051f..c2b1279b`, wrapper status `approved`,
thread `01a24148-58e3-72a3-999e-626ec8a66836`; telemetry: coordinator and reviewer `gpt-6.1-sol` / `high`. Verdict, quoted:
"Approved: R1 and R2 are verified resolved; no findings remain open in the requested follow-up scope." The loop ends after
two rounds.
