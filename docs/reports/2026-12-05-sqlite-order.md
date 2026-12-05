# Krummi frente a SQLite, también con los caminos por índice

Informe de cierre de `sqlite-order` (2026-12-05). Herramienta de medición, sin cambio de producto ni PRD; ejecutado en
línea, sin documento de ejecución. El usuario pidió repetir la comparación con SQLite añadiendo los casos de
[queries-index-order](2026-12-04-queries-index-order.md) («agrega los casos de hoy»), y después repetirla con SQLite
bien configurado, solo en Kubuntu.

Rama `feat/queries-single-table`, commits `c333b3d3` a `f85e6f4d`, sin fusionar ni publicar.

## Resultado

- **`planner_crossover`** mide también SQLite. `cargar` crea `<carpeta>.sqlite` con las mismas filas: una tabla `WITHOUT
  ROWID`, los mismos índices, `ANALYZE` y modo WAL. `medir` añade cuatro columnas: recorrido, índice, elección de SQLite y
  tiempo de su propio plan. `una` acepta `sqlite-scan`, `sqlite-index` y `sqlite-plan`.
- **Recorrido forzado de SQLite:** `NOT INDEXED` no impide a SQLite usar un índice de una tabla `WITHOUT ROWID`
  (comprobado con `EXPLAIN QUERY PLAN`), así que el recorrido se fuerza con `+columna`.
- **`--sqlite-ajustado`**, en los dos ejemplos (`sqlite_compare` y `planner_crossover`): páginas de 8 KiB, el archivo
  mapeado (`mmap_size` de 2 GiB, el máximo de la compilación incluida) y una caché de páginas de hasta 4 GiB. Los valores
  están en un solo sitio, `krummi_bench::sqlite`. Sin la opción, SQLite queda con sus valores por defecto, como en la
  comparación original: páginas de 4 KiB, sin mapear y una caché de 2 MiB.
- **Comprobaciones:** `cargo clippy --workspace --all-targets -- -D warnings` limpio y `cargo test -p krummi-bench` sin
  fallos, en Windows. La prueba nueva, `the_database_is_beside_the_folder`, pasó también en Linux
  (`work/runner/20261205T092003.242Z-1149765b0c1d-run`). Codex pasó la suite completa en cada ronda.
- **Codex:** cuatro rondas ([informe](../reviews/sqlite-order/2026-12-05-code.md),
  [resoluciones](../reviews/sqlite-order/2026-12-05-code-resolutions.md)).
  - R1: una carpeta con separador final dejaba la base de SQLite dentro del almacén; corregido en `6599cfff`.
  - R2: aquel arreglo quitaba también la barra invertida en Linux, donde es parte de un nombre; corregido en `49e37a04`.
  - La tercera ronda aprueba sin hallazgos abiertos, y la cuarta, que revisa los arreglos posteriores a la última revisión
    RDD, también.

## Medición

Kubuntu, 1.000.000 de filas salvo donde se dice otra cosa; medianas de 3 pasadas.

| Medición | Carpeta |
|---|---|
| SQLite por defecto | `work/runner/20261205T063608.686Z-c333b3d3ecc8-run` |
| SQLite ajustado | `work/runner/20261205T082405.187Z-71260f8f7f45-run` |
| Windows, SQLite por defecto, una pasada incompleta | `work/sq-win` |

### La comparación original (`sqlite_compare --completa`)

Filas leídas por segundo, Krummi dividido por SQLite. La columna «Antes» es la del
[cierre de las consultas de una tabla](../../odd/done/queries/queries-single-table-report.md), anterior a las
optimizaciones.

| Consulta | Antes, SQLite por defecto | Ahora, SQLite por defecto | Ahora, SQLite ajustado |
|---|---|---|---|
| Búsquedas por clave (W33) | 1,61 | 2,80 | **1,09** |
| Intervalos de la clave primaria (W34) | 1,28 | 3,18 | **2,69** |
| Intervalos de un índice (W35) | 2,95 | 3,87 | **1,48** |
| Intervalo de `n` por `ts` descendente, límite 20 | 23,56 | 28,42 | **9,76** |

En Windows, con SQLite por defecto: 6,11, 4,48, 11,07 y 66,54.

### Caminos por un índice, en memoria, SQLite ajustado

Milisegundos de la consulta tal como la ejecuta cada motor, con la columna entre paréntesis.

