# Búsquedas por clave primaria con código propio: `id = ?` y `id in (...)` mejoran; el intervalo se descarta

Informe de cierre de `queries-specialized` (2026-12-04). Enfoque de ejecución: ODD.
Origen: sin PRD (optimización sin cambio de producto), a partir de la idea del usuario: «Yo creo que debería hacerse para cada
caso concreto id = ?, id IN (...) y rango. [...] Habría que medirlo, pero es una idea». Documento de ejecución:
[queries-specialized.md](queries-specialized.md).

En la rama `feat/queries-single-table`, último commit de código `6fc0126b`. Sin fusionar y sin publicar.

## Resultado

- **`id = ?`:** al preparar la sentencia se reconoce que busca por la clave primaria completa. Cada ejecución busca la fila
  directamente, sin armar la lista de claves y límites, elegir camino ni crear la fuente que los recorre.
- **`id in (...)`:** usa el mismo camino. El cursor recorre la lista ya ordenada de la ejecución, que antes se ordenaba otra
  vez y se copiaba dos veces. Entre buscar las claves y recorrer la tabla decide con los mismos costos que el planificador.
- **Intervalo:** descartado sin escribirlo. Según el perfil, ahorraría alrededor de un 1,3 % de W34, que varía entre un 3 y un
  4 % solo por el nombre del archivo del programa.
- **Comprobaciones:** `cargo test --workspace` en `6fc0126b`: 1.563 pruebas pasadas, 0 fallidas y 38 ignoradas; `fmt` y `clippy`
  con código de salida 0. Las pruebas nuevas (`crates/krummi-query/tests/key_lookup.rs`) comparan cada ejecución con el mismo
  camino forzado por el general: filas, orden, errores, límites, cancelación y filas examinadas, lectura por lectura.
- **Revisiones:** RDD aprobado dos veces. Codex encontró dos defectos mayores en la primera ronda y aprobó en la segunda.
- **Defectos corregidos por el camino:**
  - **W34 gastaba un 7,8 % más de ciclos** en Kubuntu al agregar el caso nuevo a la función que entrega cada fila. Se corrigió
    poniendo cada etapa del cursor en su propia función (`ed7874ca`).
  - **R1 de Codex (mayor):** una clave primaria con muchas columnas cuyos valores, juntos, pasan del máximo fallaba en vez de no
    dar filas. Corregido en `6fc0126b`.
  - **R2 de Codex (mayor):** una lista de claves ignoraba un presupuesto de planificación de cero. Corregido en `6fc0126b`.

## Medición

Base: `1be012bf`. En Windows, con el plan de energía del banco y solo los núcleos de rendimiento.

| Carga | Medida | Antes | Ahora | Cambio |
|---|---|---|---|---|
| W33 (`id = ?`) | Kubuntu, N11, 10 rondas | 945,4 ns/op | 817,3 ns/op | **1,157** en op/s |
| W33 | Kubuntu, ciclos | 29.837 Mciclos | 25.511 Mciclos | −14,5 % |
| W33 | Windows, 12 rondas, solo `id = ?` | 2.710,8 ns/op | 2.156,4 ns/op | **1,257** en op/s |
| Lista de 1 clave | Kubuntu, ciclos | 30.526 | 25.514 | −16,4 % |
| Lista de 10 claves | Kubuntu, ciclos | 29.374 | 20.066 | **−31,7 %** |
| Lista de 100 claves | Kubuntu, ciclos | 29.012 | 19.476 | **−32,9 %** |
| Lista de 10 claves | Windows, filas/s | 292.037 | 621.097 | **2,127** |
| Lista de 100 claves | Windows, filas/s | 281.731 | 675.448 | **2,397** |
| W34 (intervalo) | Kubuntu, N11, 10 rondas | 72,8 ns/op | 72,5 ns/op | 1,004 |
| W35 (intervalo de índice) | Kubuntu, N11, 10 rondas | 589,6 ns/op | 586,1 ns/op | 1,006 |

- **Contra el acceso directo** (CU22 pide 0,80), en ciclos de Kubuntu: W33 pasa de 0,632 a **0,722**. Sigue sin llegar.
- **El ruido se midió con la base contra sí misma.** En W33 y en las listas, difiere como mucho un 1,7 %. En W34, entre un 3 y un
  4 % en todas las rondas.
