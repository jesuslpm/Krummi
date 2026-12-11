# Vectors in queries (17.4) code review resolutions

Resolutions of [2026-12-11-code.md](2026-12-11-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-11

Artifact versions: reviewed range `94e2ad9c..af604f32`; fixes in `37a42b33` (R5), `1b09319f` (R4), `1134dfae` (R2)
and `aae65f25` (R1, R3), recorded in T11 and T12 of [queries-vectors.md](../../../odd/done/queries/queries-vectors.md).

Review record: [2026-12-11-code.md](2026-12-11-code.md), wrapper status `findings` (R1–R5 open), thread
`01a26413-9ac4-77d1-8abb-289d22cbd64c`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

### R1 — blocker: approximate nearest bypasses the execution memory budget

Disposition: fixed. RED: `nearest_index::vq17_a_search_through_an_index_keeps_its_rows_in_the_memory_budget` (k
1,000, approximate, `memory_bytes` 65,536 past the test threshold) panicked with "approximate true: no failure" while
the exact query of the same test failed with limit exceeded. Fix: the table search reports the memory it holds (its
candidates, the postings it reads, the keys it checks, the pending keys and the order of the lists) through a new
`Step::Memory`, which `query/nearest.rs` reserves at the `nearest`'s path; the search's memory is given back when it
returns, and the at most `k` rows it found stay reserved until the cursor drops them. The search's working memory
cannot spill, so past the budget it fails with limit exceeded at the `nearest`'s path, as the exact search does where
it cannot spill (a temporary store); on a store on disk the exact path spills where the approximate one fails. That
choice is documented at `through_index` with VQ17. Unit test
`query::nearest::tests::a_search_through_an_index_holds_its_memory_in_the_budget` checks the release.

Status: claimed, unverified until a follow-up review.

### R2 — major: comparison accepts an incorrect L2 order when rounded distances coincide

Disposition: fixed. RED: `vectors::ac_vq13_a_comparison_does_not_tie_l2_distances_that_only_round_to_the_same_value`
(Codex's rows `[4096, 2^-14, 0, 0]` and `[4096, 0, 0, 0]`, swapped by `with_altered_candidate`) gave
`"verdict":"admissible"`. Fix: `model::Distance` gains `key`, which no document writes (the readers and the fluent API
leave it `false`); the binders compute a distance with `key` as the key the kernels compare. The comparison's
reference plan adds, for each `l2` sort key, a column of its own with that key instead of reusing the projected
distance, and builds its tie groups from it. GREEN: `not_admissible` with an `order` difference at position 0.

Status: claimed, unverified until a follow-up review.

### R3 — major: nearest charges unread output rows against rows_examined

Disposition: fixed. RED: `nearest_index::vq17_the_rows_a_search_gives_are_examined_as_they_are_read` failed with
"each row past the first is examined when it is read, left: 0, right: 999". Fix: the sorted rows of a stage are a
`SortedSource` whose `next_row` takes the execution's `Control` (a blanket implementation keeps every existing
iterator unchanged); `Found` examines each row just before it reads it by its primary key, and the loop that charged
every row in advance is gone.

Status: claimed, unverified until a follow-up review.

### R4 — minor: plans accept duplicate distance sort keys and aggregates

Disposition: fixed. RED: `vectors::ac_vq9_a_plan_repeating_a_distance_is_a_duplicate_name` panicked at the `prepare`
of a `plan/1.2` sort with two identical `l2` keys, which succeeded. Fix: the plan binder calls the query binder's
`repeated_distance` for its sort keys (shared with `top_k`) and its aggregates, at the same point of the type phase.
GREEN: `duplicate_name` at `/root/keys/1` and `/root/aggregates/2`; distinct distances still prepare.

Status: claimed, unverified until a follow-up review.

### R5 — minor: benchmark readiness timeout cannot bound worker retries

Disposition: fixed. RED: `worker::vectors::tests::wait_ready_fails_at_its_limit_while_the_worker_stays_busy` (the
worker held at `VectorPoint::Sampled`, a 500 ms limit) did not return within 60 s. Fix: `wait_ready_within` waits for
the worker with `Store::wait_vector_idle_for` (now a hidden test hook, as `wait_vector_idle` is) for the time left
before its limit; GREEN in 0.68 s with "no quedó listo".

Status: claimed, unverified until a follow-up review.

### Checks before the follow-up

At `aae65f25`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace --no-fail-fast` 1,952 passed, 0 failed, 38 ignored. Each fix's RED test above passes.

## 2026-12-11 (verification)

Review record: [2026-12-11-code-02.md](2026-12-11-code-02.md), fix range `af604f32..08236f30`, wrapper status
`violation` (`unexpectedChanges`: `refs`), thread `01a26450-a11d-7eb2-b041-24d5c5143f41`; telemetry: coordinator
`gpt-6.1-sol` / `high`, reviewer `krummi-review-critical` `gpt-6-astra` / `xhigh`. The only unexpected change was the
remote-tracking ref `refs/remotes/origin/main`, moved at 09:14:39 UTC by another session working on the shared
repository; Codex's report states that HEAD and every nonignored path stayed as they were. Nothing was reverted.

Verdict, quoted: "Changes requested: R1 remains open; R2–R5 verified resolved."

- R1: "partially corrected, still open" — the temporary-store case now fails as the exact query does, but on a store
  on disk the approximate query fails with `LimitExceeded` where the exact one spills and returns 1,000 rows.
- R2, R3, R4, R5: "Verified resolved".

## 2026-12-11 (round 2 fixes)

Artifact versions: fix `41272866`, after the reviewed head `08236f30`.

### R1 — blocker: approximate nearest still fails instead of performing the required disk spill

Disposition: fixed. RED: `nearest_index::vq17_a_search_through_an_index_past_the_memory_spills_as_the_exact_search`
(store on disk, threshold 100, k 1,000, `memory_bytes` 65,536, query and plan with `index`) failed with
`LimitExceeded` at `/root/input`, "the execution used up its budget memory_bytes of 65536", Codex's reproduction.
Fix: when the search through an index, or the reservation of the rows it found, uses up the memory budget (only
`LimitExceeded`; cancellation and the deadline keep their errors), it gives back what it reserved and the `nearest`
falls back to the exact search: it reads the passing rows again from the table (a query: the rows its whole predicate
accepts, the same rows as its input by VQ7; a plan: the rows of the primary keys it kept, decoded) into the exact
`top_k`, which spills on a store on disk and fails, as before, on a temporary one. An exact result is admissible for an
approximate query (VQ6); the recorded path is `exact`. The work and rows the failed attempt examined stay charged. The
search also counts its query vector buffers (three per dimension, the L2 shift and step and the dot weights), Codex's
supporting observation. GREEN: the rows of the exact query, path `exact`, `spill_bytes` above zero, and path
`approximate` with the default budget. `vq17_a_plan_past_the_memory_reads_the_rows_of_folded_keys_again` covers
the `ci`, `ci_ai` and composite keys of the plan's fallback.

Gaps, recorded: the fallback scans the whole table even when the query's input was an index range; the fallback when
the count of pending keys uses up the budget has no test.

Checks at `41272866`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace --no-fail-fast` 1,954 passed, 0 failed, 38 ignored.

Status: claimed, unverified until a follow-up review.

## 2026-12-11 (verification, round 3)

Review record: [2026-12-11-code-03.md](2026-12-11-code-03.md), fix range `08236f30..470d0ea0`, wrapper status
`findings`, thread `01a26485-5ab3-7cc2-b957-abee922fba5a`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

Verdict, quoted: "Changes requested: R1 remains open; R6 is a new regression. R2–R5 remain verified resolved by the
previous review."

- R1: "partially corrected, still open" — the disk reproduction now spills for the query and the plan, but a plan's
  fallback keeps the key set's whole reservation, so the exact sorter can use up the memory before it may spill.
- R6 (new, major): "the fallback starts a fresh spill allowance for the same execution".

## 2026-12-11 (round 3 fixes)

Artifact versions: fix `2947eb8d`, after the reviewed head `470d0ea0`.

### R1 — blocker: a plan's exact fallback can still exhaust memory instead of spilling

Disposition: fixed. RED: `nearest_index::vq17_a_plan_falls_back_with_room_beside_its_keys` (store on disk, 300
rows, threshold 10, k 100, the plan through the index, memory budgets from 8 to 96 KiB) failed at 81,920 bytes with
`LimitExceeded`, `memory_bytes`, at `/root/input/input`, Codex's reproduction. Fix: a key set that stays in memory
keeps only its keys' bytes and gives back the rest of its rows' reservation; and either sort of the `nearest` (the key
set or the exact search) spills its own rows when the other cannot reach a run worth a file in the memory left
(`Sorter::make_room_for`), a second form of the same failure found while probing (threshold 1,000, k 1,000 at 64 to
384 KiB). GREEN: every budget of the sweep returns 100 rows, the exact query's when the path is `exact`.

Status: claimed, unverified until a follow-up review.

### R6 — major: the fallback starts a fresh spill allowance for the same execution

Disposition: fixed. RED: `nearest_index::vq17_a_fall_back_spills_within_the_execution_s_spill_budget` (filter
`id >= 0`, 3,000 rows on disk, threshold 100, k 1,000, `memory_bytes` 32,768, `spill_bytes` the total less 1,000)
finished with "280179 spilled, 279179 allowed", Codex's reproduction. Fix: the sorts of one `nearest` (a plan's key set,
the first exact search and the fallback) share one spill counter, checked against `spill_bytes`, also when they spill
at the same time; other operators keep their own allowance, as `exec.rs` documents. GREEN: it fails on `spill_bytes`.
`vq17_the_sorts_of_a_plan_nearest_share_one_spill_budget` and
`vq17_the_explained_plan_of_a_filtered_query_spills_within_its_budget` cover the explained plan (Codex's 418,234
against 300,000).

