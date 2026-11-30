# Optimización de consultas: W34 un 8 % más rápida, verificada, en la rama sin fusionar

Informe de cierre de `queries-optimization` (2026-11-30). Enfoque de ejecución: ODD.
Fuente de producto: sin PRD, porque es una optimización sin cambio de producto (`CLAUDE.md`). El origen es el
análisis de rendimiento de Codex,
[2026-11-30-code.md](../../../docs/reviews/queries-optimization/2026-11-30-code.md). Documento de ejecución:
[queries-optimization.md](queries-optimization.md).

El trabajo quedó en la rama `feat/queries-single-table`, en el worktree `C:\wt\krummi-queries-single-table`, sin
fusionar y sin subir nada. La base de la corrida es `83e6bd7a`. El último commit de código es `e0480dcd`.

## Resultado

- **Especificación.** Esto se entregó en cada especificación:

  | Especificación | Qué se entregó |
  |---|---|
  | S2 (R4) | Cada fila de un flujo se lee en su lugar del lote. Si el lote anterior dejó una fila ahí, la nueva ocupa su lugar sin construir otra; si no, se lee en un lugar vacío. |
  | S1 (R1) | Se descartó por medición: empeoraba W34 un 15 %. |
  | S3 (R2 y el costo fijo de W33) | Se descartó: no hubo ninguna palanca por encima del ruido. |
  | S4 | Las cargas de consulta se midieron contra sus operaciones directas, y N11 no muestra regresión. |
  | S5 | RDD, Codex y este informe. |

  La suite de `d6ea3cf0` dio 1.525 pruebas pasadas, 0 fallidas y 38 ignoradas. `fmt` y `clippy` salieron limpios.
- **Medición.** Se hizo en Kubuntu, con ciclos de CPU contados dentro de cada lado y la base y la rama alternadas en
  la misma sesión (L4, L9):

  | Carga | Base (Mciclos) | Rama (Mciclos) | Consulta/directa |
  |---|---|---|---|
  | W34 | 40.994 | 37.713 (−8,0 %) | 0,347 → 0,375 |
  | W33 | — | — | 0,598 → 0,605 (ruido) |
  | W35 | — | — | 0,835 → 0,853 (con ruido) |

  Las consultas por `ix_n` quedaron sin cambios. Ninguna consulta llega al 0,80 de CU22.
- **N11.** Las mediciones están en L11. La primera ronda encontró una regresión en W31 (0,951) y W32 (0,979).
  Después de la corrección `e0480dcd`, todas las cargas afectadas quedan dentro de ±3 %, y W31 sube a 1,053.
- **Revisiones y verificación.**
  - Un verificador independiente revisó T2, porque tenía riesgo de ítem 3. Concluyó que S2 se cumple, sin
    bloqueantes, y dejó un hallazgo menor, que ya quedó resuelto.
  - Hubo cuatro revisiones RDD, todas aprobadas.
  - Codex aprobó en la primera ronda, sin hallazgos:
    [informe](../../../docs/reviews/queries-optimization/2026-11-30-code-02.md),
    [resoluciones](../../../docs/reviews/queries-optimization/2026-11-30-code-resolutions.md).
- **Hallazgos corregidos en el camino.**
  - **La regresión que encontró N11.** El `next_row` público movía la primera fila de cada recorrido en lugar de
    decodificarla en su lugar. Se corrigió en `e0480dcd`.
  - **Tres pruebas nuevas**, pedidas por el verificador y por RDD: clave compuesta, caminos por clave e índice, y
    claves ausentes, repetidas y con nombre nulo.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `83e6bd7a..6ce0dda7` | risk, resilience, reliability (ítem 3 escalado) | aprobada | **WARNING R3-stream-error-stale-slots:** descartado, porque un error de `fill` vacía las filas y deja el cursor como fallido en el acto (`cursor.rs:220-223`). **SUGGESTION R3-keyed-point-and-index-reuse-untested:** corregido con una prueba nueva en `7a561719`. | `review-9b788201c369a3d8` |
