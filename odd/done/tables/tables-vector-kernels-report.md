# Núcleos de distancia con el conjunto de instrucciones elegido al ejecutar: verificados, con NV9 cerrado en 1,24 por decisión del usuario

Informe de cierre de `tables-vector-kernels` (2026-12-14). Enfoque de ejecución: ODD.
Fuente de producto: [tables-vector-kernels.prd.md](../../../docs/prd/krummi/tables/tables-vector-kernels.prd.md).
Documento de ejecución: [tables-vector-kernels.md](tables-vector-kernels.md).

Rama `feat/queries-vectors`, de `c61a3109` (el commit del PRD) a `7f51d96c` más los commits de documentación de este
cierre. No se fusionó ni se subió nada.

## Resultado

- **Especificación:** S1–S12 entregadas en T1–T6.
  - Los núcleos de distancia de los vectores `f32` (exacta, norma, entrenamiento, asignación y SQ8) eligen SSE2, AVX2 o
    AVX-512 una vez por proceso, a través de `pulp` 0.22.3 (solo Rust, sin código no seguro en la biblioteca). Las
    opciones de compilación `distance-cap-{sse2,avx2,avx512}` fijan el tope, y `krummi::distance_instructions()` dice
    cuál se usa.
  - La búsqueda exacta, las distancias de coseno de las consultas y el índice coseno usan la norma guardada. Si la norma
    no es finita y positiva, falla con la clase de daño.
  - El banco añade las cargas W40 y W41. El informe del banco dice el conjunto de instrucciones, y la comparación con
    pgvector añade la sección de coseno.
  - Checks finales en Windows, en `ca63af09` (desde ahí solo cambió documentación):
    - `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings`, sin errores.
    - `cargo test --workspace --no-fail-fast`: 114 grupos, 1.989 pasan, 0 fallan, 38 ignorados.
    - `stored_norm` con `krummi/test-hooks`: 6 pasan.
- **Aceptación:** medida en el runner de Linux (AMD Ryzen 7 8700G, con AVX-512) y en Windows (sin AVX-512) en
  `ca63af09` (L31).
  - **Diferencial AC-NV3:** con cada tope, la misma salida que la base: `identical` en sse2, avx2 y avx512 en Linux y en
    sse2 y avx2 en Windows, sin líneas con error.
  - **NV9 (20 rondas en orden alterno):** el umbral L2 rinde **1,24** veces con AVX2 frente a SSE2, por debajo del 1,3
    que pide el PRD. El umbral de coseno rinde 1,55 veces, W40 1,22 y W41 1,26 (1,37 con AVX-512). AVX-512 frente a
    AVX2 va de 0,99 a 1,09.
  - **N11:**
    - W38 y W39 en 20 rondas: 1,039 y 1,219 en Linux, 1,053 y 1,123 en Windows, sin rondas más lentas.
    - Las cargas a más de un 3 %, repetidas en 10 rondas: ninguna queda más lenta en Linux.
    - En Windows, W36 da 0,339 en 20 rondas. Es bimodal en las dos compilaciones y es la primera consulta tras escribir
      1.000.000 de documentos; W37, la misma consulta en el mismo proceso, da 1,004.
  - **NV8:** Krummi frente a pgvector 0.8.7, p50 en ms (detalle en L31):
    - umbral L2: 10,44 / 13,03;
    - W40: 5,60 / 20,18;
    - umbral de coseno: 25,87 / 153,69.
- **Revisiones y verificación:**
  - Siete revisiones RDD, todas aprobadas (tabla abajo).
  - Revisión cruzada de Codex:
    - **PRD:** un hallazgo menor, corregido y verificado.
    - **Código:** R1–R5 en la ronda 1, todos corregidos y verificados en la ronda 2, que dio `approved`.
  - Informes: [código](../../../docs/reviews/tables-vector-kernels/2026-12-14-code.md),
    [seguimiento](../../../docs/reviews/tables-vector-kernels/2026-12-14-code-02.md) y
    [resoluciones](../../../docs/reviews/tables-vector-kernels/2026-12-14-code-resolutions.md).
  - Del PRD: [informe](../../../docs/reviews/tables-vector-kernels/2026-12-14-prd.md) y
    [resoluciones](../../../docs/reviews/tables-vector-kernels/2026-12-14-prd-resolutions.md).
