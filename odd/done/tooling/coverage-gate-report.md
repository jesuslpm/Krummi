# Compuerta de cobertura terminada: verificada, en su rama y sin fusionar

Informe de cierre de `coverage-gate` (2026-12-11). Enfoque de ejecución: ODD.
Origen: herramienta del repositorio, sin PRD (idea de la etapa *analyze* de ASDD). Documento de ejecución:
[coverage-gate.md](coverage-gate.md).

Rama `feat/coverage-gate` desde `caa7652e`, con todos los commits locales. No se ha fusionado en `main` ni se ha
subido nada.

## Resultado

- **Especificación:**
  - S1–S5 entregadas.
  - `scripts/docs/coverage_gate.py` cruza un documento de ejecución de ODD con su PRD:
    - **GAP:** un criterio sin spec o una spec sin tarea.
    - **DRIFT:** una cita de algo que no existe, una spec sin criterio, una tarea sin spec o un rango no válido.
  - Termina con código 1 ante cualquier hallazgo. Un criterio puede excluirse con una línea
    `Not covered: AC-X — motivo`.
  - Se ejecuta en el flujo de `CLAUDE.md` antes del primer commit de código y otra vez en el cierre. Las
    exclusiones van al informe de cierre (`closing-report` 1.5).
  - Suite de `scripts/docs`: **87 tests OK**. Suite de `closing-report`: OK.
- **Aceptación:**
  - No hay PRD; en su lugar se probó la compuerta contra los 36 documentos archivados en `odd/done/` cuya cabecera
    nombra un PRD.
  - Pasan 4. Los otros 32 son anteriores a la convención y dan hallazgos. En 6 de ellos, el único motivo es D7:
    specs de proceso, de documentación o de decisiones sin criterio.
  - Al quitar cada una de 9 reglas de la compuerta, al menos un test falló en cada caso.
- **Revisiones y verificación:**
  - Cinco revisiones RDD, todas aprobadas y reconocidas (detalle abajo).
  - Revisión cruzada de Codex en dos rondas:
    - [Ronda 1](../../../docs/reviews/coverage-gate/2026-12-11-code.md): `findings`, con tres hallazgos (R1 y R2
      *major*, R3 *minor*). Los tres se corrigieron.
    - [Ronda 2](../../../docs/reviews/coverage-gate/2026-12-11-code-02.md): `approved`. R1–R3 quedan verificados y no
      hay regresiones en 1.152 combinaciones de casos de prueba.
    - Resoluciones: [2026-12-11-code-resolutions.md](../../../docs/reviews/coverage-gate/2026-12-11-code-resolutions.md).
- **Hallazgos corregidos por el camino:**
  - Un guion largo entre cláusulas se leía como rango y ocultaba un GAP real. Los rangos usan ahora guion medio,
    guion sin espacios, `to` o `a`.
  - Los errores de `Not covered` no nombraban el documento.
  - Un test dependía de un PRD real del repositorio.
  - Una spec sin criterio pasaba la compuerta (Codex R1).
  - Un rango no válido en una tarea se perdía junto a una cita válida (Codex R2).
  - La ayuda estaba en inglés (Codex R3).
  - Las citas se leían dos veces (RDD R2-001).
  - Dos comprobaciones no tenían test (RDD R3-001 y R3-002).
  - El test de la ayuda dependía de `COLUMNS` (RDD R3-003).

## Cobertura de los criterios de aceptación

No aplica: es una ejecución de herramientas sin PRD. La propia compuerta lo dice sobre su documento: «no enlaza
ningún PRD (*.prd.md) antes de su primer «##»; usa --prd». La relación de cada spec con sus tests está en el
documento de ejecución (L3–L11).

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `caa7652e..818c8808` | readability, reliability | aprobada | R3-001 WARNING: guion largo leído como rango → corregido. R2-001 WARNING y R3-003 SUGGESTION: errores de `Not covered` sin documento → corregidos. R2-002 y R3-002 WARNING: test sobre un PRD real → ahora sustituye `ROOT` por su carpeta temporal | `review-442e1bb75f707f6a` |
| `818c8808..e5e81e41` | reliability | aprobada | R3-001 WARNING: el guion con espacios dejó de ser rango → se mantiene a propósito, documentado en D4. R3-002 SUGGESTION: sin test del guion largo sin espacios → test añadido | `review-9a966487ae4c707d` |
| `e5e81e41..41ce2147` | reliability | aprobada | ninguno | `review-2b051afd3011875e` |
| `034ab10f..3807077f` | readability, reliability | aprobada | R2-001 SUGGESTION: doble lectura de las citas → una sola. R3-001 y R3-002 WARNING: comprobaciones sin test → `test_a_bad_range_alone_is_reported_once`. R3-003 SUGGESTION: `COLUMNS` → fijado a 200. Todo en `e0424bd0` | `review-1d7bf3c84adcf07a` |
| `3807077f..0be1cc01` | reliability | aprobada | ninguno | `review-1c845e87b2d3188d` |

