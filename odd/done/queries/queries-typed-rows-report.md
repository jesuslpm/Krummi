# Lectura tipada de las filas: entregada y verificada, en la rama sin fusionar

Informe de cierre de `queries-typed-rows` (2026-12-01). Enfoque de ejecución: ODD.
Fuente de producto: [queries-typed-rows.prd.md](../../../docs/prd/krummi/queries/queries-typed-rows.prd.md).
Documento de ejecución: [queries-typed-rows.md](queries-typed-rows.md).

El trabajo quedó en la rama `feat/queries-single-table`, en el worktree `C:\wt\krummi-queries-single-table`, sin
fusionar y sin subir nada. La base de la corrida es `755f4385`. El último commit de código es `28ee3254`.

## Resultado

- **Especificación.** Esto se entregó en cada especificación:

  | Especificación | Qué se entregó |
  |---|---|
  | S1 | Una fila ligada a una proyección lee una columna por posición, con `row.get::<T>(at)` o con `row.get::<Option<T>>(at)`. Las columnas preparadas siguen leyendo con `row.get(&columna)`. |
  | S2 | La lectura por posición puede fallar como uso incorrecto, con los datos aparte en `Error::ColumnRead` y en este orden: posición fuera de rango, otro tipo, nulo leído con `T`. |
  | S3 | Las filas de una consulta se leen por posición, cualquiera sea su clase: filas de tabla, entradas de índice, orden en memoria y volcado, y agregados. |
  | S4 | Columnas preparadas de una sentencia: `statement.column::<T>(at)` y `row.get(&columna)`. Comparan el mismo resultado (nombres, tipos, collation, orden, sin nulabilidad) o terminan en pánico. |
  | S5 | Un texto que no es UTF-8 entra en pánico si se lee como texto y se devuelve tal cual si se lee como bytes. Vale también en consultas y en las columnas incluidas de un índice. |
  | S6 | W33–W35 leen con columnas preparadas, obtenidas fuera del tiempo medido. Hay N11 en Windows y en Kubuntu. |
  | S7 | RDD en cada tramo, revisión cruzada de Codex y este informe. |

  La suite de `880227f2` dio 1.539 pruebas pasadas, 0 fallidas y 38 ignoradas. `fmt` y `clippy` salieron limpios;
  cada estado se comprobó con su propio código de salida.
- **Medición en Kubuntu (AC-LT8).** Ciclos de CPU contados dentro de cada lado, con la base y la rama alternadas en la
  misma sesión. Datos en `work/runner/20261130T205906.929Z-357305fa8903-run`, a `357305fa`:

  | Carga | Base (Mciclos) | Rama (Mciclos) |
  |---|---|---|
  | W34, consulta | 36.409 a 37.661 | 28.165 a 28.610 (−22 %) |
  | W34, lado directo (W27) | 13.602 a 14.801 | 13.622 a 13.678 |
  | W35, consulta | 198.492 a 209.519 | 187.841 a 215.376 (con ruido) |

  El N11 de cinco rondas dio W26 1,011, W27 1,023, W31 0,998 y W32 1,053. La pasada completa de W1–W32 a `cf42d9c2`
  no mostró pérdidas fuera de W26–W32 (L10).
- **Medición en Windows (AC-LT8).** Los datos están en L13, L15 y L16.
  - La ronda única de W1–W32 salió perturbada.
  - En la nueva medición, de cinco rondas, todas las cargas quedan entre 0,92 y 1,15, salvo W16.
  - W16 abre y cierra una copia de la base. Dio 0,914 en diez rondas. La base contra sí misma (A/A) dio 1,086, así que
    es ruido del sistema de archivos de Windows, de ±9 %, y no una regresión.
- **Revisiones y verificación.**
  - Un verificador independiente revisó la corrida, porque tenía riesgo de ítem 3. No encontró bloqueantes. Sus casos
    sin cubrir se convirtieron en pruebas en `095554a9`.
  - Hubo siete revisiones RDD, todas aprobadas.
  - Codex aprobó en la quinta ronda:
    [informe](../../../docs/reviews/queries-typed-rows/2026-11-30-code.md),
    [resoluciones](../../../docs/reviews/queries-typed-rows/2026-11-30-code-resolutions.md),
    [aprobación](../../../docs/reviews/queries-typed-rows/2026-12-01-code.md).
