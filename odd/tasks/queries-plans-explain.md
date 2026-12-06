# queries-plans-explain

Objective: implement the plans and explain PRD ([queries-plans-explain.prd.md](../../docs/prd/krummi/queries/queries-plans-explain.prd.md), v1.0, 17.2).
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
  (points against `in_list`, null `k`/`offset`/`count`, the `ranges` budget); `top_k`, `key_union` and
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

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S2 | delegated (writer, context backstop) | done | see L4 |
| T2 | S3 | delegated (writer, context backstop) | pending | |
| T3 | S4, S5 | delegated (writer, context backstop) | pending | |
| T4 | S8, S9 (transaction identity only) | delegated (writer, context backstop) | pending | |
| T5 | S9 | delegated (writer, context backstop) | pending | |
| T6 | S6, S7 | delegated (writer, context backstop) | pending | |
| T7 | S10, S12 | delegated (writer, context backstop) | pending | |
| T8 | S11 | inline (runner) | pending | |
| T9 | closing: RDD of the last slice, Codex review, report | inline | pending | |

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
