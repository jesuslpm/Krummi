# La lectura de filas por un índice recuerda la última hoja de la tabla

Informe de cierre de `queries-near-leaf` (2026-12-04). Se ejecutó en línea (ODD, ruta pequeña), sin documento de
ejecución. No tiene PRD, porque no cambia ningún comportamiento del producto: las lecturas devuelven lo mismo. Viene de un
pendiente de [queries-planner-fetch](2026-12-04-queries-planner-fetch.md).

Rama `feat/queries-single-table`, commits `00c1df6a` y `b1f9b52a`, sin fusionar ni publicar.

## Resultado

- **Cambio:** para cada entrada de un índice que no cubre la consulta se bajaba por el árbol de la tabla desde la raíz.
  Ahora el recorrido guarda la hoja donde leyó la última fila y busca ahí la siguiente si está entre sus claves
  (`get_near` en `crates/krummi-tree/src/lib.rs`, que usa `Through` en `crates/krummi/src/table/ranges.rs`). Tras dos
  fallos seguidos o más, 1, 3, 7 y hasta 63 búsquedas bajan por el árbol antes de volver a mirar la hoja.
- **Pruebas nuevas:**
  - `a_lookup_near_the_last_one_gives_what_any_other_does`: devuelve lo mismo que la búsqueda normal con claves en orden,
    al revés, al azar, en tramos y ausentes, con valores dentro y fuera de la hoja.
  - `a_scan_of_rows_in_the_order_of_the_table_reads_each_of_its_leaves_once`: cuenta las páginas leídas, en los dos
    sentidos, en lectura y en escritura. Con la búsqueda anterior falla: 10.009 páginas para 5.000 filas, con un máximo
    admitido de 500.
- **Comprobaciones** (Windows, sobre `b1f9b52a`): `cargo fmt --all --check` y `cargo clippy --workspace --all-targets --
  -D warnings` limpios; `cargo test --workspace`, 1.566 pasaron, 0 fallaron y 38 ignoradas.
- **Codex:** aprobado sin hallazgos en la [primera revisión](../reviews/queries-near-leaf/2026-12-04-code.md) y en la
  [verificación](../reviews/queries-near-leaf/2026-12-04-code-02.md) del segundo commit
  ([resoluciones](../reviews/queries-near-leaf/2026-12-04-code-resolutions.md)).

## Medición

Ejemplo `planner_crossover`, 1.000.000 de filas en memoria, nanosegundos por fila leída a través del índice cuando se lee
el 5 % de la tabla. Medianas de 4 pasadas por versión, alternadas.

| Índice | Texto | Windows antes | Windows después | Kubuntu antes | Kubuntu después |
|---|---|---|---|---|---|
| En el orden de la tabla | 75 bytes | 463 | 138 | 196 | 67 |
| En el orden de la tabla | 1.500 bytes | 691 | 399 | 306 | 214 |
| En otro orden | 75 bytes | 1.081 | 1.074 | 537 | 537 |
| En otro orden | 1.500 bytes | 1.407 | 1.398 | 659 | 664 |

- **Windows:** plan de energía del banco y núcleos de rendimiento. Es la variante de `00c1df6a`; `b1f9b52a` no se volvió
  a medir allí. Sin la espera tras los fallos, el índice en otro orden perdía entre un 4 y un 9 % desde el 1 % de las
  filas, con textos de 75 bytes.
- **Kubuntu:** `1b8ce149` contra `b1f9b52a`, en `work/runner/20261204T165611.765Z-b1f9b52a1f65-run`.
- **Con los archivos fuera de memoria** (Kubuntu, `00c1df6a`, 3 pasadas, texto de 75 bytes, en
  `work/runner/20261204T164827.101Z-00c1df6a5924-run`): con el 25 % de las filas, el índice en el orden de la tabla pasa
  de 58 a 31 ms; el otro no cambia (308 y 306 ms).
- **Recorrido de la tabla entera:** en esa misma ejecución, con textos de 1.500 bytes, tardó un 8 % más (de unos 60 a unos
  66 ms). No se repitió en la siguiente, que midió la base dos veces (62,1 y 60,7 ms), `00c1df6a` (62,2) y `b1f9b52a`
  (61,7). Se buscó la causa en la hoja guardada, que el recorrido de la tabla llevaba sin usar, y por eso se hizo
  `b1f9b52a`; la medición no lo confirma, y el commit se conserva porque deja ese recorrido como estaba.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `99e542ef..00c1df6a` | reliability, resilience, readability | aprobada | ninguno | `review-4e93ddd2cbd7b9ab` |
| `00c1df6a..b1f9b52a` | reliability | aprobada | ninguno | `review-3d4b6f877e9753c7` |

## Tiempo

- Estimación: de 45 minutos a 1 hora y cuarto. Activo desde el arranque: 1 h 11 min, dentro de lo previsto.
- La fase de revisión incluye las de Codex y la primera medición en Kubuntu; la de correcciones, la segunda medición.
- El experimento previo a la confirmación es la fase de exploración.

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 17 min 55 s | 20 % | 1 |
| Código y tests | 1 min 29 s | 2 % | 1 |
| Checks (fmt, clippy, suite de tests) | 29 min 46 s | 33 % | 2 |
| Revisión RDD | 29 min 41 s | 33 % | 2 |
| Correcciones de hallazgos | 10 min 49 s | 12 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **1 h 29 min** | **100 %** | **8** |

- Inicio: 2026-12-04 15:46:56 +00:00. Fin: 2026-12-04 17:23:44 +00:00.
- Arranque confirmado: 16:11:59. Activo desde el arranque: **1 h 11 min** (compárese con la estimación); antes del arranque: 17 min 55 s.
- Esperas por el usuario (fuera del activo): 7 min 08 s.
  - 16:04:51–16:11:59 (7 min 08 s): confirmar la implementación

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `00c1df6a` | perf(table): read the next row of an index scan from the last leaf |  | 34 min 52 s | Exploración y mapa 17 min 55 s, Código y tests 1 min 29 s, Checks (fmt, clippy, suite de tests) 15 min 28 s |
| `b1f9b52a` | refactor(table): keep the last leaf only in the scans through an index |  | 27 min 12 s | Revisión RDD 24 min 53 s, Correcciones de hallazgos 2 min 19 s |
| `e2cc31b5` | docs(review): add the Codex review of the last leaf of the index scans |  | 23 min 22 s | Checks (fmt, clippy, suite de tests) 14 min 18 s, Revisión RDD 0 min 34 s, Correcciones de hallazgos 8 min 30 s |
| — | después del último commit |  | 4 min 14 s | Revisión RDD 4 min 14 s |
| **Total** | | | **1 h 29 min** | |

## Informe de cambios (`1b8ce149..b1f9b52a`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 80 | 21 | 71 | 8 | 4 |
| `crates/krummi-tree` | 99 | 0 | 83 | 13 | 2 |
| `docs` | 2 | 0 | — | — | 1 |
| **Total** | **181** | **21** | **154** | **21** | **7** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Pendiente (no bloquea)

- **El planificador no aprovecha toda la mejora.** Con el índice en el orden de la tabla, el índice gana en todo lo medido,
  hasta el 25 % de las filas, pero `FETCH` lo abandona cerca del 7 %. Con el 10 % elegiría el recorrido, que en Windows
  tarda 3,7 veces más (52 ms contra 14). Distinguir los dos tipos de índice necesita una decisión del usuario y
  probablemente un PRD.
- **Las listas de claves** (`id in ?`) se buscan ordenadas, y podrían usar la misma búsqueda. No se ha medido.

**Risk:** none.
