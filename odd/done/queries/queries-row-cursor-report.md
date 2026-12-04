# El cursor de las consultas presta una fila cada vez: terminado, con la medición cerrada por decisión del usuario

Informe de cierre de `queries-row-cursor` (2026-12-04). Enfoque de ejecución: ODD.
Origen: [queries-row-cursor.prd.md](../../../docs/prd/krummi/queries/queries-row-cursor.prd.md). Documento de ejecución:
[queries-row-cursor.md](queries-row-cursor.md).

En la rama `feat/queries-single-table`, último commit de código `c50b0728`. Sin fusionar y sin publicar.

## Resultado

- **Especificación:** CF1 a CF9 implementadas. El cursor presta una fila hasta su siguiente lectura, y desaparecen la
  lectura por lotes, el lote y el tamaño de lote. `cargo test --workspace` en `c50b0728`: 1.550 pruebas pasadas, 0
  fallidas y 38 ignoradas; `fmt` y `clippy` con código de salida 0. Después de ese commit no cambió ningún archivo de
  `crates`.
- **Medición:** W34 mejora entre un 16 y un 17 % en operaciones por segundo en las dos máquinas. W33 y W35 quedan igual
  o apenas mejor. Las cifras están en *Medición*.
- **Revisiones:** tres revisiones RDD aprobadas. Codex hizo una ronda, que **no cuenta como aprobación**: pidió dos
  cambios y el guarda del wrapper la marcó como `violation`. No hubo ronda de seguimiento, por decisión del usuario.
- **Hallazgos corregidos por el camino:**
  - **R2 de Codex (mayor):** la prueba de AC-CF1 en una escritura no cubría el índice cubridor, la intersección, la
    ordenación desbordada ni las consultas generadas, y comparaba una sola columna. Corregido en `c50b0728`; Codex no lo
    ha vuelto a revisar.
  - **R1 de Codex (mayor):** el registro daba por cumplido AC-CF6 con cinco rondas, sin el protocolo completo de N11.
    Se hizo casi todo; lo que faltó está en *Pendiente*.
  - **`ab_loads.py` no conocía W33 a W35** y las dos primeras corridas del N11 fallaron antes de medir. Corregido en
    `f5f8785c`.

## Medición

Base: `702f69d5`, el último commit con lotes. Rama: el código de producción de `9bf4d905`, que es el final.

**Operaciones por segundo, rama ÷ base** (N11, diez rondas; más de 1 es más rápida):

| Carga | Windows | Kubuntu |
|---|---|---|
| W33 | 1,026 | 0,959; repetida con veinte rondas, **1,024** |
| W34 | **1,156** | **1,172** |
| W35 | 0,982 | 1,019 |

**W33 en Kubuntu.** Las diez rondas contradecían a las demás mediciones. En veinte rondas con la base, el mismo binario
otra vez y la rama, alternados, la base contra sí misma dio 0,994 y la rama 1,024, más rápida en 15 de 20. El 0,959 era
ruido. No se tomó la medición que convenía: las dos quedan registradas.

**Razón consulta/directa en ciclos de Kubuntu** (CU22 pide 0,80):

| Carga | Con lotes | Una fila | ¿Llega a 0,80? |
|---|---|---|---|
| W33 | ≈ 0,61 | ≈ 0,63 | no |
| W34 | ≈ 0,50 | ≈ 0,55 | no |
| W35 | ≈ 0,89 | ≈ 0,92 | sí, ya llegaba |

W34 gasta un 9,4 % menos de ciclos. El incumplimiento de W33 y W34 es anterior a este cambio y se trata en cambios aparte
(K13).

**Nota del 2026-12-04, posterior al cierre.** Todas las mediciones de Windows de este informe se hicieron con el plan de
energía equilibrado y sin limitar los procesos a los núcleos de rendimiento. N11 pide el plan de energía del banco
(`scripts/power/Enter-BenchPowerPlan.ps1`). Sus cifras, también las de la red de seguridad, quedan como orientativas. La
mejora de W34 se apoya en Kubuntu: 1,172 en operaciones por segundo y un 9,4 % menos de ciclos.

