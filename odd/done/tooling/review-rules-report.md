# Bucle hallazgos repetidos → reglas: terminado y verificado, sin fusionar

Informe de cierre de `review-rules` (2026-12-09). Enfoque de ejecución: ODD.
Fuente de producto: ninguna (tooling y metodología, sin PRD). Documento de ejecución:
[review-rules.md](review-rules.md).

Rama `feat/review-rules`, hecha en la máquina Linux y revisada en Windows antes de fusionar; sin fusionar en `main`.
Último commit antes de este informe: `2a91a71`. Después del cierre: la fusión de `origin/main` con el catálogo de
`queries-text-json` (L14) y las correcciones de la revisión en Windows (L15–L17).

## Resultado

- **Especificación:** S1–S4 entregadas.
  - **Catálogo** ([review-findings.tsv](../../../docs/methodology/review-findings.tsv)): los hallazgos históricos de
    Codex y RDD, uno por fila con su patrón canónico; 1281 hallazgos más los 15 de esta ejecución; tras el cierre, los 132 de `queries-text-json` (L14), los 13 de las
    revisiones RDD y los 2 de la tercera revisión de Codex posteriores (L14–L17) y una fila de `tables-schema` que
    juntaba dos hallazgos, ahora separados (L17); los 14 del parámetro `-Paths` (L20) y los 5 de sus revisiones RDD posteriores (L21–L22): 1463.
  - **Reglas** ([review-rules.md](../../../docs/methodology/review-rules.md)): RR1–RR19 cubren los 80 patrones
    repetidos en 3 o más features, cada una con su evidencia, y se enlazan desde `CLAUDE.md`, `AGENTS.md` y la
    guía de metodología.
  - **Paso fijo:** el paso 4 de la skill `closing-report` cataloga los hallazgos de cada ejecución y avisa de los
    que se repiten.
  - **Script:** [review_patterns.py](../../../scripts/docs/review_patterns.py) valida el catálogo y lista los
    patrones repetidos con su regla. Tiene 25 tests; la suite de `scripts/docs` (50 tests) y la de
    `closing-report/scripts` (62 tests) pasan en Windows (la de `scripts/docs`, con 42 tests, en Linux antes del
    cierre).
- **Aceptación:** al cierre, sobre el catálogo real, `review_patterns.py check` daba «Catálogo válido: 1296 hallazgos.» y
  `report` listaba los patrones repetidos sin ninguno marcado `—`. Todas las referencias del catálogo apuntan a
  ficheros existentes (L8). Tras L22, en Windows: «Catálogo válido: 1463 hallazgos.», ningún patrón sin regla y la
  salida en UTF-8 también por una tubería.
- **Revisiones y verificación:** veintiuna revisiones RDD aprobadas (más una detenida por presupuesto) y tres cadenas
  de revisión cruzada con Codex. La primera, sobre el rango hasta el cierre (`dcdf62c`), abrió R1–R3 y las
  verificó resueltas en su segunda ronda
  ([informe](../../../docs/reviews/review-rules/2026-12-09-code.md),
  [seguimiento](../../../docs/reviews/review-rules/2026-12-09-code-02.md),
  [resoluciones](../../../docs/reviews/review-rules/2026-12-09-code-resolutions.md)). La segunda, sobre lo
  posterior al cierre (`e06c5d76..436928a2`), abrió dos hallazgos menores, corregidos y verificados resueltos en su tercera ronda (L17–L19)
  ([informe](../../../docs/reviews/review-rules/2026-12-09-code-03.md),
  [seguimiento](../../../docs/reviews/review-rules/2026-12-09-code-04.md),
  [segundo seguimiento](../../../docs/reviews/review-rules/2026-12-09-code-05.md),
  [resoluciones](../../../docs/reviews/review-rules/2026-12-09-code-03-resolutions.md)). La tercera, sobre el
  parámetro `-Paths` (`9ef2ea78..783216aa`, L20), abrió tres hallazgos menores: dos corregidos y uno, el idioma de
  los mensajes del wrapper, corregido tras tu decisión de pasarlos todos a español (L22)
  ([informe](../../../docs/reviews/review-rules/2026-12-09-code-06.md),
  [seguimiento](../../../docs/reviews/review-rules/2026-12-09-code-07.md),
  [segundo seguimiento](../../../docs/reviews/review-rules/2026-12-09-code-08.md),
  [resoluciones](../../../docs/reviews/review-rules/2026-12-09-code-06-resolutions.md)). Los seguimientos verificaron
  los tres y la cadena quedó aprobada, sin regresiones.
