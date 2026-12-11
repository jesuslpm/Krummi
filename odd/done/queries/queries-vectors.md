# queries-vectors

Objective: implement the vectors in queries PRD ([queries-vectors.prd.md](../../../docs/prd/krummi/queries/queries-vectors.prd.md), v1.0, 17.4).
Branch `feat/queries-vectors` (worktree `C:\wt\krummi-queries-vectors`), delivery `ask-on-risk`, runner `cargo test --workspace`;
measurements on Linux (`scripts/runner/Invoke-Linux.ps1`, authorized by the user on 2026-12-10) and Windows. Estimate
16 to 26 h; start 2026-12-10 10:58:06 UTC. Closing report: [queries-vectors-report.md](queries-vectors-report.md).

## Specs

Each spec cites its PRD decisions and criteria by ID. The PRD's text is the authority: read it until *Referencias*,
with *Códigos de 17.4*, *Validaciones y mensajes*, *Salida*, *Fuera de alcance* and *Dejado a la implementación*. Every
criterion below is quoted by ID; its PRD wording is the acceptance test. The PRD inherits every rule of 17.1
(queries-single-table), 17.2 (queries-plans-explain) and 17.3 (queries-text-json); the codes, phases and error object of
CU19, PE7 and TJ18 apply unchanged.

- **S1, vector parameters (VQ2; AC-VQ8, AC-CS12).** `{"type":"vector","element":...,"dim":d}` descriptors, `d` 1 to
  4,096 (multiple of 8 for `bit`), `invalid_type` for a bad descriptor or a list of vectors; matching only a vector
  column of the same element and dimension (cosine or not); `type_mismatch` outside `to`; the value forms (`f32`/`f16`
  rounding and shortest writing, NaN/Infinity/overflow refused, `-0` read as `+0`, `bit` 0/1, `i8`
  `{"scale","elements"}`), invalid value at `/args/i`; null is the parameter null; a zero vector is a valid form.