- **Defectos corregidos en el camino:**
  - **Clausuras sin `#[inline(always)]` (L20):** las clausuras que se pasan a `run` no se expandían en línea, así que
    los núcleos corrían con la línea base. El test dorado no lo ve, porque los bits son los mismos. Corregido en
    `ac6ec5e1`, con el test `every_dispatched_kernel_is_an_inlined_closure` en `7084449b`; esto también explicaba la
    regresión de W39 en Windows.
  - **Norma guardada perdida o mal comprobada (Codex R1–R3):** el agregado de un plan, la entrada de un índice que
    cubre, el orden volcado a disco y el conjunto de claves de una unión perdían o comprobaban mal la norma guardada.
    Corregido en `f48083b3` y `2c41371b`.
  - **Defecto anterior al cambio, de `f102db4e`:** una unión que pasaba su memoria entregaba números internos de su
    conjunto de claves como valores. Corregido en `f48083b3`.

## Cobertura de los criterios de aceptación

`coverage_gate.py`: «Cobertura completa (criterios: 8, specs: 12, tareas: 6).» Ningún criterio excluido.

| Criterio | Prueba o check | Resultado |
|---|---|---|
| AC-NV1 | `every_dispatched_kernel_keeps_its_pinned_bits` con cada tope, en Windows y en Linux; CI con SSE2, AVX2 y sin tope | PASS (L4, L13) |
| AC-NV2 | test del diagnóstico con cada tope: `sse2`, `avx2`, `avx512` | PASS (L4, L13) |
| AC-NV3 | `nv_differential.py` contra un almacén de `c61a3109` | PASS, `identical` con cada tope (L31) |
| AC-NV4 | `stored_norm.rs`: ninguna norma recalculada; daño con 0, NaN e infinito | PASS, 6 tests |
| AC-NV5 | `cargo tree`: `pulp` es la única dependencia nueva, nada compila C; `unsafe_policy` | PASS (L28) |
| AC-NV6 | tests del banco para W40/W41, 41 umbrales y la línea de instrucciones | PASS (L7, L12) |
| AC-NV7 | A/B de 20 rondas en Linux | umbral L2 **1,24**, menos de 1,3: abierto para el usuario |
| AC-NV8 | N11 en Windows y Linux; comparación con pgvector | medido (L31) |

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `dece1a2a..c0f7eb2a` | risk, readability, reliability | aprobada | WARNING: el diagnóstico decía `sse2` fuera de x86-64, documentado; 2 SUGGESTION de documentación, corregidas (L5) | `review-b33877d50c44a28d` |
| `c0f7eb2a..d0a4cee2` | risk, resilience, reliability, readability | aprobada | WARNING: una norma calculada sin comprobar podía hacer fallar al worker, corregido; 4 SUGGESTION, corregidas (L9) | `review-ffc996f348c0e8f4` |
| `d0a4cee2..7b8415ae` | resilience, readability, reliability | aprobada | 2 WARNING corregidas (comprobación del worker; diferencial con fallos iguales); 3 SUGGESTION corregidas; 1 WARNING y 1 SUGGESTION descartadas con evidencia (L26) | `review-2089f3c2ef9421d2` |
| `7b8415ae..2192f381` | reliability, resilience | aprobada | WARNING respondida con una nueva corrida; 1 SUGGESTION descartada, 1 aceptada sin cambio (L27) | `review-5e7653cfea20fbb4` |
| `24d52987..9e9876fe` | risk, resilience, reliability | aprobada | 2 WARNING corregidas en `2c41371b`: los bytes guardados no contaban en la memoria del orden; el test de la unión no probaba que se volcara (L30) | `review-63edb9511ee326a6` |
| `9e9876fe..ca63af09` | resilience, reliability | aprobada | SUGGESTION descartada con evidencia: el conjunto de claves ya pasa por `Sorter::measure` (L30) | `review-8267d1af9c9c9f18` |
| `ca63af09..cfa66fe2` | readability | aprobada | WARNING corregida: las resoluciones citaban preguntas que no eran del informe (L33) | `review-4153846d52d80f2b` |

Sin revisión: `d0a4cee2..70237909` (`medium`, `under_budget`, L10), que entró en la revisión del tramo siguiente.

## Hallazgos repetidos