**Red de seguridad de N11.** Una ronda de todas las cargas en cada máquina. Ninguna carga de W1 a W32 usa el módulo de
consultas, y el código de los árboles, las transacciones y las páginas es idéntico en las dos versiones. En Windows, las
cargas que se apartaron más de un 3 % se repitieron con diez rondas, y W1, W4, W7 y W16, además, con seis rondas contra la
propia base: la base varió hasta un 2,4 % contra sí misma y la rama dio 0,995, 1,025, 0,991 y 0,970.

Datos: `work/runner/20261204T072434.890Z-9bf4d9052cec-run` (ciclos),
`work/runner/20261204T081036.186Z-a8c721f0b7cf-run` (N11 de Kubuntu) y `work/n11-row-cursor/` (Windows y el resumen de W33
en Kubuntu).

## Cobertura de los criterios

| Criterio | Prueba o comprobación | Resultado |
|---|---|---|
| AC-CF1 | `ac_cs1_every_alternative_of_generated_queries_is_admissible` y su variante en una escritura; `ac_cf1_every_path_lends_its_rows_one_at_a_time_in_a_write_after_its_changes_and_in_a_read`; `ac_cf1_a_sort_that_spills_in_a_write_lends_the_rows_after_its_changes` | PASA |
| AC-CF2 | Cuatro casos de `tests/ui` que no compilan (fila, texto por posición, texto con columna preparada y valor de un agregado después de avanzar), otro que usa el cursor con una fila prestada, y `ac_cf2_a_number_read_from_a_row_outlives_the_row_and_the_cursor` | PASA |
| AC-CF3 | Las cinco pruebas `ac_cf3_*`; `ac_cs6_a_spill_past_its_budget_fails_at_the_sort_and_removes_its_files`; `ac_cu8_cancelling_or_dropping_a_spilled_cursor_removes_its_files` | PASA |
| AC-CF4 | `ac_cf4_the_rows_examined_after_a_row_are_those_needed_to_reach_it` | PASA |
| AC-CF5 | Dos casos de `tests/ui` que no compilan (`batch_rows` y `next_batch`) y `ac_cf5_the_guides_read_rows_one_at_a_time_and_name_no_batches` | PASA |
| AC-CF6 | Sumas de comprobación iguales a su referencia; ciclos y N11 (arriba) | Sumas: PASA. Medición: **cerrada por el usuario** con el N11 incompleto en Kubuntu |

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `702f69d5..1b7c8d0b` | risk, resilience, readability, reliability | aprobada | **WARNING R3-001:** faltaba la prueba de AC-CF4; agregada en `5838a20f`. **SUGGESTION R2-001:** dobles negaciones en `spill.rs`; corregidas en `5838a20f`. **SUGGESTION R4-001:** la guía no decía que una lectura larga también nota la cancelación; corregida en `9bf4d905`. | `review-35842cb9a3613d06` |
| `1b7c8d0b..f45a0e4f` | reliability, readability | aprobada | **SUGGESTION R3-001:** un gancho de prueba no se limpia si la prueba falla dentro de él; no aplicada, es el patrón de los que ya había. | `review-e8373c06a73a87c7` |
| `f45a0e4f..33c6db42` | risk, reliability | aprobada | **WARNING R1-001:** el guarda ya no avisa si cambia el registro de skills; queda en *Pendiente*. **SUGGESTION R3-001:** la prueba del guarda detecta un archivo nuevo, no uno editado; no aplicada, el guarda los trata igual. | `review-b5113871dca6eb4a` |

Los commits posteriores a `33c6db42` solo tienen documentos y no pasaron por RDD (riesgo medio, `under_budget`).

**Codex:** [informe](../../../docs/reviews/queries-row-cursor/2026-12-04-code.md) y
[resoluciones](../../../docs/reviews/queries-row-cursor/2026-12-04-code-resolutions.md).

## Tiempo

- Estimación: de 5 a 8 h. Arranque confirmado: 2026-12-04 06:38:11. Fin de la verificación: 10:10:41.
- **Activo desde el arranque: 3 h 32 min**, por debajo de la estimación. El usuario cerró la medición cuando le quedaban
  unas dos horas, según el cálculo de ese momento.
