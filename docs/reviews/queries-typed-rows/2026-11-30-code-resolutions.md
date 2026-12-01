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

## 2026-11-30 (verification, round 3)

Review record: [2026-11-30-code-03.md](2026-11-30-code-03.md), follow-up of `ddc9cd5a..9920e616`, wrapper status
`findings` (R1 open), thread `01a22e3c-88f8-7bd2-af95-751dab4f484c`; telemetry: coordinator `gpt-6.1-sol` / `high`,
reviewer `krummi-review` `gpt-6.1-sol` / `high`. Verdict, quoted: "Changes requested: R1 remains open for call forms
outside the LT9 exception."

- R1: "**Status: partially resolved; still open for call forms outside the new exception.**" The annotation covers
  the explicit type and the reference to a reference; `row.get(&column)` with `column` a `Box` or an `Arc` of a
  prepared column, and `row.get(column)` with a `&mut`, still fail with E0277.

### R1 — major: existing prepared projection reads no longer compile (the remaining call forms)

- Disposition: fixed.
- Evidence (RED): the projection test with rows of older versions (`crates/krummi/tests/table_projections.rs`, the
  test that calls `reads_as_by_position` on six rows) now also reads a prepared column as `get(&by_ref)` with
  `by_ref = &column`, `get(&boxed)`, `get(&shared)` (an `Arc`) and `get(&mut owned)`; before the fix the test target
  failed to compile with four E0277 (`&&ProjectedColumn<i32>`, `&Box<…>`, `&Arc<…>`, `&mut ProjectedColumn<i32>`:
  `ColumnIndex<'_, ProjectedRow<'_, '_>, _>` is not satisfied).
- Fix (`357305fa`, note in `2c5e5d59`): a sealed `Prepared` trait, implemented for `ProjectedColumn<T>` and for every
  `D: Deref` whose target is `Prepared`, at any depth; `ColumnIndex` for `&C` and `&mut C` over it, both reading through
  one inline `ProjectedRow::prepared_read` (the other-projection panic unchanged). The earlier `&ProjectedColumn<T>`
  parameter took any deref coercion; the new impls take any chain of `Deref` pointers and a mutable reference. Only
  the two forms LT9's annotation names stay broken (`get::<T>(&column)` already was by LT1, and `&&column` now
  compiles again).
- Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` passed;
  `cargo test --workspace` at `357305fa`: 1539 passed, 0 failed, 38 ignored. RDD of `9920e616..357305fa` (risk,
  readability, reliability, item 3 escalated): approved, lineage `review-45d8a21cbfd6d3c5`; its suggestion
  (R2-dup-mut-impl, say why the `&mut` impl exists) applied in `2c5e5d59`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-01 (verification, round 4, and fixes)

Review record: [2026-11-30-code-04.md](2026-11-30-code-04.md), follow-up of `9920e616..276535c2`, wrapper status
`findings` (R1, R3 open), thread `01a22e4f-3c25-75c0-a842-7c142e3ff8b5`; telemetry: coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. Verdict, quoted: "Changes requested: R1 remains partially
unresolved; R3 introduces a required Clippy check failure."

Artifact versions: `0afb302c` (R3), `1f180640` (R1 annotation).

### R1 — major: reusing a mutable reference to a prepared column no longer compiles

- Disposition: fixed (requirement annotated by the user's decision; no code change).
- Evidence: the finding is correct: `get` takes its index by value, so a `&mut ProjectedColumn<T>` binding moves into
  the first call (E0382 on the second), where the earlier concrete `&ProjectedColumn<T>` parameter reborrowed it. No
  generic signature reborrows its argument. The user, asked whether to extend LT9's exception or give the position read
  another name, chose «Ampliar la excepción (Recomendado)». LT9 carries a second dated annotation: the reference to a
  reference compiles again, also through other pointers; reusing the same mutable reference without reborrowing it
  (`row.get(&*columna)` is the way to write it) no longer compiles; the two forms of the exception are the written type
  and that one. *Fuera de alcance* ("salvo las dos formas de escribir la llamada que anota LT9") stays accurate.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — minor: the added compatibility test fails the required Clippy gate

- Disposition: fixed.
- Evidence: reproduced: `cargo clippy --workspace --all-targets -- -D warnings` failed with
  `needless_borrows_for_generic_args` at `table_projections.rs:483`. The earlier resolution recorded Clippy as passed
  because its exit status was masked by a pipe to `tail`; that claim was wrong.
- Fix (`0afb302c`): the read through a reference to a reference is a `let` with a local
  `#[allow(clippy::needless_borrows_for_generic_args, reason = "the reference to a reference is the call form
  checked")]`, so the test keeps the call form. `cargo clippy --workspace --all-targets -- -D warnings`: exit 0 (status
  of clippy itself); `cargo test -p krummi --test table_projections`: 12 passed.
- Status: claimed fixed, unverified until a follow-up review.

### Performance of the R1 fix (`357305fa`)

Kubuntu, base `755f4385` (`work/runner/20261130T205906.929Z-357305fa8903-run`): cycles, 3 rounds, W34 direct (W27
side) 13,602 to 14,801 → 13,622 to 13,678, query 36,409 to 37,661 → 28,165 to 28,610 Mcycles; N11 five rounds: W26
1.011, W27 1.023, W31 0.998, W32 1.053.

## 2026-12-01 (verification, round 5)

Review record: [2026-12-01-code.md](2026-12-01-code.md), follow-up of `276535c2..04a44ed8`, wrapper status `approved`,
thread `01a2301d-6da6-73c0-9799-0845733654e8`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review` `gpt-6.1-sol` / `high`. Verdict, quoted: "Approved: R1 and R3 are verified resolved; no findings
remain open in the requested scope."
