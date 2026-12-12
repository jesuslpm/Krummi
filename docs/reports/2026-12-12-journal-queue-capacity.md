# Memoria de la cola del diario: corregida y verificada en su rama

Informe de cierre de `journal-queue-capacity` (2026-12-12). Forma de ejecución: ODD, camino pequeño, sin documento
de ejecución. Es la corrección de un defecto, sin cambio de producto, así que no tiene PRD. El defecto lo encontró el
piloto E1 del contraste del harness, al revisar de nuevo `33a10d02`: los informes R5 y R6 de
`docs/methodology/harness-experiments/E1/` (rama `feat/harness-contrast-pilot`). Un subagente lo verificó contra el
código.

Rama `fix/journal-queue-capacity`, creada desde `main` (`47d9ca5a`), con tres commits: `6fee01fe`, `3ca9ce37` y
`74d95068`, más el de este informe. No se fusionó ni se subió nada.

## Resultado

- **Defecto.** Desde `33a10d02`, cada registro del diario se construye en un búfer con sitio para su carga sin
  comprimir, redondeado a la siguiente potencia de dos, y lo conserva mientras espera en la cola. La cola, en cambio,
  descontaba de su límite (8 MiB) solo la longitud del registro ya comprimido. Con confirmaciones muy comprimibles, la
  cola podía retener muchas veces su límite: R6 calculó unos 1,34 GiB con 78 registros.
- **Corrección (`6fee01fe`).** La cola cuenta la capacidad del búfer (`queue_charge`) al admitir un registro y al
  liberarlo cuando su grupo es durable. La posición y el tamaño en el archivo siguen dependiendo de la longitud, así
  que el formato en disco no cambia. Además, un registro pequeño ya no toma un búfer sobrante más grande que uno nuevo
  (`take_spare`): lo retendría y la cola lo contaría.
- **Corrección de la corrección (`3ca9ce37`).** RDD encontró que, con ese filtro, la política anterior del pool
  (descartar primero los búferes más pequeños) dejaba fuera los de los registros pequeños después de una confirmación
  grande, y cada confirmación pequeña volvía a reservar memoria. Ahora el pool descarta primero el búfer devuelto hace
  más tiempo. La admisión a la cola queda en una sola función, `Shared::has_room`, que un test comprueba en sus dos
  bordes.
- **Tests:** 3 tests nuevos en `journal::tests`, todos en verde:
  - `the_queue_counts_the_memory_its_records_keep`: dos registros de 4 KiB contaban 8.192 bytes y retenían
    2.097.152. Falló antes de la corrección con `left: 8192, right: 2097152`.
  - `a_small_record_leaves_a_much_larger_spare_buffer`: falló antes de la corrección con un registro pequeño en un
    búfer de 1.048.576 bytes.
  - `spare_buffers_drop_the_one_given_back_longest_ago`: falló con la política anterior, aplicada de forma temporal,
    con `left: [33554432], right: [16384]`.
- **Checks** sobre `3ca9ce37`:
  - `cargo fmt --all --check` y `cargo clippy --workspace --all-targets -- -D warnings`, limpios;
  - `cargo test --workspace --no-fail-fast`: 1.860 superados y 1 fallado, `ac_a20_ac_b11_tree_handles_and_references_at_compile_time` (`trees_compile`).
    Ese test también falla en `main`, como se comprobó con el cambio guardado en `git stash`: 7 casos de `trybuild`
    tienen un texto de diagnóstico distinto con `rustc 1.99.0`. No tiene relación con este cambio.
- **Checks** sobre `74d95068`, que solo cambia un test: fmt limpio, los 10 tests de `journal::tests` en verde y clippy
  del workspace con salida 0.
- **Revisiones:** dos revisiones RDD, aprobadas, y la revisión cruzada de Codex, aprobada en la primera ronda sin
  hallazgos: [informe](../reviews/journal-queue-capacity/2026-12-12-code.md) y
  [resoluciones](../reviews/journal-queue-capacity/2026-12-12-code-resolutions.md). Codex reprodujo el mismo fallo de
  `trees_compile` en la base.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Lineage |
