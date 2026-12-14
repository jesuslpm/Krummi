# tables-vector-kernels

Objective: implement the PRD [tables-vector-kernels.prd.md](../../docs/prd/krummi/tables/tables-vector-kernels.prd.md)
(run-time instruction set for the distance kernels, stored cosine norm, cosine loads W40/W41). Branch
`feat/queries-vectors`, base `c61a3109`, delivery `ask-on-risk`, runner `cargo test --workspace`; Linux measurements on
Kubuntu through `scripts/runner/Invoke-Linux.ps1`. Estimate 10 to 16 h; start 2026-12-14 08:54:04 (`date`).

## Specs

Source: the PRD's decisions and acceptance criteria; the Spanish PRD is authoritative and every worker reads it.

- **S1 (NV1, AC-NV2).** "los núcleos de los vectores de elementos `f32` eligen entre SSE2, AVX2 y AVX-512 el más ancho
  que la CPU tiene y el sistema operativo habilita, sin pasar el tope de NV4", exact (`f64`), the norm "también al
  escribir", and the index kernels "al entrenar, asignar y comparar con los códigos SQ8". "Hay **una sola elección por
  proceso**, la misma para todos los núcleos que la usan: se hace como mucho una vez, antes del primer cálculo que la
  necesita o de la primera lectura del diagnóstico de NV5, da el mismo resultado desde cualquier hilo y no cambia
  mientras el proceso vive."
- **S2 (NV2, AC-NV1, AC-NV3).** "con cualquiera de los tres conjuntos, cada núcleo da los mismos bits que hoy, con el
  orden de suma del documento 5, sin multiplicar y sumar fusionados (FMA) y sin cambiar la precisión". AC-NV1: golden
  test extended to every dispatched kernel "sin tolerancia", "con cada tope de NV4 que la CPU tiene, en Windows x64 y en
  Linux x86-64". AC-NV3: differential check against a store file written by the base commit, own copy per build, worker
  idle, evidence in the closing report.
- **S3 (NV3, AC-NV5).** "Lo hace una dependencia de solo Rust (sin C), muy usada y mantenida, que encapsula ese código
  detrás de una interfaz segura; la biblioteca sigue sin código no seguro fuera del Pager y de la interfaz C [...] La
  ejecución elige la dependencia y la anota, con su motivo, en D12 de la raíz". "Es la única dependencia nueva de la
  biblioteca."
- **S4 (NV4).** "una opción de compilación de la biblioteca [...] fija el conjunto más alto que los núcleos pueden usar:
  SSE2, AVX2 o AVX-512. Sin ella, el tope es AVX-512; si se fijan varios, vale el más bajo." "no hay variable de
  entorno ni opción en tiempo de ejecución que lo cambie."
- **S5 (NV5, AC-NV2).** "una operación pública nueva de la biblioteca, de solo lectura, que no recibe argumentos ni
  necesita un almacén abierto y que no puede fallar, devuelve el nombre del conjunto que usan los núcleos de NV1 en
  este proceso: `sse2`, `avx2` o `avx512`."
- **S6 (NV6, AC-NV4).** Exact cosine search, every 17.4 cosine distance and the cosine index "usan la norma que la
  columna guarda con cada vector (N4) en lugar de volver a calcularla en cada fila". "Se comprueba que es finita y
  positiva [...] en cada fila cuya distancia coseno se calcula"; otherwise "la búsqueda o la consulta falla con la clase
  de error de daño (G6 de la raíz)", and an index worker batch follows VI13. AC-NV4: a hook counting per-row norm
  computations counts none; a hook corrupting a stored norm (zero, NaN, infinity).
- **S7 (NV7, AC-NV6).** W40 `consulta-vecinos-coseno-exactos` and W41 `consulta-vecinos-coseno-aproximados` "como W38 y
  W39 de VQ16 [...] salvo en esto: la columna es `vector(f32, 768)` con la métrica coseno y su índice vectorial es
  coseno; los vectores, de las filas y de las consultas, se generan como los de W38 con otra semilla fija y después se
  normalizan (cada uno dividido por su norma en `f64` y redondeado a `f32`)". The report counts 41 thresholds and
  carries the header line "- Instrucciones de las distancias: avx512" right after the *Krummi* line.
- **S8 (NV8, AC-NV8).** The 17.4 comparison adds W40, W41 and a cosine threshold "sin filtro. Su radio es una constante
  de los datos de NV7, fijada una vez para que pase en torno al 0,1 % de las filas con su semilla"; the Krummi report
  gets the instruction line "después de su línea del índice vectorial" and "siempre, una sección de coseno".
- **S9 (NV9, AC-NV7).** "la consulta de umbral L2 de 17.4 rinde al menos **1,3 veces** con el tope AVX2 que con el
  tope SSE2" in a paired 20-round A/B on the Linux machine; W40 and AVX-512 ratios reported without threshold.
- **S10 (NV10).** All loads before and after on Windows and Linux with the N11 rule; 10 to 20 rounds of W38 and W39.
- **S11 (NV11).** Tests on Windows and Linux with each cap the CPU has; CI runs caps SSE2 and AVX2 and no cap; AVX-512
  tested on the Linux machine.
