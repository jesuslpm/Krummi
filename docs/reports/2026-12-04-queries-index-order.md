# El planificador distingue los índices que siguen el orden de la tabla

Informe de cierre de `queries-index-order` (2026-12-04). Se ejecutó en línea (ODD, ruta pequeña), sin documento de
ejecución. No tiene PRD propio, porque el [PRD de consultas](../prd/krummi/queries/queries-single-table.prd.md) deja el
modelo de costes a la implementación. Viene del pendiente de [queries-near-leaf](2026-12-04-queries-near-leaf.md), y el
usuario acordó el diseño y el rango durante la sesión.

Rama `feat/queries-single-table`, commits `ab84be11` a `9a2c6520`. Al escribir este informe, sin fusionar ni publicar; el
usuario pidió fusionar en la base al cerrar.

## Resultado

- **Cambio:** cuando elegir entre un índice que no cubre la consulta y recorrer la tabla depende de si el índice sigue el
  orden de la tabla, el planificador lo comprueba. Frente al recorrido, eso pasa con entre el 4 % y un tercio de las filas,
  aproximadamente.
- **La comprobación:**
  - Mira hasta 16 pasos entre entradas en cada extremo del intervalo y dónde están sus filas en el árbol de la tabla, sin
    leerlas.
  - Dos filas están juntas si caen en la misma hoja, o en dos vecinas con 2 filas de por medio como mucho. Con filas
    grandes solo caben dos por hoja.
  - El índice cuenta como ordenado si lo están los dos extremos.
  - Un extremo se descarta en cuanto los pasos lejanos superan a los cercanos en 4.
- **Cuándo no comprueba:** si el mejor coste hasta ese momento es menor de 16.000, en unidades de una fila leída en
  secuencia (una tabla pequeña o un límite de pocas filas), o si el resultado no cambiaría la elección. En esos casos sigue
  el coste anterior, que deja el índice cerca del 7 %.
- **Por qué no basta el orden de las entradas:** las de un mismo valor siempre van en el orden de la clave primaria, aunque
  sus filas estén lejos unas de otras.
- **Comprobaciones** (Windows, sobre `9a2c6520`): `cargo fmt --all --check` y `cargo clippy --workspace --all-targets --
  -D warnings` limpios; `cargo test --workspace`, 1.570 pasaron, 0 fallaron y 38 ignoradas.
- **Codex:** aprobado sin hallazgos ([informe](../reviews/queries-index-order/2026-12-04-code.md),
  [resoluciones](../reviews/queries-index-order/2026-12-04-code-resolutions.md)).

## Pruebas nuevas

| Qué comprueba | Prueba |
|---|---|
| Índices en orden, al revés con pares cambiados, sin orden y con grupos repartidos, al 2, 10, 20, 28 y 45 %, en lectura y en escritura; desorden en un solo extremo; listas de valores | `an_index_in_the_order_of_the_table_is_read_up_to_a_third_of_the_rows` |
| Lo mismo con dos filas por hoja | `an_index_in_the_order_of_a_table_of_large_rows_is_read_up_to_a_third_of_them` |
| La comprobación distingue el orden desde los dos extremos y lee menos de 20 páginas en un índice sin orden | `a_look_at_an_index_tells_its_order_and_ends_soon_without_one` |
| Qué posiciones del árbol están juntas | `places_are_near_in_one_leaf_or_across_few_entries_of_two` |

La prueba del 7 % de `queries-planner-fetch` pasó a cubrir las tablas pequeñas
(`an_index_of_a_small_table_is_read_up_to_seven_per_cent_of_the_rows`), porque con 20.000 filas ahora se comprueba el orden.

## Medición

Ejemplo `planner_crossover`. «Consulta» es la ejecución normal, con la comprobación incluida. Kubuntu, `9a2c6520`, en
`work/runner/20261204T193215.189Z-9a2c6520326a-run`; milisegundos para el 10 % de las filas. En memoria, medianas de 3
pasadas; con los archivos fuera de memoria, de 5.

| Filas | Índice | Dónde | Recorrido | Índice | Consulta |
|---|---|---|---|---|---|
| 1.000.000, texto de 75 bytes | En el orden de la tabla | Memoria | 24,1 | 7,1 | **6,5** |
| | Sin orden | Memoria | 24,6 | 53,3 | **24,8** |
| | Grupos repartidos | Memoria | 24,2 | 30,1 | **24,3** |
| | En el orden de la tabla | Disco | 38,3 | 11,7 | **12,1** |
| | Sin orden | Disco | 40,0 | 205,9 | **45,0** |
| | Grupos repartidos | Disco | 39,5 | 109,8 | **40,2** |
| 300.000, texto de 3.500 bytes | En el orden de la tabla | Memoria | 23,7 | 11,1 | **11,0** |
| | Sin orden | Memoria | 31,8 | 20,4 | **31,7** |
| | En el orden de la tabla | Disco | 262,5 | 31,2 | **32,8** |
| | Sin orden | Disco | 265,0 | 1.298,7 | **272,2** |