- Esperas por el usuario: ninguna registrada. Hubo preguntas suyas mientras corrían las mediciones.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 0 min 47 s | 0 % | 1 |
| Código y tests | 44 min 06 s | 21 % | 2 |
| Aceptación | 30 min 17 s | 14 % | 1 |
| Revisión RDD | 17 min 08 s | 8 % | 2 |
| Correcciones de hallazgos | 2 h 00 min | 57 % | 1 |
| **Total activo** | **3 h 32 min** | **100 %** | **7** |

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Checks (fmt, clippy, suite de tests) | suite T1 | 06:48:18 | 07:01:16 | 12 min 58 s |
| Checks (fmt, clippy, suite de tests) | suite T2 | 07:05:40 | 07:23:50 | 18 min 10 s |
| Aceptación | Windows N11 | 07:24:41 | 07:31:31 | 6 min 50 s |
| Aceptación | Kubuntu cycles and N11 | 07:24:31 | 07:36:07 | 11 min 36 s |
| Aceptación | Windows N11 rerun | 07:32:11 | 07:52:41 | 20 min 30 s |
| Aceptación | Kubuntu N11 | 07:36:25 | 07:54:13 | 17 min 48 s |
| Revisión RDD | codex-R1 | 07:55:27 | 08:09:26 | 13 min 59 s |
| Aceptación | Kubuntu N11 protocol | 08:10:29 | 09:06:22 | 55 min 53 s |
| Aceptación | Windows N11 protocol | 08:25:59 | 09:17:57 | 51 min 58 s |
| Aceptación | Windows N11 loads apart | 09:18:15 | 10:02:58 | 44 min 43 s |
| Aceptación | Windows A/A/B of tree loads | 10:03:21 | 10:10:24 | 7 min 03 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **31 min 08 s** |
| **Aceptación (total)** | | | | **3 h 36 min** |
| **Revisión RDD (total)** | | | | **13 min 59 s** |

Tarea en segundo plano sin cerrar, no contada: Aceptación / Kubuntu W33 A/A/B and loads apart desde 09:07:14.

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `1b7c8d0b` | feat(query)!: lend the query cursor's rows one at a time | T1 | 23 min 15 s | Exploración y mapa 0 min 47 s, Código y tests 22 min 28 s |
| `5838a20f` | test(query): pin the one-row cursor's reads, errors, rows examined and compile-time rules | T1, T2 | 22 min 36 s | Código y tests 21 min 29 s, Revisión RDD 1 min 07 s |
| `9bf4d905` | docs: describe the one-row query cursor in the guide and annotate the design documents | | 0 min 00 s | |
| `f5f8785c` | fix(bench): run W33 to W35 from the stores they start from in the load A/B script | T2, T4 | 8 min 02 s | Código y tests 0 min 09 s, Aceptación 7 min 53 s |
| `f45a0e4f` | docs(odd): record the one-row cursor measurements | T4 | 22 min 24 s | Aceptación 22 min 24 s |
| `a8c721f0` | docs(odd): record the RDD review of the one-row cursor's last slice | T5 | 0 min 58 s | Revisión RDD 0 min 58 s |
| `e9252cec` | fix(tooling): let the generated skill registry change during a Codex review | T5, Codex R1 R2 | 26 min 31 s | Revisión RDD 15 min 03 s, Correcciones de hallazgos 11 min 28 s |
| `c50b0728` | test(query): read every path one row at a time in a write after its changes | Codex R1 R2 | 2 min 57 s | Correcciones de hallazgos 2 min 57 s |
| `33c6db42` | docs(review): add the first Codex code review of the one-row cursor | Codex R1 R2 | 0 min 11 s | Correcciones de hallazgos 0 min 11 s |
| `8c7ed5af` | docs(odd): close the one-row cursor's measurement and record the Codex resolutions | Codex R1 R2 | 1 h 45 min | Correcciones de hallazgos 1 h 45 min |
| **Total** | | | **3 h 32 min** | |

