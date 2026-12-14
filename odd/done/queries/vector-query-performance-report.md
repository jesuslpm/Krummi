# R1, R2 y R3 de rendimiento de vectores en consultas: los tres se quedan, verificados y sin fusionar

Informe de cierre de `vector-query-performance` (2026-12-13). Enfoque de ejecución: ODD, sin PRD (optimización sin
cambio de producto). Fuente: [análisis de rendimiento de Codex](../../../docs/reviews/queries-vectors-performance/2026-12-12-code.md).
Documento de ejecución: [vector-query-performance.md](vector-query-performance.md).

Rama `feat/queries-vectors`, de `7206929e` a `1f22d21f` más los commits de documentación de este cierre. No se fusionó
ni se subió nada.

## Resultado

- **Especificación:** S1 (R1, coste del predicado por candidato), S2 (R2, un paso combinado para las entradas cortas
  de las listas del índice) y S3 (R3, vector de consulta `f32` preparado en `f64` para L2, contado en el presupuesto)
  se quedan, porque los tres pagan. S4 midió en Kubuntu y S5 cerró con los checks, RDD y la revisión cruzada de Codex.
  Checks finales en `1f22d21f`: `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings`
  limpios; `cargo test --workspace` 1.972 pasan, 0 fallan, 38 ignorados (`work/final-checks.log`).
- **Medición (Kubuntu, runner de Linux):**
  - W38, base `040abdbb` → `37438944`, 20 rondas: **1,321** op/s (5,46 → 4,13 ms; ninguna ronda más lenta). W39:
    **1,049** (ninguna ronda más lenta) (`work/runner/20261213T164326.703Z-374389440b41-run`).
  - Lo que vino después no movió la ruta de las consultas. `a7a1062f` → `214453ce`: W39 0,999, W38 0,991
    (`work/runner/20261213T204356.375Z-214453ce5d40-run`). `214453ce` → `3a428d9d`: W39 0,996, W38 1,008
    (`work/runner/20261213T215135.687Z-3a428d9d9757-run`). `fbdb52a7` y `1f22d21f` solo tocan los planes.
  - Umbral de `vector_queries`: alrededor de un 9 % más rápido con R3 (16,44/15,65/15,42 → 14,10/14,56/14,14 ms).
  - Arrepentimiento de `planner_crossover` en 75/500/1.500/3.500 B: 0,1/1,2/1,5/0,9 % en la cabeza, contra
    1,1/3,2/7,4/0,2 % sin el término del predicado.
  - Ninguna carga empeora: las que se alejaron más de un 3 % en una ronda se repitieron 10 rondas y quedaron dentro
    del ruido (L14, L18).
  - Sin medir: la residencia en frío (Codex R3) y la lectura de distancias en planes, que ninguna carga del bench
    ejecuta.
- **Revisiones y verificación:**
  - Tres revisiones RDD, todas aprobadas (tabla de abajo).
  - Seis rondas de Codex sobre todo el rango. R1, R2, R4, R5 y R6 quedaron verificados como resueltos. R3 sigue
    abierto y el usuario lo aceptó tal como está (2026-12-14): [informe](../../../docs/reviews/vector-query-performance/2026-12-13-code.md),
    [seguimientos 02](../../../docs/reviews/vector-query-performance/2026-12-13-code-02.md) a
    [06](../../../docs/reviews/vector-query-performance/2026-12-13-code-06.md) y
    [resoluciones](../../../docs/reviews/vector-query-performance/2026-12-13-code-resolutions.md).
- **Hallazgos corregidos por el camino:**
  - El A/B del bench de L7 era nulo: comparaba un mismo binario desactualizado consigo mismo. Se rehízo con
    binarios por commit (L8, L10).
  - S3 pedía contar el buffer nuevo en el presupuesto y el default de L5 no lo hacía: corregido en `f621a228`.
  - Codex R1: el predicado bajo un `limit` se cobraba sobre el coste y no sobre las filas leídas (`bb3518b8`).
  - Codex R2, la preparación de los vectores de consulta de los planes, necesitó cinco correcciones: `c129fcd2`,
    `72c0647e`, `14953276`, `3a428d9d` (cada nodo prepara las distancias que lee, en su ruta) y `fbdb52a7` (nunca
    entre los resultados de un agregado).
  - Codex R5 y R6: asignaciones infalibles, resueltas en `3a428d9d` y `1f22d21f` (`try_reserve`, test de inyección
    con `Op::Alloc`).
  - Dos regresiones de rendimiento que trajeron las correcciones de R2: W33 (`a7a1062f`) y W39 (`214453ce`).