## Hallazgos repetidos

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `untested-code-path` | 37 | 87 | RR2 |
| `duplicated-logic` | 21 | 42 | RR7 |
| `boundary-case-untested` | 17 | 21 | RR2 |
| `brittle-test-coupling` | 14 | 33 | RR1 |
| `inconsistent-rule-in-parallel-paths` | 7 | 13 | RR7 |
| `path-or-pattern-edge-case` | 6 | 15 | RR9 |
| `cli-message-wrong` | 6 | 10 | RR17 |
| `implementation-differs-from-spec` | 5 | 10 | RR16 |

Todos los patrones tienen regla. Se repitieron aunque las reglas RR1, RR2, RR7, RR9 y RR17 se aplicaron al
escribir. Las de esta ejecución son variantes que esas reglas no nombran:

- RR2: comprobaciones que solo actúan cuando una cita es lo único que hay en la celda.
- RR7: el mismo análisis hecho por dos caminos.
- RR17: la ayuda de argparse, que no es un mensaje de error.

No propongo reescribirlas: un caso por regla no basta para cambiarla.

## Reutilización

- Reutiliza `review_patterns.py`: `Unreadable`, `read_text` (BOM y errores de lectura) y `use_utf8_output`.
  `use_utf8_output` se extrajo de `main()` para que la compartan los dos scripts.
- Lo nuevo es la lectura de criterios, specs, tareas, rangos y exclusiones.
- `cited()` devuelve los IDs y los rangos no válidos de una sola lectura. La usan el PRD, las specs, las tareas y
  las exclusiones.

## Tiempo

- Estimación: de 1 h a 2 h. Inicio real: 2026-12-11 07:52:17 UTC. Fin: 2026-12-11 08:21:05 UTC.
- **Duración activa desde el arranque: 28 min 48 s**, menos de la mitad del mínimo estimado. Más de la mitad se fue
  en la revisión RDD (53 %) y una cuarta parte en corregir hallazgos (25 %). El código y sus tests, en cambio,
  llevaron 3 min 45 s.
- Esperas por el usuario: ninguna.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Plan (documento de ejecución) | 1 min 33 s | 5 % | 1 |
| Código y tests | 3 min 45 s | 13 % | 1 |
| Checks (fmt, clippy, suite de tests) | 0 min 07 s | 0 % | 1 |
| Revisión RDD | 15 min 23 s | 53 % | 3 |
| Correcciones de hallazgos | 7 min 08 s | 25 % | 2 |
| Documentación | 0 min 47 s | 3 % | 1 |
| Cierre (informe y merge) | 0 min 05 s | 0 % | 1 |
| **Total activo** | **28 min 48 s** | **100 %** | **10** |

- Inicio: 2026-12-11 07:52:17 +00:00. Fin: 2026-12-11 08:21:05 +00:00.
- Arranque confirmado: 07:52:17. Activo desde el arranque: **28 min 48 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Revisión RDD | codex-R1 | 08:02:06 | 08:07:30 | 5 min 24 s |
| Revisión RDD | codex-R2 | 08:14:26 | 08:20:16 | 5 min 50 s |
| **Revisión RDD (total)** | | | | **11 min 14 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `f9900026` | feat(tooling): add a coverage gate between a PRD and its ODD execution document | T0, T1 | 5 min 06 s | Plan (documento de ejecución) 1 min 33 s, Código y tests 3 min 33 s |
| `0db13f27` | docs: run the coverage gate before the first code commit and at the close | T1, T2 | 0 min 54 s | Código y tests 0 min 12 s, Documentación 0 min 42 s |
| `818c8808` | docs(odd): record the coverage-gate T2 commit | T2, T3 | 0 min 06 s | Checks (fmt, clippy, suite de tests) 0 min 01 s, Documentación 0 min 05 s |
| `e5e81e41` | fix(tooling): keep em dashes out of coverage gate ranges and name the document in its exclusion errors | T3 | 2 min 17 s | Checks (fmt, clippy, suite de tests) 0 min 06 s, Revisión RDD 1 min 18 s, Correcciones de hallazgos 0 min 53 s |
| `41ce2147` | test(tooling): pin that a spaced hyphen or a bare em dash is no coverage gate range | T3 | 1 min 01 s | Correcciones de hallazgos 1 min 01 s |
| `034ab10f` | docs(odd): record the last coverage-gate RDD review | T3 | 0 min 20 s | Correcciones de hallazgos 0 min 20 s |
| `376c0034` | fix(tooling): write the coverage gate's help in Spanish | T3 | 10 min 03 s | Revisión RDD 5 min 49 s, Correcciones de hallazgos 4 min 14 s |
| `f93b6be5` | fix(tooling): report a bad task range in the coverage gate beside a valid citation |  | 0 min 00 s |  |
| `a97f3cd3` | fix(tooling): report a spec that cites no criterion as coverage gate drift |  | 0 min 00 s |  |
| `3807077f` | docs(odd): record the first coverage-gate Codex review and its fixes | T3 | 0 min 29 s | Correcciones de hallazgos 0 min 29 s |
| `e0424bd0` | refactor(tooling): parse coverage gate citations once and pin the bad-range guards | T3 | 1 min 48 s | Revisión RDD 1 min 37 s, Correcciones de hallazgos 0 min 11 s |
| `7e309219` | docs(odd): record the coverage-gate fix-slice RDD review |  | 0 min 00 s |  |
| `0be1cc01` | docs(odd): record the coverage-gate Codex follow-up approval | T3 | 6 min 07 s | Revisión RDD 6 min 07 s |
| — | después del último commit | T3 | 0 min 37 s | Revisión RDD 0 min 32 s, Cierre (informe y merge) 0 min 05 s |
| **Total** | | | **28 min 48 s** | |

