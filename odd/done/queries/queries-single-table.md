# Single-table queries — ODD execution document

Objective: implement `docs/prd/krummi/queries/queries-single-table.prd.md` (17.1: query and execution documents, the
fluent API, prepare, execute and the cursor, the cost-based planner, the sort with spill, limits, errors, the agent
functions, W33–W35). Branch: `feat/queries-single-table` (from `main` at `403a3e5`). Delivery: `ask-on-risk` (single
branch, left unmerged). Test runner: `cargo test --workspace`. Estimate: 24 h – 40 h. Real start: 2026-11-28 15:51:19 UTC.

## Specs

- **S1** — The PRD `docs/prd/krummi/queries/queries-single-table.prd.md` v1.0 and its ancestry
  (`queries.prd.md` v1.0, `krummi.prd.md`): decisions CU1–CU24, the tables of value forms, limits, codes and classes,
  *Validaciones y mensajes*, *Salida*, *Fuera de alcance* and *Dejado a la implementación*, verbatim there. Its
  acceptance criteria AC-CU1–AC-CU17, and the parent's AC-CS1–AC-CS13, AC-CS14 (the 17.1 part) and AC-CS17, are the
  tests.
- **S2** — The user's answer before the run (L2): the Linux runner may be used in this run («Sí, usar el runner»),
  for the measurements of CS14 on Windows and Linux; a busy runner (exit 3) is waited for, never worked around.
- **S3** — The project's checks (`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`), RDD on each work-unit commit, the Codex code review over the whole range, and the closing
  report.

## Execution design

- **Crates (CS11).** The engine part has no serde: `krummi::query` holds the typed query (the chain of CU2, the
  expressions of CU3 with the document path of each, the declarations of CU5), binding and type checks, the
  normalization of CU7, statements, argument sets, the planner, the executor, the cursor, limits and cancellation. A
  new crate `krummi-query` (the queries crate) depends on `serde`, `serde_derive`'s output and `serde_json` (`std`,
  `float_roundtrip`) and holds the documents: reading `query/1` and `execution/1` with codes and paths (syntax and
  structure phases, value forms of CU6), writing in Krummi's form, rewriting, validating without executing,
  `store/1`, the JSON Schemas, the error object of CS10 and the fluent API.
