# Consultas de una tabla (17.1) terminadas: verificadas, en su rama sin fusionar

Informe de cierre de `queries-single-table` (2026-11-28). Enfoque de ejecución: ODD.
Fuente de producto: [queries-single-table.prd.md](../../../docs/prd/krummi/queries/queries-single-table.prd.md) (padre:
[queries.prd.md](../../../docs/prd/krummi/queries/queries.prd.md); raíz: [krummi.prd.md](../../../docs/prd/krummi/krummi.prd.md)).
Documento de ejecución: [queries-single-table.md](queries-single-table.md).

Rama `feat/queries-single-table` del worktree `C:\wt\krummi-queries-single-table`, sin fusionar en `main` y sin subir.
Base: `403a3e5`. Último commit de código: `50edf03`; los posteriores solo añaden registros, informes del banco y este
informe.

## Resultado

- **Especificación:** el crate nuevo `krummi-query` (documentos `query/1`, `execution/1` y `store/1`, API fluida,
  validar sin ejecutar, reescribir, JSON Schemas) y el motor de consultas de `krummi::query` (enlace, tipos,
  normalización, planificador por coste con caché de planes, cursor por lotes, filtros de tres valores, sumas exactas,
  ordenación con top-k y desbordamiento a disco, presupuestos, cancelación y tiempo límite). Cada criterio AC-CU1 a
  AC-CU17 y AC-CS1 a AC-CS13, la parte de 17.1 de AC-CS14 y AC-CS17 tiene prueba o medición (tabla de cobertura).
  `cargo test --workspace --no-fail-fast` sobre `50edf03`, en Windows: 1.491 pasan, 0 fallan, 38 ignoradas.
  `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings` sin avisos.
- **Aceptación:** AC-CS12 en release: cada `f32` y 10⁸ `f64` escritos por Krummi se leen igual (14 min 59 s; tras el
  arreglo de `-0`, cada `f32` otra vez, 760 s). AC-CS1: 10.000 consultas generadas, cada alternativa del planificador
  da las filas del recorrido completo. AC-CS3: 100.000 documentos mutados, ninguno entra en pánico. Banco completo
  con `--solo-krummi-voron` en Windows y Linux, y la comparación con SQLite (sección Medición).
- **Revisiones:** RDD en cada tramo (tabla RDD). Revisión cruzada de Codex del rango completo, tres rondas:
  [2026-11-28-code.md](../../../docs/reviews/queries-single-table/2026-11-28-code.md) pidió cambios (R1–R7, dos
  bloqueantes); [2026-11-28-code-02.md](../../../docs/reviews/queries-single-table/2026-11-28-code-02.md) dio por
  resueltos R1, R3, R4, R5 y R7, mantuvo R2 y R6 y añadió R8;
  [2026-11-28-code-03.md](../../../docs/reviews/queries-single-table/2026-11-28-code-03.md): «Approved for the requested
  follow-up scope». Esa ronda terminó con estado `violation` del wrapper por una marca del registro de fases que
  escribió Claude durante la revisión; el usuario aceptó la aprobación («acepta», L20). Resoluciones en
  [2026-11-28-code-resolutions.md](../../../docs/reviews/queries-single-table/2026-11-28-code-resolutions.md).
- **Hallazgos corregidos por el camino:**
  - De las pruebas: un nodo roto daba un `unused_param` falso (L9); la comprobación tras planificar fallaba con un
    tiempo límite ya vencido sin haber esperado una muestra (L9); `-0` se escribía `-0.0` (`1911afd`, encontrado por la
    prueba de cada `f32`).
  - De RDD: la API fluida perdía `sort`, `limit` o `project` junto a un agregado (CRITICAL, `29d6a0d`), además de
    los avisos de cada tramo (L6–L22).
  - De Codex: la proyección implícita no fijaba sus columnas (R1), la ordenación reservaba memoria antes de admitir la
    fila (R2) y copiaba valores que debían apuntar al motor (R3), un índice no cubierto contaba la mitad de las filas
    examinadas (R4), una tabla enlazada sustituida por un árbol daba otra clase de error (R5), la ordenación movía más
    de 1.024 filas sin comprobar la cancelación (R6), la API fluida no numeraba las constantes en el orden dado (R7) y
    el arreglo de R1 invalidaba instantáneas anteriores (R8).
  - De la medición: el coste fijo de cada ejecución (copia del esquema, nombres y columnas del resultado), quitado en
    `524a6fc`.