`review_patterns.py report --feature tables-vector-kernels` (28 hallazgos de esta ejecución en el catálogo):

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `weak-test-assertion` | 39 | 95 | RR1 |
| `untested-code-path` | 39 | 92 | RR2 |
| `misleading-name-or-wording` | 29 | 70 | RR6 |
| `stale-doc-after-change` | 28 | 41 | RR4 |
| `undocumented-rationale` | 27 | 54 | RR5 |
| `doc-claim-unsupported` | 25 | 38 | RR4 |
| `timing-dependent-test` | 22 | 31 | RR3 |
| `brittle-test-coupling` | 16 | 35 | RR1 |
| `limit-not-enforced` | 13 | 31 | RR10 |
| `magic-number-unnamed` | 13 | 22 | RR5 |
| `panic-on-unexpected-input` | 13 | 21 | RR8 |
| `error-swallowed-silently` | 12 | 22 | RR8 |
| `measurement-validity` | 11 | 12 | RR15 |
| `anonymous-tuple-or-parameter` | 10 | 18 | RR6 |
| `inconsistent-rule-in-parallel-paths` | 10 | 18 | RR7 |
| `input-validation-gap` | 9 | 11 | RR9 |
| `damage-not-detected` | 8 | 17 | RR12 |
| `dead-or-unused-code` | 8 | 9 | RR7 |
| `implementation-differs-from-spec` | 7 | 13 | RR16 |
| `contradicts-inherited-contract` | 7 | 10 | RR18 |

Todos los patrones tienen regla; no se propone ninguna nueva.

Dos se repitieron aunque su regla los cubre:
- **`inconsistent-rule-in-parallel-paths` (RR7):** la norma guardada se aplicó en la ruta de la tabla, pero no en la
  entrada de un índice, el orden volcado ni el conjunto de claves.
- **`damage-not-detected` (RR12):** el agregado de un plan se tragaba el daño.

Las dos son señal de que esas reglas podrían nombrar mejor las copias de filas (volcado, índices que cubren, conjuntos de
claves) como rutas paralelas.

## Tiempo

- Estimación: 10 a 16 h. Arranque real: 2026-12-14 08:54:04. Fin: 2026-12-14 22:42:39.
- **Activo desde el arranque: 13 h 48 min**, dentro de la estimación.
- Esperas por el usuario: 08:43:39–08:54:04 (10 min 25 s), la pregunta de estimación y arranque.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 1 min 43 s | 0 % | 1 |
| Plan (documento de ejecución) | 1 min 45 s | 0 % | 1 |
| Código y tests | 7 h 08 min | 52 % | 2 |
| Checks (fmt, clippy, suite de tests) | 49 min 52 s | 6 % | 1 |
| Revisión RDD | 5 h 09 min | 37 % | 4 |
| Correcciones de hallazgos | 39 min 14 s | 5 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **13 h 50 min** | **100 %** | **11** |

- Inicio: 2026-12-14 08:41:56 +00:00. Fin: 2026-12-14 22:42:39 +00:00.
- Arranque confirmado: 08:54:04. Activo desde el arranque: **13 h 48 min**; antes del arranque: 1 min 43 s.
- Esperas por el usuario (fuera del activo): 10 min 25 s.

