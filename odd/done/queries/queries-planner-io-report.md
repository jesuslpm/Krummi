# Planificador y recorridos por índice conscientes del disco: pistas al sistema, orden del índice y tamaño de fila

Informe de cierre de `queries-planner-io` (2026-12-05). Enfoque de ejecución: ODD.
Origen: sin PRD propio (el modelo de costes queda a la implementación en el PRD de consultas de una tabla); una anotación
a CF3 de [queries-row-cursor.prd.md](../../../docs/prd/krummi/queries/queries-row-cursor.prd.md) por decisión del usuario.
Documento de ejecución: [queries-planner-io.md](queries-planner-io.md).

En la rama `feat/queries-single-table`, último commit de código `6df83509`. Sin fusionar y sin publicar.

## Resultado

- **Especificación:** S1 (pasos de índice que avanzan en un sentido, `Order::Forward`), S2 (residencia con `mincore` en
  Linux; en Windows el planificador sigue suponiendo memoria), S3 (filas por hoja en el análisis y en los costes), S4
  (los recorridos por índice lentos piden al sistema las hojas de sus próximas filas: `MADV_WILLNEED`,
  `PrefetchVirtualMemory`) y S5 (medición en las dos máquinas). Suite completa a `6df83509`: 1.575 pasan, 0 fallan, 38
  ignorados; fmt y clippy limpios.
- **Aceptación**, índice forzado, medianas en ms, base `8df1e0a6` → final:

  | Caso | Kubuntu, disco | Windows, disco | Kubuntu, caché | Windows, caché |
  |---|---|---|---|---|
  | Desordenado, 75 B, 1 ‰ | 82,6 → 18,9 | 104 → 34 | 3,5 → 3,0 | 6,3 → 6,2 |
  | Desordenado, 75 B, 1 % | 150,5 → 82,1 | 302 → 199 | 14,0 → 14,1 | 47,6 → 47,9 |
  | Grupos, 75 B, 1 % | 98,3 → 36,9 | 136 → 54 | 7,2 → 6,7 | 14,3 → 14,2 |
  | Desordenado, 3.500 B, 1 % | 726,4 → 124,6 | 475 → 145 | 17,3 → 17,7 | 21,0 → 21,9 |
  | Desordenado, 3.500 B, 10 % | 2.115 → 424 (5 µs) | 3.005 → 850 | 112,5 → 112,1 | 180,7 → 182,1 |

  Kubuntu con umbral de 15 µs, diez rondas (`work/runner/20261205T145318.808Z-2cc8285e9b01-run`,
  `20261205T145617.406Z-2cc8285e9b01-run`; la fila de 10 % en disco, de `20261205T142000.248Z-f5f3042b66c4-run`, con
  5 µs). Windows a `8b74fc9e`/`f5f3042b` (`work/windows-cold/win_*.txt`, `v4_*.txt`), sin administrador: «disco» es
  una copia nueva hecha sin caché (`robocopy /J`), «caché» esa copia leída antes por otro proceso. En la caché, cada
  consulta corre en un proceso nuevo, que mapea las páginas por primera vez.
- **Revisiones y verificación:** verificador independiente (sonnet, high; riesgo 5, `libc`): sin defectos. Dos revisiones
  RDD aprobadas. Codex: primera ronda con dos bloqueantes y un mayor; segunda ronda aprobada
  ([2026-12-05-code.md](../../../docs/reviews/queries-planner-io/2026-12-05-code.md),
  [2026-12-05-code-02.md](../../../docs/reviews/queries-planner-io/2026-12-05-code-02.md),
  [resoluciones](../../../docs/reviews/queries-planner-io/2026-12-05-code-resolutions.md)).
