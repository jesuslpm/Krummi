# Planes y explicación de consultas: planes ejecutables, explicación, ejecución acotada, comparación, contadores y registros

Informe de cierre de `queries-plans-explain` (2026-12-06; reabierto el 2026-12-07 para T10, la decisión del usuario
sobre la Q1, y de nuevo ese día para T11 a T13, los dos pendientes que pidió el usuario). Enfoque de ejecución: ODD.
Origen: [queries-plans-explain.prd.md](../../../docs/prd/krummi/queries/queries-plans-explain.prd.md) (17.2, v1.2).
Documento de ejecución: [queries-plans-explain.md](queries-plans-explain.md).

En la rama `feat/queries-plans-explain`, último commit de código `48cc57e2`. Sin fusionar y sin publicar.

## Resultado

- **Segunda reapertura (T11 a T13, PRD v1.2):** el presupuesto `in_list` se llama `max_lookup_points` (PE26, cambio
  limpio: `in_list` falla como miembro desconocido de `limits`, `e150ea1d`); explicar falla con `too_deep`, antes de
  ejecutar nada, cuando la explicación pasaría el techo de anidación JSON (PE27, R1 de Codex sobre el PRD, `530b6a57` y
  `1fc880f0`); y la falla intermitente de `ac_v8` no se reprodujo en 90 corridas, así que su próxima falla dirá en qué
  llamada, hilo y pila saltó la falla inyectada (`3bb822fe`). Suite completa a `3bb822fe`: 1.690 pasan, 0 fallan, 38
  ignorados; con `test-hooks`, 906 pasan; fmt y clippy limpios.
- **Especificación:** S1 a S12 entregados (T1 a T8, y T10 para la Q1), cada criterio AC-PE1 a AC-PE19 con su test
  (tabla siguiente). Suite completa a `450119cb` (código final): 1.688 pasan, 0 fallan, 38 ignorados; con `test-hooks`
  en `krummi`, 906 pasan; fmt y clippy limpios. Una primera corrida falló un test de `main` que esta rama no toca
  (falla intermitente, ver *Pendiente*); la repetición con `--no-fail-fast` pasó entera.
- **Aceptación (AC-PE16, PE25):** con 20 rondas alternadas en Linux contra `main` `6385e995`, sin receptor:

  | Carga | Rama ÷ `main` | Plan explicado ÷ su consulta |
  |---|---|---|
  | W23–W32 | 0,963 a 0,997 (W23 0,978, W24 0,993, W25 0,963, W26 0,986, W27 0,970, W28 0,996, W29 0,997, W30 0,989, W31 0,969, W32 0,986) | — |
  | W33 | **0,984** (antes del arreglo, 0,904) | **0,984** (antes, 0,942) |
  | W34 | 0,987 | 0,986 |
  | W35 | 0,983 | 0,996 |

  W23–W32 son de `1146bea3` (`work/runner/20261206T145252.295Z-1146bea34908-run`); desde entonces su código solo cambió
  por un thread local más barato de los contadores y un `#[inline]`. W33–W35 y los planes son del código final de
  producción `8a4c7366` (`work/runner/20261206T193113.260Z-8a4c7366e9e0-run`). Todas llegan a 0,95. Frente a Voron (K7):
  no se volvió a ejecutar; Voron no cambia, así que la razón Krummi ÷ Voron de cada carga se mueve por el factor rama ÷
  `main` de la tabla (K13: un umbral frente a Voron no impide cerrar). Windows: la medición A/B de `d0f4de39` se detuvo
  antes de escribir su informe porque el código iba a cambiar; la comprobación del writer sobre el arreglo dio W33 0,964
  de `main` y el plan 0,980 de su consulta (10 rondas, orientativa). Comparación con SQLite de CU22 (`63e598d2`,
  sentencias preparadas y WAL, 1.000.000 de filas, filas leídas por segundo, Krummi ÷ SQLite, Linux y Windows):
  `consulta-lecturas` 2,83 y 5,70; `consulta-intervalos` 3,19 y 4,17; `consulta-intervalos-de-indice` 3,86 y 10,28;
  `intervalo-de-n-por-ts-descendente` 27,07 y 64,73 (`work/runner/20261206T214440.977Z-63e598d27ca6-run`,
  `work/pe16w/sqlite.txt`).
- **Revisiones y verificación:** 37 revisiones RDD, una por tramo de hasta unas 1.000 líneas: todas aprobadas, tres
  tras su corrección y dos «escaladas» por un hallazgo de causalidad desconocida descartado con evidencia (tabla RDD).
  Codex: cinco rondas sobre `6385e995..e27adee1`, sus correcciones, el arreglo de rendimiento y el de la Q1; de la
  tercera a la quinta aprobadas, sin hallazgos abiertos; la enmienda del PRD (v1.1) pasó su seguimiento, aprobado
  ([2026-12-07-prd.md](../../../docs/reviews/queries-plans-explain/2026-12-07-prd.md))
  ([2026-12-06-code.md](../../../docs/reviews/queries-plans-explain/2026-12-06-code.md),
  [2026-12-06-code-02.md](../../../docs/reviews/queries-plans-explain/2026-12-06-code-02.md),
  [2026-12-06-code-03.md](../../../docs/reviews/queries-plans-explain/2026-12-06-code-03.md),
  [2026-12-06-code-04.md](../../../docs/reviews/queries-plans-explain/2026-12-06-code-04.md),
  [2026-12-07-code.md](../../../docs/reviews/queries-plans-explain/2026-12-07-code.md),
  [resoluciones](../../../docs/reviews/queries-plans-explain/2026-12-06-code-resolutions.md)). La v1.2: su PRD pasó dos
  rondas de Codex, R1 (anidación) decidida por el usuario y verificada
  ([2026-12-07-prd-02.md](../../../docs/reviews/queries-plans-explain/2026-12-07-prd-02.md),
  [2026-12-07-prd-03.md](../../../docs/reviews/queries-plans-explain/2026-12-07-prd-03.md),
  [resoluciones](../../../docs/reviews/queries-plans-explain/2026-12-07-prd-02-resolutions.md)); su código, tres rondas
  sobre `849940df..1fc880f0` y sus correcciones, aprobada la tercera
  ([2026-12-07-code-02.md](../../../docs/reviews/queries-plans-explain/2026-12-07-code-02.md),
  [2026-12-07-code-03.md](../../../docs/reviews/queries-plans-explain/2026-12-07-code-03.md),
  [2026-12-07-code-04.md](../../../docs/reviews/queries-plans-explain/2026-12-07-code-04.md),
  [resoluciones](../../../docs/reviews/queries-plans-explain/2026-12-07-code-02-resolutions.md)): R1, informes entregados
  que la reapertura había reescrito y que una primera corrección dejó en otros bytes, y R2, el nuevo fallo sin
  documentar.
