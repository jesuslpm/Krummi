# vector-query-performance

Objective: try the experiments R1, R2 and R3 of the Codex vector-query performance analysis of `040abdbb` and keep only
those that pay. Branch `feat/queries-vectors`, delivery `ask-on-risk`, runner `cargo test --workspace`; measurements on
Kubuntu through `scripts/runner/Invoke-Linux.ps1`. No PRD: optimization with no product change. Estimate 5 to 9 h;
start 2026-12-13 09:21:05 UTC.

## Specs

Source: [docs/reviews/queries-vectors-performance/2026-12-12-code.md](../../../docs/reviews/queries-vectors-performance/2026-12-12-code.md).
Baseline of every experiment: `040abdbb35bd2c236db0894a42a86c5db51766d1`.

- **S1 (R1).** "add a candidate-specific predicate CPU term, gated by an actual predicate and `needs_filter`, using
  already-derived input cardinality and a measured predicate cost; keep it separate from the sort surcharge."
  "Reuse actual input cardinality, not `fetched` or weighted read cost. Partial consumption still evaluates the
  **whole** predicate. Do not charge a nonexistent filter to W39. Account for early LIMIT/short circuit; keep
  `looked_cost` and primary-list shortcut comparisons consistent. Do not change `disk_fetch` from warm-cache evidence
  or force by workload/index name." "Keep only if W38 reaches 0.80 repeatedly without regression"; "Validate existing
  `planner_crossover` at widths 100/500/1,500/3,500 bytes with `seq/grp/rnd`, selectivities and residency."
  "Run W33–W39 and N11's initial all-load A/B, then 10–20 rounds for affected or >3% loads; watch W35's recorded 1.5%
  Linux regression."
- **S2 (R2).** "test one internal combined event for normal short-key postings, preserving Entry processing before
  exactly the same memory delta and reservation before allocation/use; keep existing paths for long keys and other
  events." "retain VQ17's immediate charging, exact failure boundary, cancellation/deadline precedence,
  examined/usage counts, memory meter events and fallback/spill. In particular retain the long-key ordering where
  errors can occur between Entry and Memory." "Require a reproducible net gain and W39 ratio ≥0.80"; "Run public
  nearest/budget/cancellation/usage tests, including `cargo test --locked -p krummi-query --test nearest_index vq17_`".
- **S3 (R3).** "test a fallibly prepared F64 query layout for F32/L2, preserving the existing 16 lane assignments,
  every accumulation and reduction order, and all other metric/element paths." VQ3: "idéntico bit a bit en toda
  plataforma y con cualquier plan". "Do not change precision, use FMA, reassociate reduction, approximate square root
  or compare a differently rounded threshold. Count the new buffer in the execution budget before use, preserve failure
  paths, and watch small dimensions/k=0/null queries." "Retain only a repeated material improvement after preparation
  and memory are included, with unchanged bits and no regressions."
- **S4 (measurement).** Common A/B: `python3 scripts/bench/ab_loads.py "$KRUMMI_RESULTS/ab-stores" "$BASE_BIN"
  "$VARIANT_BIN" 20 "$KRUMMI_RESULTS/ab.md" W38` on Kubuntu, isolated builds, same flags. An experiment that does not
  pay is reverted.
- **S5 (closing).** Checks of `CLAUDE.md`, RDD on each work-unit commit, Codex cross review of the whole range, closing
  report.

Out of scope: R4 (lazy fallback sorter, ceiling 0.25 % Q, user accepted R1–R3 only).

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S1 | inline | done, kept (W38 1.349) | `a38ee1a1` (L3, L4, L10) |
| T2 | S2 | inline | done, kept (W39 1.042) | `1624509c` (L5, L10) |
| T3 | S3 | inline | done, kept (threshold about 9 %) | `ccd845a2`, `f621a228` (L5, L10, L11) |
| T4 | S4 | inline | done warm, no regression; cold residency pending (Codex R3) | L7, L8, L10, L14, L17, L18 |
| T5 | S5 | inline | done; Codex R3 pending the user | L15–L25, `bb3518b8`..`1f22d21f` |

Route evidence: each unit is a bounded change in `crates/krummi/src` whose keep/drop decision depends on Linux
measurements taken one at a time (the runner is serial), so no writer trigger fires.

## Log

- **L1 (user request, 2026-12-13).** To the proposal «¿Lo commiteo y preparo la corrida ODD con R1, R2 y R3?», the user
  answered «Sí»; to the estimate «Entre 5 y 9 horas. ¿Arranco?», «Sí, empieza».
