# Contraste del harness automatizado: verificado y sin fusionar

Informe de cierre de `harness-contrast-automation` (2026-12-13). Enfoque de ejecución: ODD.
Fuente de producto: ninguna. Es tooling del repositorio, sin PRD. Las lecciones del piloto E1 hacen de requisitos
(S1-S5). Documento de ejecución: [harness-contrast-automation.md](harness-contrast-automation.md).

La rama `feat/harness-contrast-pilot` queda cerrada en `73e6e7ec` y los commits del informe y del archivo. No está
fusionada en `main` ni subida al remoto: ambas cosas quedan para que las decida el usuario.

## Resultado

- **Especificación:** S1-S7 entregadas.
  - `scripts/harness/run_experiment.py` tiene seis órdenes: `prepare`, `run`, `status`, `package`, `discard` y
    `reveal`.
  - La skill `.claude/skills/harness-contrast/SKILL.md` contiene el procedimiento.
  - El diseño (`docs/methodology/harness-contrast.md`) se reescribió.
  - El registro de experimentos tiene un *Seguimiento* de E1.
  - `python3 -I -m unittest discover -s scripts/harness`: **62 tests, OK**. Las pruebas de mutación hacen fallar un
    test con cada arreglo (L4-L9, R6).
- **Aceptación:** no se ejecutó un experimento real con Codex. El primer experimento que use el script será su primer
  uso real (L4). Lo único comprobado con datos reales es que `build_case` reconstruye para P2 los mismos commits de
  caso que el piloto (`8850f9`).
- **Revisiones y verificación:**
  - Diez revisiones RDD (tabla abajo). Nueve aprobaron y una se escaló por `unknown_causality`; su arreglo se revisó
    de nuevo.
  - La revisión cruzada de Codex aprobó en la ronda 5 (detalle abajo).
  - Checks de cargo sobre `8bfd42d5`: `fmt` y `clippy` pasan. `cargo test --workspace`: 1857 pasan y 1 falla
    (`ac_a20_ac_b11_tree_handles_and_references_at_compile_time`). Ese fallo es de los snapshots de `trybuild` con
    `rustc 1.99` y también falla en `main`.
  - La rama no cambia ningún fichero `.rs`, `Cargo.toml` ni `Cargo.lock` (`git diff --name-only 6ff9703d..HEAD`).
