# Rendimiento de las consultas: W34 un 4,7 % más rápida; la especialización del intérprete, descartada

Informe de cierre de `queries-performance` (2026-12-03). Enfoque de ejecución: ODD.
Origen: sin PRD (optimización sin cambio de producto); propuestas del
[análisis de Codex](../../../docs/reviews/queries-performance/2026-12-03-code.md). Documento de ejecución:
[queries-performance.md](queries-performance.md).

En la rama `feat/queries-single-table`, último commit de código `fe59117d`. Sin fusionar y sin publicar.

## Resultado

- **Especificación:** S1 (R1, lugar vacío del lote) y S2 (R2, reserva del primer lote) entregadas; S3 (R3,
  despacho una vez por lote) probada y revertida por medición; S4 (especialización del recorrido interno) no se
  intentó, porque S3 no pagó; S5 (medición) y S6 (comprobaciones y revisiones) cumplidas. `cargo test --workspace`
  en `fe59117d`: 1.539 pruebas pasadas, 0 fallidas y 38 ignoradas; `fmt` y `clippy` limpios, cada uno con su propio
  código de salida.
- **Medición (Kubuntu).** Ciclos de usuario dentro de cada lado de `query_overhead`, con la base y cada variante
  compiladas en la misma sesión y alternadas en cada ronda, seis repeticiones por invocación
  (`work/runner/20261203T181204.709Z-fe59117df2a4-run`):

  | Carga | Base (Mciclos) | T1 | T1 + T2 (`fe59117d`) |
  |---|---|---|---|
  | W34, consulta | 28.505 / 27.935 / 28.291 | 27.593 / 27.909 / 27.893 (−1,6 %) | 26.999 / 26.841 / 26.869 (**−4,7 %**) |
  | W35, consulta | 187.570 / 188.344 | 187.427 / 187.963 | 188.025 / 187.311 (igual) |
  | W33, consulta | 30.064 / 30.102 / 29.814 | 29.604 / 29.851 / 30.477 | 29.662 / 30.421 / 29.995 (igual) |

  Cada ronda de `fe59117d` en W34 queda por debajo de la ronda más rápida de la base. El lado directo (W27) va de
  13.306 a 14.354 en todas las variantes, que comparten su código; con su media, W34 ÷ W27 pasa de alrededor de
  0,49 a 0,51. W1–W32 no se volvieron a medir: no usan `crate::query`, lo único que cambian estos commits.
- **Revisiones:** RDD del tramo completo, aprobada sin hallazgos. Codex aprobó en la primera ronda, sin hallazgos ni
  preguntas ([informe](../../../docs/reviews/queries-performance/2026-12-03-code-02.md)); repitió `fmt`, `clippy` y la
  suite.
- **Hallazgos corregidos por el camino:**
  - **T2 hacía W33 un 7,6 % más lenta** (31.937 / 32.211 frente a 29.727 / 29.826). W33 no tiene límite, así que
    `remaining` vale `u64::MAX` y cada búsqueda reservaba 255 filas para una. Se corrigió en `fe59117d`: solo reserva
    un cursor con límite. La segunda medición confirma que la regresión desapareció.
  - **T3 hacía W34 entre un 1,2 y un 2,3 % más lenta que T2** en las tres rondas. Se revirtió en `505ddae4`.
  - **El script de medición se cortó dos veces con el estado 141.** Con `pipefail`, el SIGPIPE de `perf report` en
    el informe auxiliar de símbolos mataba la corrida. La primera corrección no se aplicó, porque la edición falló en
    silencio dentro de una orden en segundo plano; la segunda se hizo con Edit y se comprobó antes de relanzar.

## RDD reviews

| Commits | Lenses | Result | Findings and resolution | Lineage |
|---|---|---|---|---|
| `bb9bc640..fe59117d` | resilience, reliability | aprobada | ninguno | `review-3bcfbfaad86f0c58` |

La evaluación de `bb9bc640..c6197f26` dio riesgo medio y `under_budget`, así que T1 se revisó con el resto del tramo.

## Time

- Estimación: de 4 a 6 h. Arranque confirmado: 2026-12-03 17:25:43. Fin de la verificación: 18:44:13.
- **Activo desde el arranque: 1 h 18 min**, muy por debajo de la estimación. Los cambios son pequeños (20 líneas de
  código en tres archivos), T4 no se hizo y Codex aprobó en la primera ronda.
- Esperas por el usuario: ninguna durante la corrida.

### Time by phase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Plan (documento de ejecución) | 0 min 51 s | 1 % | 1 |
| Código y tests | 42 min 43 s | 54 % | 3 |
| Revisión RDD | 15 min 02 s | 19 % | 1 |
| Correcciones de hallazgos | 19 min 54 s | 25 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **1 h 18 min** | **100 %** | **7** |

- Inicio: 2026-12-03 17:25:43 +00:00. Fin: 2026-12-03 18:44:13 +00:00.
- Arranque confirmado: 17:25:43. Activo desde el arranque: **1 h 18 min** (compárese con la estimación); antes del
  arranque: 0 min 00 s.
