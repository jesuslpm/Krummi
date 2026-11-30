# Estadísticas compartidas por todo el almacén: verificadas, en la rama sin fusionar

Informe de cierre de `tables-statistics-shared` (2026-11-30). Enfoque de ejecución: ODD.
Fuente de producto: [tables-statistics-shared.prd.md](../../../docs/prd/krummi/tables/tables-statistics-shared.prd.md)
(EC1–EC9). Documento de ejecución: [tables-statistics-shared.md](tables-statistics-shared.md).

Rama `feat/queries-single-table` del worktree `C:\wt\krummi-queries-single-table`, sin fusionar en `main` y sin subir.
Base: `13d7898`. Último commit de código: `251c4e6`. Los posteriores solo añaden registros, la revisión de Codex y
este informe.

## Resultado

- **Especificación:** EC1–EC8 entregados (S1–S8), con sus pruebas:
  - `tests/table_statistics/shared.rs`: AC-EC1 a AC-EC7, en disco y en el almacén temporal, más tres pruebas del
    verificador.
  - `estimate_tests.rs` (en el crate): AC-EC3 de una escritura, AC-EC8 y los casos de las revisiones.
  - **Qué hace el almacén ahora.** Guarda una ranura por tabla y destino, sea columna o prefijo de índice. En ella
    tiene las estadísticas compartidas, o la respuesta de que no hay ninguna, o una lectura en curso de las
    guardadas, que es una sola aunque varias transacciones esperen.
  - **Cuándo cambian.** Una confirmación retira en su punto sin retorno lo que la escritura quitó. Lo que guardó lo
    comparte al volver: la diferida en ese mismo punto, y la duradera cuando ya es duradera.
  - **Estadísticas propias.** Lo que una transacción muestrea y no puede compartir, o comparte pero no puede usar, es
    suyo (EC3).
  - **Fallos.** Si falla la lectura de lo guardado, se muestrea (EC5). Cuando la memoria se agota al compartir, la
    muestra se queda como propia sin asignar más memoria (EC6).
  - **Chequeos en `251c4e6`, en Windows:** `cargo test --workspace` da 1.522 pasan, 0 fallan y 38 ignoradas.
    `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings`, sin avisos.
- **Medición (S9, EC9):** está en la sección *Mediciones*. La base es `9179f5f` (L3). Al final, los commits son
  `a2d24cd`, antes de las correcciones de la revisión, y `06d7fda`, el código final.
- **Revisiones y verificación:**
  - **Verificador independiente** (sonnet, high) de `9179f5f..38c202b`: S1–S8 PASS, sin bloqueantes (L9).
  - **RDD:** cinco revisiones aprobadas (sección *Revisiones RDD*).
  - **Revisión cruzada de Codex:** seis rondas sobre `13d7898..HEAD`. En la ronda 5 aprobó: R1–R4 verificados
    resueltos, sin preguntas de producto. La ronda 6 aprobó la corrección posterior.
  - Documentos: [informe](../../../docs/reviews/tables-statistics-shared/2026-11-29-code.md),
    [seguimientos](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-06.md) (`-02` a `-06`) y
    [resoluciones](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-resolutions.md).
- **Hallazgos corregidos por el camino:**
  - **Verificador:** una lectura que se desenrollaba dejaba esperando a sus esperadores. El guardia `Unwinding` lo
    corrige (`2667c62`).
  - **Codex R1 (bloqueante):** una confirmación duradera que fallaba al esperar el disco compartía lo que había
    analizado. Ahora lo comparte cuando ya es duradera (`de3436c`).
  - **Codex R2:** la igualdad de varias columnas volvía a muestrear sobre sus estadísticas propias. Ahora conserva la
    marca de propias (`4b76bf2`).
  - **Codex R4:** era una regresión de R1. Al compartir tarde, volvía a aparecer lo que un vaciado posterior de una
    tabla vacía había quitado. Ahora compartir tarde comprueba el orden de las confirmaciones (`a7fee8e`).
  - **Codex R3:** faltaba el camino de salida ante la memoria agotada al compartir. Se cerró en cuatro pasos.
    - `3b59690`: compartir reserva su memoria con `try_reserve`.
    - `a101fcb`: las muestras guardan `Arc`, sin copias.
    - `4bccad6`: el lugar para lo propio se reserva antes de compartir.
    - `877f36e`: se reserva antes de muestrear y se cuenta entre las muestras en curso.
  - **Advertencias de RDD:**
    - Se probó el vaciado posterior (`3a492c7`).
    - El cerrojo de lo propio ya no cubre la acción de compartir (`3d16f8f`).
    - Una escritura cuenta sus filas antes de reservar (`251c4e6`).

