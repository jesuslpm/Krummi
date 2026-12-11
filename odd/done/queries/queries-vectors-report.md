# Vectores en las consultas (17.4): implementados y verificados, con la revisión cruzada de Codex aprobada; W38 sigue por debajo de 0,80

Informe de cierre de `queries-vectors` (2026-12-11). Enfoque de ejecución: ODD.
Origen: [queries-vectors.prd.md](../../../docs/prd/krummi/queries/queries-vectors.prd.md) (17.4, v1.0).
Documento de ejecución: [queries-vectors.md](queries-vectors.md).

Rama `feat/queries-vectors`, en la copia `C:\wt\krummi-queries-vectors`, creada en `94e2ad9c`; último commit `73707fe0`
(2026-12-11 15:13:47 UTC). Sin fusionar y sin publicar: queda para la revisión del usuario. La revisión cruzada de Codex
del código terminó aprobada en la ronda 5, con R1–R6 cerrados (L43).

## Resultado

- **Especificación:** S1 a S15 entregados en las tareas T1 a T12 (tabla de tareas del documento de ejecución). El
  verificador independiente final (L45), sobre `94e2ad9c..03d8b65d` y el documento entero: S1–S12, S14 y S15 PASS; S13
  PASS con el incumplimiento registrado de W38; sin bloqueos.
- **Checks finales:** el verificador observó a `03d8b65d` `cargo fmt --all --check` y `cargo clippy --workspace
  --all-targets -- -D warnings` limpios y `cargo test --workspace` con 1.960 pasan, 0 fallan, 38 ignorados (L45). Después
  se añadió un test, `vq3_a_distance_is_a_row_operand_in_a_quantifiers_where` (`73707fe0`), que pasó con su suite
  (`vectors`: 23 pasan). Al cerrar, a `73707fe0`: `cargo fmt --all --check` y `cargo clippy --workspace --all-targets --
  -D warnings` limpios, `cargo test --workspace` con 1.961 pasan, 0 fallan, 38 ignorados.
- **Aceptación (S13, AC-VQ15):** razón de cada carga frente a su búsqueda directa de 7.6, umbral 0,80:

  | Sistema | Código | W38 `consulta-vecinos-exactos` | W39 `consulta-vecinos-aproximados` | Fuente |
  |---|---|---|---|---|
  | Windows | `10282fbc`, antes de T10 | 0,331–0,375 | 0,0032–0,0035 | L27 (`work/t10/base1`) |
  | Windows | T10 (`dadee1c0`) | 0,673–0,777 | 0,828–1,013 | L27 (`work/t10/after1..3`, tres ejecuciones de cuatro rondas) |
  | Linux | `487dc58c` (banco completo) | **0,68** (180 frente a 262 búsquedas/s) | 0,95 (4.736 frente a 4.960) | L29, `work/runner/20261210T205258.964Z-487dc58ca115-run` |
  | Windows | `653c568c`, código de `487dc58c` (banco completo) | **0,74** (187 frente a 251) | 0,90 (4.714 frente a 5.193) | L29, `work/vq16/banco-windows.md` |
  | Windows | `0faba187` más el paso de 4 KiB descartado | no medida | 0,841–0,986 (tres ejecuciones de cuatro rondas) | L44, `work/t11-w39-1..3.log` |

  - **W38 no llega a 0,80 en ningún sistema:** el planificador elige el recorrido completo de la tabla (coste 183.048
    frente a 187.420 de `ix_cat`, estimación de 10.007 filas). El recorrido y el filtro solos cuestan unos 5,7 ms por
    búsqueda, frente a 0,44 ms a través del índice cubriente; con `ix_cat` forzado, W38 midió unos 0,93 (sonda de 300
    búsquedas). Recalibrar el planificador necesita las dos máquinas y el modelo de disco, y toca otras cargas: queda
    como seguimiento (L27). Codex lo trató como seguimiento de rendimiento aparte, no como hallazgo (`code.md`, CS14).
  - **W39 cumple:** T10 la llevó de 0,003 a unos 0,9 (L25, L27). La medición tras las correcciones de Codex se hizo con
    un binario que lleva además el paso de 4 KiB, que se descartó porque midió dentro del ruido frente a no llevarlo
    (L44). El A/B de las correcciones frente a `653c568c` dio W38 1,027 y W39 0,906 en 10 rondas, y W38 1,029 y W39
    0,914 en 20 rondas (8 de 20 más lentas); es un coste de W39 de alrededor del 8 % (L44).
  - **Bancos completos:** Linux cumplió 36 de 39 umbrales y Windows 34 de 39. Además de W38, fallan `consulta-lecturas`
    y `consulta-intervalos` (0,70 y 0,55 en Linux; 0,62 y 0,51 en Windows), los huecos conocidos de 17.3. En Windows
    también W36 0,77 y W37 0,19, con unas filas/s cinco veces por debajo de las de 17.3 mientras sus razones en Linux se
    mantienen (L29); las 10 rondas de N11 de W36 dieron 1,032, así que W36 es bimodal en Windows (L31).
  - **N11, base `94e2ad9c` frente a la rama:** Linux, 10 rondas (L31): W4 0,987, W21 1,077, W23 1,007, W24 1,026, W28
    0,984, W29 1,014, W30 1,003, W31 1,002, W33 0,979, W34 0,984, **W35 0,985** (las 10 rondas de la rama más lentas
    que la ronda más lenta de la base), W36 0,996, W37 0,990. Windows, 10 rondas (L31, L32): W36 1,032, W37 0,958, y
    las cargas de la primera ronda a más del 3 % entre 0,977 (W6) y 1,030 (W34); W35 1,016. Las diferencias de la
    primera ronda en los dos sistemas fueron ruido.
  - **pgvector (VQ16), en Linux** (`work/runner/20261211T061650.501Z-4e412506110b-run`; PostgreSQL 17.12, pgvector
    0.8.7, un hilo, 100 listas, 4 sondas, 100 medidas; L31), p50/p95 en ms:

    | Consulta | Krummi | pgvector |
    |---|---|---|
    | W38, exacta con `cat = v` | 5,84 / 6,04 | 4,57 / 5,24 |
    | W39, aproximada (recall@10) | 0,21 / 0,24 (0,152) | 0,96 / 1,62 (0,143) |
    | Umbral `l2 < 7.8` (135,8 filas por consulta) | 15,01 / 15,66 | 13,64 / 14,79 |