## RDD reviews

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `7206929e..f621a228` | reliability, resilience | aprobada | 2 WARNING sobre la variante nueva `Step::EntryHeld`: descartados, porque `Step` está oculto en la documentación y fuera de la interfaz. 2 SUGGESTION sin texto conservado: informativas. | `review-4461d015855ac5f9` |
| `f621a228..37438944` | reliability, resilience | aprobada | 2 WARNING: un plan con un `nearest` de `k` 0 dejaba a los otros sin vectores; reproducido y corregido en `72c0647e`. 1 WARNING sobre el límite con filtro residual: descartado, coherente con `limited`. 2 SUGGESTION sobre una ruta vacía de `nearest`: descartadas, la ruta siempre está fijada. | `review-5f4e4dffda0ac61b` |
| `37438944..1f22d21f` | risk, resilience, reliability | aprobada | 3 WARNING: la lectura sin preparar bajo `debug_assert` (se mantiene, RR12); la búsqueda diferida por índice (descartada, no alcanzable); la ruta de las etapas sin `nearest` (se mantiene, default de L5). 2 SUGGESTION: el test de OOM es débil (se mantiene, fue RED); la comprobación por fila de `Preparing` (pendiente, sin medir). | `review-b6f20c1f6f5c7726` |

Evaluaciones sin revisión: `ccd845a2` (medio, `under_budget`, L6), que entró en la primera revisión.

## Repeated findings

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `weak-test-assertion` | 38 | 94 | RR1 |
| `misleading-name-or-wording` | 27 | 68 | RR6 |
| `unenforced-invariant` | 14 | 26 | RR12 |
| `repeated-work-per-row` | 13 | 17 | RR14 |
| `wrong-error-class-or-message` | 12 | 17 | RR8 |
| `infallible-allocation-abort` | 10 | 15 | RR8 |
| `inconsistent-rule-in-parallel-paths` | 8 | 14 | RR7 |
| `eager-work-before-need` | 6 | 6 | RR14 |
| `measurement-missing` | 6 | 6 | RR15 |

Todos los patrones tienen regla. `infallible-allocation-abort` se repitió dos veces en esta corrida (R5, R6) aunque
RR8 ya dice "an allocation sized by input or charged to a memory budget is fallible". La segunda vez apliqué la regla
solo a la ejecución y no a la compilación, y la regla no hace esa distinción. No propongo cambiar su redacción:
el fallo fue mío al aplicarla.

## Time

- Estimación: 5 a 9 h. Arranque real: 2026-12-13 09:21:05 UTC. Fin: 2026-12-13 23:29:49 UTC.
- **Duración activa desde el arranque: 14 h 08 min**, entre 1,6 y 2,8 veces la estimación. La desviación viene de dos
  cosas. Una, el ciclo de Codex: seis rondas, con R2 corregido cinco veces más R5 y R6. Otra, las mediciones seriadas
  en Kubuntu: 9 h 37 min en segundo plano, con las bisecciones de W33 y W39 incluidas.
- Esperas por el usuario: 08:03:47–09:21:05 (1 h 17 min), la estimación enviada a la espera del arranque.

### Time by phase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 0 min 00 s | 0 % | 1 |
| Plan (documento de ejecución) | 8 min 08 s | 1 % | 1 |
| Código y tests | 40 min 11 s | 5 % | 1 |
| Checks (fmt, clippy, suite de tests) | 3 h 45 min | 27 % | 4 |
| Revisión RDD | 1 h 41 min | 12 % | 6 |
| Correcciones de hallazgos | 1 h 45 min | 12 % | 1 |
| Documentación | 6 h 07 min | 43 % | 1 |
| Cierre (informe y merge) | 0 min 10 s | 0 % | 1 |
| **Total activo** | **14 h 08 min** | **100 %** | **16** |