- **Hallazgos corregidos por el camino:**
  - Las uniones e intersecciones de 17.1 fallaban con `limit_exceeded` al pasar el presupuesto de memoria; PE4 pide
    que un plan de esa forma tome el camino de su consulta, y PE3 que un plan derrame: un conjunto de claves común que
    derrama, usado por consultas y planes (T2b). Las consultas ahora derraman donde antes fallaban.
  - `top_k` comparaba las columnas clave por posición de salida en vez de entrada (T2b, test).
  - Las ejecuciones informaban los errores de su sentencia en `/statement/statement/...`, también en `main`: corregido
    en T7 (`tests/statement_paths.rs`, RED observado).
  - Contadores de tablas y de índices borrados que un lector con una instantánea anterior recreaba: una fuga de
    memoria, corregida con lápidas de 8 bytes por identidad (T5, RED observado).
  - Sin valores, el plan explicado de W34 recorría toda la tabla (1.493 filas examinadas frente a 50): el intervalo de
    la clave primaria empataba con el recorrido completo y lo perdía; ahora le gana (`7911aca9`, RED observado).
  - W33 rendía 0,904 de `main` en Linux: un `Rc` reservado por ejecución, el cursor de 520 bytes movido por tuplas (dos
    veces más en la ruta del plan) y un thread local perezoso en los contadores. Corregido sin cambio de comportamiento
    (`8a4c7366`; test de bytes en `allocations.rs`, RED observado).
  - Codex R1 a R6 (reservas de filas ordenadas que sobrevivían a su rama, copias antes de la admisión, ejecución
    explicada con `in_list` 0, rutas `/plan` en errores explicados, límites interiores cumplidos dados por
    incompletos, cursor soltado durante un pánico sin registro) y, en la ronda 2, el corte final de `top_k`, el texto
    `ci` copiado para medirlo y cuotas cero no empezadas dadas por completas: corregidos test primero (`de54d082`,
    `36f37ca3`, `7aae7f00`, `59db8ded`, `976c43b9`, `43714a59`).
  - Q1, decidida por el usuario: con `in_list` 0, el plan que escribía la explicación de una consulta sin listas fallaba
    al ejecutarlo, porque PE8 contaba un punto por intervalo sin listas. PRD v1.1: un intervalo sin listas no cuenta
    (`8e7f44a7`); arreglo `8af207c4` y test `cc296e7f`, RED observado.

## Cobertura de los criterios de aceptación

| Criterio | Test o comprobación | Resultado |
|---|---|---|
| AC-PE1 | `crates/krummi-query/tests/plans.rs`; `explain.rs` (`pe27_...`, el techo de anidación, v1.2) | PASS |
| AC-PE2 | `random_plans.rs` (10.000 consultas generadas) | PASS |
| AC-PE3 | `plan_execution.rs` (intérprete de referencia) | PASS |
| AC-PE4, AC-PE5 | `plans.rs`, `plan_execution.rs` | PASS |
| AC-PE6 | `plan_execution.rs`; `explain.rs` (el plan explicado con el presupuesto en 0, PRD v1.1); `regressions.rs` y `agents.rs` (`in_list` rechazado, v1.2) | PASS |
| AC-PE7 a AC-PE11 | `explain.rs`; AC-PE8 cursor soltado en `records.rs` | PASS |
| AC-PE12 | `bounded.rs` | PASS |
| AC-PE13 | `comparison.rs` | PASS |
| AC-PE14 | `usage.rs` | PASS |
| AC-PE15 | `records.rs` | PASS |
| AC-PE16 | `ab_loads.py` en Linux y Windows; `the_explained_plans_of_the_query_loads_give_the_checksums_of_their_queries` | PASS en Linux (W33 0,984; planes ≥ 0,984); Windows orientativo |
| AC-PE17 | `agents.rs` (plan/1, execution/1.1, explain/1, result/1, comparison/1) | PASS |
| AC-PE18 | `plans.rs`, `plan_execution.rs`, `explain.rs` | PASS |
| AC-PE19 | `usage.rs`, `records.rs` (cuatro hilos con orden que derrama) | PASS |
| AC-CS3 (planes) | `fuzz.rs::ac_cs3_mutated_plans_never_panic_and_fail_with_their_classes` (100.000 planes mutados) | PASS |

## Revisiones RDD