- **Revisiones y verificación:** 16 revisiones RDD aprobadas y un arranque detenido por `lens_context_budget_exceeded`
  (tabla RDD). Dos verificadores independientes: el de T1–T3 (L14) encontró dos bloqueos, corregidos en T3b y
  comprobados en su segunda pasada (L16); el final (L45), ninguno. Codex revisó el PRD en dos rondas antes de la
  ejecución y el código en cinco (sección de Codex).
- **Hallazgos corregidos por el camino:**
  - Verificador de T1–T3 (L14, L15): con una clave primaria `ci` o `ci_ai` cuyo texto cambia al plegarse, el camino
    aproximado daba 0 filas, porque las claves que pasan se codificaban sin plegar; y las filas que la búsqueda vuelve
    a leer por clave no contaban como examinadas.
  - La misma corrección hace que un `key_union` de un plan sobre una clave `ci` dé el orden de la tabla
    (`a, B, c, D`) en lugar de `B, D, a, c`: arregla una incoherencia de 17.2 (L16).
  - T10 (L25, L27): W39 metía cada clave que pasaba en un `Sorter` sin corte y W38 codificaba y cargaba cada fila y
    calculaba dos veces la distancia proyectada. Las consultas aleatorias detectaron una regresión del arreglo (un
    predicado residual vacío) antes del commit.
  - Codex R1–R6 (sección de Codex), entre ellos el bloqueo de memoria del camino aproximado, que necesitó cuatro
    correcciones.

## Cobertura de los criterios de aceptación

El documento de ejecución traza cada S# a sus criterios (sección *Specs*); el veredicto es el del verificador final
(L45).

| Spec | Criterios | Tests principales | Resultado |
|---|---|---|---|
| S1, S2, S3, S9, S10 | AC-VQ1, AC-VQ2, AC-VQ8, AC-VQ9, AC-VQ10, AC-CS2, AC-CS12 | `crates/krummi-query/tests/vectors.rs` | PASS |
| S4, S6 | AC-VQ3, AC-VQ7, AC-VQ11 | `tests/nearest.rs`, `tests/nearest_index.rs` | PASS |
| S5 | AC-VQ4, AC-VQ5, AC-VQ6 | `tests/nearest_index.rs` | PASS |
| S7, S8 | AC-VQ12, AC-VQ4 | `tests/nearest_index.rs` (`ac_vq12_*`, `vq10_*`, `vq11_*`) | PASS |
| S11 | AC-VQ14 | `tests/vectors.rs`, `tests/nearest_index.rs` | PASS |
| S12 | AC-VQ13 | `ac_vq13_*` y `vq15_*` | PASS |
| S13 | AC-VQ15 | bancos completos, N11, pgvector (*Resultado*) | PASS con W38 por debajo de 0,80, registrado |
| S14 | AC-VQ16, AC-CS6, AC-CS8, AC-CS10 | `random_plans.rs`, `fuzz.rs`, `vq17_*`, `ac_cs*` | PASS |
| S15 | anotaciones y guías | doc tests (L29) | PASS |

## Revisiones RDD

