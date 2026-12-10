# Test intermitente AC-J9 de `krummi-tx`: corregido y verificado, sin fusionar

Informe de cierre de `j9-flaky-test` (2026-12-10). Enfoque de ejecución: arreglo pequeño inline (ODD, sin documento
de ejecución). Fuente de producto: ninguna (arreglo de un test, sin PRD). Documento de ejecución: ninguno; la causa
y su evidencia están en este informe.

Rama `fix/j9-flaky-test` desde `main` en `94e2ad9c`, sin fusionar ni publicar. Último commit antes de este informe:
`db40202e`.

## Resultado

- **Causa:** el hook de transferencia de AC-J9
  (`ac_j9_a_failed_transfer_refuses_writes_and_recovery_brings_everything_back`, `recovery.rs`) se ejecuta en
  cualquier pasada ([scratch.rs:841-847](../../crates/krummi-pager/src/scratch.rs)), también en las periódicas,
  que corren cada 200 ms. Si una pasada periódica llega al hook antes que el commiter, ocurre lo siguiente:
  - las barreras se emparejan con el hilo principal;
  - los fallos inyectados hacen fallar esa pasada;
  - el store rechaza las escrituras, y el commiter, que esperaba su turno, se despierta con un error.

  El síntoma siempre es el mismo: entran en pánico `engine.write(None).unwrap()` (`recovery.rs:25`) y luego el
  `join` (`:623`). No es un bug del motor.
- **Arreglo:**
  - El test pausa las transferencias antes de instalar el hook. El commiter las reanuda al terminar su commit, así
    que la primera pasada que llega al hook es la que transfiere "b" (commit `518d1107`).
  - Un guard (`Resume`) reanuda las transferencias también cuando el commit entra en pánico. Así un fallo se
    reporta y el test no se cuelga (`0c5d9fb2`, hallazgo de RDD). El guard no cubre todos los casos: si "a" ya se
    transfirió y el pánico ocurre antes de publicar "b", ninguna pasada tiene trabajo. El comentario dice
    exactamente eso (`be88e841`, a partir de una observación de Codex).
- **Verificación:**

  | Commit | Dónde | Qué se corrió | Resultado | Carpeta en `work/runner/` |
  |---|---|---|---|---|
  | `22e4575d` (base) | Linux | AC-J9 solo ×200; binario `recovery` ×100 | 4/200; 11/100, todas en `:25` y `:623` | `20261210T100443.196Z-22e4575d2789-run` |
  | `3a3e99c5` (rama de experimento) | Linux | Sonda: el commiter arranca después de que una pasada periódica entró al hook | Reproduce el síntoma 20/20 | `20261210T100958.597Z-3a3e99c5f688-run` |
  | `518d1107` | Linux | fmt, clippy y suite del workspace | pasan (109 binarios) | `20261210T102806.754Z-518d1107cab7-run` |
  | `518d1107` | Linux | Binario `recovery` ×300 | 0/300 | `20261210T102806.754Z-518d1107cab7-run` |
  | `6cbe2df9` (rama de experimento) | Linux | Sonda con el arreglo: 500 ms entre el hook y el commiter | 0/20; ninguna pasada entró al hook en pausa | `20261210T104637.368Z-6cbe2df9f320-run` |
  | `518d1107` | Windows | clippy y suite del workspace | 1864 pasan, 0 fallan | — |
  | `0c5d9fb2` | Windows | Pánico forzado en el commiter (temporal, revertido) | Falla en 0,23 s, sin colgarse | — |
  | `0c5d9fb2` | Linux | fmt, clippy y tests de `krummi-tx`; binario `recovery` ×200 | pasan; 0/200 | `20261210T104703.576Z-0c5d9fb29c0e-run` |
  | `be88e841` | Windows | fmt y AC-J9 (solo cambia un comentario) | pasan | — |

- **Revisiones:**
  - RDD aprobó las tres revisiones (ver abajo).
  - Codex aprobó la primera ronda sin hallazgos: [informe](../reviews/j9-flaky-test/2026-12-10-code.md).
  - El [seguimiento](../reviews/j9-flaky-test/2026-12-10-code-02.md) aprueba el cambio del comentario, pero el
    wrapper dio `violation` (`refs`). Otra sesión commiteó en `feat/queries-vectors` durante la corrida. Ver las
    [resoluciones](../reviews/j9-flaky-test/2026-12-10-code-resolutions.md).

