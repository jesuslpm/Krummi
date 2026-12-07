# queries-plans-explain

Objective: implement the plans and explain PRD ([queries-plans-explain.prd.md](../../../docs/prd/krummi/queries/queries-plans-explain.prd.md), v1.0, 17.2; v1.1 amends PE8 and AC-PE6 for T10; v1.2 adds PE26 and PE27 for T11 and T12).
Branch `feat/queries-plans-explain`, delivery `ask-on-risk`, runner `cargo test --workspace`; measurements on Linux
(`scripts/runner/Invoke-Linux.ps1`, authorized by the user on 2026-12-06) and Windows. Estimate 12 to 20 h; start
2026-12-06 06:52:47 UTC.

## Specs

Each spec cites its PRD decisions and criteria by ID. The PRD's text is the authority: read it until *Referencias*,
with the *Códigos de los planes* table, *Validaciones y mensajes*, *Salida*, *Fuera de alcance* and *Dejado a la
implementación*. Every criterion below is quoted by ID; its PRD wording is the acceptance test.

- **S1, plan documents (PE2, PE3, PE22, PE24; codes table; AC-PE1, AC-PE4).** `plan/1` with `refs`, `params` and
  `root`; the eleven operators with their members; `execution/1.1` with a plan in `statement`; Krummi form (member
  order, lowest version), rewrite; the new codes `invalid_refs`, `too_many_ranges`, `invalid_range`,
  `unavailable_column`, `missing_key`, `invalid_diagnostics`; the 17.1 codes that apply to plans.
- **S2, plan binding and invalidation (PE5, PE7; AC-PE4, AC-PE5).** Phases syntax, structure, binding, types,
  invariants; `refs` against the catalog with different schema, its path, `expected` and `found`; column resolution
  against the input, aggregate `as` as a new column, key provenance (`missing_key`).
- **S3, plan execution (PE4, PE6, PE8; AC-PE1, AC-PE3, AC-PE6, AC-PE18).** Free tree; specialized paths for the
  existing shapes, a general executor for the rest; intervals with points, bounds, overlap and order; admission
  (points against `in_list`, only those of the ranges with lists since v1.1, so a range without lists counts none;
  null `k`/`offset`/`count`, the `ranges` budget); `top_k`, `key_union` and
  `key_intersect` spill; the `count(*)` shortcut; `key_lookup` damage; error paths per operator.
- **S4, explain (PE9–PE13, PE22; AC-PE2, AC-PE7–AC-PE10, AC-PE18).** Three modes; `explain/1`; diagnostics,
  confidence, completion, `search_truncated`; waits; rewrite of explanations with `invalid_diagnostics`.
- **S5, text form (PE14; AC-PE11).**
- **S6, bounded execution (PE15, PE17; AC-PE12).** `result/1` and the vector and JSON output forms.
- **S7, comparison (PE16; AC-PE13).** `comparison/1`, R, Q, C, verdicts, the joint pass, the memory budget, errors.
- **S8, usage counters (PE18, PE19; AC-PE14, AC-PE19).**
- **S9, execution sink and records (PE20, PE21; AC-PE15, AC-PE19).** Including the transaction identity.
- **S10, tests and schemas (PE23; AC-PE17; AC-CS3 extended to 100,000 mutated plans).**
- **S11, performance (PE25; AC-PE16).** Each of W23 to W35 at least 0.95 of `main` with 20 alternated rounds on
  Linux; the explained plan of W33 to W35 at least 0.95 of its query.
- **S12, documentation.** The guides (`docs/guides/queries.md`, `errors.md`, and those whose behavior changes) describe
  plans, explain, bounded execution, comparison, counters and the sink.
- **S13, budget name (PE26; AC-PE6).** PE26: "el presupuesto que limita los elementos de una lista de `in` (CU16) y
  los puntos de un recorrido de un plan (PE8) se llama `max_lookup_points`, y no `in_list`, en todos los sitios donde
  se nombra: las opciones al abrir, los `limits` de un documento de ejecución y de una llamada, su JSON Schema y el
  valor `found` de un límite superado. Su valor por defecto (10.000) y su máximo (1.000.000) no cambian. El cambio es
  limpio: `in_list` deja de aceptarse y falla como cualquier otro nombre desconocido (en un documento, como miembro
  desconocido de `limits`), sin versión nueva de los documentos". AC-PE6 adds: "un documento de ejecución cuyo
  `limits` tiene `in_list` falla como cualquier miembro desconocido de `limits`, en `/limits/in_list` (PE26)".
- **S14, nesting ceiling of an explanation (PE27; AC-PE1; validations table).** PE27: "Si el documento `explain/1` de
  una sentencia, de consulta o de plan, pasaría el techo de anidación JSON (128 niveles, contado el valor más interno),
  por ejemplo porque el plan llega al techo y la explicación lo mete en `plan`, explicar falla con `too_deep`, de
  cualquiera de las tres maneras, sin ejecutar nada, y `path` es el del primer valor de la explicación que pasaría el
  techo." AC-PE1 adds: "un plan de 127 contenedores JSON anidados (124 operadores, 123 `project` sobre un
  `table_scan`, con `depth` en 128) se prepara y se ejecuta, y explicarlo, de las tres maneras, falla con `too_deep`,
  mientras que el de 126 contenedores se explica y su explicación queda dentro del techo (PE27)" (wording of L31).
- **S15, intermittent test (no PRD; pending item of the closing report).**
  `tests::ac_v8_a_full_disk_or_no_memory_during_the_commit_of_values_off_their_leaf_applies_nothing` failed once at
  `crates/krummi/src/tests.rs:411` under a full workspace run. Find the cause and fix it, or, when it cannot be
  reproduced, make the next failure name its cause.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S2 | delegated (writer, context backstop) | done | see L4 |
| T2 | S3 | delegated (writer, context backstop) | done | see L6 |
| T2b | S3 (PE4 for key sets), T2 review findings | delegated (writer, context backstop) | done | see L8 |
| T3 | S4, S5, T2b review findings | delegated (writer, context backstop) | done | see L10 |
| T4 | S8, S9 (transaction identity only) | delegated (writer, context backstop) | done | see L12 |
| T5 | S9 | delegated (writer, context backstop) | done | see L14 |
| T6 | S6, S7 | delegated (writer, context backstop) | done | see L16 |
| T7 | S10, S12 | delegated (writer, context backstop) | done | see L18 |
| T8 | S11 | inline (runner); fix delegated (writer, context backstop) | done | see L20, L22 |
| T9 | closing: RDD of the last slice, Codex review, report | inline | done | see L23 |
| T10 | S3 (PRD v1.1: a range without lists counts no points) | inline (small) | done | 8af207c4, cc296e7f; see L24-L28 |
| T11 | S13 | inline (mechanical rename) | done | e150ea1d; see L30 |
| T12 | S14 | inline | done | 530b6a57, 1fc880f0, 48cc57e2; see L31 |
| T13 | S15 | inline | done (not reproduced; diagnosis in place) | 3bb822fe, 1fc880f0; see L32 |

## Log

- L1 (2026-12-06, user): "Implementa el PRD con ODD". Then, about the Linux runner: «Sí, usá el runner». Then, to the
  estimate: "Sí, arranca, ya no hagas más preguntas, toma tú la decisión."