| `6ce0dda7..7a561719` | reliability | aprobada | **SUGGESTION R3-missing-and-null-keys** y **SUGGESTION R3-shadowed-path:** corregidos en `40fe96b2`. | `review-8ca7a931dd89c4a3` |
| `7a561719..40fe96b2` | reliability | aprobada | **SUGGESTION R3-001:** la prueba no comprueba que sus claves elegidas tengan el nombre nulo. Quedó pendiente. | `review-23152de3d5e89730` |
| `40fe96b2..e0480dcd` | risk, reliability (ítem 3 escalado) | aprobada | ninguno | `review-b1f989974f264386` |

La evaluación de la rama a mitad de la corrida dio riesgo medio y `under_budget`. Por eso se revisó en el primer
tramo, junto con el ítem 3 escalado.

## Tiempo

- **Estimación:** de 6 a 9 h. **Arranque confirmado:** 2026-11-30 05:58:41. **Fin de la verificación:**
  2026-11-30 09:40:26.
- **Duración activa desde el arranque: 3 h 41 min.** Es un 39 % menos que el mínimo estimado, y está en línea con
  las corridas anteriores, que terminaron en la mitad del tiempo estimado.
- **Esperas por el usuario:** una, de 05:57:42 a 05:58:41, para la estimación.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 3 min 14 s | 1 % | 1 |
| Código y tests | 1 h 00 min | 27 % | 3 |
| Checks (fmt, clippy, suite de tests) | 40 min 38 s | 18 % | 1 |
| Aceptación | 24 min 50 s | 11 % | 1 |
| Revisión RDD | 58 min 54 s | 26 % | 1 |
| Correcciones de hallazgos | 37 min 19 s | 17 % | 1 |
| **Total activo** | **3 h 44 min** | **100 %** | **8** |