## Cobertura de los criterios de aceptación

| Criterio | Prueba o comprobación | Resultado |
|---|---|---|
| AC-CU1, AC-CS2 | `documents.rs`, `agents.rs` (documentos de referencia, API fluida byte a byte, numeración) | PASS |
| AC-CU2, AC-CS12 | `value_forms.rs` (formas de valores e idas y vueltas; cada `f32` y 10⁸ `f64` en release, ignoradas por defecto) | PASS |
| AC-CU3, AC-CU14, AC-CS14 (17.1) | `agents.rs` (`store/1`, validar, JSON Schemas con el validador de `tests/support/schema.rs`) | PASS |
| AC-CU4–AC-CU7, AC-CS8 | `semantics.rs` (modelo de referencia), `smoke.rs`, `execution.rs` | PASS |
| AC-CU8, AC-CU13 | `spill.rs`, `sort_rows.rs` | PASS |
| AC-CU9, AC-CS7 | `codes.rs` (cada código de documento no válido, versiones del lector) | PASS |
| AC-CU10, AC-CS4, AC-CS11, AC-CS13 | `statements.rs` (tabla de invalidación, confirmación diferida perdida en una caída, proyección implícita) | PASS |
| AC-CU11, AC-CU12, AC-CU17, AC-CS5 | `execution.rs`, `sort_rows.rs`, `planner.rs` (filas examinadas por índice) | PASS |
| AC-CU15, AC-CS1 | `planner.rs`, `random_plans.rs` (10.000 consultas, semilla 17) | PASS |
| AC-CU16, AC-CS17 | `krummi-bench` (`tests/run.rs`, `worker::tables`); banco completo en Windows y Linux | Las cargas aparecen con su razón; W33 y W34 no llegan a 0,80 en ninguno de los dos, W35 llega en Linux (0,80) y no en Windows (0,79) |
| AC-CS3 | `fuzz.rs` (100.000 casos) | PASS |
| AC-CS6 | `execution.rs`, `spill.rs`, `allocations.rs` (asignador que cuenta las reservas) | PASS |
| AC-CS9 | `dependencies.rs`, `crates/krummi/tests/bench_dependencies.rs` | PASS |
| AC-CS10 | `compile.rs` (trybuild), `sort_rows.rs` (punteros de una ordenación en memoria) | PASS, con la salvedad de Pendiente |

## Medición

- **Banco completo con `--solo-krummi-voron`** (AC-CS17, AC-CU16):
  - Linux, `4d2b255`: [2026-11-28-linux-queries.md](../../../docs/benchmark/2026-11-28-linux-queries.md). Krummi cumple
    33 de 35 umbrales. W33 `consulta-lecturas` 0,46 y W34 `consulta-intervalos` 0,25 incumplen; W35
    `consulta-intervalos-de-indice` 0,80 cumple.
  - Windows, `30a65b1` (el mismo código): [2026-11-28-windows-queries.md](../../../docs/benchmark/2026-11-28-windows-queries.md).
    28 de 35. W33 0,33, W34 0,21 y W35 0,79 incumplen; también `carga-al-azar`, `carga-masiva`, `reutilizacion` (0,74)
    y `multivalor-carga` (0,65). Frente al informe de Windows del 2026-11-18, las cifras de Krummi en esas cuatro son
    iguales con un margen del 5 % salvo `multivalor-carga` (−17 %), mientras que las de Voron subieron entre un 41 % y
    un 55 %; la rama no cambia `krummi-tree` ni `krummi-tx` y en Linux cumplen (L21).
  - K13: un umbral incumplido no bloquea el cierre; las dos órdenes terminan con 1.
- **Sobrecoste fuera del banco** (`query_overhead`, 1.000.000 de filas, razón de la consulta a su operación directa;
  L14): W33/W26 0,32 en Windows y 0,47 en Linux; W34/W27 0,22 y 0,22; W35/W32 0,77 y 0,78. El perfil (L13) sitúa el
  resto en leer cada columna por separado (44 % en W34), en volver a evaluar el filtro que el intervalo ya acota (13 %)
  y en construir rangos y fuentes en cada ejecución (W33).