- **Hallazgos corregidos por el camino:** 37 de 41 (35 de RDD y 6 de Codex). De los otros cuatro, dos se
  descartaron con evidencia, uno se dejó sin corregir (L13) y de otro la revisión no devolvió el texto (L7). Los más
  importantes:
  - Un `disk full` del propio producto revisado invalidaba una revisión válida. Ahora la falta de espacio solo
    cuenta si se midió de verdad, con muestreo cada 2 s.
  - El timeout del wrapper dejaba vivos a Codex y a cargo. Ahora se detiene todo el grupo de procesos, con esperas
    acotadas.
  - Se mezclaban ejecuciones de entradas distintas. Ahora las entradas quedan fijadas en `inputs.json` y se usa una
    copia congelada del candidato.
  - Una muestra tardía de espacio libre podía validar una ejecución fallida (R5).
  - Un `prepare` que fallaba podía borrar el candidato del operador (R6).
  - R5 y R6 los introdujeron arreglos anteriores. Las rondas de seguimiento de Codex los encontraron.

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `5580759a` | reliability, resilience | aprobada | 8 warnings y 1 suggestion (L5). Corregidos en `9564b487`: falta de espacio impresa por el producto, `target/` sin borrar, `R*.md` ajenos, sin timeout, build fallido, límite de intentos, `prepare` a medias y tests de `review_case`. Descartado con evidencia: hashes intermedios (un caso tiene solo dos commits) | `review-159394289279444e` |
| `9564b487` | reliability, resilience | aprobada | 3 warnings y 1 suggestion (L6): espacio leído una sola vez, timeout que mataba solo `pwsh` y stderr perdido. Corregidos en `fdb6ab78` | `review-453cf01a7a21f870` |
| `fdb6ab78` | reliability, resilience | escalada: `unknown_causality` | R3-001, grave y corroborado: se perdía el código de salida del wrapper. Corregido en `a0946613`. R4-001: Gentle AI no devolvió su texto (L7) | `review-744a0f52a70d7be2` |
| `9564b487..a0946613` | reliability, resilience | aprobada | 3 warnings y 1 suggestion (L8): drenaje sin plazo, hilo de muestreo que moría en silencio, test con `/proc` y punto ciego sin documentar. Corregidos en `5bf54361` | `review-8493cd5cfaadb99c` |
| `5bf54361` | reliability, resilience | aprobada | 1 warning y 1 suggestion (L9): pruebas del muestreador y del plazo de `kill_tree`. Corregidos en `c162a1e0` | `review-d8722a68b0538b81` |
| `5bf54361..405bf840` | readability, reliability | aprobada | 1 warning: no se podía repetir una ejecución que delata su variante. Corregido con `discard` en `02f361ab`. 1 suggestion de nombres, corregida. 1 warning descartado con evidencia: enlace roto (L11) | `review-20989fbe81f123f9` |
| `405bf840..02f361ab` | readability, reliability | aprobada | 3 warnings y 3 suggestions de `discard` (L12): lista vacía, nombres ignorados, orden de órdenes, literal y log. Corregidos en `8bfd42d5` | `review-8fe8ae64df80622d` |
| `02f361ab..8bfd42d5` | readability, reliability | aprobada | 1 suggestion: un `4` literal en un test. Sin corregir (L13) | `review-39fd81d52ca3fa44` |
| `8bfd42d5..0efa5507` | reliability, resilience, readability | aprobada | 3 warnings y 2 suggestions (L19): excepciones sin diagnóstico en `check_inputs`, carpeta sin `inputs.json`, guardas sin test, lista duplicada y prueba del help. Corregidos en `465eeb5f` | `review-d9f03a1f78850113` |
| `0efa5507..0e0ecda7` | reliability, resilience | aprobada | ninguno (L20) | `review-62438ba58163cd80` |

Las evaluaciones de `c162a1e0` y de los arreglos de Codex dieron `medium`/`under_budget`. Esos arreglos entraron en
la revisión del último tramo `8bfd42d5..0efa5507`.

### Revisión cruzada de Codex

Cinco rondas sobre la rama entera desde `47d9ca5a`. Resoluciones:
[2026-12-13-code-resolutions.md](../../../docs/reviews/harness-contrast/2026-12-13-code-resolutions.md).

| Ronda | Informe | Estado | Hallazgos |
|---|---|---|---|
| R1 | [2026-12-13-code.md](../../../docs/reviews/harness-contrast/2026-12-13-code.md) | `findings` | R1-R3 major y R4 minor. Corregidos en `3062eeda`, `288858ea`, `f978fc2d` y `2be9a784` |
| R2 | [2026-12-13-code-02.md](../../../docs/reviews/harness-contrast/2026-12-13-code-02.md) | `findings` | R1 y R3 verificados. Siguen abiertos R2 y R4. R5 es nuevo. Los tres corregidos en `639ee54a` |
| R3 | [2026-12-13-code-03.md](../../../docs/reviews/harness-contrast/2026-12-13-code-03.md) | `findings` | R2, R4 y R5 verificados. R6 es nuevo y está corregido en `2db949f5` |
| R4 | [2026-12-13-code-04.md](../../../docs/reviews/harness-contrast/2026-12-13-code-04.md) | `approved` | R6 verificado |
| R5 | [2026-12-13-code-05.md](../../../docs/reviews/harness-contrast/2026-12-13-code-05.md) | `approved` | Revisa los arreglos de la RDD posteriores a R4. Sin regresiones |

En la ronda 5 cambió el orden: la RDD del último tramo se pasó después de la aprobación de Codex. Como sus arreglos
eran código nuevo, Codex hizo otra ronda sobre `0efa5507..057ddb86`.

## Hallazgos repetidos