Hallazgos con su resolución completa en el registro del documento de ejecución (L7 a L46).

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `225ba0d8` (T1 entero, 3.220 líneas) | — | detenida: `lens_context_budget_exceeded` | sin autoridad; T1 se partió en `56fd72f7` y `0cfdb307`, mismo árbol (L7) | — |
| `94e2ad9c..56fd72f7` (T1, código) | riesgo, legibilidad, fiabilidad | aprobada | WARNING `R3-plan-project-distance-underflow`, `R3-vectorconstant-new-silently-null`, `R3-aggregate-default-name-ignores-to` y SUGGESTION `R2-misleading-list-of-vectors-arm`: corregidos en `cc6d61fb`; SUGGESTION `R2-silent-dim-clamp`: se mantiene, con su razón escrita y un test; WARNING `R2-missing-vector-tests` / `R3-no-vector-tests-in-candidate` y SUGGESTION `R2-stale-task-status`: sin cambio (los tests están en `0cfdb307`; la tabla es del orquestador) (L8) | `review-018a474f69df728d` |
| `56fd72f7..0cfdb307` (tests de T1) | fiabilidad | aprobada | WARNING `R3-threshold-noop`: corregido en `cc6d61fb` (L8) | `review-1eaa6b6a62da7fe2` |
| `94bcc177..2271a921` (T1b, T2; 2.499 líneas) | las cuatro | aprobada | WARNING `R2-nearest-k-limit-duplicated-in-text`, `R3-aggregate-default-name-depends-on-call-order`; SUGGESTION `R2-chain-nearest-conflict-shadowing`, `R2-operator-list-duplicated`: corregidos en `b144a052` (L11) | `review-c573b3638d8e8051` |
| `075213cd..83952d54` (T2b, T3; unas 2.250 líneas) | las cuatro | aprobada | WARNING `R1-001` / `R3-spilled-key-membership-rescans-without-control` / `R4-spilled-key-membership-rescan-unbounded` (un punto, tres lentes), `R2-found-comment-contradicts-skip`, `R2-threshold-decided-twice-with-different-counts`, `R3-primary-key-encoding-only-tested-with-i64` (que el verificador convirtió en bloqueo) y SUGGESTION `R3-write-transaction-nearest-among-untested`: corregidos en `a978773d`; WARNING `R3-duplicate-distance-aggregates-now-fail`: descartado (L15) | `review-896ba455a6c2c4f8` |
| `8e610935..a978773d` (T3b) | riesgo, resiliencia, fiabilidad | aprobada | WARNING `R4-001`, `R3-found-missing-row-damage-untested`; SUGGESTION `R1-001`, `R3-collation-order-only-ci-single-column`: corregidos en `d2bbe61b`; el texto de `R4-001` y `R1-001` no se guardó y el escritor leyó el rango con las lentes de resiliencia y riesgo (L17) | `review-5ef65508067e8199` |
| `0b879105..6c1d6b50` (T3c, T4; unas 1.040 líneas) | las cuatro | aprobada | WARNING `R2-dead-question-mark-on-path`, `R2-result-version-param-misnamed`, `R3-path-lost-on-failed-explained-execution` / `R4-failed-explain-reports-exact-path`, `R3-result-1-1-exact-not-required`; SUGGESTION `R2-path-name-overloaded`, `R2-schema-false-subschema-uncommented`: corregidos en `421d5c2b`; WARNING `R4-reader-requires-path-on-existing-explain-1-2`: descartado con evidencia (L20) | `review-be4a6c34df35d5c8` |
| `9e4de60b..2a3d74c3` (T4b, T5; unas 1.200 líneas) | riesgo, legibilidad, fiabilidad | aprobada | WARNING `R3-001`: descartado, fijado por un test; SUGGESTION `R3-002`, `R2-pairing-field-and-method-share-name`: corregidos en T6 (L23) | `review-f9c2d42a2fe90df3` |
| `e7501302..718e11fd` (T7; unas 1.440 líneas) | legibilidad, fiabilidad | aprobada | WARNING `R2-vi6-threshold-copy`, `R3-wait-ready-no-failure-exit`; SUGGESTION `R2-query-param-by-load`, `R2-truth-order-doc`, `R2-recall-literal-k`: corregidos en `dadee1c0`; SUGGESTION `R3-full-scale-approximate-path-unproved`: un test unitario y las mediciones completas (L27) | `review-61f972af811ef355` |
| `718e11fd..9ac0039b` (T6; unas 1.760 líneas con el registro) | riesgo, legibilidad, fiabilidad | aprobada | WARNING `R3-peak-budget-altered-candidate`; SUGGESTION `R2-duplicated-metric-name-mapping`, `R2-misplaced-project-comment`, `R2-projection-doc-id-always`: corregidos en `b6c13437`; SUGGESTION `R3-usage-counter-formula-pinned`, `R2-unexplained-reread-formula`: cerrados en T10, con la fórmula derivada de sus constantes (L27) | `review-68b724e07ba11185` |
| `10282fbc..487dc58c` (T10; unas 1.120 líneas) | resiliencia, legibilidad, fiabilidad | aprobada | WARNING `R2-copy-bytes-duplicates-admitted`: se mantiene (solo tests); `R3-past-bound-encode-panics`: descartado (el mismo valor llega al mismo `expect` al meter la fila); `R3-vector-rows-rereads-pending` / `R4-002`: se mantiene, seguimiento si crecen las filas pendientes; SUGGESTION `R2-query-filtered-by-arg-count`, `R2-rows-unreachable-message-inverted`, `R3-wait-ready-dead-worker-untested`, `R4-001`: informativas (L28) | `review-d6774d87583d9e8e` |
| `487dc58c..7c589867` (T8, `4e412506` y el registro) | legibilidad, fiabilidad | aprobada | SUGGESTION `R2-001`, `R2-002` (filas de T7, T10 y T8 de la tabla de tareas): aplicadas (L33) | `review-dc9e2331df3418f7` |
| `af604f32..52b95a55` (correcciones de la ronda 1 de Codex) | resiliencia, fiabilidad, legibilidad | aprobada | WARNING `R2-001`, `R3-001` / `R4-001` (reserva de la búsqueda y su liberación en el camino de error: leído, la libera), `R3-002`; SUGGESTION `R2-002`, `R2-003`, `R3-003`: informativas, sin descripción del proveedor; se mantienen (L36) | `review-03edbc5c4dcc20af` |
| `08236f30..470d0ea0` (vuelta a la búsqueda exacta, R1) | resiliencia, fiabilidad | aprobada | WARNING `R3-001`, `R3-002`, `R4-fallback-full-scan` (hueco ya registrado); SUGGESTION `R3-003`, `R4-fallback-unobservable`: informativas (L39) | `review-446a056854cbd549` |
| `470d0ea0..1199c494` (correcciones de la ronda 3) | resiliencia, fiabilidad | aprobada | tres SUGGESTIONs informativas, sin identificador registrado (L41) | `review-9b4c40f79f2019fe` |
| `1199c494..0faba187` (corrección de la ronda 4) | resiliencia, fiabilidad | aprobada | WARNING `R3-tiny-run-thrash` / `R4-beside-tiny-runs`, `R3-unconditional-fallback-key-spill` / `R4-fallback-eager-key-spill`; SUGGESTION `R3-tests-do-not-observe-mechanism`: registrados como seguimiento (cuestan rendimiento solo pasado el presupuesto de memoria) (L43) | `review-7eabb79135b845cb` |
| `0faba187..73707fe0` (último tramo: L44, L45 y el test del cuantificador) | fiabilidad | aprobada | ninguno | `review-2a526210ed742189` |

Los rangos empiezan en el commit que registra la revisión anterior, así que diez commits que solo cambian el documento
de ejecución y el registro de fases quedan fuera de toda revisión RDD: `94bcc177`, `075213cd`, `76e8f664`, `8e610935`,
`0b879105`, `9e4de60b`, `e7501302`, `10282fbc`, `af604f32` y `08236f30`. Los ocho primeros entran en el rango de la
ronda 1 de Codex (`94e2ad9c..af604f32`) y `08236f30` en el de la ronda 2. La evaluación del último tramo dio riesgo
medio, `under_budget`, y se revisó igualmente como último tramo (L46).

## Revisión cruzada de Codex

**PRD** ([informe](../../../docs/reviews/queries-vectors/2026-12-10-prd.md), [seguimiento](../../../docs/reviews/queries-vectors/2026-12-10-prd-02.md),
[resoluciones](../../../docs/reviews/queries-vectors/2026-12-10-prd-resolutions.md)), antes de la ejecución: R1 (major,
la comparación de un `nearest` cuando la proyección oculta qué filas se dieron) se corrigió tras la decisión del usuario
de juzgar los valores visibles; R2 (minor, la copia propia de la columna vector que faltaba en las anotaciones) se
corrigió. La ronda 2 verificó los dos y aprobó.

**Código** ([resoluciones](../../../docs/reviews/queries-vectors/2026-12-11-code-resolutions.md)):