- **Revisión de Codex por áreas** (L20, a petición tuya): `Invoke-CodexReview.ps1` acepta `-Paths` para limitar una
  revisión de código a algunas rutas del rango, y la skill `codex-review` (1.1) dice cuándo partir: solo si el
  rango entero no pasa, por áreas del código final y nunca por commits. Desde L22 todos los mensajes del
  wrapper están en español. Sus tests de Pester: 24, en Windows.
- **Hallazgos corregidos por el camino:**
  - Al escribir las reglas apareció un fallo del script: una línea `- Patterns:` partida en dos perdía la
    continuación. Se corrigió con test primero.
  - `misc-*` y los hallazgos descartados dejaron de contar como repetidos.
  - Codex R1: RR16 imponía desempates que el PRD de consultas deja sin especificar.
  - Codex R2: una misma ejecución aparecía con dos nombres de feature.
  - Codex R3: un hallazgo pendiente se contaba dos veces.
  - El resto, en la tabla RDD.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `f69a9ee..2dda820`, el rango entero | readability, reliability | detenida: `lens_context_budget_exceeded`, sin autoridad creada | ninguno; se revisó por partes | `review-92fbecfcb3d8395f` |
| `bc35e25..551c3e1` (reglas, enlaces, documento) | readability | aprobada | WARNING columna de commits que remitía a L8: corregido; SUGGESTION evidencia sin instantánea del catálogo: corregido | `review-eb4253749ded3c05` |
| `f69a9ee..99050fc` (script, tests, paso de la skill), checkout desacoplado | readability, reliability | aprobada | WARNING mensaje vacío con `--feature`: corregido con test; WARNING el paso 4 apunta a ficheros aún inexistentes: descartado, los añaden commits posteriores de la rama; SUGGESTION encabezado no `RR` que no cerraba la regla, regla repetida, umbral sin validar: corregidos con test; docstring y nombre de un helper: corregidos | `review-9213d857976fe63c` |
| `551c3e1..f984a8d` (correcciones) | readability, reliability | aprobada | SUGGESTION rama no entera de `--threshold` sin test: test añadido | `review-ec420ce078c5f9a0` |
| `f984a8d..656cf4d` (correcciones de Codex) | readability, reliability | aprobada | SUGGESTION el log decía «verified»: corregido; SUGGESTION nada rechaza un alias de feature en el catálogo: aceptado, ver *Pendiente* | `review-8f0edeff46e0accf` |
| `e06c5d7..2ce3885` (catálogo de `queries-text-json`, L14) | readability | aprobada | SUGGESTION la fila de compatibilidad del formato 17 llevaba `breaking-api-change`: reetiquetada `persisted-format-incompatible` | `review-5a41a08d1d00c939` |
| `2ce3885..771f3a5` (correcciones de la revisión en Windows, L15) | readability, reliability | aprobada | WARNING el log no recogía la reescritura de RR8 y RR12 ni el arreglo de codificación: corregido (L15); SUGGESTION el test de UTF-8 solo fallaba sin el arreglo en Windows: corregido en `8a46426` | `review-037429abe0952e6a` |
| `771f3a5..2050d0e` (test de cp1252 y registros de L15) | readability, reliability | aprobada | SUGGESTION el rango sin Codex terminaba en `HEAD`, que se mueve: ahora nombra el último commit revisado; SUGGESTION el test de UTF-8 ya no pasaba por el punto de entrada real: ahora ejecuta el script con `PYTHONIOENCODING=cp1252` (L16) | `review-8b3f958d778e0a75` |
| `2050d0e..b1b7378` (test por tubería cp1252) | reliability | aprobada | SUGGESTION el subproceso no tenía `timeout`; SUGGESTION `strip()` ocultaba salida de más: corregidos en `16e14b6` | `review-aabe0a7afc5f32d2` |
| `b1b7378..16e14b6` (`timeout` y comparación exacta) | reliability | aprobada | ninguno | `review-e4119e40dceff52f` |
| `16e14b6..035140c` (puntos 5 y 6 de la revisión en Windows, L17) | readability, reliability | aprobada | WARNING el total del informe seguía en 1435; WARNING el log no recogía los puntos 5 y 6: corregidos en los registros de L17; WARNING la fila de `margin` decía `misc-correctness` con área `concurrency`, y nada lo comprobaba: corregido en `34a4e8f`, `check` exige `misc-<area>`; SUGGESTION sin test de unas reglas con BOM: test añadido | `review-b0b8658ed91c1b0d` |
| `035140c..34a4e8f` (residual de su área) | readability, reliability | aprobada | SUGGESTION el test del BOM en las reglas no explicaba su recorte: comentario en `436928a`; SUGGESTION ese test cubre algo que el commit no cambia: es el R3-002 anterior, explicado en L17 | `review-7db44149487297bd` |
| `436928a..45e7529` (R1 de Codex y registros de L17) | readability, reliability | aprobada | SUGGESTION el test nuevo del BOM comparaba `err.strip()`: los cinco tests de error nuevos comparan la salida exacta en `73c3682` | `review-ef3f82a5649c361e` |
| `45e7529..73c3682` (salida de error exacta) | reliability | aprobada | ninguno | `review-93b66731eeb346b0` |
| `9ef2ea7..c7d1317` (`-Paths`, L20) | readability, reliability | aprobada | WARNING la skill no decía cómo se acota el seguimiento de un área; SUGGESTION el precedente de L61–L64 sin ruta; WARNING un `-Paths` de solo comas no validaba nada; SUGGESTION sin test de varias rutas: corregidos en `b7b312e` | `review-ae84679027976590` |
| `c7d1317..b7b312e` (lista vacía y alcance de los seguimientos) | readability, reliability | aprobada | SUGGESTION (dos lentes, el mismo punto) el test de lista vacía usaba un rango vacío: corregido en `97419d5`; SUGGESTION nada impedía `-Paths` en un seguimiento: descartado, PowerShell ya lo rechaza al enlazar parámetros, fijado con un test | `review-50cfbe5e5a6e8bdd` |
| `b7b312e..97419d5` (tests) | reliability | aprobada | WARNING el test del rechazo dependía del texto en inglés del binder; SUGGESTION preparación sin uso: corregidos en `0bb9db5` | `review-0dc535bcb55d813e` |
| `97419d5..0bb9db5` (test independiente del idioma) | reliability | aprobada | WARNING el test ya no aislaba el enlace de parámetros: preparación válida repuesta en `783216a`, comprobado con una mutación | `review-976d23825f08d598` |
| `0bb9db5..783216a` (preparación repuesta) | reliability | aprobada | SUGGESTION `FAKE_CODEX_MODE` sin restaurar; SUGGESTION carpeta de la preparación quizá inexistente: descartados, `Invoke-Review` lo fija en cada llamada y `New-TestRepo` crea la carpeta | `review-346d1f2e8800a81b` |
| `783216a..c108488` (correcciones de R1 y R2 de Codex y sus registros) | readability, reliability | aprobada | SUGGESTION (dos lentes, el mismo punto) una coma seguida más adelante de `)` no partía la lista, como en `docs,x)y`: corregido en `37e1ae1` | `review-7b07c00a86bbff80` |
| `c108488..1591738` (comas ante `)`, mensajes en español, registros de L21) | readability, reliability | aprobada | WARNING (dos lentes) los registros seguían dando R3 por pendiente: corregido en los registros de L22; WARNING traducir también los mensajes antiguos podía romper a quien leyera el texto inglés: descartado, nadie lo lee y ahora se fijan los de `approved` y `findings`; SUGGESTION (dos lentes) el caso del paréntesis solo comprobaba el mensaje: corregido en `1f4916b`; SUGGESTION el test fuerza UTF-8: descartado, el wrapper fija esa salida | `review-df3d7e305c3bbba9` |
| `1591738..9325d84` (aserciones de `1f4916b` y registros de L22–L23) | readability, reliability | aprobada | ninguno | `review-cfb190ef0e489cdd` |

