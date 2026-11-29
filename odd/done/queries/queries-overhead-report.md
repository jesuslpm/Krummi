# Sobrecoste de las consultas reducido: verificado, en la rama sin fusionar

Informe de cierre de `queries-overhead` (2026-11-29). Enfoque de ejecución: ODD.
Fuente de producto: el umbral de CU22 de [queries-single-table.prd.md](../../../docs/prd/krummi/queries/queries-single-table.prd.md)
(W33 a W35 frente a su operación directa, 0,80), que la ejecución anterior dejó como cambio aparte por K13; no cambia
el comportamiento del producto. Documento de ejecución: [queries-overhead.md](queries-overhead.md).

Rama `feat/queries-single-table` del worktree `C:\wt\krummi-queries-single-table` (decisión del usuario, L2), sin
fusionar en `main` y sin subir. Base: `0e97d87`. Último commit de código: `7c79366`; los posteriores solo añaden
registros, la revisión de Codex y este informe.

## Resultado

- **Especificación:** el perfil en Linux (S1) y los pasos 1, 2 y 3 (S2–S4), con todas las mediciones y perfiles en el
  runner de Kubuntu (S5):
  - **Paso 1 (`196f126`):** las filas se leen con una proyección de todas las columnas que la sentencia compilada
    prepara una sola vez, sin ocupar las plazas de la aplicación (CU13).
  - **Paso 2:**
    - Cuando el primer camino por clave es seguro, el planificador lo elige sin calcular los demás (`b88fe0b`).
    - Los presupuestos del almacén se resuelven una vez y la proyección del resultado se comparte (`3673fd2`).
    - Por propuesta del usuario (L12, L13): un índice que cubre la consulta frente al recorrido completo se elige sin
      estimar (`28f4c23`), y lo mismo una igualdad sobre toda la clave de un índice único (`eff542b`).
    - Las estadísticas guardadas se decodifican una vez por transacción de lectura (`fb14c1a`).
  - **Paso 3 (`dcebadc`):** un camino por clave cuyos rangos expresan exactamente cada hoja del predicado no filtra
    otra vez sus filas.
  - **Chequeos:** `cargo test --workspace --no-fail-fast` sobre `7c79366`, en Windows: 1.500 pasan, 0 fallan, 38
    ignoradas. `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings` sin avisos.
- **Medición:** `query_overhead --completa` en Linux (1.000.000 de filas), razón de la consulta a su operación directa:

  | Carga | Base `bf19a8f` | Final `3633da1` |
  |---|---|---|
  | W33 / W26 (lectura por clave) | 0,46 | 0,60 |
  | W34 / W27 (intervalo por clave, 100 filas) | 0,26 | 0,31 |
  | W35 / W32 (intervalo por índice, 100 filas) | 0,80 | 0,83 |
  | Consulta cubierta por `ix_n` (filas/s) | 217.835 (`778ef5d`) | 761.471 |
  | Consulta estimada por `ix_n` (filas/s) | 215.934 (`6e0fdb4`) | 474.252 |

  Runs: `work/runner/20261129T074222.211Z-bf19a8fddf23-run` y `work/runner/20261129T094620.159Z-3633da1db08c-run`;
  las consultas cubierta y estimada, en L12 y L15. Entre ejecuciones del mismo código, la operación directa varía
  alrededor de un 4 % (±0,02 en una razón).
- **Revisiones:**
  - RDD en cada commit (tabla RDD).
  - Revisión cruzada de Codex de `0e97d87..3ee873a`, aprobada en la primera ronda:
    [2026-11-29-code.md](../../../docs/reviews/queries-overhead/2026-11-29-code.md), «Approved — no findings in the
    requested scope.»; resoluciones en
    [2026-11-29-code-resolutions.md](../../../docs/reviews/queries-overhead/2026-11-29-code-resolutions.md).
- **Hallazgos corregidos por el camino:**
  - **De las pruebas y las mutaciones:**
    - La prueba de nulos del paso 3 no fallaba al quitar la condición: un `i64` contra un `i64` nunca pierde una cota.
      Pasó a un `i32` con cotas fuera de su rango, el caso que encontró `random_plans` (L17).
    - Una prueba de `fb14c1a` incumplía `clippy -D warnings` (`fb79579`).
  - **De RDD:**
    - Faltaba la prueba de exactitud por tipo que pedía S4.
    - El gancho de prueba no demostraba que algún camino saltara el filtro.
    - Al pasar el cálculo del tiempo límite a `Control::new`, el tiempo límite empezaba después de volver a enlazar la
      sentencia.

