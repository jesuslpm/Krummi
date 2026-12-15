# tables-vector-kernels

Objective: implement the PRD [tables-vector-kernels.prd.md](../../../docs/prd/krummi/tables/tables-vector-kernels.prd.md)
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
- **S4 (NV4, AC-NV2).** "una opción de compilación de la biblioteca [...] fija el conjunto más alto que los núcleos pueden usar:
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
- **S10 (NV10, AC-NV8).** All loads before and after on Windows and Linux with the N11 rule; 10 to 20 rounds of W38 and W39.
- **S11 (NV11, AC-NV1).** Tests on Windows and Linux with each cap the CPU has; CI runs caps SSE2 and AVX2 and no cap; AVX-512
  tested on the Linux machine.
- **S12 (annotations, AC-NV5: the D12 annotation).** The PRD's *Anotaciones a otros PRD*, dated on closing, in Spanish and English.

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1–S5, S11 | inline (Risk: items 5 and 3) | done | `c0f7eb2a` |
| T2 | S6 | inline (Risk: item 3, shared kernels and cursor) | done | `86c029ac`, advisories `70237909`, Codex R1–R3 `f48083b3`, its RDD advisories `2c41371b` (L30) |
| T3 | S7, S8 (bench, example, pgvector script) | delegated writer, parallel with T1/T2 (writer trigger a: disjoint surface, several files) | done | `d0a4cee2` |
| T4 | S2 (AC-NV3 differential) | inline | done | `f5d0c6a2` (Linux with AVX-512: L13) |
| T5 | S9, S10, S8 measurements | inline, runner in background | done (reopened by Codex R4–R5 in L30, measured again in L31) | `72193f58`, `401dcc4e`, fix `ac6ec5e1`, test `7084449b`, A/B order `9e9876fe`; evidence L13-L25, L31 |
| T6 | S12, docs | inline | done | `33bed1b8` |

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
  sse2,avx2` (log `work/nv-differential.log`): the base build writes a store of 12,000 rows with `f32`, `f16` and `i8`
  vector columns, plain and cosine, extreme values among them, and a ready index per metric; the base, cap SSE2 and cap AVX2
  builds each read their own copy (exact searches with and without a filter, approximate with 1 and 4 probes, 17.4
  projection, nearest and threshold queries). Result: `base: 432 lines, sha256 a15950a7...`; `cap-sse2 ... identical`;
  `cap-avx2 ... identical`; 0 error lines. The machine has no AVX-512; that cap runs on the Linux runner in T5.
- **L12 (T6).** Annotations dated 2026-12-14, in Spanish and in the translations: root D12 (`pulp` and its reason) and
  AC19; benchmark K7, *Salida*, K11 and AC-K2; 7.6 VI2, VI15, AC-VI10; collation IC11 and AC-IC12; queries CS14; 17.4
  VQ3 and VQ16; design doc 5 (summary, R3, approaches and costs tables, decided design; *Determinism* still holds).
  README: the instruction choice, `krummi::distance_instructions()`, the cap features and the two maintainer scripts.
  Checked against the code: the report counts 41 thresholds (`report.rs` tests), W40/W41 share W38/W39's row counts
  (`vector_data.rs`).
- **L13 (T4/T5, caps and AC-NV3 on Linux).** `work/runner/20261214T115218.310Z-f5d0c6a261df-run` (AMD Ryzen 7 8700G,
  with AVX-512): the diagnostic test and the 12 `table::distance` tests with caps `sse2`, `avx2`, `avx512` and none, all
  pass; the diagnostic says `sse2 (cap sse2, CPU avx512)`, `avx2 (cap avx2, CPU avx512)`, `avx512` with cap `avx512` and
  with none. Differential `--caps sse2,avx2,avx512`: `base: 432 lines, sha256 1ce78d70...`, the three caps `identical`,
  0 error lines. The base hash differs from Windows' (`a15950a7...`): each platform writes its own store; the outputs
  are kept in the next run to find the lines that differ.
- **L14 (T5, the A/B script).** `instruction_ab.py` reports every pair of caps (lower / higher). One-round smoke on
  Windows (`work/ab-smoke-results/instruction-ab.md`) found two Windows decoding defects (cp1252 for the child's output
  and for printing), fixed before the commit; its single round, L2 threshold sse2 / avx2 1.10, is not a measurement.
- **L15 (T5, NV9 on Linux).** `work/runner/20261214T120356.199Z-72193f58e896-run` (`ab/instruction-ab.md`, 20 rounds,
  caps chosen sse2/avx2/avx512 as asked): p50 median ms sse2 / avx2 / avx512 and ratios sse2/avx2, sse2/avx512,
  avx2/avx512: L2 threshold 14.66 / 13.96 / 13.91, **1.05**, 1.05, 1.01; W40 7.27 / 6.92 / 7.00, 1.02, 1.02, 0.99; W38
  1.01, 0.99, 0.99; W39 1.00, 1.00, 0.98; W41 1.03, 0.98, 0.95; cosine threshold 1.01, 0.99, 0.98. The L2 threshold
  ratio is below NV9's 1.3: the PRD stays open for the user's decision (NV9). AVX-512 is not faster than AVX2 (W41
  0.95, the rest 0.98-1.01): reported for the user's decision too.
- **L16 (T5, the base hash across runs).** Same run, `nvd.log`: base and cap avx2 identical (`e98c70ad...`), a third
  base hash after Windows `a15950a7...` and Linux `1ce78d70...`. Windows' `out-base.txt` against this one: every exact
  line is identical (108 exact searches, 54 projections, 54 thresholds, 56 exact `nearest`); only approximate lines
  differ (105 of 108 searches, 52 of 52 approximate `nearest`): each run writes its own store, and the index the worker
  builds depends on its batches. The differential compares builds on the same store, as AC-NV3 asks.
- **L17 (T5, NV10 on Linux).** Binaries in `~/krummi-runner/ab` built at `c61a3109` (`nvk-base`, sha256 `9b209170...`,
  `work/runner/20261214T120322.542Z-c61a31094fc6-run`) and `72193f58` (`nvk-head`, `188f103a...`,
  `work/runner/20261214T120334.522Z-72193f58e896-run`); measurements `work/runner/20261214T123338.527Z-72193f58e896-run`.
  20 rounds (`ab-w38.md`, op/s head/base): W38 **1.074** (5.14 → 4.79 ms, 0 of 20 head rounds slower), W39 0.956 (9 of
  20). One round of every load (`ab-all.md`): W40 7.08 ms and W41 0.93 ms after only (the base lacks them); slower by
  more than 3 %: W5 0.956, W32 0.964, W33 0.918, W34 0.953, W35 0.953, W38 0.919, W39 0.892 (one round). W33-W35 run
  the 17.4 cursor, whose rows now pass the damage check of NV6: ten rounds of them and W5, W32 follow (N11).
- **L18 (T5, NV8 on Linux).** `work/runner/20261214T133319.505Z-72193f58e896-run` (`krummi.md`, `pgvector.md`;
  PostgreSQL 17.12, pgvector 0.8.7, one thread, 100 lists, 4 probes, 100 measures; Krummi with `avx512`). p50 ms Krummi /
  pgvector: W38 4.16 / 4.51; W39 0.25 / 0.91 (recall@10 0.159 / 0.152); L2 threshold 13.56 / 13.11 (135.8 rows); W40
  7.01 / 20.20; W41 0.92 / 1.79 (recall@10 0.083 / 0.081); cosine threshold 44.88 / 157.04 (112.2 rows, 0.112 %).
- **L19 (T5, NV10 on Windows, first pass).** Binaries `work/nvk-win/nvk-base.exe` (`c61a3109`, sha256 `7789c443...`)
  and `nvk-head.exe` (`72193f58`, `62785721...`). The first launch failed before measuring (`CreateProcess` did not
  resolve the relative paths with forward slashes); rerun with absolute Windows paths. 20 rounds (`ab-w38.md`): W38
  1.001 (1 of 20 slower), W39 0.805 (6 of 20 slower). One round of every load (`ab-all.md`) is noise: W11 0.173, W12
  0.416, W13 0.304, W36 3.959, among others. The machine was not idle: 28 % CPU load with none of this run's processes
  (ChatGPT, Docker Desktop, VS Code, others' processes, not stopped). A second round of every load and ten more rounds
  of W38/W39 follow.
- **L20 (T5, NV9 with reduced data).** `work/runner/20261214T133527.465Z-401dcc4ee30b-run` (`ab-reduced`, 20 rounds,
  `--reducida`, 10,000 rows, about 5 MB, in the 16 MB L3): every ratio 0.97-1.01 (L2 threshold sse2/avx2 1.00). The
  hypothesis that the full queries were memory-bound is false: the kernels do not speed up even with the data in cache.
  Cause found by comparing with the L3 scratch kernel (same body, 1.9x): there the closure handed to `vectorize` had
  `#[inline(always)]`; in the library none of the nine closures handed to `run` had it, so the compiler may leave them
  out of line, compiled for the baseline, with the same bits (the golden test cannot see it). Fix `ac6ec5e1`: the
  attribute on every closure, and the rule in `run`'s doc. A first runner launch measured the commit before the fix
  (`cargo fmt` had refused the first commit); stopped, relaunched at `ac6ec5e1`.