- L2: exploration mapped the code (read-only explorer): documents in `crates/krummi-query/src` (one shared reader
  version, kinds `Query` and `Execution`); the internal plan is an access path plus fixed cursor stages
  (`crates/krummi/src/query/plan.rs`, `cursor.rs`), all `pub(crate)`; no per-operator metrics, pages, CPU time, usage
  counters, sink or public transaction identity; `Union` and `Intersect` do not spill. Route: every task is a
  delegated writer under the context backstop (the run is far larger than one session's context), one at a time:
  parallel writers in one tree would build each other's unfinished code, and worktrees are not used here.
- L3: decision (taken by the agent, the user asked for no more questions): queries keep their current executor;
  a plan whose shape matches an existing path (key lookup, the fixed-stage cursor over a scan, a lookup, a union or an
  intersection) is lowered to it, and other shapes run in a general tree executor. Explaining a query writes its
  chosen path as the equivalent plan, so preparing that plan takes the same specialized path.
- L4 (T1, worker): plan documents and validation. `plan/1` reader (`crates/krummi-query/src/read/plan.rs`), writer,
  rewrite, per-kind versions (`execution/1.1`), JSON Schemas, the `ranges` budget, the six new codes, binding, types and
  invariants (`crates/krummi/src/query/bind_plan.rs`, model in `operators.rs`); `validate` accepts plans; `prepare` and
  `execute` still refuse plans (T2 wires them). Tests: `crates/krummi-query/tests/plans.rs` (AC-PE1 without execution,
  AC-PE4, AC-PE5 through validation, AC-PE18 validate part) and `agents.rs` (AC-PE17 for plans and executions).
  Decisions: `refs` mismatches are checked in the order table id, schema state, schema version, columns, indexes; an
  unused pinned index is `invalid_refs`; `too_many_ranges` at path `""`. Behavior change: a document of a kind a
  function does not take (an execution or `store/1` given to `prepare`) now fails first with `unsupported_version` at
  `/krummi`, before its member errors. The worker wrote the code before the tests (no RED step); its tests passed
  only after fixing test mistakes and one real bug (that kind check). Checks by the worker: fmt, clippy and
  `cargo test --workspace` pass; parent spot check `cargo test -p krummi-query --test plans`: 11 passed.
- L5 (RDD of T1): the single T1 commit exceeded the reviewer context budget (`lens_context_budget_exceeded`), so it was split
  into five chained commits and each was reviewed alone. Records:
  - T1a dca2c6e8 (main..dca2c6e8), lenses risk, readability, reliability: approved, lineage review-9f1f6ead330af219, acknowledged. Findings (non-blocking): readability WARNING R2-task-log-claims-unseen-code (the log cites code of later slices: they are in the chain); SUGGESTION R2-unused-pub-crate-helpers (used by bind_plan.rs in the next slice); SUGGESTION R2-eager-mismatch-error and reliability SUGGESTION R3-003 (leaf_mismatch builds the TypeMismatch eagerly: pending, to fix in T2); reliability WARNING R3-001 (same as the log one); WARNING R3-002 (ranges budget untested in this slice: tested in eee8bc0c, ac_pe4_the_budgets_of_a_plan_document).
  - T1b 4a9e423f + correction 16d7da05 (dca2c6e8..), lenses risk, readability, reliability: correction_required, then approved after targeted validation; lineage review-d1395f41b766f6ba, acknowledged. Blocking: reliability CRITICAL R3-topk-empty-input-panic (risk WARNING R1 same): top_k over an input with no columns indexed placeholder position 0; fixed in 16d7da05 (regression test pending, T2). Non-blocking: readability WARNING R2-001 module-wide allow(dead_code) in bind_plan.rs (to remove in T2); WARNING R2-002 and reliability WARNING R3-source-name-ignored, operator table names not compared with refs in the binder: dismissed, the reader checks them (crates/krummi-query/src/read/plan.rs:116-117, check_names); SUGGESTION R2-003 glob re-export of operators (pending, T2); SUGGESTION R2-004 garbled module doc (pending, T2); WARNING R3-no-tests (tests in the last slice).
  - T1c 4cc961d5 + correction e1882217 (16d7da05..), lenses risk, readability, reliability: correction_required, then approved after targeted validation; lineage review-ae94bb99cf735c94, acknowledged. Blocking: readability CRITICAL R2-duplicate-column-message and reliability CRITICAL R3-dup-column-message: the shared names helper changed the 17.1 duplicate-column message of a query's columns; fixed in the correction (a verb per caller). Non-blocking, pending for T2: WARNING R2-hardcoded-execution-version (message hardcodes execution/1.1); WARNING R3-missing-op-fault (an operator without op reports unknown members first: compare with queries); SUGGESTION R2-empty-flag-name; SUGGESTION R2-unexplained-section-ref. Kept: WARNING R2-ranges-fault-path (too_many_ranges at path "" is what the PRD codes table says, the document); WARNING R3-signature-callers (crate-internal, the workspace builds); WARNING R3-plan-untested (tests in the last slice).
  - T1d 4b4dbc2c (e1882217..), lenses risk, readability, reliability: approved, lineage review-680e20670374680d, acknowledged. Non-blocking, pending for T2: WARNING R3-rewrite-dispatch-change (rewrite of an execution whose krummi text is malformed now dispatches by kind_named: check the 17.1 error stays the same); WARNING R2-schema-id-title-mismatch / R3 same (execution schema $id says execution/1, title execution/1.1); WARNING R2-dup-krummi-member-lookup (only_kinds repeats the krummi lookup); SUGGESTION R2-stringly-kind-dispatch; SUGGESTION R2-split-bracket-contract; SUGGESTION R3-hardcoded-found-plan. Superseded by T2: WARNING R2-overloaded-unsupported-version (execute refusing plans is temporary). Kept: WARNING R3-only-kinds-error-shift (deliberate: another kind fails first with unsupported_version, L4); WARNING R3-missing-plan-coverage (tests in the last slice).
  - T1e 1bb18c78 (4b4dbc2c..), lenses reliability, readability: approved, lineage review-fd31869a114dcec9, acknowledged. Non-blocking, pending for T2: WARNING R2-self-referential-expected / R3-001 (the removed-construct case compares `expected` with itself); WARNING R2-positional-plans-coupling (tests pick PLANS by position); SUGGESTION R2-misleading-included-column-comment; SUGGESTION R2-alias-p-duplicates-plan-doc; SUGGESTION R2-refs-identity-case-mixes-mutations.
- L6 (T2, worker): plans prepare and execute. Lowering (`crates/krummi/src/query/lower.rs`) of the shape
  `project? (aggregate | limit? sort?) filter? (table_scan | index_scan | key_lookup over index_scan)` with one interval
  onto the 17.1 stage cursor, and the key lookup; a general pull executor (`tree.rs`) for the rest; `plan_exec.rs`
  (`PlanStatement`, `Route`); `Statement::prepare_plan`, `Statement::query()` now `Option`; the planner caps a path's
  points at `in_list`; the PE23 hook `remove_row_keeping_entries`. Admission order: misuse and options, rebind,
  null count/offset/k in document order, `in` lists and scan points in preorder, cancellation. T1 findings fixed
  (dead_code allow, lazy `leaf_mismatch`, module doc, explicit re-exports, execution/1.1 text from the constant, schema
  `$id`, the removed-construct test); R3-missing-op-fault and R3-rewrite-dispatch-change verified unchanged and pinned by
  tests. Tests: `plan_execution.rs` (AC-PE3 with a reference interpreter, AC-PE5, AC-PE6, AC-PE18 first case, the
  lowering routes), `plans.rs` (AC-PE1 execution), `allocations.rs`. Worker checks: fmt, clippy, workspace tests pass
  (the doctest it fixed passed in `--doc`); parent spot check: `plan_execution` 8 and `plans` 14 passed.
  Deviation found by the parent: `key_union`/`key_intersect` run only in the general executor, while PE4 asks that a
  plan of the union or intersection shape use the 17.1 path like its query. Decision: T2b gives the 17.1 union and
  intersection a key set that spills past the memory budget, shared by queries and plans, and lowers those shapes onto
  it (queries then spill there instead of failing with limit exceeded, the behavior PE3 fixes for plans).
- L7 (RDD of T2): committed as three slices, each reviewed alone. Records:
  - T2a 99437cda (b47e203a..), lenses risk, resilience, reliability, readability: approved, lineage review-5297e489b6da70bc, acknowledged. Non-blocking, pending for T2b: resilience WARNING R4-merge-reservation-leak (Merge head reservations not released when a parent stops early or on error); readability WARNING R2-001 and reliability SUGGESTION R3-key-encode-ignored (Keys::key drops encode errors, Merge expects them); readability WARNING R2-002 and reliability WARNING R3-limit-arg (u64_arg maps another shape to no limit: state the binding invariant or fail); reliability WARNING R3-error-then-empty (after an error a later next() gives a clean end: check the cursor turns it into misuse, CF); reliability WARNING R3-topk-layout (top_k layout vs the bound output: verify they agree); SUGGESTION R2-003 (OWNED rule). WARNING R3-no-tests: tests in 5dfde027.
  - T2b eb96afd9 (99437cda..), four lenses: escalated (review completed with an inconclusive severe finding, maintainer action informational), lineage review-751647e11bed180d. The only finding, reliability R3-missing-tree-module, was downgraded by the tool (unverified location): dismissed, `tree.rs` is in the slice's base (added by 99437cda, `git cat-file -e 99437cda:crates/krummi/src/query/tree.rs`). The other lenses' findings were not surfaced by the escalated state.
  - T2c 5dfde027 (eb96afd9..), lenses reliability, readability: approved, lineage review-06f8e7dfb3e77dec, acknowledged. Non-blocking, pending for T2b: readability WARNING R2-001 (the reference `sum` counts a non-i64 as 0: make it unreachable); SUGGESTION R2-002 (the reference maps null count/k to unlimited/0: unreachable); SUGGESTION R2-003 (two null-placement polarities in the reference); SUGGESTION R2-004 (enum `Eq` shadows the trait); reliability SUGGESTION R3-001 (the ranges maximum case only checks prepare; executed in ac_pe6).
- L8 (T2b, worker): a shared key set (`crates/krummi/src/query/keyset.rs`) that spills past the memory budget, used by
  the 17.1 union and intersection (in memory as before; past the budget the keys go to the spilling sort, keeping the
  query's order: concatenation for a union, the second path's for an intersection) and by the plans' key sets (primary
  key order). Queries now spill there instead of failing with limit exceeded; a temporary store still fails with
  `memory_bytes` at the same paths. A `key_lookup` over a `key_union` of two or more scans, or a `key_intersect` of two,
  each an index or primary-key scan with one interval, is lowered to the query stages (`Route::KeySet`). `Control`'s
  memory counter is shared and `Held` gives reservations back on drop (fixes R4-merge-reservation-leak). T2 review
  findings fixed: key encoding through the shared key set, `u64_arg` invariant, reads after an error fail with misuse,
  `top_k` compared key columns by output position instead of input position (a real bug, now covered), `OWNED` named,
  the reference interpreter's nits. Tests: `spill.rs` (query union and intersection spill with the same rows, order and
  rows examined), `plan_execution.rs` (routes, plan key sets spilling), unit tests in `tree.rs`. The worker wrote the
  tests after the code (no RED observed). Worker checks: fmt, clippy, `cargo test --workspace` pass; parent spot check:
  `spill` 10 and `plan_execution` 8 passed.