## RDD reviews

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `0e97d87..dcebadc` | las cuatro | aprobado | **Corregidos en `3633da1`:** avisos de un comentario de documentación desplazado, el nombre de un ayudante del ejemplo y la falta de pruebas de exactitud por tipo (`exact_ranges.rs`), y la sugerencia del invariante de `Control::new`. **Descartada con evidencia:** la sugerencia de una estimación con más filas que la tabla (`estimate_rows` acota a 1, `plan.rs:965`, `:978`) | `review-fdd65b0d073379f1` |
| `dcebadc..3633da1` | resiliencia, legibilidad, fiabilidad | aprobado | **Corregidos en `6aa2b31`:** el aviso de que la referencia no se comprobaba como recorrido completo, y las sugerencias de demostrar el salto del filtro (`Considered.filtered`), el umbral sin justificar, el nombre que tapaba una función y el comentario de `Case` | `review-c7c40561d27a9ccf` |
| `3633da1..6aa2b31` | legibilidad, fiabilidad | aprobado | **Corregidos en `957c3a5`:** los avisos de que el tiempo límite empezaba después de enlazar, y la sugerencia de compartir `needs_filter` entre la ejecución y el gancho | `review-0297eb13d52c037c` |
| `6aa2b31..957c3a5` | legibilidad, fiabilidad | aprobado | **Aceptada sin cambio:** que el tiempo límite y los presupuestos lleguen por separado a `Control::new`. **En `65fee9e`:** la nueva prueba de un tiempo límite lejano | `review-0332e907d02e2d6f` |
| `957c3a5..65fee9e` | legibilidad, fiabilidad | aprobado | **Corregidas en `7c79366`:** dos sugerencias sobre el comentario de la prueba (la rama del desbordamiento queda sin cubrir) | `review-98a57ba59d365fec` |
| `65fee9e..7c79366` | legibilidad | aprobado | ninguno | `review-6a1823a844163019` |

Evaluaciones sin revisión:
- `0e97d87..196f126` fue `medium`, `under_budget`; quedó pendiente y lo cubrió la primera fila.
- El primer intento de revisar `dcebadc..3633da1` agotó su tiempo (`operation_timeout`, `retry_safe`) mientras corría
  la suite, y se repitió.

## Tiempo

- Estimación: 5–9 h. Arranque real: 2026-11-29 07:33:29 UTC. Fin: 2026-11-29 11:17:17 UTC.
- **Duración activa desde el arranque: 3 h 43 min**, por debajo de la estimación.
- Esperas por el usuario: solo la de la estimación (25 s). Las conversaciones de la mitad de la ejecución sobre el
  plan, las estadísticas y la carrera (L10–L16) no se marcaron como espera, así que cuentan en el tiempo activo.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 7 min 56 s | 4 % | 1 |
| Código y tests | 4 min 54 s | 2 % | 1 |
| Checks (fmt, clippy, suite de tests) | 3 h 30 min | 94 % | 4 |
| Cierre (informe y merge) | 0 min 01 s | 0 % | 1 |
| **Total activo** | **3 h 43 min** | **100 %** | **7** |