- **El límite superior, un tercio:** el índice en orden gana hasta el 45-65 % de las filas en memoria y hasta el 42 % en
  disco (texto de 75 bytes), pero desde el 40 % gana poco
  (`work/runner/20261204T183121.938Z-ab84be1119a1-run` y `work/order-win/`).
- **El coste de comprobar:** en memoria no se aprecia. En disco y con un índice sin orden son unos 5 ms sobre 40. La
  primera versión, con 32 pasos sin corte, costaba unos 22
  (`work/runner/20261204T185643.518Z-34455c49bffe-run`).
- **Windows:** se midió la primera versión, `34455c49`, solo en memoria, y elige lo mismo: con texto de 75 bytes y el 10 %
  de las filas, la consulta tarda 13,6 ms con el índice en orden (recorrido, 54,0) y 57,6 sin orden (índice, 107,4). La
  versión final no se volvió a medir allí.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `b1f9b52a..c61ca4ed` | reliability, resilience, readability | aprobada | R4-001 (WARNING): la comprobación solo miraba el principio del intervalo; corregido, mira los dos extremos. R2-001 (SUGGESTION): el número de filas se recuperaba invirtiendo la fórmula del coste; corregido, se devuelve con él. R3-001 (SUGGESTION): faltaban pruebas con listas; añadidas. | `review-7e5fe94a0175768e` |
| `c61ca4ed..9a2c6520` | reliability, resilience, readability | aprobada | ninguno | `review-5deb139166e865d7` |

## Tiempo

- Estimación: de 1 hora a 1 hora y 45 minutos. Activo desde el arranque: 1 h 06 min, dentro de lo previsto.
- La fase de comprobaciones incluye las mediciones, que se hicieron en paralelo en las dos máquinas o junto a la suite. La
  de revisión incluye la de Codex.

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 11 min 35 s | 15 % | 1 |
| Código y tests | 5 min 58 s | 8 % | 1 |
| Checks (fmt, clippy, suite de tests) | 42 min 27 s | 54 % | 2 |
| Revisión RDD | 12 min 39 s | 16 % | 2 |
| Correcciones de hallazgos | 5 min 37 s | 7 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **1 h 18 min** | **100 %** | **8** |

- Inicio: 2026-12-04 18:30:06 +00:00. Fin: 2026-12-04 19:57:23 +00:00.
- Arranque confirmado: 18:50:42. Activo desde el arranque: **1 h 06 min** (compárese con la estimación); antes del arranque: 11 min 35 s.
- Esperas por el usuario (fuera del activo): 9 min 01 s.
  - 18:41:41–18:50:42 (9 min 01 s): acordar el rango dudoso y confirmar el arranque

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `ab84be11` | test(bench): time the paths of the planner up to 70 % of the rows |  | 1 min 12 s | Exploración y mapa 1 min 12 s |
| `34455c49` | perf(query): tell the indexes that follow the order of the table |  | 16 min 20 s | Exploración y mapa 10 min 23 s, Código y tests 5 min 57 s |
| `00d9fa1b` | perf(query): end early the look at an index in no order |  | 13 min 21 s | Código y tests 0 min 01 s, Checks (fmt, clippy, suite de tests) 13 min 20 s |
| `c61ca4ed` | docs(design): describe how the planner tells the order of an index |  | 15 min 11 s | Checks (fmt, clippy, suite de tests) 15 min 11 s |
| `9a2c6520` | perf(query): look at both ends of an index to tell its order |  | 7 min 01 s | Checks (fmt, clippy, suite de tests) 0 min 01 s, Revisión RDD 1 min 23 s, Correcciones de hallazgos 5 min 37 s |
| — | después del último commit |  | 25 min 11 s | Checks (fmt, clippy, suite de tests) 13 min 55 s, Revisión RDD 11 min 16 s |
| **Total** | | | **1 h 18 min** | |

## Informe de cambios (`e1624a70..9a2c6520`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 289 | 67 | 241 | 37 | 5 |
| `crates/krummi-query` | 150 | 4 | 132 | 14 | 1 |
| `crates/krummi-tree` | 81 | 0 | 68 | 9 | 2 |
| `crates/krummi-bench` | 47 | 27 | 31 | 15 | 1 |
| `docs` | 2 | 0 | — | — | 1 |
| **Total** | **569** | **98** | **472** | **75** | **10** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Valores elegidos sin preguntar

- 16 pasos por extremo, el corte con 4 lejanos de más, 2 filas de por medio entre hojas vecinas y el coste mínimo de
  16.000.

## Pendiente (no bloquea)

- **Filas grandes en memoria:** los costes corresponden a filas de unos 100 bytes. Con textos de 3.500 bytes, un índice sin
  orden o con grupos repartidos todavía gana en memoria hasta el 14-27 % de las filas, y el planificador lo deja cerca del
  4 %: al 5 %, la consulta tarda 2,8 y 3,5 veces más que por el índice. En disco, ese índice sin orden es 4 veces más lento
  que el recorrido, así que subir el límite empeoraría ese caso.
- **Desorden en medio del intervalo:** la comprobación no lo ve.
- **Listas de claves** (`id in ?`): podrían usar la búsqueda que recuerda la última hoja. No se ha medido.

**Risk:** none.