- Inicio: 2026-11-30 05:54:28 +00:00. Fin: 2026-11-30 09:40:26 +00:00.
- Arranque confirmado: 05:58:41. Activo desde el arranque: **3 h 41 min** (compárese con la estimación); antes del arranque: 3 min 14 s.
- Esperas por el usuario (fuera del activo): 0 min 59 s.
  - 05:57:42–05:58:41 (0 min 59 s): estimate

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | query_overhead T1 | 06:03:46 | 06:06:05 | 2 min 19 s |
| Checks (fmt, clippy, suite de tests) | suite T1 | 06:03:45 | 06:16:18 | 12 min 33 s |
| Checks (fmt, clippy, suite de tests) | suite T2 | 06:30:20 | 06:34:05 | 3 min 45 s |
| Aceptación | A/B cycles T2 | 06:37:13 | 06:46:49 | 9 min 36 s |
| Aceptación | A/B cycles R2 | 06:52:07 | 06:58:23 | 6 min 16 s |
| Checks (fmt, clippy, suite de tests) | suite final | 06:59:01 | 07:16:01 | 17 min 00 s |
| Aceptación | A/B cycles final | 06:59:01 | 07:23:06 | 24 min 05 s |
| Aceptación | N11 Linux | 07:23:26 | 08:16:20 | 52 min 54 s |
| Aceptación | N11 Linux fix | 08:22:29 | 08:58:37 | 36 min 08 s |
| Revisión RDD | codex-R1 | 09:20:06 | 09:40:03 | 19 min 57 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **33 min 18 s** |
| **Aceptación (total)** | | | | **2 h 11 min** |
| **Revisión RDD (total)** | | | | **19 min 57 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `7e38f374` | perf(query): bind a table row once to read its columns | T1 | 8 min 11 s | Exploración y mapa 3 min 14 s, Código y tests 4 min 57 s |
| `7e8023e2` | perf(query): inline reading a bound row's value | T1 | 14 min 18 s | Código y tests 14 min 18 s |
| `5f1b90d6` | revert: bind a table row once to read its columns | T1 | 0 min 57 s | Código y tests 0 min 57 s |
| `41fda32c` | perf(query): inline the accessors of a batch's rows | T1 | 0 min 16 s | Código y tests 0 min 16 s |
| `afb44748` | Revert "perf(query): inline the accessors of a batch's rows" | T1 | 1 min 01 s | Código y tests 1 min 01 s |
| `17dbbc9b` | perf(query): read a stream's batch into the rows of the previous one | T1, T2 | 10 min 01 s | Código y tests 10 min 01 s |
| `38a5b28e` | perf(query): read a stream's new rows in their place in the batch | T2 | 5 min 07 s | Código y tests 5 min 07 s |
| `a876ef24` | perf(query): take a scalar into the key prefix without a vector | T2, T3 | 16 min 49 s | Código y tests 16 min 49 s |
| `0661ebda` | Revert "perf(query): take a scalar into the key prefix without a vector" | T3 | 6 min 37 s | Código y tests 6 min 37 s |
| `0358d23f` | test(query): pin the batches of a compound key read into the previous one | T3, T4 | 9 min 33 s | Código y tests 0 min 01 s, Aceptación 9 min 32 s |
| `6ce0dda7` | docs(odd): add the query optimization execution document | T4 | 16 min 18 s | Aceptación 15 min 18 s, Revisión RDD 1 min 00 s |
| `7a561719` | test(query): pin the batches of keyed paths read into the previous one | T4 | 3 min 21 s | Revisión RDD 3 min 21 s |
| `40fe96b2` | test(query): add missing, repeated and null-name keys to the keyed batches | T4 | 1 min 55 s | Revisión RDD 1 min 55 s |
| `58e31aca` | docs(odd): record the RDD reviews of the query optimization | T4 | 1 min 08 s | Revisión RDD 1 min 08 s |
| `eaef75ce` | docs(review): record the resolutions of the query optimization analysis | T4 | 0 min 37 s | Revisión RDD 0 min 37 s |
| `e0480dcd` | perf(table): decode a scan's first lent row in its place | T4 | 50 min 52 s | Revisión RDD 50 min 52 s |
| `d6ea3cf0` | docs(odd): record N11 and the fix of the first lent row | T4 | 37 min 20 s | Revisión RDD 0 min 01 s, Correcciones de hallazgos 37 min 19 s |
| — | después del último commit | T4 | 40 min 38 s | Checks (fmt, clippy, suite de tests) 40 min 38 s |
| **Total** | | | **3 h 44 min** | |

Las tres fases que más tiempo se llevaron fueron estas:

- **Código y pruebas (27 %):** incluye los tres experimentos que se revirtieron (R1, la integración de los
  accesores y R2).
- **Revisión RDD (26 %):** incluye esperas mientras corría N11 en segundo plano.
- **Checks (18 %).**

En segundo plano, las mediciones de aceptación sumaron 2 h 11 min: A/B de ciclos y N11 en Kubuntu.

## Informe de cambios (`83e6bd7a..d6ea3cf0`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 282 | 101 | 242 | 26 | 7 |
| `crates/krummi-query` | 214 | 0 | 199 | 11 | 1 |
| `odd` | 148 | 0 | — | — | 2 |
| `docs` | 74 | 0 | — | — | 1 |
| **Total** | **718** | **101** | **441** | **37** | **11** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Del código de producción, lo que queda es T2 (`17dbbc9b`, `38a5b28e`) más la corrección `e0480dcd`. T1 y R2 se
revirtieron dentro del mismo rango, y no hubo una previsión de líneas.

## Resumen

Las consultas que recorren un intervalo devuelven sus filas con menos trabajo. Antes, cada fila de tabla, de unos
100 bytes, se construía y se movía varias veces hasta llegar al lote del cursor. Ahora se decodifica directamente en
su lugar. Si el lote anterior dejó una fila en ese lugar, la nueva toma solo su clave y sus bytes, como ya hacía el
recorrido directo de W27. El mismo camino sirve a los recorridos de la clave primaria y de los índices, en los dos
sentidos.