- **Comparación con SQLite** (CU22, sin umbral; sentencias preparadas y WAL, 1.000.000 de filas, filas leídas por
  segundo, Krummi / SQLite, Windows y Linux): `consulta-lecturas` 2,59 y 1,61; `consulta-intervalos` 1,80 y 1,28;
  `consulta-intervalos-de-indice` 8,04 y 2,95; `intervalo-de-n-por-ts-descendente` 66,16 y 23,56 (L14).

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `403a3e5..930efe2` (T1) | riesgo, legibilidad, fiabilidad | aprobado | avisos: copia del error propio en `QueryError::engine`, constructor de `malformed_json` sin ruta, pruebas de un solo código; corregidos en `692872c` | `review-bc0d6f2a7de5500f` |
| `930efe2..98d2e68` (motor) | las cuatro | aprobado | avisos: lista de `in` normalizada una vez para dos intercalaciones, comentarios y mensajes, presupuestos duplicados (corregidos); `CloseError` aceptado; empates de ordenación descartados (CS7) | `review-2a388c4a1d420579` |
| `98d2e68..f38bf0e` (documentos) | las cuatro | aprobado | avisos: miembros duplicados cuadráticos, `execute` perdía los límites del llamador, nombres y comentarios (corregidos) | `review-8a999f0af0015936` |
| `f38bf0e..5850284` (planificador) | las cuatro | aprobado | avisos: memoria de la unión, presupuesto de planificación, comentarios, pruebas (corregidos en `a34f7ba`); memoria de unión e intersección aceptada (CS8) | `review-9d5d5846bae64bb2` |
| `5850284..503d308` (desbordamiento) | las cuatro | aprobado | avisos: disparo del desbordamiento, búferes de la mezcla, formato repetido, coste de caminos sin estimar (corregidos en `c2ba013`); `set_args` aceptado | `review-38ee3585cce28fd8` |
| `503d308..83a3700` | resiliencia, legibilidad, fiabilidad | aprobado | avisos: desbordamiento bajo un operador con memoria, vías de la mezcla, comentarios (corregidos); muestra de otro hilo aceptada | `review-856ce87f2dbf02fb` |
| `83a3700..9730523` (T9) | riesgo, legibilidad, fiabilidad | corrección exigida, después aprobado | CRITICAL ×2: la API fluida perdía `sort`, `limit` o `project` con un agregado; corrección acotada en `29d6a0d`, validada; avisos corregidos en `354d9a3` | `review-dc1a2e82ca81d755` |
| `29d6a0d..2a93616` | las cuatro | parado: `lens_context_budget_exceeded` | partido en los tres tramos siguientes | `review-36515207714e4a37` |
| `3bbffdc..2a93616` | las cuatro | aprobado | avisos: nombre del índice en dos pasos, prueba de asignaciones, margen de 32 veces (corregidos en `4ff53c8`); registrador de fallos global descartado (es por hilo) | `review-136b60bbc96dfe9a` |
| `29d6a0d..1911afd` | riesgo, legibilidad, fiabilidad | aprobado | avisos: presupuestos de `read_value`, marcador `SCALARS`, mensaje de `constants!`, modelo con `ge` por defecto (corregidos en `a28ace6`); gancho de versión descartado (es por hilo) | `review-091aeb52cb84a5d9` |
| `1911afd..3bbffdc` | las cuatro | aprobado | avisos: nombre `voron` de la referencia, nota de la columna del informe, posiciones de columnas, argumentos de más (corregidos en `a28ace6`); desempate de `ts` y diagnósticos de trybuild aceptados | `review-a05767c968f0b0a2` |
| `2a93616..42085b7` | legibilidad, fiabilidad | aprobado | avisos: salto de línea de la nota, comentario de dos constantes, prueba del tamaño de `read_value`, rechazo de argumentos (corregidos en `5984470`) | `review-131dfbf6cce5fe80` |
| `42085b7..0bff4e8` | legibilidad, fiabilidad | aprobado | sugerencias aceptadas: `1 << 20` fija el valor del PRD; los ejemplos del banco no tienen pruebas | `review-0ff2e3a38e72e861` |
| `5107813..341a975` (ronda 1 de Codex) | las cuatro | aprobado | avisos: copias transitorias de la ordenación, dos disposiciones de `RawRow::Owned`, recorrido duplicado y centinela de la API fluida, prueba del agregado (corregidos en `afb010d` y `45c100b`); contabilidad tras un `cut` fallido descartada (un cursor fallido no se reanuda) | `review-830f1fc443727a5b` |
| `341a975..dd20541` | las cuatro | aprobado | avisos dejados abiertos para cortar la cadena: top-k ordena todo antes de truncar, el hueco auxiliar en el coste de cada fila, pruebas de préstamo por mayoría (Pendiente) | `review-c8a49a2ca0afba80` |
| `dd20541..cc520d0` (ronda 2 de Codex y último tramo) | las cuatro | aprobado | solo sugerencias, dejadas tal cual (L22) | `review-eac3c74b9bb3f337` |