El commit `bc35e25` (el catálogo, 262 KB de datos) no lo revisó RDD porque no cabe solo en el presupuesto; lo
cubren `check`, la comprobación de referencias y Codex. Los commits `dcdf62c` y `2a91a71` solo registran
revisiones.

## Hallazgos repetidos

`review_patterns.py report --feature review-rules`, tras catalogar los 15 hallazgos de esta ejecución:

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `untested-code-path` | 34 | 71 | RR2 |
| `misleading-name-or-wording` | 23 | 51 | RR6 |
| `undocumented-rationale` | 23 | 36 | RR5 |
| `doc-claim-unsupported` | 22 | 33 | RR4 |
| `unenforced-invariant` | 10 | 18 | RR12 |
| `input-validation-gap` | 7 | 9 | RR9 |
| `doc-reference-error` | 7 | 8 | RR4 |
| `contradicts-inherited-contract` | 6 | 9 | RR18 |
| `path-or-pattern-edge-case` | 5 | 14 | RR9 |
| `cli-message-wrong` | 5 | 8 | RR17 |
| `identity-collision-or-conflation` | 5 | 5 | RR12 |

Todos tienen regla, así que no se propone ninguna nueva. Las reglas se escribieron a mitad de la ejecución, así que
estos hallazgos no dicen todavía si las reglas funcionan: eso lo medirán las próximas ejecuciones.