En segundo plano (se solapa con las fases de arriba; no suma al activo), totales por fase: Checks 2 h 09 min,
Aceptación 14 h 42 min, Revisión RDD 49 min 40 s. Las tareas más largas fueron estas:

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | T5 NV10 loads A/B Windows 2 | 12:09:47 | 13:38:54 | 1 h 29 min |
| Aceptación | codex-R1 Linux final measurements | 17:29:41 | 19:32:32 | 2 h 02 min |
| Aceptación | codex-R1 Windows final measurements | 17:30:01 | 20:13:39 | 2 h 43 min |
| Aceptación | W36-W37 Windows 20 rounds | 20:14:10 | 21:50:49 | 1 h 36 min |
| Revisión RDD | codex-R1 | 16:14:48 | 16:41:07 | 26 min 19 s |
| Revisión RDD | codex-R2 | 22:16:59 | 22:39:14 | 22 min 15 s |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `c0f7eb2a` | feat(table): run the distance kernels with the widest instruction set at run time | T1 | 45 min 31 s | Exploración y mapa 1 min 43 s, Plan (documento de ejecución) 1 min 45 s, Código y tests 42 min 03 s |
| `86c029ac` | feat(table): use the stored cosine norm in distances and the vector index | T1, T2 | 1 h 36 min | Código y tests 1 h 34 min, Revisión RDD 1 min 35 s |
| `d0a4cee2` | feat(bench): add the cosine loads W40 and W41 and the instruction set line |  | 0 min 00 s |  |
| `70237909` | fix(table): check the computed cosine norm in the index worker too | T2 | 33 min 49 s | Código y tests 33 min 49 s |
| `f5d0c6a2` | test(table): add the AC-NV3 differential check against a store of the base | T2 | 3 min 41 s | Código y tests 3 min 41 s |
| `33bed1b8` | docs: annotate the PRDs and design doc 5 with the vector kernels | T2 | 3 min 51 s | Código y tests 3 min 51 s |
| `72193f58` | feat(bench): add the A/B of the distance instruction caps | T2 | 7 min 31 s | Código y tests 7 min 31 s |
| `401dcc4e` | feat(bench): pass example arguments through the instruction cap A/B | T2 | 1 h 32 min | Código y tests 1 h 32 min |
| `ac6ec5e1` | fix(table): inline the distance kernels into the dispatched closures | T2 | 7 min 11 s | Código y tests 7 min 11 s |
| `7084449b` | test(table): require an inlined closure for every dispatched kernel | T2 | 1 h 00 min | Código y tests 1 h 00 min |
| `7b8415ae` | docs: record the vector kernels measurements | T2 | 1 h 22 min | Código y tests 1 h 22 min |
| `2192f381` | fix(table): address the last slice review advisories | T2, RDD last slice | 6 min 28 s | Código y tests 0 min 19 s, Revisión RDD 6 min 09 s |
| `12f5191f` | docs: record the last slice reviews, coverage and AC-NV5 evidence | RDD last slice | 2 min 38 s | Revisión RDD 2 min 38 s |
| `24d52987` | docs: record the hardened differential run | RDD last slice | 0 min 24 s | Revisión RDD 0 min 24 s |
| `f48083b3` | fix(query): keep and check the stored cosine norm in every plan and copy | RDD last slice, codex-R1 | 1 h 08 min | Revisión RDD 29 min 01 s, Correcciones de hallazgos 39 min 05 s |
| `9e9876fe` | fix(bench): alternate the order of every pair of caps in the instruction A/B |  | 0 min 00 s |  |
| `2c41371b` | fix(query): count the stored bytes a copied row keeps in the sort's memory | codex-R1, RDD codex-R1 fixes | 5 min 14 s | Revisión RDD 5 min 05 s, Correcciones de hallazgos 0 min 09 s |
| `ca63af09` | docs: record the first Codex code review round and its fixes | RDD codex-R1 fixes | 0 min 21 s | Revisión RDD 0 min 21 s |
| `7edd6b67` | docs: record the measurements and checks after the first Codex code review round | RDD codex-R1 fixes, codex-R2 pre-checks | 4 h 48 min | Checks (fmt, clippy, suite de tests) 25 min 17 s, Revisión RDD 4 h 23 min |
| `cfa66fe2` | docs: record the second Codex code review round | codex-R2 pre-checks | 24 min 30 s | Checks (fmt, clippy, suite de tests) 24 min 30 s |
| `7f51d96c` | docs: quote the open product questions from the second Codex report | codex-R2 pre-checks, RDD last slice | 1 min 14 s | Checks (fmt, clippy, suite de tests) 0 min 05 s, Revisión RDD 1 min 09 s |
| — | después del último commit | RDD last slice | 0 min 05 s | Revisión RDD 0 min 05 s |
| **Total** | | | **13 h 50 min** | |

Lectura:
- **Mediciones:** casi todo el tiempo activo fue espera de mediciones en segundo plano.
- **«Código y tests»:** contiene las rondas de NV9 y N11 de T5 (L15–L25).
- **«Revisión RDD»:** contiene 4 h 23 min de las mediciones de L31. La fase en primer plano siguió marcada como revisión
  mientras se esperaban.
- **Lo que alargó la ejecución:** el arreglo de las clausuras sin expandir en línea, que obligó a medir de nuevo, y la
  ronda 1 de Codex, que reabrió T5.

## Informe de cambios (`c61a3109..7f51d96c`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 1.128 | 125 | 896 | 170 | 26 |
| `crates/krummi-bench` | 874 | 296 | 651 | 184 | 11 |
| `scripts` | 672 | 61 | 543 | 60 | 7 |
| `crates/krummi-query` | 592 | 0 | 503 | 54 | 1 |
| `docs` | 423 | 0 | — | — | 16 |
| `odd` | 400 | 0 | — | — | 2 |
| `README.md` | 20 | 4 | — | — | 1 |
| `.github` | 16 | 0 | 9 | 6 | 1 |
| **Total** | **4.125** | **486** | **2.602** | **474** | **65** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Aparte (lockfiles, generados o binarios): `Cargo.lock` (+61 −0).

## Resumen