- **L2 (plan).** Codex's report committed in `7206929e`. The Engram pull/import was skipped: this copy is on
  `feat/queries-vectors`, not `main`.
- **L3 (T1, evidence before the change).** Base probe on Kubuntu, `work/runner/20261213T093110.836Z-7b482bbe4da7-run`
  (probe commit `7b482bbe` on the local branch `wip/r1-probe`, the uncommitted example `w38_paths` over `7206929e`):
  W38 through each path, five rounds of 100 searches: full scan 5.60-5.79 ms per search, `ix_cat` forced 4.18-4.41 ms,
  direct 3.88-3.99 ms (ratio about 0.92 through `ix_cat`, 0.69 through the scan); same checksum on all three. Planner:
  full scan 183,048 against `ix_cat` 187,485. Predicate probe (full scan of the W38 table, nothing passes): one equality
  40.8-42.9 ns per row, two 54.3-61.0, four 75.6-78.2, so about 12 ns per comparison over about 29 ns of reading. Codex's
  profile agrees: input access costs about the same through the scan (100,000 rows) as through `ix_cat` (10,000
  fetches), and the predicate is the difference. `planner_crossover --filas 200000`, in memory, widths 75/500/1,500/3,500:
  the measured crossovers are 1.3 to 2 times the model's (rnd 70/100/200/200 per mille against 50/50/100/160; grp
  130/250/350/300 against 100/130/160/300). Replaying the measured times with a predicate cost F per scanned row, the
  regret of the planner's choices (time chosen over the best, summed per width) goes from 1.1/3.2/7.4/0.2 % at F = 0 to
  0.2/1.5/4.7/0.5 % at F = 0.4; any F above 0.023 flips W38. Default taken: `FILTER = 0.4`, the measured ratio, not a
  value fitted to W38. The disk fetch costs (and `LOOK_BELOW`) scale by 1 + FILTER, so the crossovers measured with
  the files on the disk, against a scan that filtered too, stay those measured: no fresh cold-cache measurement in
  this run. The explain's cost model without values (`diagnose.rs`, PE12) is left as it was. Default taken.
- **L4 (T1, `a38ee1a1`).** `FILTER` in `choose` for every candidate that filters (`needs_filter`) when the query has
  a predicate, over the rows it reads (`keyed_cost` now returns them: points, estimated rows, sum for a union, the
  smaller side for an intersection), added outside the sort surcharge and limited as the reading is
  (`filtered_total`, `limited`); `looked_cost` compares with the same total; `Candidates::lookup` charges it to the full
  scan. RED: `a_full_scan_pays_for_filtering_every_row` with `FILTER = 0` picks the scan (20,000 against 20,507); GREEN
  with 0.4. Pinned model crossovers moved: `an_index_of_a_small_table_is_read_up_to_seven_per_cent_of_the_rows` (now
  about 10 %), `check_the_order_of_the_indexes` (together 46 %, one way 10/37 %, apart 5/17 %; the 3,500-byte `rnd`
  crossover is 20 % at one end and above 28 % at the other, so 23 and 28 left out; the disorder ranges widened to 35 %),
  `a_list_of_keys_competes_with_the_full_scan` (400 rows: 101 keys now beat the filtered scan, so 150 keys added).
  Checks before the commits: `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets -- -D warnings`
  clean, `cargo test --workspace --no-fail-fast` 1,962 passed, 1 failed (the key list test, fixed as above), 38
  ignored; then `key_lookup` 13 passed, `nearest_index` 34, `vectors` 23, `krummi --lib nearest` 5.
- **L5 (T2 `1624509c`, T3 `ccd845a2`).** T2: `Step::EntryHeld(bytes)` for a short-key posting the search holds and
  whose bytes pass its peak; otherwise `Step::Entry`; long postings keep `Entry`, the key read, then `Memory`. The
  query's `step` ticks then reserves, as two steps did. No RED: same observable behavior; `nearest_index` (VQ17
  included) and the unit tests pass. T3: `Exact` keeps `l2_f32`, the query's elements in `f64`, for L2 on `f32`,
  reserved fallibly (`try_reserve_exact`, the old kernel without it); `l2_squared_f32` keeps the lanes, tree and tail.
  Default taken: not charged to the memory budget, like the query copy it sits beside (`Queries::new` charges neither;
  at most 8 bytes a dimension). Test `prepared_f32_l2_keeps_the_bits_of_the_kernel` (lengths 1-70, 127-129, 768,
  extremes, zeros, equal vectors, an offset value; borrowed and owned) and the pinned golden bits pass.