## Mediciones

`query_overhead --completa` en Linux (1.000.000 de filas):

| Medición | Base `9179f5f` | `a2d24cd` | Final `06d7fda` |
|---|---|---|---|
| Consulta estimada, una lectura nueva por ejecución (filas/s) | 149.733 | 271.468 | 273.482 |
| Consulta estimada, todas las ejecuciones en una lectura (filas/s) | 461.728 | 478.653 | 470.708 |
| W33 / W26 | 0,60 | 0,60 | 0,60 |
| W34 / W27 | 0,32 | 0,32 | 0,33 |
| W35 / W32 | 0,84 | 0,83 | 0,83 |
| Consulta cubierta por `ix_n` (filas/s) | 779.652 | 774.858 | 754.642 |

Runs:

- `work/runner/20261129T140511.749Z-9179f5f81892-run`
- `work/runner/20261129T204905.142Z-a2d24cd8c645-run`
- `work/runner/20261129T234105.928Z-06d7fda4549b-run`

Con una lectura nueva por ejecución, la consulta estimada rinde 1,83 veces la base: ya no vuelve a leer las
estadísticas guardadas de cada transacción.

N11 compara W1–W32 de una sola carga contra la base `9179f5f` (`scripts/bench/ab_loads.py`): op/s de la rama sobre la
base, con medianas.

- **Una ronda de W1–W32 en `a2d24cd`:**
  - Windows: [work/ab-windows.md](../../../work/ab-windows.md).
  - Linux: `work/runner/20261129T175515.991Z-a2d24cd8c645-run`.
- **Diez rondas de las cargas fuera de ±3 % y de W23–W32 en `a2d24cd`:**
  - Windows: entre 0,953 (W1) y 1,045 (W31).
  - Linux: entre 0,939 (W10) y 1,048 (W25), en `work/runner/20261129T181505.118Z-a2d24cd8c645-run`.
  - W10 es una carga solo de árboles que el cambio no alcanza, con 1,042 en Windows: ruido.
- **W23–W32 en `06d7fda`:**
  - Linux, una ronda: entre 0,985 y 1,039.
  - Windows, cinco rondas ([work/ab-windows-final.md](../../../work/ab-windows-final.md)): entre 0,944 (W27) y 1,042
    (W31). La ronda única previa daba hasta 0,925 en W29; con cinco rondas, W29 queda en 0,998.
  - W27 es una lectura por clave que el cambio no alcanza. Ninguna de sus rondas de la rama es más lenta que la más
    lenta de la base: ruido.

Sin regresión. El PRD no fija umbral.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `9179f5f..2667c62` | risk, resilience, reliability | aprobada | R4-001 (WARNING, la lectura ST16 de una escritura puede fallar): aceptado, es el diseño de EC5. R3-removed-id-namespace (WARNING): descartado, las identidades de columnas e índices no se repiten. R3-pending-share-reports-success (SUGGESTION): pendiente | `review-c5bd3d95e762c53e` |
| `2667c62..555e5f0` | resilience, reliability | aprobada | R4-late-share-window y R3-durable-share-window (WARNING): descartados, una lectura solo ve una confirmación ya duradera; Codex lo confirmó. R3-late-share-emptied-untested (SUGGESTION): corregido en `3a492c7` | `review-df9ea4d5bb97d3e3` |
| `555e5f0..e941738` | resilience, reliability | aprobada | R4-own-lock-held-across-publish y R3-002 (WARNING, cerrojo de lo propio al compartir), R3-001 (WARNING, `txid` 0), R3-003 y R3-004 (SUGGESTION, pruebas): corregidos en `3d16f8f` | `review-d9ec4c15f30daa59` |
| `e941738..5df733c` | resilience, reliability | aprobada | R3-room-leak-on-write-row-count-error (WARNING) y R4-write-room-not-released-on-row-count-error (SUGGESTION), R3-write-reservation-oom-untested (WARNING): corregidos en `251c4e6`. R3-concurrent-room-untested (SUGGESTION): pendiente | `review-e5b9826978bf6d42` |
| `5df733c..87f8845` | resilience, reliability | aprobada | R3-row-count-first-untested (SUGGESTION): pendiente | `review-e5c23b6b99eda916` |