| Ronda | Informe | Rango | Estado | Hallazgos → disposición → commit |
|---|---|---|---|---|
| 1 | [code](../../../docs/reviews/queries-vectors/2026-12-11-code.md) | `94e2ad9c..af604f32` | cambios pedidos | R1 blocker, el `nearest` aproximado fuera del presupuesto de memoria → corregido en `aae65f25`; R2 major, la comparación empataba filas `l2` por la distancia redondeada → `1134dfae`; R3 major, `nearest` cargaba como examinadas filas aún no leídas → `aae65f25`; R4 minor, los planes aceptaban claves y agregados de distancia repetidos → `1b09319f`; R5 minor, la espera de índice listo del banco no estaba acotada → `37a42b33` |
| 2 | [code-02](../../../docs/reviews/queries-vectors/2026-12-11-code-02.md) | `af604f32..08236f30` | cambios pedidos; envoltorio `violation` por `refs` (L37) | R2–R5 verificados; R1 abierto: en un almacén en disco el camino aproximado fallaba donde VQ17 pide desbordar → `41272866` (vuelta a la búsqueda exacta) |
| 3 | [code-03](../../../docs/reviews/queries-vectors/2026-12-11-code-03.md) | `08236f30..470d0ea0` | cambios pedidos | R1 abierto: la vuelta de un plan conservaba la reserva de su conjunto de claves → `2947eb8d`; R6 nuevo, major: la vuelta empezaba otra asignación de desbordamiento → `2947eb8d` |
| 4 | [code-04](../../../docs/reviews/queries-vectors/2026-12-11-code-04.md) | `470d0ea0..1199c494` | cambios pedidos | R6 verificado; R1 abierto: con filas que ocupan casi todo un presupuesto pequeño, el conjunto de claves no desbordaba → `f5c65f77` |
| 5 | [code-05](../../../docs/reviews/queries-vectors/2026-12-11-code-05.md) | `1199c494..0faba187` | **aprobada** | R1 verificado; R1–R6 cerrados |

El tramo final `0faba187..73707fe0` (un test y entradas del registro) no tuvo seguimiento de Codex (L46).

## Hallazgos repetidos

La ejecución añadió 78 hallazgos al catálogo (`docs/methodology/review-findings.tsv`): 70 de RDD, 6 de la revisión del
código de Codex y 2 de la del PRD. `python -I scripts/docs/review_patterns.py check`: «Catálogo válido: 1555
hallazgos». Patrones de esta ejecución que aparecen en tres o más features
(`review_patterns.py report --feature queries-vectors`):

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `weak-test-assertion` | 37 | 93 | RR1 |
| `untested-code-path` | 37 | 89 | RR2 |
| `misleading-name-or-wording` | 26 | 67 | RR6 |
| `undocumented-rationale` | 26 | 53 | RR5 |
| `doc-claim-unsupported` | 23 | 34 | RR4 |
| `duplicated-logic` | 21 | 46 | RR7 |
| `error-path-untested` | 17 | 27 | RR2 |
| `cross-document-annotation-gap` | 16 | 18 | RR18 |
| `brittle-test-coupling` | 14 | 31 | RR1 |
| `doc-formatting-slip` | 14 | 24 | RR4 |
| `unenforced-invariant` | 13 | 25 | RR12 |
| `hang-or-missing-timeout` | 13 | 20 | RR13 |
| `limit-not-enforced` | 12 | 30 | RR10 |
| `magic-number-unnamed` | 12 | 21 | RR5 |
| `panic-on-unexpected-input` | 12 | 20 | RR8 |
| `repeated-work-per-row` | 12 | 16 | RR14 |
| `error-swallowed-silently` | 11 | 21 | RR8 |
| `wrong-error-class-or-message` | 11 | 16 | RR8 |
| `underspecified-requirement` | 10 | 13 | RR19 |
| `anonymous-tuple-or-parameter` | 9 | 16 | RR6 |
| `resource-not-released` | 9 | 14 | RR10 |
| `infallible-allocation-abort` | 9 | 13 | RR8 |
| `damage-not-detected` | 7 | 16 | RR12 |
| `inconsistent-rule-in-parallel-paths` | 7 | 13 | RR7 |
| `dead-or-unused-code` | 7 | 8 | RR7 |
| `identity-collision-or-conflation` | 7 | 8 | RR12 |
| `superlinear-work` | 6 | 11 | RR14 |
| `process-log-unclear` | 6 | 9 | RR4 |
| `implementation-differs-from-spec` | 5 | 11 | RR16 |
| `eager-work-before-need` | 5 | 5 | RR14 |

Todos los patrones repetidos tienen regla, así que no se propone ninguna nueva. Dos se repitieron aunque su regla los
cubre, señal de que conviene reescribirlas:

- **RR10, `limit-not-enforced`:** el bloqueo R1 de Codex y R6 son el presupuesto de memoria y de desbordamiento de un
  camino que reutiliza un algoritmo de la tabla (la búsqueda de 7.6) dentro de una ejecución con presupuesto; R1 necesitó
  cuatro correcciones. 17.3 tuvo el mismo patrón en su R1 de Codex (el espacio de los patrones `like` fuera del
  presupuesto). La regla podría nombrar ese caso: un algoritmo de una capa inferior que entra en una ejecución con
  presupuesto carga su memoria y su desbordamiento como el resto de operadores, incluida la vuelta a otro camino.
- **RR7, `inconsistent-rule-in-parallel-paths`:** tres hallazgos (R2 y R4 de Codex, y el umbral de VI6 decidido dos
  veces en RDD). R4 es justo el caso que nombra la regla: el enlazador de planes no llamaba a `repeated_distance` del de
  consultas. La regla podría pedir que una comprobación nueva del enlazador de consultas se busque también en el de
  planes, y al revés.

## Tiempo

- Estimación: 16 h a 26 h. Arranque confirmado: 2026-12-10 10:58 UTC (el documento de ejecución dice 10:58:06; el
  registro de fases empieza a las 10:58:23). Fin del registro de fases: 2026-12-11 15:14:49 UTC.
- **Activo desde el arranque: 20 h 29 min**, dentro de la estimación. Las fases que más tiempo llevaron: código y
  tests, 6 h 36 min (32 %); revisión RDD, 5 h 52 min (29 %); correcciones de hallazgos, 4 h 18 min (21 %). La fase de
  revisión RDD está por encima de lo que costaron las revisiones, porque el primer plano no se volvió a marcar en tres
  tramos:
  - de 11:40:50 a 14:51:45 del 2026-12-11 (3 h 11 min) incluye la ronda 5 de Codex y, desde las 11:59, los A/B y la
    bisección de W39 de L44, que corrieron en segundo plano;
  - de 08:53:11 a 09:52:11 incluye la escritura de la vuelta a la búsqueda exacta de R1 (`41272866`, 56 min 43 s en
    la tabla por commit);
  - las cinco rondas de Codex (1 h 36 min en segundo plano) caen bajo esa fase.

  Correcciones de hallazgos incluye T10 (el rendimiento de W38 y W39, 1 h 41 min en sus cuatro commits) y las
  correcciones de Codex.