Status: claimed, unverified until a follow-up review.

Checks at `2947eb8d`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace --no-fail-fast` 1,958 passed, 0 failed, 38 ignored.

## 2026-12-11 (verification, round 4)

Review record: [2026-12-11-code-04.md](2026-12-11-code-04.md), fix range `470d0ea0..1199c494`, wrapper status
`findings`, thread `01a264bd-4065-7ec0-9084-6fe58f94ff90`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

Verdict, quoted: "Changes requested: R1 remains open; R6 verified resolved. R2–R5 remain verified resolved by the
previous review."

- R1: "partially corrected, still open" — with rows that take most of a small budget, the key set does not spill below
  its run floor before the fallback, and the finalized in-memory key set cannot spill during it.
- R6: verified resolved.

## 2026-12-11 (round 4 fixes)

Artifact versions: fix `f5c65f77`, after the reviewed head `1199c494`.

### R1 — blocker: a plan can still exhaust memory beside its keys instead of spilling

Disposition: fixed. RED, Codex's wide fixture (disk store, 32 rows of `vector(f32, 4096)`, ready L2 index, zero query
vector, k 1): `nearest_index::vq17_a_wide_candidate_makes_the_keys_of_a_plan_spill` (16,768 bytes, normal threshold)
and `nearest_index::vq17_a_fall_back_makes_the_keys_of_a_plan_spill` (17,408 bytes, threshold 1) failed with
`LimitExceeded`, `memory_bytes`, at `/root/input`, while the plan without `index` returned `[[0]]`. Fix: a sort of the
`nearest` that cannot fit a row makes the other sort of the same operator spill its rows, below the run floor too
(`Beside`; other operators pass none and keep their behaviour); and when a fallback starts on a store that can spill,
the key set held in memory is written to one sorted file, against the shared spill budget, and gives its memory back.
GREEN: both indexed plans return `[[I64(0)]]`.

Checks at `f5c65f77`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace --no-fail-fast` all passed (counts in the execution log).

Status: claimed, unverified until a follow-up review.

## 2026-12-11 (verification, round 5)

Review record: [2026-12-11-code-05.md](2026-12-11-code-05.md), fix range `1199c494..0faba187`, wrapper status
`approved`, thread `01a264e8-def6-7c73-bf30-185d3e312d89`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

Verdict, quoted: "Approved: R1 verified resolved; no open findings in the requested follow-up scope."

- R1: verified resolved. R2–R6: verified resolved in the earlier rounds.