- **Hallazgos corregidos por el camino:**
  - `mincore` sobre tramos de hasta 128 MiB costaba 0,7 ms por llamada: se consulta página a página y solo en la mirada
    del planificador (`b8ee8961`).
  - Pedir hojas sueltas impedía que el sistema leyera alrededor de ellas: ventanas de 64 KiB para filas que avanzan en un
    sentido (`b8ee8961`), y nada cuando las filas comparten hoja (`e22a2558`).
  - La medición de Windows con RAMMap encontró el almacén en la caché del sistema: pedir páginas ya en la caché costaba
    más de lo que ahorraba, y su tiempo, contado en el lote, mantenía el recorrido pidiendo (grupos 10 %: 96 → 752 ms).
    Se descuenta la llamada al sistema del lote y Windows pide desde 20 µs por fila (`8b74fc9e`, `f5f3042b`).
  - Codex R1: un recorrido de escritura miraba entradas por delante antes de saber que no podía pedir, y una página
    dañada así leída fallaba la transacción: ya no mira nada (`2cc8285e`, test que falló con 402 contra 468 páginas).
  - Codex R3: en Linux, filas de 3.500 B en caché perdían un 20 %: Linux pide desde 15 µs por fila (`0ed0aebc`).
  - Codex R2: mirar 64 entradas por delante choca con CF3; el usuario eligió «Excepción para pistas (Recomendado)» y se
    anotó CF3 (`6df83509`).

## RDD reviews

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `8df1e0a6..0046087b` | riesgo, resiliencia, legibilidad, fiabilidad | aprobada | R4 WARNING la escritura miraba por delante antes de saber si podía pedir: corregido en `2cc8285e` (Codex R1). R2 WARNING `LOOK_BELOW` no acota `disk_fetch` con más de unas 58 filas por hoja, y R3 WARNING la compuerta que evita la mirada puede subestimar el disco: pendientes. R2 SUGGESTION prueba «en un sentido» escrita dos veces; citas «S4»/`mincore` desactualizadas en `Cargo.toml`; 55 filas por hoja sin nombre: pendientes. R3 WARNING planes que dependen de la caché en Linux; rama de disco sin test determinista: pendientes | `review-5e7c3ea9bd2f95a1` |
| `7d87da89..f8a7623e` | riesgo, fiabilidad, legibilidad | aprobada | R2 SUGGESTION `will_need(&[])` como prueba de capacidad; R2 SUGGESTION encabezados repetidos en las resoluciones; R3 WARNING ningún test fija la anotación de CF3 en lecturas; R3 SUGGESTION ningún test determinista del umbral de 15 µs: pendientes | `review-d71ea660e26aa69e` |

Evaluaciones sin revisión: los commits de `2cc8285e` a `6df83509` se evaluaron `medium`, `under_budget`, y entraron en la
segunda revisión.

## Tiempo

- Estimación: de 3 a 5 h. Inicio real: 2026-12-05 10:31. Fin: 2026-12-05 18:26.
- **Duración activa desde el arranque: 2 h 25 min**, por debajo de la estimación. Los checks (39 %) y las correcciones
  (18 %) se llevaron más de la mitad; la medición de Windows en disco, por la que se pidió al usuario, resultó no
  medir el disco y obligó a rehacerla sin administrador.
- Esperas por el usuario: 11:43–14:03 (medición de Windows como administrador) y 14:59–18:09 (pregunta de producto R2).

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 10 min 50 s | 7 % | 1 |
| Código y tests | 14 min 59 s | 10 % | 1 |
| Checks (fmt, clippy, suite de tests) | 57 min 03 s | 39 % | 3 |
| Aceptación | 18 min 28 s | 13 % | 2 |
| Revisión RDD | 18 min 19 s | 13 % | 2 |
| Correcciones de hallazgos | 25 min 31 s | 18 % | 3 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **2 h 25 min** | **100 %** | **13** |