Hallazgos con su resolución completa en el registro del documento de ejecución (L5, L7, L9, L11, L13, L15, L17, L19,
L20, L21). Los pendientes no bloqueantes de cada tramo entraron en la parte 0 de la tarea siguiente o en la limpieza
de cierre (`352c5da8`).

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `dca2c6e8` (T1a) | riesgo, legibilidad, fiabilidad | aprobada | SUGGESTION/WARNING de legibilidad y tests: corregidos en T2 | `review-9f1f6ead330af219` |
| `4a9e423f` + `16d7da05` (T1b) | riesgo, legibilidad, fiabilidad | corregida, luego aprobada | CRITICAL `top_k` sin columnas indexaba la posición 0: corregido; nombres de tabla no comparados con `refs`: descartado (el lector los compara) | `review-d1395f41b766f6ba` |
| `4cc961d5` + `e1882217` (T1c) | riesgo, legibilidad, fiabilidad | corregida, luego aprobada | CRITICAL el mensaje de columna duplicada de 17.1 cambiaba: corregido; resto en T2 | `review-ae94bb99cf735c94` |
| `4b4dbc2c` (T1d) | riesgo, legibilidad, fiabilidad | aprobada | WARNING `$id` del esquema y despacho de `rewrite`: corregidos y fijados en T2 | `review-680e20670374680d` |
| `1bb18c78` (T1e) | fiabilidad, legibilidad | aprobada | WARNING caso de construcción retirada autocomparado: corregido en T2 | `review-fd31869a114dcec9` |
| `99437cda` (T2a) | las cuatro | aprobada | WARNING reservas de `Merge` sin devolver, codificación de claves, `u64_arg`: corregidos en T2b | `review-5297e489b6da70bc` |
| `eb96afd9` (T2b) | las cuatro | escalada | módulo `tree` «sin declarar»: descartado, está en la base del tramo | `review-751647e11bed180d` |
| `5dfde027` (T2c) | fiabilidad, legibilidad | aprobada | detalles del intérprete de referencia: corregidos en T2b | `review-06f8e7dfb3e77dec` |
| `c7588f97` (T2b-1) | las cuatro | aprobada | `u64_arg` con pánico, estado de `Union::spill` tras un error: corregidos en T3; doble orden al derramar: aceptado | `review-9b5c671b82ddba10` |
| `c1c7f39d` (T2b-2) | fiabilidad, legibilidad, riesgo | aprobada | filtro `in` sobre conjunto de claves sin test, elegibilidad implícita: corregidos en T3 | `review-9e43c5cb668ed75a` |
| `6cc08565` (T3a) | las cuatro | aprobada | tests de rutas y de cortocircuito: en T4 | `review-730a4d14cbee7c70` |
| `fdbd5c9a` (T3b) | fiabilidad, legibilidad | aprobada | ventana «exacta» con recuento desconocido, `expect` de columnas vectoriales: corregidos en T4 | `review-a54b1ee4e59add73` |
| `3028fd28` (T3c) | resiliencia, fiabilidad, legibilidad | escalada | módulo `metrics` «sin declarar»: descartado, se declara en el tramo siguiente | `review-b12eb885587b28a2` |
| `8eb1f3cf` (T3d) | fiabilidad, legibilidad, resiliencia | aprobada | errores de `blind_choice`, costes no finitos, emparejado de medidas: corregidos en T4 | `review-0e2798b4bcd3e869` |
| `2daaa40f` (T3e) | riesgo, fiabilidad, legibilidad | aprobada | `expect` en `ExplainDoc::of`: corregido en T4 | `review-7e38c15cf7fd9005` |
| `3cd728a5` (T3f) | fiabilidad, legibilidad | aprobada | carrera de la espera de PE10, `cpu_us` en Windows: corregidos en T4 | `review-0eb78c9eef40fdb6` |
| `f3876941..268b2311` (T4a) | fiabilidad, legibilidad, resiliencia | aprobada | pánico al emparejar medidas: corregido en T5 | `review-fac36b43ed005bb2` |
| `c3853ac7` (T4b) | las cuatro | aprobada | contadores recreados por lectores antiguos: fuga corregida en T5 | `review-86022e3a6e1c40ea` |
| `724dd4d8` (T4c) | fiabilidad, legibilidad | aprobada | tests de carga masiva y de identidad: en T5 | `review-5564dea187c9606e` |
| `09acd62f` (T5a) | las cuatro | aprobada | lápidas que crecen hasta cerrar el almacén: aceptado (8 bytes cada una) | `review-957720f6c4663a65` |
| `6007a334` (T5b) | las cuatro | aprobada | registro fuera de `catch_unwind`, estimación al final que podía esperar una muestra: corregidos en T6 | `review-10453ff121f9e708` |
| `be375e60` (T5c) | fiabilidad, legibilidad | aprobada | bucle de cancelación que ignoraba `Ok(None)`: corregido en T6 | `review-96ee75f72555e22c` |
| `a0dd6a2a` (T6a) | resiliencia, fiabilidad, legibilidad | aprobada | guardia de la secuencia, páginas de la planificación: corregidos y fijados en T7 | `review-eae27ec214e8870c` |
| `340669b2` + `25ea983b` (T6b) | riesgo, fiabilidad, legibilidad | corregida, luego aprobada | CRITICAL `mod comparison` declarado antes de su archivo: movido al tramo de la comparación | `review-3439563610ee5bd1` |
| `3d4959d3` (T6c) | las cuatro | aprobada | referencia de plan que podía causar pánico, recorrido sin cargar al presupuesto: corregidos en T7; ganchos PE23 sin `feature`: se mantiene la convención | `review-d4ab124cf84da7fe` |
| `ce84b50b` (T6d) | fiabilidad, legibilidad | aprobada | cancelación durante C, `unsupported_version` en cada entrada: corregidos en T7 | `review-0312a666ba044b18` |
| `9817a47a` (T7a) | riesgo, fiabilidad, legibilidad | aprobada | lugares no relativos sin comprobar: aserción de depuración en `352c5da8` | `review-85e71ed539ed6cff` |
| `51da4f9a` (T7b) | resiliencia, fiabilidad, legibilidad | aprobada | cargar el recorrido antes de correr cambia el límite: aceptado (comparación nueva en esta rama) | `review-74a937d060821f8c` |
| `2953b923..ecbdb968` (T7c) | fiabilidad, legibilidad, riesgo | aprobada | nombres del fuzz: corregidos en `352c5da8` | `review-89caeeb11030cac1` |
| `7911aca9..1146bea3` (T8) | fiabilidad, legibilidad | aprobada | el comentario de `blind_choice` no explicaba el descuento de una búsqueda: corregido en `352c5da8` | `review-2d709facf511514a` |
| `352c5da8` (limpieza) | fiabilidad, legibilidad | aprobada | notas menores: se mantienen | `review-d9c2dc79e896118a` |
| `de54d082..59db8ded` (Codex R1) | las cuatro | aprobada | WARNING R4-001/R3-drop-swallows-sink-panic (el `catch_unwind` de `Drop` cubre también el soltado sin desenrollar): se mantiene, un sumidero que entra en pánico pierde su registro en todos los casos (L14); WARNING R3-explained-query-inlist-unproved y R3-expr-path-mapping-untested, SUGGESTIONs de nombres de banderas: pendientes | `review-39db9be8e2818266` |
| `8a4c7366` (T8, rendimiento) | fiabilidad, legibilidad, resiliencia | aprobada | WARNING R2-peak-byte-literal / R3-001 (el test fija un pico de bytes medido, 274): pendiente; SUGGESTION R3-002 (copia al compartir sin test): corregido en `63e598d2`; SUGGESTION R2-double-option-outparam: pendiente | `review-d33340f2333b3a04` |
| `63e598d2..1cea3107` (último tramo) | fiabilidad, legibilidad | aprobada | SUGGESTION R2-stale-own-assert / R3-own-count-pin (la última aserción del test fija el valor interno `own`, que ya no se lee): pendiente | `review-fefcd5c0b5b59f69` |
| `1cea3107..8af207c4` (T10, Q1) | fiabilidad, legibilidad | aprobada | WARNING R2-001 / R3-report-q1-stale (este informe seguía con la Q1 vieja): corregido aquí; WARNING R2-002 (el informe de Codex de la enmienda enlaza `odd/done/`): vale de nuevo al archivar; SUGGESTIONs R2-003 y R3-plan-statement-explain-inlist0-unpinned: corregidas en `cc296e7f` | `review-0189f825603b243f` |
| `8af207c4..9a94e576` (último tramo) | fiabilidad, legibilidad | aprobada | SUGGESTIONs R2-001 (referencia de T10 a L24-L26) y R2-002 (línea en blanco final): corregidas en el documento de ejecución | `review-93dee19b23a8f0e3` |
| `9a94e576..3bb822fe` (T11 a T13, v1.2) | riesgo, legibilidad, fiabilidad | aprobada | WARNINGs R2-stale-report-pending (pendientes de este informe), R3-pe27-query-statement-unproved-no-execution y R3-pe27-recording-before-check-untested (el test de PE27 no probaba que no se ejecute ni se registre nada con una consulta), R3-backtrace-symbol-assert-fragile: corregidos en `1fc880f0` y aquí; SUGGESTIONs del esqueleto de la explicación y del nombre de la variable: corregidas; R3-fired-backtrace-cost: se mantiene (pila sin resolver hasta que se pide) | `review-1969f8fa5b88e0c2` |
| `3bb822fe..f86129f6` (último tramo) | fiabilidad, legibilidad | aprobada | SUGGESTIONs R2/R3-ceiling-check-swallows-other-errors (un `debug_assert!` en el resto de errores del control), R2-shadowed-records-name (`records` nombra dos valores en el test de PE27) y R3-fired-stack-unasserted (nada comprueba que siga una pila a la cabecera): pendientes | `review-21cf3ee0eb650304` |
| `976c43b9..43714a59` (Codex R2) | resiliencia, legibilidad, fiabilidad | aprobada | SUGGESTIONs: `filled` ensombrece su clausura, `run`/`union` redefinidos en un test, `Row::value_len` sin test propio de longitudes: pendientes | `review-cfa8612f10b97fd9` |

