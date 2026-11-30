# Typed reads code review resolutions

Resolutions of [2026-11-30-code.md](2026-11-30-code.md). Append-only: each update is dated and keeps the earlier ones. A
claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-30

Review record: [2026-11-30-code.md](2026-11-30-code.md), wrapper status `findings` (R1, R2 open), thread
`01a22dc1-8c34-7933-9532-3617b825ff32`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`. Reviewed range `755f4385..fe2ff00d`.

Artifact versions after the fixes: `3d10cc01` (R2 fix and its test); the report itself committed unchanged in the next
commit.

### R1 — major: existing prepared projection reads no longer compile

- Disposition: pending (product decision).
- Evidence: the finding is correct. `ProjectedRow::get<W: Typed>(&self, index: impl ColumnIndex<'t, Self, W>) ->
  W::Output<'t>` takes its output from `W`, so `get::<i64>(&column)` fixes `W = i64`, whose output is the position read's
  `Result<i64>`, not the prepared read's `Option<i64>`; and `&&column` is no longer a deref coercion to a concrete
  parameter. One method named `get` cannot give `get::<T>(0) -> Result<T>` (the PRD's *Salida*: "let id =
  row.get::<Ulid>(0)?;", on projections too, user: «projection debería tener el mismo api») and keep `get::<T>(&column)
  -> Option<T>` (LT9: "siguen como hoy"): with the output taken from the index's type instead, the type of the index
  would have to be a second generic parameter, and a turbofish with one argument (`get::<i64>(0)`) no longer compiles
  (E0107). The deref forms (`&&column`, `&Box`, `&Arc`) could be restored with more `ColumnIndex` impls, but the
  turbofish form would stay broken, so the choice is the user's: accept the source break (and annotate LT9), or give
  the position read of projections another name and keep `get(&column)` exactly as before.
- Status: pending; asked after the loop.

### R2 — major: TextBytes decodes UTF-8 before reading included index text

- Disposition: fixed.
- Evidence (RED): new `table::index_tests::ac_lt6_a_covered_query_reads_an_included_text_that_is_not_utf8_as_its_bytes`
  (an index on `n` including `s`, the entry of the row `BAD` altered through its tree so its included text ends in
  `0xFF`, read through a query of `n` and `s` that the index covers) panicked at `row.get::<TextBytes>(1)`, through
  `query/exec.rs` `Columns::read` → `Columns::value` → `IndexEntry::value` → the included row's `read` →
  `row.rs` `read_stored` (backtrace at `3d10cc01`'s parent with the test added).
- Fix (`3d10cc01`): `Row::read_as<T: ReadAs>` reads a column from its stored bytes with `ReadAs::stored`, as a table
  row's prepared read does; `IndexEntry::read<T>` uses it for included columns and `from_value` of the decoded copy for
  key and primary key columns (IX8: those are decoded copies); `Columns::read` reads an entry through it. The test
  checks the text as `Text` by position and with a prepared column (panics), as `TextBytes` and `Option<TextBytes>` by
  position and with a prepared column (the bytes as they are); the AC-LT6 table-row test shares the same checks
  (`bad_text_query_reads`).
- Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` passed; both AC-LT6 tests
  pass; `cargo test --workspace` at `3d10cc01`: 1539 passed, 0 failed, 38 ignored. RDD of `fe2ff00d..3d10cc01` (lenses risk,
  reliability): approved, lineage `review-822b0fffdd599ab1`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-11-30 (verification)

Review record: [2026-11-30-code-02.md](2026-11-30-code-02.md), follow-up of `fe2ff00d..ddc9cd5a`, wrapper status
`findings` (R1 open), thread `01a22de8-df22-7f33-a813-7f4d7ad76595`; telemetry: coordinator `gpt-6.1-sol` / `high`,
reviewer `krummi-review` `gpt-6.1-sol` / `high`. Verdict, quoted: "Changes requested: R1 remains open; R2 is verified
resolved."

- R1: "**Status: still open.**" Open product question, quoted: "¿Se autoriza una excepción a LT9 para romper la
  compatibilidad de la API anterior de proyecciones?"; the report adds: "Preserving compatibility with a different
  positional method name is within the PRD's implementation naming discretion." Remains pending: asked to the user.
- R2: "**Status: verified resolved** by `3d10cc01185dfa68d9e737bdf9e85088ee9bd67c`".

## 2026-11-30 (after the user's decision)

Artifact versions: `df8c73ee` (annotation of LT9 and of *Fuera de alcance* in `queries-typed-rows.prd.md` and its
translation).

### R1 — major: existing prepared projection reads no longer compile

- Disposition: fixed (requirement annotated by the user's decision; no code change).
- Evidence: the user, asked whether to authorize an exception to LT9 or give the position read another name, chose
  «Excepción a LT9 (Recomendado)». LT9 now carries a dated annotation: `row.get(&columna)` keeps the same call, values
  and rules; `row.get::<T>(&columna)` and the call that passes a reference to the column's reference no longer compile,
  an exception to «siguen como hoy» only in those two ways of writing the call; *Fuera de alcance* refers to it. The
  English translation carries the same annotation.
- Status: claimed fixed, unverified until a follow-up review.