## Tiempo

- Estimación: 1 h 30 min – 2 h 30 min. Arranque real: 2026-12-09 09:34:52 +0000. Fin: 10:21:28 +0000.
- **Duración activa desde el arranque: 46 min 32 s**, por debajo del mínimo estimado. La extracción y la
  normalización (18 min 51 s) corrieron en segundo plano mientras se escribían el script y la skill, y el
  catálogo salió en una sola pasada.
- Esperas por el usuario: ninguna. La exploración previa al arranque (rsc-harness, ASDD, recuento de fuentes) no
  se marcó y no está medida (L2).

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Plan (documento de ejecución) | 2 min 29 s | 5 % | 2 |
| Código y tests | 21 min 05 s | 45 % | 3 |
| Checks (fmt, clippy, suite de tests) | 0 min 21 s | 1 % | 1 |
| Revisión RDD | 9 min 55 s | 21 % | 3 |
| Correcciones de hallazgos | 12 min 23 s | 27 % | 3 |
| Cierre (informe y merge) | 0 min 19 s | 1 % | 1 |
| **Total activo** | **46 min 32 s** | **100 %** | **13** |

- Inicio: 2026-12-09 09:34:56 +00:00. Fin: 2026-12-09 10:21:28 +00:00.
- Arranque confirmado: 09:34:56. Activo desde el arranque: **46 min 32 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Exploración y mapa | T1 extraction workers | 09:36:27 | 09:48:48 | 12 min 21 s |
| Exploración y mapa | T1 normalization | 09:48:48 | 09:55:18 | 6 min 30 s |
| Revisión RDD | codex-R1 | 10:03:27 | 10:12:47 | 9 min 20 s |
| Revisión RDD | codex-R2 | 10:15:29 | 10:20:44 | 5 min 15 s |
| **Exploración y mapa (total)** | | | | **18 min 51 s** |
| **Revisión RDD (total)** | | | | **14 min 35 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `bb58e74` | feat(docs): count repeated review findings by pattern | T0, T2 | 2 min 57 s | Plan (documento de ejecución) 2 min 29 s, Código y tests 0 min 28 s |
| `a656e7c` | docs(closing-report): catalog review findings and flag repeated patterns | T2, T4 | 1 min 11 s | Código y tests 1 min 11 s |
| `99050fc` | fix(docs): skip residual and dismissed findings, read wrapped pattern lists | T4, T2 | 19 min 13 s | Código y tests 19 min 13 s |
| `bc35e25` | docs(methodology): add the catalog of past review findings |  | 0 min 00 s |  |
| `6f4e3c7` | docs(methodology): add the review rules drawn from repeated findings |  | 0 min 00 s |  |
| `551c3e1` | docs: add the review-rules phase log | T2, T5 | 0 min 53 s | Código y tests 0 min 13 s, Checks (fmt, clippy, suite de tests) 0 min 21 s, Revisión RDD 0 min 19 s |
| `12ad8ef` | fix(docs): tighten review_patterns report edge cases | T5 | 3 min 26 s | Revisión RDD 2 min 40 s, Correcciones de hallazgos 0 min 46 s |
| `f984a8d` | docs: record the review-rules RDD reviews and their fixes |  | 0 min 00 s |  |
| `2dda820` | test(docs): cover non-integer review_patterns thresholds | T5 | 0 min 46 s | Revisión RDD 0 min 28 s, Correcciones de hallazgos 0 min 18 s |
| `319a25a` | fix(docs): one feature name per execution in the review catalog | T5, codex-R1 | 10 min 53 s | Correcciones de hallazgos 10 min 53 s |
| `7b88209` | fix(docs): let RR16 respect orders a PRD leaves unspecified |  | 0 min 00 s |  |
| `656cf4d` | docs(reviews): record the Codex review of review-rules and its resolutions | codex-R1 | 0 min 18 s | Correcciones de hallazgos 0 min 18 s |
| `dcdf62c` | docs: record the RDD review of the review-rules Codex fixes | codex-R1 | 0 min 48 s | Revisión RDD 0 min 40 s, Correcciones de hallazgos 0 min 08 s |
| `2a91a71` | docs(reviews): record the Codex approval of review-rules | codex-R1 | 5 min 48 s | Revisión RDD 5 min 48 s |
| — | después del último commit | T5 | 0 min 19 s | Cierre (informe y merge) 0 min 19 s |
| **Total** | | | **46 min 32 s** | |