Las distancias entre vectores ahora usan las instrucciones más anchas que tiene la CPU: SSE2, AVX2 o AVX-512. La
elección se hace una vez por proceso, da los mismos bits que antes y se puede limitar al compilar. Además, las búsquedas
y consultas de coseno dejan de recalcular la norma de cada fila: usan la que la columna guarda, y fallan con la clase de
daño si esa norma está corrupta. La carga de coseno (768 dimensiones, normalizada) mide el caso típico de RAG.

Con AVX2:
- el umbral de coseno rinde 1,55 veces;
- el umbral L2 rinde 1,24 veces, por debajo del objetivo de 1,3.

Frente a pgvector, el umbral de coseno tarda 25,87 ms contra 153,69.

## Decisiones tomadas sin preguntar

- **Dependencia:** `pulp` 0.22.3 para NV3. Se descartó `multiversion`, que expande bloques `unsafe` en el crate que lo
  usa (L3).
- **Filas sin norma guardada:** una fila copiada tras volcar un orden, o el valor por defecto de una columna añadida
  después, recalcula la norma con los mismos bits. El error de daño de una consulta no lleva página (L6).
  - Después de Codex R2, las copias de filas guardan la norma, así que el primer caso ya no recalcula.
- **Defecto de `f102db4e` (unión que pasaba su memoria):** corregido en el mismo commit que R2, porque estaba en la ruta
  que su test cubre (L30).
- **W36 en Windows:** se juzgó ruido de la máquina y no regresión, con la evidencia de L31.
- **Defecto anterior que Codex vio en la ronda 2:** no se corrigió en esta ejecución, porque queda fuera del PRD (ver
  Pendientes).

## Pendientes (no bloqueantes)

- **NV9, decidido (2026-12-15):** el umbral L2 rinde 1,24 veces con AVX2, y el PRD pide 1,3. El usuario lo cerró
  así: «Ciérralo con 1,24».
- **Tope por defecto, decidido (2026-12-15):** AVX-512 frente a AVX2 da 0,99 en W38 y en el umbral L2, 1,02 en W40 y
  1,09 en W41. El usuario mantuvo AVX-512: «Sí AVX-512 como tope por defecto».
- **Defecto anterior a este cambio:** un plan `project(distancia coseno) → sort → nearest → table_scan` devuelve
  distancias nulas cuando el orden se vuelca a disco.
  - Reproducido en `c61a3109`: la primera fila da `F64(0.164...)` en memoria y `Null` con un límite de 64 KiB.
  - No bloquea porque no viene de esta ejecución. Pide un arreglo aparte, en la disposición de columnas del plan
    (`query/tree.rs` y `query/bind_plan.rs`).
  - **Arreglado (2026-12-15), a pedido del usuario («Arreglalo»):** `00013932`, `21680947`, `0a616c40` y `f187d167`.
    Un orden encima de un `nearest` que se vuelca a disco guarda la columna vectorial de la tabla y no su copia, y
    sobre las filas de un agregado deja sus posiciones como están. Codex lo aprobó en la ronda 3
    ([aprobación](../../../docs/reviews/nearest-sort-spill/2026-12-15-code-03.md),
    [primer informe](../../../docs/reviews/nearest-sort-spill/2026-12-15-code.md),
    [resoluciones](../../../docs/reviews/nearest-sort-spill/2026-12-15-code-resolutions.md)).
- **Recall de W39:** cambia entre construcciones del índice con el mismo código (0,147 a 0,191). Es variación del
  entrenamiento, no de este cambio.
- **Recall del índice con embeddings reales (2026-12-15, pedido del usuario):** medir el recall del índice vectorial
  con embeddings reales. En W39, Krummi y pgvector aciertan casi lo mismo (recall@10 0,159 y 0,152), lo que apunta a los
  datos sintéticos y no al índice; con embeddings reales no está medido.

**Riesgo:** ítem 3, en código compartido por todas las consultas.
- Copias de filas: formato del volcado, conjunto de claves, memoria del orden.
- Cursor: comprobación de daño.

Cubierto por los tests de `stored_norm.rs` y por las revisiones RDD y de Codex.

## Limpieza manual

- **Linux:** los binarios del runner en `~/krummi-runner/ab/` (`nvk-base`, `nvk-head`, `nvk-final`).
- **Windows:** en `target/review-vector-kernels/`, los ejecutables y sondas de la revisión de Codex.
- **Ya borrado en este cierre:** las carpetas de compilación propias (`target/cap-*`, `target/t3`) y los almacenes
  temporales. Se conservan los informes de `work/nvk-win/` y `work/runner/`.