En la tabla, «Revisión RDD» incluye las dos esperas a Codex en primer plano. Los tres commits de las correcciones
de Codex se separaron después de escribirlas y probarlas juntas, así que su tiempo aparece en `376c0034` y los otros
dos marcan 0 s.

## Cambios (`caa7652e..0be1cc01`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `scripts` | 619 | 2 | 461 | 56 | 3 |
| `docs` | 312 | 0 | — | — | 4 |
| `odd` | 125 | 0 | — | — | 2 |
| `.claude` | 9 | 2 | — | — | 2 |
| `CLAUDE.md` | 8 | 0 | — | — | 1 |
| `AGENTS.md` | 3 | 0 | — | — | 1 |
| **Total** | **1.076** | **4** | **461** | **56** | **13** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

Sin ficheros de bloqueo ni generados. No hubo previsión de líneas.

## Resumen

Antes del primer commit de código, una ejecución de ODD que parte de un PRD comprueba ahora que el documento de
ejecución lo cubre entero:

- cada criterio de aceptación llega a una spec;
- cada spec cita algún criterio y llega a una tarea;
- nada cita lo que no existe.

Un hallazgo detiene la ejecución hasta corregir el documento. Las exclusiones deliberadas quedan escritas con su
motivo y pasan al informe de cierre.

Decisiones técnicas:

- El PRD se encuentra por enlace o por ruta en la cabecera, o con `--prd`.
- Los rangos de citas se leen con separadores que no se confunden con el guion largo de las cláusulas.
- El trabajo de proceso va en tareas con `—`, no en specs.

## Decisiones tomadas sin preguntar

Todas están en el documento de ejecución:

- D1: solo documentos de ODD.
- D2: cómo se encuentra el PRD. Un arreglo que solo menciona un PRD no se comprueba.
- D3: formato de los criterios. Se admiten los heredados que el PRD menciona.
- D4: specs, tareas y rangos. Ni el guion largo ni el guion con espacios forman rango.
- D5: reglas de `Not covered`.
- D6: códigos de salida 0, 1 y 2.
- D7: una spec sin criterio es DRIFT y el trabajo de proceso va en tareas `—`. Sale de S1 y S2 a raíz de Codex
  R1, y deja en 4 de 36 los documentos archivados que pasan.

## Pendiente (no bloqueante)

- **Los documentos archivados no pasan la compuerta** (32 de 36). Son anteriores a la convención y no se vuelven a
  comprobar; la compuerta solo se aplica a ejecuciones nuevas.
- **La primera ejecución real desde un PRD** pondrá a prueba D7. Si las specs de proceso resultan incómodas, la
  alternativa es que el autor las cite con un criterio o las pase a una tarea `—`. Hoy D7 sigue lo que dicen S1 y
  S2.
- **La compuerta no juzga la semántica.** Comprueba que las citas existen y encajan, no que una spec cumpla de
  verdad el criterio que cita. Eso sigue siendo trabajo de la verificación y las revisiones.

**Riesgo:** ninguno. Es una herramienta nueva de documentación del proceso y no cambia ningún contrato que otros
usen. `use_utf8_output` se extrajo de `review_patterns.py` sin cambiar su comportamiento, y la suite de ese script
pasa.
