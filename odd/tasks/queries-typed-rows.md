# Typed reads of query and projection rows

Objective: implement [queries-typed-rows.prd.md](../../docs/prd/krummi/queries/queries-typed-rows.prd.md) (LT1–LT10,
AC-LT1–AC-LT8). Branch `feat/queries-single-table`, base `755f4385`. Delivery `ask-on-risk`. Runner:
`cargo test --workspace`; measurements on Kubuntu and Windows (N11). Estimate 5–8 h; start 2026-11-30 12:23:54 (`date`).

## Specs

The PRD is the specification and is authoritative in Spanish; each S# is the PRD rule it names, verbatim there.

- **S1** — LT1, LT2, LT3, LT6, LT9 on the projection surface: a row bound to a projection reads a column by position
  with `T` or `Option<T>` (PRD *Salida*: "let id = row.get::<Ulid>(0)?;", "let name = row.get::<Option<Text>>(1)?;");
  prepared columns unchanged. AC-LT1 (projection part), AC-LT3 (copied row), AC-LT4 (projection part).
- **S2** — LT4: misuse errors in the order (1) out of range, (2) another type, (3) null with `T`, with D8 data
  (user: «Datos aparte, como D8»); no effect on row, cursor or transaction. AC-LT4.
- **S3** — LT1, LT2, LT3, LT6, LT8 on the query surface: every row kind (table, index entry, sort in memory or spilled,
  aggregates) by position. AC-LT1, AC-LT2, AC-LT3, AC-LT7.
- **S4** — LT5: prepared columns of a statement ("let total = statement.column::<Decimal>(2)?;", "let value =
  row.get(&total);"), misuse when obtained wrong, `Option` reads, same result (names, types with parameters,
  collation, order; nullability excluded) or panic; the statement describes its result (CU9 annotation). AC-LT5.
- **S5** — LT7: malformed text read as text panics, as bytes returns as is, also through a query. AC-LT6.
- **S6** — LT10: W33–W35 read with prepared columns of their statement, obtained outside the measured time; same
  checksum; N11 on Windows and Linux, no regression in W1–W32; ratios before and after. AC-LT8.
- **S7** — RDD on each work-unit commit; Codex cross review of the range; closing report.

Out of scope: the PRD's *Fuera de alcance*.

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S1, S2 | inline | done | `76d764e9` (L4) |
| T2 | S3, S2 | inline | done | `05ab5a0d` (L5) |
| T3 | S4 | inline | done | `e843a65c` (L6) |
| T4 | S5 | inline | done | `257816d5` (L7) |
| T5 | S6 | inline | in progress | `cf42d9c2` (L8) |
| T6 | S7 | inline | pending | |

Route: inline; the tasks share the read trait and the error, so no Writer trigger holds.

## Log

- **L1 (2026-11-30, user).** «Implementalo con ODD, todas las preguntas al principio, después de la estimación de
  tiempo no preguntes, toma la decisión recomendada.» No open product question after exploration; estimate «Entre 5 y
  8 horas»; «Sí, arrancá» at 12:23:54.
- **L2 (exploration map).** `ReadAs` (projection.rs:677) gives `T::Output<'t>` for every column type, `ReadAs::value`
  maps a non-null `Value`; query rows are `RawRow::{Table, Entry, Owned, Aggregate}` (exec.rs:212); `Row`/`Batch`
  carry no result description; `Statement` keeps `Mutex<Arc<Compiled>>` whose `bound.result` is rebuilt on each
  re-bind; `ResultColumn` derives `PartialEq` with `nullable`; `Error::Misuse` holds a `&'static str`, `Error` is
  `#[non_exhaustive]` and capped at 120 bytes; malformed-row helpers exist only inside krummi
  (`table/malformed_tests.rs`).
- **L3 (default: one `get` for both forms).** A scratch check (rustc, scratchpad `infer/m4.rs`) compiles one method
  `get<W: Wanted>(&self, index: impl Index<W>) -> W::Output` that takes `get::<i64>(0)`, `get::<Option<Text>>(1)` and
  `get(&column)`: `W` is `T`, `Option<T>` or the prepared column's marker, so the existing `ProjectedRow::get(&column)`
  keeps compiling (no caller uses a turbofish on it). Default taken (PRD *Dejado*: names): the method is `get` on both
  surfaces, as the user's API.