- **L21 (T5, the fix measured).** Linux at `ac6ec5e1`, `work/runner/20261214T141525.169Z-ac6ec5e1aa27-run` (the 12
  distance tests pass with each cap; 20 rounds each). Reduced (`--reducida`), sse2/avx2, sse2/avx512, avx2/avx512: L2
  threshold 1.35, 1.30, 0.95; W40 1.28, 1.29, 1.02; W39 1.25, 1.22, 0.97; W41 1.52, 1.59, 1.05; cosine threshold 1.57,
  1.67, 1.06; W38 1.03, 1.06, 1.02. Full: L2 threshold **1.24** (13.54 → 11.01 ms), 1.24, 1.01; W40 1.25, 1.24, 0.99;
  W39 1.27, 1.26, 1.00; W41 1.27, 1.41, 1.12; cosine threshold 1.55, 1.66, 1.07; W38 1.03, 1.03, 1.01. Windows,
  `ab_loads.py` base against `ac6ec5e1` (`work/nvk-win/ab-w38-fix.md`, `nvk-fix.exe` sha256 `13720430...`, 10 rounds):
  W38 1.056 (0 of 10 slower), W39 **1.158** (0 of 10), against 0.970 and 0.804 (10 of 10 slower) before the fix
  (`ab-w38-2.md`): the out-of-line closures also explained W39's regression. The second Windows all-load round
  (`ab-all-2.md`) does not repeat the first (W10 0.933 then 0.184, W36 3.959 then 0.728): the machine's noise.