Las evaluaciones sin revisión: ninguna; cada tramo `under_budget` se revisó igualmente por la regla de cierre.

## Tiempo

- Estimación: entre 24 h y 40 h. Arranque confirmado: 2026-11-28 15:51:19 UTC. Fin de la verificación: 2026-11-28
  21:48:55 UTC.
- **Duración activa desde el arranque: 5 h 57 min**, frente a la estimación: alrededor de una cuarta parte de su
  extremo inferior. Las fases más largas fueron la revisión RDD y las rondas de Codex (2 h 43 min, que incluyen las
  esperas a los revisores y al worker de la ordenación) y el código con sus pruebas (1 h 20 min).
- Esperas por el usuario: 15:45:07–15:51:19 (la pregunta del runner de Linux). Las tres preguntas del final (cuánto
  faltaba, la descarga de RavenDB y si aceptar la ronda 3 de Codex) no se registraron como esperas en el registro de
  fases, así que su tiempo cuenta como activo.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 5 min 31 s | 2 % | 1 |
| Plan (documento de ejecución) | 3 min 41 s | 1 % | 1 |
| Código y tests | 1 h 20 min | 22 % | 3 |
| Checks (fmt, clippy, suite de tests) | 15 min 33 s | 4 % | 1 |
| Aceptación | 16 min 07 s | 4 % | 1 |
| Revisión RDD | 2 h 43 min | 45 % | 5 |
| Correcciones de hallazgos | 45 min 29 s | 13 % | 3 |
| Documentación | 32 min 38 s | 9 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **6 h 03 min** | **100 %** | **17** |