- **L4 (T1, `76d764e9`).** `Error::ColumnRead(Box<ColumnRead>)` (class misuse; `OutOfRange{position, columns}`,
  `OtherType{column, requested, found}`, `Null{column, requested}`), re-exported by krummi. In `table::projection`:
  `Typed` (what a read asks for), `Positional` (`T`, `Option<T>`), `ByColumn<T>` (a prepared column's marker) and
  `ColumnIndex`; `ProjectedRow::get<W: Typed>(&self, index: impl ColumnIndex<'t, Self, W>)` takes a position or a
  prepared column, the existing `get(&column)` unchanged for its callers; the typed read by plan index (`read`) is
  shared by both. Tests: `reads_as_by_position` (AC-PY1, AC-PY2) also reads by position as `T` and `Option<T>` and
  checks the same memory; AC-PY10 reads a copied row by position; new `ac_lt4_a_typed_read_by_position_fails_with_misuse`.
  Module docs and the doctest show the position read. RED: a compile error before the API (API-adding change).
- **L5 (T2, `05ab5a0d`).** `Batch`/`Row` carry the result's columns; `Row::get` reads by position through
  `Columns::read`, which binds a table row to the statement's `RowColumns` (`RowColumns::bind`, restored) and maps the
  other row kinds from their `Value` (`from_value`); `&'c RawRow<'t>` is shortened to `&'c RawRow<'c>` (covariance) so
  that values live as the batch. krummi-query re-exports the read types, `Ulid`, `Uuid`, `Decimal`, `ColumnRead`. New
  `crates/krummi-query/tests/typed_rows.rs` (AC-LT1 with every type admitting nulls or not, `ci`/`ci_ai`, both `uuid`
  orders, three decimals, rows of an older schema version, batches of 1/3/default and a write that changed a row;
  AC-LT2 covering index with key and included columns over every alternative, sort in memory, spilled sort of 6,000
  rows, aggregates over rows and none; AC-LT4; AC-LT7) and `ui/a_typed_value_outlives_its_batch.rs` (E0499). Guides:
  `docs/guides/queries.md` (cursor section, doctest) and `docs/guides/rows.md` (projections).
- **L6 (T3, `e843a65c`).** `Statement::column::<T>(at) -> Result<PreparedColumn<T>>` (misuse for a position past the
  result or another type); `PreparedColumn` keeps the result `Arc` it was obtained for; reading checks the result by
  pointer, else by names, types and collations (nullability aside), and panics otherwise. `Statement::columns` doc:
  the result of the last binding. Test `ac_lt5_a_prepared_column_of_a_statement_reads_its_rows` (no `project`,
  `project` with `bind` from `validate`, aggregates; two executions, prepared again in a write; another result and a
  table that gained a column panic; obtained again reads). Guide section with a doctest.
- **L7 (T4, `257816d5`).** AC-PY9's check also reads by position (text panics as `T` and `Option<T>`, bytes as they
  are); new internal `ac_lt6_a_query_reads_a_text_that_is_not_utf8_as_its_bytes` through a `Statement` built from the
  query model, by position and with prepared columns.
- **L8 (T5, `cf42d9c2`).** `QueryStatement { statement, id, n, x, ts, flag, name }`: the six columns prepared with the
  statement outside the measured time; `query_checksum` reads with them, and the first-row check of W34/W35 with the
  `id` and `ts` columns. `sqlite_compare` adapted. `the_query_loads_give_the_checksums_of_their_references` passes.
  Risk: item 3 (`ProjectedRow::get` changes its public signature, source compatible for every caller in the repo).
- **L9 (checks and verifier).** Workspace suite at `cf42d9c2`: 1535 passed, 0 failed, 38 ignored. Independent
  verifier (Risk: item 3, read-only, no cargo while Windows measured): S1–S5 met, S6 met in code and unmeasured; no
  blocker. Minor: `get` no longer takes `&&ProjectedColumn` by deref (no such caller in the repo; closing report);
  `ID_AT`/`TS_AT` vestigial in the bench (removed). Unpinned cases added as tests in `095554a9`: keys of `ulid`, `uuid`
  SQL Server, `decimal`, `date`, `ci` text; every `check` also reads with a prepared column of its statement (index
  entries, sorts in memory and spilled, aggregates); `string` as `Bytes`, `bytes` as `TextBytes`, an aggregate as
  another type and null over no rows, named by its `as`; `PreparedColumn` is `Send + Sync`, outlives its store, serves
  a result that differs only in nullability and panics with another `decimal` scale or collation.
- **L10 (measurement and regression).** Kubuntu, base `755f4385` against `cf42d9c2`
  (`work/runner/20261130T124646.803Z-cf42d9c2e3f4-run`): cycles, 3 rounds, `--repeticiones 6`: W34 query 36,844 to
  37,448 → 32,074 to 32,360 Mcycles (−13 %); W33 31,256 to 32,271 → 30,583 to 31,101; W35 200,718 to 203,064 →
  194,485 to 195,194; but the direct W27 side 13,617 to 14,094 → 14,923 to 15,161 (+9 %). N11 one round of W1–W32
  (`ab-all.md`) and five of W23–W32 (`ab-w23-w32.md`): W27 0.914 (slower than the base's slowest round in 5 of 5),
  W26 0.972 (3 of 5), W32 0.985 (5 of 5), W31 0.986 (4 of 5). Cause: `ProjectedRow::get(&column)` now goes through
  `ColumnIndex` and the shared `ProjectedRow::read`, which with three callers was no longer inlined into W27's loop.
  Windows N11 at `cf42d9c2` stopped (it measured the regression). Fix `7bb13a04`: `get`, `read` and the prepared
  column's `ColumnIndex::read` `#[inline(always)]`. Re-measuring W34/W35 cycles and N11 of W26, W27, W31, W32.