- **L22 (T5, the regression test).** `7084449b`: `#[inline(always)]` on the two SQ8 `term` closures of `ivf.rs`, and
  `every_dispatched_kernel_is_an_inlined_closure` (`tests/distance_instructions.rs`) scans the library's sources for
  every closure handed to `run`. RED by mutation (the attribute removed from `vector_norm`'s closure: the test names
  it), GREEN restored. `cargo clippy -p krummi --all-targets -D warnings` clean; `cargo test -p krummi --lib table::`
  177 passed. The final evidence of NV8-NV10 and AC-NV3 is measured again at `7084449b` (`work/t5-final.log`, Windows
  `blvpmpcq2`).
- **L23 (T5, final head on Windows).** At `7084449b`: differential `--caps sse2,avx2` (`work/nv-differential-final.log`):
  `base: 432 lines, sha256 9a73e67e...`, both caps `identical`, 0 error lines. `nvk-final.exe` sha256 `40b975c7...`.
  20 rounds (`work/nvk-win/ab-w38-final.md`): W38 **1.058** (4.99 → 4.72 ms, 0 of 20 slower), W39 **1.143** (0 of 20).
  One round of every load (`ab-all-final.md`): W40 7.32 ms, W41 0.80 ms after only; more than 3 % slower: W1 0.876, W5
  0.921, W6 0.961, W7 0.962, W9 0.937, W10 0.965, W16 0.834, W17 0.845, W19 0.964, W21 0.948, W23 0.949, W25 0.912, W27
  0.945, W34 0.961. Of these, only W34 runs code this change touches (the 17.4 cursor); the three Windows all-load
  rounds disagree with each other (W16 1.034, 1.483, 0.834), the machine under others' load.
