# Vector query performance (R1–R3 of the 2026-12-12 analysis) code review resolutions

Resolutions of [2026-12-13-code.md](2026-12-13-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-13

Artifact versions: reviewed range `7206929e..f621a228`; fixes `bb3518b8` (R1), `c129fcd2` and `72c0647e` (R2),
`37438944` (R4), `a7a1062f` (R3's W33 follow-up). The final-head measurements for R3 are recorded below.

### R1 — major: LIMIT can favor a noncovering index by reducing its predicate charge

Disposition: fixed. Reproduced through the public interface with the report's fixture:
`under_a_limit_a_path_that_fetches_rows_pays_the_same_predicate` (`crates/krummi-query/tests/planner.rs`) chose
`index ix_a` at LIMIT 1 before the fix (RED: left `"index ix_a"`, right `"index ix_a_cover entries"`). The predicate is
now charged per row over the rows the path reads, at most the limit's when the limit can stop it, whatever reading
them costs (`filtered_total` in `crates/krummi/src/query/plan.rs` takes the input rows, not `filter * input / read`).
The test checks LIMIT 1, 5 and 100. `planner` 16 passed and `key_lookup` 13 passed after the fix.

Status: claimed, unverified until a follow-up review.

### R2 — major: eager nearest preparation rejects zero-neighbor queries and misattributes memory failures

Disposition: fixed. Reproduced through the public interface: `vq17_the_prepared_query_vector_counts_at_the_path_of_its_nearest`
(`crates/krummi-query/tests/nearest.rs`), with one 4,096-dimension `f32` row, a query and a plan `nearest` over a scan.
Before the fix `k` 0 with a budget of 0 failed with limit exceeded (RED at the first assertion). Now:

- the prepared bytes count at the path of the `nearest` that orders by the distance (`Queries::new` takes the path;
  `crates/krummi/src/query/statement.rs` passes `bound.paths.nearest`, `crates/krummi/src/query/plan_exec.rs` the first
  `nearest` of the tree), and the scan's path otherwise;
- an execution that gives no row prepares nothing: a query whose `count` (a `limit`'s, or a `nearest`'s `k`) is 0, and
  a plan whose root's rows come, through operators of one input, from a `nearest` of `k` 0.

The test asserts `k` 0 with budget 0 gives no row, and `k` 1 with budget `8 * 4096 - 1` fails with limit exceeded at
`/root`, for both documents. The RDD review of the fixes (lineage `review-5f4e4dffda0ac61b`) warned that the first
version skipped every distance of a plan when its first `nearest` had `k` 0; reproduced with
`vq5_a_nearest_of_k_0_leaves_the_other_nearest_of_its_plan_its_rows` (a `key_union` of two `nearest`, RED: no rows for
`k` 0 and 5) and fixed in `72c0647e`. `nearest` 20 passed, `nearest_index` 34 passed, `vectors` 24 passed.

Status: claimed, unverified until a follow-up review.

### R3 — minor: retention evidence omits final accounting overhead and cold-residency validation

Disposition: fixed for the final-head timing; qualified for the cold residency, as the report suggests.

- Final head: measured on Kubuntu, base `040abdbb` against the head of the fixes (L17–L18 of
  `odd/done/queries/vector-query-performance.md`). At `37438944` (`work/runner/20261213T164326.703Z-374389440b41-run`):
  W38 1.321 and W39 1.049 op/s head/base in 20 rounds, the head slower in none; `vector_queries` alternated with R3,
  W38 p50 4.18–4.23 ms against 4.16–4.20 and threshold p50 13.50–13.64 ms against 13.39–14.59; `planner_crossover`
  regret 0.1/1.2/1.5/0.9 % at 75/500/1,500/3,500 B (R1: 0.0/1.3/2.1/1.4 %). The one-round all-load A/B put W2, W5,
  W17, W18 and W33 more than 3 % apart; ten rounds (`work/runner/20261213T174056.240Z-374389440b41-run`): W2 0.991,
  W5 1.001, W17 1.017, W18 1.018, W33 0.986 (slower in 7 of 10). W33 reads a row by key with a prepared statement; the
  R2 fix cloned the scan's path for each execution even without a distance, removed in `a7a1062f`. Ten rounds at
  `a7a1062f` (`work/runner/20261213T182718.262Z-a7a1062f3819-run`): W33 0.996 (4 of 10), W34 1.013, W35 1.003.
  `72c0647e` and `a7a1062f` change only the preparation of distance vectors at the opening of an execution.
- Cold residency: not measured. Evicting the store from the page cache needs administrator tools (RAMMap on Windows,
  as in L11 of `odd/done/queries/queries-planner-io.md`), which the Linux runner does not use. `disk_fetch` itself is
  unchanged (`crates/krummi/src/query/plan.rs`, `disk_fetch`); its effective fetches and `LOOK_BELOW` are multiplied by
  `1 + FILTER` because the full scan they were calibrated against now pays `ROW + FILTER` per row (`ROW` is 1.0), so
  the ratio of an index's fetches to the scan, and with it the crossover measured on the disk, stays the one
  queries-planner-io measured, but for the entries' own cost, which is not scaled. No warm-cache figure was used to
  change it. The closing report states that the disk branch was not measured cold in this run.

Status: claimed, unverified until a follow-up review.

### R4 — minor: crossover test names and a helper comment retain obsolete thresholds

Disposition: fixed in `37438944`: `an_index_of_a_small_table_is_read_up_to_about_ten_per_cent_of_the_rows`,
`an_index_in_the_order_of_the_table_is_read_up_to_nearly_half_of_the_rows`,
`an_index_in_the_order_of_a_table_of_large_rows_is_read_up_to_nearly_half_of_them`, and the helper's comment ("Between
about 4 % and nearly half of the rows"). Earlier closing reports keep the old names as history.

Status: claimed, unverified until a follow-up review.

Checks before the follow-up, at `a7a1062f`: the reproductions of R1 (`under_a_limit_a_path_that_fetches_rows_pays_the_same_predicate`)
and R2 (`vq17_the_prepared_query_vector_counts_at_the_path_of_its_nearest`,
`vq5_a_nearest_of_k_0_leaves_the_other_nearest_of_its_plan_its_rows`) pass; `cargo fmt --all --check` and
`cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace --no-fail-fast` 1,968 passed,
0 failed, 38 ignored (`work/codex-fix3-checks.log`).

Review record: [2026-12-13-code.md](2026-12-13-code.md), wrapper status `findings`, `threadId`
`01a27032-36f9-7c30-a8d2-786e30a676b4`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`.

## 2026-12-13 (verification)

Follow-up [2026-12-13-code-02.md](2026-12-13-code-02.md) over `f621a228..a7a1062f`, wrapper status `findings`, verdict
"Changes requested", `threadId` `01a270d8-fafc-7ae2-823c-7b5b334bf350`; telemetry: coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. Outcomes, quoted:

- R1: "verified resolved".
- R2: "still open; partially corrected": a plan still prepared every distance before opening its tree, so a
  `key_union` of two `nearest` of `k` 0, and a `nearest` over one of `k` 0, failed with a budget of 0, and the memory
  was charged at the first `nearest`'s path whichever searched.
- R3: "partially resolved; residency portion still open": "The final-accounting portion of original R3 is verified
  resolved; the cold-residency acceptance portion is not verified".
- R4: "verified resolved".

## 2026-12-13 (round 2)

Artifact versions: fix `14953276` (R2), then `214453ce` (its W39 cost, below).

### R2 — major: plan preparation still charges empty branches and uses the wrong nearest path

Disposition: fixed. Reproduced through the public interface with the report's three plans:
`vq17_a_plan_prepares_the_query_vectors_of_the_branches_that_search` (`crates/krummi-query/tests/nearest.rs`; RED: the
union of two `nearest` of `k` 0 failed with limit exceeded at budget 0). A plan no longer prepares its query vectors
when it opens: `Queries::copied` copies them, and the sources whose rows hold the distances (a scan, a `key_lookup`, a
key set) prepare them before they give their first row (`preparing` in `crates/krummi/src/query/tree.rs`,
`Queries::prepare` in `crates/krummi/src/query/extract.rs`), counted at the path of the `nearest` above that source,
else at the stages' `nearest`, else at the scan's. A source below a `nearest` of `k` 0 is never read and prepares
nothing; in the third plan only the second branch reads its scan, so the charge carries `/root/inputs/1`. A query, one
chain, still prepares when it opens, at its `nearest`'s path, and nothing for a `count` of 0. The test checks the three
plans and the second branch's row with enough memory. `nearest` 21, `nearest_index` 34, `vectors` 24, `planner` 16 and
the `krummi` library 280 passed; `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`
clean; `cargo test --workspace --no-fail-fast` 1,969 passed, 0 failed, 38 ignored (`work/codex-fix4-checks.log`).

Status: claimed, unverified until a follow-up review.

### R3 — minor: cold-residency acceptance remains unverified

Disposition: pending. The limitation stays explicit; T4 of `odd/done/queries/vector-query-performance.md` now says the cold
residency is pending. A matched cold-resident planner measurement needs the store evicted from the page cache, which
this run cannot do without administrator rights; whether to measure it, and how, is the user's decision.

Status: pending.

### R2 follow-up — the cost of `14953276` on W39

Kubuntu, head against head, ten rounds: W39 `a7a1062f` → `14953276` 0.951 op/s, slower in 10 of 10
(`work/runner/20261213T202508.336Z-14953276f00c-run`). W39 is a query; its only change there was reading the prepared
vectors through `Arc<Prepared>` and a `OnceLock`. `214453ce` keeps a query's vectors, prepared when it opens, in a
ready `Arc<[_]>` as at `a7a1062f`, and only a plan's are deferred: `a7a1062f` → `214453ce` W39 0.999 (0 of 10), W38
0.991 (6 of 10) (`work/runner/20261213T204356.375Z-214453ce5d40-run`). No bench load reads distances in a plan, so a
plan's deferred read is not measured. Checks at `214453ce`: `cargo fmt --all --check` and `cargo clippy --workspace
--all-targets -- -D warnings` clean; `cargo test --workspace --no-fail-fast` 1,969 passed, 0 failed, 38 ignored
(`work/codex-fix5-checks.log`); the R2 reproductions pass.


## 2026-12-13 (verification 2)

Follow-up [2026-12-13-code-03.md](2026-12-13-code-03.md) over `a7a1062f..214453ce`, wrapper status `findings`, verdict
"Changes requested", `threadId` `01a27146-62e9-76a3-bc3c-215464eb4da9`; telemetry: coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. Outcomes:

- R2: "still open; partially corrected": the first source to give a row prepared every distance of the plan, at its
  own path, so an unread `nearest` of `k` 0 still took memory and another `nearest`'s vector carried the wrong path.
- R5 (new, major): `Prepared::build` collected the prepared array with an infallible allocation.
- R3: the cold residency still open.

## 2026-12-13 (round 3)

Artifact versions: fix `3a428d9d` (R2, R5).

### R2 — major: plan preparation still includes inactive distances and charges them to the first live source

Disposition: fixed. Reproduced with the report's plans: `vq17_each_nearest_of_a_plan_prepares_its_own_query_vector`
(`crates/krummi-query/tests/nearest.rs`; RED: the union of a `nearest` of `k` 0 and one of `k` 1 failed at 50,000 bytes,
having reserved both vectors). Each distance of a plan now has its own slot (`Slot` in
`crates/krummi/src/query/extract.rs`), and each node that reads distances prepares only the ones it reads, before it
reads its first input row, at its own path: a `filter` those of its predicate, a `sort`, `top_k` or `nearest` those of
its keys and kept columns, an `aggregate` those of its columns (`distances` and `preparing` in
`crates/krummi/src/query/tree.rs`), and the stages above the tree those they read, at their `nearest`'s path or the
scan's (`stage_reads` in `crates/krummi/src/query/plan_exec.rs`). The test checks the union with `k` 0 and 1 (one
vector, one row), with `k` 1 and 1 (the second vector fails at `/root/inputs/1`), and a scan beside two `nearest` of
`k` 0 with 1,000 bytes. The earlier R2 tests still pass.

Status: claimed, unverified until a follow-up review.

### R5 — major: the fix introduces an infallible allocation for the prepared result array

Disposition: fixed in `3a428d9d`: the prepared array of a query (`Queries::new`) and the slots of a plan
(`Queries::copied`) reserve their length with `krummi_tx::try_reserve` before they are filled, as the copies already
did. No allocation-failure injection test: the repository has no hook for it on this path.

Status: claimed, unverified until a follow-up review.

### R3 — minor: cold-residency acceptance remains unverified

Disposition: pending, unchanged: the user's decision.

Checks at `3a428d9d`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace --no-fail-fast` 1,970 passed, 0 failed, 38 ignored (`work/codex-fix6-checks.log`); the R2
reproductions of the three rounds pass.
Kubuntu, `214453ce` → `3a428d9d`, ten rounds: W39 0.996 op/s (slower in 1 of 10), W38 1.008 (0 of 10)
(`work/runner/20261213T215135.687Z-3a428d9d9757-run`).


## 2026-12-13 (verification 3)

Follow-up [2026-12-13-code-04.md](2026-12-13-code-04.md) over `214453ce..3a428d9d`, wrapper status `findings`, verdict
"Changes requested", `threadId` `01a27172-05c9-78a3-a97a-eda12a41ae41`; telemetry: coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. Outcomes:

- R2: still open: the positions of an aggregate's results (`0..n`) were taken as extraction numbers, so an
  `aggregate` over a `nearest` of `k` 0 prepared its query vector and failed with a budget of 0 at `/root`.
- R5: "Verified resolved in its original scope."
- R6 (new, major): the consumer lists (`stage_reads`, `positions`, `distances`) were built with infallible
  allocations each time an execution opened.
- R3: the cold residency still open.

## 2026-12-13 (round 4)

Artifact versions: fix `fbdb52a7` (R2, R6).

### R2 — major: aggregate positions trigger the preparation of an inactive nearest

Disposition: fixed. Reproduced with the report's plan:
`vq17_an_aggregate_over_a_nearest_prepares_no_query_vector_for_its_results` (`crates/krummi-query/tests/nearest.rs`;
RED: `aggregate [min(id), max(id), count(id)]` over a `nearest` of `k` 0 with a budget of 0 failed with LimitExceeded
at `/root`). The tree builder now records whether a node's rows are an aggregate's (`Built::aggregated`,
`Template::aggregated` in `crates/krummi/src/query/tree.rs`). A node over such rows, and the stages over such a root
(`StageReads::new` in `crates/krummi/src/query/plan_exec.rs`), read no distance. The test returns the aggregate's row.

Status: claimed, unverified until a follow-up review.

### R6 — major: infallible allocations for the execution-time consumer lists

Disposition: fixed in `fbdb52a7` by removing the lists from the execution. Each `filter`, `sort`/`top_k`/`nearest`
and `aggregate` node gets the numbers of the distances it reads (`distance_numbers`) when the tree is built. The
stages of a route get theirs, and their `nearest`'s path, when the plan compiles (`StageReads` in `Route::KeySet` and
`Route::General`). Opening an execution only clones those `Arc`s. `stage_positions` (formerly `stage_reads`) and
`positions` now run only at compile time, next to the builder's other allocations.

Status: claimed, unverified until a follow-up review.

### R3 — minor: cold-residency acceptance remains unverified

Disposition: pending, unchanged: the user's decision.

Checks at `fbdb52a7`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 1,971 passed, 0 failed, 38 ignored (`work/codex-fix7-checks.log`); the R2 reproductions of
the four rounds pass. Not measured: the query route (`statement.rs`) is unchanged, and no bench load runs a plan.

## 2026-12-13 (verification 4)

Follow-up [2026-12-13-code-05.md](2026-12-13-code-05.md) over `3a428d9d..fbdb52a7`, wrapper status `violation`
(`unexpectedChanges`: `odd/done/queries/vector-query-performance-phases.tsv`), verdict "Changes requested", `threadId`
`01a2718d-793b-7963-9fc1-8083d67bf658`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`. Claude caused the violation: right after the wrapper started, Claude relabelled the run's own
phase mark from `wait` to `review` in that file. The file holds only that line and the chain's `bg-end`, and the report
records its hash unchanged across Codex's checks. Nothing was reverted. Outcomes:

- R2: "verified resolved".
- R6: still open: the lists moved to compilation still used infallible `collect`, `extend` and `push`
  (`distance_numbers`, `stage_positions`, `positions`). Compilation can also run during an execution when the index
  state changes.
- R3: still open.

## 2026-12-13 (round 5)

Artifact versions: fix `1f22d21f` (R6).

### R6 — major: consumer-list allocations remain infallible after being moved to compilation

Disposition: fixed. The tree builder no longer builds the lists. After the tree is built, `Template::read_distances`
(`crates/krummi/src/query/tree.rs`) walks it once and fills each node's distances. `StageReads::new`
(`crates/krummi/src/query/plan_exec.rs`) does the same for the stages, and `CompiledPlan::new` propagates the error.
Both walks find the distances through `DistanceFinder`, which reserves each number with `krummi_tx::try_reserve`. The
list keeps each distance once, so it grows only with the distinct distances found. `each_position`
(`crates/krummi/src/query/lower.rs`) replaces `positions`: it calls a fallible closure per position and allocates
nothing. A node that reads no distance keeps `None`.

The test is `vq17_preparing_a_plan_fails_with_out_of_memory_at_the_list_of_its_distances`
(`crates/krummi-query/tests/nearest.rs`). It fails each `Op::Alloc` point of `prepare` in turn, for a plan with a
`nearest` over a table scan. Every failure must be `OutOfMemory`, and one of them must request one number's bytes. It
is RED against the `fbdb52a7` sources: no failure, `[]`. The round-3 resolution said the repository had no hook for
allocation-failure injection on this path. That was wrong: `Op::Alloc` is that hook.

Kept: the stages' `nearest` path is turned into an `Arc<str>` once, at compilation. That is the same conversion the
builder already makes for every node's path.

Status: claimed, unverified until a follow-up review.

### R3 — minor: cold-residency acceptance remains unverified

Disposition: pending, unchanged: the user's decision.

Checks at `1f22d21f`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test --workspace` 1,972 passed, 0 failed, 38 ignored (`work/codex-fix8-checks.log`). Not measured: the query
route is unchanged.

## 2026-12-13 (verification 5)

Follow-up [2026-12-13-code-06.md](2026-12-13-code-06.md) over `fbdb52a7..1f22d21f`, wrapper status `findings`, verdict
"Changes requested.", `threadId` `01a271a8-6290-7222-aef9-754638caaba5`; telemetry: coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. Outcomes:

- R6: "verified resolved".
- R3: still open (minor), "Validación con datos fuera de caché aún pendiente".

The loop ends after six rounds: the only open finding, R3, is pending the user's decision.

## 2026-12-14

### R3 — minor: cold-residency acceptance remains unverified

Disposition: accepted as is by the user ("Acepto el hallazgo como está.", 2026-12-14). The cold-residency validation
is not run: evicting the page cache on the Kubuntu runner needs administrator rights. The finding stays open in the
reviewer's report; Codex's verdict is unchanged.