Lectura: «Código y tests» (45 %) incluye la espera activa a la extracción y la escritura de las 19 reglas, que se
hicieron dentro del tramo de `99050fc` (por eso los commits del catálogo y de las reglas marcan 0 min). Las
correcciones (27 %) son casi todas de Codex R2: mapear las carpetas de revisión con su ejecución.

## Informe de cambios (`f69a9ee..2a91a71`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `docs` | 515 | 1 | — | — | 5 |
| `scripts` | 367 | 0 | 285 | 20 | 2 |
| `odd` | 139 | 0 | — | — | 2 |
| `.claude` | 29 | 6 | — | — | 2 |
| `AGENTS.md` | 5 | 0 | — | — | 1 |
| `CLAUDE.md` | 3 | 1 | — | — | 1 |
| **Total** | **1.058** | **8** | **285** | **20** | **13** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Aparte (lockfiles, generados o binarios): `docs/methodology/review-findings.tsv` (+1282 −0; el commit de este
informe le añade las 15 filas de esta ejecución).

No hubo previsión de líneas.

## Resumen

Los errores que las revisiones encuentran una y otra vez ahora se previenen al escribir. Un catálogo con los 1463
hallazgos de Codex y RDD, cada uno etiquetado con un patrón general, muestra qué errores vuelven en tres o más
features. Diecinueve reglas cubren los 80 que se repiten: Claude las lee antes de escribir código o un PRD, y
Codex y RDD las comprueban al revisar. El bucle queda fijo: al cerrar cada ejecución, sus hallazgos entran en el
catálogo y el script avisa de los patrones repetidos que no tienen regla, para proponerla. La idea viene de la
etapa de aprendizaje de ASDD (rsc-harness), sin adoptar su harness.

## Valores elegidos sin preguntar

- Umbral: un patrón se repite cuando aparece en 3 o más features (comunicado antes del arranque).
- El paso fijo va en la skill `closing-report`.
- Los patrones residuales `misc-*` y los hallazgos `dismissed` no cuentan (L6).
- Varias reglas por patrón agrupado, para que el documento siga siendo corto: 19 reglas para 80 patrones (L7).
- Se descartó un borrador `RR20` (`reviewer-context-gap`): todos sus hallazgos estaban descartados.
- La `feature` del catálogo es el slug de la ejecución; `tables` queda aparte porque es el PRD de tablas,
  revisado en varias ejecuciones (Codex R2).
- El registro de fases se commiteó antes del informe, porque Gentle AI pedía declarar el fichero sin seguimiento
  y no publica el esquema de esa declaración.

## Pendiente (no bloqueante)

- **Clasificación aproximada.** Algunos resúmenes de RDD son vagos («R3-002 accepted»), y 106 hallazgos quedaron
  como residuales `misc-*`. El catálogo se corrige a medida que las ejecuciones lo usan; no bloquea, porque los
  patrones repetidos tienen decenas de hallazgos y un error suelto no cambia qué se repite.
- **Alias de feature sin comprobación automática** (RDD `review-8f0edeff46e0accf`, R3-001). El paso 4 exige el
  slug de la ejecución; detectar un alias necesitaría saber de qué ejecución es cada carpeta de revisión.
- **Eficacia de las reglas.** Se sabrá con las próximas ejecuciones: si un patrón cubierto sigue repitiéndose, su
  regla necesita otra redacción (paso 4).

**Riesgo:** ninguno. No cambia código del motor; cambia instrucciones que siguen los agentes, a petición del usuario.

## Limpieza manual

- Borrador de la ejecución: `/tmp/claude-1000/s/014714201772/scratchpad/review-rules` (2,1 MB), con las
  extracciones y los scripts de normalización.
- Registros del wrapper de Codex: `/tmp/codex-review/20261209-100328-review-rules-code` (192 KB) y
  `/tmp/codex-review/20261209-101530-review-rules-code` (176 KB).