Las primeras dos revisiones eran de riesgo alto, escalado como concurrencia (ítem 4). Las tres últimas eran de riesgo
medio: `3d16f8f`, `4bccad6` y `877f36e` evaluaron `under_budget` y se revisaron con el último tramo. Los commits
posteriores a `87f8845` son solo documentos.

## Tiempo

- Estimación: de 6 a 10 horas. Arranque confirmado: 2026-11-29 13:55:59 UTC. Fin de la verificación: 2026-11-30
  00:25:35 UTC.
- **Activo desde el arranque: 10 h 29 min.** Supera en media hora el extremo alto de la estimación.
- Esperas por el usuario: 12:50:13–13:55:59 (1 h 05 min), la estimación.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 5 min 23 s | 1 % | 1 |
| Plan (documento de ejecución) | 7 min 38 s | 1 % | 1 |
| Código y tests | 45 min 56 s | 7 % | 2 |
| Checks (fmt, clippy, suite de tests) | 4 h 27 min | 42 % | 7 |
| Verificación independiente | 8 min 38 s | 1 % | 1 |
| Revisión RDD | 4 h 23 min | 41 % | 4 |
| Correcciones de hallazgos | 36 min 18 s | 6 % | 5 |
| **Total activo** | **10 h 34 min** | **100 %** | **21** |