- L9 (RDD of T2b): two slices, each reviewed alone. Records:
  - T2b-1 c7588f97 (a2191bed..), four lenses: approved, lineage review-9b5c671b82ddba10, acknowledged. Non-blocking, pending for T3: resilience WARNING R4-u64-arg-panic, reliability WARNING R3-u64-arg-panic, risk SUGGESTION R1-001 (u64_arg panics instead of an error if admission ever lets a non-u64 through: return an internal error); reliability WARNING R3-keys-layout-debug-only (key-set inputs read the key at the table positions, checked only by debug_assert: make it hold in release); resilience WARNING R4-union-spill-error-state and reliability WARNING R3-union-spill-error-state (Union::spill leaves a half-dismantled state on error: check the cursor turns later reads into misuse, CF, else fix); readability WARNING R2-overflow-kept-name-and-doc; SUGGESTION R2-keyset-in-order-bool. Kept: resilience WARNING R4-inorder-double-spill-footprint (a spilled in-order key set sorts twice; only past the memory budget, accepted).
  - T2b-2 c1c7f39d (c7588f97..), lenses reliability, readability, risk: approved, lineage review-9e43c5cb668ed75a, acknowledged. Non-blocking, pending for T3: reliability WARNING R3-keyset-filter-slots and R3-keyset-filter-untested (a filter with an `in` list above a key-set `key_lookup`: its list slots may be missing; test it against the reference); WARNING R2-/R3-general-ordered-flip (the shared arm set `ordered: false` for the General route too: make it explicit and pinned); WARNING R2-key-set-eligibility (routing rule hidden in a description function; `key_union` length unchecked); SUGGESTION R2-route-rematch.
- L10 (T3, worker): explanation and text form. Query-to-plan writing with estimates and confidence
  (`crates/krummi/src/query/plan_of.rs`, `diagnose.rs`, `table/estimate.rs` for the PE12 average frequency), the three
  modes and per-operator measures (`explain.rs`, `metrics.rs`, kept out of ordinary executions), per-thread logical page
  count (`krummi_tx::thread_pages_read`, cheaper than per transaction and without contention) and thread CPU time
  (`krummi-pager/src/cpu.rs`; `GetThreadTimes` on Windows advances in ~15 ms steps, so a short execution reports
  `cpu_us` 0), the `explain/1` writer, rewrite (`invalid_diagnostics`) and schema, and the text form
  (`crates/krummi-query/src/explain.rs`, `read/explain.rs`). Decisions: there is no internal error class, so broken
  invariants (`u64_arg`, the key-set layout) fail with misuse; execution members in a nodes entry where `execution` is
  absent (or missing where present) are `unknown_member`/`missing_member`, order or count mismatches
  `invalid_diagnostics` at `/diagnostics/nodes/i/node` or `/diagnostics/nodes`; rewriting an explanation counts its plan
  and query node budgets separately; the text form shows a filter's predicate and omits an interval covering the whole
  key; new public `Args::get`/`ArgRef` (krummi-query writes `args`). T2b findings fixed: `u64_arg` and the key-set layout
  fail in release, `Union::spill` errors turn later reads into misuse, `Overflow` renamed, `KeyOrder` instead of a bool,
  the key-set eligibility explicit; the `in` filter above key-set lookups is covered by AC-PE3 compositions; the General
  route's `ordered` setting is documented only (not observable). Tests: `crates/krummi-query/tests/explain.rs` (AC-PE7,
  AC-PE8 limit and count(*) parts, AC-PE9, AC-PE10, AC-PE11, AC-PE17 explain, AC-PE18 explain parts, the same route as
  the query on each 17.1 path), `random_plans.rs` (AC-PE2, 10,000 generated queries), Part 0 tests in `tree.rs`,
  `spill.rs` and `plan_execution.rs`. Only Part 0 observed RED; the T3 tests were written after a smoke run. Worker
  checks: fmt, clippy, `cargo test --workspace` (1618 passed); parent spot check: `explain` 11 passed. Pending: AC-PE8's
  dropped cursor (T5), PE25 measurement (T8).