Salida de `review_patterns.py report --feature harness-contrast-automation`. Una regla ya cubre cada patrón, así que
no se propone ninguna regla nueva.

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `untested-code-path` | 38 | 90 | RR2 |
| `weak-test-assertion` | 37 | 93 | RR1 |
| `misleading-name-or-wording` | 27 | 65 | RR6 |
| `undocumented-rationale` | 26 | 51 | RR5 |
| `duplicated-logic` | 22 | 43 | RR7 |
| `brittle-test-coupling` | 15 | 34 | RR1 |
| `hang-or-missing-timeout` | 14 | 21 | RR13 |
| `unenforced-invariant` | 13 | 25 | RR12 |
| `magic-number-unnamed` | 12 | 21 | RR5 |
| `error-swallowed-silently` | 11 | 23 | RR8 |
| `wrong-error-class-or-message` | 11 | 16 | RR8 |
| `measurement-validity` | 11 | 13 | RR15 |
| `unsynchronized-shared-state` | 10 | 13 | RR13 |
| `resource-not-released` | 9 | 15 | RR10 |
| `valid-input-rejected` | 8 | 9 | RR9 |
| `path-or-pattern-edge-case` | 7 | 16 | RR9 |
| `cli-message-wrong` | 7 | 11 | RR17 |
| `silently-ignored-option` | 7 | 9 | RR17 |
| `operations-in-wrong-order` | 7 | 7 | RR9 |
| `partial-state-after-failure` | 6 | 11 | RR11 |
| `process-log-unclear` | 6 | 9 | RR4 |
| `empty-input-mishandled` | 5 | 6 | RR9 |
| `failure-path-not-handled` | 4 | 6 | RR8 |

Tres patrones se repitieron aunque ya tienen regla, lo que indica que conviene repasar su redacción:

- `hang-or-missing-timeout` (tres veces) y `unsynchronized-shared-state` (una vez), los dos de RR13. En código con hilos y
  procesos hijos, cada espera necesita un plazo y cada valor compartido un único dueño desde el primer commit.
- `cli-message-wrong` (RR17 y la regla de `CLAUDE.md`): los mensajes se escribieron en inglés y hubo que
  traducirlos después.

`move_docs.py archive` reescribió las rutas `odd/tasks/` dentro de los informes de Codex, incluidas sus tablas de
auditoría. Se devolvieron a su texto original (RDD `review-fe9be65386ae9d4a`, R2-001), porque esas rutas registran
dónde estaban los ficheros cuando se hizo cada revisión.

## Tiempo

- Estimación: entre 1 h 30 min y 3 h. Inicio real: 2026-12-13T10:00:35Z (`date -u`). Fin de la verificación:
  2026-12-13 11:23:45 +00:00.
- **Duración activa desde el arranque: 1 h 23 min**. Quedó 7 min por debajo del extremo inferior de la estimación,
  en línea con la calibración de ejecuciones anteriores, que terminan en torno a la mitad de lo estimado. La
  exploración previa a la estimación no se cronometró (L2).
- Esperas por el usuario: ninguna.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Plan (documento de ejecución) | 1 min 43 s | 2 % | 1 |
| Código y tests | 5 min 00 s | 6 % | 1 |
| Checks (fmt, clippy, suite de tests) | 0 min 07 s | 0 % | 1 |
| Revisión RDD | 1 h 14 min | 90 % | 4 |
| Documentación | 1 min 35 s | 2 % | 1 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 1 |
| **Total activo** | **1 h 23 min** | **100 %** | **9** |