## Revisiones RDD

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `94e2ad9c..518d1107` | readability, reliability | aprobada | WARNING R3-unpause-not-panic-safe: si el commit entra en pánico, nadie reanuda las transferencias y el hilo principal espera para siempre. Corregido en `0c5d9fb2`. SUGGESTION R2-002: el comentario parecía decir que las transferencias se reanudaban solas. Corregido en `0c5d9fb2`. WARNING R3-pause-commit-dependency-unproved: el arreglo supone que el commit no espera a una pasada. Descartado: 0/500 corridas en Linux, y la sonda muestra que ninguna pasada corre en pausa. WARNING R2-001 y SUGGESTION R3-process-log-in-docs: el TSV de fases. Descartados: es el formato de `phase_times.py` y la fuente del tiempo de este informe. | `review-1e7b0fe72fbc8e75` |
| `518d1107..0c5d9fb2` | readability, reliability | aprobada | Ninguno. | `review-abb5650dcde48391` |
| `0c5d9fb2..be88e841` | readability | aprobada | SUGGESTION R2-stale-comment-reference: el informe de Codex menciona un comentario que ya cambió. Descartado: los informes de revisión no se editan, y el cambio está en las resoluciones. | `review-f0728732b988b1c6` |

Las evaluaciones dieron `medium` y `under_budget`. Cada tramo se revisó como último tramo.

## Hallazgos repetidos

| Patrón | Features | Hallazgos | Regla |
|---|---:|---:|---|
| `misleading-name-or-wording` | 26 | 64 | RR6 |
| `doc-claim-unsupported` | 23 | 34 | RR4 |
| `hang-or-missing-timeout` | 13 | 18 | RR13 |

Los tres patrones ya tienen regla. RR13 pide que toda espera tenga un despertar que no se pueda perder. Ese caso se
repitió acá: la primera versión del arreglo dejaba la barrera del hilo principal sin despertar cuando el commit
fallaba. La regla no hace falta reescribirla: el hallazgo se encontró en la primera revisión.

## Tiempo