- **S12 (annotations).** The PRD's *Anotaciones a otros PRD*, dated on closing, in Spanish and English.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1–S5, S11 | inline (Risk: items 5 and 3) | done | this commit (`feat(table): ...instruction set at run time`) |
| T2 | S6 | inline (Risk: item 3, shared kernels and cursor) | done | `feat(table): use the stored cosine norm...` |
| T3 | S7, S8 (bench, example, pgvector script) | delegated writer, parallel with T1/T2 (writer trigger a: disjoint surface, several files) | done | `feat(bench): add the cosine loads...` |
| T4 | S2 (AC-NV3 differential) | inline | done | `test(table): add the AC-NV3 differential check...` (Windows; the Linux run with AVX-512 in T5) |
| T5 | S9, S10, S8 measurements | inline, runner in background | pending | |
| T6 | S12, docs | inline | done | `docs: annotate the PRDs and design doc 5 with the vector kernels` |

## Log

- **L1 (2026-12-14, user).** "Implementa este PRD con ODD en esta misma rama"
- **L2.** Estimate 10 to 16 h; user: "Sí, empieza"; start 2026-12-14 08:54:04. No open product questions.
- **L3 (exploration).** Dependency for NV3: `pulp` 0.22.3 (MIT, pure Rust, used by `faer`). Its `V3::vectorize` /
  `V4::vectorize` run a closure inside its own `#[target_feature]` function, so the existing 16-lane scalar kernel is
  inlined and auto-vectorized for AVX2/AVX-512 with no source change and no `unsafe` in the caller. A scratch test under
  `forbid(unsafe_code)` (768-dim L2 over 20,000 rows) gave identical bits and 40.9 → 21.7 ms with AVX2 on the Windows
  machine (no AVX-512 there). `multiversion` 0.9.2 was rejected: its macro expands `unsafe` blocks into the calling
  crate, which the lint does not flag but D12 and NV3 forbid in spirit.