- Esperas: 7 h 46 min, de 2026-12-10 22:29:34 a 2026-12-11 06:16:16 UTC. Una actualización de Windows reinició la
  máquina hacia las 22:29 y el usuario reanudó la sesión; el A/B de N11 de 10 rondas en Windows murió en su primera
  ronda y se repitió (L31). No es una espera por una pregunta: durante la ejecución no se hizo ninguna (L3).

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 4 min 34 s | 0 % | 1 |
| Código y tests | 6 h 36 min | 32 % | 6 |
| Aceptación | 2 h 56 min | 14 % | 2 |
| Verificación independiente | 41 min 16 s | 3 % | 2 |
| Revisión RDD | 5 h 52 min | 29 % | 13 |
| Correcciones de hallazgos | 4 h 18 min | 21 % | 5 |
| **Total activo** | **20 h 29 min** | **100 %** | **29** |

- Inicio: 2026-12-10 10:58:23 +00:00. Fin: 2026-12-11 15:14:49 +00:00.
- Arranque confirmado: 10:58:23. Activo desde el arranque: **20 h 29 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario (fuera del activo): 7 h 46 min.
  - 22:29:34–06:16:16 (7 h 46 min): Windows update restarted the machine; session resumed by the user

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | bench Windows | 20:51:47 | 20:51:47 | 0 min 00 s |
| Aceptación | bench Linux | 20:47:03 | 20:52:34 | 5 min 31 s |
| Aceptación | bench Windows retry | 20:51:54 | 21:11:38 | 19 min 44 s |
| Aceptación | bench Linux retry | 20:52:56 | 21:19:59 | 27 min 03 s |
| Aceptación | N11 Windows round 1 | 21:12:00 | 21:20:03 | 8 min 03 s |
| Aceptación | N11 Linux round 1 | 21:20:57 | 21:21:22 | 0 min 25 s |
| Aceptación | N11 Windows round 1 retry | 21:20:38 | 21:28:43 | 8 min 05 s |
| Aceptación | N11 Linux round 1 retry | 21:21:33 | 21:44:30 | 22 min 57 s |
| Aceptación | N11 Windows round 1 retry 2 | 21:29:31 | 21:46:26 | 16 min 55 s |
| Aceptación | N11 Windows W36 10 rounds | 21:46:40 | 22:25:44 | 39 min 04 s |
| Aceptación | N11 Windows 10 rounds | 22:25:58 | 22:29:34 | 3 min 36 s |
| Aceptación | N11 Linux 10 rounds | 21:44:44 | 00:19:36 | 2 h 34 min |
| Aceptación | pgvector Linux | 06:16:48 | 06:17:12 | 0 min 24 s |
| Aceptación | N11 Windows 10 rounds retry | 06:16:30 | 07:30:15 | 1 h 13 min |
| Checks (fmt, clippy, suite de tests) | final checks | 07:30:50 | 07:48:29 | 17 min 39 s |
| Revisión RDD | codex-R1 | 07:48:37 | 08:06:53 | 18 min 16 s |
| Checks (fmt, clippy, suite de tests) | checks of the Codex R1 fixes | 08:31:25 | 08:52:39 | 21 min 14 s |
| Revisión RDD | codex-R2 | 08:55:22 | 09:16:46 | 21 min 24 s |
| Checks (fmt, clippy, suite de tests) | checks of the Codex R2 fix | 09:29:53 | 09:51:47 | 21 min 54 s |
| Revisión RDD | codex-R3 | 09:53:08 | 10:13:33 | 20 min 25 s |
| Checks (fmt, clippy, suite de tests) | checks of the Codex R3 fixes | 10:33:01 | 10:53:00 | 19 min 59 s |
| Revisión RDD | codex-R4 | 10:54:11 | 11:12:30 | 18 min 19 s |
| Checks (fmt, clippy, suite de tests) | checks of the Codex R4 fix | 11:22:07 | 11:40:49 | 18 min 42 s |
| Revisión RDD | codex-R5 | 11:41:50 | 11:59:36 | 17 min 46 s |
| Aceptación | W38 W39 A/B after the Codex fixes | 11:59:57 | 12:18:47 | 18 min 50 s |
| Aceptación | W39 A/B 20 rounds | 12:18:59 | 12:54:57 | 35 min 58 s |
| Aceptación | W39 A/B stepped footprint | 12:56:22 | 13:33:12 | 36 min 50 s |
| Aceptación | W39 bisect | 13:33:34 | 14:47:57 | 1 h 14 min |
| Aceptación | W39 vs direct after fixes | 14:48:46 | 14:51:11 | 2 min 25 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **1 h 39 min** |
| **Aceptación (total)** | | | | **9 h 08 min** |
| **Revisión RDD (total)** | | | | **1 h 36 min** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `1fb84fa1` | docs(odd): start the vectors in queries execution (17.4) | T1 | 4 min 43 s | Exploración y mapa 4 min 34 s, Código y tests 0 min 09 s |
| `56fd72f7` | feat(query): add vector parameters and the distance operand (17.4) | T1, RDD T1 | 1 h 26 min | Código y tests 1 h 24 min, Revisión RDD 1 min 16 s |
| `0cfdb307` | test(query): cover vector parameters and the distance operand (17.4) |  | 0 min 00 s |  |
| `94bcc177` | docs(odd): record the T1 reviews of the vectors in queries execution | RDD T1 | 5 min 24 s | Revisión RDD 5 min 24 s |
| `cc6d61fb` | fix(query): address the T1 review findings of the vectors in queries (17.4) | T1b, T2 | 9 min 38 s | Código y tests 9 min 38 s |
| `b8fef70c` | feat(query): add the nearest operator of the plans (17.4) | T1b, T2 | 41 min 32 s | Código y tests 41 min 32 s |
| `2271a921` | feat(query): add the nearest node of the queries (17.4) | T1b, T2 | 28 min 17 s | Código y tests 28 min 17 s |
| `075213cd` | docs(odd): record the T2 review of the vectors in queries execution | T1b, T2, RDD T1b, T2 | 3 min 23 s | Código y tests 0 min 36 s, Revisión RDD 2 min 47 s |
| `b144a052` | fix(query): address the T2 review findings of the vectors in queries (17.4) | RDD T1b, T2, T2b, T3 | 21 min 32 s | Código y tests 20 min 47 s, Revisión RDD 0 min 45 s |
| `83952d54` | feat(query): search a nearest through its vector index (17.4) | T2b, T3 | 1 h 12 min | Código y tests 1 h 12 min |
| `76e8f664` | docs(odd): record the T3 review of the vectors in queries execution | T2b, T3, RDD T2b, T3 | 3 min 08 s | Código y tests 0 min 31 s, Revisión RDD 2 min 37 s |
| `8e610935` | docs(odd): record the T1-T3 verification of the vectors in queries execution | RDD T2b, T3, T1-T3 | 18 min 15 s | Verificación independiente 18 min 11 s, Revisión RDD 0 min 04 s |
| `a978773d` | fix(query): address the T3 review and verification findings of the vectors in queries (17.4) | T1-T3, T3b | 42 min 13 s | Verificación independiente 0 min 01 s, Correcciones de hallazgos 42 min 12 s |
| `0b879105` | docs(odd): record the T3b review and recheck of the vectors in queries execution | T3b, RDD T3b, recheck | 2 min 04 s | Revisión RDD 1 min 35 s, Correcciones de hallazgos 0 min 29 s |
| `d2bbe61b` | fix(query): tick the entries a search through an index reads and hold them fallibly (17.4) | T3c, T4 | 6 min 30 s | Código y tests 6 min 30 s |
| `6c1d6b50` | feat(query): explain the path of a nearest and say whether a result was exact (17.4) | T3c, T4 | 35 min 43 s | Código y tests 35 min 43 s |
| `9e4de60b` | docs(odd): record the T4 review of the vectors in queries execution | T3c, T4, RDD T3c, T4 | 1 min 41 s | Código y tests 0 min 29 s, Revisión RDD 1 min 12 s |
| `421d5c2b` | fix(query): keep the approximate path of a failed nearest and tighten result/1.1 (17.4) | T4b, T5 | 25 min 30 s | Código y tests 25 min 30 s |
| `2a3d74c3` | feat(query): describe vector index metrics, write i8 scales and compare nearest results (17.4) | T4b, T5 | 22 min 15 s | Código y tests 22 min 15 s |
| `e7501302` | docs(odd): record the T5 review of the vectors in queries execution | T4b, T5, RDD T4b, T5 | 1 min 59 s | Código y tests 0 min 36 s, Revisión RDD 1 min 23 s |
| `a3dcce87` | feat(bench): add the nearest neighbour query loads W38 and W39 (17.4) | T6, T7 | 22 min 34 s | Código y tests 22 min 34 s |
| `718e11fd` | feat(bench): compare the vector queries with pgvector (17.4) | T6, T7 | 0 min 06 s | Código y tests 0 min 06 s |
| `a44f6073` | fix(query): give the vector column of a query nearest as an owned copy (17.4) | T6, T7 | 22 min 06 s | Código y tests 22 min 06 s |
| `ee54c0a3` | test(query): extend the random queries and the fuzz with vectors (17.4) | T6, T7 | 0 min 05 s | Código y tests 0 min 05 s |
| `9ac0039b` | docs(odd): record T6, T7 and the nearest overhead diagnosis of the vectors in queries execution | T6, T7 | 0 min 57 s | Código y tests 0 min 57 s |
| `10282fbc` | docs(odd): record the T6 and T7 reviews of the vectors in queries execution | T6, T7, RDD T7, T6 | 3 min 43 s | Código y tests 0 min 08 s, Revisión RDD 3 min 35 s |
| `8d1a0282` | perf(query): search a nearest with a bounded top-k and stream its passing rows (17.4) | T10 | 1 h 20 min | Correcciones de hallazgos 1 h 20 min |
| `b6c13437` | fix(query): count an altered candidate's rows once at the budget's peak (17.4) | T10 | 0 min 06 s | Correcciones de hallazgos 0 min 06 s |
| `dadee1c0` | fix(bench): derive the vector loads' path from VI6's threshold (17.4) |  | 0 min 00 s |  |
| `487dc58c` | docs(odd): record T10, the nearest performance of the vectors in queries execution | T10 | 20 min 50 s | Correcciones de hallazgos 20 min 50 s |
| `bbae3011` | docs: annotate the earlier PRDs and design documents with the changes of the vectors in queries (17.4) | T10, RDD T10, T7 measurements | 7 min 06 s | Aceptación 1 min 42 s, Revisión RDD 3 min 23 s, Correcciones de hallazgos 2 min 01 s |
| `653c568c` | docs(guides): describe the owned vector column of a query's nearest and point to the vector queries | T7 measurements | 1 min 57 s | Aceptación 1 min 57 s |
| `4e412506` | fix(bench): decode the workers' UTF-8 output in the load A/B script on Windows (17.4) | T7 measurements | 29 min 55 s | Aceptación 29 min 55 s |
| `7c589867` | docs(odd): record the N11 A/B and the pgvector comparison of the vectors in queries execution | T7 measurements, T7 measurements, resumed | 2 h 23 min | Aceptación 2 h 23 min |
| `af604f32` | docs(odd): record the last RDD review of the vectors in queries execution | RDD of the last slice | 0 min 52 s | Revisión RDD 0 min 52 s |
| `37a42b33` | fix(bench): bound the vector index readiness wait by its limit while the worker stays busy (17.4) | RDD of the last slice, Codex R1 findings | 1 h 21 min | Revisión RDD 36 min 08 s, Correcciones de hallazgos 45 min 25 s |
| `1b09319f` | fix(query): reject repeated distance sort keys and aggregates in plans as in queries (17.4) |  | 0 min 00 s |  |
| `1134dfae` | fix(query): tie l2 sort keys of a comparison by the squared distance the sort compares (17.4) | Codex R1 findings | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `aae65f25` | fix(query): keep an approximate nearest in the memory budget and examine its rows as they are read (17.4) |  | 0 min 00 s |  |
| `52b95a55` | docs(reviews): record the Codex code review of the vectors in queries and its first resolutions | Codex R1 findings, RDD of the Codex R1 fixes | 0 min 48 s | Revisión RDD 0 min 39 s, Correcciones de hallazgos 0 min 09 s |
| `08236f30` | docs(odd): record the RDD review of the Codex fixes of the vectors in queries | RDD of the Codex R1 fixes | 1 min 32 s | Revisión RDD 1 min 32 s |
| `41272866` | fix(query): fall back to the exact search when an approximate nearest uses up the memory budget (17.4) | RDD of the Codex R1 fixes | 56 min 43 s | Revisión RDD 56 min 43 s |
| `470d0ea0` | docs(reviews): record the second Codex review round of the vectors in queries |  | 0 min 00 s |  |
| `2947eb8d` | fix(query): share one spill budget among the sorts of a nearest and let them make room for each other (17.4) | RDD of the Codex R1 fixes, RDD of the R1 fallback, Codex R3 findings | 1 h 01 min | Revisión RDD 21 min 59 s, Correcciones de hallazgos 39 min 12 s |
| `1199c494` | docs(reviews): record the third Codex review round of the vectors in queries |  | 0 min 00 s |  |
| `f5c65f77` | fix(query): let a nearest's sorts spill each other below the run floor and spill its keys before a fallback (17.4) | Codex R3 findings, RDD of the round 3 fixes, Codex R4 findings | 47 min 33 s | Revisión RDD 19 min 32 s, Correcciones de hallazgos 28 min 01 s |
| `0faba187` | docs(reviews): record the fourth Codex review round of the vectors in queries | Codex R4 findings | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `f7794660` | docs(reviews): record the approval of the Codex review of the vectors in queries | RDD of the round 4 fix | 19 min 15 s | Revisión RDD 19 min 15 s |
| `03d8b65d` | docs(odd): record the W39 cost of the review fixes (L44) | RDD of the round 4 fix | 2 h 51 min | Revisión RDD 2 h 51 min |
| `73707fe0` | test(query): pin a distance inside a quantifier's where (17.4) | RDD of the round 4 fix, T9 | 22 min 06 s | Verificación independiente 22 min 02 s, Revisión RDD 0 min 04 s |
| — | después del último commit | T9 | 1 min 02 s | Verificación independiente 1 min 02 s |
| **Total** | | | **20 h 29 min** | |