|---|---|---|---|---|
| `47d9ca5a..6fee01fe` | resilience, reliability | aprobada | <a id="review-b5e6cdedb1b65ec6"></a>1. (R4-001) Sugerencia: los registros pequeños rechazan un búfer sobrante grande y vuelven a reservar memoria. Corregido en `3ca9ce37` (expulsión por antigüedad). 2. (R3-001) Aviso: el mismo problema, con un búfer grande que expulsa a los pequeños del pool. Corregido en `3ca9ce37`. 3. (R3-002) Aviso: contar la capacidad admite menos confirmaciones comprimidas y el límite no se reajustó. Aceptado: es el efecto buscado; queda pendiente medirlo. 4. (R3-003) Sugerencia: ningún test ejercita la condición de admisión. Corregido en `3ca9ce37` con `Shared::has_room` y sus dos bordes. | `review-b5e6cdedb1b65ec6` |
| `6fee01fe..3ca9ce37` | resilience, reliability | aprobada | <a id="review-58fab1a1f18bbf32"></a>1. (R3-001) Aviso: el test de expulsión seguiría pasando si el registro pequeño usara el búfer grande. Corregido en `74d95068`. 2. (R3-002) Aviso: cambiar el límite con el estado bloqueado podría causar un interbloqueo. Descartado: `set_queue_limit` es un `store` atómico (`journal.rs:661-663`) y no toma el mutex. | `review-58fab1a1f18bbf32` |
| `74d95068..db5874f2` | readability | aprobada | <a id="review-199f9c5cdcd6935a"></a>1. (R2-001) Aviso: «Riesgo: ninguno» choca con el rendimiento sin medir de *Pendiente*. Corregido: la línea de riesgo lo menciona. 2. (R2-002) Sugerencia: el bloque de tiempo repite el arranque y las esperas. Descartado: es la salida de `phase_times.py report`, que la skill `closing-report` exige pegar tal cual. 3. (R2-003) Sugerencia: las tablas cuentan la revisión de Codex como «Revisión RDD». Descartado por la misma razón; la nota bajo las tablas lo aclara. 4. (R2-004) Sugerencia: las resoluciones dan la telemetría del coordinador sin la salvedad del informe. Corregido con una nota en las resoluciones. 5. (R2-005) Sugerencia: el registro de fases usa IDs de lente que la tabla no mostraba. Corregido: cada hallazgo lleva su ID de lente. | `review-199f9c5cdcd6935a` |

Assessments sin revisión: `6fee01fe` y `3ca9ce37` dieron `medium` / `under_budget`. Los dos se revisaron igual, por ser
el último tramo, como pide `CLAUDE.md`. `74d95068`, que solo cambia un test, no pasó por RDD y quedó cubierto por la
revisión de Codex del rango completo.

## Hallazgos repetidos

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `untested-code-path` | 38 | 88 | RR2 |
| `weak-test-assertion` | 37 | 92 | RR1 |
| `doc-claim-unsupported` | 24 | 36 | RR4 |
| `avoidable-allocation-or-copy` | 8 | 11 | RR14 |
| `process-log-unclear` | 6 | 9 | RR4 |

Todos tienen regla. RR4 se repitió en el propio informe de cierre. Que RR1 y RR2 se repitan aunque se aplicaron al escribir los tests indica que esas reglas no
bastan para el caso de un test que no falla cuando cambia otra rama del mismo código. No se propone ninguna regla
nueva.

## Tiempo

- Estimación: entre 45 y 90 minutos. Arranque confirmado: 2026-12-12 06:57:47 +00:00. Fin de la verificación: 07:29:43.
- **Duración activa desde el arranque: 31 min 56 s**, por debajo de la estimación. Los checks y las revisiones
  ocuparon el 71 %. La exploración previa a la estimación (06:55 a 06:57) no está en el registro de fases.