- **Hallazgos corregidos en el camino.**
  - **Regresión de W27 (N11 0,914).** La lectura preparada compartida dejó de alinearse en línea en el bucle de W27.
    Se corrigió con `#[inline(always)]` en `7bb13a04` y W27 volvió a 1,011.
  - **Codex R2.** Una columna incluida de un índice leída como `TextBytes` se decodificaba primero como UTF-8. Se
    corrigió en `3d10cc01`, con su prueba RED→GREEN.
  - **Codex R1.** `ProjectedRow::get` dejó de compilar formas de llamada que antes compilaban.
    - Las formas `&&columna`, `&Box`, `&Arc` y `&mut` se recuperaron en `357305fa`.
    - Hay dos que un `get` genérico no puede conservar: la llamada con el tipo escrito y reutilizar la misma `&mut` sin
      volver a prestarla. Quedaron como excepción a LT9 por decisión del usuario (`df8c73ee`, `1f180640`).
  - **Codex R3.** Clippy fallaba en la prueba de esas formas. Antes lo había registrado como pasado porque un pipe a
    `tail` ocultaba el código de salida. Se corrigió en `0afb302c`.

## Cobertura de los criterios de aceptación

| Criterio | Prueba o comprobación | Resultado |
|---|---|---|
| AC-LT1 | `typed_rows::ac_lt1_every_column_reads_by_position_as_its_dynamic_value`, `ac_lt1_key_columns_of_every_kind_read_by_position`; `table_projections` (`reads_as_by_position`) | PASS |
| AC-LT2 | `typed_rows::ac_lt2_every_kind_of_row_reads_by_position`, `ac_lt2_the_rows_of_a_spilled_sort_read_by_position` | PASS |
| AC-LT3 | `typed_rows::check` (memoria del texto y de los bytes), AC-PY10 en `table_projections` (fila copiada) | PASS |
| AC-LT4 | `table_projections::ac_lt4_a_typed_read_by_position_fails_with_misuse` (también los mensajes), `typed_rows::ac_lt4_a_typed_read_of_a_query_row_fails_with_misuse`, `ac_lt4_text_bytes_and_aggregates_read_as_another_type_fail` | PASS |
| AC-LT5 | `typed_rows::ac_lt5_a_prepared_column_of_a_statement_reads_its_rows`, `ac_lt5_a_prepared_column_compares_the_whole_result` | PASS |
| AC-LT6 | `projection_tests::ac_lt6_a_query_reads_a_text_that_is_not_utf8_as_its_bytes`, `index_tests::ac_lt6_a_covered_query_reads_an_included_text_that_is_not_utf8_as_its_bytes`, AC-PY9 | PASS |
| AC-LT7 | `typed_rows::ac_lt7_typed_reads_do_not_change_the_execution` | PASS |
| AC-LT8 | `the_query_loads_give_the_checksums_of_their_references` (misma suma de control); N11 en Kubuntu y en Windows (arriba) | PASS |

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `755f4385..26f35ab6` | risk, readability, reliability (ítem 3 escalado) | aprobada | **SUGGESTION R2-001** (`serves` mezcla `&&` y `\|\|`) y **SUGGESTION R2-002** (`match` sobre un bool): corregidos en `a6945fdc`. **SUGGESTION R3-display-unasserted:** mensajes comprobados en `f4a27d99`. **SUGGESTION R2-003** (ayudante repetido en dos crates de prueba): se mantiene, porque los crates de prueba no comparten módulo. **WARNING R3-ac-lt8-unmeasured:** cerrado con el N11 de Windows. **WARNING R3-get-signature-source-break:** pasó a ser el R1 de Codex. | `review-525cfc4fea6f6d26` |
| `26f35ab6..f4a27d99` | readability, reliability | aprobada | **SUGGESTION R2-001** (comentario de `serves`): corregido en `775ec6e4`. | `review-a2dbd7422047a7e7` |
| `fe2ff00d..3d10cc01` | risk, reliability (`high_risk`) | aprobada | **WARNING R3-001** (las claves de texto del índice se siguen decodificando): se mantiene, porque IX8 hace las claves copias decodificadas e IX12 deja a la implementación qué da una clave mal formada. **SUGGESTION R3-002** (`Row::read_as`): su texto no se conservó y no se actuó. | `review-822b0fffdd599ab1` |
| `9920e616..357305fa` | risk, readability, reliability (ítem 3 escalado) | aprobada | **SUGGESTION R2-dup-mut-impl:** se explica en `2c5e5d59` por qué existe la forma `&mut`. | `review-45d8a21cbfd6d3c5` |
| `276535c2..4030490c` | readability, reliability | aprobada | **SUGGESTION R2-lt9-stale-first-annotation:** marcada en `36a234a4`. **SUGGESTION R3-reborrow-coverage:** prueba nueva en `28ee3254`. | `review-44bdd65f6779d9e2` |
| `4030490c..880227f2` | readability, reliability | aprobada | **SUGGESTION R3-reborrow-shape** (leer dos veces con `&mut *col` y fijar con `compile_fail` la forma rota): queda pendiente (abajo). | `review-1f31cfba8775cfe9` |