- **`IN` le cuesta a W33 un 3 % de lo que le dio `id = ?`** en Windows (0,970, con 0,983 de la versión contra sí misma).
- **Las cifras son de antes de los arreglos de Codex**, que agregan una condición al preparar y otra al elegir.

Datos: `work/runner/20261204T115016.310Z-174e1b4ee209-run`, `work/runner/20261204T120944.482Z-503c525755cc-run`,
`work/runner/20261204T124212.579Z-29ed3d3e4662-run` y `work/specialized/`.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `33c6db42..36e3861b` | reliability, resilience, readability | aprobada | **WARNING R4-001 y R3-001:** sin pruebas de claves de longitud variable; el camino nuevo no las acepta y ahora una prueba lo fija (`ee8df98b`). **SUGGESTION R2-001:** la elección repite reglas del planificador sin decirlo; comentado en los dos lugares (`ee8df98b`). | `review-df312bff199009ff` |
| `36e3861b..35a47f18` | reliability, resilience | aprobada | ninguno | `review-9692d96f0ef9369c` |

**Codex:** [primera ronda](../../../docs/reviews/queries-specialized/2026-12-04-code.md),
[segunda](../../../docs/reviews/queries-specialized/2026-12-04-code-02.md) y
[resoluciones](../../../docs/reviews/queries-specialized/2026-12-04-code-resolutions.md).

## Tiempo

- Estimación: de 4 a 7 h. Arranque confirmado: 2026-12-04 10:20:43. Fin de la verificación: 13:43:14.
- **Activo desde el arranque: 3 h 22 min**, por debajo de la estimación. El intervalo no llegó a escribirse.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 14 min 56 s | 7 % | 1 |
| Código y tests | 1 h 34 min | 47 % | 2 |
| Aceptación | 57 min 18 s | 28 % | 1 |
| Revisión RDD | 20 min 00 s | 10 % | 2 |
| Correcciones de hallazgos | 16 min 00 s | 8 % | 1 |
| **Total activo** | **3 h 22 min** | **100 %** | **7** |

- Inicio: 2026-12-04 10:20:43 +00:00. Fin: 2026-12-04 13:43:14 +00:00.
- Arranque confirmado: 10:20:43. Activo desde el arranque: **3 h 22 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | Windows W26 W33 A/A/B | 10:49:43 | 11:09:46 | 20 min 03 s |
| Checks (fmt, clippy, suite de tests) | suite T1 | 11:12:55 | 11:29:47 | 16 min 52 s |
| Aceptación | Windows W26 W33 W34 bench plan | 11:30:56 | 11:57:22 | 26 min 26 s |
| Aceptación | Kubuntu cycles of id = ? | 11:50:12 | 12:07:12 | 17 min 00 s |
| Checks (fmt, clippy, suite de tests) | suite T2 | 12:09:57 | 12:24:29 | 14 min 32 s |
| Aceptación | Kubuntu cycles split and lists | 12:09:41 | 12:41:34 | 31 min 53 s |
| Aceptación | Windows lists bench plan | 12:32:19 | 13:06:58 | 34 min 39 s |
| Revisión RDD | codex-R1 | 13:07:15 | 13:22:43 | 15 min 28 s |
| Aceptación | Kubuntu N11 | 12:42:09 | 13:36:30 | 54 min 21 s |
| Checks (fmt, clippy, suite de tests) | suite 6fc0126b | 13:25:55 | 13:39:01 | 13 min 06 s |
| Revisión RDD | codex-R2 | 13:39:46 | 13:42:57 | 3 min 11 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **44 min 30 s** |
| **Aceptación (total)** | | | | **3 h 04 min** |
| **Revisión RDD (total)** | | | | **18 min 39 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `511b9ffb` | docs(odd): note the conditions of the one-row cursor's Windows measurements | T1 | 1 h 10 min | Exploración y mapa 14 min 56 s, Código y tests 55 min 05 s |
| `174e1b4e` | perf(query): look a row up by its primary key without the general keyed path |  | 0 min 00 s |  |
| `17011af0` | docs(odd): add the last Kubuntu measurement to the one-row cursor's report | T1 | 19 min 37 s | Código y tests 19 min 37 s |
| `730a6900` | test(bench): time queries by a list of keys in the overhead example | T1, T2 | 13 min 36 s | Código y tests 13 min 36 s |
| `ed7874ca` | perf(query): read each stage of the cursor in its own function | T2 | 0 min 01 s | Código y tests 0 min 01 s |
| `503c5257` | perf(query): look the rows of a list of primary keys up without the general keyed path | T2 | 5 min 42 s | Código y tests 5 min 42 s |
| `36e3861b` | docs(odd): log the lookups by the primary key and their first measurements | T2 | 0 min 16 s | Código y tests 0 min 16 s |
| `ee8df98b` | test(query): look up keys of every kind, and name the rules the lookup repeats | T2 | 17 min 37 s | Aceptación 17 min 37 s |
| `29ed3d3e` | docs(odd): record the lists' measurement and drop the range's code | T2 | 14 min 35 s | Aceptación 14 min 35 s |
| `6e25051f` | docs(odd): log the lists' measurement on Windows | T2 | 25 min 06 s | Aceptación 25 min 06 s |
| `6fc0126b` | fix(query): keep the general path for keys that may pass the maximum and for a planning budget of zero | T4, Codex R1 R2 | 18 min 21 s | Revisión RDD 15 min 55 s, Correcciones de hallazgos 2 min 26 s |
| `9c69bfa3` | docs(review): add the Codex review of the lookups by the primary key | Codex R1 R2 | 0 min 17 s | Correcciones de hallazgos 0 min 17 s |
| `35a47f18` | docs(odd): log the checks of the Codex fixes | Codex R1 R2 | 13 min 17 s | Correcciones de hallazgos 13 min 17 s |
| `c2b1279b` | docs(review): record the checks of the Codex fixes | T4 | 0 min 37 s | Revisión RDD 0 min 37 s |
| `123420e0` | docs(review): add the Codex approval of the lookups by the primary key | T4 | 3 min 28 s | Revisión RDD 3 min 28 s |
| — | después del último commit |  | 0 min 00 s |  |
| **Total** | | | **3 h 22 min** | |

