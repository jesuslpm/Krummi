# Proyecto Engram compartido en los worktrees: terminado y verificado, sin fusionar

Informe de cierre de `worktree-shared-engram` (2026-12-10). Enfoque de ejecución: ODD.
Fuente de producto: ninguna (tooling, sin PRD, según `CLAUDE.md`); el cambio sustituye AC-W6 del PRD de worktrees
de chicago-crime por decisión del desarrollador (L2). Documento de ejecución:
[worktree-shared-engram.md](worktree-shared-engram.md).

Rama `feat/worktree-shared-engram` desde `main` en `5fb62693`, sin fusionar ni publicar. Último commit antes de este
informe: `80534c66`.

## Resultado

- **Especificación:** S1–S5 entregadas.
  - **S1:** crear una copia ya no ejecuta Engram ni toca `.engram/config.json`. La copia conserva el archivo
    versionado (`krummi`) y queda limpia. Una base que no versiona ese archivo se rechaza antes de crear nada.
  - **S2:** las memorias guardadas en una copia van a `krummi` y se ven desde la copia principal y desde las
    demás copias.
  - **S3:** eliminar o descartar una copia, y descartar un ensayo, no borran proyectos de Engram ni ejecutan
    Engram.
  - **S4:** el listado pierde la columna del proyecto Engram.
  - **S5:** `.gitignore` versiona `config.json`, los chunks y el manifest. `docs/worktrees.md`,
    `prompts-worktrees.md`, la skill `worktree` y `CLAUDE.md` describen el proyecto compartido.
  - **Tests:** `Test-Worktree.ps1` pasa 45 de 45. RED antes de T1: 34 pasados, 10 fallados. RED antes del
    arreglo de R1: 44 pasados, 1 fallado.
- **Aceptación:** no aplica, porque no hay criterios de aceptación de producto. Los tests prueban cada `S#` por la
  interfaz pública de los scripts, contra repositorios y una base de Engram desechables.
- **Revisiones y verificación:**
  - RDD: tres revisiones, todas aprobadas (ver *Revisiones RDD*).
  - Codex: dos rondas. La primera ([informe](../../../docs/reviews/worktree-shared-engram/2026-12-10-code.md)) dejó
    R1 abierto. El seguimiento ([informe](../../../docs/reviews/worktree-shared-engram/2026-12-10-code-02.md)) lo
    verificó resuelto y aprobó. Resoluciones:
    [2026-12-10-code-resolutions.md](../../../docs/reviews/worktree-shared-engram/2026-12-10-code-resolutions.md).
  - No se corrieron los checks de cargo porque no cambió Rust.
- **Hallazgos corregidos por el camino:**
  - R1 de Codex: una base vieja sin `config.json` creaba la copia en otro proyecto sin avisar. Ahora esa base se
    rechaza (`0c5b70f0`).
  - RDD: la guarda explícita de `-Discard`, un test que no cubría la eliminación simple, la limpieza en `finally`
    de una rama temporal, el nombre de una variable y la referencia al AC-W6 sustituido
    (`0c5b70f0`, `66effe5d`).

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `5fb62693..b8cf3233` | readability, reliability | aprobada | WARNING: las cabeceras citan el AC-W6 sustituido; corregido. SUGGESTION: helper de test muerto; descartado, sigue en uso. SUGGESTION: falta la guarda explícita de `-Discard`; corregido. WARNING: proyectos `krummi-<n>` huérfanos de copias viejas; documentado. SUGGESTION: la eliminación simple no se probaba con el Engram falso; corregido. | `review-95cd1a4418700220` |
| `b8cf3233..2a3f360d` | readability, reliability | aprobada | WARNING: la cabecera apunta al documento archivado antes de archivarlo; descartado, este cierre lo archiva ahí. WARNING (dos lentes): la rama temporal se borra fuera de `finally`; corregido. SUGGESTION: nombre de variable; corregido. SUGGESTION: guarda de `-Discard` sin aserción; descartado, `Test-Worktree.ps1:686` y `:736` la prueban. | `review-d957be86efada8b0` |
| `2a3f360d..66effe5d` | reliability | aprobada | ninguno | `review-a3d903332ea9c0b5` |

Las tres evaluaciones dieron `medium`, `under_budget`. Cada tramo se revisó como último tramo, según la regla de
cierre de `CLAUDE.md`.

## Hallazgos repetidos

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `untested-code-path` | 36 | 85 | RR2 |
| `misleading-name-or-wording` | 25 | 63 | RR6 |
| `undocumented-rationale` | 25 | 50 | RR5 |
| `unenforced-invariant` | 12 | 24 | RR12 |
| `input-validation-gap` | 8 | 10 | RR9 |
| `test-state-leak` | 6 | 9 | RR3 |

Todos tienen regla, así que no se propone ninguna nueva. Que se repitan aunque haya regla indica que RR9 y RR3
podrían redactarse mejor. RR9 cubre validar las precondiciones de una entrada aceptada, como la base de una copia
(R1 de Codex). RR3 cubre limpiar el estado de un test en `finally`.

## Tiempo

- Estimación: 45 min – 1 h 30 min. Arranque real: 2026-12-10 06:36:30 +0000. Fin: 2026-12-10 07:05:52 +0000.
- **Duración activa desde el arranque: 29 min 18 s**, por debajo del mínimo estimado. Lo que más tiempo llevó
  fueron las revisiones (RDD y Codex, 12 min 43 s) y las correcciones de sus hallazgos (8 min 13 s).