- Inicio: 2026-11-29 07:33:04 +00:00. Fin: 2026-11-29 11:17:17 +00:00.
- Arranque confirmado: 07:33:29. Activo desde el arranque: **3 h 43 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario (fuera del activo): 0 min 25 s.
  - 07:33:04–07:33:29 (0 min 25 s): estimate

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Exploración y mapa | linux-profile | 07:34:58 | 07:35:34 | 0 min 36 s |
| Aceptación | linux-qo-base | 07:41:48 | 07:44:03 | 2 min 15 s |
| Exploración y mapa | linux-profile | 07:50:12 | 07:51:20 | 1 min 08 s |
| Aceptación | linux-qo-T1 | 07:56:36 | 07:58:23 | 1 min 47 s |
| Exploración y mapa | linux-profile-T1 | 07:58:42 | 07:59:22 | 0 min 40 s |
| Aceptación | linux-qo-T2 | 08:05:08 | 08:06:53 | 1 min 45 s |
| Exploración y mapa | linux-profile-T2 | 08:16:55 | 08:17:30 | 0 min 35 s |
| Aceptación | linux-qo-T2b | 08:20:12 | 08:21:53 | 1 min 41 s |
| Aceptación | linux-covered-base | 08:37:35 | 08:38:19 | 0 min 44 s |
| Aceptación | linux-covered-rule | 08:40:18 | 08:42:02 | 1 min 44 s |
| Exploración y mapa | linux-profile-estimate | 08:44:58 | 08:46:01 | 1 min 03 s |
| Aceptación | linux-estimated | 08:58:53 | 09:03:24 | 4 min 31 s |
| Aceptación | linux-qo-T3 | 09:30:55 | 09:32:55 | 2 min 00 s |
| Revisión RDD | rdd-0e97d87 | 09:33:39 | 09:35:36 | 1 min 57 s |
| Revisión RDD | rdd-dcebadc | 09:46:53 | 09:47:31 | 0 min 38 s |
| Aceptación | linux-qo-final | 09:46:17 | 09:48:17 | 2 min 00 s |
| Revisión RDD | rdd-dcebadc | 09:59:32 | 10:00:13 | 0 min 41 s |
| Revisión RDD | rdd-3633da1 | 10:16:04 | 10:16:39 | 0 min 35 s |
| Revisión RDD | rdd-6aa2b31 | 10:39:39 | 10:40:14 | 0 min 35 s |
| Revisión RDD | rdd-957c3a5 | 10:42:21 | 10:42:49 | 0 min 28 s |
| Revisión RDD | rdd-65fee9e | 10:43:17 | 10:43:37 | 0 min 20 s |
| Revisión RDD | codex-R1 | 11:00:08 | 11:16:39 | 16 min 31 s |
| **Exploración y mapa (total)** | | | | **4 min 02 s** |
| **Aceptación (total)** | | | | **18 min 27 s** |
| **Revisión RDD (total)** | | | | **21 min 45 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `bf19a8fd` | chore(bench): select one load and the repetitions of query_overhead | T0 | 1 min 22 s | Exploración y mapa 1 min 22 s |
| `196f126e` | perf(query): read table rows through a projection prepared once per statement | T0, T1 | 21 min 38 s | Exploración y mapa 6 min 34 s, Checks (fmt, clippy, suite de tests) 15 min 04 s |
| `b88fe0b8` | perf(query): choose a certain first path without planning the others | T1 | 8 min 33 s | Checks (fmt, clippy, suite de tests) 8 min 33 s |
| `3673fd23` | perf(query): resolve the store budgets once and share the projection | T2 | 15 min 04 s | Checks (fmt, clippy, suite de tests) 15 min 04 s |
| `778ef5df` | chore(bench): time a covered index query in query_overhead | T2 | 17 min 23 s | Checks (fmt, clippy, suite de tests) 17 min 23 s |
| `28f4c23c` | perf(query): read a covering index without estimating it against the full scan | T2 | 2 min 42 s | Checks (fmt, clippy, suite de tests) 2 min 42 s |
| `eff542bd` | perf(query): read a unique index by its whole key without estimating | T2 | 15 min 29 s | Checks (fmt, clippy, suite de tests) 15 min 29 s |
| `6e0fdb40` | chore(bench): time a query that estimates its paths in query_overhead | T2 | 2 min 56 s | Checks (fmt, clippy, suite de tests) 2 min 56 s |
| `fb14c1a0` | perf(statistics): decode the saved statistics once per read transaction | T2 | 0 min 10 s | Checks (fmt, clippy, suite de tests) 0 min 10 s |
| `fb79579a` | test(statistics): drop a needless drop in the ST1 estimate test | T2, T3 | 27 min 50 s | Código y tests 0 min 35 s, Checks (fmt, clippy, suite de tests) 27 min 15 s |
| `dcebadcf` | perf(query): skip the filter when a keyed path's ranges hold exactly its rows | T3 | 4 min 11 s | Código y tests 4 min 11 s |
| `3633da1d` | fix(query): address the RDD review of the query overhead work | T3 | 15 min 22 s | Código y tests 0 min 08 s, Checks (fmt, clippy, suite de tests) 15 min 14 s |
| `6aa2b31e` | test(query): prove that exact ranges skip the filter against the full scan | T3, T4 | 16 min 29 s | Checks (fmt, clippy, suite de tests) 16 min 29 s |
| `957c3a59` | fix(query): start the deadline before binding and share the filter decision | T4 | 16 min 33 s | Checks (fmt, clippy, suite de tests) 16 min 33 s |
| `65fee9eb` | test(query): a far deadline does not end the execution | T4 | 23 min 00 s | Checks (fmt, clippy, suite de tests) 23 min 00 s |
| `7c793662` | test(query): say what the far deadline test leaves uncovered | T4 | 0 min 51 s | Checks (fmt, clippy, suite de tests) 0 min 51 s |
| `3ee873a7` | docs(queries): record the RDD reviews of the query overhead work | T4 | 16 min 57 s | Checks (fmt, clippy, suite de tests) 16 min 57 s |
| — | después del último commit | T4 | 17 min 18 s | Checks (fmt, clippy, suite de tests) 17 min 17 s, Cierre (informe y merge) 0 min 01 s |
| **Total** | | | **3 h 43 min** | |

El registro de fases reparte mal el tiempo. Desde el paso 2 no se marcó `implement` en cada tarea, así que casi todo el
código y su discusión quedaron en «Checks». El total activo y el tiempo por commit sí son medidos; el reparto por fase
no lo es.