Evaluaciones sin revisión: los commits de documentación (`8c14c72a`, `cb1e7b9d`, `7fbf500f`, `cea8cf5b`, `c7df2495`,
`e27adee1`, los informes y resoluciones de Codex, `ab05443e`, `d0f4de39`, `ea93b6fe`, `1cea3107`, `8e7f44a7`,
`ae4beab0` y este informe) no llevan código; `ea93b6fe`, `1cea3107`, `8e7f44a7`, `ae4beab0`, `450119cb` y `9a94e576`
entraron en las revisiones de los tramos que los contienen. La enmienda del PRD, antes de su commit, se evaluó pasiva.

## Tiempo

- Ejecución principal: estimación 12 h a 20 h; inicio real 2026-12-06 06:52:47 UTC, fin 2026-12-06 22:30:26 UTC;
  **15 h 35 min activas desde el arranque**, dentro de la estimación. La revisión RDD pesa casi tanto como el código y
  los tests: 35 tramos revisados uno a uno, porque cada tarea superaba el presupuesto de contexto del revisor. Las
  mediciones (8 h 12 min en segundo plano) se solaparon con el trabajo.
- T10 (Q1), reabierta: estimación 1 h a 2 h; arranque confirmado 2026-12-07 06:09:26 UTC, fin 06:54:33 UTC; **45 min
  activos**, por debajo de la estimación. Casi todo fueron comprobaciones (dos suites completas) y revisiones; el
  código y los tests, 2 min. La enmienda del PRD y su revisión de Codex, antes del arranque, no están en el registro de
  fases.
- T11 a T13 (PRD v1.2), reabierta otra vez: estimación 2 h a 4 h; arranque confirmado 2026-12-07 11:20:19 UTC, fin
  12:52:32 UTC; **1 h 32 min activos**, por debajo de la estimación. Código y tests 32 min 55 s, checks 21 min 49 s y
  correcciones 15 min 10 s; la exploración (19 min 31 s) y los bucles de reproducción del test intermitente (24 min 45 s
  en segundo plano) pesaron casi tanto como el código. La enmienda del PRD y su revisión de Codex, antes del arranque,
  no están en el registro de fases.
- Esperas por el usuario: 1 min 48 s, antes del arranque (la pregunta del runner y la estimación).

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 28 min 33 s | 3 % | 4 |
| Plan (documento de ejecución) | 0 min 34 s | 0 % | 1 |
| Código y tests | 7 h 18 min | 41 % | 11 |
| Checks (fmt, clippy, suite de tests) | 1 h 07 min | 6 % | 4 |
| Aceptación | 55 min 51 s | 5 % | 1 |
| Revisión RDD | 6 h 49 min | 38 % | 18 |
| Correcciones de hallazgos | 1 h 14 min | 7 % | 4 |
| Cierre (informe y merge) | 0 min 06 s | 0 % | 3 |
| **Total activo** | **17 h 55 min** | **100 %** | **46** |