- Esperas por el usuario: ninguna.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 0 min 46 s | 3 % | 1 |
| Plan (documento de ejecución) | 0 min 25 s | 1 % | 1 |
| Código y tests | 5 min 58 s | 20 % | 1 |
| Revisión RDD | 12 min 43 s | 43 % | 3 |
| Correcciones de hallazgos | 8 min 13 s | 28 % | 2 |
| Documentación | 0 min 45 s | 3 % | 1 |
| Cierre (informe y merge) | 0 min 28 s | 2 % | 1 |
| **Total activo** | **29 min 18 s** | **100 %** | **10** |

- Inicio: 2026-12-10 06:36:34 +00:00. Fin: 2026-12-10 07:05:52 +00:00.
- Arranque confirmado: 06:36:34. Activo desde el arranque: **29 min 18 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Revisión RDD | RDD lenses readability+reliability | 06:45:11 | 06:45:47 | 0 min 36 s |
| Revisión RDD | codex-R1 | 06:46:12 | 06:51:16 | 5 min 04 s |
| Revisión RDD | RDD fix slice | 06:58:21 | 06:58:48 | 0 min 27 s |
| Revisión RDD | RDD cleanup slice | 07:01:22 | 07:01:36 | 0 min 14 s |
| Revisión RDD | codex-R2 | 07:01:50 | 07:05:06 | 3 min 16 s |
| **Revisión RDD (total)** | | | | **9 min 37 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `b8cf3233` | feat(worktree): share the main copy's Engram project with every copy | T1 | 7 min 49 s | Exploración y mapa 0 min 46 s, Plan (documento de ejecución) 0 min 25 s, Código y tests 5 min 58 s, Documentación 0 min 40 s |
| `0c5b70f0` | fix(worktree): refuse a base that does not track the shared Engram config | T1, T2 | 13 min 10 s | Revisión RDD 7 min 03 s, Correcciones de hallazgos 6 min 02 s, Documentación 0 min 05 s |
| `2a3f360d` | docs(reviews): record the worktree-shared-engram R1 review and its fix | T2 | 0 min 14 s | Correcciones de hallazgos 0 min 14 s |
| `66effe5d` | refactor(worktree): clean up the base config check and its test | T2 | 3 min 18 s | Revisión RDD 1 min 21 s, Correcciones de hallazgos 1 min 57 s |
| `f328e842` | docs(odd): record the last worktree-shared-engram RDD review | T2 | 0 min 42 s | Revisión RDD 0 min 42 s |
| `80534c66` | docs(reviews): record the Codex approval of worktree-shared-engram | T2 | 3 min 32 s | Revisión RDD 3 min 32 s |
| — | después del último commit | T2 | 0 min 33 s | Revisión RDD 0 min 05 s, Cierre (informe y merge) 0 min 28 s |
| **Total** | | | **29 min 18 s** | |

La exploración previa a la estimación (las lecturas de los scripts durante la conversación) no está en el
registro, que empieza con la confirmación del arranque.

## Informe de cambios (`5fb62693..80534c66`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `scripts` | 146 | 173 | 112 | 30 | 6 |
| `docs` | 189 | 22 | — | — | 5 |
| `odd` | 90 | 0 | — | — | 2 |
| `.gitignore` | 2 | 1 | — | — | 1 |
| `.claude` | 1 | 1 | — | — | 1 |
| `CLAUDE.md` | 2 | 0 | — | — | 1 |
| **Total** | **430** | **197** | **112** | **30** | **16** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos. Sin lockfiles
ni archivos generados.

## Resumen

Las copias de trabajo usan ahora el mismo proyecto Engram que la copia principal (`krummi`). Conservan el
`.engram/config.json` versionado en lugar de recibir su propio `krummi-<n>`. Así una copia nueva queda limpia
(antes `engram init` modificaba un archivo versionado y fallaba la comprobación final), y sus memorias llegan al
export de git después del merge. Los scripts de worktrees dejaron de ejecutar Engram. Crear una copia sobre una
base anterior al proyecto compartido se rechaza con un mensaje que explica cómo seguir. El costo aceptado (L2) es
que las memorias de un experimento descartado quedan en `krummi` y que las copias ven las memorias de las demás.

## Decisiones tomadas sin preguntar

- Ante una base sin `config.json` (R1 de Codex), se rechaza en lugar de escribir el archivo en la copia, porque
  eso la dejaría sucia (L6).
- El listado pierde la columna de Engram en lugar de mostrar siempre `krummi`, y el resumen de la creación deja de
  nombrar el proyecto.
- `.gitignore` versiona `config.json` de forma explícita (`!.engram/config.json`), para que un clon o el fixture
  de los tests lo traigan.

## Pendiente (no bloquea)

- **Proyecto huérfano en tu Engram:** `krummi-queries-single-table` (37 memorias, de una copia anterior al
  cambio) nunca llegó a `krummi`. Fusionarlo en `krummi` o borrarlo es una decisión tuya sobre tu base real;
  `docs/worktrees.md` lo explica.
- **Ramas viejas:** `exp/three-way-split` y `feat/queries-text-json` no versionan `config.json`. Para crear copias
  sobre ellas hay que incorporar `main` primero. Es lo esperado y el mensaje lo dice.
- **Desvío del PRD de chicago-crime:** el AC-W6 de ese PRD (un proyecto Engram por copia) ya no se cumple, por
  decisión tuya. El PRD vive en otro repositorio y no se tocó.

**Riesgo:** ninguno. Los cambios en la salida de los scripts (sin columna ni línea de Engram) y el rechazo nuevo
son el comportamiento pedido, y los prueba `Test-Worktree.ps1`.