- Inicio: 2026-12-05 10:31:17 +00:00. Fin: 2026-12-05 18:26:40 +00:00.
- Arranque confirmado: 10:31:17. Activo desde el arranque: **2 h 25 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario (fuera del activo): 5 h 30 min.
  - 11:43:52–14:03:37 (2 h 19 min): medición de Windows en disco, ejecutada por el usuario como administrador
  - 14:59:06–18:09:34 (3 h 10 min): pregunta de producto R2 (Codex)

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | T4 linux cold+cached | 14:14:21 | 14:16:19 | 1 min 58 s |
| Aceptación | T4 linux f5f3042b | 14:19:57 | 14:21:51 | 1 min 54 s |
| Revisión RDD | codex-R1 | 14:38:19 | 14:51:10 | 12 min 51 s |
| Aceptación | R3 linux thresholds | 14:53:01 | 14:53:03 | 0 min 02 s |
| Aceptación | R3 linux thresholds 2 | 14:53:16 | 14:55:41 | 2 min 25 s |
| Revisión RDD | codex-R2 | 18:21:39 | 18:25:28 | 3 min 49 s |
| **Aceptación (total)** | | | | **6 min 19 s** |
| **Revisión RDD (total)** | | | | **16 min 40 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `df8476f5` | perf(table): ask the system ahead for the rows of a slow index scan |  | 10 min 50 s | Exploración y mapa 10 min 50 s |
| `0d56ebf2` | perf(query): tell indexes whose rows go one way and the size of the rows | T1 | 11 min 21 s | Aceptación 11 min 21 s |
| `220fa81a` | perf(table): ask ahead only for pages that are not in memory | T1 | 2 min 43 s | Código y tests 2 min 43 s |
| `b8ee8961` | perf(table): ask ahead for windows of pages of rows that go one way | T1 | 11 min 54 s | Código y tests 11 min 54 s |
| `fb0cd66e` | perf(query): cost the rows of an index on the disk where Linux tells | T1 | 0 min 17 s | Código y tests 0 min 17 s |
| `513c7f7d` | perf(query): cost rows off their leaf on the disk and keep windows for rows apart | T1, T3 | 7 min 03 s | Código y tests 0 min 05 s, Aceptación 6 min 58 s |
| `3003c752` | test(table): keep the page count of an ordered scan from asking ahead | T3 | 3 min 47 s | Checks (fmt, clippy, suite de tests) 3 min 38 s, Aceptación 0 min 09 s |
| `e22a2558` | perf(table): stop asking ahead for rows that share their leaves |  | 2 min 07 s | Checks (fmt, clippy, suite de tests) 2 min 07 s |
| `a801bbd1` | perf(query): cost the rows off their leaf of an index of groups on the disk as measured |  | 19 min 49 s | Checks (fmt, clippy, suite de tests) 19 min 49 s |
| `8b74fc9e` | perf(table): leave the time spent asking ahead out of the batch timing | T4 | 13 min 04 s | Checks (fmt, clippy, suite de tests) 2 min 44 s, Correcciones de hallazgos 10 min 20 s |
| `f5f3042b` | perf(table): leave out only the system call of the asks from the batch timing | T4 | 5 min 14 s | Correcciones de hallazgos 5 min 14 s |
| `7e73ef78` | docs(pager): state the alignment of the pages asked ahead as it is | T4, T5 | 16 min 15 s | Checks (fmt, clippy, suite de tests) 13 min 14 s, Correcciones de hallazgos 3 min 01 s |
| `0046087b` | docs: add the queries-planner-io execution document | T5 | 0 min 39 s | Checks (fmt, clippy, suite de tests) 0 min 05 s, Revisión RDD 0 min 34 s |
| `7d87da89` | docs: log the checks, the verifier and the RDD review of queries-planner-io | T5 | 2 min 14 s | Revisión RDD 2 min 14 s |
| `2cc8285e` | fix(table): look ahead only from a source that can ask | T5 | 14 min 37 s | Revisión RDD 14 min 37 s |
| `0ed0aebc` | perf(table): ask ahead on Linux only from 15 µs a row | T5, codex-R1 | 5 min 49 s | Revisión RDD 0 min 04 s, Correcciones de hallazgos 5 min 45 s |
| `6df83509` | docs(prd): let index scans read entries ahead only to ask for pages | codex-R1, codex-R2 | 1 min 00 s | Correcciones de hallazgos 1 min 00 s |
| `64090bb9` | docs: record the checks before the Codex follow-up of queries-planner-io | codex-R2, codex-R1 | 11 min 26 s | Checks (fmt, clippy, suite de tests) 11 min 15 s, Correcciones de hallazgos 0 min 11 s |
| `f8a7623e` | docs: record the approved Codex follow-up of queries-planner-io | codex-R1 | 4 min 04 s | Checks (fmt, clippy, suite de tests) 4 min 04 s |
| — | después del último commit | codex-R1, T5 | 0 min 57 s | Checks (fmt, clippy, suite de tests) 0 min 07 s, Revisión RDD 0 min 50 s |
| **Total** | | | **2 h 25 min** | |