| Texto | Índice | Filas | Krummi | SQLite |
|---|---|---|---|---|
| 75 bytes | En el orden de la tabla | 10 % | **6,6** (índice) | 19,1 (índice) |
| | Sin orden | 1 % | 4,8 (índice) | **4,6** (índice) |
| | Sin orden | 10 % | **25,1** (recorrido) | 57,3 (índice) |
| | Sin orden | 30 % | **32,5** (recorrido) | 173,9 (índice) |
| | Grupos repartidos | 5 % | 22,7 (recorrido) | **14,2** (índice) |
| 3.500 bytes, 300.000 filas | En el orden de la tabla | 10 % | **11,1** | 59,0 |
| | Sin orden | 10 % | **32,2** | 219,9 |
| 6.000 bytes, 200.000 filas | En el orden de la tabla | 10 % | **7,9** | 43,0 |
| | Sin orden | 10 % | **15,5** | 106,8 |

### Con los archivos fuera de memoria, SQLite ajustado

| Texto | Índice | Filas | Krummi | SQLite |
|---|---|---|---|---|
| 75 bytes | En el orden de la tabla | 10 % | **12,6** | 28,3 |
| | Sin orden | 1 % | 149,3 | **141,2** |
| | Sin orden | 10 % | **46,0** | 198,7 |
| 6.000 bytes | En el orden de la tabla | 10 % | **38,9** | 233,1 |
| | Sin orden | 10 % | **351,4** | 2.092,2 |

### Lectura

- **SQLite por defecto no es una comparación justa:** con su caché de 2 MiB pide al sistema casi cada página de una
  tabla grande, y en Windows esas llamadas cuestan más.
- **Con SQLite ajustado, las búsquedas por clave quedan empatadas.** Krummi sigue por delante en los intervalos, en los
  índices que siguen el orden de la tabla (unas 3 veces, por la última hoja) y con filas grandes (de 4 a 16 veces).
- **El planificador de SQLite elige siempre el índice**, también con el 30 % de las filas y un índice sin orden, cuando su
  propio recorrido tardaría 37 ms en vez de 174.
- **SQLite gana:**
  - con el índice de grupos repartidos al 5 %, donde Krummi recorre la tabla demasiado pronto (el pendiente de filas
    grandes y grupos de [queries-index-order](2026-12-04-queries-index-order.md));
  - en el recorrido completo con filas pequeñas, unos 20 ms frente a 22–24;
  - con los archivos fuera de memoria y un índice sin orden al 1 %, 141 ms frente a 149.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `6f7cd2b7..71260f8f` | reliability, readability | aprobada | R2-001 (WARNING), el ajuste se reconocía por un 8192 suelto: constante compartida y el modo se informa. R2-002, valores copiados en dos ejemplos: `krummi_bench::sqlite`. R2-003 y R3 de opciones, orden fijo: cualquier orden. R2-004, `path` con dos sentidos: `access`. R3, `una` creaba una base vacía: la abre sin crearla. R3, `cargar` comprobaba la base de SQLite después de cargar Krummi: antes. R3, línea nueva en la salida por defecto: se mantiene a propósito, nombra la configuración. Todo en `78909b77`. | `review-15a35cb16111aec0` |
| `71260f8f..a95f11eb` | reliability, readability | aprobada | R3 (WARNING): `sqlite_open` perdía los indicadores `SQLITE_OPEN_NO_MUTEX` y `SQLITE_OPEN_URI` de `Connection::open`; restaurados. La medición con SQLite ajustado se hizo en `71260f8f`, antes de ese cambio. R3 (WARNING): sin prueba de la ruta de la base; movida a `krummi_bench::sqlite` con una prueba para las dos plataformas. R2 (SUGGESTION): la condición de base nueva no constaba en `sqlite_load` y el nombre `sqlite` coincidía con el módulo; documentada y renombrada. Todo en `67072f01`. Las pruebas de las opciones de los ejemplos quedan sin hacer. | `review-51acbcd31a0b66c8` |
| `a95f11eb..7cf3a944` | reliability | aprobada | R3 (WARNING): el comentario prometía conservar la raíz de una unidad de Windows, que se queda en `C:`; el comentario lo dice ahora, en `f85e6f4d`, sin cambiar el comportamiento, que ya era así. | `review-a7a2fb84779efaf2` |

`f85e6f4d` solo cambia un comentario y no tuvo otra revisión.

## Tiempo