## Informe de cambios (`0e97d87..HEAD`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 559 | 188 | 469 | 72 | 16 |
| `crates/krummi-query` | 649 | 0 | 583 | 46 | 5 |
| `odd` | 282 | 0 | — | — | 2 |
| `crates/krummi-bench` | 115 | 17 | 98 | 14 | 1 |
| **Total** | **1.605** | **205** | **1.150** | **132** | **24** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Resumen

Las consultas cuestan menos por ejecución y por fila. El efecto es mayor en las consultas que se ejecutan muchas veces
con pocas filas:
- La lectura por clave (W33) pasa de 0,46 a 0,60 de la lectura directa.
- Un índice que cubre la consulta se usa 3,5 veces más rápido.
- Una consulta que estima sus caminos va 2,2 veces más rápida.

Las decisiones técnicas más visibles:
- **La proyección de las filas vive en el plan compilado,** fuera de las plazas de la aplicación.
- **El planificador fija sin estimar los caminos que no dependen de los valores,** y elige siempre lo mismo que la
  búsqueda completa; `chosen_position` lo comprueba sobre 10.000 consultas. Son el punto de la clave primaria, el de un
  índice único, el índice que cubre frente al recorrido completo y el orden con límite.
- **El filtro residual se quita solo con rangos exactos:** enteros, tipos temporales y `ulid`, el prefijo completo, sin
  nulos del lado abierto.
- **Las estadísticas guardadas se decodifican una vez por transacción,** sin cambiar cuál se usa (ST1).

## Decisiones tomadas sin preguntar

- **La regla del índice que cubre:** fija las entradas solo cuando la tabla tiene más de `LOOKUP / (ROW - ENTRY)` = 8
  filas y queda presupuesto de planificación, para elegir exactamente lo mismo que la búsqueda (L12).
- **Los tipos exactos son una lista conservadora:** coma flotante, decimales y textos con intercalación conservan el
  filtro aunque quizá no lo necesiten (L17).
- **El tiempo límite empieza al resolverse los presupuestos,** antes de enlazar con el catálogo. Antes de ese punto solo
  hay comprobaciones de la llamada en memoria, en el orden de AC-CU10 (L22).
- **El gancho de prueba `Considered` gana el campo `filtered`** (oculto, no forma parte de la interfaz) (L21).
- **La caché de estadísticas es por transacción** y no por almacén: la clave de una estadística guardada no distingue
  versiones entre confirmaciones (L16).

## Pendiente (no bloquea)

- **W33 (0,60) y W34 (0,31) siguen por debajo de 0,80;** W35 (0,83) lo cumple. CS14 y K13 lo admiten: «un umbral
  incumplido sigue K13 del banco: no impide cerrar el PRD hijo y se convierte en un cambio aparte».
  - En W33 queda la maquinaria de cada ejecución: el cursor, mover estructuras y copiar los argumentos (L9).
  - En W34 queda la lectura de cada valor como `Value`: el enlace por valor y la comprobación UTF-8, que solo se evita
    con `unsafe`, que `krummi` no admite (D12) (L8).
- **Estadísticas iguales para todo el almacén:** cambio aparte, decidido por el usuario (L16). La caché la invalida o la
  actualiza quien confirma. Exige enmendar ST1 y ST9 del PRD de estadísticas, revisarlo con Codex y probar la carrera
  entre invalidar y llenar. Ayudaría a las transacciones cortas, que hoy pagan la primera estimación.
- **Ninguna prueba determinista demuestra que el tiempo de volver a enlazar cuente contra el tiempo límite,** y la rama
  del tiempo límite que el reloj no puede representar no se alcanza en Windows ni en Linux (L23).
- **El banco completo con `--solo-krummi-voron` no se volvió a ejecutar;** la medida es `query_overhead`, con las mismas
  funciones del trabajador del banco.
- **Siguen los pendientes de la ejecución anterior** (`multivalor-carga` en Windows, las direcciones del recorrido de
  un almacén temporal), que no tocan este cambio.

**Riesgo:**
- **Ítem 4:** la caché de estadísticas de una transacción de lectura, que comparten sus hilos, va bajo un `Mutex` y no
  guarda los fallos.
- **Corrección de los resultados:** que el paso 3 quite el filtro es un error difícil de detectar. Lo cubren
  `exact_ranges.rs`, `random_plans.rs`, las pruebas del planificador y las mutaciones de L17 y L21. RDD revisó cada
  commit y Codex aprobó el tramo.

## Limpieza manual

- `work/runner/2026112*` de esta ejecución (perfiles y registros del runner; los `folded-*.txt.gz` pesan menos de 60
  KB cada uno).
- `work/t1-tests.txt` a `work/final4-tests.txt` y `work/qo-phases-report.md`.
- En la máquina Linux, `~/krummi-runner/results/` guarda los `perf.data` del perfil de base (unos 11 MB).
