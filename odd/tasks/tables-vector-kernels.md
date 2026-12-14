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
| T2 | S6 | inline | pending | |
| T3 | S7, S8 (bench, example, pgvector script) | delegated writer, parallel with T1/T2 (writer trigger a: disjoint surface, several files) | pending | |
| T4 | S2 (AC-NV3 differential) | inline | pending | |
| T5 | S9, S10, S8 measurements | inline, runner in background | pending | |
| T6 | S12, docs | inline | pending | |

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