Las otras evaluaciones dieron riesgo medio y `under_budget`: `26f35ab6..` antes de su revisión, `9920e616..` y
`276535c2..`. Esos tramos se revisaron igual, con las revisiones de la tabla.

## Tiempo

- Estimación: entre 5 y 8 horas. Arranque: 2026-11-30 12:23:54. Fin: 2026-12-01 05:58:26.
- **Activo desde el arranque: 7 h 49 min**, dentro de la estimación. A diferencia de corridas anteriores, que
  terminaron en la mitad del tiempo estimado, esta llegó al extremo alto. La causa son las mediciones: la regresión
  de W27, la nueva medición en Windows y W16, y la de Kubuntu después del arreglo de R1. Mientras corrían, la fase de
  primer plano quedó marcada como «Correcciones» o «Checks».
- Esperas por el usuario: 11 min, antes de arrancar; 1 h 25 min, por la primera pregunta de R1; 8 h 19 min, por la
  segunda, que se respondió a la mañana siguiente.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 2 min 31 s | 1 % | 1 |
| Código y tests | 22 min 35 s | 5 % | 5 |
| Checks (fmt, clippy, suite de tests) | 2 h 06 min | 27 % | 3 |
| Correcciones de hallazgos | 5 h 20 min | 68 % | 5 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **7 h 52 min** | **100 %** | **15** |