- Inicio: 2026-12-06 06:48:21 +00:00. Fin: 2026-12-07 12:52:32 +00:00.
- Arranque confirmado: 11:20:19. Activo desde el arranque: **17 h 53 min** (compárese con la estimación); antes del arranque: 2 min 38 s.
- Esperas por el usuario (fuera del activo): 1 min 48 s.
  - 06:50:59–06:52:08 (1 min 09 s): runner question
  - 06:52:08–06:52:47 (0 min 39 s): estimate
  - 11:20:19–11:20:19 (0 min 00 s): PRD v1.2 questions and estimate
- Pausas entre sesiones (fuera del activo): 12 h 06 min.
  - 2026-12-06 22:27:54 +00:00 – 2026-12-06 22:29:38 +00:00 (1 min 44 s)
  - 2026-12-06 22:30:26 +00:00 – 2026-12-07 06:09:26 +00:00 (7 h 39 min)
  - 2026-12-07 06:54:33 +00:00 – 2026-12-07 11:20:19 +00:00 (4 h 25 min)

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Revisión RDD | codex-R1 | 14:55:55 | 15:09:33 | 13 min 38 s |
| Revisión RDD | codex-R2 | 15:50:25 | 16:03:02 | 12 min 37 s |
| Revisión RDD | codex-R3 | 16:22:06 | 16:27:08 | 5 min 02 s |
| Aceptación | PE25 A/B Linux | 14:52:49 | 18:27:35 | 3 h 34 min |
| Aceptación | PE25 A/B Windows | 16:31:04 | 18:31:30 | 2 h 00 min |
| Aceptación | PE25 A/B Linux final | 19:31:10 | 21:43:43 | 2 h 12 min |
| Aceptación | CU22 SQLite Linux | 21:44:38 | 21:48:56 | 4 min 18 s |
| Aceptación | CU22 SQLite Windows | 21:45:17 | 22:05:58 | 20 min 41 s |
| Revisión RDD | codex-R4 | 22:06:19 | 22:10:45 | 4 min 26 s |
| Revisión RDD | codex-R5 | 06:32:38 | 06:38:25 | 5 min 47 s |
| Checks (fmt, clippy, suite de tests) | T13 repro loop | 11:48:08 | 11:56:27 | 8 min 19 s |
| Checks (fmt, clippy, suite de tests) | T13 repro under load | 11:56:39 | 12:13:05 | 16 min 26 s |
| Checks (fmt, clippy, suite de tests) | final checks | 12:13:32 | 12:34:50 | 21 min 18 s |
| Revisión RDD | codex-R1 v1.2 | 12:38:10 | 12:42:50 | 4 min 40 s |
| Revisión RDD | codex-R2 v1.2 | 12:43:59 | 12:47:30 | 3 min 31 s |
| Revisión RDD | codex-R3 v1.2 | 12:48:08 | 12:51:15 | 3 min 07 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **46 min 03 s** |
| **Aceptación (total)** | | | | **8 h 12 min** |
| **Revisión RDD (total)** | | | | **52 min 48 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `dca2c6e8` | feat(queries): add the plan error codes and the ranges budget | T1, RDD T1 | 51 min 29 s | Exploración y mapa 4 min 43 s, Código y tests 45 min 50 s, Revisión RDD 0 min 56 s |
| `4a9e423f` | feat(queries): add the plan model and bind plans to the catalog |  | 0 min 00 s |  |
| `16d7da05` | fix(queries): do not index a top_k key that did not resolve | RDD T1 | 4 min 41 s | Revisión RDD 4 min 41 s |
| `4cc961d5` | feat(queries): read plan documents with per-kind versions | RDD T1 | 1 min 06 s | Revisión RDD 1 min 06 s |
| `e1882217` | fix(queries): keep the query message for a column projected twice | RDD T1, RDD T1c | 2 min 03 s | Revisión RDD 2 min 03 s |
| `4b4dbc2c` | feat(queries): write, rewrite and validate plans, with their schemas | RDD T1c | 1 min 11 s | Revisión RDD 1 min 11 s |
| `1bb18c78` | test(queries): cover plan documents, codes, invalidation and schemas |  | 0 min 00 s |  |
| `b47e203a` | docs(odd): record the RDD reviews of T1 | RDD T1d | 5 min 12 s | Revisión RDD 5 min 12 s |
| `99437cda` | feat(queries): add the general executor of plan trees | RDD T1d, T2 | 1 h 04 min | Código y tests 1 h 04 min, Revisión RDD 0 min 11 s |
| `eb96afd9` | feat(queries): prepare and execute plans, lowering common shapes |  | 0 min 00 s |  |
| `5dfde027` | test(queries): execute plans against a reference interpreter | T2 | 0 min 01 s | Código y tests 0 min 01 s |
| `a2191bed` | docs(odd): record T2 and its RDD reviews | T2, RDD T2 | 5 min 51 s | Código y tests 0 min 10 s, Revisión RDD 5 min 41 s |
| `c7588f97` | feat(queries): spill the key sets of unions and intersections | T2b | 44 min 38 s | Código y tests 44 min 38 s |
| `c1c7f39d` | feat(queries): lower key-set plans to the query stages |  | 0 min 00 s |  |
| `59436e99` | docs(odd): record the RDD reviews of T2b | T2b, RDD T2b | 2 min 49 s | Código y tests 0 min 04 s, Revisión RDD 2 min 45 s |
| `6cc08565` | fix(queries): fail broken plan invariants in release and pin key-set routing | T3 | 1 h 00 min | Código y tests 1 h 00 min |
| `fdbd5c9a` | feat(queries): write the plan of a query with its estimates and confidence |  | 0 min 00 s |  |
| `3028fd28` | feat(queries): measure operators, pages and thread CPU time of an execution |  | 0 min 00 s |  |
| `8eb1f3cf` | feat(queries): explain queries and plans in three modes |  | 0 min 00 s |  |
| `2daaa40f` | feat(queries): write, rewrite and print explain documents | T3 | 0 min 01 s | Código y tests 0 min 01 s |
| `3cd728a5` | test(queries): cover explanations and their plans |  | 0 min 00 s |  |
| `8c14c72a` | docs(odd): record T3 and its RDD reviews | T3, RDD T3 | 7 min 36 s | Código y tests 0 min 13 s, Revisión RDD 7 min 23 s |
| `f3876941` | fix(queries): name estimates and explain calls, share outcome and key-set helpers | T4 | 47 min 43 s | Código y tests 47 min 43 s |
| `268b2311` | test(queries): pin explain, plan route and intersect behavior |  | 0 min 00 s |  |
| `c3853ac7` | feat(tables): count table and index usage and identify transactions |  | 0 min 00 s |  |
| `724dd4d8` | test(tables): cover usage counters and transaction identity |  | 0 min 00 s |  |
| `cb1e7b9d` | docs(odd): record T4 and its RDD reviews | T4, RDD T4 | 3 min 36 s | Código y tests 0 min 05 s, Revisión RDD 3 min 31 s |
| `09acd62f` | fix(tables): keep retired usage counters retired and type the counter indices | RDD T4, T5 | 45 min 23 s | Código y tests 45 min 22 s, Revisión RDD 0 min 01 s |
| `6007a334` | feat(queries): give each execution's record to the store's sink |  | 0 min 00 s |  |
| `be375e60` | test(queries): cover execution records and the sink | T5 | 0 min 01 s | Código y tests 0 min 01 s |
| `7fbf500f` | docs(odd): record T5 and its RDD reviews | T5, RDD T5 | 3 min 14 s | Código y tests 0 min 03 s, Revisión RDD 3 min 11 s |
| `a0dd6a2a` | fix(queries): contain record building and never sample when a record ends | T6 | 54 min 31 s | Código y tests 54 min 31 s |
| `340669b2` | feat(queries): execute a statement bounded to a maximum of rows |  | 0 min 00 s |  |
| `25ea983b` | fix(queries): declare the comparison module with its source | T6, RDD T6 | 2 min 21 s | Código y tests 0 min 08 s, Revisión RDD 2 min 13 s |
| `3d4959d3` | feat(queries): compare a candidate with a query and its reference | RDD T6 | 11 min 29 s | Revisión RDD 11 min 29 s |
| `ce84b50b` | test(queries): cover comparisons and document bounded execution |  | 0 min 00 s |  |
| `cea8cf5b` | docs(odd): record T6 and its RDD reviews | RDD T6 | 2 min 23 s | Revisión RDD 2 min 23 s |
| `9817a47a` | fix(queries): give execution statement errors their own paths | T7 | 39 min 47 s | Código y tests 39 min 47 s |
| `51da4f9a` | fix(queries): bound the comparison walk and close review findings |  | 0 min 00 s |  |
| `2953b923` | test(queries): fuzz plans and pin schema refusals | T7 | 0 min 01 s | Código y tests 0 min 01 s |
| `ecbdb968` | docs(queries): review the guides for plans and comparisons |  | 0 min 00 s |  |
| `c7df2495` | docs(odd): record T7 and its RDD reviews | T7, RDD T7 | 2 min 27 s | Código y tests 0 min 05 s, Revisión RDD 2 min 22 s |
| `7911aca9` | fix(queries): prefer a bounded interval to the full scan when explaining without values | RDD T7 | 17 min 33 s | Revisión RDD 17 min 33 s |
| `1146bea3` | feat(bench): run the query loads with the plans their queries explain to | RDD T7 | 0 min 01 s | Revisión RDD 0 min 01 s |
| `352c5da8` | refactor(queries): close the last review notes on paths, comparison and fuzz | RDD T7, T8 PE25 Linux | 2 min 22 s | Aceptación 2 min 15 s, Revisión RDD 0 min 07 s |
| `e27adee1` | docs(odd): record the T8 preparation and the closing cleanup | T8 PE25 Linux | 0 min 47 s | Aceptación 0 min 47 s |
| `eaa6da8a` | docs(reviews): record the Codex code review of queries-plans-explain | T8 PE25 Linux | 52 min 43 s | Aceptación 52 min 43 s |
| `de54d082` | fix(queries): deliver a dropped cursor's record while its thread unwinds |  | 0 min 00 s |  |
| `36f37ca3` | fix(queries): give back the memory of sorted rows when they are dropped |  | 0 min 00 s |  |
| `7aae7f00` | fix(queries): admit a compared row by its value lengths before copying it | T8 PE25 Linux | 0 min 01 s | Aceptación 0 min 01 s |
| `59db8ded` | fix(queries): explained executions keep their statement's paths, budgets and completion |  | 0 min 00 s |  |
| `e1344568` | docs(reviews): record the resolutions of the Codex code review | T8 PE25 Linux, RDD Codex R1 fixes | 1 min 50 s | Aceptación 0 min 05 s, Revisión RDD 1 min 45 s |
| `cad1047e` | docs(reviews): record the second Codex code review round | RDD Codex R1 fixes | 30 min 27 s | Revisión RDD 30 min 27 s |
| `976c43b9` | fix(queries): give back the memory of the rows a top-k cut drops | RDD Codex R1 fixes | 0 min 01 s | Revisión RDD 0 min 01 s |
| `43714a59` | fix(queries): measure compared lengths without copying and complete only started operators |  | 0 min 00 s |  |
| `281c496c` | docs(reviews): record the round 2 resolutions of the Codex code review | RDD Codex R1 fixes | 1 min 13 s | Revisión RDD 1 min 13 s |
| `ab05443e` | docs(reviews): record the Codex approval and the in_list edge of explained plans | RDD Codex R1 fixes | 5 min 34 s | Revisión RDD 5 min 34 s |
| `d0f4de39` | docs(odd): record the Codex review rounds | RDD Codex R1 fixes | 0 min 29 s | Revisión RDD 0 min 29 s |
| `8a4c7366` | perf(queries): give back the per-execution cost of the point lookups | RDD Codex R1 fixes, T8 | 3 h 02 min | Exploración y mapa 4 min 19 s, Revisión RDD 1 h 59 min, Correcciones de hallazgos 58 min 50 s |
| `63e598d2` | test(queries): pin the memory count carried over when an operator shares it | T8 | 1 min 53 s | Revisión RDD 1 min 42 s, Correcciones de hallazgos 0 min 11 s |
| `ea93b6fe` | docs(odd): record the T8 measurements and the per-execution cost fix | T8 | 2 h 33 min | Revisión RDD 2 h 33 min |
| `1cea3107` | docs(reviews): record the Codex round 4 approval of the per-execution cost fix | T8 | 4 min 47 s | Revisión RDD 4 min 47 s |
| `7bbffb70` | docs: add the queries-plans-explain closing report | T8, T9 | 17 min 43 s | Checks (fmt, clippy, suite de tests) 16 min 49 s, Revisión RDD 0 min 48 s, Cierre (informe y merge) 0 min 06 s |
| `3d2ad983` | docs: archive the queries-plans-explain execution |  | 0 min 00 s |  |
| `8e7f44a7` | docs(prd): count no points for a range without lists in plans and explain |  | 0 min 00 s |  |
| `ae4beab0` | docs: reopen the queries-plans-explain execution |  | 0 min 00 s |  |
| `8af207c4` | fix(queries): count no points for a plan range without lists | T10 | 16 min 04 s | Código y tests 1 min 58 s, Checks (fmt, clippy, suite de tests) 14 min 06 s |
| `cc296e7f` | test(queries): pin an explained plan statement with a zero in_list budget | T10 | 6 min 54 s | Checks (fmt, clippy, suite de tests) 0 min 04 s, Revisión RDD 6 min 50 s |
| `450119cb` | docs(reviews): record the user's decision on Q1 and its fix | T10 | 0 min 10 s | Revisión RDD 0 min 10 s |
| `9a94e576` | docs(reviews): record the Codex round 5 approval of the Q1 fix | T10 | 21 min 11 s | Checks (fmt, clippy, suite de tests) 15 min 03 s, Revisión RDD 6 min 08 s |
| `065151eb` | docs: update the queries-plans-explain closing report for the Q1 fix | T10 | 0 min 48 s | Revisión RDD 0 min 48 s |
| `849940df` | docs: archive the queries-plans-explain execution |  | 0 min 00 s |  |
| `69ab577d` | docs(prd): rename the in_list budget and bound explanations by the nesting ceiling (17.2 v1.2) | T11 | 0 min 07 s | Plan (documento de ejecución) 0 min 07 s |
| `fa01ad77` | docs: reopen the queries-plans-explain execution | T11 | 0 min 03 s | Plan (documento de ejecución) 0 min 03 s |
| `e150ea1d` | refactor(queries)!: rename the in_list budget to max_lookup_points | T11 | 7 min 04 s | Plan (documento de ejecución) 0 min 24 s, Código y tests 6 min 40 s |
| `530b6a57` | fix(queries): fail an explanation that would pass the JSON nesting ceiling | T11, T12 | 19 min 38 s | Exploración y mapa 19 min 25 s, Código y tests 0 min 13 s |
| `3bb822fe` | test(pager): record where an injected fault fires | T12, T13 | 26 min 08 s | Exploración y mapa 0 min 06 s, Código y tests 26 min 02 s |
| `1fc880f0` | test(queries): pin that a refused explanation executes and records nothing | T13, RDD last slice, RDD findings | 24 min 48 s | Checks (fmt, clippy, suite de tests) 21 min 49 s, Revisión RDD 1 min 15 s, Correcciones de hallazgos 1 min 44 s |
| `48cc57e2` | docs(queries): document the nesting failure of explain and restore delivered reports | RDD findings, Codex R1-R2 | 5 min 31 s | Correcciones de hallazgos 5 min 31 s |
| `e8f86356` | docs(reviews): record the checks before the Codex follow-up | Codex R1-R2 | 0 min 17 s | Correcciones de hallazgos 0 min 17 s |
| `7754235b` | docs(reviews): restore delivered reports to their delivered bytes | Codex R1-R2, Codex R1 round 2 | 4 min 12 s | Correcciones de hallazgos 4 min 12 s |
| `f86129f6` | docs(reviews): record the Codex approval of the queries-plans-explain v1.2 run | Codex R1 round 2 | 3 min 20 s | Correcciones de hallazgos 3 min 20 s |
| — | después del último commit | Codex R1 round 2, RDD last slice 2 | 1 min 05 s | Revisión RDD 0 min 59 s, Correcciones de hallazgos 0 min 06 s |
| **Total** | | | **17 h 55 min** | |