- **L6 (RDD).** `gentle-ai review assess --base-ref 7206929e --committed-only` on `ccd845a2`: medium, `under_budget`
  (7 paths, 333 lines); pending until the measurements decide what stays, then the last slice.
- **L7 (T4, A/B on Kubuntu).** `work/runner/20261213T101006.654Z-ccd845a2b0e1-run` (builds in the four runs before it;
  governor `powersave`, 10:10-12:08 UTC). `ab_loads.py`, 20 rounds each, op/s branch / base:
  base → R1 W38 1.009 (1 of 20 slower), W39 1.002 (0 of 20); R1 → R2 W38 0.983 (5), W39 1.014 (2); R2 → R3 W38 0.982
  (4), W39 0.986 (4): all within the ±2 % noise of these loads. `vector_queries` threshold p50: R2 16.44, 15.65,
  15.42 ms; R3 14.10, 14.56, 14.14 ms (about 9 % faster, no overlap); W38 p50 4.44-4.59 ms in both (Codex's base
  5.88-6.05), W39 0.21-0.26 ms. `planner_crossover` with R1, regret against the faster path at 75/500/1500/3500 B:
  0.0/1.3/2.1/1.4 % (offline base 1.1/3.2/7.4/0.2 %, prediction 0.2/1.5/4.7/0.5 %). Open: the bench's W38 (6.3 ms/op)
  did not move with R1 while `vector_queries` W38 did; the bench opens a temporary store (`open_temporary`),
  `vector_queries` a file store. Probe of both on R3: `work/t4-probe.log`.
- **L8 (T4, the bench A/B was void).** The probe on R3 (`work/runner/20261213T121135.658Z-437c4229c800-run`) chooses
  `ix_cat` with a temporary store and with a file store alike (scan 223048, ix_cat 187420): ix_cat 4.15-4.33 ms,
  direct 3.84-4.12 ms, scan 5.25-5.31 ms a search. The cause of the flat W38 was the measuring script: its build
  named only `--example vector_queries --example planner_crossover`, so the `krummi-bench` binary copied as base, R1,
  R2 and R3 was one stale binary, and the three `ab_loads.py` runs of L7 compared it with itself. The
  `vector_queries` and `planner_crossover` figures of L7 stand (built per commit). Rerun with `--bin krummi-bench`
  and the binaries' SHA-256 printed: `work/t4-measure2.log`.