Las dos horas de «Correcciones de hallazgos» engañan: corregir llevó unos 14 minutos. El resto fue esperar el protocolo de
N11 que pedía R1.

## Cambios (`702f69d5..8c7ed5af`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 865 | 304 | 711 | 57 | 34 |
| `crates/krummi` | 164 | 199 | 130 | 29 | 7 |
| `odd` | 211 | 0 | — | — | 2 |
| `docs` | 167 | 35 | — | — | 9 |
| `crates/krummi-bench` | 11 | 22 | 11 | 0 | 2 |
| `.claude` | 18 | 14 | 8 | 7 | 4 |
| `scripts` | 3 | 2 | 2 | 1 | 1 |
| **Total** | **1.439** | **576** | **862** | **94** | **59** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin lockfiles ni archivos generados. No había un pronóstico de líneas.

## Resumen

Las filas de una consulta se leen con `while let Some(row) = cursor.next()?`, una cada vez, como con `sqlite3_step` o el
`DataReader` de .NET. La fila se puede leer hasta la siguiente lectura, y el compilador rechaza el código que la usa
después. El cursor no lee por adelantado: las filas examinadas son las necesarias para llegar a la fila prestada. La
cancelación se comprueba en cada lectura, y el tiempo en la primera y cada 1.024 filas. En el motor, el cursor guarda una
sola fila y cada lectura escribe la siguiente en su lugar; el código de producción del motor queda más corto que con los
lotes.

Es un cambio incompatible de la API de Rust: `next_batch`, `Batch` y `batch_rows` ya no existen.

## Decisiones tomadas sin preguntar

- **Nombre de la lectura:** `next()`, aunque no es el de un iterador de Rust. El PRD lo dejaba a la implementación.
- **Un solo commit para el cambio de la API y todos sus usos (T1):** por separado no compilaba.
- **Dos ganchos de prueba nuevos**, solo con `test-hooks`: un error del almacén y un tiempo vencido en una fila dada. Sin
  ellos, AC-CF3 no se podía comprobar en un lugar exacto.
- **El registro de skills, exceptuado en el guarda de Codex** (`e9252cec`): lo pidió el usuario durante la corrida.

## Pendiente (no bloquea)

- **Resuelto después del cierre: el N11 de Kubuntu.** La corrida que seguía sola terminó a las 11:50 UTC del 2026-12-04
  (`work/runner/20261204T090718.805Z-33c6db42e2f7-run`). Diez rondas, rama ÷ base en operaciones por segundo: W1 0,978,
  W4 0,996, W5 1,002, W6 0,987, W9 0,989, W10 1,012, W19 1,125, W22 1,006, W26 0,990, W31 1,006 y W32 1,007. Ninguna pierde
  más de un 2,2 %, y la pérdida de W26 no se repite. Los dos puntos siguientes quedan como estaban al cerrar.
- **N11 incompleto en Kubuntu.** Faltan las diez rondas de las once cargas que se apartaron más de un 3 % en la pasada
  única: W1, W4, W5, W6, W9, W10, W19, W22, W26, W31 y W32. Ninguna usa el módulo de consultas. La corrida sigue sola en
  la máquina y sus resultados quedarán en `work/runner/`.
- **W26, un 3 % más lenta en Kubuntu sin que su código haya cambiado** (0,969 en veinte rondas, con 0,999 de la base
  contra sí misma). No está explicado. Puede ser la ubicación del código en el binario, pero no se comprobó.
- **Sin ronda de seguimiento de Codex.** La corrección de R2 no la ha revisado Codex; sí la revisó RDD.
- **CU22 sigue sin cumplirse para W33 y W34**, como antes de este cambio.
- **Registro de skills.** Si algo lo altera durante una corrida de Codex, Gentle AI lo repara en el siguiente mensaje del
  usuario, no antes. Se cerraría regenerándolo al terminar la corrida.

**Riesgo:** ítem 3 (contrato que otros usan). Cambia y quita API pública de Rust, pedido por el PRD; todos los usos del
repositorio están migrados.