- Inicio: 2026-11-28 15:39:36 +00:00. Fin: 2026-11-28 21:48:55 +00:00.
- Arranque confirmado: 15:51:19. Activo desde el arranque: **5 h 57 min** (compárese con la estimación); antes del arranque: 5 min 31 s.
- Esperas por el usuario (fuera del activo): 6 min 12 s.
  - 15:45:07–15:51:19 (6 min 12 s): linux runner question

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Revisión RDD | RDD f38bf0e..5850284 | 17:01:46 | 17:04:19 | 2 min 33 s |
| Revisión RDD | RDD 5850284..503d308 | 17:14:42 | 17:16:19 | 1 min 37 s |
| Revisión RDD | RDD 503d308..83a3700 | 17:22:44 | 17:23:57 | 1 min 13 s |
| Revisión RDD | RDD 83a3700..9730523 | 17:31:48 | 17:33:28 | 1 min 40 s |
| Aceptación | AC-CS12 every f32 and 1e8 f64 (release) | 17:39:39 | 17:54:38 | 14 min 59 s |
| Revisión RDD | RDD 29d6a0d..8a2589c | 17:57:02 | 17:57:14 | 0 min 12 s |
| Aceptación | AC-CS12 every f32 (release, after the -0 fix) | 17:55:21 | 18:08:51 | 13 min 30 s |
| Aceptación | Linux bench full --solo-krummi-voron c2663c9 | 18:31:03 | 18:31:24 | 0 min 21 s |
| Aceptación | Linux query_overhead and sqlite_compare --completa c2663c9 | 18:32:17 | 18:32:48 | 0 min 31 s |
| Aceptación | Linux query_overhead and sqlite_compare --completa c2663c9 (retry) | 18:33:05 | 18:38:30 | 5 min 25 s |
| Aceptación | Windows query_overhead and sqlite_compare --completa c2663c9 | 18:32:02 | 18:47:01 | 14 min 59 s |
| Revisión RDD | RDD 29d6a0d..2a93616 | 18:49:54 | 18:50:01 | 0 min 07 s |
| Revisión RDD | RDD 3bbffdc..2a93616 | 18:51:17 | 18:54:19 | 3 min 02 s |
| Checks (fmt, clippy, suite de tests) | cargo test --workspace 2a93616 | 18:49:59 | 19:04:45 | 14 min 46 s |
| Revisión RDD | RDD 29d6a0d..1911afd | 19:05:40 | 19:06:40 | 1 min 00 s |
| Revisión RDD | RDD 1911afd..3bbffdc | 19:06:54 | 19:08:01 | 1 min 07 s |
| Checks (fmt, clippy, suite de tests) | cargo test --workspace 0bff4e8 | 19:17:10 | 19:32:24 | 15 min 14 s |
| Revisión RDD | codex-R1 | 19:32:41 | 19:44:43 | 12 min 02 s |
| Revisión RDD | RDD 5107813..HEAD (Codex R1 fixes) | 20:04:38 | 20:07:22 | 2 min 44 s |
| Checks (fmt, clippy, suite de tests) | cargo test --workspace ae00f8b | 20:23:03 | 20:31:32 | 8 min 29 s |
| Checks (fmt, clippy, suite de tests) | cargo test --workspace a7a6688 | 20:32:24 | 20:41:29 | 9 min 05 s |
| Revisión RDD | codex-R2 | 20:41:44 | 20:47:49 | 6 min 05 s |
| Checks (fmt, clippy, suite de tests) | cargo test --workspace 50edf03 | 20:58:33 | 21:11:29 | 12 min 56 s |
| Revisión RDD | codex-R3 | 21:11:45 | 21:11:46 | 0 min 01 s |
| Revisión RDD | codex-R3 (retry) | 21:11:59 | 21:18:00 | 6 min 01 s |
| Aceptación | Linux bench full --solo-krummi-voron 4d2b255 | 21:17:01 | 21:28:53 | 11 min 52 s |
| Aceptación | Windows bench full --solo-krummi-voron 30a65b1 | 21:23:58 | 21:46:53 | 22 min 55 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **1 h 00 min** |
| **Aceptación (total)** | | | | **1 h 24 min** |
| **Revisión RDD (total)** | | | | **39 min 24 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `930efe21` | feat(errors): add the query error classes and the query error object | T1 | 14 min 50 s | Exploración y mapa 5 min 31 s, Plan (documento de ejecución) 3 min 41 s, Código y tests 5 min 38 s |
| `98d2e68b` | feat(queries): add the typed query, binding, normalization and execution | T1 | 37 min 51 s | Código y tests 37 min 51 s |
| `f38bf0e7` | feat(queries): add the krummi-query crate with the query and execution documents |  | 0 min 00 s |  |
| `692872ce` | fix(queries): address the review advisories of the first slices | T1, T1-T3 slice, RDD advisories T1-T3 | 12 min 59 s | Código y tests 0 min 17 s, Revisión RDD 8 min 28 s, Correcciones de hallazgos 4 min 14 s |
| `58502842` | feat(queries): plan by cost over the primary key, the indexes and their entries | RDD advisories T1-T3 | 9 min 48 s | Correcciones de hallazgos 9 min 48 s |
| `a34f7ba8` | fix(queries): bound the planning work per estimate and address the planner review | RDD advisories T1-T3 | 6 min 14 s | Correcciones de hallazgos 6 min 14 s |
| `503d3086` | feat(queries): spill the sort of an execution to its own checked files | RDD advisories T1-T3 | 7 min 02 s | Correcciones de hallazgos 7 min 02 s |
| `c2ba0133` | fix(queries): address the spill review and two defects the execution tests found | RDD advisories T1-T3 | 7 min 58 s | Correcciones de hallazgos 7 min 58 s |
| `83a3700d` | test(queries): the cursor, budgets, cancellation and statements across catalogs |  | 0 min 00 s |  |
| `97305233` | feat(queries): add the fluent API, the description of the store and the JSON Schemas | RDD advisories T1-T3, T9 | 8 min 46 s | Código y tests 8 min 33 s, Correcciones de hallazgos 0 min 13 s |
| `29d6a0dc` | fix(queries): write a sort, limit or projection with an aggregate as built in the fluent API | T9 | 4 min 33 s | Código y tests 4 min 33 s |
| `354d9a37` | fix(queries): address the advisories of the fluent API review | T9 | 4 min 03 s | Código y tests 4 min 03 s |
| `969b7399` | test(queries): the forms of values and their round trips (AC-CU2, AC-CS12) |  | 0 min 00 s |  |
| `36dde784` | test(queries): every code of an invalid document, the reader's versions and the dependency list | T9 | 6 min 35 s | Código y tests 6 min 35 s |
| `c5468925` | test(queries): filters, sorts, windows and aggregates against a reference model | T9 | 2 min 21 s | Código y tests 2 min 21 s |
| `1911afd5` | fix(queries): write -0 as 0, as Krummi's form of floats has no -0 | T9 | 7 min 22 s | Código y tests 7 min 22 s |
| `cfebd053` | test(queries): values and cursors borrow their transaction, and mutated documents never panic | T9 | 0 min 31 s | Código y tests 0 min 31 s |
| `7fa9eb99` | docs(queries): add the queries guide and the new errors, options and closing | T9, T12 | 8 min 05 s | Código y tests 0 min 27 s, Documentación 7 min 38 s |
| `3bbffdcf` | feat(bench): add the query loads W33 to W35 and the SQLite comparison | T12 | 1 min 25 s | Documentación 1 min 25 s |
| `524a6fc1` | perf(queries): plan without copying the schema, names or result at each execution | T12, T11 per-execution overhead | 23 min 48 s | Correcciones de hallazgos 0 min 13 s, Documentación 23 min 35 s |
| `c2663c97` | test(bench): measure the queries' overhead against their direct operations outside the benchmark | T11 per-execution overhead | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `ff044d75` | test(queries): count what failing budgets allocate and lose a deferred commit in a crash | T11 per-execution overhead, T11 measurements, T5 T8 AC-CS6 allocator, AC-CS4 lost commit | 19 min 26 s | Código y tests 2 min 16 s, Aceptación 16 min 07 s, Correcciones de hallazgos 1 min 03 s |
| `2a93616c` | docs(queries): record the measurements and the closed acceptance cases in the execution log | T5 T8 AC-CS6 allocator, AC-CS4 lost commit | 0 min 19 s | Código y tests 0 min 19 s |
| `4ff53c82` | refactor(queries): name a keyed path's index where the path is built, and clear up the allocation test | T5 T8 AC-CS6 allocator, AC-CS4 lost commit, T13 last slice | 15 min 34 s | Código y tests 0 min 09 s, Revisión RDD 15 min 25 s |
| `a28ace69` | fix(queries): address the advisories of the last slice's reviews | T13 last slice, T13 review advisories | 8 min 13 s | Revisión RDD 2 min 59 s, Correcciones de hallazgos 5 min 14 s |
| `42085b77` | docs(queries): record the reviews of the last slice | T13 review advisories | 0 min 17 s | Correcciones de hallazgos 0 min 17 s |
| `59844704` | test(queries): read_value's size budget, and small clean-ups of the bench | T13 review advisories | 2 min 22 s | Correcciones de hallazgos 2 min 22 s |
| `0bff4e86` | docs(queries): record the review of the fixes |  | 0 min 00 s |  |
| `51078137` | docs(queries): record the final checks | T13 review advisories, T13 final checks | 16 min 23 s | Checks (fmt, clippy, suite de tests) 15 min 33 s, Correcciones de hallazgos 0 min 50 s |
| `5fdc04f5` | fix(queries): pin every column of an implicit projection, and a bound table replaced by a tree is a different schema | T13 Codex | 19 min 31 s | Revisión RDD 19 min 31 s |
| `5c843fa8` | fix(queries): count an index entry and its row as two rows examined |  | 0 min 00 s |  |
| `f5a86450` | fix(queries): number the fluent API's constants in the order they are given | T13 Codex | 0 min 01 s | Revisión RDD 0 min 01 s |
| `06860d69` | fix(queries): admit a sorted row before allocating it, keep in-memory rows borrowed and check while sorting | T13 Codex | 11 min 48 s | Revisión RDD 11 min 48 s |
| `341a975e` | docs(reviews): add the Codex code review of the single-table queries and its resolutions | T13 Codex | 0 min 32 s | Revisión RDD 0 min 32 s |
| `afb010d8` | refactor(queries): tag the fluent API's numbered calls, and test an aggregate built after a limit | T13 Codex | 4 min 14 s | Revisión RDD 4 min 14 s |
| `45c100be` | fix(queries): sort kept rows in place with one admitted scratch buffer, and give aggregate rows their own variant | T13 Codex | 12 min 52 s | Revisión RDD 12 min 52 s |
| `dd20541d` | docs(queries): record the first Codex round and its fixes | T13 Codex | 0 min 18 s | Revisión RDD 0 min 18 s |
| `ae00f8ba` | docs(queries): record the review of the sort's advisory fixes | T13 Codex | 1 min 06 s | Revisión RDD 1 min 06 s |
| `a7a66887` | test(bench): count W35's index entries with their rows as rows examined | T13 Codex R2 | 9 min 20 s | Revisión RDD 9 min 20 s |
| `e607d879` | docs(reviews): record the checks before the Codex follow-up | T13 Codex R2 | 9 min 28 s | Revisión RDD 9 min 28 s |
| `1af3283f` | fix(queries): check the identities a statement pinned when prepared, not those of its latest binding | T13 Codex R2 | 7 min 28 s | Revisión RDD 7 min 28 s |
| `50edf032` | fix(queries): measure index entries without copying their texts, and check before each run a sort orders | T13 Codex R2 | 9 min 05 s | Revisión RDD 9 min 05 s |
| `4d2b2559` | docs(reviews): record the second Codex round and its fixes | T13 Codex R2 | 13 min 28 s | Revisión RDD 13 min 28 s |
| `30a65b13` | docs(reviews): record the third Codex round, approved | T13 Codex R2 | 12 min 06 s | Revisión RDD 12 min 06 s |
| `cc520d02` | docs(bench): add the full benchmark reports with the query loads on Windows and Linux | T13 Codex R2 | 23 min 33 s | Revisión RDD 23 min 33 s |
| `b0b61f08` | docs(queries): record the review of the last slice | T13 Codex R2, T13 last slice | 1 min 30 s | Revisión RDD 1 min 30 s |
| — | después del último commit | T13 last slice | 0 min 01 s | Revisión RDD 0 min 01 s |
| **Total** | | | **6 h 03 min** | |