- **S2, distance operand (VQ3; AC-VQ1).** `distance: {"metric","to":{"param":i}}` on a `col` operand; metric per
  column (cosine column: `cosine`; other `f32`/`f16`/`i8`: `l2`, `dot`; `bit`: `hamming`); `f64` value in VI8 units from
  the deterministic kernels, bit-identical on every platform and plan, `-0` written and read as `+0`; null when the
  column or the query vector is null; `type_mismatch` and `missing_member` rules; valid in filters (also in a
  quantifier's `where`), `columns`, sort keys and aggregates.
- **S3, operations on the distance (VQ4; AC-VQ2).** `eq`, `lt`, `le`, `gt`, `ge`, `in` with float parameters,
  `is_null`, `not` of an order comparison inverted as CU7, sort keys (ordered by the compared value, the square in
  `l2`), projection (`as` mandatory, `f64` nullable column), `count`, `min`, `max`, `sum`, `avg`; ties in `sort`
  unspecified, in `top_k` by primary key; `duplicate_name` for two keys or two aggregates of the same `fn` with the
  same distance operand; a threshold never uses a vector index.
- **S4, nearest, exact (VQ5, VQ7; AC-VQ3, AC-VQ7).** The `nearest` query node after `scan` and the optional
  `filter`, instead of `sort` and `limit`, with an optional `project` above; `invalid_chain` with `sort`, `limit` or
  `aggregate`; `k` a `u64` param 0 to 10,000, `k` of 0 empty; the `k` rows of least distance among those that pass
  (filter met, distance not null), ascending, ties by ascending primary key, decided by the compared value (square in
  `l2`); null query vector gives an empty result; `approximate` missing reads as `false`, always written; without
  `project`, all table columns in schema order; the whole filter applies before searching (VQ7); the distance
  counting test hook (VQ17, AC-VQ7).
- **S5, approximate path and index state (VQ6, VQ7, VQ9; AC-VQ4, AC-VQ5, AC-VQ6).** With `"approximate": true` and
  a vector index on the same column and metric, the plan always uses it; each execution searches as VI6 over the
  rows that pass (any filter); the required result (every row passes, once, exact distance, VQ5 order,
  `min(k, passing)` rows); without such an index the permission does nothing; pending rows evaluated exactly;
  creating or dropping a vector index replans and a plan using it fails with different schema; train, build,
  update, rebuild and publish never replan; the snapshot's generation only; the worker-stop test hook (VQ17).
- **S6, plans (VQ8; AC-VQ11).** The `nearest` plan operator (`op`, `col`, `distance`, `k`, `index`, `input`), each
  primary key once even when its input repeats it, outputs `col` then the primary key columns; `unavailable_column`,
  `missing_key`, `type_mismatch` for a bad `index`; vector index in `refs.indexes` with its identity and the
  invalidation table; `filter`, `project`, `sort`, `top_k`, `aggregate` with the distance operand; `top_k` with a
  distance key gives the vector column once; `index_scan` over a vector index fails as a missing index; completed
  when it gave its `k` rows or all that passed.
- **S7, explain (VQ10; AC-VQ12).** `index` in the `nearest` of a plan with permission and a matching index;
  estimates: a condition on a distance is `"upper_bound"` with its input's rows; `nearest` estimates
  `min(k, input rows)` with values and the input rows without, always `"upper_bound"`; with execution, `path`
  (`"approximate"` or `"exact"`) last in each `nearest`'s `nodes` entry, after `spill_bytes`; the text explain writes
  `nearest` with column, metric, `k`, the index and, executed, its path.
- **S8, the cursor says whether the result was exact (VQ11; AC-VQ4).** Known from the first read (row or end):
  exact if no `nearest` took the approximate path; unknown before the first read and after an error or
  cancellation; always exact without `nearest`; `exact` in `result/1.1` after `truncated` when the statement has a
  `nearest`, also when truncated.
- **S9, normalization, written form and fluent API (VQ1, VQ12; AC-VQ10, AC-CS2).** Operand order in `and`/`or`
  (with `distance` after the same operand without it; metric order `l2`, `dot`, `cosine`, `hamming`; then `to`'s
  param number); member orders of VQ12; document budgets count `nearest` as a node; the fluent API gains the
  distance operand, `nearest` and the permission, a vector constant is a vector param, and gives the same document
  as its JSON.
- **S10, errors (VQ13, *Códigos de 17.4*; AC-VQ9).** Every row of the codes table with its phase, path, `expected`
  and `found`; at execution, with `count`, `offset`, `k` and `like` patterns, in one sequence in document order and
  before the budgets: a null `k` or above 10,000 (expected «de 0 a 10000»), a zero query vector with `cosine`
  (expected «un vector no cero (N4)», found the vector, path of the holder), also when explaining with values.
- **S11, documents, versions and format (VQ14; AC-VQ14).** `query/1.2`, `plan/1.2`, `explain/1.2`,
  `execution/1.3`; `store/1.2` with `metric` after `col` for each vector index; `result/1.1` and `comparison/1.1`
  write an `i8` vector with its scale, `result/1.1` carries `exact`; lowest version written, 17.1–17.3 documents keep
  their bytes (except a store with a vector index and a result or comparison with an `i8` column); earlier-version
  documents with 17.4 constructs fail with `unknown_op`, `unknown_member`, `invalid_type`, or `unsupported_version`
  at `/statement/krummi`; JSON Schemas; format stays `17`.
- **S12, comparison (VQ15; AC-VQ13).** With a reference `nearest` with permission, Q and C are judged against the
  required result of VQ6 by visible values (admissible if a selection of `min(k, passing)` distinct passing rows in
  VQ5 order projects to them); first difference in the order `columns`, `count`, `order`, `row` as VQ15 says; without
  permission, CS7 with `nearest` as a sort without ties; the candidate-altering test hook.
- **S13, measurement (VQ16; AC-VQ15).** W38 `consulta-vecinos-exactos` and W39 `consulta-vecinos-aproximados`
  (threshold 0.80 against the 7.6 direct searches, 100,000 rows, `u64` key, `u8` `cat` with 10 values and a 7.2
  index, `vector(f32, 128)` seeded, ready `l2` vector index), checksums of keys and distances; in the reduced run
  with 10,000 rows and no threshold; Voron and other engines `no aplica`; pgvector comparison of W38, W39 and a
  distance threshold with the VI15 script; N11 before and after on Windows and Linux.
- **S14, limits, counters, hooks and generators (VQ17; AC-VQ16, AC-CS6, AC-CS8, AC-CS10).** `nearest` candidates in
  the execution memory, spilling as `top_k`; the passing set of the approximate path counted and spilling as
  `key_union`; failures with the `nearest` path; examined rows count every decoded row and index entry, not vector
  index codes; usage counters exclude the vector index; zero-copy exceptions (distance and the vector column given by
  `nearest` are owned copies); AC-CS1 (seed 17, 10,000 queries) and AC-CS3 (100,000 documents) generators extended.
- **S15, annotations and guides (*Anotaciones a otros PRD*, RR4).** The annotations the PRD lists, dated the day of
  the close (translations too), and the usage guides and README that describe queries.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S2, S3, S9, S10 (type and value errors of S1–S3), S11 (query/1.2, execution/1.3) | delegated (writer, context backstop) | done | `56fd72f7`, `0cfdb307`; see L6–L7 |
| T1b | S1, S3, S9 (T1 review findings) | delegated (T2's writer, context backstop) | done | `cc6d61fb`; see L8 |
| T2 | S4, S6 (exact `nearest`, `top_k` with distance), S10 (`k`), S11 (plan/1.2), S14 (memory, spill, hook) | delegated (writer, context backstop) | done | `b8fef70c`, `2271a921`; see L9–L10 |
| T2b | S3, S4, S9 (T2 review findings) | delegated (T3's writer, context backstop) | done | `b144a052`; see L11 |
| T3 | S5, S6 (`index`, refs), S14 (passing set) | delegated (writer, context backstop; risk items 3 and 4: independent verifier of T1–T3) | done | `83952d54`; see L12–L13 |
| T3b | S5, S14 (T3 review findings, verifier probes) | delegated (fresh writer, context backstop) | done (verifier recheck PASS, L16) | `a978773d`; see L15–L16 |
| T3c | S5, S14 (T3b review findings) | delegated (T4's writer, context backstop) | done | `d2bbe61b`; see L17 |
| T4 | S7, S8, S11 (explain/1.2, result/1.1 `exact`) | delegated (writer, context backstop) | done | `6c1d6b50`; see L18–L19 |
| T4b | S7, S8, S11 (T4 review findings) | delegated (T5's writer, context backstop) | done | `421d5c2b`; see L20 |
| T5 | S11 (store/1.2, `i8` scale, comparison/1.1), S12 | delegated (writer, context backstop) | done | `2a3d74c3`; see L21–L22 |
| T6 | S14 (generators, counters, zero copy), S12 (T5 review findings) | delegated (writer, parallel units with T7) | done | `a44f6073`, `ee54c0a3`; see L23 |
| T7 | S13 | delegated bench writer (parallel units with T6), then inline measurements (runner) | done (N11 within 3 % on both systems; W35 a steady 0.985 on Linux, recorded; VQ16 run) | `a3dcce87`, `718e11fd`, `4e412506`; see L24, L29–L32 |
| T10 | S4, S5, S13 (W38 and W39 statement overhead, L25), T6 and T7 review findings | delegated (writer, context backstop) | done (W39 met, W38 0.73 recorded miss, L27) | `8d1a0282`, `b6c13437`, `dadee1c0`, `487dc58c`; see L25–L28 |
| T8 | S15 | delegated (writer, context backstop) | done | `bbae3011`, `653c568c`; see L29 |
| T11 | S14 (R1, R3 of the Codex code review: approximate `nearest` memory and examined rows) | delegated (writer, context backstop; parallel with T12; surface extended with `cursor.rs`, `tree.rs`, `keyset.rs` for R3) | done | `aae65f25`, `41272866`, `2947eb8d`, `f5c65f77`; see L35, L37–L42 |
| T12 | S3, S6, S13 (R2, R4, R5 of the Codex code review) | inline | done | `37a42b33` (R5), `1b09319f` (R4), `1134dfae` (R2); see L35 |
| T9 | closing (Codex cross review, closing report, archive) | inline | done (Codex approved in round 5, L43; verifier L45; last-slice RDD L46; report) | see L43–L46 |

## Log

- **L1 (2026-12-10, user, verbatim):** "Implementa el PRD docs\prd\krummi\queries\queries-vectors.prd.md con ODD"
- **L2 (2026-12-10, user, verbatim):** "Sí, usa el runner de Linux"
- **L3 (2026-12-10, user, verbatim):** "Sí, empieza". From here on no question is asked: defaults are recorded in this
  log and listed in the closing report.
- **L4 (2026-12-10):** Branch `feat/queries-vectors` in the worktree, at `94e2ad9c`; the copy is not on `main`, so no
  `git pull` or Engram import. Phase log `odd/done/queries/queries-vectors-phases.tsv` started at 10:58:23 UTC. Route: the
  run is far beyond the parent context (18 decisions, 16 criteria, two crates), so every code task goes to a bounded
  writer (context backstop). All tasks compile in the `krummi` and `krummi-query` crates, so they run one after the
  other.
- **L5 (2026-12-10):** Exploration map (explorer, opus/medium). Two crates: the engine (`krummi/src/query/`: model,
  bind, plan, exec) and the documents crate (`krummi-query/src/`: reader, writer, `version.rs` as the single source of
  versions, explain text, bounded result, comparison, store description, fluent API). The 17.3 extraction operand is
  the pattern: `model.rs` Operand → `read.rs` → `write.rs` → `version.rs` ADDED → `bind.rs` → `extract.rs` →
  `exec.rs` Columns::Extended → plan/bind_plan/tree → `normalize.rs` → `fluent.rs` → `schema.rs` → `random_plans.rs`,
  `fuzz.rs`. Vector parameters are refused at `read.rs` `declaration`; vector columns fail in `compare.rs::matches`.
  `top_k` is `Sorter` with a limit window (spill to disk), not a heap. The planner never sees vector indexes
  (`plan.rs` `ordinary_indexes`); `check_refs` knows only `schema.index()`. The 7.6 approximate search
  (`table/nearest.rs` `approximate`) takes a VI7 filter in three places (`passing`/`exact_all`, the pool loop's
  `filter.meets`, `pending_top`); a set of passing primary keys replaces it there. One distance: normalize the query
  vector as `nearest.rs` does, then `metric.distance(Exact::new(..).key(row)) + 0.0`. `result/1` and
  `comparison/1` are hard-coded strings outside `RELEASES`.
- **L6 (2026-12-10, T1 writer):** Vector parameters, the distance operand and the 17.4 release (S1, S2, S3, S9, S10
  for the type and value errors, S11 for `query/1.2` and `execution/1.3`). Engine: `ParamType::Vector`, `Operand.distance`
  (`model::Distance`: metric, `to`, places of `metric` and of the holder); a distance is an extraction with
  `DistanceOf` (`extract.rs`), its query vectors prepared once per execution in `Queries` (owned `Exact` of each
  vector argument, `try_reserve`), the value `metric.distance(key) + 0.0`, a sort key's `l2` the kernel square; type
  checks in `bind.rs` `distance_kind` (holder, `metric`, `to`), `vector_outside`, `repeated_distance`
  (`duplicate_name` in the type phase), the cosine zero vector as a `ValueCheck::NonZero` in the document-order
  sequence (queries and plans); `bind_plan.rs`, `plan_of.rs`, `normalize.rs` (after the plain operand, by metric code,
  then `to`), `statement.rs` (`Args::set` normalizes a vector as a nullable column value; `check_refs` and
  `clear_orders` know distances). Documents: `version.rs` release 17.4 (`query/1.2`, `execution/1.3`, `plan/1.2`,
  `explain/1.2`, `store/1.2`) with `vector` and `distance`; reader, writer (`distance` after `col`; descriptors from
  `ParamType::descriptor`), `values.rs` `read_vector`/`write_param` (f16 rounded once: a decimal whose `f64` lands on
  an `f16` midpoint is compared exactly with it), `args` of explanations and rewrites in the VQ2 form, schemas, and the
  fluent `Col::distance` with `VectorConstant` (sort, project and aggregate calls now number their constants).
  Tests: `crates/krummi-query/tests/vectors.rs` (AC-VQ1, AC-VQ2 without vector indexes, AC-VQ8, AC-VQ9 subset,
  AC-VQ10, AC-VQ14); guide section *Vector distances*. RED: the new tests over the base commit (scratch copy) fail to
  compile (8 errors: no `VectorConstant`, no `Col::distance`, no `VectorElement::name`); GREEN: 13 of 13 pass.
  Existing tests whose current-version texts moved (`query/1.2 at most` and the others; `query/1.2` is now valid in
  `codes.rs`) were updated. Defaults: unquoted `expected` texts stay English as in 17.3; the admitted metrics are
  «l2 o dot», «cosine» or «hamming»; a vector parameter outside `to` fails at the reference with its descriptor in
  `found`; the fluent default name of an aggregate of a distance adds its metric (`min_f_l2`); `plan/1.2` already
  reads and binds distances (bind_plan, plan value checks) because the release row has every kind, but plan tests
  are T2's. Finding: the 7.6 exact search gives `-0` for some `dot` distances; queries give `+0` as VQ3 says, and
  AC-VQ1 compares with that normalization. Left: `nearest` (T2), vector indexes and AC-VQ2 over them (T3), explain
  text and estimates of distances (T4), `store/1.2`, `result/1.1`, `comparison/1.1` (T5).
- **L7 (2026-12-10):** T1's commit `225ba0d8` (3,220 lines) stopped the RDD review with `lens_context_budget_exceeded`;
  split with `reset --soft` into `56fd72f7` (code and docs) and `0cfdb307` (`tests/vectors.rs`), same tree. RDD reviews:
  `94e2ad9c..56fd72f7`, lenses risk, readability, reliability, approved (`review-018a474f69df728d`), advisory findings:
  WARNING `R3-plan-project-distance-underflow` (`bind_plan.rs:486-490`), `R3-vectorconstant-new-silently-null`
  (`fluent.rs:190-193`), `R3-aggregate-default-name-ignores-to` (`fluent.rs:537-539`), `R2-missing-vector-tests` and
  `R3-no-vector-tests-in-candidate` (the tests are in the next slice, `0cfdb307`); SUGGESTION
  `R2-misleading-list-of-vectors-arm` (`read.rs:708`), `R2-silent-dim-clamp` (`fluent.rs:229`), `R2-stale-task-status`
  (this table). `56fd72f7..0cfdb307`, lens reliability, approved (`review-1eaa6b6a62da7fe2`), WARNING
  `R3-threshold-noop` (`tests/vectors.rs:488`). The open findings go to T1b, done by T2's writer before T2. Spot check:
  `cargo test -p krummi-query --test vectors`: 13 passed. Risk: item 3 is named by the writer for the public types and
  versions that 17.4 itself asks for; requested changes are not high risk by themselves, so no verifier per task (one
  independent verifier at the feature's end).
- **L8 (2026-12-10, T2 writer, T1b):** The open findings of L7. `R3-plan-project-distance-underflow`: fixed; a plan
  whose `project` has a distance of a column that is not a vector subtracted below zero in `bind_plan.rs` (a panic in
  debug builds) instead of failing its type check; now it gives the column's position and fails with `type_mismatch`.
  Test `ac_vq9_a_plan_projecting_a_distance_of_a_column_that_is_not_a_vector_is_a_type_mismatch` (RED: panic "attempt
  to subtract with overflow" at `bind_plan.rs:1096`). `R3-vectorconstant-new-silently-null`: fixed; `VectorConstant::new`
  returns a `Result` and fails with invalid value for a value that is neither a vector nor a null (RR17); test
  `ac_vq10_a_vector_constant_of_another_value_or_dimension_fails` (RED: does not compile against the old signature).
  `R3-aggregate-default-name-ignores-to`: fixed; the default name of an aggregate of a distance adds the number of its
  query vector's parameter (`min_f_l2_1`), computed when the query is built; the fluent test asserts two `min` of
  distances to other query vectors run and equal their JSON (RED: `duplicate_name`, the default names were equal).
  `R2-silent-dim-clamp`: kept with its reason written down: a length past `u16::MAX` is past every dimension a vector
  may have, so writing `u16::MAX` fails preparing with `invalid_type` as any dimension past 4,096 does; the same test
  asserts it for 4,097 and 70,000 elements. `R2-misleading-list-of-vectors-arm`: fixed; the arm gives the list-of-vectors
  `invalid_type` of VQ2, the rule of the check above it, which documents reach first (no test can reach the arm).
  `R3-threshold-noop`: fixed; the threshold of `ac_vq2_a_threshold_gives_the_same_rows_with_a_table_scan_and_an_index_plan`
  is now between the distances of the rows with `n` 3, and the test asserts it keeps exactly the lower half of them
  with both plans. `R2-missing-vector-tests`, `R3-no-vector-tests-in-candidate` and `R2-stale-task-status` need no
  change (the tests are in `0cfdb307`; the task table is the orchestrator's).
- **L9 (2026-12-10, T2 writer):** Exact `nearest` (S4, S6 without `index`, S10 for `k`, S11 for `plan/1.2`, S14 for
  memory, spill and the hook). Plans, `b8fef70c`: the operator `nearest` (`col`, `distance`, `k`, `index`, `input`)
  binds as a distinct top-k `Sorter` (keys: the kernel's key, the square in `l2`, then the primary key; equal keys
  dropped in its cut and its merge, so a multi-entry input gives each key once) whose search computes each distance
  once (`push_nearest`, which also skips null distances and counts the VQ17 hook); its output is the vector column, as
  an owned copy extraction (`Extraction.copy`), then the key; `top_k` with a distance key gives the vector column; `k`
  is a `ValueCheck::NearestK` in the document-order sequence; memory and spill failures carry the `nearest`'s path.
  Fix found on the way: the distance places (`to`, `metric`, holder) were not rebased under `/statement` in execution
  documents (`places::operand` now visits them; RED: path `/statement/statement/root`), and `place()` of a plan
  distance read the input's position instead of the table column (RED: `vq8` gave no rows). Queries, the next commit:
  the node `nearest` in `Output::Rows` (`Nearest`, `NodePaths.nearest`), read with `invalid_chain` at the first `sort`,
  `limit` or `aggregate` of its chain («nearest sin sort, limit ni aggregate»), `approximate` read as `false` and always
  written, bound as a sort by the kernel's key then the primary key with `count` = `k` and a `nearest` marker that makes
  the cursor search with `push_nearest`; `plan_of` writes it as a `key_lookup` of the columns above over a `nearest` of
  the filter's rows; fluent `nearest(col, k)` and `approximate_nearest(col, k)`; guide section *Nearest neighbours*.
  Tests in `crates/krummi-query/tests/nearest.rs` (16): AC-VQ3, AC-VQ7 (100,000 rows, hook 100), AC-VQ9 (query and
  plan), AC-VQ10, AC-VQ11, AC-VQ14, AC-CS6 (query and plan), AC-CS10 (plan), VQ12, VQ17. RED: the query tests against
  the cursor without the nearest search (plain sorter push) fail 6 of 6 (null vectors sort first, hook 0); GREEN: 16 of
  16. Defaults: a `k` that is not `u64` fails at `k` (`/root/k`), as the codes table says, not at the node as a
  `top_k`'s; `type_mismatch` of an `index` is the T3 seam: every `index` fails with `expected` «un índice vectorial
  sobre la columna con la métrica» and `found` «índice secundario», and is not pinned in `refs.indexes`; with
  `approximate: true` the result is the exact one; the `nearest` estimate in `diagnose.rs` is `top_k`'s (T4 refines);
  the query's `unknown_op` text adds `nearest`; `Output::Rows.nearest` is boxed (clippy `large_enum_variant`).
  Surface: `crates/krummi/src/table/projection_tests.rs` gained `nearest: None` in its `Output::Rows` literal (outside
  the declared surface; needed to compile). Seams for T3: `bind_plan.rs` `vector_index` and the `index: None` of
  `plan_of`'s `nearest`; the comparison of a reference with `nearest` (T5) still runs its reference plan without it.
- **L10 (2026-12-10):** T1b and T2 reviewed together, `94bcc177..2271a921` (2,499 lines), lenses risk, resilience,
  readability, reliability, approved (`review-c573b3638d8e8051`); advisory findings: WARNING
  `R2-nearest-k-limit-duplicated-in-text` (`bind.rs:188-192`), `R3-aggregate-default-name-depends-on-call-order`
  (`fluent.rs:557-558`); SUGGESTION `R2-chain-nearest-conflict-shadowing` (`read.rs:1150-1170`),
  `R2-operator-list-duplicated` (`read/plan.rs:292`). They go to T2b, done by T3's writer before T3. The writer changed
  `crates/krummi/src/table/projection_tests.rs` outside its surface (one `nearest: None,` line that an `Output::Rows`
  literal needs to compile): accepted. Spot check: `cargo test -p krummi-query --test nearest`: 16 passed. Left for
  later tasks by the writer: a comparison whose reference has `nearest` (T5) and the owned copy of a query
  `nearest`'s vector column (T6). Risk: item 3, shared code (the sorter's distinct and lead-key modes, node paths,
  the `u64` parameter check of `limit`); the full suite passed. Verification timing: one independent verifier after T3
  covers T1–T3 (the query engine core), instead of one per task.
- **L11 (2026-12-10, T3 writer, T2b):** The advisory findings of L10. `R2-nearest-k-limit-duplicated-in-text`: fixed;
  `bind.rs` derives `MAX_NEAREST_K` from `table::nearest::MAX_K` (now `pub(crate) mod nearest`) and builds the
  message and `expected` «de 0 a 10000» from it; no behavior change, pinned by the existing `k` tests.
  `R3-aggregate-default-name-depends-on-call-order`: fixed; the default name numbers each distinct query vector
  among the aggregates in their order (`vector_numbers` in `fluent.rs`), so `filter` before `aggregate` no longer
  shifts it; RED `vq1_the_default_name_of_an_aggregate_of_a_distance_does_not_depend_on_the_calls`: left
  `["min_f_l2_1","min_f_l2_2","max_f_l2_3"]`, GREEN after; the existing names became `count_f_l2_0`, `min_f_l2_0`,
  `max_f_dot_0`; two identical aggregates still fail with `DuplicateName`. `R2-chain-nearest-conflict-shadowing`:
  fixed, refactor only; the chain keeps an `OrderingNode { order, path, op }` instead of a tuple whose `path`
  shadowed the outer one. `R2-operator-list-duplicated`: fixed, refactor only; one `OPERATORS` list per reader with
  `nearest`, and `operations(names, nearest)` drops it for versions before 1.2. `cargo test -p krummi-query`: all
  suites passed. Docs: `queries.md` describes the new numbering.
- **L12 (2026-12-10, T3 writer):** The approximate path (S5, S6 with `index` and refs, S14 for the passing set).
  Table side: `Searched::approximate` keeps one algorithm, `search(.., Passing, on_row)`, whose rows that pass are a
  VI7 `Filter` (7.6, unchanged API) or a `PassingKeys` set of encoded primary keys (`approximate_among`); the 7.6
  suite (`table_vector_indexes`, 39 passed) ran before and after. Query side: `query/nearest.rs` (`NearestSearch`,
  `Sorting`) feeds the cursor's sort stage and the tree's `Sort` source; with a `ThroughIndex` it keeps the exact
  top-k while at most the threshold pass (exact path without searching the index), and past it a distinct `Sorter`
  of the primary keys (`finish_keys`/`SortedKeys`, charged to the memory budget, spilled to sort files and scanned by
  merge, failures at the `nearest`'s path) goes to `TableAccess::nearest_among`; `k` 0, a null query vector or no
  ready generation never search the index. The planner sets `through` from `nearest_index` (permission, same column
  and metric) and `plan_of` writes it as `index` and pins it in `refs.indexes`; `bind_plan` validates a plan's
  `index`, `check_refs` and the reader pin vector indexes. Tests (`crates/krummi-query/tests/nearest_index.rs`):
  AC-VQ4 (50,000 rows, threshold 1,000: 10,000 pass approximate, 500 exact and equal to the exact query), AC-VQ5,
  AC-VQ6, AC-VQ2 last part, AC-VQ11 with `index` (`far`/`near_dot` give `w con l2`/`v con dot`; `index_scan` of
  `near` still fails with different schema at `/refs/0/indexes/near`: `check_refs` accepts a vector index only as a
  `nearest`'s `index`, which keeps `ac_pe5_a_vector_index_in_refs_is_an_index_that_does_not_exist` green), VQ17 (64 KiB budget: limit exceeded at `/root/input` in a temporary store, spill on
  disk with the same rows); unit test `a_search_among_keys_is_the_search_with_their_filter`. RED: before the change
  `ac_vq9_the_errors_of_a_nearest_of_a_plan` pinned the T2 behavior and failed once `index` was pinned in refs
  (updated: `by_g` pinned); the AC tests could not compile without `nearest_paths`/`stop_vector_work_in`. Defaults
  (recorded here, no product question): `found` of an `index` over another column or metric is `"{column} con
  {metric}"`; distances computed inside the table search are not counted by the AC-VQ7 hook; the table-side probe
  pool is not charged to the budget (as in 7.6); membership scans of spilled keys do not tick the control; the
  neighbours' rows are read again by key (counted as primary reads, not as examined rows); the exact top-k and the
  key set are both charged while at most the threshold pass. Counters: the rows the search reads by key count as
  primary key seeks and reads and as examined rows; vector index codes are not counted. Seams for T4: the path of
  each `nearest` is recorded in `Control::nearest_paths` and read with the hidden `Cursor::nearest_paths`; the
  explain `path`, the text explain and the cursor's exact API are T4's. Test hook: `Store::stop_vector_work_in`
  with its guard `VectorWorkStop` (a later guard replaces an earlier one). Risk: items 3 and 4.
- **L13 (2026-12-10):** T2b and T3 reviewed together, `075213cd..83952d54` (about 2,250 lines), lenses risk, resilience,
  readability, reliability, approved (`review-896ba455a6c2c4f8`); advisory findings: WARNING `R1-001`
  (`query/sort.rs:530-539`), `R3-spilled-key-membership-rescans-without-control` (`sort.rs:531-539`) and
  `R4-spilled-key-membership-rescan-unbounded` (`sort.rs:532-538`), the same point from three lenses: a membership
  check against spilled passing keys rescans the spill, unbounded and without the cancellation control;
  `R2-found-comment-contradicts-skip` (`query/nearest.rs:220-223`), `R2-threshold-decided-twice-with-different-counts`
  (`nearest.rs:175-179`), `R3-duplicate-distance-aggregates-now-fail` (`fluent.rs:567-578`),
  `R3-primary-key-encoding-only-tested-with-i64` (`bind.rs:555-568`); SUGGESTION
  `R3-write-transaction-nearest-among-untested` (`access.rs:341-355`). They go to T3b with the verifier's findings.
  Spot check: the full suite passed in the writer's run (112 binaries); the RDD review ran on the same tree. Risk:
  items 3 (shared sorter, cursor, refs) and 4 (the index state seen by an execution), so an independent verifier
  (sonnet/high) checks T1–T3 against S1–S6, S9, S10 and their parts of S11 and S14.
- **L14 (2026-12-10):** Independent verifier of T1–T3 (sonnet/high) on `83952d54`: `cargo test --workspace` exit 0.
  S1, S2, S3, S4, S9, S10 and the T1–T3 parts of S11 PASS; S5 FAIL, S6 PARTIAL, S14 FAIL, with two blockers.
  (1) S5/S6, VQ6 `min(k, passing)`: with a `ci` or `ci_ai` string primary key whose text changes under folding, the
  approximate path returns 0 rows (exact path: 40): `plan.rs:497-503` `key_columns(.., None)` builds binary
  `KeyColumn::primary`, so `NearestSearch::push` encodes the passing keys unfolded while the table folds them
  (`rows.rs:464-467`, IC3) and `PassingKeys::contains` never matches (the review's
  `R3-primary-key-encoding-only-tested-with-i64` turned into a bug). (2) S14, VQ17: the neighbours' rows decoded
  again by key in `Found::next` (`query/nearest.rs`) are not examined (observed examined = N + max(2k, 20), missing
  the k final rows); L12's default contradicts VQ17. Advisories: the cosine-zero check takes the holder's position,
  so it precedes `k` even when a hand-written `nearest` puts `k` before `distance` (VQ13 wording ambiguous: kept);
  `Through.passed` counts duplicate pushes of a multi-entry input (result still correct); the `nearest` explain
  confidence is still exact (T4). One correction batch, T3b, fixes both blockers with the verifier's probes as
  regression tests and the L13 review findings; then one recheck limited to the two blockers.
- **L15 (2026-12-10, T3b writer):** The two blockers of L14 and the findings of L13. Blocker 1 (S5/S6, VQ6
  `min(k, passing)` with a folded primary key): fixed at the root; `key_columns(.., None)` (`query/plan.rs`) builds the
  primary key columns with `KeyColumn::primary_with(ty, collation)` (`table/key.rs`), the table's own rule (`folded`,
  then the element, IC3), so every encoded primary key of a query or a plan is the row's key; this also closes
  `R3-primary-key-encoding-only-tested-with-i64`. Test `vq6_the_keys_of_the_rows_that_pass_are_folded_as_the_table_folds_them`
  (the verifier's probe: `ci` key `Ab{id}`, `ci_ai` key `Ñandú{id}é`, composite `ci` text and `i32`; 3,000 rows,
  threshold 10, `g < 3`, k 40, query and plan with `index`): RED 0 rows, GREEN 40 rows that pass, approximate. The same
  rule now orders a `ci` primary key as the table does in the other plans that encode it: `key_union` gave
  `["B","D","a","c"]` and now gives the table's `["a","B","c","D"]`, and a plan's `top_k` breaks ties as the query's sort
  already did (test `a_ci_primary_key_orders_as_the_table_in_key_union_and_top_k`, RED `["B","D","a","c"]`). Blocker 2
  (S14, VQ17): each row the search gives is examined when it gives it, before it is read again by its key; a missing
  one is damage at the `nearest`'s path (was skipped, `R2-found-comment-contradicts-skip`). This corrects L12's default
  "the neighbours' rows are read again by key (counted as primary reads, not as examined rows)": they are examined
  rows. Test `vq17_the_rows_a_search_through_an_index_reads_are_examined`: RED `3020` for k 3, GREEN `N + max(2k, 20) + k`
  for k 3, 10, 40 and `N` on the exact path. `R1-001`, `R3-spilled-key-membership-rescans-without-control`,
  `R4-spilled-key-membership-rescan-unbounded`: fixed; the search through the index reads its probe lists ahead for the
  caller's keys, at least as many as it read before (`Passing::lists_to_read`), so a search makes at most one pass over
  the keys for its first probes and one per doubling up to every list (plus one for the pending rows), instead of one
  per list; every key a pass reads is a `Step::Key` that ticks the execution's control (`PassingKeys::contains` takes
  the step callback, which also counts `Step::Row` as examined). The passing set stays a distinct sort charged to the
  memory budget that spills like `key_union`'s (`keyset.rs` is a union of rows, not a membership set, so it was not
  reused). Tests: unit `a_search_among_few_keys_reads_them_a_logarithmic_number_of_times` (15 far keys, 10 lists:
  RED 9 passes, GREEN at most 6; same result as the filter's search; a step's error stops it);
  `vq17_a_cancellation_stops_the_reading_of_the_keys_that_spilled` (on disk, 64 KiB, 3 pending rows, cancelled at the
  last pending row read: RED examined 3007, GREEN 3006 with cancellation); `vq17_the_keys_of_the_rows_that_pass_spill`
  still passes. `R2-threshold-decided-twice-with-different-counts` and the verifier's `Through.passed` note: fixed; the
  query makes the one decision of VI6 with distinct keys (`past_threshold` in `query/nearest.rs`): it keeps its exact
  search until a count of the distinct keys (`Sorter::distinct_at_least`: those in memory deduplicated, or the largest
  spilled run) is past the threshold, counting again when the pushes double, and at the end decides with the exact
  count of `finish_keys`; the table no longer re-checks the threshold for keys (`PassingKeys::count` removed). Test
  `vq6_the_threshold_counts_each_primary_key_once` (a plan reading each row twice through a multi-entry index, 2,940
  distinct keys, threshold 4,000): RED `Approximate`, GREEN `Exact` with the rows and rows examined of the plan without
  `index`. `R3-duplicate-distance-aggregates-now-fail`: dismissed; two aggregates of one function over distances to
  equal query vectors give the same value and the same default name, as `min(n)` twice does; T2b chose it and its test
  pins it, now with `min(n)` twice and the `named` way out (`vq1_the_default_name_...`). `R3-write-transaction-nearest-among-untested`:
  test `vq6_a_search_through_an_index_in_a_write_transaction` (3 inserted rows first, 3 deleted rows absent,
  approximate). Before: the verifier's full suite on `83952d54` (L14). After: `cargo fmt --all --check` clean, `cargo
  clippy --workspace --all-targets -- -D warnings` clean, `cargo test --workspace` exit 0 (112 binaries ok; 7.6
  `table_vector_indexes` 39 passed 1 ignored, `planner` 14 passed). Risk: item 3 (the shared primary key encoding of
  plans changes the `key_union` and `top_k` order of `ci` keys to the table's; the table search's callback and
  `PassingKeys` changed).
- **L16 (2026-12-10):** Verifier recheck limited to the two blockers of L14, on `a978773d`: (1) PASS, a `ci` and a
  `ci_ai` primary key give 40 rows on the approximate path (were 0), the other key shapes still 40, a plan `nearest`
  with `index` over the same tables gives 40; (2) PASS, examined rows on the approximate path are N + reranked + k
  (3023, 3030, 3120 for k 3, 10, 40 over 3,000 rows), N on the exact path. The shared encoding change of T3b
  (`KeyColumn::primary_with`) makes a plan `top_k` over a `ci` primary key order as the table and the query do
  (`a, B, c, D`); a plan `key_union` over such a key was `B, D, a, c` before T3b and is now the table's order: a fix
  of a 17.2 inconsistency, pinned by `a_ci_primary_key_orders_as_the_table_in_key_union_and_top_k`, reported in the
  closing report. RDD review of T3b, `8e610935..a978773d`, lenses risk, resilience, reliability, approved
  (`review-5ef65508067e8199`); advisory findings: WARNING `R4-001` (`table/nearest.rs:812-860`),
  `R3-found-missing-row-damage-untested` (`query/nearest.rs:256-262`); SUGGESTION `R1-001` (`table/nearest.rs:812-860`),
  `R3-collation-order-only-ci-single-column` (`tests/plan_execution.rs:2165-2244`). They go to T3c, done by T4's
  writer before T4.
- **L17 (2026-12-10, T4 writer, T3c):** The advisory findings of L16. `R4-001` and `R1-001` (`table/nearest.rs`, the
  lists the search reads ahead for the caller's keys): the review's text was not kept, so the writer read the range for
  what the resilience and risk lenses check. Fixed two points: (1) reading the entries of the lists, which past the
  doublings may be every entry of the index, told the caller of no work, so with the keys in memory (which tell of no
  step either) a cancellation or a deadline could not stop it; now each entry is a `Step::Entry`, a unit of work the
  query ticks (`control.tick()`), neither a row examined nor a read of the primary key (VQ17: index codes are not
  rows). (2) The entries of the lists read, the candidates and the merge of the lists read ahead grew with infallible
  pushes; now with `try_reserve` (RR8), so a failure to hold them is an error. The memory of the entries is still not
  charged to the execution's budget, as in 7.6 and L12's default (they are the index's probe pool, not the set of rows
  that pass of VQ17). Test `a_step_error_stops_the_reading_of_the_lists` (unit, keys held in memory that tell of no
  step, a step error on anything but a row): RED the search succeeded (`None` instead of `Cancelled`), GREEN cancelled
  with 0 rows read. `R3-found-missing-row-damage-untested`: test `a_row_the_search_gave_that_is_missing_is_damage`
  (unit in `query/nearest.rs`, a `TableAccess` that has lost every row, since no store can lose a row inside one
  snapshot): damage at the `nearest`'s path; RED with the skip of L12 restored, "no row and no error".
  `R3-collation-order-only-ci-single-column`: the test now runs through `orders_as_the_table` for a `ci` key, a
  `ci_ai` key with accents and a composite key (`ci` text, `i32`); with the binary encoding restored in `plan.rs`, both
  fail (`["B","D","a","c"]`, `["ac","ef","Áb","Éd"]`), GREEN with `primary_with`.
- **L18 (2026-12-10, T4 writer):** Explain, cursor and bounded result (S7, S8, S11 for `explain/1.2` and `result/1.1`).
  Engine: `NodeMeasures` gains `path: Option<NearestPath>` (public; `NearestPath` is no longer hidden and has `name()`,
  `"exact"`/`"approximate"`); `node_measures` takes the paths the execution recorded (`Control::nearest_paths`, the one
  source) and gives each `nearest` its own, or `Exact` when none was recorded (never searched, or failed before its
  search ended); records (PE20) pass none and do not write it. A `nearest` is also completed when it gave its `k` rows
  (`filled`, as `top_k`). Estimates (`diagnose.rs`): `nearest` is `min(k, input)` with values and its input without,
  always `upper_bound`; a filter with a distance condition already counted its input as `upper_bound` (only text
  conditions are estimated), now pinned by the test. Cursor: `Cursor::exact() -> Option<bool>`, `None` before the first
  read and after a failure or a cancellation (stage `Failed`), else `Some(no nearest took the approximate path)`; the
  hidden `Cursor::nearest_paths()` is removed and the tests read `exact()`. Documents: the explain writer adds `"path"`
  after `spill_bytes` only for a `nearest` (the plan of a `nearest` is `plan/1.2`, so its explanation is already
  `explain/1.2`; others keep their bytes); the reader requires `path` on a `nearest`'s executed entry, refuses it on
  others (`unknown_member`) and a value other than `approximate`/`exact` (`invalid_option`); without a plan it accepts
  it or not. Text: `nearest v l2 k=$1 index near ... act 10 0.85 ms path approximate` (column, metric, `k`, index;
  the query vector is left out). `execute_bounded` writes `exact` after `truncated` when the statement has a `nearest`
  (`has_nearest`: the query's `nearest` or any plan operator), and its version comes from one function,
  `bounded::result_version`, which a later task extends for `i8` columns. Schemas: `measured_node` admits `path`;
  `result` is `result/1.1` with `exact`, which a `result/1` may not have. Tests (`tests/nearest_index.rs`):
  `ac_vq12_the_estimates_and_the_path_of_a_distance_threshold_and_a_nearest` (with and without values, `k` 10 and
  5,000; executed with and without permission, `k` 0, few passing, null query vector; text line), AC-VQ4 and AC-VQ5
  extended with the explained `path`, every execution helper now checks `exact()` is `None` before the first read and
  the same from the first read to the end (`read_all`), `vq10_the_path_of_a_nearest_is_read_back` (rewrite bytes,
  schema, the three reader errors), `vq11_the_cursor_says_whether_the_result_was_exact` (`k` 0 end, a store error, a
  query without `nearest`), the cancellation test asserts `None` after it, and
  `vq11_a_bounded_result_with_a_nearest_says_whether_it_was_exact` (truncated and not, with and without permission,
  schema, `result/1` unchanged without `nearest`, not read by Krummi). RED: the explained `path` missing (AC-VQ4,
  AC-VQ5, AC-VQ12 panicked at `nearest_path`), the `nearest` without filter `"confidence":"exact"`, the bounded
  result `result/1` without `exact`; the cursor API did not compile before. GREEN after. Defaults: an execution
  without `nearest` follows the same rule (unknown before the first read and after a failure, exact once read); the
  bounded result writes `exact: false` if the cursor did not know, which cannot happen after a successful read. Guide
  (`docs/guides/queries.md`): path, cursor, `result/1.1`, estimates, text; the `ci` primary key order of `key_union`
  and `top_k` (T3b) and the examined rows of the approximate path. Checks: `cargo fmt --all --check` clean, `cargo
  clippy --workspace --all-targets -- -D warnings` clean, `cargo test --workspace` exit 0 (112 test binaries ok).
- **L19 (2026-12-10):** T3c and T4 reviewed together, `0b879105..6c1d6b50` (about 1,040 lines), lenses risk,
  resilience, readability, reliability, approved (`review-be4a6c34df35d5c8`); advisory findings: WARNING
  `R2-dead-question-mark-on-path` (`read/explain.rs:286-289`), `R2-result-version-param-misnamed`
  (`bounded.rs:84-88`), `R3-path-lost-on-failed-explained-execution` (`query/explain.rs:491`) and
  `R4-failed-explain-reports-exact-path` (`query/explain.rs:622-626`), `R3-result-1-1-exact-not-required`
  (`schema.rs:451`), `R4-reader-requires-path-on-existing-explain-1-2` (`read/explain.rs:260`); SUGGESTION
  `R2-path-name-overloaded` (`query/explain.rs:622-626`), `R2-schema-false-subschema-uncommented` (`schema.rs:452`).
  They go to T4b, done by T5's writer before T5. Default kept for the closing report: an execution without
  `nearest` follows the cursor rule of VQ11 (unknown before the first read and after a failure, exact once read);
  the PRD's «siempre exacta» is read as its known answer.
- **L20 (2026-12-10, T5 writer, T4b):** The advisory findings of L19. `R3-path-lost-on-failed-explained-execution` and
  `R4-failed-explain-reports-exact-path`: fixed; the search recorded its path only once it had found its rows, so an
  explained execution that failed while its `nearest` searched through the index (a budget of rows examined, a
  cancellation, a store error) wrote `"exact"`. Now `NearestSearch::finish` records the approximate path when it begins
  to search through the index (past the threshold, a ready generation in the snapshot: the table then always takes the
  approximate path) and keeps what the table search says when it ends; a `nearest` with no record did not get to search,
  which VQ10 calls exact. Test `vq10_a_failed_execution_keeps_the_path_its_nearest_took` (`rows_examined` past the scan:
  RED `"exact"`, GREEN `"approximate"`; failing in the scan: `"exact"`; both read back with the same bytes). The cursor
  is unchanged: after a failure it does not know (VQ11). `R2-path-name-overloaded`: fixed, the closure's names are
  `op_path` and `taken_path`, the field `nearest_path`. `R3-result-1-1-exact-not-required`: fixed as far as a JSON
  Schema can; the document does not say whether its statement had a `nearest`, so the schema cannot require `exact` for
  it, but a `result/1.1` without `exact` must have an `i8` vector column (VQ14: the only other reason for 1.1); test
  extended in `vq11_a_bounded_result_with_a_nearest_says_whether_it_was_exact` (RED: a `result/1.1` without `exact` and
  without columns passed); the tests' validator gained `contains`. `R2-schema-false-subschema-uncommented`: a comment
  says the `false` subschema forbids `exact` in `result/1`. `R4-reader-requires-path-on-existing-explain-1-2`:
  dismissed with evidence; the reader requires `path` only on an executed `nearest`'s entry, which every writer of
  `explain/1.2` gives (`node_measures` always gives a `nearest` its path; records write none and are not explanations),
  and an explanation without execution neither has nor needs it. Test
  `vq10_every_explanation_of_a_nearest_is_read_back` (a query and a plan with `index`, without values, with values, with
  execution exact, approximate and failed: same bytes, schema valid). `R2-dead-question-mark-on-path`: fixed; an invalid
  `path` now makes the entry `None` (its fault already fails the document) instead of a `?` that never fired.
  `R2-result-version-param-misnamed`: fixed, `with_exact`. Guide: the path of a failed execution.
- **L21 (2026-12-10, T5 writer):** `store/1.2`, the `i8` scale in `result/1.1` and `comparison/1.1`, and the comparison
  of a reference with `nearest` (S11, S12). Documents: `describe_store` writes each vector index as `{"name", "id",
  "col", "metric"}` and the store as `store/1.2` when a table has one (`version::VECTOR_INDEX_METRIC`, a construct of
  17.4 in `ADDED`, so the store's version is the highest release among its constructs), else `store/1.1` or `store/1`
  with their bytes. One vector form, `values::vector_form` (VQ2: the list, or `{"scale","elements"}` for `i8`, the scale
  an `f32` with `+0` for `-0`), now writes parameters and the rows of `result` and `comparison`. `bounded.rs` keeps the
  one version rule of both: `result_version(with_exact, columns)` gives `result/1.1` with `exact` or an `i8` vector
  column, `comparison_version` gives `comparison/1.1` when Q's or C's columns have one. Schemas: `store/1.2`
  (`metric` only from 1.2 on, and required there; the tests' validator gained the two store version patterns),
  `comparison/1.1`. Comparison (`comparison.rs`): the reference plan of a query with `nearest` is a `table_scan`, the
  query's filter and `not is_null` of the distance (the rows that pass), a `sort` by the distance (the square in `l2`,
  the same sort key code as any distance sort) and then the primary key columns (the order of VQ5, without ties), and
  its `project`, so R is the rows that pass in VQ5 order and the window its first `k`. Without the permission the CS7
  walk applies unchanged (its groups are single rows: one sequence). With it, `Reference::pairing` is VQ15's greedy
  walk: R's rows ranked by their visible values and position, each row of the result pairs by binary search with the
  first equal one after the last pair (`O(n log n)`, one `usize` per row charged to the budget, reserved fallibly);
  greedy earliest pairing finds a selection whenever one exists. Test hook `with_altered_candidate(alter, f)` (hidden):
  C's rows, read whole as values, pass through `alter` before they are kept. Tests: `ac_vq13_a_reference_with_a_nearest_with_the_permission_is_judged_by_visible_values`
  (3,000 rows, threshold 10, approximate path; the plan of the explanation admissible; remove a row and add row 7, whose
  vector is null, `count`; a distance + 0.5 `row`; repeat `order` 5; swap 2 and 3 `order` 3; projecting only `g`,
  repeat and swap admissible, an unknown value `row`), `vq15_without_the_permission_a_nearest_is_a_sort_without_ties`
  (CS7: the repeat is `order` 1, admissible with the permission; `k` past the rows that pass, 0 and a null query vector
  admissible), unit `the_walk_of_vq15_pairs_each_row_with_the_first_equal_one_after_the_last` and two `nearest` queries
  in `every_place_of_the_reference_plan_maps_to_the_query`; in `vectors.rs` AC-VQ14 for `store/1.2` (`dot` and `cosine`
  indexes; `store/1` before; the schema refuses `metric` in `store/1.1` and a 1.2 index without it), `result/1.1` with an
  `i8` column (scales, a `-0` scale written `0.0`; AC-CS12: every vector of the four element types it writes rewrites
  with the same bytes as a parameter; without `i8` `result/1`) and `comparison/1.1` (admissible, a `row` difference with
  the scale, not read by Krummi; without `i8` `comparison/1`). RED: AC-VQ13 and the CS7 test gave `engine_defect` with
  `count` 3000 vs 10 (L10's noted bug), the three AC-VQ14 tests failed on the versions and forms. Existing behavior
  changed as VQ14 says, and its tests updated: AC-CU14's store with a cosine vector index is now `store/1.2` with its
  `metric`, AC-PE12's `i8` value has its scale in a `result/1.1`; the other 17.1–17.3 comparison, result and store tests
  still pass with their bytes. Defaults: a comparison is `comparison/1.1` when Q's or C's columns (C's when it ran) have
  an `i8` vector column, also when admissible; the reference plan's added condition and keys are placed at the
  `nearest`'s column, and without a query filter that filter stands for the `nearest` node in R's error paths. Guide:
  result and comparison versions, the vector forms in rows, the comparison of a `nearest`, `describe_store` and the
  schema kinds.
- **L22 (2026-12-10):** T4b and T5 reviewed together, `9e4de60b..2a3d74c3` (about 1,200 lines), lenses risk,
  readability, reliability, approved (`review-f9c2d42a2fe90df3`); advisory findings in `comparison.rs`: WARNING
  `R3-001` (553-559), SUGGESTION `R3-002` (816-821), `R2-pairing-field-and-method-share-name` (857-858); added to T6's
  scope. Route: T6 (engine and query crates, tests, fuzz) and T7 (bench, ann-lab, bench scripts and docs) are
  independent units with disjoint surfaces, each with several minutes of work, so two writers run in parallel in this
  tree (writer trigger, parallelism): each commits only its own paths and leaves this document to the parent; one seam
  check (the full suite) runs after both.
- **L23 (2026-12-10, T6 writer, as reported):** Generators, counters, zero copy (S14) and the T5 review findings.
  Zero copy (AC-CS10): `bind.rs` maps a query `nearest`'s own vector column to a copy extraction (`number_copy`, as
  plans already did), also without `project`; other columns and a vector column of a query without `nearest` stay
  borrowed. Tests `nearest.rs::ac_cs10_the_vector_column_of_a_query_nearest_is_a_copy` and
  `nearest_index.rs::ac_cs10_the_vector_column_of_a_nearest_through_an_index_is_a_copy` (RED: 20 of 20 rows borrowed;
  GREEN: 0). AC-CS1 (`random_plans.rs`): `Constructs::Vectors`, its own seed-17 stream (Base and TextJson streams
  unchanged); 12 tables with `f32`, `f32` cosine, `f16`, `i8`, `bit` columns, repeated vectors (ties), nulls, some with
  a 7.2 index and some with a ready vector index (VI6 threshold 5); thresholds, distance sort keys, projections,
  aggregates (count/min/max: sums depend on row order), `nearest` with and without permission, judged against an
  independent reference (VQ15 walk with permission); tests `ac_vq16_every_alternative_of_generated_queries_with_vectors_is_admissible`,
  `..._in_a_write`, `ac_vq16_the_plans_of_explanations_with_vectors_...` (8,026 `nearest` plans, 480 with `index`);
  coverage counted by `Reached::assert_vectors` (each metric, element, construct; 458 approximate paths, 52,530 ties);
  RR1 by `vq6_the_judgment_of_a_nearest_finds_the_results_that_are_not_admissible`. AC-CS3 (`fuzz.rs`): 100,000
  mutations of vector queries and plans, no panic, both error classes above 1 %. New: AC-CS8
  (`ac_cs8_null_distances_follow_the_logic_of_three_values`), AC-CS6 (`ac_cs6_a_query_nearest_at_its_memory_works_and_one_byte_less_fails`,
  an `allocations.rs` case), usage counters (`vq17_the_usage_counters_of_a_nearest_count_the_primary_key_and_not_the_vector_index`);
  AC-CS4, AC-CS2, AC-CS7, AC-CS12, AC-CS14 already covered by T1–T5 tests (named in the report). T5 findings:
  `R3-001` dismissed (an out-of-range `k` fails Q's execution before the window; pinned by
  `vq15_a_reference_nearest_with_a_k_out_of_range_fails_the_comparison`); `R3-002` fixed (the altered candidate's
  copies counted twice in the budget; `the_rows_of_an_altered_candidate_count_once_in_the_budget`, RED 10190 vs 5910);
  `R2-pairing-field-and-method-share-name` fixed (`by_visible_values`). Times: `random_plans` 59.8 s (17.3: 40.9 s),
  `fuzz` 44.4 s (29.4 s). Full suite, fmt and clippy clean on the whole workspace with T7's commits.
- **L24 (2026-12-10, T7 writer, as reported):** T7 code `a3dcce87`, `718e11fd`. `vector_data.rs`: seeded uniform
  `f32` vectors (128), `cat = k mod 10`, radius 7.8 (about 85 of 100,000 rows per query). `worker/vectors.rs`: table
  `vectors` with `ix_cat` and `ix_v` (`l2`, waited ready); W38 exact `nearest` with `cat = i mod 10`, W39 approximate
  without filter; direct 7.6 `nearest_exact` and `nearest`; checksum of rows, keys, distance bits and path; 1,000
  searches on 100,000 rows (100 on 10,000 reduced); one process (W38's) measures both; report section *Consultas de
  vecinos más cercanos*; `Load::ALL` 39 loads. Example `vector_queries` plus `pgvector_compare.sh … --consultas` for
  W38, W39 and a threshold (`l2 < 7.8`); pgvector IVFFlat with Krummi's lists and probes. `ab_loads.py` covers
  W36–W39 (W37 and W39 run in their process's load). Smoke at full scale, concurrent with tests: W38 0.16–0.44 and W39
  about 0.003 of their direct operations; reduced: W38 102 ms against 32 ms, W39 870 ms against 151 ms. Not run:
  `pgvector_compare.py --consultas` (Docker is the parent's).
- **L25 (2026-12-10):** Diagnosis of the W38 and W39 overhead (explorer, opus/medium, code only, no measurement).
  W39: the statement reads all 100,000 rows and pushes every passing primary key into a distinct `Sorter` with no cut
  (`query/nearest.rs:185-201`, `sort.rs:174-211`), sorts them (`finish_keys`, `sort.rs:439-452`), and keeps the exact
  top-k for the first 20,001 rows; the direct search counts passing rows from the index counters without reading the
  table (`table/nearest.rs:765-782`). W38: the planner likely prices a full scan (100k × `ROW`) below 10,000 `ix_cat`
  fetches (`plan.rs:1821-1824`) with rows of about 530 bytes; the exact `nearest` pushes every row into a `Sorter`
  (tick, reserve, measure, encoded key, whole `TableRow`, cut every k) where the direct path uses a bounded heap
  (`TopK::admits`), and the projected distance is computed a second time in `measure` (sort key `key=true`,
  projection `key=false`). Decision: T10 before the measurements (S13 needs ≥ 0.80 or a recorded miss, and 0.003 is a
  design defect, not a calibration).
- **L26 (2026-12-10):** RDD of T7, `e7501302..718e11fd` (HEAD detached at `718e11fd`; about 1,440 lines), lenses
  readability, reliability, approved (`review-61f972af811ef355`); advisory: WARNING `R2-vi6-threshold-copy`
  (`krummi-bench/src/workload.rs:1139-1140`), `R3-wait-ready-no-failure-exit` (`worker/vectors.rs:356-376`); SUGGESTION
  `R2-query-param-by-load` (`vectors.rs:233-236`), `R2-truth-order-doc` (`vectors.rs:274`),
  `R3-full-scale-approximate-path-unproved` (`tests/worker.rs:294-328`), `R2-recall-literal-k`
  (`scripts/bench/pgvector_compare.py:181`). RDD of T6, `718e11fd..9ac0039b` (about 1,760 lines with the log), lenses
  risk, readability, reliability, approved (`review-68b724e07ba11185`); advisory: WARNING
  `R3-peak-budget-altered-candidate` (`comparison.rs:852-854`); SUGGESTION `R3-usage-counter-formula-pinned` and
  `R2-unexplained-reread-formula` (`tests/nearest_index.rs:952`), `R2-duplicated-metric-name-mapping`
  (`tests/random_plans.rs:2037-2041`), `R2-misplaced-project-comment` (`random_plans.rs:2064`),
  `R2-projection-doc-id-always` (`random_plans.rs:1958-1959`). Both sets go to T10's writer, which started on the
  nearest overhead (L25) with the T7 findings in its brief.
- **L27 (2026-12-10, T10 writer, as reported):** T10 `8d1a0282` (perf), `b6c13437` (T6 findings), `dadee1c0` (T7
  findings). Causes confirmed (L25): W39 pushed every passing key into an uncut distinct `Sorter`; the exact sort
  encoded and charged every row and computed the projected distance twice. Changes: the exact `Sorter` keeps the
  greatest first sort key of its `k` rows (`bound`) and refuses a row whose first key, encoded into a reused buffer,
  is past it, before measuring or charging it; `push_nearest` computes the distance once. A query's `nearest` through
  an index (`Members::Rows`) keeps no keys: with a filter it reads its input up to threshold + 1 passing rows with a
  vector, then searches through the index with `Passing::Rows`, asking the query's whole predicate of each candidate
  and pending row (`QueryRows`); without one it takes `vector_rows` (index counters plus pending rows, as 7.6) and
  reads no row past the threshold. Plans (`Members::Keys`, VQ8) keep the distinct key sort. VI6 decision, counters,
  `exact()`/path and the AC-VQ7 hook unchanged. A regression the random queries caught (`ac_vq16_every_alternative_of_
  generated_queries_with_vectors_is_admissible`, alternative "primary key" with `id > p`): when the source's ranges
  hold the filter exactly the residual predicate is empty, so the membership now uses the whole predicate (patterns
  tokenized for it); pinned by `vq7_a_search_through_the_index_keeps_the_filter_its_source_ranges_hold` (RED: "row 1443
  does not pass" with the residual; GREEN with the whole predicate). Tests that pinned the old full read (implementation
  detail): examined rows and usage counters (`reranked(k) + k` reread, derived from `RERANK_PER_NEIGHBOUR` and
  `RERANK_AT_LEAST`, closes `R3-usage-counter-formula-pinned` and `R2-unexplained-reread-formula`); the key spill and
  its cancellation now run a plan (queries keep no keys), and the query gives the same rows within the same 64 KiB
  budget. RED on a `git archive HEAD` copy (with a `reranked` scaffold): the examined, usage, spill and new
  `vq17_a_filtered_search_reads_its_input_only_past_the_threshold` tests failed (3,023 rows examined, at least 34;
  `[23, 1, 3023]` against `[23, 0, 23]`), and the comparison peak test failed with limit exceeded at 8,865 bytes.
  T6 findings fixed: `R3-peak-budget-altered-candidate` (each kept altered row gives back its copy's count;
  binary-searched peak test), `R2-duplicated-metric-name-mapping`, `R2-misplaced-project-comment`,
  `R2-projection-doc-id-always`. T7 findings fixed: `R2-vi6-threshold-copy` (`EXACT_THRESHOLD` doc-hidden public,
  `vectors::approximate`), `R3-wait-ready-no-failure-exit` (fails at once when `vector_work_alive()` is false; no test,
  the bench cannot end the worker; a worker retrying a failure still blocks `wait_vector_idle`, whose bounded variant
  is test-only in `vector_worker.rs`), `R2-query-param-by-load` (category set when the statement has a parameter 2),
  `R2-truth-order-doc`, `R2-recall-literal-k`; `R3-full-scale-approximate-path-unproved` answered by a unit test of
  `approximate` for both scales plus the full runs below, whose statement and direct checksums include the path.
  Planner (W38): one explain shows the full scan (cost 183,048 against `ix_cat` 187,420; estimate 10,007 rows); the
  premise "the cost ignores row width" is false (`far_scale`, `disk_fetch`, planner-io S3). Measured crossover with
  200,000 rows of 500 bytes in memory (`planner_crossover`): model about 6 % Apart and 10 % Forward, measured about
  8.5 % and 13-14 %. No recalibration in T10 (needs both machines and the disk model, touches other loads); follow-up.
  With `ix_cat` forced W38 measured about 0.93 (probe, 300 searches). Measurements, `KRUMMI_BENCH_ROLE=worker
  target/release/krummi-bench run krummi W38 full work/t10/<run>`, ratio direct/statement per round: before
  (`base1`, HEAD `10282fbc`) W38 0.331, 0.371, 0.375, 0.359; W39 0.0033, 0.0035, 0.0032, 0.0033. After (`after1..3`)
  W38 0.673, 0.736, 0.765, 0.747 / 0.696, 0.777, 0.725, 0.718 / 0.722, 0.746, 0.752, 0.711 (statement 5.2-5.9 s
  against direct 3.9-4.3 s per 1,000 searches); W39 0.908, 0.911, 0.886, 0.978 / 0.916, 0.895, 0.898, 1.013 / 0.896,
  0.828, 0.929, 0.928. W39 meets S13; W38 stays below 0.80 because of the scan path the planner picks (scan and filter
  alone about 5.7 ms per search against 0.44 ms through the covering index). Defaults: no per-statement caching (not
  measured as significant); the planner left unchanged. Checks on `dadee1c0`: `cargo fmt --all --check` clean, `cargo
  clippy --workspace --all-targets -- -D warnings` clean, `cargo test --workspace --no-fail-fast` 112 suites, 1,946
  passed, 0 failed. Stores under `work/t10/` deleted.
- **L28 (2026-12-10):** RDD of T10, `10282fbc..487dc58c` (about 1,120 lines), lenses resilience, readability and
  reliability, lineage `review-d6774d87583d9e8e`: **approved**, acknowledged. Advisory findings, informational:
  WARNING `R2-copy-bytes-duplicates-admitted` (`comparison.rs:866-877`, the test hook's copy count restates
  `Keys::admitted`; kept, test-only); WARNING `R3-past-bound-encode-panics` (`sort.rs:210-213`, dismissed: the same
  value reaches the same `expect` at `sort.rs:254` when the row is pushed, so the early exit adds no panic path);
  WARNING `R3-vector-rows-rereads-pending` and `R4-002` (`table/nearest.rs:949-978`, the unfiltered count reads each
  pending row by key; kept, as the direct 7.6 search counts them; a follow-up if pending rows grow large);
  SUGGESTION `R2-query-filtered-by-arg-count`, `R2-rows-unreachable-message-inverted`,
  `R3-wait-ready-dead-worker-untested`, `R4-001` (informational). T8 (annotations and guides) delegated to a writer
  (opus/high; context backstop). T7 measurements start: complete Linux benchmark of `487dc58c` on the runner.
- **L29 (2026-12-10):** T8 `bbae3011`, `653c568c` (delegated writer, opus/high): the annotations of *Anotaciones a
  otros PRD* dated 2026-12-10 in `queries`, `queries-single-table`, `queries-plans-explain`, `queries-text-json`,
  `tables-vector-indexes` and `krummi` PRDs (Spanish and English), VQ18 notes in design documents 4, 5, 8, 12 and the
  design README; guides: the owned vector column of a query `nearest` (`queries.md`), a pointer from
  `vector-indexes.md` to queries, and a *Queries* entry in the root README. Doc tests: `krummi-query` 18 and `krummi`
  128 + 22 passed. T7 measurements, complete Krummi and Voron benchmarks (`--solo-krummi-voron`):
  - Linux, `487dc58c` (`work/runner/20261210T205258.964Z-487dc58ca115-run`, 20:52–21:19 UTC; stores in
    `~/krummi-runner/bench-stores`, because the first run, `work/runner/20261210T204707.124Z-487dc58ca115-bench`, ran
    out of the 16 GB `/tmp` tmpfs at W36): 36 of 39 thresholds; misses `consulta-lecturas` 0.70 and
    `consulta-intervalos` 0.55 (the known gaps, L45 of 17.3) and **W38 0.68** (180 against 262 searches/s); W39 0.95
    (4,736 against 4,960); W36 0.95, W37 0.96.
  - Windows, `653c568c` (code of `487dc58c`; 20:51–21:11 UTC, report `work/vq16/banco-windows.md`, RavenDB cloned
    into `work/ravendb-7.2.7`, stores in `work/bench`): 34 of 39; misses the two known gaps (0.62, 0.51), **W38 0.74**
    (187 against 251), and W36 0.77 and W37 0.19, whose rows/s (statement 332,747 and 326,006, floor 413,603) are
    about five times below 17.3's Windows run (W36 1,789,523, floor 2,496,856, L46 of 17.3) while their Linux ratios
    hold; W39 0.90 (4,714 against 5,193). N11 A/B on Windows (base `94e2ad9c`) started to tell an environmental cause
    from a regression.
- **L30 (2026-12-10):** N11, one round of every load, base `94e2ad9c` against the branch (`ab_loads.py`). The
  script failed twice on Windows before measuring: the base's refusal of W38 came decoded with the ANSI code page
  (`vÃ¡lida`) and did not match, fixed in `4e412506` (UTF-8 decoding; RED: the traceback
  `RuntimeError: ... carga no válida: W38`, GREEN: the next round reports `no tiene la carga W38`); then a relative
  branch binary path that `subprocess` on Windows did not find (an absolute path, no code change). On the runner the
  base binary is copied from the target folder `cargo metadata` reports.
  - Linux (`work/runner/20261210T212148.394Z-4e412506110b-run`, base built in
    `work/runner/20261210T212136.737Z-94e2ad9cf2e2-run`): more than 3 % apart W4 0.955, W21 0.783, W23 0.813,
    W24 0.913, W28 0.880, W29 0.853, W30 0.948, W31 1.033; W33–W37 0.972–0.990; W38 and W39 only in the branch.
    10 rounds of W4, W21, W23, W24, W28–W31 and W33–W37 started.
  - Windows (21:29–21:46 UTC, `work/ab/n11-windows-1.md`, branch binary of `653c568c`): **W36 0.195** (541.6 against
    2,775.3 ns/op); more than 3 % apart, slower: W2, W3, W5, W6, W7, W10, W22, W23, W25, W33, W37; faster: W8, W11,
    W28, W29, W34. 10 rounds of W36 (its process measures W37) started.
- **L31 (2026-12-11):** A Windows update restarted the machine at about 22:29 UTC on 2026-12-10 (the Windows 10-round
  A/B died in its first branch round; logged as a wait until the user resumed the session at 06:15 UTC).
  - N11 Linux, 10 rounds (`work/runner/20261210T214446.902Z-4e412506110b-run`, 21:44–00:19 UTC, finished on the runner
    during the restart): W4 0.987, W21 1.077, W23 1.007, W24 1.026, W28 0.984, W29 1.014, W30 1.003, W31 1.002, W33
    0.979, W34 0.984, **W35 0.985 (10 of 10 branch rounds slower than the slowest base round)**, W36 0.996, W37 0.990.
    The loads of round 1 more than 3 % apart are noise. W35 (a query with a sort and a limit) is a steady 1.5 %
    slower: the likely cause is the T10 early exit of the shared `Sorter` (`past_bound` encodes the first key of every
    pushed row into its scratch, and an admitted row encodes it again); under 3 %, recorded, not changed.
  - N11 Windows, W36 10 rounds (`work/ab/n11-windows-w36.md`, 21:46–22:25 UTC): W36 1.032, W37 0.958 (0 of 10 branch
    rounds slower than the slowest base round); round 1's W36 0.195 was noise: the base median moved from 541.6 to
    1,998.7 ns/op between runs, so W36 on Windows is bimodal.
  - pgvector, VQ16, on Linux (`work/runner/20261211T061650.501Z-4e412506110b-run`; the Krummi side by the example
    `vector_queries`, PostgreSQL 17.12 and pgvector 0.8.7 in Docker on the runner, one thread, 100 lists, 4 probes,
    100 measures; the Linux machine was idle, Windows was measuring N11): p50/p95 ms Krummi against pgvector: W38
    exact with `cat = v` 5.84/6.04 against 4.57/5.24; W39 approximate 0.21/0.24 (recall@10 0.152) against 0.96/1.62
    (0.143); `l2 < 7.8` threshold (135.8 rows per query) 15.01/15.66 against 13.64/14.79. Same rows per query on both.
- **L32 (2026-12-11):** N11 Windows, 10 rounds of the loads more than 3 % apart in round 1 (`work/ab/n11-windows-10.md`,
  06:16–07:30 UTC, base `94e2ad9c`, branch binary of `653c568c`): W2 1.007, W3 1.006, W5 1.016, W6 0.977, W7 0.995,
  W8 0.999, W10 0.994, W11 1.016, W22 0.979 (4 of 10 branch rounds slower than the slowest base round), W23 0.984,
  W25 0.986, W28 1.005, W29 1.006, W33 0.990, W34 1.030, W35 1.016. Every load is within 3 %; round 1's gaps were
  noise. W35 is not slower on Windows, so its Linux 1.5 % stays a recorded observation. T7 done.
- **L33 (2026-12-11):** RDD of the last slice `487dc58c..7c589867` (T8 docs, the `ab_loads.py` UTF-8 fix and the
  execution log): approved, lineage `review-dc9e2331df3418f7`, lenses readability and reliability, acknowledged. Two
  SUGGESTION findings (R2-001, R2-002) on the task table rows of T7, T10 and T8: wording of T7's outcome and missing
  code formatting and log references in the commit cells; both applied. No blocking findings.

- **L34 (2026-12-11):** Final checks at `af604f32`: fmt and clippy clean, `cargo test --workspace` 1,946 passed, 0
  failed, 38 ignored. Codex code review round 1 (`docs/reviews/queries-vectors/2026-12-11-code.md`, range
  `94e2ad9c..af604f32`): findings, R1 blocker (approximate `nearest` outside the execution memory budget), R2 major
  (comparison ties L2 rows by the rounded distance), R3 major (`nearest` charges unread output rows as examined), R4
  minor (plans accept duplicate distance sort keys and aggregates), R5 minor (bench readiness wait not bounded by its
  deadline). R1 and R3 go to T11 (writer), R2, R4 and R5 to T12 (inline).
- **L35 (2026-12-11):** Codex round 1 fixes, each with its RED test first (details and evidence in
  `docs/reviews/queries-vectors/2026-12-11-code-resolutions.md`): R5 `37a42b33` (the bench wait for the vector
  index waits for the worker only until its limit), R4 `1b09319f` (the plan binder shares `repeated_distance`), R2
  `1134dfae` (`model::Distance` gains `key`, which no document writes; the comparison's reference adds a column with
  the key of each `l2` sort key and ties by it), R1 and R3 `aae65f25` (one commit, both in `query/nearest.rs`: the
  search through an index reports its memory with `Step::Memory`, reserved at the `nearest`'s path and given back
  when it returns; the rows found stay reserved until the cursor drops them; past the budget the approximate search
  fails with limit exceeded, since its working memory cannot spill, a default documented at `through_index`; each
  row is examined just before its reread, through a `SortedSource` trait whose `next_row` takes `Control`). Checks at
  `aae65f25`: fmt and clippy clean, `cargo test --workspace` 1,952 passed, 0 failed, 38 ignored.
- **L36 (2026-12-11):** RDD of the Codex round 1 fixes `af604f32..52b95a55`: approved, lineage
  `review-03edbc5c4dcc20af`, lenses resilience, reliability and readability, acknowledged. Advisory findings, all
  informational and without descriptions from the provider: WARNING R2-001 (`vector_worker.rs:1585`, the new hidden
  hook's doc), R3-001 and R4-001 (`query/nearest.rs:459-474`, the search's reservation and its release on the error
  path), R3-002 (`table/nearest.rs:946`, the footprint of the filtered top); SUGGESTION R2-002, R2-003, R3-003. Read at
  those lines: the error path releases what the search reserved before it returns, and `Held` gives back its bytes
  when dropped; kept as they are. No blocking findings.
- **L37 (2026-12-11):** Codex round 2 (`docs/reviews/queries-vectors/2026-12-11-code-02.md`, fix range
  `af604f32..08236f30`): R2–R5 verified resolved; R1 still open, as a blocker: on a store on disk the approximate
  search fails past the memory budget where VQ17 asks it to spill as `top_k`. The wrapper reported `violation` with
  `refs` as the only unexpected change: `refs/remotes/origin/main` moved at 09:14:39 UTC, during the review, which
  another session's fetch or push did (refs are shared by every copy; Codex's sandbox keeps `.git` read-only and its
  report lists no change of its own). Nothing reverted; the loop goes on (default, no stop during a run). R1's fix,
  default taken: past the memory budget the search through an index gives back its memory and the `nearest` falls
  back to the exact path, which spills on a store on disk (T11, reopened).
- **L38 (2026-12-11):** R1 round 2 fix `41272866` (writer): past the memory budget the search through an index gives
  back its memory and the `nearest` reads the passing rows again into the exact `top_k`, which spills on disk; the
  query vector buffers are counted. RED was Codex's disk reproduction; a test of the plan's fallback over `ci`,
  `ci_ai` and composite keys passed at once. Gaps recorded in the resolutions. Checks: fmt and clippy clean, 1,954
  passed, 0 failed, 38 ignored.
- **L39 (2026-12-11):** RDD of the R1 fallback `08236f30..470d0ea0`: approved, lineage `review-446a056854cbd549`,
  lenses resilience and reliability, acknowledged; advisory WARNINGs R3-001, R3-002 and R4-fallback-full-scan (the
  fallback's full scan, already a recorded gap), SUGGESTIONs R3-003 and R4-fallback-unobservable; no blocking findings.
  Codex round 3 (`2026-12-11-code-03.md`): R1 still open (a plan's fallback keeps the key set's reservation, so the
  exact sorter can use up the memory before it spills) and R6, new, major (the fallback sorter gets a second spill
  allowance). Both to T11's writer, with `sort.rs` and `spill.rs` added to its surface.
- **L40 (2026-12-11):** Round 3 fix `2947eb8d` (writer): a plan's in-memory key set keeps only its keys' bytes; the
  `nearest`'s sorts share one spill counter; either sort spills to make room for the other (a second form of R1 found
  while probing). Checks: fmt and clippy clean, 1,958 passed, 0 failed, 38 ignored.
- **L41 (2026-12-11):** RDD of the round 3 fixes `470d0ea0..1199c494`: approved, lineage `review-9b4c40f79f2019fe`,
  lenses resilience and reliability, acknowledged; three informational SUGGESTIONs, no blocking findings. Codex round
  4 (`2026-12-11-code-04.md`): R6 verified; R1 still open for rows that take most of a small budget (the key set does
  not spill below its run floor, and the finalized key set cannot spill during the fallback). To T11's writer.
- **L42 (2026-12-11):** Round 4 fix `f5c65f77` (writer): a sort of the `nearest` that cannot fit a row makes the other
  spill, below the run floor too; a fallback writes the in-memory key set to a file first. Checks: fmt and clippy clean, 1960 passed, 0 failed, 38 ignored.
- **L43 (2026-12-11):** RDD of the round 4 fix `1199c494..0faba187`: approved, lineage `review-7eabb79135b845cb`,
  lenses resilience and reliability, acknowledged; informational WARNINGs R3-tiny-run-thrash and R4-beside-tiny-runs
  (`sort.rs:261-269`: a sort made to spill below the run floor may write small runs, so a wide row beside many small
  ones can multiply files) and R3-unconditional-fallback-key-spill and R4-fallback-eager-key-spill
  (`nearest.rs:441-446`: a fallback writes the key set to a file even when it would fit), SUGGESTION
  R3-tests-do-not-observe-mechanism; recorded as follow-ups (they cost performance only past the memory budget), no
  blocking findings. Codex round 5 (`2026-12-11-code-05.md`): **approved**, R1 verified; R1–R6 closed after five
  rounds.

- **L44 (2026-12-11):** A/B of the review fixes on Windows (`ab_loads.py`, base `653c568c`, before the fixes, against
  the branch): `0faba187` 10 rounds W38 1.027, W39 0.906 (`work/ab/fixes-w38-w39.md`); 20 rounds W38 1.029, W39 0.914,
  8 of 20 slower (`fixes-w39-20.md`). A 4 KiB step in the search's memory report (one `Step::Memory` per step, not per
  posting) measured W38 1.006, W39 0.929, 7 of 20 slower (`step-w39-20.md`): within the noise, so it was discarded
  (no measured gain to justify it). Bisect, 20 rounds: `aae65f25` (R1/R3) W39 0.915, 6 of 20 slower; `41272866`
  (fallback) W39 0.904, 18 of 20 slower (`bisect-*.md`); no single commit isolates it. W39 against its 7.6 direct
  search with the step build (`branch-step.exe`: `0faba187` plus the step), 3 runs of `run krummi W38 full` (`work/t11-w39-1..3.log`): 0.883, 0.935, 0.940, 0.852 /
  0.959, 0.958, 0.857, 0.986 / 0.967, 0.978, 0.861, 0.841; it meets S13 (0.80). Default: the W39 cost of the memory
  accounting and the fallback (about 8 % of the statement against the pre-fix branch) is recorded as a follow-up.
- **L45 (2026-12-11):** Independent verifier (sonnet/high) over `94e2ad9c..03d8b65d`, whole document: S1–S12, S14,
  S15 PASS; S13 PASS with the recorded W38 miss; no blockers. Checks observed: fmt and clippy clean, `cargo test
  --workspace` 1960 passed, 0 failed, 38 ignored. Its probes: S9 (`nearest` counts as a node in `nodes` and `depth`)
  and S4 (`limit` over a `nearest` is `invalid_chain`; k 0 and a null query vector give no rows) passed and are
  already covered; S2's distance inside a quantifier's `where` had no test: added as
  `vq3_a_distance_is_a_row_operand_in_a_quantifiers_where`, which also pins that a null distance acts there as a
  null `f64` column does (`not any` keeps the row). Not run by the verifier: a differential run of 17.1–17.3
  commands against the baseline (their suites pass with their bytes).
- **L46 (2026-12-11):** RDD of the last slice `0faba187..73707fe0` (L44, L45 and the quantifier test; assessment
  medium, `under_budget`): approved, lineage `review-2a526210ed742189`, lens reliability, acknowledged; no findings,
  no advisories. Default: no Codex follow-up for this slice, which adds one test and log entries after Codex's
  approval of the code at `f5c65f77` and fixes no finding.