- Esperas por el usuario: ninguna durante la ejecución.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Código y tests | 1 min 49 s | 6 % | 1 |
| Checks (fmt, clippy, suite de tests) | 11 min 38 s | 36 % | 1 |
| Revisión RDD | 11 min 18 s | 35 % | 2 |
| Correcciones de hallazgos | 7 min 11 s | 22 % | 1 |
| **Total activo** | **31 min 56 s** | **100 %** | **5** |

- Inicio: 2026-12-12 06:57:47 +00:00. Fin: 2026-12-12 07:29:43 +00:00.
- Arranque confirmado: 06:57:47. Activo desde el arranque: **31 min 56 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Revisión RDD | codex-R1 | 07:22:15 | 07:29:28 | 7 min 13 s |
| **Revisión RDD (total)** | | | | **7 min 13 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `6fee01fe` | fix(journal): count the memory queued records keep against the queue limit | queue charges capacity | 13 min 27 s | Código y tests 1 min 49 s, Checks (fmt, clippy, suite de tests) 11 min 38 s |
| `3ca9ce37` | fix(journal): drop the spare buffer given back longest ago | RDD assess, RDD R3-001 R3-003 R4-001 | 9 min 47 s | Revisión RDD 2 min 42 s, Correcciones de hallazgos 7 min 05 s |
| `74d95068` | test(journal): check a small record leaves the large spare buffer before eviction | RDD R3-001 R3-003 R4-001, RDD of the fixes | 0 min 52 s | Revisión RDD 0 min 46 s, Correcciones de hallazgos 0 min 06 s |
| — | después del último commit | RDD of the fixes | 7 min 50 s | Revisión RDD 7 min 50 s |
| **Total** | | | **31 min 56 s** | |

Las dos ejecuciones completas de la suite de tests (unos 6 minutos cada una) explican casi todo el tiempo de checks y
de correcciones. La revisión de Codex (7 min 13 s) aparece como «Revisión RDD» porque el registro de fases no tiene
una fase propia para ella.

## Cambios (`main..74d95068`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-pager` | 142 | 21 | 104 | 32 | 2 |
| `crates/krummi-tx` | 1 | 1 | 0 | 1 | 1 |
| **Total** | **143** | **22** | **104** | **33** | **3** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

## Resumen

El límite de la cola del diario vuelve a limitar la memoria que retiene de verdad, como antes de `33a10d02`, sin
perder la reutilización de búferes que introdujo ese commit. Se eligió contar la capacidad, que es la memoria real,
en lugar de copiar cada registro a un búfer de su tamaño, porque esa copia anularía la optimización. Para que contar
la capacidad no frenara la cola por accidente, un registro pequeño no toma un búfer mucho mayor. Para que eso no
provocara nuevas reservas de memoria, el pool descarta por antigüedad.

## Decisiones tomadas sin preguntar

- Contar la capacidad del búfer en lugar de reducirlo con una copia, por la razón del resumen.
- No reajustar `DEFAULT_QUEUE_LIMIT` (8 MiB) sin una medición que lo justifique.
- Rama nueva desde `main`, separada de la del piloto, como confirmó el usuario.

## Pendiente (no bloqueante)

- **Rendimiento sin medir.** La cola admite ahora menos confirmaciones comprimidas a la vez: hasta la mitad en el
  peor caso, por el redondeo a potencia de dos. No es un defecto (es la memoria que se retiene de verdad), pero puede
  cambiar el agrupamiento con muchas confirmaciones simultáneas. Convendría una medición de escrituras agrupadas antes
  de reajustar el límite.
- **Límite no absoluto.** Como antes, un registro mayor que el límite entra solo con la cola vacía, y los búferes del
  pool (hasta 32 MiB) y la codificación no cuentan en el límite. Codex lo señaló como limitación ya existente, no como
  hallazgo.
- **`trees_compile`** falla en `main` con `rustc 1.99.0`. Habría que regenerar sus 7 instantáneas en otro cambio.

**Riesgo:** ninguno de los puntos de alto riesgo, aunque queda sin medir el efecto en el agrupamiento de
confirmaciones (primer punto de *Pendiente*). Cambia cuándo una confirmación espera en la cola y qué búfer sobrante reutiliza, pero no el formato
en disco, el orden de publicación ni los bloqueos.