La revisión domina porque cada tramo pasó por RDD, tres de ellos partidos por el presupuesto de contexto del revisor, y
porque las rondas de Codex encadenaron dos tandas de correcciones de la ordenación.

## Informe de cambios (`403a3e5..HEAD`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 9.879 | 0 | 8.856 | 505 | 34 |
| `crates/krummi` | 6.757 | 37 | 5.693 | 633 | 29 |
| `crates/krummi-bench` | 1.057 | 108 | 856 | 150 | 10 |
| `docs` | 1.081 | 11 | — | — | 12 |
| `crates/krummi-pager` | 779 | 96 | 577 | 147 | 6 |
| `odd` | 346 | 0 | — | — | 2 |
| `Cargo.toml` | 1 | 1 | 1 | 0 | 1 |
| `README.md` | 1 | 0 | — | — | 1 |
| **Total** | **19.901** | **253** | **15.983** | **1.435** | **95** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Aparte (lockfiles, generados o binarios): `Cargo.lock` (+89 −0)

No hubo previsión de líneas: el documento de ejecución no la registró.

## Resumen

Krummi tiene consultas sobre una tabla. Una aplicación las escribe como documento JSON o con la API fluida de Rust,
las prepara una vez y las ejecuta en cualquier transacción con sus valores: filtros con la lógica de tres valores,
ordenación, límite, proyección y agregados con sumas exactas, leídos por lotes con un cursor que toma prestada su
transacción. El planificador elige por coste entre el recorrido completo, la clave primaria, cada índice y sus entradas,
la unión de un `or` y la intersección de un `and`, y guarda el plan en una caché del almacén por la forma de la
consulta. Cada ejecución tiene presupuestos de memoria, desbordamiento, filas examinadas y tiempo, y se puede cancelar;
una ordenación que pasa su memoria desborda a archivos propios y comprobados. Las sentencias siguen la tabla de
invalidación del PRD padre. Los errores son objetos con clase, código, ruta y valores esperado y encontrado. Las
decisiones técnicas más visibles: serde solo en `krummi-query` (CS11); el motor en `krummi::query`, sin JSON; los
archivos de ordenación del Pager, por ordenación y con suma de comprobación por bloque, compartidos con la creación de
índices.