- Inicio: 2026-12-13 10:00:45 +00:00. Fin: 2026-12-13 11:23:45 +00:00.
- Arranque confirmado: 10:00:45. Activo desde el arranque: **1 h 23 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Checks (fmt, clippy, suite de tests) | cargo checks | 10:23:03 | 10:29:43 | 6 min 40 s |
| Revisión RDD | codex-R1 | 10:30:03 | 10:40:30 | 10 min 27 s |
| Revisión RDD | codex-R2 | 10:44:57 | 10:54:37 | 9 min 40 s |
| Revisión RDD | codex-R3 | 10:58:03 | 11:06:46 | 8 min 43 s |
| Revisión RDD | codex-R4 | 11:08:00 | 11:14:44 | 6 min 44 s |
| Revisión RDD | codex-R5 | 11:17:41 | 11:23:29 | 5 min 48 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **6 min 40 s** |
| **Revisión RDD (total)** | | | | **41 min 22 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `5580759a` | feat(tooling): run harness experiments end to end without showing their key | T1 | 6 min 28 s | Plan (documento de ejecución) 1 min 43 s, Código y tests 4 min 45 s |
| `9564b487` | fix(tooling): keep valid reviews, free disk and recover cleanly in run_experiment | T1 | 4 min 18 s | Código y tests 0 min 15 s, Revisión RDD 4 min 03 s |
| `fdb6ab78` | fix(tooling): sample free space during a review and stop the whole wrapper tree | T1 | 5 min 54 s | Revisión RDD 5 min 54 s |
| `a0946613` | fix(tooling): keep the wrapper's exit code when it prints no result | T1 | 1 min 42 s | Revisión RDD 1 min 42 s |
| `5bf54361` | fix(tooling): bound the wait for a stopped wrapper and survive a failed free-space sample | T1 | 1 min 08 s | Revisión RDD 1 min 08 s |
| `c162a1e0` | test(tooling): prove the sampler survives a failed sample and kill_tree is bounded | T1 | 1 min 06 s | Revisión RDD 1 min 06 s |
| `405bf840` | docs: automate the harness contrast procedure in the design and a skill | T1, T2 | 1 min 32 s | Revisión RDD 0 min 07 s, Documentación 1 min 25 s |
| `02f361ab` | feat(tooling): repeat the runs of blind reports that betray them | T2, T3 | 2 min 20 s | Checks (fmt, clippy, suite de tests) 0 min 07 s, Revisión RDD 2 min 03 s, Documentación 0 min 10 s |
| `8bfd42d5` | fix(tooling): refuse a discard that names no report or comes too early or late | T3 | 1 min 04 s | Revisión RDD 1 min 04 s |
| `3062eeda` | fix(tooling): keep a review whose telemetry the wrapper could not read | T3 | 14 min 55 s | Revisión RDD 14 min 55 s |
| `288858ea` | fix(tooling): refuse to mix experiment runs whose inputs changed | T3 | 0 min 58 s | Revisión RDD 0 min 58 s |
| `f978fc2d` | fix(tooling): bound the wait for the free-space sampler at the end of a review | T3 | 0 min 31 s | Revisión RDD 0 min 31 s |
| `2be9a784` | fix(tooling): print the harness scripts' messages in Spanish | T3 | 1 min 16 s | Revisión RDD 1 min 16 s |
| `b44ad5cb` | style(tooling): wrap the lines the Spanish messages lengthened | T3 | 0 min 21 s | Revisión RDD 0 min 21 s |
| `c253a72c` | docs: record the Codex review of the harness contrast branch and its fixes | T3 | 0 min 33 s | Revisión RDD 0 min 33 s |
| `639ee54a` | fix(tooling): build from the frozen candidate, keep an incomplete free-space watch failing, Spanish help | T3 | 11 min 34 s | Revisión RDD 11 min 34 s |
| `0c5ba97e` | docs: record the Codex follow-up of the harness contrast branch and its fixes | T3 | 0 min 14 s | Revisión RDD 0 min 14 s |
| `2db949f5` | fix(tooling): refuse a prepare whose work folder already holds a file it writes | T3 | 11 min 17 s | Revisión RDD 11 min 17 s |
| `e29a18d1` | docs: record the second Codex follow-up of the harness contrast branch and its fix |  | 0 min 00 s |  |
| `0efa5507` | docs: record the Codex approval of the harness contrast branch | T3 | 6 min 57 s | Revisión RDD 6 min 57 s |
| `465eeb5f` | fix(tooling): report a damaged experiment work folder instead of a traceback | T3 | 2 min 04 s | Revisión RDD 2 min 04 s |
| `0e0ecda7` | docs: record the last-slice RDD review of the harness contrast automation |  | 0 min 00 s |  |
| `d67852e4` | docs: record the RDD review of the damaged work folder fix | T3 | 0 min 33 s | Revisión RDD 0 min 33 s |
| `057ddb86` | docs: note the post-approval fixes for the Codex follow-up | T3 | 0 min 07 s | Revisión RDD 0 min 07 s |
| `73e6e7ec` | docs: record the final Codex approval of the harness contrast branch | T3 | 6 min 04 s | Revisión RDD 6 min 04 s |
| — | después del último commit | T3 | 0 min 04 s | Revisión RDD 0 min 04 s |
| **Total** | | | **1 h 23 min** | |