- L11 (RDD of T3): six slices, each reviewed alone. Records:
  - T3a 6cc08565 (59436e99..), four lenses: approved, lineage review-730a4d14cbee7c70, acknowledged. Non-blocking: readability WARNING R2-001 (`Ranges::used/tuples/points` unused in the slice: used by later slices); WARNING R2-002 (`Planning.truncated`, `Opening.meter` and widened items without a reader in the slice: read by later slices); SUGGESTION R2-003 (`key_set_description` panics if `query_key_set` widens: share one classification, pending for T4); SUGGESTION R2-004 (route assertions pick compositions by position, pending for T4); reliability WARNING R3-intersect-short-circuit-untested (pending for T4); WARNING R3-general-route-ordered-flip (General now opens with `ordered: true`: pin that a General route never carries a sort, pending for T4); WARNING R3-single-input-key-union-reroute (a one-input `key_union` no longer lowers: pin its results, pending for T4); SUGGESTION R3-misuse-paths-partly-untested (layout misuse unreachable from valid documents, kept).
  - T3b fdbd5c9a (6cc08565..), lenses reliability, readability: approved, lineage review-a54b1ee4e59add73, acknowledged. Pending for T4: readability WARNING R2-covering-literal (`let covering = true` unexplained); WARNING R2-whole-primary-asymmetry (`>=` and null equality in the one-row shortcut); WARNING R2-window-exact and reliability WARNING R3-window-exact-on-unknown-count (an unreadable count/offset is labelled exact); WARNING R2-stale-whole-doc; reliability WARNING R3-average-rows-expect-panic (vector column fallback `expect`); SUGGESTIONS R2-anonymous-tuple, R2-unnamed-used, R2-dup-average-rows. WARNING R3-untested-new-modules: tests in 3cd728a5.
  - T3c 3028fd28 (fdbd5c9a..), lenses resilience, reliability, readability: escalated (unknown causality), lineage review-b12eb885587b28a2. Its only escalated finding, reliability R3-metrics-module-undeclared, dismissed: the modules are declared in the next slice (`git show 8eb1f3cf -- crates/krummi/src/query/mod.rs`: `+mod metrics;`). The other lenses' findings were not surfaced by the escalated state.
  - T3d 8eb1f3cf (3028fd28..), lenses reliability, readability, resilience: approved, lineage review-0e2798b4bcd3e869, acknowledged. Pending for T4: resilience WARNING R4-001, readability WARNING R2-002, reliability SUGGESTION R3-blind-error-mapping (`blind_choice` returns store errors without `control.store_error`); readability WARNING R2-001 (`Call.executed` and the values can disagree, dropping an execution silently); reliability WARNING R3-measure-index-alignment and SUGGESTION R2-004 (measures paired with estimates by index: assert the paths); WARNING R3-aggregate-completed (an unmetered grouped aggregate is not completed unless it returned one row: check against PE13); WARNING R3-blind-choice-default (all-infinite or NaN costs fall to candidate 0); SUGGESTION R2-003 (positional `None, false` to `choose`). Kept: WARNING R3-no-tests (tests in 3cd728a5); WARNING R3-undeclared-modules (declared files exist from the earlier slices).
  - T3e 2daaa40f (8eb1f3cf..), lenses risk, reliability, readability: approved, lineage review-7e38c15cf7fd9005, acknowledged. Pending for T4: readability WARNING R2-implicit-executed-flag (a nodes entry's execution members inferred from the member count); SUGGESTION R2-duplicated-outcome-mapping; reliability WARNING R3-explain-args-expect-panic (`ExplainDoc::of` expects every argument set). Kept: WARNING R3-missing-explain-tests (tests in 3cd728a5).
  - T3f 3cd728a5 (2daaa40f..), lenses reliability, readability: approved, lineage review-0eb78c9eef40fdb6, acknowledged. Pending for T4: readability WARNINGs R2-dead-first-second, R2-dead-depth-enumerate, R2-comment-overstates-assertions and reliability WARNING R3-pe7-per-operator-rows-unasserted (assert every operator's rows); reliability WARNING R3-pe10-wait-timing-race (take the start instant before spawning the releaser); WARNING R3-pe10-wait-not-interrupted (assert the deadline and cancellation return before the release); WARNING R3-cpu-us-windows-flaky (`cpu_us > 0` at ~15 ms ticks: make the work long enough or bound it differently); SUGGESTIONS R2-unexplained-member-counts, R3-pe2-other-values-silent-skip.
- L12 (T4, worker): usage counters and transaction identity, plus the T3 review findings (Part 0). Counters
  (`crates/krummi/src/table/usage.rs`): 16 cache-line-aligned shards picked per thread, Relaxed `fetch_add`, read as
  `base` plus the shards saturating at `u64::MAX` (the PE23 hook `Store::set_usage_counter`, `#[doc(hidden)]`, sets
  `base`); `Store::usage()` gives `UsageCounters` (tables in byte order of name, `TableUsage`, `RowUsage`, `TreeUsage`,
  `IndexUsage`). Decisions: row counts are kept per table in a `Pending` and applied at commit (an abort counts no
  rows), reads count when made; a read is a seek when it starts at a bound or an equality and a scan when it starts at an
  end of the tree, counted at the first step of each end; a row read through an index also counts one primary-key seek
  and entry, as `key_lookup`; emptying a table counts its rows deleted and their entries written in every tree; an
  identical update counts an updated row with 0 entries written; vector search and Krummi's own reads (sampling,
  estimates, index creation, the count(*) shortcut) are not counted; deleted tables and removed indexes leave the
  registry on commit, a renamed table keeps its counters. Transaction identity: the existing process-unique serial
  (`ReadTransaction::id`, `WriteTransaction::id`, `QueryTx::transaction_id`), unique within one opening, no promised
  order (PE21). Hot-path cost (one `Arc` clone per scan, one Relaxed add per entry) is measured in T8. Part 0: every T3
  finding fixed except three dismissed with evidence: R3-aggregate-completed (an aggregate gives exactly one row, after
  its input ended: consistent with PE13, pinned in ac_pe8), R3-single-input-key-union-reroute (a one-input `key_union`
  fails at prepare with `invalid_arity`, pinned by `pe4_a_key_union_of_one_scan_is_not_a_plan`),
  R3-pe10-wait-not-interrupted (PE10 refers to CU14/AC-CU17: the call fails when the sample is released, asserted at
  400 ms or more). Tests: `crates/krummi-query/tests/usage.rs` (AC-PE14, AC-PE19, PE21 identity), Part 0 tests in
  `tree.rs` (RED observed), `estimate_tests.rs`, `explain.rs`, `plan_execution.rs`, `random_plans.rs`. Usage tests were
  written after the code (no RED). Guides: `queries.md` *Usage counters*, `transactions.md` *Transaction identity*.
  Worker checks: fmt, clippy, `cargo test --workspace` (1630 passed), with `test-hooks` (1099 passed); parent spot check:
  `usage` 6 passed.
- L13 (RDD of T4): three slices, each reviewed alone. Records:
  - T4a f3876941..268b2311 (8c14c72a..), lenses reliability, readability, resilience: approved, lineage review-fac36b43ed005bb2, acknowledged. Pending for T5: resilience WARNING R4-measure-pairing-panic (the path pairing `expect`/`assert_eq` panics after the execution ran: return an error or a debug-only check); readability WARNING R2-001 (`Estimate.cost` is the start cost for an interval but the whole cost for an operator); SUGGESTION R2-002 (`Statement::explain` still derives its own values: use `call.values()`); SUGGESTION R2-003 (`&NODE[..4]`: name the estimate members); reliability WARNING R3-without-values-unique-row-estimate-untested (the one-row shortcut change has no test); SUGGESTIONS R3-scan-covering-flip-untested, R3-window-non-u64-confidence (test a limit with offset past the input).
  - T4b c3853ac7 (268b2311..), four lenses: approved, lineage review-86022e3a6e1c40ea, acknowledged. Pending for T5: resilience WARNING R4-usage-counter-resurrection-leak and reliability WARNING R3-stale-snapshot-counter-resurrection (a read transaction with a snapshot older than a table or index drop re-creates its counters after `Usage::retire`: check whether `Store::usage` can show it, and fix the leak); readability WARNING R2-overlapping-counter-indices (tree and row counter constants share 0..3 through untyped `usize`); SUGGESTIONS R2-misleading-wrap-comment, R2-finished-tuple-alias, R2-duplicated-state-lookup. WARNING R3-missing-usage-tests: tests in 724dd4d8.
  - T4c 724dd4d8 (c3853ac7..), lenses reliability, readability: approved, lineage review-5564dea187c9606e, acknowledged. Pending for T5: reliability WARNING R3-bulk-load-index-entries-unasserted; SUGGESTIONS R3-upsert-update-path-untested, R3-doc-claims-unpinned (checking the store and vector indexes count nothing), R3-sequential-identity-unasserted, R2-saturation-doc-overstates, R2-absolute-entries-read-unexplained.
- L14 (T5, worker): execution sink and records, plus the T4 review findings (Part 0). Sink
  (`crates/krummi/src/query/record.rs`): `StoreOptions::execution_sink: Option<ExecutionSink>`
  (`ExecutionSink::new(Fn(&ExecutionRecord) + Send + Sync)`), one per store, called on the thread that ends the execution:
  at the cursor's end (`Finished`), on failure (`Failed`, or `Cancelled` when the error is a cancellation), when the
  cursor is dropped before its end (`Dropped`, through `impl Drop for Cursor`), and after an explanation with execution.
  No record for calls that fail the CU14 checks (no sequence number taken), for a cursor dropped while its thread panics,
  or for the test-hook executions. A panicking sink is contained (`catch_unwind`): the record is lost, the result
  unchanged. `ExecutionRecord` members: `statement` (query or plan), `plan` (the path taken, through `plan_of`),
  `planned`, `origin` (`Execute`, `Explain`, `Bounded`, `Compare(Role)`), `transaction_id`, `sequence` (from 1), `args`,
  `outcome`, `started_at`, `duration_us`, `cpu_us`, `pages`, `rows`, `rows_examined`, `memory_bytes`, `spill_bytes`, and
  `nodes` (`node`, `est_rows`, `rows`, `completed`). No document kind (the PRD gives records none); new public
  `krummi_query::write_plan`. Without a sink: one `Option` check at the start and at the cursor's end or drop, no lock, no
  allocation. Decisions: `planned` is true only when the query's planner chose the path in this execution (false for
  plans, primary-key lookups and the row-count `count(*)`); estimates are computed when the execution ends with its
  values (`est_rows` `None` if that fails); `pages` and `cpu_us` are the thread's deltas from the call (`Cursor` is
  `!Send`); the sequence is taken when CU14 passes or when an explanation's execution starts. Part 0: every L13 finding
  fixed; the counter resurrection was a memory leak, not a visible bug (`Store::usage` lists only the live catalog and
  identities are never reused), fixed with tombstones of retired identities (8 bytes each until the store closes; RED
  observed: `a_deleted_table_stays_retired_for_a_reader_that_still_sees_it`, `..._removed_index_...`); measure pairing
  returns misuse instead of panicking; typed counter indices; `IntervalEstimate { start_cost }`; "checking the store"
  dropped from the guide (no public API checks the store). Tests: `crates/krummi-query/tests/records.rs` (AC-PE15
  without bounded and compare, which are T6; AC-PE8 dropped cursor; AC-PE19 four threads with a spilling sort), Part 0
  tests in `explain.rs` and `usage.rs`. Records tests were written after the code. Worker checks: fmt, clippy,
  `cargo test --workspace` (1645 passed), `cargo test -p krummi --features test-hooks` (905 passed); parent spot check:
  `records` 7 passed.