- **L24 (T5, final head on Linux, AC-NV3 and NV9).** `work/runner/20261214T144335.683Z-7084449b12b1-run`: differential
  `--caps sse2,avx2,avx512`: `base: 432 lines, sha256 d985dbda...`, the three caps `identical`, 0 error lines. NV9, 20
  rounds, sse2/avx2, sse2/avx512, avx2/avx512 (p50 ms sse2 / avx2 / avx512): L2 threshold **1.23**, 1.24, 1.00 (13.73 /
  11.09 / 11.01); W40 1.25, 1.24, 0.99 (6.97 / 5.58 / 5.62); W39 1.26, 1.26, 1.00; W41 1.25, 1.45, 1.17; cosine
  threshold 1.63, 1.66, 1.02; W38 1.03, 1.03, 1.00. The L2 threshold ratio stays below NV9's 1.3: open for the user.
- **L25 (T5, final head on Linux, NV10 and NV8).** Binaries `nvk-base` (`9b209170...`) and `nvk-final` (`0025dd88...`, built at
  `7084449b`, `work/runner/20261214T144320.756Z-7084449b12b1-run`); measurements
  `work/runner/20261214T150701.879Z-7084449b12b1-run`: 20 rounds (`ab-w38.md`): W38 **1.035** (4.15 → 4.01 ms, 0 of 20
  slower), W39 **1.225** (0 of 20). One round of every load (`ab-all.md`): W40 5.62 ms, W41 0.62 ms after only; more
  than 3 % slower only W10 0.956, whose ten rounds (`ab-far.md`) give 0.979 with 0 of 10 slower: no regression (the
  first-pass W33-W35 deviations of L17 did not repeat: W33 1.032). NV8,
  `work/runner/20261214T160308.112Z-7084449b12b1-run` (Krummi with `avx512`; PostgreSQL 17.12, pgvector 0.8.7), p50 ms
  Krummi / pgvector: W38 4.04 / 4.60; W39 0.20 / 0.88 (recall@10 0.191 / 0.181); L2 threshold **10.92 / 13.09**; W40
  5.41 / 20.36; W41 0.62 / 1.74 (recall@10 0.084 / 0.071); cosine threshold 26.57 / 157.08.
- **L26 (RDD, last slice).** `review assess` on `d0a4cee2..7b8415ae`: risk high, `review_due` true (`high_risk`), 1,062
  lines, 31 files. Lenses resilience, readability, reliability; consent granted; lineage `review-2089f3c2ef9421d2`.
  Result: approved, acknowledged (authority burned). Advisory findings, non-blocking, and their disposition:
  R3-001 (WARNING, `stored_norm.rs:277-279`) the worker check could not tell a failing batch from a worker that had not
  run yet: fixed, test hook `Store::vector_failures()` counts the failed passes and the test waits for two after the
  damaged row (a batch that skipped the row would never fail and time out at 60 s). R4-002 (WARNING,
  `nv_differential.py:103-105`) outputs that agree because every side failed the same way exited 0: fixed, an error
  line in the base output fails the check. R2-001 and R3-003 (SUGGESTION, `distance_instructions.rs`) the floor `>= 9`
  was a magic number, comment text could match, and the SQ8 `term` closures were not covered: fixed, comment lines and
  `*_tests.rs` skipped, exact counts `RUN_CLOSURES` 9 and `CODE_PASS_CLOSURES` 2 with their reason, and every closure
  handed to `code_pass` checked (RED by mutation in `ivf.rs`, GREEN restored). R2-002 (SUGGESTION) the dead `let _ =
  cosine;`: removed. R3-004 (SUGGESTION, `instruction_ab.py`) zero rounds, a missing query, a 0 p50 and a hidden stderr:
  fixed, each refused with its message. R4-001 (WARNING, `vector_worker.rs:802`) a bad computed norm retried forever as
  page damage with no backoff: dismissed with evidence, the retry pauses grow to 1.28 s (`vector_worker.rs:306-313`, VI13),
  and a computed norm can only be bad through damage, since a column's default passes the same validation that refuses
  a zero vector on a cosine column (`value.rs:399`, `schema.rs:366`). R3-002 (SUGGESTION) no worker-level test of that
  computed-norm path: dismissed for the same reason (reachable only through a damaged catalog default).