El informe toma como arranque confirmado el último (11:20:19, T11 a T13): su «activo desde el arranque» cuenta toda
la ejecución, no solo ese tramo; las cifras de cada tramo están arriba.

La medición en Linux de `1146bea3` (3 h 34 min) encontró W33 en 0,904; el arreglo (59 min de correcciones) y la nueva
medición (2 h 12 min) alargaron T8. La medición de Windows (2 h 00 min) se detuvo sin informe.

## Informe de cambios (`6385e995..HEAD`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 12.648 | 382 | 11.338 | 834 | 33 |
| `crates/krummi` | 8.968 | 357 | 7.479 | 1.027 | 32 |
| `docs` | 2.078 | 46 | — | — | 24 |
| `odd` | 859 | 0 | — | — | 3 |
| `crates/krummi-pager` | 165 | 15 | 124 | 33 | 6 |
| `crates/krummi-bench` | 124 | 4 | 98 | 19 | 2 |
| `crates/krummi-tx` | 25 | 1 | 16 | 6 | 2 |
| **Total** | **24.867** | **805** | **19.055** | **1.919** | **102** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin previsión de líneas: el documento de ejecución no la registró.

## Resumen

Un plan es ahora un documento (`plan/1`) que se valida, se prepara y se ejecuta como una consulta: un árbol libre de
once operadores, con sus `refs` contra el catálogo y su invalidación cuando el esquema cambia. Los planes con la forma
de un camino de 17.1 bajan a ese camino (búsqueda por clave, recorrido con etapas fijas, unión e intersección de
claves); el resto corre en un ejecutor general. Explicar una consulta escribe su camino como el plan equivalente, en
tres modos (sin valores, con valores, con ejecución), con estimaciones, confianza, medidas por operador, páginas y
tiempo de CPU del hilo, y una forma de texto. Se añaden la ejecución acotada (`result/1`), la comparación de un
candidato con su referencia (`comparison/1`), los contadores de uso por tabla, árbol e índice, la identidad de la
transacción y un sumidero de registros de ejecución.