- Inicio: 2026-11-29 12:44:50 +00:00. Fin: 2026-11-30 00:25:35 +00:00.
- Arranque confirmado: 13:55:59. Activo desde el arranque: **10 h 29 min**; antes del arranque: 5 min 23 s.
- Esperas por el usuario (fuera del activo): 1 h 05 min.
  - 12:50:13–13:55:59 (1 h 05 min): estimate

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | linux-qo-base | 14:05:09 | 14:07:47 | 2 min 38 s |
| Revisión RDD | rdd-r1 | 17:51:47 | 17:53:51 | 2 min 04 s |
| Aceptación | N11 Windows round 1 | 17:55:19 | 17:59:25 | 4 min 06 s |
| Aceptación | N11 Windows round 1 | 17:59:41 | 18:12:33 | 12 min 52 s |
| Aceptación | N11 Linux round 1 | 17:55:12 | 18:14:46 | 19 min 34 s |
| Aceptación | N11 Windows 10 rounds | 18:12:54 | 20:03:14 | 1 h 50 min |
| Aceptación | N11 Linux 10 rounds | 18:15:02 | 20:48:40 | 2 h 33 min |
| Aceptación | EC9 Linux final | 20:49:02 | 20:51:13 | 2 min 11 s |
| Revisión RDD | codex-R1 | 20:51:37 | 21:06:37 | 15 min 00 s |
| Revisión RDD | codex-R2 | 21:35:29 | 21:42:45 | 7 min 16 s |
| Revisión RDD | codex-R3 | 22:21:23 | 22:35:04 | 13 min 41 s |
| Revisión RDD | codex-R4 | 22:50:59 | 22:55:06 | 4 min 07 s |
| Revisión RDD | codex-R5 | 23:14:44 | 23:19:27 | 4 min 43 s |
| Revisión RDD | codex-R6 | 23:36:48 | 23:40:18 | 3 min 30 s |
| Aceptación | W23-W32 Windows final | 23:41:09 | 23:49:03 | 7 min 54 s |
| Aceptación | EC9 and W23-W32 Linux final | 23:41:03 | 23:50:20 | 9 min 17 s |
| Aceptación | W23-W32 Windows final 5 rounds | 23:49:23 | 00:25:05 | 35 min 42 s |
| **Aceptación (total)** | | | | **5 h 58 min** |
| **Revisión RDD (total)** | | | | **50 min 21 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `9179f5f8` | chore(bench): time the estimated query with a new read per execution in query_overhead | T0, T1 | 14 min 24 s | Exploración y mapa 5 min 23 s, Plan (documento de ejecución) 7 min 38 s, Código y tests 1 min 23 s |
| `38c202b6` | feat(statistics): share the statistics across the whole store | T1, T2, T3 | 3 h 22 min | Código y tests 44 min 33 s, Checks (fmt, clippy, suite de tests) 2 h 37 min |
| `2667c621` | fix(statistics): end a read of the saved statistics that unwinds | T3, T2 | 23 min 12 s | Checks (fmt, clippy, suite de tests) 0 min 07 s, Verificación independiente 8 min 38 s, Correcciones de hallazgos 14 min 27 s |
| `a2d24cd8` | docs(odd): record the verification and the RDD review of the shared statistics | T2 | 4 min 15 s | Revisión RDD 4 min 06 s, Correcciones de hallazgos 0 min 09 s |
| `c0f02feb` | docs(odd): record the N11 and EC9 measurements of the shared statistics | T2 | 2 h 56 min | Revisión RDD 2 h 56 min |
| `4b76bf20` | fix(statistics): keep a write's own statistics in an equality of columns | T2, T4 | 19 min 34 s | Revisión RDD 17 min 31 s, Correcciones de hallazgos 2 min 03 s |
| `de3436c3` | fix(statistics): share a durable commit's statistics once it is durable | T4 | 2 min 53 s | Correcciones de hallazgos 2 min 53 s |
| `3b596908` | fix(statistics): use a sample as its own when memory cannot share it | T4 | 3 min 42 s | Correcciones de hallazgos 3 min 42 s |
| `555e5f09` | docs(review): record the resolutions of the shared statistics code review | T4 | 14 min 24 s | Checks (fmt, clippy, suite de tests) 14 min 11 s, Correcciones de hallazgos 0 min 13 s |
| `3a492c73` | test(statistics): pin a late share behind a later emptying | T4 | 3 min 18 s | Checks (fmt, clippy, suite de tests) 0 min 08 s, Revisión RDD 3 min 10 s |
| `b7b5b0aa` | docs(odd): record the RDD review of the code review fixes | T4 | 0 min 01 s | Revisión RDD 0 min 01 s |
| `a7fee8ef` | fix(statistics): keep a late durable share behind a later emptying | T4 | 9 min 42 s | Revisión RDD 7 min 47 s, Correcciones de hallazgos 1 min 55 s |
| `a101fcb7` | fix(statistics): share and keep a sample's statistics without copying them | T4 | 4 min 15 s | Correcciones de hallazgos 4 min 15 s |
| `e941738d` | docs(review): record round 2 of the shared statistics code review | T4 | 13 min 16 s | Checks (fmt, clippy, suite de tests) 13 min 09 s, Correcciones de hallazgos 0 min 07 s |
| `3d16f8f4` | fix(statistics): keep own statistics outside the sharing lock | T4 | 5 min 21 s | Checks (fmt, clippy, suite de tests) 0 min 01 s, Revisión RDD 5 min 20 s |
| `8b056f1f` | docs(review): record the RDD follow-ups of round 2 | T4 | 13 min 20 s | Checks (fmt, clippy, suite de tests) 13 min 14 s, Revisión RDD 0 min 06 s |
| `4bccad6d` | fix(statistics): reserve room for own statistics before sharing a sample | T4 | 15 min 50 s | Checks (fmt, clippy, suite de tests) 14 min 27 s, Correcciones de hallazgos 1 min 23 s |
| `2cf7b9d8` | docs(review): record round 3 of the shared statistics code review | T4 | 13 min 46 s | Checks (fmt, clippy, suite de tests) 13 min 39 s, Correcciones de hallazgos 0 min 07 s |
| `877f36eb` | fix(statistics): reserve the room for own statistics before a sample | T4 | 9 min 56 s | Checks (fmt, clippy, suite de tests) 4 min 58 s, Correcciones de hallazgos 4 min 58 s |
| `7881209a` | docs(review): record round 4 of the shared statistics code review | T4 | 13 min 48 s | Checks (fmt, clippy, suite de tests) 13 min 42 s, Correcciones de hallazgos 0 min 06 s |
| `5df733c8` | docs(review): record the approval of the shared statistics code review | T4 | 5 min 20 s | Checks (fmt, clippy, suite de tests) 5 min 20 s |
| `251c4e64` | fix(statistics): count a write's rows before reserving room for its sample | T4 | 2 min 44 s | Checks (fmt, clippy, suite de tests) 2 min 44 s |
| `87f88452` | docs(odd): record the last-slice RDD review of the shared statistics | T4 | 13 min 15 s | Checks (fmt, clippy, suite de tests) 13 min 15 s |
| `06d7fda4` | docs(review): record round 6 of the shared statistics code review | T4 | 4 min 57 s | Checks (fmt, clippy, suite de tests) 0 min 53 s, Revisión RDD 4 min 04 s |
| — | después del último commit | T4 | 44 min 43 s | Revisión RDD 44 min 43 s |
| **Total** | | | **10 h 34 min** | |