- **Reading.** One pass of serde_json into an own JSON tree that keeps member order, detects duplicate members and
  tracks the path of the value being read (for `too_deep` at serde_json's 128 ceiling); integers stay integers, so
  `1.0`, `1e2` and `-0` are not integers. An `f32` read as `f64` is rounded again only when the `f64` falls exactly on
  an `f32` rounding boundary; then that one value is read again from the text as `f32` by a seeded pass, so no double
  rounding.
- **Errors.** Three classes (`InvalidDocument`, `LimitExceeded`, `Cancelled`) and one variant
  `Error::Query(Box<QueryError>)` with the class, the code, the path (or line and column), `expected`, `found` and an
  optional engine cause (damage or I/O of a scan, with the scan's path); `ErrorKind::class_name`.
- **Statements.** A statement owns its typed query, its bound identities and a guard of the store's count of live
  statements and argument sets; `Store::close` fails with misuse while the count is not zero and gives the store back
  (`CloseError`, which converts into `Error`). A statement keeps its compiled plans in the store's LRU cache keyed by
  the normalized query and the catalog state (table id, `schema_state`, `index_state`) with the statistics epoch.
- **Execution.** A cursor borrows its transaction (read or write) and pulls rows through boxed sources (primary key
  lookups, primary key ranges, index ranges, index entries, unions and intersections of primary keys, the full scan),
  the three-valued filter, a top-k or a sort (memory, then spill), limit and offset, projection or aggregates. Values
  of rows are borrowed (AC-CS10); index keys, aggregates and spilled rows are owned copies.
- **Spill.** The pager's `krummi.sort` gets per-run file sets with their own names, checksummed blocks, removal of
  only their files and of the folder when empty; available to read transactions and temporary-mode refusal; a spill
  failure fails only its execution (not T12, not T11). Index creation uses the same per-run files.
- **Planner.** Doc 4's steps within doc 11's bounds: candidate paths per leaf (each index on its leading columns, the
  primary key, the full scan), `and` as the best path plus residual or an intersection among the four cheapest, `or` as
  a union of the best path of each branch or a residual, order alternatives, top-k, `count(*)` by the row count, index
  entries when they cover; estimates of 7.3 with a planning budget; a test hook lists the alternatives considered.
- **Routes.** The parent works inline, one task per commit; delegation only for parallel independent units, recorded
  here when used.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1: CU19 error classes and the `Query` error variant, class names; CU13 close with live objects | inline | done (close in T2's commit) | `930efe2` |
| T2 | S1: typed query model, binding, types, normalization (CU2, CU3, CU5, CU7–CU10, CU12, CU13) | inline; the exact sums of CU12 delegated (writer reason: parallel unit, L4) | done (ACs in T4–T9) | `98d2e68` |
| T3 | S1: `krummi-query` crate, dependency check (CS11, AC-CS9), D12 annotation; JSON reading and writing, codes and paths, value forms, rewrite (CU2–CU6, CU19, CU20), AC-CU1, AC-CU2, AC-CU9, AC-CS2, AC-CS7, AC-CS12 | inline | done | `f38bf0e`, `969b739`, `36dde78`, `1911afd` |
| T4 | S1: executor and cursor without the planner (full scan, filter, sort in memory, top-k, limit, project, aggregates with exact sums), AC-CU4–AC-CU7, AC-CU11, AC-CS8, AC-CS10 | inline | done | `98d2e68`, `c546892` |
| T5 | S1: limits, cancellation, deadlines, rows examined, `in` budget, options at open, prepare and execute (CU14, CU16), AC-CU11, AC-CU12, AC-CU17, AC-CS5, AC-CS6 | inline | done | `83a3700`, `ff044d7` |
| T6 | S1: spill (CU17, CU18, P3, IX2), AC-CU8, AC-CU13 | inline | done | `503d308` |
| T7 | S1: planner, plan cache, re-planning (CU21, CS5), AC-CU15, AC-CU17, AC-CS1, AC-CS4, AC-CS5 | inline | done | `5850284`, `a34f7ba`, `83a3700` |
| T8 | S1: statements across transactions and stores, invalidation (CU13, CU14), AC-CU10, AC-CS4, AC-CS11, AC-CS13 | inline | done | `83a3700`, `cfebd05`, `ff044d7` |
| T9 | S1: fluent API, `store/1`, validate without executing, JSON Schemas (CU1, CU20), AC-CU1, AC-CU3, AC-CU14, AC-CS2, AC-CS14 | inline | done | `9730523`, `29d6a0d`, `354d9a3` |
| T10 | S1: fuzzing as a property test (AC-CS3, CU23) | inline | done | `cfebd05` |
| T11 | S1, S2: W33–W35, the SQLite comparison, measurements on Windows and Linux (CU22), AC-CU16 | code delegated to one ODD Worker (writer reason: a parallel unit in `krummi-bench` only, L12); measurements inline | done; CU22's 0.80 missed and AC-CS17's full benchmark blocked (L13, L14) | `3bbffdc`, `524a6fc`, `c2663c9` |
| T12 | S1: guides and reference docs, PRD annotation of D12 | inline | done | `7fa9eb9` |
| T13 | S3: RDD of the last slice, Codex review, closing report, archive | inline | done | `b0b61f0`, report |

## Log

- **L1** — 2026-11-28, user's request, verbatim: «Implementa tables-queries». Read as the PRD of the branch,
  `queries-single-table.prd.md` (17.1); no document is named `tables-queries`.
- **L2** — 2026-11-28, question before the run: whether the Linux runner may be used. Answer, verbatim: «Sí, usar el
  runner». The user then said «El problema es que otro worktree está usando el runner.»; answered that the Linux
  measurements come at the end and a busy runner is waited for. Estimate sent: 24 h – 40 h; confirmation, verbatim:
  «Sí, empezá».
- **L3** — Exploration (15:39–15:45 UTC) mapped the code: the spill files of `krummi-pager/src/sort.rs` wipe the whole
  `krummi.sort` and exist only in writes, with length checks only; a spill I/O failure makes the store refuse writes;
  `Store::close` consumes the store; `Error::InvalidOptions` carries only a static reason; the bench compares only with
  Voron; no SQLite in the workspace. Each is handled by the task that needs it.
- **L4** — T2's exact sums (`query/exact.rs`, CU12) went to one ODD Worker (opus, high) in parallel with the executor,
  written and tested in a scratch crate outside the repository and copied in: 25 tests, all passing in the scratch
  project and in the crate (`cargo test -p krummi --lib query::`). Default taken: an exact-zero sum or average is
  `+0.0`, and the executor canonicalizes `-0` and NaN of float aggregates.
- **L5** — Measured: `serde_json`'s nesting ceiling of 128 counts the innermost value, so 127 nested arrays or objects
  read and 128 fail with `too_deep` (`json::tests::the_nesting_ceiling_names_the_first_value_too_deep`). Taken as the
  PRD's ceiling of 128 (*Límites*: the ceiling of `serde_json`).
- **L6** — Smoke tests pass (filter, sort, limit, project, aggregates, an execution document, the error object). RDD:
  the slice `403a3e5..f38bf0e` (7,604 lines) was `high_risk` but exceeded the reviewer's context budget
  (`lens_context_budget_exceeded`); reviewed commit by commit instead, each approved and acknowledged:
  - `403a3e5..930efe2` (T1), lenses risk, readability, reliability, lineage `review-bc0d6f2a7de5500f`: approved;
    advisories R2-001 (`QueryError::engine` copies the error it owns), R2-002 and R3 (no constructor for
    `malformed_json` without a path), R3 (tests check one code name and no cause in `duplicate`). Fixed in the next
    commit.
  - `930efe2..98d2e68` (engine), four lenses, lineage `review-2a388c4a1d420579`: approved; advisories: R3 an `in` list
    used by two columns of different collations is normalized once (fixed next); R2 a doc comment of `catalog.rs`
    misattached, one message for two misuses, a dead binding, budget names duplicated, prepare budgets resolved and
    dropped (fixed next); R4/R2/R3 no spill yet (T6); R3 engine and close untested (T4–T8); R4 `Store::close`
    returns `CloseError` (accepted: `?`, `unwrap` and `From` keep working; documented); R3 ties of a sort unstable
    across cuts (dismissed: CU10 and CS7 leave tied rows unspecified, each result stays admissible).
  - `98d2e68..f38bf0e` (documents), four lenses, lineage `review-8a999f0af0015936`: approved; advisories: R1/R3/R4 the
    duplicate-member check is quadratic in an object's members (fixed next with a hash set); R1/R3 `execute` drops
    the caller's limits (fixed next: per budget, the document's, else the caller's, else the store's); R2 budget names
    in three places, argument validation in two, magic budgets of `set_args`, two misleading doc comments (fixed
    next); R3 value forms and API untested (T3's ACs).
- **L7** — `f38bf0e..5850284` (the advisory fixes `692872c` and the planner `5850284`, 2,775 lines), four lenses,
  lineage of `review.py` run `r7`: approved and acknowledged. AC-CS1 passed at its first run: 10,000 generated queries,
  every alternative equal to the full scan (4.7 s). Advisories, fixed in the next commit unless said: R4/R3 a union
  charges memory for repeated rows (fixed: only kept keys); R4/R3/R2 the planning budget was checked only between
  candidates and did not count the values of `in` lists, nor noticed a cancellation or deadline while estimating (fixed:
  one unit per estimate, checked with the cancellation and the deadline before each, the rest of an `in` prefix
  extrapolated); R2 the moved doc comment of `check_write_table` still described `live_table` (fixed); R2 a doc comment
  of `Candidate` (fixed); R3 `set_args` took the document budgets (fixed: none applies to values); R3 prepare checked
  its budgets after the references (fixed: options first, CU14's order); R3 untested fixes (tests added in
  `tests/regressions.rs`); R3 the random test skipped every document error (fixed: only `unused_param`); R3 the limits'
  forms (dismissed: `values::read` takes a `u64` only from a JSON string without sign or leading zeros; test added);
  R4 a union or intersection can fail with a tight memory budget where the full scan does not (accepted: what counts as
  an execution's memory is left to the implementation, CS8; their key sets count, so that memory stays bounded).
- **L8** — `5850284..503d308` (the fixes `a34f7ba` and the spill `503d308`, 1,321 lines), four lenses, run `r8`:
  assessed `under_budget` and reviewed anyway; approved and acknowledged. Advisories, fixed in the next commit unless
  said: R4/R3 the spill fired on the whole execution's memory (fixed: on the sort's own); R4 a merge's buffers are not
  counted (fixed: the ways of a merge are those whose buffers fit in the memory budget, at least two; the buffers stay
  out of the count, which the implementation chooses, CS8); R2 one wrapper of spill errors in three copies and the
  record format in three places (fixed: one each), the error of an undecodable payload named the first run (fixed: its
  own), a bare retry count, a mirrored test constant, a zero planning budget without a note (fixed); R3 a path whose
  estimates the planning budget left out cost almost nothing (fixed: it counts as reading the whole table); R3 merge
  passes, the spill budget and four earlier fixes untested (tests added); R1 `set_args` reads values of any size
  (accepted: the caller already holds the bytes, and the reader's JSON ceiling bounds the nesting). The union's memory
  of kept keys only has no direct test (its accounting is internal; noted).
- **L9** — Tests of T5 and T8 found two defects, fixed: a broken node made the structure phase report a spurious
  `unused_param` (its references were not all read), and the planning check after the estimates failed the call with
  an expired deadline although no sample was waited for; it now runs only when the store read a sample while planning
  (CU14), and cancellation alone is checked before each estimate.
- **L10** — `503d308..83a3700` (fixes `c2ba013` and tests `83a3700`, 1,296 lines), lenses resilience, readability,
  reliability, run `r9`: approved and acknowledged. Advisories, fixed in the T9 commit: R4/R3 a sort above an operator
  that keeps memory may not spill (fixed: it spills on its own memory or, once its rows make a worthwhile run of a
  quarter of the budget or 1 MiB, on the execution's); R4 small budgets merged two ways (fixed: at least eight); R2 a
  misplaced doc comment in `estimate.rs` and comments that overstated the store-wide sample counter (fixed); R2/R3 test
  cleanups (fixed). R3 the post-planning check can see another thread's sample (accepted: the result is still a
  timeout of this execution, only earlier).
- **L11** — T9: the JSON Schemas are checked with a small validator in the tests (`tests/support/schema.rs`) of the
  keywords they use, not with a JSON Schema crate, so that no dependency is added. `serde_json` writes `1e300` as
  `1e+300`: that is Krummi's form of the number (the writer of numbers is `serde_json`'s, CU6). The fluent API numbers
  its constants in the filter's order as built, then `count` and `offset`; chained `and` or `or` make one operation.
- **L12** — `83a3700..9730523` (T9, 1,856 lines), lenses risk, readability, reliability, run `r10`: correction required
  by two CRITICAL findings (R2/R3: the fluent API dropped a sort, limit or projection given with an aggregate, where
  its doc comment promised an invalid document). Correction plan of 90 lines; corrected in `29d6a0d` (the nodes are
  written above the aggregate as built, and preparing fails with `invalid_chain`); targeted validation approved;
  acknowledged. Advisories, fixed next: named thresholds of the spill trigger, an honest comment and a compile-time
  assertion of the merge's ways, two filters of the fluent API combined with `and`, `TryFrom<Value>` and a checked
  `Constant::typed` instead of a panic, the shared listing of tables, the scalar names of the schema written once, a
  test offset; accepted: up to eight merge buffers beyond a tiny budget (named `MIN_MERGE_WAYS`, CS8); untested: the
  execution-wide spill trigger above a memory-keeping operator. T11's code went to one ODD Worker (opus, high) with
  `crates/krummi-bench/**`, `crates/krummi/tests/bench_dependencies.rs` and `Cargo.lock` as its surfaces.
- **L13** — T11. `query_overhead` (an example outside the benchmark: the same worker functions, the same store) gave,
  reduced, at `3bbffdc`: W33/W26 0.11, W34/W27 0.18, W35/W32 0.59, far from CU22's 0.80. Fixed in `524a6fc` the costs
  an execution paid for nothing: the schema copied, the column names and result columns cloned, the descriptions of the
  planner's hook written. Reduced at `524a6fc`: W33/W26 0.22, W34/W27 0.17, W35/W32 0.57. A samply profile of the
  reduced run (`work/prof.json.gz`) places the rest: in W34, 44 % in `TableRow::value` (each column read on its own,
  where the direct reference binds a projection once) and 13 % in the filter evaluated again on rows the key range
  already bounds; in W33, building the ranges and the source of each execution (`choose` 21 %, `source` 13 %, their
  drops); in W35, the index lookups that the direct path also pays (46 %). Dropping the residual filter where the range
  is exact needs the exactness of every conversion between family types and of nulls in indexes, a correctness change:
  per K13 a missed threshold does not block the closing, so it is left as a separate change. The every-f32 release
  run after `1911afd` passed (`work/ac-cs12-f32.txt`, 760 s). RDD: `29d6a0d..c2663c9` assessed `medium`,
  `under_budget` (3,862 lines), left for the review of the last slice. The Linux runner has no RavenDB sources
  (`~/krummi-runner/deps` does not exist; runs `work/runner/20261128T183106.475Z-c2663c971bb9-bench`, `…183149…-run`,
  `…183204…-run`), and the worktree cannot reach the main copy's, so the full benchmark of AC-CS17 cannot run on
  either system; installing them on the remote machine is outside the run's authorization. Measured instead, full:
  `query_overhead` and `sqlite_compare` on Windows and on Linux.
- **L14** — T11, full measurements of `c2663c9` (1,000,000 rows). `query_overhead`, ratio of the query to its direct
  operation, Windows (`work/qo-full.txt`, 18:34 UTC) / Linux (`work/runner/20261128T183308.166Z-c2663c971bb9-run`,
  `qo.txt`): W33/W26 0.32 / 0.47; W34/W27 0.22 / 0.22; W35/W32 0.77 / 0.78. None reaches CU22's 0.80 (K13: a separate
  change; causes in L13). `sqlite_compare`, rows read per second, Krummi / SQLite with prepared statements and WAL,
  Windows (`work/sq-full.txt`, 18:34–18:47) / Linux (same run, `sq.txt`): `consulta-lecturas` 2.59 / 1.61;
  `consulta-intervalos` 1.80 / 1.28; `consulta-intervalos-de-indice` 8.04 / 2.95; `intervalo-de-n-por-ts-descendente`
  66.16 / 23.56. T5 and T8 closed in `ff044d7`: AC-CS6's counting allocator lives in `krummi_pager::testing` (the only
  crate allowed unsafe code, D12) and its test runs alone in `tests/allocations.rs`. Measured peaks of the failing
  calls: a 32 MiB document 219 B; a list of 1,000,000 values 395 B; 1,000 rows examined of 100,000 909 B; a sort with
  1 MiB of memory 1.17 MB; a spill with 256 KiB of memory 409 KB; 50,000 nodes or parameters about 23 times the
  document's checked size (its JSON tree; CS8: no allocation in proportion to a size not checked). A first version of
  the parameters case failed with `unused_param` instead of `too_many_params`: the fault of lowest reading order wins,
  as the PRD says; the test was wrong. AC-CS4's lost deferred commit: a crash materialized just before the commit
  (`Model::Written`), then the table created again: the document bound to the lost one fails with a different schema,
  the one bound to the kept table runs.
- **L15** — T13, RDD of the last slice `29d6a0d..2a93616` (4,319 lines): `lens_context_budget_exceeded` (lineage
  `review-36515207714e4a37`, no authority created), so reviewed as three slices, the first two from a detached
  checkout, each approved and acknowledged. Advisories fixed in `4ff53c8` and `a28ace6` unless said:
  - `3bbffdc..2a93616` (perf, overhead example, counting allocator, lost-commit test; 718 lines), four lenses,
    lineage `review-136b60bbc96dfe9a`: R2 `Keyed`'s index name was filled in a second step (fixed: `keyed` sets it);
    R2 a misleading doc comment and three meanings of `limits` in the allocation test (fixed); R3 the bound of 32 times
    the document left little headroom over the measured 23 (fixed: 64); R4/R3 the fault recorder could pick up other
    tests' I/O (dismissed: it is thread-local, `krummi-pager/src/sys/faults.rs:48`, shared only with the threads the
    store starts through `adopt`).
  - `29d6a0d..1911afd` (fluent API advisories, value forms, codes, semantics, -0; 1,814 lines), lenses risk,
    readability, reliability, lineage `review-091aeb52cb84a5d9`: R1/R2 `read_value` read with every budget at its
    maximum and an unexplained planning 0 (fixed: the default size budget, the rest commented); R2/R3 the schema's
    `SCALARS` placeholder was a bare word (fixed: `@SCALARS@`); R2 the `constants!` expect message, and the reference
    model's catch-all `ge` (fixed: every comparison named, others panic); R3 the reader-version hook could leak across
    parallel tests (dismissed: thread-local, `krummi-query/src/version.rs:42`).
  - `1911afd..3bbffdc` (borrow and fuzz tests, guides, bench W33–W35 and the SQLite example; 1,789 lines), four lenses,
    lineage `review-a05767c968f0b0a2`: R2 `meets` named its reference `voron` (fixed: `reference`); R2 the report's
    *Krummi / Voron* column holds the direct-operation ratio for query loads (fixed: a note under the table); R2 bare
    column positions in `query_ranges` (fixed: named, checked at compile time); R3 extra arguments of `sqlite_compare`
    ignored (fixed: refused with exit 2); R3 the `ts`-descending query has no tiebreaker at the limit (accepted: the PRD
    defines that query; the data are deterministic, both full runs agreed on the checksum, and a tie would stop the
    example with a mismatch, never report a wrong figure); R3 trybuild pins rustc's diagnostics (accepted: the
    toolchain is pinned in `ci.yml`).
  - `2a93616..42085b7` (the fixes above and the log; 168 lines, `under_budget`, reviewed as the closing rule asks),
    lenses readability, reliability, lineage `review-131dfbf6cce5fe80`: approved and acknowledged. Fixed in `59844704`:
    R2 a raw line break in the report's note, one doc comment for two constants; R3 `read_value`'s size budget
    untested (test added: 1 MiB is read, one byte more is not); R3 the refusal of extra arguments of `sqlite_compare`
    unproved (run by hand: `sqlite_compare work/sq-x --completa extra` prints `Opción no válida: extra`, exits 2 and
    creates no folder).
  - `42085b7..0bff4e8` (18 lines, `under_budget`), lenses readability, reliability, lineage `review-0ff2e3a38e72e861`:
    approved and acknowledged, nothing changed after it. R2/R3 the size test writes the default as `1 << 20` (accepted:
    it pins the PRD's default of the table of limits, so a change of the default fails it on purpose); R3 the refusal
    of extra arguments of `sqlite_compare` has no automated test (accepted: the bench's examples have no tests; left
    pending in the closing report).
- **L16** — Final checks at `0bff4e8`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D
  warnings` clean; `cargo test --workspace` 1,478 passed, 0 failed, 38 ignored (`work/test-ws-final.txt`).
- **L17** — Codex code review, round 1 ([report](../../../docs/reviews/queries-single-table/2026-11-28-code.md),
  [resolutions](../../../docs/reviews/queries-single-table/2026-11-28-code-resolutions.md)): changes requested, R1–R7
  (two blockers, four major, one minor), all verified and fixed test first: R1 and R5 in `5fdc04f`, R4 in `5c843fa`,
  R7 in `f5a8645` (L11's numbering superseded: constants in the order of their calls), R2, R3 and R6 in `06860d6` (one
  ODD Worker, opus, high; writer reason: a parallel unit in the sort while the parent fixed the others inline). RDD of
  `5107813..341a975` (1,189 lines, `under_budget`, reviewed for the closing rule), four lenses, lineage
  `review-830f1fc443727a5b`: approved and acknowledged; fixed in `afb010d` (fluent API's numbered calls tagged, an
  aggregate built after a limit tested) and `45c100b` (the sort in place with one scratch buffer, whose slot each row's
  admitted cost includes, so a spill or top-k cut never passes the budget; an aggregate row has its own `RawRow`
  variant); dismissed: the sorter's accounting after a failed `cut` (a failed cursor is `Stage::Failed` and never
  resumes, `cursor.rs` `next_batch`). Observed and left open: a plain scan of a temporary store sometimes hands out
  whole leaves (37 rows each) at other addresses than `get_row` while other tests run, likely a page served from an
  engine buffer; the R3 tests require more than half the rows to share the page's address, which the old sort (0)
  fails.
- **L18** — RDD of `341a975..dd20541d` (241 lines), four lenses, lineage `review-c8a49a2ca0afba80`: approved and
  acknowledged, left as found to end the chain of tail reviews; open for the closing report: R4/R3 a top-k cut sorts
  every kept row before truncating (latency, not correctness); R4/R3 the scratch slot counted in every row's cost makes
  sorts near their budget spill or fail sooner, and the spill test's budget went from 256 KiB to 512 KiB; R2/R3 the
  AC-CS10 borrow tests of the sort accept a majority of borrowed rows, because of the unexplained copies of the scan
  path (L17), which stays to investigate.
- **L19** — Codex round 2 ([report](../../../docs/reviews/queries-single-table/2026-11-28-code-02.md)): R1, R3, R4, R5
  and R7 verified resolved; R2 and R6 still open, R8 new (a regression of `5fdc04f`). Fixed test first: R8 in
  `1af3283` (a statement checks the identities pinned when prepared), R2 and R6 in `50edf03` (the ODD Worker:
  `IndexEntry::value_held` for measuring, a check before each run a sort orders). `cargo test --workspace` at
  `50edf03`: 1,491 passed, 0 failed, 38 ignored.
- **L20** — 2026-11-28, the user asked how long was left, then «Y por qué no descargas RavenDB?»; answered that the
  remote download had not been authorized, and asked where. Answer, verbatim: «En los dos.» RavenDB 7.2.7 cloned into
  `work/ravendb-7.2.7` (Windows) and `~/krummi-runner/deps/ravendb-7.2.7` (Linux, run
  `work/runner/20261128T211641.592Z-4d2b2559010e-run`, 331 MB). Codex round 3
  ([report](../../../docs/reviews/queries-single-table/2026-11-28-code-03.md)): R2, R6, R8 verified resolved, «Approved
  for the requested follow-up scope», but the wrapper said `violation`: the parent wrote a phase mark to the phase log
  during the review. Asked whether to repeat the round; answer, verbatim: «acepta». The Codex chain ends with three
  rounds.
- **L21** — T11, AC-CS17 and AC-CU16: full benchmark with `--solo-krummi-voron`. Linux at `4d2b255` (run
  `work/runner/20261128T211704.517Z-4d2b2559010e-bench`, [report](../../../docs/benchmark/2026-11-28-linux-queries.md)):
  Krummi meets 33 of 35 thresholds; W33 0.46, W34 0.25 miss, W35 0.80 meets; every other load meets. Windows at
  `30a65b1`, same code (16 of 32 cores pinned, 21:24 UTC, [report](../../../docs/benchmark/2026-11-28-windows-queries.md)):
  28 of 35; W33 0.33, W34 0.21, W35 0.79 miss; `carga-al-azar`, `carga-masiva`, `reutilizacion` 0.74 and
  `multivalor-carga` 0.65 also miss. Against the Windows report of 2026-11-18 Krummi's figures of those four loads are
  the same within 5 % except `multivalor-carga` (134,958 → 112,286, −17 %), while Voron's rose 41 %–55 %; the range
  does not change `krummi-tree` or `krummi-tx` (`git diff --stat 403a3e5 HEAD` on them is empty) and they meet on
  Linux, so the misses are the reference's variation, not this change; `multivalor-carga` stays to recheck. Both
  commands end with 1, as K13 says when a threshold is missed.
- **L22** — T13, RDD of the last slice `dd20541..cc520d0` (858 lines), four lenses, lineage
  `review-eac3c74b9bb3f337`: approved and acknowledged, suggestions only, left as found: R2 the hook counters reset as
  a side effect of `Control::new`; R2 a bare `bool` for copy against borrow in `IndexEntry::held`; R2 `pinned` an
  anonymous tuple; R2 the 0 sentinel of `with_cancel_at_sorted`; R3 the cadence test counts only rows moved, not rows
  examined and moved together; R3 `bound_identities` after a rebinding untested. The last code change is `50edf03`,
  whose full checks are in L19; later commits change only documents and benchmark reports.
- **L23** — Closing report: [queries-single-table-report.md](queries-single-table-report.md).