- **L4 (T1).** Kernels dispatched through `instructions::run` (pulp `V3`/`V4` `vectorize`), chosen once per process in a
  `OnceLock`; cap features `distance-cap-{sse2,avx2,avx512}`, lowest wins; root diagnostic `distance_instructions()`.
  RED/GREEN: the golden digest test `every_dispatched_kernel_keeps_its_pinned_bits` was pinned on the base code
  (`(31_680, 0xbe50_6cf7_1264_a201)`) before the dispatch, then passed with each cap on Windows (CPU with AVX2, no
  AVX-512): no cap → `avx2`, `distance-cap-avx2` → `avx2`, `distance-cap-sse2` → `sse2`, both caps → `sse2`; the
  diagnostic test passes in all four. `the_library_gains_no_dependency` (AC-IC12) now expects `pulp`. CI gains a step
  that runs the diagnostic and the distance tests with the SSE2 and AVX2 caps on both systems. Checks: `cargo fmt -p
  krummi --check`, `cargo clippy -p krummi --all-targets -D warnings` clean; `cargo test -p krummi` all pass except
  `navigation_with_a_damaged_index_terminates` once (a 5 s timing bound, run under the T3 writer's parallel builds),
  which passed alone; the workspace-wide checks run after T3 is integrated, since the bench crate is mid-change. Two
  files had picked up CRLF endings (caught by `unsafe_policy`), converted back to LF.
- **L5 (RDD, T1).** `review assess` on `c0f7eb2a`: risk high, `review_due` true (`high_risk`, evidence: shell in
  `ci.yml`). Lenses risk, readability, reliability; consent granted (project rule); lineage `review-b33877d50c44a28d`,
  base `dece1a2a`. Result: approved, acknowledged (authority burned). Advisory findings, non-blocking: R2-001 and
  R3-001 (WARNING) `distance_instructions()` says `sse2` on non-x86_64 targets; R2-002 (SUGGESTION) the
  `#[inline(always)]` invariant of `run` is not stated where the helpers are; R2-003 (SUGGESTION) the CI comment reads as
  if a hosted runner checked AVX-512. Resolution: all four fixed in the docs of the next commit (T2), no product change
  (NV5 keeps the three names; on other architectures the baseline is reported as `sse2`, documented).
- **L6 (T2).** Stored norm (NV6): `Exact::row_key(value, stored)` reads the norm after the vector in the stored row
  (`TableRow::stored_bytes`) and returns `None` when it is not finite and positive; the table searches turn that into
  the damage of the row's page (`row_damage`), the index worker checks it when it reads a row (`stored_vector`), so its
  batch fails and retries (VI13), and the queries' distances (`Queries::distance`) give null and mark the execution,
  whose cursor fails with the damage class at the scan's path; the cursor also checks the norms of the projected cosine
  distances before lending a row, since a row computes them only when read. Defaults recorded here: a row with no
  stored norm (a copied row after a sort spilled, or the default of a vector column added after the row) computes the
  norm again, with the same bits; the damage error of a query carries no page (`Damaged { folder: None, page: None }`
  at the scan's path), as the queries' other damage errors without one. Test hooks `table::testing::row_norms()` (every
  thread) and `store_norm(Some(x))` (this thread's writes store `x`). Tests `crates/krummi-query/tests/stored_norm.rs`:
  no row norm computed by the exact search, five query shapes (projection, threshold, sort key, exact and approximate
  `nearest`, with and without a `cat` filter), training and searching through the index; and with a stored norm of 0,
  NaN and infinity, damage for the exact and approximate searches and every query, none with a filter that discards the
  row, and the worker's batch failing with the index as before and the row pending. RED by mutation: with `row_key`
  ignoring the stored bytes both tests fail (count changed; exact search returned rows); restored.
- **L7 (T3).** Writer report (agent `a0830cacbc8657c8b`): W40/W41 appended (41 loads), `vector_data::Data` with the
  `L2` (128 dims, old seeds) and `COSINE` (768 dims, normalized, new seeds) sets, statement builders per set, report
  header line `- Instrucciones de las distancias: <name>` from `krummi::distance_instructions()`, example with the
  cosine section, pgvector script with `<=>`/`vector_cosine_ops`. Cosine radius 0.89, measured over 100 queries x
  100,000 rows: 0.112 % (0.885 → 0.070 %, 0.895 → 0.178 %). Pins prove W38/W39 data and statements unchanged. RED seen
  for the report rules, not for the `workload.rs` enum (tests written after). Writer checks: fmt, clippy, `cargo test
  -p krummi-bench` all pass (`tests/worker.rs` 785 s in debug); pgvector script only compiled; reduced example run
  printed both sections. Parent check: diff within the declared surface.
- **L8 (checks, T2+T3).** `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -D warnings` clean
  after one fix (`useless_format` in the new test); `cargo test --workspace --no-fail-fast`: 114 suites, 1,982 passed,
  0 failed, 38 ignored.
- **L9 (RDD, T2+T3).** `review assess` on `c0f7eb2a..d0a4cee2` (untracked T4/T5 scripts excluded): risk high,
  `review_due` true (`high_risk`, evidence: shell in `pgvector_compare.sh` and `ci.yml`), 2,092 lines, 30 paths. Lenses
  risk, resilience, reliability, readability; consent granted; lineage `review-ffc996f348c0e8f4`. Result: approved,
  acknowledged (authority burned). Advisory findings, non-blocking: R1-001 (SUGGESTION), R4-001 and R3-001 (WARNING), the
  same point: `stored_vector` appended a computed norm for a vector the row does not store without checking it, so a
  zero default could reach an `expect` and panic the worker; R2-001 (SUGGESTION) `work_vector` took a bare `norm: f64`
  ignored off cosine; R2-002 (SUGGESTION) `Queries` reached its damage flag as `.1`; R2-003 (SUGGESTION) the example's
  `TABLE_HEAD` doc said it held rows; R3-002 (SUGGESTION) the worker-retry check leaned on a 500 ms timing assertion, and
  no test covered the norm computed again for rows without a stored one. Resolution, all in the next commit: the
  computed norm is checked like a stored one (damage, no panic); `work_vector` takes `Option<f64>` with a debug
  assertion; `Queries` has named fields; the doc fixed; the timing assertion dropped (the pending row proves the failing
  batch); unit test `the_stored_norm_gives_the_bits_of_the_computed_one` (stored vs computed bits, and 0, -1, NaN, ±inf
  and a missing norm give none).
- **L10 (RDD, the advisories' fix).** `review assess` on `d0a4cee2..70237909`: risk medium, `review_due` false
  (`under_budget`), 150 lines. Not reviewed; the reviewed boundary stays at `d0a4cee2` for the last slice.
- **L11 (T4, AC-NV3 on Windows).** `scripts/bench/nv_differential.py --base c61a3109 --work work/nv-differential --caps
  sse2,avx2` (log `work/nv-differential.log`): the base build writes a store of 12,000 rows with f32 and f16 vector
  columns, plain and cosine, extreme values among them, and a ready index per metric; the base, cap SSE2 and cap AVX2
  builds each read their own copy (exact searches with and without a filter, approximate with 1 and 4 probes, 17.4
  projection, nearest and threshold queries). Result: `base: 432 lines, sha256 a15950a7...`; `cap-sse2 ... identical`;
  `cap-avx2 ... identical`; 0 error lines. The machine has no AVX-512; that cap runs on the Linux runner in T5.
- **L12 (T6).** Annotations dated 2026-12-14, in Spanish and in the translations: root D12 (`pulp` and its reason) and
  AC19; benchmark K7, *Salida*, K11 and AC-K2; 7.6 VI2, VI15, AC-VI10; collation IC11 and AC-IC12; queries CS14; 17.4
  VQ3 and VQ16; design doc 5 (summary, R3, approaches and costs tables, decided design; *Determinism* still holds).
  README: the instruction choice, `krummi::distance_instructions()`, the cap features and the two maintainer scripts.
  Checked against the code: the report counts 41 thresholds (`report.rs` tests), W40/W41 share W38/W39's row counts
  (`vector_data.rs`).
