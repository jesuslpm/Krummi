# Vectors in queries (17.4) code review resolutions

Resolutions of [2026-12-11-code.md](2026-12-11-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-11

Artifact versions: reviewed range `94e2ad9c..af604f32`; fixes in `37a42b33` (R5), `1b09319f` (R4), `1134dfae` (R2)
and `aae65f25` (R1, R3), recorded in T11 and T12 of [queries-vectors.md](../../../odd/tasks/queries-vectors.md).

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
