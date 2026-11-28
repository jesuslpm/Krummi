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
| T1 | S1: CU19 error classes and the `Query` error variant, class names; CU13 close with live objects | inline | pending | |
| T2 | S1: typed query model, binding, types, normalization (CU2, CU3, CU5, CU7–CU10, CU12, CU13) | inline | pending | |
| T3 | S1: `krummi-query` crate, dependency check (CS11, AC-CS9), D12 annotation; JSON reading and writing, codes and paths, value forms, rewrite (CU2–CU6, CU19, CU20), AC-CU1, AC-CU2, AC-CU9, AC-CS2, AC-CS7, AC-CS12 | inline | pending | |
| T4 | S1: executor and cursor without the planner (full scan, filter, sort in memory, top-k, limit, project, aggregates with exact sums), AC-CU4–AC-CU7, AC-CU11, AC-CS8, AC-CS10 | inline | pending | |
| T5 | S1: limits, cancellation, deadlines, rows examined, `in` budget, options at open, prepare and execute (CU14, CU16), AC-CU12, AC-CS6 | inline | pending | |
| T6 | S1: spill (CU17, CU18, P3, IX2), AC-CU8, AC-CU13 | inline | pending | |
| T7 | S1: planner, plan cache, re-planning (CU21, CS5), AC-CU15, AC-CU17, AC-CS1, AC-CS4, AC-CS5 | inline | pending | |
| T8 | S1: statements across transactions and stores, invalidation (CU13, CU14), AC-CU10, AC-CS11, AC-CS13 | inline | pending | |
| T9 | S1: fluent API, `store/1`, validate without executing, JSON Schemas (CU1, CU20), AC-CU3, AC-CU14, AC-CS14 | inline | pending | |
| T10 | S1: fuzzing as a property test (AC-CS3, CU23) | inline | pending | |
| T11 | S1, S2: W33–W35, the SQLite comparison, measurements on Windows and Linux (CU22), AC-CU16 | inline | pending | |
| T12 | S1: guides and reference docs, PRD annotation of D12 | inline | pending | |
| T13 | S3: RDD of the last slice, Codex review, closing report, archive | inline | pending | |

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