- L15 (RDD of T5): three slices, each reviewed alone. Records:
  - T5a 09acd62f (cb1e7b9d..), four lenses: approved, lineage review-957720f6c4663a65, acknowledged. Kept: resilience WARNING R4-001 (retired identities grow until the store closes, 8 bytes each: accepted, the cost of not resurrecting counters without a lock; noted in L14). Pending for T6: readability WARNING R2-001 (`Pending::rows` doc says no entry is written); SUGGESTIONS R2-002 / reliability R3-001 (`NODE_ESTIMATED` must stay a prefix of `NODE_EXECUTED`: assert it), R2-003 (`joined_state` name).
  - T5b 6007a334 (09acd62f..), four lenses: approved, lineage review-10453ff121f9e708, acknowledged. Pending for T6: reliability WARNING R3-panic-outside-catch-unwind (building the record in `Recorder::finish`, also from `Drop`, is outside `catch_unwind`); resilience WARNING R4-001 and reliability WARNING R3-estimates-on-drop (re-estimating at the end, also on drop or cancellation, runs without deadline or cancel and may wait for a sample: never block there); reliability WARNING R3-meter-only-scan-path (a recorded query's meter knows only the scan path: memory and spill of sorts and aggregates unproved); WARNING R3-explain-union-extra-wrappers (union and intersection inputs now get measured wrappers in explanations too: show the explain output unchanged); readability WARNING R2-duplicated-way-derivation (`Stages::run` and `explain_query` build the chosen `Way` twice); SUGGESTIONS R2-anonymous-bool-tuple (`TakenPath`), R2-redundant-sequence-filter, R2-split-plan-invariant. WARNING R3-no-tests-for-sink: tests in be375e60.
  - T5c be375e60 (6007a334..), lenses reliability, readability: approved, lineage review-96ee75f72555e22c, acknowledged. Pending for T6: readability WARNING R2-cancel-loop-can-hang / reliability WARNING R3-cancel-loop-can-hang (the cancel loop ignores `Ok(None)`); SUGGESTIONS R2-dead-cpu-us-statement, R2-duplicated-node-projection-closure, R2-doc-one-check-vs-two (the guide says one check, the design has two), R3-started-at-wall-clock, R3-planned-false-pk-lookup-unpinned (also the cursor dropped while panicking).
- L16 (T6, worker): bounded execution and comparison, plus the T5 review findings (Part 0). Bounded execution
  (`crates/krummi-query/src/bounded.rs`, `values.rs` for the PE17 forms): `execute_bounded`, `MAX_BOUNDED_ROWS`; the
  maximum is checked after preparing the document and before executing, so an invalid one leaves no record
  (`invalid_options`, expected "from 0 to 10000", found the number, no path). Comparison
  (`crates/krummi-query/src/comparison.rs`): `compare`, the PE23 hook `with_altered_reference`; the R plan is built from
  the query (every column pinned, sorted by name bytes, no indexes; a `project` appends the sort keys it does not
  project), R's error paths map from its operator pointer to the query's node path under `/reference/statement`;
  equality keys tag each value (a column null differs from a stored JSON `null`), values compare by written form except
  `min`/`max` text, compared folded; R rows are grouped by consecutive equal sort keys, folded by collation; the memory
  budget counts the kept row, key, group and written bytes; `candidate`/`reference` pages count from the execution's
  opening (reset after a query's planning), `duration_us` from the call to the end of reading; errors without a path take
  the bare `/candidate` or `/reference` prefix. Schemas `result/1` and `comparison/1` (`schema.rs`). Part 0 decisions:
  estimating at the end of a recorded execution never samples statistics (a thread-local guard; `est_rows` `None`
  instead; RED observed: `ac_pe21_a_record_never_samples_statistics_when_its_execution_ends`); the whole record build
  runs inside `catch_unwind`, also from `Drop`; R3-meter-only-scan-path verified correct and pinned
  (`ac_pe21_a_spilling_sort_records_the_memory_and_spill_of_its_explanation`); R3-explain-union-extra-wrappers dismissed
  (key-set plans explain through the tree template; `a_union_explains_one_entry_per_operator_...`); the readability and
  test findings fixed. Tests: `tests/bounded.rs` (AC-PE12), `tests/comparison.rs` (AC-PE13), AC-PE17 for both schemas,
  PE22, the bounded and compare parts of AC-PE15/AC-PE19 in `tests/records.rs`. RED not observed for Part 1 (code
  first). Worker checks: fmt, clippy, `cargo test --workspace` and `--features test-hooks` pass, `--doc` 12 passed;
  parent spot check: `bounded` 6, `comparison` 10, `records` 11 passed.
  Defect found by the worker, not fixed: `krummi_query::execute` (and so `compare`) reports an execution document's
  binding errors at `/statement/statement/root/...`: the reader already prefixes the places with `/statement` and
  `prepare_execution` passes `/statement` again. It is on `main` too (17.1: `reader.query(s, "/statement")` and
  `Statement::prepare(.., "/statement", ..)` in `crates/krummi-query/src/lib.rs`). Decision: a bug fix with no product
  change, done in T7 Part 0 with a test on `execute` and `compare` paths (keeping the record's prefix handling of plans).
- L17 (RDD of T6): four slices, each reviewed alone; after the bounded slice's correction the later commits were
  replayed onto it (same final tree as before: `git diff b6c1623e ce84b50b` empty), so the T6 range is
  a0dd6a2a, 340669b2, 25ea983b, 3d4959d3, ce84b50b. Records:
  - T6a a0dd6a2a (7fbf500f..), lenses resilience, reliability, readability: approved, lineage review-eae27ec214e8870c, acknowledged. Pending for T7: reliability WARNING R3-001 / readability SUGGESTION R2-sequence-implicit-invariant (an explanation takes a sequence only through `call.record`: restore an explicit guard or assert); WARNING R3-002 (`Stages::run` resets `pages_from` after planning: check against the PRD which pages a query's execution and its record report, and pin it); SUGGESTIONS R2-sampling-refusal-misuse-kind, R3-003 (a concurrent in-flight sample), R3-004 (`cpu_us` no longer covered).
  - T6b 340669b2 + correction 25ea983b (a0dd6a2a..), lenses risk, reliability, readability: correction_required, then approved after targeted validation (the first validation attempt failed in the reviewer transport and was relaunched on the same reoffered slot); lineage review-3439563610ee5bd1, acknowledged. Blocking: reliability CRITICAL R3-missing-comparison-module (the slice declared `mod comparison` whose file is in the next slice): fixed in 25ea983b by moving the declaration and re-export into the comparison commit. Pending for T7: reliability WARNING R3-pe21-record-untested (covered by `ac_pe15_bounded_executions_...` in ce84b50b: verify); readability findings on `vector_text` (the bit arm indexes, the others truncate) and the test column names `i8`/`u8`; SUGGESTION R3-comparison-schema-untested (covered in ce84b50b).
  - T6c 3d4959d3 (25ea983b..), four lenses: approved, lineage review-d4ab124cf84da7fe, acknowledged. Pending for T7: resilience WARNING R4-plan-reference-panic (`reference_is_query` parses with default limits and returns Ok on failure; `compare` can then panic for a plan reference: must fail with an error); WARNING R4-difference-uncounted-memory (the walk's `groups`, `untaken` and `total` are not charged to the memory budget); readability WARNING R2-budget-error-details-swapped (compare the limit-exceeded `expected`/`found` with the 17.1 form); SUGGESTIONS R2-placeholder-misnamed, R2-sort-group-literal-folded, R3-reference-error-path-unmapped (sub-paths of synthesized scan nodes). Kept: risk SUGGESTION R1-001 and readability WARNING R2-test-hook-in-production-path (the PE23 hooks are `#[doc(hidden)]` without a feature gate, like `hold_statistics`, by the existing convention). WARNING R3-no-comparison-tests: tests in ce84b50b.
  - T6d ce84b50b (3d4959d3..), lenses reliability, readability: approved, lineage review-0312a666ba044b18, acknowledged. Pending for T7: reliability WARNING R3-001 (the cancelled-candidate test cancels before R runs: cancel during C); SUGGESTIONS R3-002 (tighten the binding error path once the `/statement/statement` defect is fixed), R3-003 (`unsupported_version` for `result/1` and `comparison/1` on every entry point), R2-misplaced-ranked-doc, R2-invalid-options-fragment, R2-bounded-read-ahead-wording.
- L18 (T7, worker): fuzz, schemas and guides, plus the T6 review findings and the `/statement/statement` defect
  (Part 0). AC-CS3 for plans: `fuzz.rs::ac_cs3_mutated_plans_never_panic_and_fail_with_their_classes`, 100,000 mutated
  plans with seed 17, reusing the query fuzzer (it now takes a word list; the plan seeds are the `PLANS` executions and
  the plan and args of each `QUERIES` explanation; the query fuzz keeps its random sequence); every error path must
  resolve in its document. AC-PE17: more refused forms for `plan/1` and `execution/1.1` (`agents.rs`); the schemas now
  give `refs` `maxItems: 1` and execution an `anyOf` (a query statement, or version 1.1 or later with a plan): risk item
  3 noted, but both forms were never valid by the PRD and `plan/1` is unpublished outside this branch. PE23 hooks, each
  used by a test: `records_built`, `remove_row_keeping_entries`, `with_altered_reference`, `set_usage_counter`,
  `hold_statistics`. S12: `queries.md` and `errors.md` checked against the code (the new codes, the error path rule
  `/statement`, `/candidate`, `/reference`); `transactions.md` unchanged. Part 0: the `/statement/statement` defect fixed
  (`read_execution` makes the statement's places relative to `/statement`; also fixes record node paths and reference
  error paths; RED observed: `tests/statement_paths.rs`, `every_place_of_an_execution_statement_is_its_own_pointer`);
  R4-plan-reference-panic not reproducible and now impossible (an error instead of an unwrap); the comparison walk is
  charged to the memory budget; R2-budget-error-details-swapped dismissed (same `expected`/`found` form as CU19, now
  pinned); reference sub-paths remapped; R3-002 pages kept and documented (the PRD leaves it to the implementation: a
  record counts its planning's pages, an explanation those of its execution; pinned by
  `pe21_a_record_counts_the_pages_of_its_planning_and_an_explanation_those_of_its_execution`); the sequence guard,
  `vector_text`, the test column names, `cpu_us`, cancellation during C, `unsupported_version` on every entry point and
  the doc nits fixed. Worker checks: fmt, clippy, `cargo test --workspace` (1,678 passed), `--features test-hooks` (905
  passed); parent spot check: `statement_paths` 4 and `comparison` 10 passed.
- L19 (RDD of T7): three slices, each reviewed alone. Records:
  - T7a 9817a47a (cea8cf5b..), lenses risk, reliability, readability: approved, lineage review-85e71ed539ed6cff, acknowledged. Pending for the closing cleanup: readability WARNING R2-dead-places-reexport (`pub(crate) use plan::places` without a consumer); WARNING R2-places-visitor-not-compiler-enforced and reliability SUGGESTIONS R3-001/R3-002 (a place the visitor misses keeps its prefix silently: assert in debug that every place was made relative); SUGGESTION R2-strip-prefix-no-boundary.
  - T7b 51da4f9a (9817a47a..), lenses resilience, reliability, readability: approved, lineage review-74a937d060821f8c, acknowledged. Kept: resilience WARNING R4-walk-budget-boundary and reliability WARNING R3-001 (charging the walk before it runs makes a comparison near its memory budget fail where it fitted before: the budget now counts memory the walk really holds, an upper bound; the comparison is new in this branch). Pending for the closing cleanup: SUGGESTIONS R2-plan-version-literal / R3-002 (the unreachable fallback names a made-up version), R2-walk-doc-window.
  - T7c 2953b923..ecbdb968 (51da4f9a..), lenses reliability, readability, risk: approved, lineage review-89caeeb11030cac1, acknowledged. Pending for the closing cleanup: SUGGESTIONS R2-repeated-op-implicit-first-word, R2-local-shadows-at-helper, R2-fixture-index-magic-numbers.
- L20 (T8, parent, inline): preparing AC-PE16 found that the plan explained *without values* of W34 read the whole
  table (1,493 rows examined against 50 for its query): without values an interval is an upper bound (PE12), so the
  primary-key range cost one seek more than the full scan and lost the tie. Fixed in 7911aca9: in `blind_choice` a
  candidate's rank leaves out one seek (`LOOKUP`) and wins a tie with the full scan (RED observed:
  `pe9_without_values_an_interval_of_the_primary_key_wins_the_tie_with_the_full_scan`). W35's plan without values
  stays the full scan with a sort (the limit is a parameter, the non-covering `ix_ts` costs more at the upper bound): a
  legitimate choice by PE12. Decision: AC-PE16 measures the plan explained *with values* like those of each load (the
  smallest `ulid`, the first `ts`, a count of 100), which takes the same path as its query (PE4, PE9), so the
  measurement compares the plan executor with the query executor. Bench hook `KRUMMI_BENCH_STATEMENT=plan`
  (1146bea3, `prepare_as`; test
  `the_explained_plans_of_the_query_loads_give_the_checksums_of_their_queries`: same checksums and rows examined).
  Checks: fmt, clippy, `cargo test --workspace` 1681 passed. Linux: base binary of `main` 6385e995
  (`work/runner/20261206T144153.287Z-6385e995effc-run`); the A/B of the branch 1146bea3 runs `ab_loads.py` with 20
  rounds of W23–W35 against `main` and 20 rounds of W33–W35 query against explained plan. RDD: 7911aca9..1146bea3
  (c7df2495..), lenses reliability, readability: approved, lineage review-2d709facf511514a, acknowledged; the WARNINGs
  R2-blind-choice-rank-bias and R3-001 (the comment explained only the tie, not the one-seek discount) fixed in
  352c5da8. Closing cleanup 352c5da8 (the L19 and T8 notes: a debug assertion and a segment boundary when making places
  relative, the walk doc, the blind choice comment, the fuzz names, the bench doc; R2-dead-places-reexport dismissed:
  the re-export is `#[cfg(test)]` and used by `comparison.rs` tests; R2-plan-version-literal kept: unreachable, commented),
  lenses reliability, readability: approved, lineage review-d9c2dc79e896118a, acknowledged; its notes kept
  (R2-dup-boundary-predicate, R2-plans-index-comment, R3-1: the stricter rebase is what the reader guarantees).
- L21 (Codex cross review, T9): range `6385e995..e27adee1`. Round 1 `docs/reviews/queries-plans-explain/2026-12-06-code.md`:
  findings R1–R6 (sorted-row reservations outliving their branch; comparison copying before admission; explained
  execution failing with `in_list` 0; explained errors at `/plan` paths; a fulfilled inner limit reported incomplete;
  no record for a cursor dropped while unwinding), all fixed test-first by a delegated writer (de54d082, 36f37ca3,
  7aae7f00, 59db8ded; RDD approved, lineage review-39db9be8e2818266). Round 2 `...-code-02.md`: R3, R4, R6 verified;
  R1 (top-k final cut), R2 (covering-index `ci` text copied to measure it) and R5 (unstarted zero quotas completed)
  still open, fixed in 976c43b9 and 43714a59 (RDD approved, lineage review-cfa8612f10b97fd9). Round 3 `...-code-03.md`:
  approved, no finding open. Product question Q1 (`in_list` 0 and replaying the plan of an explained full scan):
  decided by the agent (the user asked for no questions) to keep PE6/PE8 literal, documented in the guide (ab05443e),
  listed for the user in the closing report. Resolutions: `docs/reviews/queries-plans-explain/2026-12-06-code-resolutions.md`.
  Since the measured commit 1146bea3 only the query module changed (`git diff --stat 1146bea3 HEAD -- crates/`), so
  W23–W32 stand and W33–W35 and the plan comparison are measured again on the final code.
- L22 (T8, AC-PE16): Linux A/B on 1146bea3, 20 rounds (`work/runner/20261206T145252.295Z-1146bea34908-run`): W23–W32
  0.963–0.997 of `main`, W34 0.967, W35 0.986, but **W33 0.904** and its explained plan 0.942 of its query. A read-only
  explorer found the per-execution costs on the point-lookup path: an `Rc` allocated per execution in `Control`, the
  cursor (520 bytes) moved through tuples (two more moves on the plan route), and a lazily initialised thread local in
  the usage shards. Fixed by a delegated writer (context backstop) in 8a4c7366 with no behavior change: the memory count
  is shared only when an operator holds memory, the cursor is returned alone with the opening details in an out
  parameter, the shard thread local is `const`; regression pin in `allocations.rs` (peak bytes 298 → 274, RED observed
  with the old `exec.rs`). The usage counters' two adds per lookup stay (PE18). RDD 8a4c7366 (d0f4de39..), lenses
  reliability, readability, resilience: approved, lineage review-d33340f2333b3a04; R3-002 (copy on share untested)
  fixed in 63e598d2; WARNINGs R2-peak-byte-literal / R3-001 (the pin is a measured byte count) kept as pending. Linux
  on 8a4c7366, 20 rounds (`work/runner/20261206T193113.260Z-8a4c7366e9e0-run`): W33 0.984, W34 0.987, W35 0.983 of
  `main`; explained plans against their queries 0.984, 0.986, 0.996. W23–W32 keep the 1146bea3 figures: since then
  their code changed only by the cheaper shard thread local and an `#[inline]`. The Windows A/B on d0f4de39 was stopped
  (the code was changing) before writing its report; the writer's Windows check on the fix gave W33 0.964 of `main` and
  the plan 0.980 of its query (10 rounds, orientative). Voron (K7) was not run again: Voron does not change, so each
  Krummi ÷ Voron ratio of W23–W35 moves by the branch ÷ `main` factor above (K13: a Voron threshold does not block).
  CU22 again on 63e598d2 (prepared statements, WAL, 1,000,000 rows, rows read per second, Krummi ÷ SQLite, `--completa`):
  Linux (`work/runner/20261206T214440.977Z-63e598d27ca6-run`, `sqlite.txt`) `consulta-lecturas` 2.83,
  `consulta-intervalos` 3.19, `consulta-intervalos-de-indice` 3.86, `intervalo-de-n-por-ts-descendente` 27.07; Windows
  with the bench power plan (`work/pe16w/sqlite.txt`) 5.70, 4.17, 10.28 and 64.73.
- L23 (T9, closing): Codex round 4 on `281c496c..ea93b6fe` (the per-execution cost fix): approved, no finding open, Q1
  still for the user (`docs/reviews/queries-plans-explain/2026-12-06-code-04.md`, recorded in the resolutions).
  Final checks at 1cea3107: fmt and clippy clean, `cargo test --workspace` 1,688 passed, 0 failed, 38 ignored;
  `cargo test -p krummi --features test-hooks` 906 passed. RDD of the last slice 63e598d2..1cea3107 (8a4c7366..),
  lenses reliability, readability: approved, lineage review-fefcd5c0b5b59f69; SUGGESTIONs R2-stale-own-assert /
  R3-own-count-pin (the unit test's last assertion pins the internal `own` value) kept as pending. Closing report:
  [queries-plans-explain-report.md](queries-plans-explain-report.md).
- L24 (2026-12-07, T10): the user, to Q1: «IN con 0 elementos de la lista debería hacer una de dos cosas: fallar con
  error de sixtaxis como hace SQL Server o considerar la condición como falsa. Yo prefiero la segunda.» Verified: an
  `in` with an empty list is already false (CU8 of 17.1, `semantics.rs:209`); Q1 was about the `in_list` budget at 0.
  The user, to the recommendation that a range without lists counts no points: «vaya nombre más malo in_list suena a
  condición IN. Pero vamoscon la recomendación». The rename of `in_list` is not part of this change (a public
  configuration key). PRD v1.1 (8e7f44a7): PE8 counts only the points of the ranges with lists; AC-PE6 adds that with
  `in_list` at 0 the plan of the explanation of a query without lists executes and gives the rows of the query. Codex
  follow-up of the amendment: approved (`docs/reviews/queries-plans-explain/2026-12-07-prd.md`). Execution reopened
  (ae4beab0). Estimate 1 to 2 h; the user confirmed («Sí, arranca»), start 2026-12-07 06:08:48 UTC.
- L25 (T10): RED observed in `pe8_an_explained_query_is_not_admitted_again_against_the_points_of_its_plan` (the plan of
  the explanation failed with "the execution used up its budget in_list of 0"); GREEN with the fix in `plan_exec.rs`.
  `ac_pe6_the_budgets_and_the_values_an_execution_admits` already had a mixed scan (a 2 x 3 range and an `is_null` range
  without lists): its budgets go from 7 and 9 to 6 and 8, so it still reaches the budget exactly and exceeds it by one.
  Checks at 8af207c4: fmt and clippy clean, `cargo test --workspace` 1,688 passed, 0 failed, 38 ignored; `cargo test -p
  krummi --features test-hooks` 906 passed. RDD of 1cea3107..8af207c4 (assess: medium, under_budget; reviewed as the
  last slice), lenses reliability, readability: approved, lineage review-0189f825603b243f. Findings: WARNING R2-001 /
  R3-report-q1-stale (the closing report still describes Q1 as pending under the old rule): fixed in the report update;
  WARNING R2-002 (Codex's `2026-12-07-prd.md` links the report under `odd/done/`, broken while the run is reopened):
  kept, the archive at the close makes it valid again and Codex reports are not edited; SUGGESTION R2-003 (the test
  comment does not say why the budgets dropped by one) and SUGGESTION R3-plan-statement-explain-inlist0-unpinned (no
  test of a plan statement explained with execution at `in_list` 0): fixed in the next commit.
- L26 (T10): Codex round 5 on `ea93b6fe..450119cb`: approved, Q1 "verified resolved", no finding open
  (`docs/reviews/queries-plans-explain/2026-12-07-code.md`, recorded in the resolutions). Its probe under `target/` was
  removed. The closing report is updated for T10.
- L27 (T10, final checks at 450119cb):
  - fmt and clippy clean; `cargo test -p krummi --features test-hooks` 906 passed.
  - The first `cargo test --workspace` failed one test in the `krummi` library,
    `tests::ac_v8_a_full_disk_or_no_memory_during_the_commit_of_values_off_their_leaf_applies_nothing` (tests.rs:411).
    It passed 5 of 5 times alone. Neither it nor its fault injection changed on this branch (`git diff 6385e995..HEAD`
    is empty for them, and the test comes from `main`), so it is a pre-existing intermittent failure under parallel load.
  - Rerun with `--no-fail-fast`: 1,688 passed, 0 failed, 38 ignored.
- L28 (T10): RDD of the last slice 8af207c4..9a94e576 (assess: medium, under_budget; reviewed as the last slice),
  lenses reliability, readability: approved, lineage review-93dee19b23a8f0e3. SUGGESTION R2-001 (the T10 row pointed to
  L24-L26) and SUGGESTION R2-002 (an extra blank line at the end of this file): fixed here. Closing report updated for
  T10.
- L29 (2026-12-07): the user: «Haz los dos pendientes» (the flaky test and the `in_list` rename of the closing
  report). Asked for the name: «max_lookup_points»; asked whether `in_list` is still accepted: «Cambio limpio». The
  Codex review of PRD v1.2 ([2026-12-07-prd-02.md](../../../docs/reviews/queries-plans-explain/2026-12-07-prd-02.md))
  approved the rename and raised R1 (an explanation can pass the JSON nesting ceiling). Asked for the rule: «Explicar
  falla» (PE27). Follow-up [2026-12-07-prd-03.md](../../../docs/reviews/queries-plans-explain/2026-12-07-prd-03.md):
  approved. PRD v1.2 in 69ab577d, reopen in fa01ad77. An explorer read the flaky test (no cargo run): no thread the
  store starts calls `Op::Temp`, `Op::Reserve` or `Op::Alloc` in that test, so the cause is not established; its
  proposal is to record in `faults.rs` which thread took the fault. Estimate 2 to 4 h; start 2026-12-07 11:19:36 UTC.
- L30 (T11): RED observed before the rename: the JSON Schema accepted `limits.in_list`
  (`ac_pe17_the_json_schemas_of_plans_and_executions_validate_the_reference_documents`), `found` said `in_list`
  (`ac_cs6_an_in_list_at_its_budget_runs_and_one_past_fails_at_its_expression`,
  `ac_pe6_the_budgets_and_the_values_an_execution_admits`), and a document with `limits.in_list` ran
  (`pe26_the_points_budget_is_max_lookup_points_and_in_list_is_an_unknown_member_of_limits`). GREEN after renaming the
  name, the Rust fields and constants, the schema and the guide; fmt and clippy clean, krummi-query 250 passed. An
  automatic rename also renamed the old name inside the new tests; restored by hand before the GREEN run. RDD assess
  9a94e576..e150ea1d: medium, under_budget (pending). Risk: none (item 3 does not apply: the rename was requested).
- L31 (T12): RED observed in `pe27_an_explanation_past_the_json_nesting_ceiling_fails_with_too_deep` (explaining the
  plan of 127 containers returned `Ok`). GREEN: core `Statement::explain_checked` runs a caller's check on the plan
  and the normalized query once they are known and before anything executes (`explain` passes none);
  `krummi_query::explain` checks with the reader of `rewrite` that the explanation's `plan` and `query` stay within
  the JSON nesting ceiling. The test also covers a query statement at the ceiling (alternating `and`/`or`, since a
  double `not` normalizes away and a query chain cannot nest `project`). Run default (no stop to ask): writing the
  test showed that `rewrite` and `explain_text` read with the default document budgets (`depth` 64), so the
  explanation of a plan of 126 containers, prepared with `depth` at 128, does not rewrite (`too_deep`, `found`
  `depth`). The PRD v1.2 promise "toda explicación que Krummi escribe se reescribe y se pasa a texto", written for R1,
  overpromised; PE9 already says that a plan Krummi writes may exceed the store's document budgets. PE27, AC-PE1, the
  root annotation and the translations now promise only the fixed ceiling, which no budget can raise; `rewrite` is
  unchanged. Listed in the closing report (pending: `rewrite` and `explain_text` cannot raise their document budgets).
  Checks: fmt and clippy clean; krummi and krummi-query 1,157 passed, 0 failed.
- L32 (T13): not reproduced. 30 runs of the krummi library tests (247 passed each) and 20 rounds of three copies of
  its test binary at once (60 runs), 0 failures. The stopped first load attempt ran two `cargo test` at once, which
  wait for each other's build lock, so it gave no load; replaced by running the binary directly. The explorer's
  reading stands: no thread the store starts calls `Op::Temp`, `Op::Reserve` or `Op::Alloc` in that test. So the next
  failure names its cause: the fault state records, for each injected fault that fires, its call number, its thread
  and its stack, resolved only when asked (`testing::fired`), and the test prints them with the label and the number
  of calls. Unit test: `an_adopted_fault_state_is_shared_between_threads` checks the record (thread `adopter`, the
  calling function, nothing for another operation, empty after `reset`). Risk: none (test-only code).
- L33 (closing): final checks at 3bb822fe: fmt and clippy clean; `cargo test --workspace` 1,690 passed, 0 failed, 38
  ignored; `cargo test -p krummi --features test-hooks` 906 passed. RDD of the last slice 9a94e576..3bb822fe (assess:
  medium, under_budget; the gate tiered it high on "code that starts other processes" in `faults.rs`, which only
  captures a stack), lenses risk, readability, reliability: approved, lineage review-1969f8fa5b88e0c2; consent granted
  by the project rule. Its first STATUS timed out under the load of the final checks (`operation_timeout`, mutation not
  started) and passed when retried after them. Findings, all advisory:
  - R2-stale-report-pending (WARNING): the closing report's pending items; fixed in the report update.
  - R2-duplicated-explain-skeleton (SUGGESTION): the check now names its coupling to the member order of
    `explain::document` and why only the ceiling can fail.
  - R2-misleading-doc-var-name (SUGGESTION): `past_budget` in `statement_paths.rs`.
  - R3-pe27-query-statement-unproved-no-execution (WARNING) and R3-pe27-recording-before-check-untested (WARNING): the
    PE27 test now checks, for the plan and the query statement, the error class, the path prefix (the plan comes first),
    unchanged usage counters and no record in the store's execution sink.
  - R3-backtrace-symbol-assert-fragile (WARNING): the assertion on a function name is gone.
  - R3-fired-backtrace-cost (SUGGESTION): kept. The stack is captured unresolved and resolved only when a test asks,
    and the record goes at `reset`.
- L34 (closing): Codex code review of the run, `849940df..1fc880f0`, in three rounds; the third approved
  ([2026-12-07-code-02.md](../../../docs/reviews/queries-plans-explain/2026-12-07-code-02.md), its resolutions, code-03
  and code-04). R1: the reopen had rewritten links inside delivered review reports. The first fix restored them to
  `849940df`, which the earlier archive had already rewritten. The second restored each report to the blob of its
  delivery commit (`7754235b`). R2: `explain`'s rustdoc and the guide now document the `too_deep` failure (`48cc57e2`).
  RDD of the slice after the last review, 3bb822fe..f86129f6 (assess: medium, under_budget; reviewed as the last
  slice), lenses reliability and readability: approved, lineage review-21cf3ee0eb650304. Four advisory SUGGESTIONs,
  kept as pending in the closing report:
  - R2/R3-ceiling-check-swallows-other-errors: a `debug_assert!` on the non-`TooDeep` arm;
  - R2-shadowed-records-name: `records` names two values in the PE27 test;
  - R3-fired-stack-unasserted: no assertion that a stack follows the header.