- **L27 (RDD, the advisories' fix).** `review assess` on `7b8415ae..2192f381`: risk high, `review_due` true, 134 lines.
  Lenses reliability, resilience; consent granted; lineage `review-5e7653cfea20fbb4`. Result: approved, acknowledged.
  Advisories: R3-001 (WARNING, `nv_differential.py:107`) an expected error line would always fail the check now, and no
  rerun shows a clean run has none: answered by the rerun at `2192f381` (L28). R3-002 (SUGGESTION, `instruction_ab.py:70`)
  a cap running before `caps[0]` in round 1 is not compared: dismissed, round 1 runs `caps` unrotated
  (`instruction_ab.py:61`, `(r - 1) % len(caps)` is 0), so `caps[0]` runs first. R3-003 (SUGGESTION,
  `distance_instructions.rs:152-157`) the `code_pass` scan is heuristic (a `||` operator before the closure, `move`,
  parentheses in literals): accepted without change; each gap gives a loud false failure, never a silent pass, and the
  exact counts catch a closure the scan misses.
- **L28 (coverage and AC-NV5).** Coverage gate (`coverage_gate.py`): it had four DRIFT lines (S4, S10, S11, S12 cited no
  criterion); fixed by citing AC-NV2, AC-NV8, AC-NV1 and AC-NV5, then "Cobertura completa (criterios: 8, specs: 12,
  tareas: 6)". The log of L11 said f32 and f16 columns; the differential has `i8` columns too (`q`, `qc`), corrected.
  AC-NV5: `cargo tree -p krummi -e normal,build` lists `pulp` 0.22.3 and its dependencies (`bytemuck`, `cfg-if`, `libm`,
  `num-complex`, `num-traits`, `autocfg`, `paste`, `pulp-wasm-simd-flag`, `raw-cpuid`, `bitflags`, `reborrow`,
  `version_check`); `cargo tree -p krummi -e normal,build -i cc` finds no `cc`: none compiles C. `unsafe_policy` passes
  in the workspace run.
- **L29 (R3-001 of L27).** Differential at `2192f381` on Windows (`work/nv-differential-advisories.log`): `base: 432
  lines, sha256 ac922965...`, caps sse2 and avx2 `identical`, 0 error lines, exit 0: a clean run has no error line.