- Inicio: 2026-12-13 08:03:47 +00:00. Fin: 2026-12-13 23:29:49 +00:00.
- Arranque confirmado: 09:21:05. Activo desde el arranque: **14 h 08 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario (fuera del activo): 1 h 17 min.
  - 08:03:47–09:21:05 (1 h 17 min): estimate sent, waiting for the start

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | T1 base crossovers | 09:30:45 | 09:30:50 | 0 min 05 s |
| Aceptación | T1 base crossovers | 09:31:08 | 09:32:55 | 1 min 47 s |
| Aceptación | T4 builds | 10:09:18 | 10:10:04 | 0 min 46 s |
| Aceptación | T4 A/B | 10:10:04 | 12:08:36 | 1 h 58 min |
| Aceptación | T4 W38 path probe | 12:11:33 | 12:11:52 | 0 min 19 s |
| Aceptación | T4 bench builds | 12:14:11 | 12:15:38 | 1 min 27 s |
| Checks (fmt, clippy, suite de tests) | T4 workspace tests | 12:11:48 | 12:35:53 | 24 min 05 s |
| Aceptación | T4 bench A/B | 12:15:38 | 13:51:58 | 1 h 36 min |
| Aceptación | T4 all-load A/B | 13:52:29 | 14:15:24 | 22 min 55 s |
| Checks (fmt, clippy, suite de tests) | T3 budget checks | 13:57:30 | 14:16:10 | 18 min 40 s |
| Revisión RDD | RDD slice 7206929e..f621a228 | 14:17:07 | 14:18:11 | 1 min 04 s |
| Aceptación | T4 far-load A/B | 14:15:38 | 16:17:09 | 2 h 01 min |
| Revisión RDD | codex-R1 | 16:17:41 | 16:33:48 | 16 min 07 s |
| Aceptación | codex R3 final-head build | 16:42:43 | 16:43:00 | 0 min 17 s |
| Aceptación | codex R3 final-head A/B | 16:43:02 | 17:40:09 | 57 min 07 s |
| Aceptación | codex R3 far loads | 17:40:54 | 18:25:21 | 44 min 27 s |
| Aceptación | W33-W35 at the head | 18:27:15 | 19:01:28 | 34 min 13 s |
| Revisión RDD | codex-R2 | 19:19:55 | 19:25:08 | 5 min 13 s |
| Aceptación | vector_queries at the head | 19:52:22 | 20:09:18 | 16 min 56 s |
| Aceptación | W39 head against head | 20:09:37 | 20:24:48 | 15 min 11 s |
| Aceptación | W39 bisect | 20:25:06 | 20:40:19 | 15 min 13 s |
| Aceptación | W39 ready slice | 20:43:54 | 20:59:13 | 15 min 19 s |
| Revisión RDD | codex-R3 | 21:19:15 | 21:25:05 | 5 min 50 s |
| Aceptación | W39 per-node | 21:51:33 | 22:06:51 | 15 min 18 s |
| Revisión RDD | codex-R4 | 22:07:05 | 22:11:47 | 4 min 42 s |
| Revisión RDD | codex-R5 | 22:37:04 | 22:41:50 | 4 min 46 s |
| Revisión RDD | codex-R6 | 23:06:27 | 23:11:40 | 5 min 13 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **42 min 45 s** |
| **Aceptación (total)** | | | | **9 h 37 min** |
| **Revisión RDD (total)** | | | | **42 min 55 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `a38ee1a1` | perf(query): price the predicate of a path that filters its rows (R1) | T1 | 48 min 06 s | Plan (documento de ejecución) 8 min 08 s, Código y tests 39 min 58 s |
| `1624509c` | perf(query): tell a short posting's entry and memory in one step (R2) | T1 | 0 min 01 s | Código y tests 0 min 01 s |
| `ccd845a2` | perf(table): prepare an f32 query in f64 once for exact L2 (R3) |  | 0 min 00 s |  |
| `f621a228` | fix(table): count the prepared f32 query in the execution memory (R3) | T1, T4 | 4 h 07 min | Código y tests 0 min 12 s, Revisión RDD 0 min 43 s, Documentación 4 h 06 min |
| `bb3518b8` | fix(query): charge the predicate over the rows a limit reads, not their cost (codex R1) | T4, T5 | 2 h 19 min | Revisión RDD 17 min 56 s, Documentación 2 h 01 min |
| `c129fcd2` | fix(query): count a prepared query vector at its nearest and skip it for k 0 (codex R2) | T5 | 4 min 47 s | Revisión RDD 4 min 47 s |
| `37438944` | test(query): name the planner crossovers by their current thresholds (codex R4) | T5 | 0 min 38 s | Revisión RDD 0 min 38 s |
| `72c0647e` | fix(query): keep the query vectors of a plan whose other nearest gives rows (codex R2) | T5 | 15 min 39 s | Checks (fmt, clippy, suite de tests) 13 min 46 s, Revisión RDD 1 min 53 s |
| `a7a1062f` | perf(query): resolve the scan path of a prepared vector only when one is charged | T5 | 1 h 30 min | Checks (fmt, clippy, suite de tests) 1 h 30 min |
| `14953276` | fix(query): prepare the query vectors of a plan before the first row that holds them (codex R2) | T5 | 1 h 25 min | Checks (fmt, clippy, suite de tests) 1 h 06 min, Correcciones de hallazgos 18 min 45 s |
| `214453ce` | perf(query): keep the query vectors a query prepares when it opens in a ready slice | T5 | 51 min 33 s | Correcciones de hallazgos 51 min 33 s |
| `3a428d9d` | fix(query): prepare each distance of a plan for the node that reads it, fallibly (codex R2, R5) | T5 | 1 h 07 min | Revisión RDD 32 min 07 s, Correcciones de hallazgos 35 min 21 s |
| `fbdb52a7` | fix(query): find the distances each node of a plan reads when it compiles, never among an aggregate's results (codex R2, R6) | T5, codex-R4 | 45 min 22 s | Checks (fmt, clippy, suite de tests) 19 min 48 s, Revisión RDD 25 min 34 s |
| `1f22d21f` | fix(query): reserve the distance lists of a plan fallibly when it compiles (codex R6) | codex-R4, T5, codex-R5 | 29 min 20 s | Checks (fmt, clippy, suite de tests) 20 min 01 s, Revisión RDD 9 min 19 s |
| — | después del último commit | codex-R5, T5, T5-rdd, final | 23 min 45 s | Checks (fmt, clippy, suite de tests) 14 min 46 s, Revisión RDD 8 min 49 s, Cierre (informe y merge) 0 min 10 s |
| **Total** | | | **14 h 08 min** | |