- **L9 (checks on `ccd845a2`).** `cargo test --workspace --no-fail-fast` (Windows): 1,963 passed, 0 failed, 38 ignored, exit 0 (`work/t4-tests.log`).
- **L10 (T4, the bench A/B rerun).** `work/runner/20261213T121541.349Z-ccd845a2b0e1-run` (builds in the four runs
  before it, each binary's SHA-256 distinct: base `e11c9eb4`, R1 `4b7264ee`, R2 `1a06133e`, R3 `676f223d`), 20 rounds,
  op/s branch / base: base → R1 W38 **1.349** (5.86 → 4.35 ms, 0 of 20 rounds slower), W39 1.072 (0 of 20); R1 → R2
  W38 0.993 (0 of 20), W39 **1.042** (0 of 20); R2 → R3 W38 **1.028** (0 of 20), W39 1.007 (1 of 20). Decision: the
  three stay (R1 W38 past 0.80, probe ratio 0.89-0.93; R2 a W39 gain with no slower round; R3 the threshold about 9 %
  and W38 2.8 %). S1's all-load A/B (one round of every load, base against R3) is running: `work/t4-all.log`.
- **L11 (T3, correction of the L5 default).** S3 quotes "Count the new buffer in the execution budget before use"; the
  L5 default (not charged) contradicted it. `Exact::prepared_bytes` (eight bytes an element for L2 on `f32`, else
  none) is reserved in the execution's `Control` before `Queries::new` prepares a distance's vector, and told first as
  `Step::Memory` by the search through a vector index (`Footprint`), before `Exact::new`. RED observed: the executed
  explain of an L2 distance counted 0 bytes against `dot` + 32 (`a_prepared_f32_l2_query_counts_in_the_execution_memory`);
  the index search's first step was `Memory(616)`, not `Memory(32)` (`a_search_tells_first_of_its_prepared_query`).
  The two wide-vector VQ17 tests add the 32,768 prepared bytes (`PREPARED`) to their budgets, so the candidate still
  takes most of what is left. The direct `nearest_exact` has no execution budget and is unchanged.
- **L12 (checks on `f621a228`).** `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets -- -D warnings` clean, `cargo test --workspace --no-fail-fast` 1,965 passed, 0 failed, 38 ignored (`work/t3-checks.log`).
- **L13 (RDD, last slice).** `gentle-ai review assess --base-ref 7206929e --committed-only` on `f621a228`: high,
  `process_boundary` (`crates/krummi/src/query/extract.rs`), 12 paths, 436 lines. Review of `7206929e..f621a228`,
  lenses reliability and resilience, consent granted, lineage `review-4461d015855ac5f9`: **approved**, acknowledged
  and burned. Advisory findings, informational, no blocker: R3-001 (WARNING, `nearest.rs:614-616`), R3-002
  (SUGGESTION, `nearest.rs:1665`), R3-003 (SUGGESTION, `nearest.rs:899-901`), R4-step-entryheld-public-variant
  (WARNING, `nearest.rs:614-616`); their text was not kept by the driver (ID, lens, location and severity only).
  The two warnings name the new `Step::EntryHeld` variant: `Step` is `#[doc(hidden)]`, documented "Not part of the
  interface", so no contract changes; no change made.
- **L14 (T4, the far loads).** The one-round all-load A/B of base against R3
  (`work/runner/20261213T135231.725Z-ccd845a2b0e1-run`) put W1, W4, W5, W25, W30 and W36 more than 3 % apart. Ten
  rounds of them (`work/runner/20261213T141541.985Z-ccd845a2b0e1-run`, `ab-far.md`, op/s branch/base, branch rounds
  slower): W1 0.978 (1 of 10), W4 0.989 (4 of 10), W5 0.950 (2 of 10), W25 0.982 (2 of 10), W30 1.003 (1 of 10),
  W36 1.053 (0 of 10), W37 1.055 (0 of 10). W1, W4 and W5 changed sign against the one-round run (1.050, 1.037,
  1.048) and the branch was slower in at most 4 of 10 rounds, so the gaps are noise; W25 and W30 run no planner or
  vector code. No load regresses; T4 is done.
- **L15 (T5, Codex R1).** [2026-12-13-code.md](../../../docs/reviews/vector-query-performance/2026-12-13-code.md) over
  `7206929e..f621a228`: `findings`, verdict "Changes requested". R1 (major, a limit lowered the predicate charge of a
  path that fetches rows) → fixed `bb3518b8`; R2 (major, the prepared vector failed `k` 0 under a small budget and
  failed at the scan's path) → fixed `c129fcd2`, `72c0647e`; R3 (minor, no final-head timing, no cold residency) →
  final head measured, cold residency qualified; R4 (minor, stale test names) → fixed `37438944`. Resolutions:
  [2026-12-13-code-resolutions.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-resolutions.md).
- **L16 (RDD, the Codex fixes).** `gentle-ai review assess --base-ref f621a228 --committed-only` on `37438944`:
  medium, `under_budget`, 6 paths, 219 lines; reviewed as the last slice (`CLAUDE.md`, *Closing*). Lenses reliability
  and resilience, consent granted, lineage `review-5f4e4dffda0ac61b`: **approved**, acknowledged and burned. Advisory
  findings: R3-k0-skips-all-queries and R4-plan-exec-first-nearest-k0 (WARNING, `plan_exec.rs`): a plan whose first
  `nearest` had `k` 0 prepared no distance for the others; reproduced (`vq5_a_nearest_of_k_0_leaves_the_other_nearest_of_its_plan_its_rows`,
  RED: no rows) and fixed in `72c0647e`. R3-filtered-total-limit-underestimate (WARNING, `plan.rs:499-503`): with a
  residual filter a limit reads more than its rows; the read cap `limited` makes the same assumption, so the two stay
  consistent; no change. R3-empty-nearest-path-fallback and R4-statement-empty-nearest-path (SUGGESTION,
  `statement.rs`): `bound.paths.nearest` is always set with a `nearest`, read as `cursor.rs` reads it; no change.
- **L17 (Codex R3, final head).** Kubuntu at `37438944`, the head of the Codex fixes but for `72c0647e`, which only
  changes when a plan with a `nearest` of `k` 0 prepares its vectors (build `work/runner/20261213T164245.944Z-374389440b41-run`,
  measurements `work/runner/20261213T164326.703Z-374389440b41-run`). A/B base `040abdbb` → head, 20 rounds
  (`ab-head.md`): W38 1.321 (5.46 → 4.13 ms, 0 of 20 slower), W39 1.049 (0 of 20 slower). One-round all-load A/B
  (`ab-all-head.md`): W38 1.329, W39 1.073, W33 0.949, W34 1.006, W35 0.998, W36 0.982, W37 1.001; more than 3 %
  apart besides: W2 0.969, W5 0.962, W17 0.966, W18 0.956. `vector_queries`, R3 against head alternated three times:
  W38 p50 4.16/4.20/4.19 against 4.19/4.18/4.23 ms, threshold p50 13.39/14.59/13.51 against 13.64/13.50/13.56 ms.
  `planner_crossover` regret against the faster path at 75/500/1,500/3,500 B: 0.1/1.2/1.5/0.9 % (R1 in L10, same
  computation: 0.0/1.3/2.1/1.4 %). Checks at `72c0647e`: `cargo fmt --all --check` and `cargo clippy --workspace
  --all-targets -- -D warnings` clean, `cargo test --workspace --no-fail-fast` 1,968 passed, 0 failed, 38 ignored
  (`work/codex-fix2-checks.log`).
- **L18 (Codex R3, far loads at the head).** Ten rounds base → `37438944` of the loads more than 3 % apart in L17
  (`work/runner/20261213T174056.240Z-374389440b41-run`, `ab-far-head.md`, op/s head/base, head rounds slower): W2
  0.991 (2 of 10), W5 1.001 (2 of 10), W17 1.017 (0 of 10), W18 1.018 (0 of 10), W33 0.986 (7 of 10). W33 reads one row
  by its key with a prepared statement (about 880 ns); the R2 fix cloned the scan's path (`Arc`) for each execution
  even without a distance, so `a7a1062f` resolves it only when a prepared vector is charged (`Queries::new` takes
  `Option<&str>`). `nearest` 20, `nearest_index` 34 and `vectors` 24 passed.  Ten rounds base → `a7a1062f` (`work/runner/20261213T182718.262Z-a7a1062f3819-run`, `ab-q-head2.md`): W33 0.996
  (4 of 10), W34 1.013 (0 of 10), W35 1.003 (0 of 10). No load regresses at the head.
- **L19 (T5, Codex R2).** [2026-12-13-code-02.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-02.md)
  over `f621a228..a7a1062f`: `findings`. R1 and R4 verified resolved; R2 still open in plans (an empty branch still
  prepared, and the charge carried the first `nearest`'s path) → fixed `14953276`: a plan copies its query vectors when
  it opens and the sources whose rows hold distances prepare them before their first row, at the path of the
  `nearest` above them; R3 → the cold residency pending, the user's decision. Checks at `14953276`: fmt and clippy
  clean, `cargo test --workspace --no-fail-fast` 1,969 passed, 0 failed, 38 ignored (`work/codex-fix4-checks.log`).
- **L20 (the cost of `14953276`).** Kubuntu at `14953276` (`work/runner/20261213T195224.123Z-14953276f00c-run`): base →
  head, 10 rounds, W38 1.329, W39 1.015 (0 of 10 slower); `vector_queries` alternated with R3: W38 p50 4.09–4.19 ms
  against 4.16–4.26, threshold 13.43–13.74 against 13.23–13.51, W39 0.23–0.24 against 0.21–0.22. Head against head,
  W39: `37438944` → `14953276` 0.956 (9 of 10 slower, `work/runner/20261213T200939.246Z-14953276f00c-run`),
  `a7a1062f` → `14953276` 0.951 (10 of 10, `work/runner/20261213T202508.336Z-14953276f00c-run`). W39 is a query, whose
  only change there is reading its prepared vectors through `Arc<Prepared>` and a `OnceLock`. `214453ce` keeps a
  query's vectors, prepared when it opens, in a ready `Arc<[_]>` as before, and only a plan's deferred; `a7a1062f` →
  `214453ce` (`work/runner/20261213T204356.375Z-214453ce5d40-run`): W39 0.999 (0 of 10), W38 0.991 (6 of 10). No load
  of the bench reads distances in a plan, so the deferred read of a plan is not measured.
- **L21 (T5, Codex R3).** [2026-12-13-code-03.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-03.md)
  over `a7a1062f..214453ce`: `findings`. R2 still open (the first source prepared every distance of the plan at its
  path) and R5 new (an infallible allocation of the prepared array) → fixed `3a428d9d`: one slot per distance, each
  prepared by the node that reads it (`filter`, `sort`/`top_k`/`nearest`, `aggregate`, the stages) before its first
  input row, at its path, and every array reserved with `try_reserve`; R3 pending. Checks at `3a428d9d`: fmt and
  clippy clean, 1,970 passed, 0 failed, 38 ignored (`work/codex-fix6-checks.log`).  Kubuntu, `214453ce` → `3a428d9d`, 10 rounds (`work/runner/20261213T215135.687Z-3a428d9d9757-run`): W39 0.996 (1 of 10
  slower), W38 1.008 (0 of 10).

- **L22 (T5, Codex R4).** [2026-12-13-code-04.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-04.md)
  over `214453ce..3a428d9d`: `findings`. R5 verified resolved. R2 still open (an aggregate's result positions were
  taken as distances) and R6 new (infallible consumer lists at execution) → fixed `fbdb52a7`: each node's distances
  and the stages' are found when the plan compiles, never among an aggregate's results. R3 pending. Checks at
  `fbdb52a7`: fmt and clippy clean, 1,971 passed, 0 failed, 38 ignored (`work/codex-fix7-checks.log`). The query route
  is unchanged, so there was no bench run.
- **L23 (T5, Codex R5).** [2026-12-13-code-05.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-05.md)
  over `3a428d9d..fbdb52a7`: wrapper `violation`, caused by Claude, who relabelled a phase mark in the phase log while
  Codex ran; nothing was reverted. R2 verified resolved. R6 still open (the lists moved to compilation were still
  infallible) → fixed `1f22d21f`: one pass after the build fills each node's distances, and a `try_reserve` per
  number; `Op::Alloc` injection test, RED before. R3 pending. Checks at `1f22d21f`: fmt and clippy clean, 1,972 passed,
  0 failed, 38 ignored (`work/codex-fix8-checks.log`).
- **L24 (T5, Codex R6).** [2026-12-13-code-06.md](../../../docs/reviews/vector-query-performance/2026-12-13-code-06.md)
  over `fbdb52a7..1f22d21f`: `findings`, R6 verified resolved; only R3 (minor, cold residency) open, pending the
  user's decision. The Codex loop ends after six rounds.
- **L25 (T5, RDD of the last slice).** `37438944..1f22d21f` (`72c0647e`, `a7a1062f`, `14953276`, `214453ce`,
  `3a428d9d`, `fbdb52a7`, `1f22d21f`): assessed medium, `under_budget`; reviewed before closing as CLAUDE.md asks.
  Lenses risk, resilience, reliability; lineage `review-b6f20c1f6f5c7726`; approved and acknowledged (burned).
  Five informational advisories; gentle-ai kept only their IDs, lenses, places and severities, so each disposition
  rests on reading the cited code:
  - `R1-001` (risk, WARNING, `extract.rs:105-118`): kept. A distance read before its preparation builds its vector
    uncharged behind `debug_assert!`: a broken invariant (RR12), never a document's doing.
  - `R3-deferred-index-search` (reliability, WARNING, `tree.rs:910`): dismissed, unreachable. A plan's search through
    an index uses `Members::Keys`, which reads the input's rows before it searches (`wants_rows`, `nearest.rs`). So
    `Preparing` prepares on the first row, and an empty input never gets past the threshold. A query's vectors are
    `Ready`, prepared when it opens.
  - `R3-scan-path-attribution` (reliability, WARNING, `extract.rs:252-257`): kept. The stages without a `nearest`
    charge at the current scan path, the default of L5 and L11; VQ17 sets only the `nearest`'s path.
  - `R3-oom-test-weak` (reliability, SUGGESTION): kept. The `Op::Alloc` test was RED against `fbdb52a7`.
  - `R4-preparing-per-row-check` (resilience, SUGGESTION, `tree.rs:638-652`): not changed. `Preparing` checks one
    `OnceLock` per distance on each row. That cost is not measured: no bench load runs a plan.
- **L26 (closing).** Final checks at `1f22d21f`: fmt and clippy clean, 1,972 passed, 0 failed, 38 ignored
  (`work/final-checks.log`). Closing report: [vector-query-performance-report.md](vector-query-performance-report.md).
  The untracked `w38_paths.rs`, identical to the one in `wip/r3-probe`, was deleted; the probe branches are left for
  the user (report, *Manual cleanup*).
- **L27 (2026-12-14, user).** "Acepto el hallazgo como está." Codex R3 (cold residency) is accepted without the
  cold-cache validation; recorded in the
  [resolutions](../../../docs/reviews/vector-query-performance/2026-12-13-code-resolutions.md).