## Decisiones tomadas sin preguntar

El usuario pidió no hacer más preguntas tras la estimación; cada decisión está en el registro del documento de
ejecución.

- **L3:** las consultas conservan su ejecutor; un plan con la forma de un camino existente baja a él, y el resto corre
  en un ejecutor de árbol general.
- **L6/L8:** las uniones e intersecciones de 17.1 derraman con un conjunto de claves común en vez de fallar con
  `limit_exceeded` al pasar el presupuesto de memoria (un cambio de comportamiento de consultas, el que PE3 fija para
  planes).
- **L4:** un documento de un tipo que la función no acepta falla primero con `unsupported_version` en `/krummi`.
- **L12:** qué cuenta cada contador (búsqueda frente a recorrido, filas al confirmar, lecturas propias de Krummi sin
  contar, contadores de tablas renombradas).
- **L14:** cuándo hay registro y cuándo no; `planned` solo cuando el planificador eligió en esa ejecución.
- **L18:** las páginas de un registro incluyen las de su planificación; las de una explicación, solo su ejecución.
- **L20:** sin valores, un intervalo de la clave primaria gana el empate con el recorrido completo; AC-PE16 mide el
  plan explicado con los valores de cada carga, que toma el mismo camino que su consulta.
- **Q1 (Codex):** primero se mantuvieron PE6 y PE8 al pie de la letra (un intervalo sin listas era un punto). Al cierre
  la decidió el usuario: un intervalo sin listas no cuenta puntos contra `in_list`, así que el plan de la explicación
  cabe siempre en sus presupuestos, como promete PE8 (PRD v1.1, T10).
