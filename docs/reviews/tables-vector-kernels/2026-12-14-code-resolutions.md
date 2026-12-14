# Vector kernels (tables-vector-kernels) code review resolutions

Resolutions of [2026-12-14-code.md](2026-12-14-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-14

Artifact versions: reviewed range `c61a3109..24d52987`; fixes `f48083b3` (R1, R2, R3), `2c41371b` (the RDD
advisories of the R1–R3 fix: a copied row's stored bytes count in the sort's memory, and the union test proves its
key set spills) and `9e9876fe` (R4); the measurements of R4 and R5 at the head that holds every fix, recorded in L31
of [tables-vector-kernels.md](../../../odd/done/tables/tables-vector-kernels.md).

### R1 — blocker: Explicit-plan aggregates swallow detected norm damage

Disposition: fixed. Reproduced first: the new test
`nv6_an_aggregate_of_a_plan_fails_on_a_damaged_stored_norm` (`crates/krummi-query/tests/stored_norm.rs`) got
`[[F64(324.46675288425246)]]` from `aggregate(sum(cosine(v, param0))) → table_scan` over a row whose stored norm is 0,
where the same aggregate of a query failed with `Damaged`. The execution now hands its `Queries` to the cursor
(`Execution::queries`, `Cursor::queries`), and `Cursor::undamaged` checks their damage mark whatever the columns of
the result, so it no longer depends on `Columns::Extended`. The test passes for the plan and the query.

Status: claimed, unverified until a follow-up review.

### R2 — blocker: Covering index scans bypass the stored cosine norm

Disposition: fixed, for the covering index entry, the sort that spills and the union that keeps its rows in a key
set. Reproduced first: the new test `nv6_an_index_entry_and_a_spilled_sort_keep_the_stored_norm` counted 2,000 norms
computed again for `project(cosine(v, param0)) → index_scan(ix)` over `ix(cat) include v`. The fix:

- `IndexEntry::stored_bytes` gives the bytes an included column takes in the entry's value, a cosine vector's stored
  norm included, and `Columns::stored_bytes` gives a row's stored bytes for a table row, an index entry and a copied
  row, so `Extended::value` passes them to the distance for every kind of row.
- A copied row, `RawRow::Owned(values, StoredBytes)`, keeps the stored bytes of its cosine vectors (`kept_bytes`): the
  sort's spill writes them with the vector (spill tag 23, `spill.rs`) and reads them back, the key set of a union
  keeps them for the rows it holds, and so does the union's copy of an index entry.
- The preventive check of `Columns::damaged` reads the stored bytes the same way, so it covers every kind of row.

Each path is pinned by a public-interface test with the row-norm hook at 0 and the distances of a table scan, and
with `Damaged` on a row whose stored norm is 0: the index scan and the spilled sort in
`nv6_an_index_entry_and_a_spilled_sort_keep_the_stored_norm` (the sort spills: without a folder it fails with
`LimitExceeded` under the same limit), the union in `nv6_a_union_past_its_memory_keeps_the_stored_norm`. Mutations
that drop the kept bytes in the spill and in the key set each fail their test (2,000 and 2 norms computed again). The
union's copy of an index entry (`owned_row`) has no test: the union's paths are never covering
(`crates/krummi/src/query/plan.rs`, the `Access::Union` candidates are built by `keyed` without `covering`), so no
query reaches it with a cosine column today; it keeps the bytes so that it stays right if they become covering.

While writing the union test, a pre-existing defect showed up, from `f102db4e` and not from this run: a union past
its memory gave, as the value of an extraction, the input or arrival number its key set keeps at the positions past
the table's columns (`U64(1)` as the distance of rows 1998 and 1999 in the test). `KeyRows` now gives its rows without
those two values (`keyset.rs`). The same test pins it.

Status: claimed, unverified until a follow-up review.

### R3 — major: A null query vector spuriously triggers norm damage

Disposition: fixed. Reproduced first: the new test
`nv6_a_null_query_vector_computes_no_distance_and_checks_no_norm` failed with "temporary store is damaged" for the
plan with a null parameter 0 over the damaged row. `Columns::damaged` now checks a projected distance's stored norm
only when `Queries::computes` says its query vector is not null, and skips one a spilled row already computed. The
test passes for the query and the plan, every distance null.

Status: claimed, unverified until a follow-up review.

### R4 — major: The instruction A/B does not alternate each compared pair

Disposition: fixed. `instruction_ab.py` runs the caps in their order in the odd rounds and in the reverse order in
the even ones (`order(caps, r)`). Over 20 rounds with `sse2,avx2,avx512`, the old rotation ran sse2 before avx2 13
times, sse2 before avx512 7 and avx2 before avx512 14; the new order runs each 10 times. NV9 was measured again on
Linux with it, at the head that holds every fix (L31).

Status: claimed, unverified until a follow-up review.

### R5 — major: Required follow-up workload measurements are incomplete

Disposition: fixed by measuring. At the head that holds every fix, on Linux and on Windows, every load more than 3 %
away from the base in its one-round pass, in either direction, was repeated in 10 rounds, W34 on Windows and W36 and
W37 on Linux among them (L31).

Status: claimed, unverified until a follow-up review.

### Open product questions

Both stay for the user, after the loop: closing NV9 with an L2 ratio below 1.3, and the default cap when AVX-512 is
not faster than AVX2 in every load.

### Other notes of the report

`git diff --check` flagged the trailing empty fields of the phase log, which `phase_times.py` writes as its format,
and a blank line at the end of the feature document, now removed.

Review record: [2026-12-14-code.md](2026-12-14-code.md), wrapper status `findings`, threadId
`01a27555-ef7b-7872-98f7-446f96525e6d`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer role
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

## 2026-12-14 (measurements and checks before the follow-up)

Artifact versions: code at `2c41371b` (unchanged since); measurements at `ca63af09`, recorded in L31 of the feature
document.

### R5 — correction of the round's text

The text above says W34 was repeated on Windows. At `ca63af09` its one-round pass gave 1.014, within 3 %, so it was
not among the repeated loads. The loads more than 3 % away were repeated in 10 rounds: on Linux W10, W15, W18, W25,
W33, W36 and W37 (`work/runner/20261214T172943.609Z-ca63af092021-run/ab-far.md`), on Windows 19 loads
(`work/nvk-win/ab-far-r1.md`); on Windows W36 and W37 once more in 20 rounds (`work/nvk-win/ab-w36-w37-r1.md`). The
outcome and why W36's Windows figure is no regression are in L31.

### Checks before the follow-up

At `ca63af09` on Windows: `cargo fmt --all --check` ok; `cargo clippy --workspace --all-targets -- -D warnings` ok;
`cargo test --workspace --no-fail-fast`: 114 suites, 1,989 passed, 0 failed, 38 ignored (`work/r2-suite.log`).
The reproductions of R1–R3: `cargo test -p krummi-query --features krummi/test-hooks --test stored_norm`, 6 passed.
R4: the differential runs at `ca63af09` gave every cap `identical`, and NV9 was measured with the new order (L31).

## 2026-12-14 (verification)

Report: [2026-12-14-code-02.md](2026-12-14-code-02.md), wrapper status `approved`, verdict "Approved for the requested
follow-up scope. R1–R5 are verified resolved; product decisions remain open." Per ID: R1 "verified resolved", R2
"verified resolved", R3 "verified resolved", R4 "verified resolved", R5 "verified resolved". On W36 the report says
"The aggregate reports do not independently prove the resolution's causal explanation for W36 or establish an absence
of all performance regressions. This limitation does not reinstate R5's demonstrated missing-measurement defect."

Open product questions, quoted: "Decidir si cerrar NV9 con una mejora L2 de 1,24× frente al objetivo de 1,3×." and
"Decidir el tope predeterminado ante los resultados mixtos de AVX-512 frente a AVX2." Both go to the user after the
loop.

Excluded pre-existing observation of the report (a plan `project(cosine distance) -> sort(id descending) ->
nearest(k = 2000) -> table_scan` gives null distances when its sort spills): reproduced at the feature base
`c61a3109`, which the report did not run. A scratch test of that plan over 2,000 rows of a cosine column, in a copy of
`c61a3109` (`git archive`), gives `[I64(1999), F64(0.164...)]` as the first row in memory and `[I64(1999), Null]`
with a 64 KiB memory limit. The defect predates this change and lies outside its PRD: it is left for the user as a
separate fix, listed in the closing report.

Review record: [2026-12-14-code-02.md](2026-12-14-code-02.md), wrapper status `approved`, threadId
`01a276a1-8bfa-76b1-9ce3-bccfd76d5877`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer role
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

Correction to the verification above (RDD `review-4153846d52d80f2b`, R2-001): the two Spanish questions it quotes are
the wrapper's `openQuestions`, not text of the report. The report's "Open product questions" read: "Whether to close
NV9 with the corrected L2 SSE2/AVX2 speedup of **1.24**, below the required **1.3**." and "Whether to retain the
default AVX-512 cap given the mixed comparison with AVX2. The corrected A/B has AVX2/AVX-512 **0.99** for W38 and L2
threshold, versus **1.02** for W40 and **1.09** for W41."