Lectura: el 90 % del tiempo activo figura como "Revisión RDD", pero esa cifra incluye los arreglos de los hallazgos
y las rondas de Codex. El registro no los separó en fases `fix` porque no hice un `mark` en cada cambio entre revisar
y arreglar. Los commits más largos son tres arreglos de hallazgos de Codex:

- `3062eeda`: 14 min 55 s.
- `639ee54a`: 11 min 34 s.
- `2db949f5`: 11 min 17 s.

## Informe de cambios (`6ff9703d..73e6e7ec`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `scripts` | 1.580 | 8 | 1.265 | 95 | 4 |
| `docs` | 1.017 | 29 | — | — | 9 |
| `odd` | 199 | 0 | — | — | 2 |
| `.claude` | 118 | 0 | — | — | 1 |
| **Total** | **2.914** | **37** | **1.265** | **95** | **16** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

No hay lockfiles ni ficheros generados. La tabla es anterior a este informe y al catálogo de hallazgos. No hubo
previsión de líneas.

## Resumen

Un experimento de contraste del harness se lanza ahora con una sola frase, sin que nadie vea la clave ni lea los
informes antes de tiempo. El usuario recibe al final un resumen con una decisión.

- `run_experiment.py` hace todo el proceso:
  - prepara un `CODEX_HOME` limpio;
  - construye cada caso justo antes de revisarlo, fuera de `/tmp`;
  - repite, como máximo tres veces, las ejecuciones con un fallo real del entorno;
  - empaqueta los informes a ciegas;
  - revela el resultado solo cuando todos están adjudicados.
- La adjudicación la hace un agente sin la clave, que cita evidencia comprobable.
- Robustez:
  - Las entradas quedan fijadas en `prepare`.
  - La falta de espacio se mide mientras corre la revisión.
  - El wrapper se detiene como grupo, con esperas acotadas.
  - Una carpeta dañada se rechaza con un diagnóstico, no con un traceback.

## Decisiones tomadas sin preguntar

Detalle en L3:

- La carpeta de trabajo es `~/.cache/krummi-harness/<experimento>/`. Se rechaza `/tmp`, tmpfs y menos de 20 GiB
  libres.
- El experimento se describe en `docs/methodology/harness-experiments/<E>/experiment.json`.
- Cada revisión parte de un caso recién construido.
- Un fallo del entorno es un comando fallido cuyo mensaje lo nombra, o un resultado `error` del wrapper. La falta de
  espacio solo cuenta con menos de 2 GiB libres medidos.
- El adjudicador es un subagente `sonnet` que escribe `adjudication.tsv`.
- R3-002/R4-001 de la RDD: no hay migración para carpetas preparadas antes de `inputs.json`, porque no existe
  ninguna. El script nunca salió de esta rama. Solo se corrigió el mensaje (L19).
- L13: el `4` literal del test de `discard` se dejó sin corregir.

## Pendiente

- Ejecutar el primer experimento real con el script. El candidato de portabilidad o la medida de variabilidad son los
  siguientes pasos del diseño.
- Borrar `~/.cache/krummi-harness-pilot`, con el OK del usuario.
- Fusionar en `main` y subir al remoto, cuando el usuario lo decida.
- El test `trybuild` que falla con `rustc 1.99` es previo a la rama y también falla en `main`.