## Decisiones tomadas sin preguntar

- El techo de anidación de 128 de `serde_json` cuenta el valor más interno: 127 contenedores se leen y 128 fallan con
  `too_deep` (L5).
- Una suma o media exactamente cero es `+0.0`, y el ejecutor normaliza `-0` y NaN de los agregados de coma flotante
  (L4).
- `Store::close` devuelve `CloseError` con el almacén cuando quedan sentencias o valores vivos (aviso de RDD aceptado,
  L6).
- La memoria de unión e intersección cuenta sus conjuntos de claves; lo que cuenta como memoria de una ejecución lo
  deja el PRD a la implementación (CS8, L7).
- En la proyección implícita, el `bind` de un documento debe contener al menos las columnas que nombra; las demás
  fijadas se comprueban al enlazar, y una columna añadida después vuelve a enlazar y aparece (R1, L17).
- El hueco del búfer auxiliar de la ordenación se cuenta en el coste de cada fila, para que ni un desbordamiento ni un
  corte de top-k pasen el presupuesto al ordenar (L17).
- El sobrecoste de las consultas no llega al umbral; por K13 queda para un cambio aparte en lugar de seguir
  optimizando dentro de esta ejecución (L13).

## Pendiente (no bloquea)

- **W33 y W34 no llegan a 0,80** en ninguno de los dos sistemas, ni W35 en Windows (0,79). K13 lo admite al cierre;
  queda como cambio aparte, con el perfil de L13 como punto de partida: leer las columnas de una fila de una vez y no
  volver a evaluar el filtro cuando el intervalo es exacto (lo que exige demostrar la exactitud de cada conversión
  entre tipos de una familia y de los nulos de los índices).