- **Estimación:** no hubo. El usuario pidió arrancar directamente tras la investigación ("ya terminó el PRD,
  arranca"). Como referencia, el arreglo de AC-T20 estimó 20 – 45 min.
- **Arranque y fin:** arranque real 2026-12-10 10:26:15 +0000; fin 2026-12-10 11:04:16 +0000.
- **Duración activa desde el arranque: 37 min 26 s.** Casi todo fue esperar las corridas en Linux (18 min 44 s y
  9 min 02 s) y las revisiones. La investigación previa (las corridas de reproducción y la primera sonda) fue antes
  del arranque y no está en el registro.
- **Esperas por el usuario:** ninguna dentro de la ejecución. Antes del arranque hubo una espera para que otra
  sesión terminara su PRD en la copia principal.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 0 min 00 s | 0 % | 1 |
| Código y tests | 1 min 44 s | 5 % | 1 |
| Checks (fmt, clippy, suite de tests) | 22 min 51 s | 61 % | 2 |
| Revisión RDD | 11 min 15 s | 30 % | 3 |
| Correcciones de hallazgos | 1 min 36 s | 4 % | 2 |
| Cierre (informe y merge) | 0 min 00 s | 0 % | 2 |
| **Total activo** | **37 min 26 s** | **100 %** | **11** |

- Inicio: 2026-12-10 10:26:20 +00:00. Fin: 2026-12-10 11:04:16 +00:00.
- Arranque confirmado: 10:26:20. Activo desde el arranque: **37 min 26 s** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.
- Pausas entre sesiones (fuera del activo): 0 min 30 s.
  - 2026-12-10 10:59:32 +00:00 – 2026-12-10 11:00:02 +00:00 (0 min 30 s)

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Checks (fmt, clippy, suite de tests) | Linux checks, recovery x300, probe x20 | 10:28:04 | 10:46:48 | 18 min 44 s |
| Checks (fmt, clippy, suite de tests) | Linux checks on 0c5d9fb2, recovery x200 | 10:47:01 | 10:56:03 | 9 min 02 s |
| Revisión RDD | codex-R1 | 10:56:12 | 10:59:25 | 3 min 13 s |
| Revisión RDD | codex-R2 | 11:01:01 | 11:03:20 | 2 min 19 s |
| **Checks (fmt, clippy, suite de tests) (total)** | | | | **27 min 46 s** |
| **Revisión RDD (total)** | | | | **5 min 32 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `518d1107` | test(tx): pause transfers in AC-J9 until the commit ends, so no periodic pass takes the hook | T1 | 1 min 06 s | Código y tests 1 min 06 s |
| `0c5d9fb2` | test(tx): resume AC-J9's transfers even when its commit panics, so a failure reports instead of hanging | T1, RDD R3-unpause-not-panic-safe, R2-002 | 13 min 31 s | Código y tests 0 min 38 s, Checks (fmt, clippy, suite de tests) 10 min 20 s, Revisión RDD 1 min 21 s, Correcciones de hallazgos 1 min 12 s |
| `5502813f` | docs(reports): log the j9-flaky-test checks and reviews | RDD R3-unpause-not-panic-safe, R2-002, RDD of the guard, final commit | 15 min 15 s | Checks (fmt, clippy, suite de tests) 9 min 11 s, Revisión RDD 5 min 52 s, Correcciones de hallazgos 0 min 12 s |
| `f2066492` | docs(reviews): record the Codex approval of j9-flaky-test | final commit | 3 min 20 s | Checks (fmt, clippy, suite de tests) 3 min 20 s |
| `be88e841` | test(tx): say which panics AC-J9's resume guard turns into a reported failure | Codex limit: guard comment | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `2594d1ad` | docs(reviews): record the j9-flaky-test guard comment revision | Codex limit: guard comment, RDD of the comment | 0 min 58 s | Revisión RDD 0 min 47 s, Correcciones de hallazgos 0 min 11 s |
| `db40202e` | docs(reviews): record the j9-flaky-test Codex follow-up and the run's findings | RDD of the comment | 3 min 15 s | Revisión RDD 3 min 15 s |
| — | después del último commit |  | 0 min 00 s |  |
| **Total** | | | **37 min 26 s** | |

El registro marca las fases de forma gruesa. "Checks" y "Revisión RDD" incluyen sobre todo la espera de las
corridas en segundo plano, que no tuvieron una fase propia en primer plano. "Cierre" sale en cero porque la
verificación se cerró (`end`) antes de escribir este informe, como pide el skill.

## Informe de cambios (`94e2ad9c..db40202e`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `docs` | 230 | 0 | — | — | 5 |
| `crates/krummi-tx` | 15 | 1 | 11 | 4 | 1 |
| **Total** | **245** | **1** | **11** | **4** | **6** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell,
JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos. Sin lockfiles
ni archivos generados. `docs` son los dos informes de Codex, sus resoluciones, el log de fases y las filas del
catálogo de hallazgos.

## Resumen

AC-J9 prueba que una transferencia que falla fuera de cualquier operación hace que el store rechace escrituras, y
que al reabrir se recupera todo. A veces fallaba porque el fallo inyectado se lo llevaba una pasada periódica,
antes de que existiera el commit que el test quería transferir. Ahora el test pausa las transferencias hasta que
el commit termina. Así el fallo siempre le llega a la transferencia de "b". El motor se comportaba bien en todos
los casos.

## Decisiones tomadas sin preguntar

- Corregí el hallazgo de RDD sobre el cuelgue con un guard en `Drop`, en lugar de dejar el test colgado si fallaba.
- Ajusté el comentario del guard a partir de una observación de Codex que no era un hallazgo: decía más de lo que
  el guard garantiza.
- La otra sesión commiteó su traducción del PRD (`94e2ad9c`) en `fix/j9-flaky-test`. La copia principal ya
  estaba en esta rama. Moví `main` a `94e2ad9c` con un fast-forward (`update-ref` con el valor anterior como
  guarda). El commit quedó en `main`, y la rama tiene solo los commits de este arreglo.

## Pendiente (no bloquea)

- **Seguimiento de Codex sin aprobación del wrapper:** su informe aprueba, pero el estado es `violation` por el
  commit de otra sesión. Para tener una aprobación del wrapper hay que repetirlo cuando ninguna sesión esté
  commiteando en este repositorio (las copias worktree comparten los refs).
- **El guard no cubre todos los casos:** si "a" ya se transfirió y el commit entra en pánico antes de publicar
  "b", el test todavía puede colgarse. Solo afecta a una corrida que ya está fallando.
- **`empty.commit()` no queda ordenado después del fallo de la transferencia:** el test ya tenía esta limitación
  de cobertura antes del cambio (Codex, sin cambios).

**Riesgo:** ninguno. Solo cambia un test.

## Limpieza manual

- Ramas de experimento `exp/j9-probe` (`3a3e99c5`) y `exp/j9-probe-fix` (`6cbe2df9`), con las sondas: no están
  publicadas y se pueden borrar.