- **L30 (Codex code review, round 1).** [Report](../../../docs/reviews/tables-vector-kernels/2026-12-14-code.md),
  status `findings`, verdict "Changes requested": R1 and R2 blockers, R3–R5 major; resolutions in
  [2026-12-14-code-resolutions.md](../../../docs/reviews/tables-vector-kernels/2026-12-14-code-resolutions.md). R1 (an
  aggregate of a plan swallowed the damage), R2 (a covering index entry, a spilled sort and a union's key set lost the
  stored norm) and R3 (a null query vector checked the norm) reproduced by new tests in `stored_norm.rs` and fixed in
  `f48083b3`; while testing R2, a pre-existing defect of `f102db4e` showed up and is fixed in the same commit: a union
  past its memory gave its key set's input and arrival numbers as extraction values. R4 (the A/B rotation did not
  alternate each pair) fixed in `9e9876fe`. R5 (the N11 repetitions of the loads more than 3 % away were missing):
  T5 reopened, to measure again at the head with every fix (L31). Checks at `f48083b3` on Windows: fmt and clippy
  ok, `cargo test --workspace --no-fail-fast` 114 suites, 1,988 passed, 0 failed, 38 ignored (`work/r1-suite.log`);
  `stored_norm` with `krummi/test-hooks` 6 passed. The phase log's trailing empty fields are its format; the blank
  line at the end of this document is removed.
  RDD of `24d52987..9e9876fe` (`f48083b3`, `9e9876fe`): assessed `high` (escalated, item 3: the sort's spill format
  and the key set's rows are shared by every query), lenses risk, resilience and reliability, lineage
  `review-63edb9511ee326a6`, approved and acknowledged, no blocker. Advisories: `R4-kept-bytes-unbudgeted`
  (resilience, WARNING: a copied row's stored bytes did not count in the sort's memory) and
  `R3-union-spill-unproved` (reliability, WARNING: nothing proved the union's key set spilled), both accepted and
  fixed in `2c41371b`: `Sorter::measure` counts them (unit test `a_copied_row_costs_the_stored_bytes_it_keeps`, RED
  by mutation), and the union test fails with `LimitExceeded` on a temporary store under the same limit; a mutation
  that drops the spill's stored bytes fails both the union and the sort tests.
  RDD of `9e9876fe..ca63af09` (`2c41371b`, `ca63af09`): assessed `high`, lenses resilience and reliability, lineage
  `review-8267d1af9c9c9f18`, approved and acknowledged, no blocker. Advisory R3-001 (SUGGESTION: the union's key set
  might not go through `Sorter::measure`): dismissed with evidence, `KeySet::push` calls `sorter.push`
  (`keyset.rs:161`), which goes through `push_from` and `push_with` to `measure` (`sort.rs:249`).
- **L31 (T5 again, Codex R5: the measurements at `ca63af09`).** Linux,
  `work/runner/20261214T172943.609Z-ca63af092021-run` (binaries `nvk-base` `9b209170...` at `c61a3109`, `nvk-final`
  `b2f5fc37...` at `ca63af09`). Differential `--caps sse2,avx2,avx512` (`nvd.log`): `base: 432 lines, sha256
  01b5797f...`, the three caps `identical`, 0 error lines. NV9, 20 rounds in alternating order (`ab/instruction-ab.md`),
  sse2/avx2, sse2/avx512, avx2/avx512 (p50 ms sse2 / avx2 / avx512): L2 threshold **1.24**, 1.22, 0.99 (13.43 / 10.82
  / 10.93); W38 1.04, 1.03, 0.99; W39 1.26, 1.28, 1.06; W40 1.22, 1.24, 1.02; W41 1.26, 1.37, 1.09; cosine threshold
  1.55, 1.62, 1.05. The L2 threshold ratio stays below NV9's 1.3 with the fixed order (L24 gave 1.23): open for the
  user. N11, 20 rounds (`ab-w38-w39.md`): W38 **1.039** (4.13 → 3.97 ms, 0 of 20 slower), W39 **1.219** (0 of 20).
  One round of every load (`ab-all.md`): W40 5.51 ms, W41 0.61 ms after only; more than 3 % away: W10 0.963, W15
  0.969, W18 0.884, W25 1.032, W33 1.068, W36 1.110, W37 1.110. Their ten rounds (`ab-far.md`): W10 0.984 (2 of 10
  slower), W15 1.007, W18 1.028, W25 1.031, W33 1.009 (1 of 10), W36 1.069, W37 1.061 (0 of 10): no regression. NV8
  (`pgvector.md`, `krummi-side.txt`; Krummi with `avx512`, PostgreSQL 17.12, pgvector 0.8.7), p50 ms Krummi /
  pgvector: W38 3.96 / 4.26; W39 0.18 / 0.92 (recall@10 0.147 / 0.176); L2 threshold **10.44 / 13.03**; W40 5.60 /
  20.18; W41 0.63 / 1.76 (recall@10 0.072 / 0.079); cosine threshold 25.87 / 153.69. Krummi's W39 recall varies
  between builds of the index with the same code (0.152 at `4e412506`, 0.159 at `72193f58`, 0.191 at `7084449b`,
  0.147 now), as pgvector's does (0.181, 0.176).
  Windows (`work/windows-final.log`; `nvk-base.exe` `7789c443...`, `nvk-final.exe` `cee8e59b...`,
  `work/nvk-win/binaries-r1.txt`). Differential `--caps sse2,avx2` (`work/nvk-win/nvd-r1.log`): `base: 432 lines,
  sha256 3014d095...`, both caps `identical`, 0 error lines. 20 rounds (`ab-w38-w39-r1.md`): W38 **1.053** (4.93 →
  4.68 ms, 0 of 20 slower), W39 **1.123** (0 of 20). One round of every load (`ab-all-r1.md`): W40 7.54 ms, W41 0.85 ms
  after only; 19 loads more than 3 % away (W36 0.248 among them, the machine under others' load). Their ten rounds
  (`ab-far-r1.md`): within 3 % or faster, except W22 0.970 (0 of 10 slower), W31 0.965 (1 of 10), W36 0.845 (1 of 10)
  and W37 0.940 (2 of 10). W36 and W37 again in 20 rounds (`ab-w36-w37-r1.md`): W36 0.339 (724 → 2,138 ns, 5 of 20
  slower), W37 **1.004** (1 of 20). No regression of the change: W36 is bimodal in both builds (5 branch rounds above
  the slowest base round, yet a branch median of 2,138 ns over the base's 724, so base rounds reached it too), and it is
  the first query of its process, right after the load writes its 1,000,000 documents (`consulta-ruta-json-temprana`,
  `workload.rs:285`); W37 runs the same JSON path query in the same process after it (the last property instead of
  the first) and holds at 1.004, and on the quiet Linux runner W36 gives 1.069 with 0 of 10 slower. T5 done.
- **L32 (Codex code review, round 2).** [Report](../../../docs/reviews/tables-vector-kernels/2026-12-14-code-02.md),
  follow-up of `24d52987..7edd6b67`, status `approved`: R1–R5 verified resolved, no finding open; the two product
  questions (NV9 at 1.24, the default cap) stay for the user. Its excluded pre-existing observation, a plan whose sort
  over a `nearest` spills giving null distances, reproduced at `c61a3109` (resolutions, verification of this date):
  outside this PRD, listed for the user in the closing report.
- **L33 (RDD, the last slice).** `review assess` on `ca63af09..cfa66fe2` (documentation only): risk medium,
  `review_due` false (`under_budget`); reviewed as the last slice (CLAUDE.md, Closing). Lens readability, consent
  granted, lineage `review-4153846d52d80f2b`, approved and acknowledged. Advisory R2-001 (WARNING, resolutions
  `:123-124`): the verification quoted the wrapper's Spanish `openQuestions` as if they were the report's text;
  accepted, a correction quoting the report is appended to the resolutions.
- **L34 (closing).** Coverage gate again: "Cobertura completa (criterios: 8, specs: 12, tareas: 6)". 28 review findings
  of the run appended to `docs/methodology/review-findings.tsv` (`review_patterns.py check`: valid, 1,624 findings;
  every repeated pattern has a rule). Closing report: [tables-vector-kernels-report.md](tables-vector-kernels-report.md).
  Pending for the user: NV9 at 1.24, the default cap, and the pre-existing spilled `nearest` sort defect (L32).
- **L35 (2026-12-15, user decision on NV9).** Verbatim: "Ciérralo con 1,24". NV9 is closed with the L2 threshold ratio
  at 1.24 (L31). Still pending for the user: the default cap and the pre-existing spilled `nearest` sort defect (L32).
- **L36 (2026-12-15, user decision on the default cap).** Verbatim: "Sí AVX-512 como tope por defecto". The default cap
  stays AVX-512 (L31). Still pending for the user: the pre-existing spilled `nearest` sort defect (L32).
- **L37 (2026-12-15, user request).** The user accepts the vector performance and asks to record as pending, verbatim:
  "Anótalo como pendiente: medirel racall del índice con embeddings reales." W39 recall@10 is 0.159 for Krummi and
  0.152 for pgvector (L18), which points at the synthetic data; recall with real embeddings is not measured.
- **L38 (2026-12-15, user request).** Verbatim: "Arreglalo", for the pre-existing spilled `nearest` sort defect (L32).
  Fixed as a separate bug fix: `00013932` (a sort, `top_k` or `nearest` over a `nearest` keeps, when it spills, the
  table's vector column instead of its copy), `21680947` (nearest over nearest case), `0a616c40` (Codex R1: positions
  over an aggregate stay as they are), `f187d167` (whole-row assertion). Checks at `0a616c40`: fmt, clippy, workspace
  tests 1,991 passed, 0 failed. RDD: `review-9c9fc1d8ecc399f9`, `review-407d1c91cff0eec7`, `review-db24cf30ad008bbf`,
  all approved and acknowledged. Codex: R1 major (fixed), R2 minor (resolution rationale, corrected), approved in
  round 3 (`docs/reviews/nearest-sort-spill/`).
- **L39 (2026-12-15, RDD of the last slice).** `ceabe7e0..461a6f01`, lenses reliability and readability, lineage
  `review-e36aa98c20d21008`: approved and acknowledged. Advisories: the report's "approved in round 3" linked the
  round-1 report (R2-001, R3-001), fixed by linking the round-3 report; the test's `one`/`id` names do not say which
  aggregate gives each value (R2-002), left as is.