No se dio una estimación aparte: el usuario eligió añadir los casos («más o menos una hora») y después repetir con SQLite
ajustado. La fase de aceptación es la de las mediciones; la medición de Windows con SQLite por defecto se cortó por
petición del usuario, a la mitad de su primera pasada, porque iba a tardar unas 6 horas.

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 1 min 43 s | 1 % | 1 |
| Código y tests | 3 min 31 s | 2 % | 2 |
| Aceptación | 2 h 14 min | 78 % | 2 |
| Revisión RDD | 15 min 27 s | 9 % | 2 |
| Correcciones de hallazgos | 17 min 02 s | 10 % | 2 |
| Cierre (informe y merge) | 0 min 16 s | 0 % | 1 |
| **Total activo** | **2 h 52 min** | **100 %** | **10** |

- Inicio: 2026-12-05 06:31:50 +00:00. Fin: 2026-12-05 09:24:38 +00:00.
- Sin marca de arranque: todo el activo cuenta desde el inicio.
- Esperas por el usuario (fuera del activo): 0 min 40 s.
  - 08:22:23–08:23:03 (0 min 40 s): decidir la configuración de SQLite

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `c333b3d3` | test(bench): time SQLite's paths beside Krummi's in the planner example |  | 4 min 15 s | Exploración y mapa 1 min 43 s, Código y tests 2 min 32 s |
| `71260f8f` | test(bench): compare with a tuned SQLite too |  | 1 h 47 min | Código y tests 0 min 59 s, Aceptación 1 h 46 min |
| `78909b77` | fix(bench): resolve the advisories of the review of the SQLite comparison |  | 30 min 22 s | Aceptación 27 min 51 s, Revisión RDD 1 min 07 s, Correcciones de hallazgos 1 min 24 s |
| `6599cfff` | fix(bench): find the SQLite database next to a folder that ends in a separator |  | 16 min 07 s | Revisión RDD 14 min 20 s, Correcciones de hallazgos 1 min 47 s |
| `06a23275` | docs(review): add the Codex review of the SQLite comparison |  | 0 min 00 s |  |
| `49e37a04` | fix(bench): trim only the separators of the platform from the folder |  | 4 min 01 s | Correcciones de hallazgos 4 min 01 s |
| `1c8be737` | docs(review): record the second round of the review of the SQLite comparison |  | 0 min 00 s |  |
| `a95f11eb` | docs(review): add the Codex approval of the SQLite comparison |  | 3 min 27 s | Correcciones de hallazgos 3 min 27 s |
| `67072f01` | fix(bench): keep SQLite's connection flags and test where its database goes |  | 2 min 01 s | Correcciones de hallazgos 2 min 01 s |
| `1149765b` | docs(review): record the fixes after the last RDD review of the SQLite comparison |  | 0 min 00 s |  |
| `7cf3a944` | docs(review): add the last Codex approval of the SQLite comparison |  | 3 min 37 s | Correcciones de hallazgos 3 min 37 s |
| `f85e6f4d` | docs(bench): say which roots the SQLite database location foresees |  | 0 min 44 s | Correcciones de hallazgos 0 min 44 s |
| — | después del último commit |  | 0 min 17 s | Correcciones de hallazgos 0 min 01 s, Cierre (informe y merge) 0 min 16 s |
| **Total** | | | **2 h 52 min** | |

## Informe de cambios (`6f7cd2b7..f85e6f4d`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `docs` | 419 | 0 | — | — | 5 |
| `crates/krummi-bench` | 309 | 44 | 250 | 44 | 4 |
| **Total** | **728** | **44** | **250** | **44** | **9** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Pendiente (no bloquea)

- **El planificador con índices de grupos repartidos y filas grandes:** es donde SQLite ajustado gana a Krummi (ver
  [queries-index-order](2026-12-04-queries-index-order.md)).
- **Pedir al sistema las páginas antes de leerlas**, como hace Voron (`PrefetchVirtualMemory` o `madvise`), para las filas
  de un índice sin orden con los archivos fuera de memoria. Idea comentada con el usuario, sin medir.
- **Saber si las páginas están en memoria** (`mincore` en Linux; en Windows solo en parte), para que el planificador
  distinga esos dos casos. Idea comentada con el usuario, sin medir.
- **Windows con SQLite ajustado:** no se midió, por decisión del usuario.
- **Las opciones de los ejemplos** no tienen pruebas automáticas; se comprobaron a mano.

**Risk:** none.