La fila de `03d8b65d` (2 h 51 min de revisión RDD) es casi toda la espera de los A/B y la bisección de W39 en segundo
plano (L44), y la de `41272866`, la escritura de la vuelta a la búsqueda exacta: en los dos tramos el primer plano no
se volvió a marcar.

## Informe de cambios (`94e2ad9c..73707fe0`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 8.590 | 364 | 7.418 | 892 | 26 |
| `crates/krummi` | 4.162 | 393 | 3.372 | 613 | 30 |
| `crates/krummi-bench` | 1.236 | 77 | 942 | 205 | 11 |
| `docs` | 1.064 | 29 | — | — | 25 |
| `odd` | 713 | 0 | — | — | 2 |
| `scripts` | 153 | 14 | 105 | 38 | 3 |
| `README.md` | 19 | 4 | — | — | 1 |
| **Total** | **15.937** | **881** | **11.837** | **1.748** | **98** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin lockfiles, generados ni binarios. El documento de ejecución no registró una previsión de líneas.

## Resumen

Las consultas de Krummi buscan ya por vectores. Un parámetro de tipo vector y el miembro `distance` de un operando dan
la distancia de una columna vector a un vector de la consulta, con las métricas de 7.6 y los mismos bits en todas las
plataformas y planes. La distancia sirve en filtros (también en el `where` de un cuantificador), columnas, claves de
orden y agregados. El nodo `nearest` da las `k` filas más cercanas de las que pasan el filtro, en orden y con empates
por clave primaria. Con el permiso `approximate` y un índice vectorial de la misma columna y métrica, busca a través
del índice entre las filas que pasan (VI6); si no, de forma exacta. El cursor dice si el resultado fue exacto, la
explicación da el camino de cada `nearest` y la comparación juzga un resultado aproximado contra el resultado exigido
por VQ6. Decisiones técnicas principales:

- la distancia es una extracción preparada una vez por ejecución;
- `nearest` es un `Sorter` top-k con cota, que rechaza una fila antes de medirla o cargarla;
- el camino aproximado de una consulta lee su entrada solo hasta el umbral de VI6 y pregunta el predicado entero a cada
  candidato; el de un plan conserva un conjunto de claves que desborda como `key_union`;
- la memoria de la búsqueda a través del índice se carga al presupuesto y, pasado este, se vuelve a la búsqueda exacta,
  que desborda a disco compartiendo con el resto del `nearest` una sola asignación de desbordamiento.

## Decisiones tomadas sin preguntar

Durante la ejecución no se hizo ninguna pregunta (L3). Decisiones registradas en el log:

- **Cursor sin `nearest`:** sigue la regla de VQ11, desconocido antes de la primera lectura y tras un fallo, exacto una
  vez leído; el «siempre exacta» del PRD se lee como su respuesta conocida (L18, L19).
- **Posición de la comprobación del vector cero con `cosine` (VQ13):** toma la posición del portador, así que va antes
  de `k` aunque un `nearest` escrito a mano ponga `k` antes de `distance`; la redacción de VQ13 es ambigua (L14).
- **Textos de `found` y `expected`:** un parámetro vector fuera de `to` falla en la referencia con su descriptor en
  `found`; los `expected` sin comillas siguen en inglés como en 17.3; las métricas admitidas se escriben «l2 o dot»,
  «cosine» o «hamming» (L6); un `index` sobre otra columna o métrica da `found` `"{column} con {metric}"` (L12).
- **Nombres por defecto de los agregados de la API fluida:** añaden la métrica (L6) y el número de cada vector de
  consulta distinto entre los agregados, en su orden (`min_f_l2_0`), así que no dependen del orden de las llamadas
  (L8, L11).
- **Fondo de sondas del camino aproximado sin cargar al presupuesto, como en 7.6** (L12, L17). La corrección de R1 de
  Codex lo dejó atrás: la búsqueda informa de toda su memoria con `Step::Memory` (L35).