- Esperas por el usuario (fuera del activo): 0 min 00 s.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | Kubuntu A/B T1-T3 | 17:37:48 | 17:41:09 | 3 min 21 s |
| Aceptación | Kubuntu A/B T1-T3 rerun | 17:41:23 | 17:44:28 | 3 min 05 s |
| Aceptación | Kubuntu A/B T1-T3 rerun 2 | 17:45:05 | 17:47:58 | 2 min 53 s |
| Checks (fmt, clippy, suite de tests) | suite 1f4493cf | 17:37:48 | 17:52:28 | 14 min 40 s |
| Aceptación | Kubuntu A/B T1-T3 rerun 3 | 17:48:07 | 18:08:49 | 20 min 42 s |
| Checks (fmt, clippy, suite de tests) | suite fe59117d | 18:12:15 | 18:25:20 | 13 min 05 s |
| Aceptación | Kubuntu A/B T1-T2fix | 18:12:02 | 18:28:39 | 16 min 37 s |
| Revisión RDD | codex-R1 | 18:30:10 | 18:43:54 | 13 min 44 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **27 min 45 s** |
| **Aceptación (total)** | | | | **46 min 38 s** |
| **Revisión RDD (total)** | | | | **13 min 44 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `c6197f26` | perf(query): read a batch's new rows into a vacant slot | T1 | 4 min 49 s | Plan (documento de ejecución) 0 min 51 s, Código y tests 3 min 58 s |
| `d0a46606` | perf(query): make room for a cursor's first batch after its first row | T1, T2 | 2 min 45 s | Código y tests 2 min 45 s |
| `1f4493cf` | perf(query): read a keyed scan's stream without a virtual call per row | T2, T3 | 3 min 53 s | Código y tests 3 min 53 s |
| `505ddae4` | revert(query): read a keyed scan's stream through its virtual call again | T3 | 32 min 07 s | Código y tests 32 min 07 s |
| `fe59117d` | perf(query): make room for a first batch only for a cursor with a limit | T2 | 2 min 39 s | Correcciones de hallazgos 2 min 39 s |
| `b870e566` | docs(odd): record the queries-performance measurements and RDD review | T2, T6 | 18 min 04 s | Revisión RDD 0 min 49 s, Correcciones de hallazgos 17 min 15 s |
| `11df806f` | docs(review): add the Codex code review of queries-performance | T6 | 14 min 12 s | Revisión RDD 14 min 12 s |
| — | después del último commit | T6 | 0 min 01 s | Revisión RDD 0 min 01 s |
| **Total** | | | **1 h 18 min** | |

Casi todo el activo es esperar mediciones y revisiones en primer plano. Los 32 minutos de «Código y tests» antes de
la reversión de T3 son la primera medición y sus dos reintentos por el estado 141, y los 17 minutos de
«Correcciones de hallazgos» son la segunda medición. Escribir el código llevó menos de 15 minutos.

## Change report (`bb9bc640..11df806f`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `odd` | 111 | 0 | — | — | 2 |
| `docs` | 70 | 0 | — | — | 1 |
| `crates/krummi` | 20 | 4 | 10 | 9 | 3 |
| **Total** | **201** | **4** | **10** | **9** | **6** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin lockfiles ni archivos generados. No había un pronóstico de líneas.

## Summary

Las consultas por intervalos con límite, como W34, entregan sus filas un 4,7 % más rápido. Los cambios que se
quedaron son dos:

- **T1:** un lugar nuevo del lote empieza como `RawRow::Vacant`, una variante sin datos, en lugar de un vector vacío.
- **T2:** el primer lote de un cursor con límite reserva de una vez lugar para el resto de su primer lote, hasta 255
  filas, en vez de crecer por pasos.

Lo que no pagó también es un resultado. Leer la fuente de clave sin una llamada virtual por fila (T3) hizo la
consulta un poco más lenta, y confirmó lo que anticipaba el análisis de Codex: el despacho no es donde está la
diferencia con el acceso directo. W34 sigue en alrededor de 0,51 de W27, lejos del 0,80 de CU22. El análisis ubica
el resto en el modelo de lotes y en la lectura de las columnas.

## Defaults chosen without asking

- **Tope de la reserva de T2:** 255 filas (el resto de un lote por defecto, unos 24 KB), no las 100 que proponía
  Codex, para no ajustarlo al límite de W34.
- **Corrección de T2:** al aparecer la regresión de W33, la reserva quedó solo para los cursores con límite, como
  pedía la propuesta original («exact, limited ranges»), en lugar de revertir T2.
- **T4 no se intentó:** la condición, fijada antes de medir, era que T3 pagara.
- **W1–W32 no se volvieron a medir:** los commits solo cambian `crates/krummi/src/query`, que esas cargas no usan.
- **Rondas:** tres de W34 y de W33 en la medición final, y dos de W35, que sirve de control.

## Pending (non-blocking)

- **CU22 sigue sin cumplirse para W34 (≈ 0,51) ni para W33 (≈ 0,62).** Ya no se cumplía antes de esta corrida. Según
  el análisis de Codex, el modelo de lotes y la lectura de columnas dejan un techo de alrededor de 0,62 incluso si
  desapareciera todo lo atacable dentro del intérprete. La pregunta de producto que queda abierta es una API que
  preste las filas de a una, que choca con CU15; también se puede anotar CU22 con ese techo. Es una decisión de
  producto, no de esta corrida.
- **T2 no tiene prueba propia:** la capacidad del lote no se ve desde la API pública. Su efecto está medido, y las
  pruebas existentes cubren el comportamiento observable del cursor (lotes, fin, fallos y cancelación).

**Risk:** none.

## Manual cleanup

- `C:\Users\JESUS~1.LOP\AppData\Local\Temp\claude\c44eb67d18d9fc5b\94f97d35-37f6-4ccc-910d-7dc794a43ce7\scratchpad\abw`
  (1,3 GB): compilaciones de la base y de la rama de corridas anteriores.