Lectura: "Documentación" (6 h 07 min) y "Checks" (3 h 45 min) también absorben las esperas de las mediciones largas
en Linux. Durante esas esperas no se marcó otra fase en primer plano, así que el reparto por fase es aproximado. El
total activo sí se apoya solo en las marcas del registro.

## Change report (`7206929e..1f22d21f`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 734 | 94 | 606 | 96 | 10 |
| `crates/krummi-query` | 469 | 21 | 423 | 34 | 5 |
| **Total** | **1.203** | **115** | **1.029** | **130** | **15** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

No hubo previsión de líneas. El código de los planes creció con las cinco correcciones de R2, R5 y R6.

## Summary

Las consultas de vectores eligen mejor su camino y calculan más rápido. El planificador ahora cobra el predicado de cada
candidato sobre las filas que lee, así que W38 deja el recorrido completo por `ix_cat` y gana un 32 %. La búsqueda por
índice anuncia en un solo paso la entrada y la memoria de las listas cortas: W39 gana un 4-5 %. La distancia L2 sobre
`f32` prepara la consulta en `f64` una vez, con los mismos bits, y el umbral gana alrededor de un 9 %. Ese buffer se
cuenta en el presupuesto de memoria de la ejecución. En los planes, cada nodo prepara solo las distancias que lee,
antes de su primera fila y en su propia ruta (VQ5, VQ17). Las listas que lo deciden se calculan al compilar el plan,
con reservas falibles.

## Defaults chosen without asking

- `FILTER = 0.4`, la razón medida entre el coste del predicado y el de leer una fila, no un valor ajustado a W38 (L3).
- Los costes de lectura en disco (y `LOOK_BELOW`) escalan por 1 + FILTER, para que los cruces medidos en frío sigan
  siendo los medidos. No se tomó una medición en frío nueva (L3).
- El modelo de costes del explain sin valores (`diagnose.rs`, PE12) quedó sin cambios (L3).
- El `nearest_exact` directo no tiene presupuesto de ejecución y no cambió (L11).
- El default de L5 (no contar el buffer preparado) se revirtió en L11, porque S3 pide contarlo.
- Las etapas sin `nearest` cuentan los vectores preparados en la ruta de recorrido vigente (L25).
- No se midió la lectura de distancias en planes, porque ninguna carga del bench la ejecuta (L20).

## Pending (non-blocking)

- **Codex R3 (minor), aceptado tal como está por el usuario (2026-12-14).** Falta validar el modelo de costes con los
  datos fuera de la caché de páginas. Vaciar esa caché en Kubuntu requiere permisos de administrador y no se hizo. Los cruces en frío se conservan
  por construcción (escala 1 + FILTER), pero no se midieron de nuevo.
- `R4-preparing-per-row-check` (RDD, SUGGESTION): `Preparing` sigue consultando un `OnceLock` por distancia en cada
  fila después de preparar. Coste sin medir; solo afecta a planes.
- Ninguna carga del bench ejecuta planes con distancias, así que su rendimiento no está medido.

**Risk:** ninguno más allá de lo pedido. El cambio del modelo de costes y el cobro del buffer preparado son
requisitos de S1 y S3; la residencia en frío queda sin validar (pendiente de arriba).

## Manual cleanup

- Ramas locales de sondeo `wip/r1-probe` (`7b482bbe`) y `wip/r3-probe` (`437c4229`), con el ejemplo de diagnóstico
  `w38_paths.rs`. L3 y L8 citan sus ejecuciones en `work/runner/`. Se pueden borrar con `git branch -D`.
- Binarios del runner en `$HOME/krummi-runner/ab` de la máquina Linux (`vqp-*`, `vq-*`, `pc-head`).
- Logs de esta corrida en `work/` (ignorado por git): `codex-fix*-checks.log`, `final-checks.log`, `t4-*.log`.
