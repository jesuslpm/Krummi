# El planificador cobra a la fila de cada entrada de índice lo que cuesta leerla

Informe de cierre de `queries-planner-fetch` (2026-12-04). Se ejecutó en línea (ODD, ruta pequeña), sin documento de
ejecución. No tiene PRD propio, porque el [PRD de consultas](../prd/krummi/queries/queries-single-table.prd.md) deja el
modelo de costes a la implementación. Lo pidió el usuario a la vista de la medición del cruce entre caminos.

Rama `feat/queries-single-table`, commits `99e542ef` y `d51adfb9`, sin fusionar ni publicar.

## Resultado

- **Cambio:** leer la fila de cada entrada de un índice que no cubre la consulta tiene su propio coste, `FETCH` = 13,5;
  antes costaba como una clave buscada, 4. El planificador deja ese índice cerca del 7 % de las filas, en lugar del
  22 %. Las búsquedas por clave, los rangos de la clave primaria y los índices que cubren la consulta cuestan lo mismo.
- **Límite:** las filas que pide un límite cuestan ahora lo mismo que las del índice. Sin ese ajuste, un filtro selectivo
  con un límite mayor que sus filas habría pasado antes a recorrer toda la tabla. Con él, conserva el índice en más casos
  que antes (con 20.000 filas, un filtro del 5 % con otra condición y límite 1.000 pasa de la tabla al índice).
- **Prueba nueva:** `an_index_that_does_not_cover_the_query_is_read_up_to_seven_per_cent_of_the_rows`
  (`crates/krummi-query/tests/planner.rs`). Falló antes del cambio en el 10 % y pasa después. Ninguna prueba existente
  cambió sus expectativas.
- **Comprobaciones** (Windows):
  - Sobre `99e542ef`: `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings` limpios;
    `cargo test --workspace`, 1.564 pasaron, 0 fallaron y 38 ignoradas.
  - Sobre `d51adfb9`, que solo toca el ejemplo de medición: clippy limpio y el ejemplo ejecutado con 20.000 filas. Codex
    repitió sobre él la suite completa, que pasó.
- **Codex:** aprobado en la primera ronda, sin hallazgos ([informe](../reviews/queries-planner-fetch/2026-12-04-code.md)).
  Hilo `01a241af-84ff-7651-a1ad-6ef0a4bc217e`; coordinador y revisor `gpt-6.1-sol` / `high`, según la telemetría.

## Medición

Windows, plan de energía del banco, núcleos de rendimiento, 1.000.000 de filas en memoria, ejemplo `planner_crossover`
con las constantes nuevas. Es una pasada por tamaño, con la mediana de 5 lecturas. El cruce es el porcentaje de filas en
el que el índice deja de compensar.

| Texto de la fila | Cruce, índice en otro orden que la tabla | Cruce, índice en el orden de la tabla |
|---|---|---|
| 10 bytes | 5,1 % | 11,3 % |
| 75 bytes (la del banco) | 4,6 % | 11,8 % |
| 400 bytes | 5,4 % | 13,9 % |
| 1.500 bytes | 7,3 % | 15,1 % |

- El tamaño de la fila mueve poco el cruce; el orden del índice lo multiplica por dos o más.
- En los porcentajes medidos, la mayor pérdida por elegir el camino más lento es de 1,42 veces con las filas del banco
  (7 %, índice en otro orden) y de 1,75 con las de 400 bytes (7 %, índice en el orden de la tabla). Con las constantes
  anteriores era de 3,3 veces en Windows y 3,85 en Kubuntu, al 20 %.
- Con los archivos fuera de memoria solo se midieron las filas del banco, en Kubuntu y antes del cambio: el índice en otro
  orden pierde ya con el 0,1 % de las filas, y el que sigue el orden de la tabla, desde el 17 %.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `0df871c6..99e542ef` | reliability, readability | aprobada | R2-001 (SUGGESTION): el ejemplo medía las claves sueltas por la posición 1 de los caminos, sin comprobar cuál era. Corregido en `d51adfb9`: la busca por su nombre. | `review-81924cb6a29cf2f8` |

`d51adfb9` corrige esa sugerencia y no tuvo otra revisión RDD; sí la de Codex.

## Tiempo

No se dio una estimación: el cambio se aplicó directamente tras la aprobación del usuario. La fase de revisión incluye la
de Codex.

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Código y tests | 6 min 24 s | 18 % | 1 |
| Checks (fmt, clippy, suite de tests) | 14 min 16 s | 40 % | 1 |
| Revisión RDD | 15 min 21 s | 43 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **36 min 01 s** | **100 %** | **4** |

- Inicio: 2026-12-04 15:09:08 +00:00. Fin: 2026-12-04 15:45:09 +00:00.
- Arranque confirmado: 15:09:08. Activo desde el arranque: **36 min 01 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `99e542ef` | perf(query): charge the row of an index entry what it costs |  | 20 min 40 s | Código y tests 6 min 24 s, Checks (fmt, clippy, suite de tests) 14 min 16 s |
| `d51adfb9` | refactor(bench): find the path of the key lookups by its name |  | 2 min 39 s | Revisión RDD 2 min 39 s |
| — | después del último commit |  | 12 min 42 s | Revisión RDD 12 min 42 s |
| **Total** | | | **36 min 01 s** | |

## Informe de cambios (`531a66ee..d51adfb9`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 69 | 0 | 63 | 5 | 1 |
| `crates/krummi-bench` | 31 | 14 | 25 | 5 | 1 |
| `crates/krummi` | 10 | 3 | 3 | 7 | 1 |
| `docs` | 2 | 0 | — | — | 1 |
| **Total** | **112** | **17** | **91** | **17** | **4** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Valores elegidos sin preguntar

- El ajuste del coste de las filas de un límite, descrito arriba.
- La opción `--texto` del ejemplo de medición, para responder a la pregunta del usuario sobre el tamaño de la fila.

## Pendiente (no bloquea)

- El planificador no distingue si el índice sigue el orden de la tabla, ni sabe el tamaño de las filas o si las páginas
  están en memoria. La constante es un término medio entre los dos primeros casos.
- El experimento de recordar la última hoja de la tabla al leer por un índice, que el usuario ya pidió. Si abarata los
  índices que siguen el orden de la tabla, habrá que revisar esta constante.

**Risk:** none.