- **L31 (PE27):** al escribir el test se vio que `rewrite` y `explain_text` leen con los presupuestos de documento por
  defecto (`depth` 64), así que la explicación de un plan de 126 contenedores, preparado con `depth` 128, no se reescribe.
  La frase de la v1.2 «toda explicación que Krummi escribe se reescribe y se pasa a texto» prometía de más: PE9 ya dice
  que un plan que Krummi escribe puede pasar los presupuestos de documento. PE27 y AC-PE1 prometen ahora solo el techo
  fijo, y `rewrite` no cambia.

## Pendiente (no bloqueante)

- `tests::ac_v8_a_full_disk_or_no_memory_during_the_commit_of_values_off_their_leaf_applies_nothing` (biblioteca
  `krummi`, de `main`) falló una vez en la suite completa; investigada en T13 (L32), no se reprodujo en 90 corridas (30
  solas y 60 con tres binarios a la vez) ni se encontró un hilo del almacén que haga esas operaciones. Si vuelve a
  fallar, su mensaje dice la llamada, el hilo y la pila de la falla inyectada.
- `rewrite` y `explain_text` no tienen opciones: leen con los presupuestos de documento por defecto, así que un plan o
  una explicación que pasa esos presupuestos (por ejemplo, de más de 64 niveles de nodos) no se reescribe ni se pasa a
  texto (L31). Darles presupuestos sería un cambio de producto.
- Los informes de revisión entregados no se tocan: `move_docs.py` reescribe los enlaces de los archivos que mueve también
  dentro de ellos, así que el archivo de esta ejecución restauró sus bytes a mano (R1 de Codex de la v1.2). Que el
  script los excluya sería un cambio de herramientas aparte.
- En Windows, `GetThreadTimes` avanza en pasos de unos 15 ms, así que una ejecución corta informa `cpu_us` 0.
- Las lápidas de identidades retiradas ocupan 8 bytes cada una hasta que se cierra el almacén.
- El test de bytes de `allocations.rs` fija un pico medido (274): un cambio ajeno del tamaño de la búsqueda o de la fila
  lo puede romper o aflojar (RDD R2-peak-byte-literal); no bloquea, el resto de la suite cubre el comportamiento.
- Los avisos de la revisión RDD de las correcciones de Codex R1: R3-explained-query-inlist-unproved (la explicación con
  ejecución de una consulta confía en la comprobación previa de las listas) y R3-expr-path-mapping-untested (rutas de
  expresiones y agregados en errores explicados); Codex verificó R3 y R4 en la ronda 2.
- La última aserción de `a_count_kept_before_it_is_shared_carries_over_to_the_shared_cell` fija un valor interno
  (RDD del último tramo, SUGGESTION); no bloquea.
- La medición A/B completa de Windows (N11) no se repitió sobre el código final; la de Linux es la que exige PE25.
- Las SUGGESTIONs de la revisión RDD del último tramo de la v1.2: un `debug_assert!` para los errores que el control de
  anidación da por imposibles, un nombre repetido en el test de PE27 y una aserción de que el registro de una falla
  inyectada trae su pila.

**Riesgo:** ítem 3 (contratos): las uniones e intersecciones de consultas derraman en vez de fallar, y un documento de
otro tipo falla antes con `unsupported_version`; ambos decididos y documentados (L4, L8). El cambio de nombre a
`max_lookup_points` rompe a propósito los documentos y opciones con `in_list` (PE26, pedido por el usuario). Ítem 1: ninguno (no cambia
ningún formato guardado).

## Limpieza manual

- En la máquina Linux, `$HOME/krummi-runner/pe16/` guarda los binarios `base`, `branch` y `branch-plan` y los almacenes
  del banco de las mediciones A/B (no medido su tamaño desde aquí); se puede borrar.
- Los almacenes del banco de Windows (1,4 GB) y las carpetas temporales de la sesión ya se borraron; queda
  `work/pe16w/sqlite.txt`, citado arriba.