- Inicio: 2026-11-30 12:10:17 +00:00. Fin: 2026-12-01 05:58:26 +00:00.
- Arranque confirmado: 12:23:54. Activo desde el arranque: **7 h 49 min** (compárese con la estimación); antes del arranque: 2 min 31 s.
- Esperas por el usuario (fuera del activo): 9 h 56 min.
  - 12:12:48–12:23:54 (11 min 06 s): estimate
  - 19:28:01–20:53:26 (1 h 25 min): R1 product question
  - 21:19:13–05:38:43 (8 h 19 min): R1 mutable reference question

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Checks (fmt, clippy, suite de tests) | suite | 12:46:44 | 13:01:11 | 14 min 27 s |
| Aceptación | Linux A/B and N11 | 12:46:44 | 13:53:29 | 1 h 06 min |
| Aceptación | N11 Windows | 13:01:27 | 13:54:00 | 52 min 33 s |
| Aceptación | Linux A/B inline | 13:55:00 | 14:24:52 | 29 min 52 s |
| Aceptación | N11 Windows | 14:25:14 | 16:33:59 | 2 h 08 min |
| Aceptación | N11 Windows recheck | 16:36:39 | 18:02:32 | 1 h 25 min |
| Aceptación | N11 Windows W16 | 18:02:55 | 18:10:19 | 7 min 24 s |
| Aceptación | N11 Windows W16 A/A | 18:10:34 | 18:18:23 | 7 min 49 s |
| Revisión RDD | codex-R1 | 18:39:38 | 18:58:28 | 18 min 50 s |
| Revisión RDD | codex-R2 | 19:22:42 | 19:27:23 | 4 min 41 s |
| Revisión RDD | codex-R3 | 20:53:58 | 20:56:50 | 2 min 52 s |
| Revisión RDD | codex-R4 | 21:14:31 | 21:18:27 | 3 min 56 s |
| Aceptación | A/B cycles R1 fix | 20:59:04 | 21:30:25 | 31 min 21 s |
| Revisión RDD | codex-R5 | 05:39:21 | 05:42:25 | 3 min 04 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **14 min 27 s** |
| **Aceptación (total)** | | | | **6 h 50 min** |
| **Revisión RDD (total)** | | | | **33 min 23 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `76d764e9` | feat(table): read a projected row's columns by position with their type | T1 | 9 min 45 s | Exploración y mapa 2 min 31 s, Código y tests 7 min 14 s |
| `05ab5a0d` | feat(query): read a query row's columns by position with their type | T2 | 7 min 33 s | Código y tests 7 min 33 s |
| `e843a65c` | feat(query): prepare a column of a statement to read its rows | T2, T3 | 3 min 51 s | Código y tests 3 min 51 s |
| `257816d5` | test(table): read a text that is not UTF-8 by position and through a query | T3, T4 | 1 min 44 s | Código y tests 1 min 44 s |
| `cf42d9c2` | perf(bench): read the query loads' rows with prepared columns | T5 | 2 min 13 s | Código y tests 2 min 13 s |
| `7bb13a04` | perf(table): inline the shared prepared read of a projected row | T5 | 1 h 08 min | Checks (fmt, clippy, suite de tests) 1 h 07 min, Correcciones de hallazgos 0 min 52 s |
| `095554a9` | test(query): pin typed reads of keys, prepared columns and whole results |  | 0 min 00 s |  |
| `26f35ab6` | docs(odd): add the typed reads execution document | T5 | 30 min 32 s | Correcciones de hallazgos 30 min 32 s |
| `a6945fdc` | refactor(query): compare a prepared column's result in one expression | T5 | 2 h 10 min | Correcciones de hallazgos 2 h 10 min |
| `f4a27d99` | test(table): assert the messages of a typed read's misuse | T5 | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `775ec6e4` | docs(query): name both cases a prepared column's result comparison accepts | T5 | 1 min 49 s | Correcciones de hallazgos 1 min 49 s |
| `fe2ff00d` | docs(odd): record the Windows measurement and the last RDD review | T5 | 1 h 40 min | Correcciones de hallazgos 1 h 40 min |
| `3d10cc01` | fix(query): read an index entry's included text as its bytes without decoding it | T6, codex-R1 | 44 min 50 s | Checks (fmt, clippy, suite de tests) 44 min 32 s, Correcciones de hallazgos 0 min 18 s |
| `2aff0740` | docs(reviews): add the Codex code review of the typed reads | codex-R1 | 0 min 30 s | Correcciones de hallazgos 0 min 30 s |
| `ddc9cd5a` | docs(reviews): record the first Codex code review round of the typed reads | codex-R1 | 18 min 40 s | Correcciones de hallazgos 18 min 40 s |
| `1c0384f4` | docs(reviews): record the Codex follow-up of the typed reads code review | codex-R1 | 5 min 22 s | Correcciones de hallazgos 5 min 22 s |
| `df8c73ee` | docs(prd): annotate LT9 with the two prepared column calls of projections that stop compiling | codex-R1 | 0 min 28 s | Correcciones de hallazgos 0 min 28 s |
| `9920e616` | docs(reviews): record the user's decision on the typed reads R1 |  | 0 min 00 s |  |
| `357305fa` | fix(table): read a prepared column through any reference or pointer to it, as before | codex-R1 | 5 min 06 s | Correcciones de hallazgos 5 min 06 s |
| `31a121b0` | docs(reviews): add the third Codex round of the typed reads code review | codex-R1 | 0 min 23 s | Correcciones de hallazgos 0 min 23 s |
| `2c5e5d59` | docs(table): say why a prepared column is also taken by mutable reference | codex-R1 | 14 min 48 s | Correcciones de hallazgos 14 min 48 s |
| `276535c2` | docs(reviews): record the third Codex round and the fix of the remaining call forms | codex-R1 | 0 min 17 s | Correcciones de hallazgos 0 min 17 s |
| `0afb302c` | test(table): allow the intentional reference to a reference in the call-form check | codex-R1 | 4 min 40 s | Correcciones de hallazgos 4 min 40 s |
| `1f180640` | docs(prd): annotate LT9 with the reuse of a mutable reference to a prepared column | codex-R1, codex-R4 | 0 min 19 s | Correcciones de hallazgos 0 min 19 s |
| `04a44ed8` | docs(reviews): record the fourth Codex round of the typed reads code review | codex-R4 | 0 min 17 s | Correcciones de hallazgos 0 min 17 s |
| `4030490c` | docs(reviews): record the Codex approval of the typed reads code | codex-R4 | 3 min 28 s | Correcciones de hallazgos 3 min 28 s |
| `28ee3254` | test(table): read twice through one mutable reference to a prepared column by reborrowing it | codex-R4 | 0 min 57 s | Correcciones de hallazgos 0 min 57 s |
| `36a234a4` | docs(prd): mark the superseded part of LT9's first annotation |  | 0 min 00 s |  |
| `880227f2` | docs(odd): record the RDD review of the typed reads' last slice |  | 0 min 00 s |  |
| — | después del último commit | codex-R4, T6 | 14 min 48 s | Checks (fmt, clippy, suite de tests) 14 min 01 s, Correcciones de hallazgos 0 min 47 s |
| **Total** | | | **7 h 52 min** | |

El código y sus pruebas tomaron 22 minutos. Casi todo el resto fue esperar mediciones con la fase de primer plano
abierta:

| Tramo | Qué se esperaba |
|---|---|
| `7bb13a04` (1 h 08 min) | Kubuntu con la regresión de W27 |
| `a6945fdc` y `fe2ff00d` (3 h 50 min) | el N11 de Windows, su nueva medición, W16 y la prueba A/A |
| `3d10cc01` (45 min) | la suite y Codex R1 |

Los cambios de fase durante esas esperas no se marcaron por separado, así que la tabla no las distingue del trabajo.

## Informe de cambios (`755f4385..880227f2`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 966 | 2 | 883 | 48 | 4 |
| `docs` | 822 | 4 | — | — | 10 |
| `crates/krummi` | 768 | 42 | 593 | 117 | 11 |
| `odd` | 210 | 0 | — | — | 2 |
| `crates/krummi-bench` | 84 | 53 | 73 | 10 | 2 |
| `crates/krummi-pager` | 40 | 2 | 33 | 6 | 2 |
| **Total** | **2.890** | **103** | **1.582** | **181** | **31** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

No hubo previsión de líneas. La mayor parte del código añadido son las pruebas de `crates/krummi-query/tests/typed_rows.rs`.
En `docs` están los informes de Codex, sus resoluciones, las guías y las anotaciones del PRD.

## Resumen

Las filas de una consulta y las filas ligadas a una proyección se leen ahora como un `DataReader` de .NET, con el
tipo de la columna y sin pasar por el valor dinámico.

| Lectura | Qué da |
|---|---|
| `row.get::<i64>(at)?` | el valor; falla con un uso incorrecto si la columna es nula |
| `row.get::<Option<Text>>(at)?` | el valor, o `None` para un nulo |
| `row.get(&columna)` | con una columna preparada de la sentencia o de la proyección, el valor sin comprobaciones por fila |

Los errores de uso incorrecto llevan sus datos aparte, en `Error::ColumnRead`.

En la implementación, un único método `get` toma una posición o una columna preparada. En las consultas, cada clase
de fila se lee desde sus bytes guardados cuando la hay: filas de tabla y columnas incluidas de los índices. Las cargas
de consulta del benchmark leen con columnas preparadas, y W34 gasta un 22 % menos de ciclos.

## Decisiones tomadas sin preguntar

- Un único método `get` en las dos superficies para la posición y la columna preparada (L3; el PRD deja los nombres a
  la implementación).
- Volver a medir en Windows las cargas que salieron más de un 3 % lentas, y luego W16 con diez rondas y su A/A (L13,
  L15, L16).
- Mantener R2-003 de RDD (ayudante repetido en dos crates de prueba) y R3-001 (claves de texto decodificadas), por las
  razones de la tabla RDD.
- El arreglo de R1 recupera las formas de llamada con un trait sellado que sigue cadenas de `Deref`, en lugar de
  enumerar punteros.

Las dos excepciones a LT9 no son decisiones propias: las eligió el usuario («Excepción a LT9 (Recomendado)» y
«Ampliar la excepción (Recomendado)»).

## Pendiente (no bloqueante)

- **Dos formas de llamada que dejan de compilar** en `ProjectedRow::get`: `row.get::<T>(&columna)` y pasar dos veces
  la misma `&mut` sin volver a prestarla (`row.get(&*columna)`). Son la excepción anotada en LT9, y en el repositorio
  no hay llamadas así.
- **R3-reborrow-shape (RDD, sugerencia).** Proponía dos cosas, ninguna aplicada:
  - Una prueba de dos lecturas con `&mut *col`. La forma que documenta el PRD, `&*col`, sí tiene prueba.
  - Un `compile_fail` que fije la forma rota. Eso convertiría un límite en contrato.
- **Columnas preparadas de consulta (`&PreparedColumn<T>`).** No siguen cadenas de `Deref` como las de proyección. Son
  API nueva, sin compatibilidad que conservar.
- **R3-002 (RDD).** El ayudante de revisión no conservó su texto.

**Riesgo:** ítem 3. La firma pública de `ProjectedRow::get` cambió, con la excepción anotada en LT9 por decisión del
usuario. `Error` ganó la variante `ColumnRead`, pero es `#[non_exhaustive]`.

## Limpieza manual

- `C:\Users\JESUS~1.LOP\AppData\Local\Temp\claude\c44eb67d18d9fc5b\94f97d35-37f6-4ccc-910d-7dc794a43ce7\scratchpad\abw`
  (1,3 GB): compilaciones de la base y de la rama, y carpetas de trabajo del N11 de Windows.
- `work/ab-typed-windows*.md` y las carpetas `work/runner/*` de esta corrida: son la evidencia de AC-LT8. Se pueden
  borrar después de fusionar.
