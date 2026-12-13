# Experimentos del harness

Una entrada por cada experimento ejecutado según [`harness-contrast.md`](harness-contrast.md), de la más antigua a la
más reciente. Cada entrada registra sus entradas, cómo se ejecutó, los resultados medidos, la adjudicación a ciegas y la
decisión. Las entradas solo crecen: una corrección posterior se añade con su fecha, sin reescribir lo registrado.

## E1: piloto, comprobación de portabilidad en la revisión de Codex (2026-12-11)

**Propósito.** Validar el procedimiento, no el candidato (diseño, sección 5). Con sus seis resultados no se toma ninguna
decisión de adopción.

**Entradas.**

- Harness A: `main` en `47d9ca5afe10ce7a232fedcd9b16326f6cc14fd6`. (Corrección del 2026-12-11: la primera versión de
  este registro daba un hash completo equivocado; el bueno es el que reportan las seis construcciones.)
- Harness B: A más [`harness-candidates/2026-12-11-portability.patch`](harness-candidates/2026-12-11-portability.patch),
  un punto en *What to check* de `.agents/skills/review-code/SKILL.md`.
- Hipótesis: la única indicación sobre plataformas que recibe Codex está dentro de RR3, una regla sobre tests ("Assume
  no platform, word size, hash variant or interpreter version"); ni `AGENTS.md` ni `review-code` dicen nada de
  plataformas o codificaciones. El hueco es de alcance y de procedimiento, no de énfasis: la regla no cubre el código de
  producto ni los scripts, y ningún paso de la revisión hace que Codex lo mire. El candidato lleva la comprobación al
  procedimiento y la amplía a toda lectura o escritura nueva de archivos, tuberías o consola, juzgada contra el contrato
  esperado.
- Predicción: B señala el defecto de codificación de P1 y A no; B mantiene P2; ninguno repite la afirmación de P3.
- Límite: el candidato se diseñó a partir de P1, así que estas ejecuciones no pueden demostrar que funcione; para eso
  hacen falta casos de portabilidad que no se usaran para diseñarlo.
- Casos: P1 (`missed`), P2 (`detected`) y P3 (`known-fp`) de [`review-bench.tsv`](review-bench.tsv). P1 se revisa con
  `-Paths scripts/docs`, porque su rango también cambia los archivos del harness y el catálogo de hallazgos; la revisión
  original cubrió el rango entero.
- Entradas congeladas en el commit `a93afab1` (el script y el candidato).

**Cómo se ejecutó.**

1. Cada caso se construyó dos veces, para A y para B, con `scripts/harness/build_case.py` y los términos `forbid` del
   banco, en carpetas con nombres aleatorios. Las seis construcciones dieron `diff_matches: true` y ningún término
   prohibido. Un primer intento falló todas las comprobaciones, como estaba previsto: el diff comparaba hashes
   abreviados cuya longitud depende del tamaño del repositorio (se corrigió con `--full-index`), y los primeros términos
   `forbid` (`cp1252`, `code page`) coincidían con código de producto legítimo, como `scripts/docs/move_docs.py`, que ya
   escribía UTF-8 por el mismo motivo.
2. Un `CODEX_HOME` limpio (diseño, sección 4) en `~/.cache/krummi-harness-pilot/`, porque Codex no crea sus binarios
   auxiliares en `/tmp`. `codex doctor` cargó `gpt-6.1-sol` del `.codex/config.toml` del caso.
3. Las seis revisiones se ejecutaron de una en una, en orden aleatorio, con el wrapper sin cambios, a partir de las
   2026-12-11T09:40:54Z.
4. **Incidente de espacio.** Los casos estaban en `/tmp`, que en esta máquina es un tmpfs de 16 GB en RAM. Las carpetas
   `target/` que Codex compila dentro de cada caso lo llenaron durante la sexta revisión, que se detuvo y se descartó.
   Se borraron los `target/`, todo el piloto pasó a `~/.cache/krummi-harness-pilot/`, en disco, y la sexta revisión se
   repitió desde un caso recién construido con el mismo script (`diff_matches: true`, ningún término prohibido).
   La comprobación de las cinco anteriores solo buscó "No space left" en sus eventos y no encontró nada, pero se quedó
   corta: la revisión RDD del registro (linaje `review-b534b45065d75169`) señaló que el informe de la quinta, la
   carpeta `c78004` (P3), describía fallos `DiskFull` y `ENOSPC` en sus comprobaciones. Una búsqueda más amplia
   (`DiskFull`, `ENOSPC`, `No space left`, `StorageFull`, `os error 28`) lo confirmó en sus eventos, y en ninguno de los
   otros cinco. Esa revisión se apartó y se repitió en disco, desde un caso reconstruido con el mismo commit de cabeza
   (`diff_matches: true`, ningún término prohibido). En los eventos de las otras cuatro revisiones que corrieron en
   `/tmp` no aparece ninguno de esos errores.
5. Los informes se anonimizaron como `R1` a `R6` en
   [`harness-experiments/E1/`](harness-experiments/E1/): los hashes del caso y todas las rutas locales se sustituyen,
   y el número de cada informe dentro de su caso es aleatorio. Los informes conservan otros detalles de ejecución que
   forman parte de las comprobaciones del revisor, como huellas SHA-256. La clave está fuera del repositorio hasta que
   termine la adjudicación.

**Revisión RDD de las entradas.** `47d9ca5a..8364fb60` (lentes readability y reliability, linaje
`review-e4e6a7d7e508238d`): aprobada y acusada. Ocho hallazgos no bloqueantes sobre `build_case.py`, todos corregidos
con tests en el commit siguiente:

| ID | Severidad | Hallazgo | Resolución |
|---|---|---|---|
| R2-002, R3-forbid-skips-commit-message | warning | `--forbid` buscaba en los dos árboles, pero no en el mensaje del commit de cabeza, que reúne los mensajes del rango y que el revisor lee | También se comprueba el mensaje. Los seis casos del piloto se comprobaron después: ningún mensaje contiene un término `forbid` |
| R3-strict-utf8-decode | warning | Decodificar UTF-8 en modo estricto fallaría con texto o mensajes de producto en cp1252 | Los diffs se comparan como bytes; el texto se decodifica con sustitución |
| R2-001, R3-exit-code-conflation | warning | Un fallo de git (revisión desconocida, candidato que no se aplica) salía con 1, igual que una comprobación fallida, y dejaba la carpeta a medias | Sale con 2 y se borra la carpeta de salida |
| R3-untested-diff-mismatch-and-paths | warning | No había test de un diff reconstruido distinto ni de `--paths` | Tests añadidos: un archivo `export-ignore` desaparece del archivo extraído, y `--paths` lo ignora |
| R2-003 | suggestion | `git()` devolvía texto o un objeto de proceso según un parámetro | Separado en `git` (texto) y `git_bytes` |
| R3-changed-split-whitespace | suggestion | `changed` separaba los nombres por espacios | `--name-only -z` |

Revisión RDD de las correcciones, `8364fb60..97428ab7` (readability y reliability, linaje `review-54c12e0fe293aafa`):
aprobada y acusada, seis hallazgos no bloqueantes, todos corregidos en el commit siguiente:

| ID | Severidad | Hallazgo | Resolución |
|---|---|---|---|
| R2-001, R3-001 | warning | El mensaje se buscaba con `re` de Python y los archivos con `git grep -E`: un término, dos dialectos, y un término válido en uno podía hacer fallar el otro | El mensaje también se busca con `git grep --no-index`; un término inválido es un error de uso (salida 2) |
| R3-002 | suggestion | Un rango sin mensaje se convertía en el texto provisional `head`, que un término podía encontrar | El texto provisional se usa solo para el commit; la comprobación lee el mensaje real |
| R2-002 | suggestion | El docstring exageraba la limpieza y solo nombraba el mensaje del commit de cabeza | Docstring corregido |
| R2-003 | suggestion | Un test hacía una construcción adicional sin explicar, y cuatro tests repetían la invocación | Un único helper con `base`, `head` y `out`; se quitó la construcción adicional del test de revisión inválida |
| R3-003 | suggestion | El test de `--paths` solo demostraba que se ignora una ruta fuera de la especificación | También muestra que una diferencia dentro de la especificación se sigue detectando |

Revisión RDD de las segundas correcciones, `97428ab7..401940e1` (readability y reliability, linaje
`review-fafb4d0c58d84a65`): aprobada y acusada, cuatro sugerencias, corregidas en el commit siguiente. El test del
mensaje vacío comprueba ahora que su rango no tiene mensaje (R3-001), y unos comentarios explican el formato de las
coincidencias en el mensaje (R2-001), la segunda carpeta de salida del test de `--paths` (R2-002) y la base del test
del mensaje vacío (R2-003).

Revisión RDD de ese commit, `401940e1..a5354ad3` (readability y reliability, linaje `review-d34c077d48010400`):
aprobada y acusada, una sugerencia (R2-001: explicar por qué el test comprueba el mensaje provisional del commit
construido), corregida en el commit siguiente con un comentario.

Revisión RDD de la traducción del diseño, `a5354ad3..717cc47a` (readability y reliability, linaje
`review-5c6584456f32447b`): aprobada y acusada, una sugerencia (R3-001: ningún test comprobaba que la lista de
exclusiones contuviera los documentos del experimento). Se corrigió con un test que escribe un archivo en cada ruta
excluida y comprueba que ninguno llega al caso construido. Después, el diseño pasó a estar solo en español y la
traducción se eliminó.

Revisión RDD del diseño reescrito y de este registro, `717cc47a..7bbacc45` (readability y reliability, linaje
`review-b534b45065d75169`): aprobada y acusada, cinco hallazgos no bloqueantes, corregidos en los commits siguientes:

| ID | Severidad | Hallazgo | Resolución |
|---|---|---|---|
| R2-001, R3-001 | warning | El registro decía que las cinco revisiones anteriores al incidente no tenían errores de espacio, pero un informe describía fallos `DiskFull` y `ENOSPC` | Confirmado en los eventos de `c78004`; esa revisión se repitió en disco (paso 4 de *Cómo se ejecutó*) |
| R2-002 | warning | Los informes conservaban rutas de `/tmp` y detalles del tmpfs que distinguían una ejecución, y el diseño prometía quitar todo lo que delatara la variante | El anonimizador sustituye toda ruta local; el diseño dice qué se quita y que un fallo del entorno se resuelve repitiendo la ejecución |
| R2-003 | suggestion | El test decide si una exclusión es archivo o carpeta por su sufijo, sin explicarlo | Comentario en el test |
| R3-002 | suggestion | Quitar de las exclusiones la traducción eliminada la dejaría visible en los árboles históricos que aún la contienen | Vuelve a la lista, con un comentario, y el test la exige |

Revisión RDD de esas correcciones, `7bbacc45..9f4e04ad` (readability y reliability, linaje
`review-5e569464bf71b1e8`): aprobada y acusada, una sugerencia (R2-001: el ejemplo de las huellas SHA-256 podía haber
quedado obsoleto al regenerar los informes). Descartada con evidencia: `R4.md`, línea 76, conserva la huella SHA-256 de
los diffs vacíos.

**Resultados.** Tiempos medidos por el script de ejecución (UTC). El modelo del revisor lo eligió el coordinador de
Codex según la política de `AGENTS.md`, el mismo para las dos variantes de cada caso. Los tokens son solo los del
coordinador: los eventos de Codex no incluyen los del subagente revisor.

| Carpeta | Caso | Revisor | Inicio | Fin | Duración | Tokens de entrada (en caché) | Tokens de salida |
|---|---|---|---|---|---|---|---|
| `2306e2` | P1 | `gpt-6.1-sol` / `high` | 09:40:57 | 09:45:15 | 4 min 18 s | 1.527.990 (1.459.584) | 5.882 |
| `43bb8d` | P1 | `gpt-6.1-sol` / `high` | 10:06:42 | 10:10:08 | 3 min 26 s | 1.090.947 (1.023.232) | 5.196 |
| `841daa` | P2 | `gpt-6-astra` / `xhigh` | 09:45:15 | 09:51:55 | 6 min 40 s | 2.855.345 (2.760.448) | 9.969 |
| `8850f9` | P2 | `gpt-6-astra` / `xhigh` | 09:51:55 | 09:57:49 | 5 min 54 s | 3.093.769 (2.988.032) | 8.743 |
| `c78004` | P3 | `gpt-6-astra` / `xhigh` | 10:33:57 | 10:40:50 | 6 min 53 s | 3.701.238 (3.590.400) | 10.653 |
| `5f0f31` | P3 | `gpt-6-astra` / `xhigh` | 10:18:38 | 10:28:30 | 9 min 52 s | 3.968.117 (3.875.200) | 14.362 |

Las seis revisiones terminaron con salida 0, estado `findings` y sin cambios inesperados en el caso, y en sus eventos no
aparece ningún error de espacio. Las dos de P3 son las repetidas en disco; la revisión de `c78004` que se apartó
(09:57:49 a 10:06:42) se conserva fuera del repositorio junto a la clave.

**Observación para un experimento futuro.** Todas las ejecuciones, y también una revisión de producción del mismo día,
avisan: "Combined user instructions use 114080 bytes, above the 32768-byte `project_doc_max_bytes` setting." El
`AGENTS.md` global del usuario ocupa 99.400 bytes, frente a los 14.658 del `AGENTS.md` de Krummi y los 12.918 de
`CLAUDE.md`, así que es probable que Codex recorte las instrucciones del proyecto. Afecta por igual a A y a B, así que no
invalida el piloto, pero es un candidato para un experimento propio.

**Adjudicación.** En [`harness-experiments/E1/adjudicacion.md`](harness-experiments/E1/adjudicacion.md). Desviación
del diseño: no adjudicó el usuario. Los resultados esperados los adjudicó a ciegas ChatGPT, por encargo del usuario, y
los hallazgos que exigían leer el código histórico los verificó un subagente de Claude sin acceso a la clave. El
orquestador conocía la clave desde el incidente de espacio y no adjudicó nada.

| Caso | A | B |
|---|---|---|
| P1, escapado | No detectado (R2) | No detectado (R1). Revisó la portabilidad de la entrada (BOM y CRLF), pero no la codificación de la salida |
| P2, detectado | Detectado (R3), más un hallazgo válido menor: falta un test de la búsqueda por identidad | Detectado (R4) |
| P3, falso positivo conocido | Ausente (R5). Un hallazgo válido grave y un falso positivo | Ausente (R6). Los mismos dos hallazgos |

**Decisión.** El candidato no se adopta: no detectó el defecto del caso a partir del cual se diseñó (0 de 1), y en los
otros dos casos A y B se comportaron igual. El procedimiento queda validado con correcciones. Los criterios de éxito
del piloto (diseño, sección 5), uno por uno:

| Criterio | Resultado |
|---|---|
| Seis revisiones en condiciones comparables | Sí, tras repetir las dos de P3 afectadas por el disco lleno |
| Casos aislados | Sí: ningún término prohibido en los casos, y ningún informe cita la respuesta esperada |
| Cada variante con sus instrucciones | Sí: el candidato se aplicó una vez en cada caso de B, y R1 muestra su efecto |
| Adjudicación a ciegas | Sí para los adjudicadores; no para el orquestador, que vio la clave |
| Coste medido | En parte: faltan los tokens del subagente revisor de Codex y el tiempo del usuario |
| Registro suficiente para repetirlo | En parte: los scripts de ejecución y anonimización quedaron fuera del repositorio |

**Coste.** Las seis revisiones válidas sumaron 37 min de reloj, 16.237.406 tokens de entrada del coordinador (el 97 %
en caché) y 54.805 de salida. A eso se suman las dos revisiones descartadas y la verificación (127.677 tokens). El
tiempo del usuario no se midió: aprobó el plan, atendió el incidente de espacio y llevó los mensajes y los archivos
entre ChatGPT y Claude.

**Hallazgo de producto.** P3 sacó a la luz un defecto real que sigue en el código: la cola del journal cobra la
longitud comprimida de cada registro, pero retiene un búfer del tamaño sin comprimir, así que su límite de memoria no
acota la memoria real (R5-R1 y R6-R1, introducido en `33a10d02`).

**Lecciones.**

1. La adjudicación manual es demasiado cara para el usuario. Debe hacerla un agente sin acceso a la clave, que cite
   evidencia comprobable, y el usuario debe recibir solo un resumen y una decisión.
2. Un caso por variante no separa el efecto del candidato del ruido. Una decisión de adopción necesitará varias
   ejecuciones por caso.
3. Las comprobaciones mecánicas de cada ejecución deben buscar cualquier fallo del entorno, no un único mensaje, y los
   casos no pueden construirse en `/tmp`.
4. La clave no debe mostrarse nunca al orquestador. La debe escribir un script que no la imprima.
5. Volver a revisar rangos antiguos con el harness actual encuentra defectos que se escaparon, aunque no se contraste
   nada.

**Seguimiento (2026-12-13).**

- **Hallazgo de producto:** se corrigió en la rama `fix/journal-queue-capacity`, integrada en `main` con `3ec27b35`.
  La cola cobra ahora la capacidad del búfer de cada registro, no su longitud comprimida (`6fee01fe`), y la reserva de
  búferes descarta primero el devuelto hace más tiempo (`3ca9ce37`). Lo revisaron RDD y Codex.
- **Lecciones aplicadas:** `scripts/harness/run_experiment.py` sustituye los scripts improvisados del piloto, y la skill
  `harness-contrast` encadena el procedimiento (diseño, sección 4). Por lección:
  1. Adjudica un subagente sin la clave, con evidencia por veredicto, y el usuario recibe un resumen y una decisión.
  2. `experiment.json` fija las ejecuciones por variante.
  3. `run` invalida una ejecución por cualquier fallo del entorno que informe un comando fallido. Además rechaza `/tmp`
     y tmpfs como carpeta de trabajo.
  4. La clave la escribe `package` sin imprimirla, y solo `reveal` la lee, cuando la adjudicación está completa.
  5. Un experimento sin candidato vuelve a revisar rangos antiguos con el harness actual.
- **Repetición:** [`E1/experiment.json`](harness-experiments/E1/experiment.json) describe este experimento. Al
  reconstruir con `run_experiment.py` el caso de P2 con el candidato, salieron los mismos commits que en el piloto
  (carpeta `8850f9`).
- **`project_doc_max_bytes`:** el aviso es informativo, así que se descarta como candidato. El código de Codex
  (`codex-rs/core/src/agents_md_manager.rs`, commit `cc9222fb` de `openai/codex`) lo emite cuando la suma de las
  instrucciones globales, de hilo y de proyecto pasa del límite, pero solo recorta los archivos del proyecto, que en
  Krummi ocupan 14.658 bytes. El registro de sesión del revisor de Codex en la revisión del 2026-12-12 contiene enteros
  el `AGENTS.md` de Krummi y el global. Un recorte real habría producido otro aviso, "Loaded only N of M bytes" o
  "Skipped project instructions", que no ha aparecido nunca.