Los checks fueron la fase más larga: tres suites completas y las comprobaciones de cada variante. Las correcciones
vinieron de la medición de Windows y de la revisión de Codex. La aceptación en Kubuntu corrió en segundo plano.

## Change report (`8df1e0a6..f8a7623e`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi` | 545 | 48 | 413 | 115 | 5 |
| `docs` | 337 | 0 | — | — | 5 |
| `crates/krummi-pager` | 213 | 0 | 156 | 47 | 5 |
| `odd` | 140 | 0 | — | — | 2 |
| `crates/krummi-tree` | 79 | 2 | 60 | 11 | 2 |
| `crates/krummi-query` | 18 | 13 | 11 | 7 | 1 |
| `crates/krummi-tx` | 12 | 0 | 6 | 4 | 1 |
| **Total** | **1.344** | **63** | **646** | **184** | **21** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Aparte (lockfiles, generados o binarios): `Cargo.lock` (+1 −0)

## Summary

Los recorridos por un índice que no cubre la consulta, cuando sus filas llegan como desde un disco, piden al sistema
por adelantado las hojas de la tabla de sus próximas filas, en Linux y en Windows, y dejan de pedir cuando las filas
llegan rápido, comparten hoja o el recorrido es de escritura. El planificador distingue los índices cuyas filas avanzan
en un sentido de los que saltan, tiene en cuenta cuántas filas caben en una hoja, y en Linux usa costes de disco cuando
la mayoría de las hojas que mira no están en memoria. Con los datos en disco, las consultas por índice van de 1,4 a 6
veces más rápido en las dos máquinas, salvo los casos que el planificador resuelve leyendo la tabla; con los datos en
memoria no cambian.

## Defaults chosen without asking

- Los umbrales de tiempo por fila desde los que un recorrido pide páginas: 15 µs en Linux y 20 µs en Windows, elegidos
  por medición.
- Medir Windows en disco sin administrador con copias hechas sin caché, después de comprobar que la corrida con RAMMap
  había encontrado el almacén en la caché del sistema.
- Descartar la prueba de cambio de extremo que propuso el verificador: no fallaba ni quitando lo que debía fijar.

## Pending (non-blocking)

- **Windows sin residencia:** el planificador supone las páginas en memoria. Con el índice de grupos al 10 % de filas de
  75 B lee la tabla cuando el índice sería más rápido (caché 131 contra 95 ms). Límite conocido de S2: Windows no ofrece
  una consulta barata y documentada.
- **Desordenado al 10 % en disco, filas de 75 B:** el índice empeora (Windows 472 → 651 ms), pero el plan lee la tabla
  (270 ms), así que no se elige.
- **Grupos al 10 %, 75 B, en caché en Kubuntu:** un 4-5 % más lento que la base también sin pedir nada (31,7 contra
  32,9 ms); no son las pistas.
- **Planificación con los datos en disco:** el plan del desordenado al 1 ‰ en Kubuntu tarda 48,9 ms contra 18,5 del índice
  forzado; el coste de planificar en frío ya existía y no se midió aparte.
- **Avisos de RDD abiertos:** `LOOK_BELOW` no acota `disk_fetch` con hojas de más de unas 58 filas; la rama de disco del
  planificador y la anotación de CF3 en lecturas no tienen test determinista; `will_need(&[])` como prueba de
  capacidad; constantes repetidas (prueba «en un sentido», 55 filas por hoja); citas desactualizadas en `Cargo.toml`.
  Ninguno cambia resultados: son costes o legibilidad.

**Risk:** item 5 (nueva dependencia `libc` en Linux, ya presente en el lock a través de memmap2; verificador
independiente sin defectos).

## Manual cleanup

- `work/windows-cold/` (2,3 GB): almacenes `s75` y `s3500`, binarios de base y variantes, y los resultados de Windows
  (`cold.tsv`, `win_*.txt`, `v4_*.txt`) que este informe cita.