- **Variación de la referencia en Windows:** `carga-al-azar`, `carga-masiva`, `reutilizacion` y `multivalor-carga`
  incumplen porque Voron midió entre un 41 % y un 55 % más que el 2026-11-18; Krummi midió lo mismo salvo
  `multivalor-carga` (−17 %), que conviene volver a medir. No lo causa esta rama (no cambia `krummi-tree` ni
  `krummi-tx`; en Linux cumplen).
- **Direcciones de un recorrido de almacén temporal:** con otras pruebas en marcha, un recorrido sin ordenar entrega a
  veces hojas enteras (37 filas) en otras direcciones que `get_row`; lo observó el worker de la ordenación y está fuera
  de este cambio. Las pruebas de préstamo de la ordenación exigen que más de la mitad de las filas compartan la
  dirección (la versión que copiaba daba 0). Queda por investigar si es una página servida desde un búfer del motor.
- **Avisos de RDD aceptados sin cambio** (L18, L22): top-k ordena todas las filas guardadas antes de truncar (latencia);
  el hueco auxiliar en el coste hace desbordar antes cerca del presupuesto; nombres de tipos internos (`pinned` como
  tupla, un `bool` de copia o préstamo) y ganchos de prueba que se reinician en `Control::new`; la cadencia de las
  comprobaciones se prueba con las filas movidas, no con las examinadas y movidas juntas.
- **Sin prueba automática:** el rechazo de argumentos de más de `sqlite_compare` (comprobado a mano, L15), la
  contabilidad de la memoria de la unión y el disparo del desbordamiento por la memoria de toda la ejecución (L8,
  L12).
- **Un filtro sobre la columna `ci` o `ci_ai` de un índice que cubre la consulta** lee una copia del texto fila a
  fila al evaluar el predicado; está fuera de los hallazgos (no es una reserva previa a una comprobación de
  presupuesto).

**Riesgo:** ítem 3 (contratos que otros consumen: `Store::close` devuelve `CloseError`, `StoreOptions` gana
`queries`, `ErrorKind` gana tres clases y `Error` la variante `Query`; todos pedidos por el PRD) e ítem 4 (orden de las
comprobaciones de cancelación y tiempo dentro de la ordenación), cubiertos por RDD en cada tramo y por las tres rondas
de Codex.

## Limpieza manual

- `work/ravendb-7.2.7` (fuentes de RavenDB 7.2.7, ignoradas por git) y `~/krummi-runner/deps/ravendb-7.2.7` en la
  máquina Linux (331 MB): se pueden conservar para próximas ejecuciones del banco o borrar.
- `work/bench`, `work/qo`, `work/qo-full`, `work/sq-full`, `work/prof.json.gz` y los registros `work/*.txt` y
  `work/*.log` de esta ejecución.