- **`comparison/1.1` con una columna `i8`:** una comparación es `comparison/1.1` cuando las columnas de Q o de C (las
  de C si se ejecutó) tienen una columna vector `i8`, también cuando es admisible (L21).
- **pgvector y la carga de umbral:** radio 7,8, unas 85 de 100.000 filas por consulta (L24); IVFFlat con las listas y
  sondas de Krummi, 100 listas y 4 sondas (L24, L31). La comparación corrió en Linux, en Docker en el runner (L31).
- **Orden de una clave primaria `ci` en `key_union` y `top_k` de un plan:** ahora es el de la tabla, una incoherencia
  de 17.2 que la corrección de T3b arregló (L15, L16).
- **Búsqueda exacta de 7.6 y `-0`:** la búsqueda exacta de 7.6 da `-0` para algunas distancias `dot`; las consultas
  dan `+0` como dice VQ3, y AC-VQ1 compara con esa normalización (L6).
- **Planificador sin recalibrar para W38 y sin caché por sentencia** (no medida como significativa) (L27).
- **Espera de índice listo del banco:** primero falla en cuanto el trabajador muere, sin test porque el banco no puede
  terminarlo (L27); después, R5 de Codex la acotó por su límite también con el trabajador ocupado (L35).
- **Vuelta a la búsqueda exacta pasado el presupuesto de memoria:** primero, la búsqueda aproximada fallaba con límite
  excedido, documentado en `through_index` (L35); tras la ronda 2 de Codex, devuelve su memoria y el `nearest` vuelve a
  la búsqueda exacta, que desborda en disco (L37, L38).
- **Una sola asignación de desbordamiento para los ordenamientos de un `nearest`** (R6, L40); al empezar una vuelta, el
  conjunto de claves en memoria se escribe a un archivo aunque quepa (L42, L43).
- **El bucle de Codex siguió tras el `violation` de la ronda 2,** causado por `refs/remotes/origin/main`, que movió
  otra sesión; no se revirtió nada (L37).
- **R1 y R3 de la ronda 1 en un solo commit,** `aae65f25`, porque los dos están en `query/nearest.rs` (L35).
- **Coste de W39 de las correcciones de las revisiones** (alrededor del 8 % de la sentencia frente a la rama anterior a
  las correcciones), registrado como seguimiento (L44).
- **El paso de 4 KiB del informe de memoria se descartó:** midió dentro del ruido (L44).
- **Sin seguimiento de Codex del último tramo** (un test y entradas del log tras la aprobación de Codex en `f5c65f77`)
  (L46).
- Otras de T2 y T3: un `k` que no es `u64` falla en `/root/k`, como dice la tabla de códigos (L9); un `nearest`
  vuelve a leer las filas por clave como lecturas de clave primaria y, desde T3b, como filas examinadas (L12, L15).

## Pendiente (no bloqueante)

- **W38 por debajo de 0,80** (0,68 en Linux, 0,74 en Windows): el planificador elige el recorrido. Recalibrarlo
  necesita las dos máquinas y el modelo de disco y toca otras cargas (L27). No bloquea: CS14 hace de un umbral
  incumplido un cambio aparte.
- **Coste de W39 de la contabilidad de memoria y la vuelta a la búsqueda exacta,** alrededor del 8 % frente a la rama
  anterior a las correcciones; W39 sigue por encima de 0,80 (L44).
- **La vuelta a la búsqueda exacta recorre la tabla entera** aunque la entrada de la consulta fuera un intervalo de
  índice (resoluciones de la ronda 2, `R4-fallback-full-scan` de L39). Solo pasa pasado el presupuesto de memoria.
- **La vuelta cuando la cuenta de claves pendientes agota el presupuesto no tiene test** (resoluciones de la ronda 2).
- **Seguimientos de RDD de L43:** un ordenamiento forzado a desbordar por debajo del mínimo de una tanda puede escribir
  tandas pequeñas y multiplicar archivos, y la vuelta escribe el conjunto de claves a un archivo aunque quepa. Cuestan
  rendimiento solo pasado el presupuesto de memoria.
- **El recuento sin filtro del camino aproximado lee cada fila pendiente por clave,** como la búsqueda directa de 7.6;
  seguimiento si las filas pendientes crecen (L28).
- **W35 0,985 en Linux:** las 10 rondas de la rama más lentas que la más lenta de la base. La causa probable es la
  salida temprana de T10 en el `Sorter` compartido, que codifica la primera clave de cada fila y otra vez la de una fila
  admitida. Está por debajo del 3 % y en Windows da 1,016: queda registrada, sin cambio (L31, L32).
- **El verificador final no hizo un diferencial de los comandos de 17.1–17.3 contra la base;** sus suites pasan con sus
  bytes (L45).
- **Rama sin fusionar y sin publicar:** queda para la revisión del usuario. Este informe no autoriza fusionar ni
  publicar.

**Risk:** ítems 3 y 4 (L13, L15, L16):

- ítem 3, contratos: versiones nuevas de los documentos, `store/1.2` con `metric`, `result/1.1` y `comparison/1.1`
  con la escala `i8`, todo pedido por VQ14; el orden de una clave `ci` en `key_union` y `top_k` de un plan, que cambia
  al de la tabla; el `Sorter` compartido;
- ítem 4: el estado del índice vectorial que ve una ejecución.

Los cubren los tests y los dos verificadores.

## Limpieza manual

- `work/ab` (47 MB): los A/B de N11 y de las correcciones (`n11-windows-*.md`, `fixes-*.md`, `step-w39-20.md`,
  `bisect-*.md`) y sus binarios.
- `work/vq16`: el informe del banco completo de Windows (`banco-windows.md`).
- `work/t11-w39-1.log`, `work/t11-w39-2.log`, `work/t11-w39-3.log`: las tres ejecuciones de W39 frente a su búsqueda
  directa de L44.
- `work/ravendb-7.2.7`: el clon de RavenDB que usa el banco de Voron; se puede borrar si no se van a repetir mediciones
  con Voron.
- `work/bench` (vacío) y `work/runner` (las carpetas de evidencia del runner citadas arriba).
- En la máquina Linux, `~/krummi-runner/bench-stores` (L29), los almacenes del banco completo; tamaño no medido desde
  aquí.