Buena parte de «Código y tests» fue esperar a que Kubuntu se liberara y descartar una medición de Windows hecha con el plan de
energía equivocado.

## Cambios (`1be012bf..123420e0`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 672 | 0 | 623 | 24 | 1 |
| `crates/krummi` | 357 | 79 | 302 | 41 | 3 |
| `docs` | 243 | 0 | — | — | 3 |
| `odd` | 127 | 0 | — | — | 3 |
| `crates/krummi-bench` | 64 | 1 | 53 | 8 | 1 |
| **Total** | **1.463** | **80** | **978** | **73** | **11** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin lockfiles ni archivos generados.

## Resumen

Una consulta por clave primaria hace ahora poco más que buscar la fila, y pedir muchas claves en una sola consulta por fin
conviene: antes costaba casi lo mismo por fila que hacerlas de a una. No cambia nada visible: ni la API, ni los resultados, ni
los errores. Las consultas que no encajan exactamente en estas dos formas siguen por el camino general.

## Decisiones tomadas sin preguntar

- **Solo claves de tamaño fijo** (enteros, fechas, horas, instantes, duraciones y ULID) con el parámetro del mismo tipo. Los
  textos y los demás tipos siguen por el camino general.
- **Listas solo con claves de una columna** y cuando el único otro camino es recorrer la tabla.
- **El intervalo se descartó por el perfil**, sin escribir el prototipo.

## Pendiente (no bloquea)

- **Resuelto después del cierre: las diez rondas en Kubuntu con el código final**
  (`work/runner/20261204T133700.104Z-9c69bfa3ffc9-run`), rama ÷ base en operaciones por segundo: W33 **1,133**, W34 1,027 y W35
  1,011, sin ninguna ronda más lenta que la peor de la base. Las cuatro cargas sin consultas que se apartaron más de un 3 % en la
  pasada única: W1 0,979, W4 0,969, W10 0,987 y W11 0,988. W4 queda un 3,1 % por debajo sin que su código haya cambiado.
- **W33 sigue por debajo del 0,80 de CU22**, como antes (K13).

**Riesgo:** none. No cambia la API ni un contrato, y las pruebas comparan el camino nuevo con el general.