El `next_row` público mantiene su contrato. Su primera fila vuelve a decodificarse en su lugar, que es la
corrección que pedía N11.

La medición mostró dónde está el resto de la diferencia con las operaciones directas:

- **Construir y liberar un `Value` por columna:** son unos 22.000 de los 44.500 Mciclos que W34 gasta de más.
- **El costo fijo de cada ejecución:** en W33 está repartido en muchas partes de 1 a 2 % cada una.

Ninguna de las dos se resuelve sin cambiar la API pública.

## Decisiones por defecto tomadas sin preguntar

- **Método de medición (L4).** La medición de una sola corrida variaba demasiado: W27, sin cambios, iba de 20,4 a
  24,8 millones de filas/s con el regulador en `powersave`. Por eso usé muestras de ciclos de CPU dentro de cada
  lado, con la base y la rama compiladas por `git archive` y alternadas en la misma sesión.
- **R1 descartado (L4).** Vincular una vez por fila hacía W34 un 15 % más lenta, así que lo revertí. La premisa de
  Codex, que volver a vincular es caro, no se sostuvo en la medición.
- **R2 y el costo fijo de W33 descartados (L8).** R2 dio −0,3 %, dentro del ruido, y lo revertí. Sin una palanca por
  encima del ruido, no toqué `Statement::run`.
- **N11 solo en Linux.** Usé una ronda de W1–W32, cinco rondas de W23–W32 y seis rondas de las cargas afectadas
  después de la corrección. Windows no se midió: el pedido era medir en Kubuntu.

## Pendiente (no bloqueante)

- **CU22 sigue sin cumplirse para W33 (0,605) ni para W34 (0,375).** Ya no se cumplía antes de esta corrida, y
  CS14 permite tratarlo en un cambio aparte. Queda el PRD de lectura tipada de las filas de consulta, que pediste
  (`row.get::<i64>(at)` y cómo saber si un valor es nulo).
- **Hallazgos R3, R5 y R6 del análisis de Codex:** quedaron fuera del alcance de esta corrida. Siguen abiertos en
  las resoluciones.
- **Las dos preguntas de producto del análisis de Codex:** siguen pendientes. La primera, el texto como bytes, se
  cubre en el PRD de lectura tipada.
- **RDD R3-001:** la prueba de caminos por clave no comprueba que sus claves elegidas tengan el nombre nulo. Es una
  sugerencia, y hoy la prueba sí cubre esos nombres nulos.
- **La ganancia de W34 se midió en `0661ebda`.** `e0480dcd` solo cambia la primera fila del `next_row` público, así
  que no toca el camino de las consultas. Codex lo señala como una nota, no como un hallazgo.
- **`ac_js11_7_a_million_properties_take_at_most_20_times_a_hundred_thousand` falló una vez** en la suite de
  `17dbbc9b`. Es una razón de tiempos del lector JSON, que el cambio no alcanza. Pasó sola y en las suites
  siguientes.

- Al archivar, el enlace de `docs/reviews/queries-optimization/2026-11-30-code-02.md:7` al documento de ejecución
  quedó apuntando a `odd/tasks/`. Es un informe de Codex y no se edita; el documento está ahora en
  `odd/done/queries/queries-optimization.md`.

**Riesgo:** ítem 3. El cambio toca código de recorrido compartido con el `next_row` público. Está cubierto por el
verificador independiente, por las revisiones RDD con el ítem escalado, por la revisión de Codex y por N11.

## Limpieza manual

- `work/runner/20261130T06*`, `T07*` y `T08*`: son 20 carpetas, 2,2 GB en total, la mayoría pilas de `perf`.
  Están ignoradas por git. Las que cita este informe son la evidencia; se pueden borrar cuando ya no hagan falta.