**Por qué se pasó de la estimación.** Casi todo el tiempo se fue en checks (42 %) y revisión (41 %). Las fases en primer
plano incluyen las esperas a las mediciones en segundo plano: por ejemplo, las 2 h 56 min de `c0f02feb` son las diez
rondas de N11. Las seis rondas de Codex trajeron cuatro hallazgos y nueve commits de corrección, y cada corrección pasó
por una suite completa de unos 13 minutos antes de la ronda siguiente. Sin esas rondas, la ejecución terminaba dentro
de la estimación.

## Informe de cambios (`13d7898..06d7fda` más este informe)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 1.818 | 342 | 1.519 | 215 | 10 |
| `docs` | 881 | 8 | — | — | 8 |
| `odd` | 234 | 0 | — | — | 2 |
| `crates/krummi-bench` | 37 | 8 | 32 | 5 | 1 |
| **Total** | **2.970** | **358** | **1.551** | **220** | **21** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin lockfiles ni archivos generados. La tabla se generó antes de este informe y de las últimas entradas del log.

## Resumen

Antes, las estadísticas se compartían por transacción, y cada transacción volvía a leer las guardadas. Ahora el
almacén las comparte entre todas sus transacciones.

- Lo guardado se lee una sola vez por columna o prefijo desde que se abre el almacén, aunque varias transacciones
  lo pidan a la vez.
- Una confirmación que guarda o quita estadísticas cambia lo compartido al volver.
- Una transacción solo usa como propio lo que no puede compartir.

Las decisiones técnicas fueron tres:

- **Un estado con un solo cerrojo y una variable de condición.** Las lecturas que una confirmación adelantó se
  descartan por token.
- **Muestras como `Arc`.** Compartirlas o quedárselas como propias no copia nada.
- **Lugar para lo propio reservado antes de muestrear.** Una memoria agotada al compartir nunca pierde la muestra.

Con una lectura nueva por ejecución, la consulta estimada rinde 1,83 veces la base.

## Decisiones por defecto tomadas sin preguntar

- **Base de EC9 (L3):** `9179f5f`, el primer commit con el modo `--solo estimada-nueva`. No hay cambio de producto
  después de `13d7898`.
- **Memoria agotada antes de muestrear (L18, EC6 y ST3):** una estimación que no puede reservar el lugar para quedarse
  su muestra falla con memoria agotada antes de muestrear, que es el fallo que el PRD padre da a una muestra sin
  memoria. En una escritura, es un fallo de la escritura (T11). Antes, la estimación respondía sin quedarse la
  muestra.
- **EC6 en L7, superada.** La decisión de L7 era no manejar la memoria agotada al compartir. La revisión de Codex la
  rechazó (R3) y la implementación ahora sí la maneja.

## Pendiente (no bloqueante)

- **R3-pending-share-reports-success (RDD, SUGGESTION):** `share` responde que compartió una construcción que quedó
  detrás de otra más nueva pendiente. Pide un guardado de más, pero las respuestas siguen siendo correctas.
- **R3-concurrent-room-untested (RDD, SUGGESTION):** no hay prueba de dos hilos que muestreen a la vez en la misma
  lectura. `ac_ec6_a_sample_keeps_its_room_before_sharing` fija la cuenta de dos reservas simultáneas, y la sonda de
  Codex de la ronda 5 probó la carrera.
- **R3-row-count-first-untested (RDD, SUGGESTION):** no hay prueba que haga fallar el conteo de filas de una
  escritura. Ese conteo lee el estado vivo de la escritura, que no tiene gancho de fallos.
- **Asignaciones que siguen sin poder fallar:** el `Arc` de cada estadística se crea al muestrear, y la petición de
  guardado (ST6) se arma después de compartir con éxito. Como en la base, una falta de memoria ahí aborta el proceso.
- **Fusión:** no se fusionó ni se subió nada. Falta tu revisión.

**Riesgo:** ítem 4 (cerrojos, variable de condición, orden entre confirmaciones y la acción de compartir tarde de una
confirmación duradera). Lo cubren el verificador, cinco revisiones RDD y seis rondas de Codex.

## Limpieza manual

- `work/ab-base` (27 MB) y `work/ab-base-target` (628 MB): la base `9179f5f` y su compilación para el A/B de Windows.
- `work/ab-final` y `work/ab-final5`: carpetas vacías de las mediciones finales de Windows.
