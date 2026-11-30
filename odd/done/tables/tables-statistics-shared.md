# tables-statistics-shared — execution

Objective: implement the PRD [tables-statistics-shared.prd.md](../../../docs/prd/krummi/tables/tables-statistics-shared.prd.md)
(statistics shared by the whole store). Branch `feat/queries-single-table`, base `13d7898`. Delivery: `ask-on-risk`, local
work-unit commits only. Runner: `cargo test --workspace`; Linux through `scripts/runner/Invoke-Linux.ps1`.

Estimate: 6 to 10 hours for the whole run. Start: 2026-11-29 13:55:59 UTC (`date`).

## Specs

Each spec quotes its rule and its acceptance criterion from the PRD verbatim; the ancestors' rules and criteria still
hold (AC-ST2, AC-ST6, AC-ST8, AC-ST14 named by the PRD).

- **S1 — EC1.** «**Qué estadísticas ve una transacción** (cambia ST1): de una columna o de un prefijo de un índice de una tabla, identificada por su identidad (E2), toda transacción, de lectura o de escritura, ve las **compartidas** del almacén (EC2), aunque se construyeran o se confirmaran después de que empezara su instantánea. En su lugar ve **las propias**, que ve solo ella hasta que termina, en tres casos: (1) una escritura que creó la tabla, la vació, o creó o quitó la columna o el índice, usa para lo que cambió las que construye sobre su vista (ST3), sin leer las compartidas ni el almacén; (2) una escritura que analizó en ella (ST7) usa lo que guardó; y (3) lo que una transacción construyó y no pudo compartir, en las columnas y prefijos en que no ve compartidas que pueda usar (EC3).»
  - **AC-EC1.** «Dada una tabla con un índice de dos columnas, analizada, y una lectura abierta, cuando una escritura cambia filas, analiza la tabla y confirma, entonces la lectura, al estimar una columna y una igualdad en las dos columnas del índice (ST18) y al leer las estadísticas de la columna y del índice, usa las de ese analizar (su contador de origen, con ST16), que no están viejas para ella, sin que el gancho de EC8 cuente ninguna lectura; antes de confirmar, solo la escritura ve las suyas; y cuando otra escritura analiza y aborta, entonces ninguna otra transacción ve lo que construyó (EC1, EC2).»
- **S2 — EC2.** «**Las compartidas y cuándo cambian**: de cada columna y de cada prefijo, las compartidas son las de mayor contador de origen entre las construidas en memoria (ST1, ST3, ST6, ST7) y las últimas guardadas confirmadas en el almacén, o ninguna; con contadores iguales, las compartidas no cambian, tampoco cuando las iguales vienen de analizar en una escritura que no cambió filas. Una confirmación que guarda estadísticas (el guardado del hilo, ST6; analizar en el almacén o en una escritura, ST7) o que las quita (quitar una columna o un índice, vaciar o borrar la tabla, también al sobrescribirla al renombrar otra, ST8) cambia las compartidas al volver la confirmación, también si aún no es duradera (usuario: «Al volver la confirmación»): toda estimación o lectura de estadísticas que empieza después usa esas o unas más nuevas, y ninguna usa las quitadas, tampoco una transacción abierta antes; lo que queda es lo de la escritura entera, así que una que quita y analiza deja lo analizado. Si después la confirmación no llega a ser duradera (T12), las compartidas siguen hasta cerrar el almacén. Una escritura que se aborta, o cuya confirmación falla, no cambia las compartidas, tampoco si quitaba algo. Unas guardadas con un contador de origen menor que el de las compartidas no las reemplazan (ST6). Lo que analizar en una escritura guarda, de las columnas y prefijos que construyó, queda compartido al confirmarse (cambia «las de analizar en una escritura no van a memoria», ST1).»
  - **AC-EC2.** «Dadas unas estadísticas compartidas de una tabla y una lectura abierta, cuando se quita una columna, se borra un índice, se vacía la tabla, se borra o se sobrescribe al renombrar otra, y se confirma, entonces ninguna estimación ni lectura de estadísticas que empieza después usa las quitadas, tampoco la de la lectura abierta (ST16 dice que no hay, sin que el gancho de EC8 cuente lecturas); cuando una escritura quita una columna, analiza y confirma, entonces quedan las de ese analizar; y cuando la escritura que las quitaba aborta, entonces las compartidas siguen (EC2, ST8).»
- **S3 — EC3.** «**Lo que una transacción muestrea y no puede compartir** (precisa ST3): cuando una transacción muestrea (ST3) y ST6 descarta lo que construyó de una columna o de un prefijo, por cualquiera de sus motivos (después de su instantánea la tabla se vació o se borró, se quitó la columna o el índice, o las compartidas tienen un contador de origen mayor), o lo comparte pero las compartidas siguen siendo de menos de 500 filas para ella (ST2, como en una escritura que insertó muchas), lo que construyó vale solo para ella, hasta que termina, en las columnas y prefijos en que no ve compartidas que pueda usar (no hay, o son de menos de 500 filas para ella, ST2), y sus estimaciones siguientes no vuelven a muestrear por eso; en las demás sigue usando las compartidas y lo que construyó se olvida. Se mira en cada uso: cuando aparecen compartidas que puede usar, las usa y olvida las propias de esa columna o prefijo (usuario: «Propio por columna», «Las compartidas», «Las compartidas nuevas»). Lo propio no se guarda ni pide guardarse.»
  - **AC-EC3.** «Dada una lectura abierta antes de un vaciado confirmado de una tabla con filas, y filas añadidas después del vaciado, cuando la lectura estima dos veces la misma columna, entonces la primera muestrea su instantánea y la segunda no (el gancho cuenta un muestreo), las dos dan las filas que ve, y no se pide guardar nada (el gancho de ST14 no cuenta ninguna petición); y una lectura nueva que estima esa columna muestrea las filas nuevas (el gancho cuenta otro). Lo mismo cuando la tabla se borra y se vuelve a crear con el mismo nombre. Dadas unas compartidas de menos de 500 filas y una escritura que inserta más del doble de filas, cuando estima dos veces, entonces muestrea solo la primera, lee con ST16 lo que construyó (su contador de origen) y no se pide guardarlo; cuando después otra transacción comparte unas que la escritura puede usar, entonces su estimación siguiente las usa; y cuando una lectura muestrea por una columna sin estadísticas de una tabla cuyas otras columnas tienen compartidas más nuevas que su instantánea, entonces de esas otras sigue leyendo, con ST16, las compartidas (EC3).»
- **S4 — EC4.** «**Lo guardado se lee una vez**: desde que se abre el almacén, de cada columna y de cada prefijo se lee del almacén si hay estadísticas guardadas, y cuáles, la primera vez que una transacción las necesita, y desde entonces la respuesta, también que no hay, sirve a todas sin volver a leerla, hasta que una confirmación las cambia (EC2) o se cierra el almacén (ST10) (usuario: «También la ausencia»). Ya están respondidas, sin leer el almacén, las de una columna o un prefijo que tienen unas construidas en memoria desde que se abrió el almacén y las que fijó una confirmación: quien confirma estadísticas las deja compartidas, y quien las quita deja que no hay, aunque nadie las hubiera leído antes, así que una lectura posterior del almacén no vuelve a traer lo quitado. Si dos transacciones las necesitan a la vez, una las lee y la otra espera a esa lectura; una confirmación nunca la espera, y una lectura que empezó antes de una confirmación que cambia esas estadísticas no comparte lo que leyó: la estimación que la pidió lo usa, y las siguientes usan las de la confirmación.»
  - **AC-EC4.** «Dado un almacén en disco con estadísticas guardadas de una columna, cerrado y reabierto, cuando diez transacciones de lectura, una tras otra, estiman esa columna, entonces el gancho de EC8 cuenta una lectura, el de ST14 ningún muestreo y ninguna petición de guardar; cuando otras diez estiman una columna sin estadísticas guardadas, entonces cuenta una lectura y un muestreo; y dada la primera lectura de otra columna detenida en su gancho después de leer, cuando una segunda transacción estima esa columna en otro hilo, entonces el gancho informa que una espera y la segunda no responde antes de liberarlo; y cuando se libera, entonces las dos dan lo mismo y el gancho cuenta una lectura empezada (EC4, EC7).»
- **S5 — EC5.** «**Un fallo al leer lo guardado**: si leer del almacén las estadísticas guardadas falla (daño, entrada y salida, memoria agotada), no se recuerda nada y la estimación muestrea como si no las hubiera (ST3), y solo falla, con la clase del muestreo, si también falla este (usuario: «Muestrear en su lugar»); un fallo de la lectura que la estimación supera muestreando no la hace fallar, tampoco en una escritura (T11 sigue valiendo para un muestreo que falla). Lo que construye se comparte con las reglas de ST6. Una lectura de estadísticas (ST16), que nunca muestrea, falla con la clase de ese fallo. Quien esperaba esa lectura (EC4) la vuelve a intentar. Es una excepción a G6 y G12 de la raíz, solo para esta lectura: un daño o un fallo de entrada y salida al leer las guardadas no hace fallar la estimación que muestrea con éxito; una lectura de estadísticas (ST16) y un muestreo que falla siguen fallando con su clase.»
  - **AC-EC5.** «Dada una lectura de estadísticas (ST16) cuya lectura de las guardadas está detenida en su gancho después de leer, cuando una escritura analiza la tabla y confirma sin esperarla, y después se libera, entonces la detenida devuelve lo que leyó (su contador de origen) y toda estimación o lectura de estadísticas que empieza después de la confirmación usa las de ese analizar; y cuando la escritura, en lugar de analizar, vacía la tabla, entonces ninguna que empieza después usa las leídas (EC2, EC4).»
- **S6 — EC6.** «**Memoria** (usuario: «Sin desalojo»): las compartidas se quedan en memoria hasta que una confirmación las quita (ST8) o se cierra el almacén, como las de memoria de hoy (ST1), sin límite propio ni desalojo; como mucho, unas por columna y por prefijo de índice de las tablas cuyas estadísticas se han necesitado. Una memoria agotada al leer lo guardado es un fallo de EC5; al compartir lo que una estimación muestreó, la estimación lo usa como propio (EC3).»
  - **AC-EC6.** «Dado un fallo de la siguiente lectura de las guardadas, con cada clase (EC8), cuando se estima en una lectura, entonces la estimación muestrea y da sus filas, y la siguiente transacción no vuelve a muestrear; cuando se estima en una escritura, entonces muestrea y la escritura confirma; y cuando se leen las estadísticas, entonces falla con la clase del fallo (EC5).»
- **S7 — EC7.** «**Guardar las que solo están en memoria** (precisa ST9): la siguiente estimación que use unas compartidas que solo están en memoria, porque su guardado falló o aún no se confirmó, pide que se guarden (ST9); unas leídas del almacén, guardadas por una confirmación o con el mismo contador de origen que las guardadas no lo piden. En un almacén que no acepta escrituras no se pide nada (ST6).»
  - **AC-EC7.** «Dado un almacén temporal, cuando se repiten AC-EC1 a AC-EC6, entonces dan lo mismo, salvo lo que depende de reabrir (ST11).»
- **S8 — EC8.** «**Ganchos de prueba** (amplía ST14): uno cuenta, por tabla, identificada por su identidad (E2), cuántas lecturas del almacén de si hay estadísticas guardadas de una columna o de un prefijo han empezado, también las que fallan (EC4); otro detiene la siguiente de esas lecturas después de leer y antes de compartir lo leído; otro informa cuántas transacciones esperan una lectura detenida; y otro hace fallar la siguiente con una clase dada (EC5). Son mecanismos de prueba, no contratos públicos.»
  - **AC-EC8.** «Dado un almacén en disco con un modo de confirmación que vuelve antes de ser duradera (G11), cuando una escritura analiza la tabla y su confirmación vuelve, entonces una estimación que empieza después usa las de ese analizar antes de que la confirmación sea duradera; con un fallo de entrada y salida simulado al hacerla duradera (T12), las compartidas siguen hasta cerrar el almacén; y cuando la confirmación de otra escritura que analiza falla, entonces las compartidas no cambian (EC2).»
- **S9 — EC9.** «**Medición** (N11): el informe de cierre incluye las mediciones de una sola carga de W1–W32 antes y después del cambio, en Windows y en Linux (usuario: «N11 completo + EC9»), y mide en Linux, con la tabla de 1.000.000 de filas de `query_overhead`, una consulta que estima sus caminos en cada ejecución (la fila entera de cada `n` por un índice no único) con una transacción de lectura nueva por ejecución y con todas las ejecuciones en una transacción, en el commit base de la ejecución y al final. No hay umbral nuevo.»
  - **AC-EC9.** «Dado el cierre de este PRD, cuando se revisa su informe, entonces incluye las mediciones de EC9: las de una sola carga en Windows y en Linux y la de `query_overhead` en el commit base y al final (AC-N10).»

Out of scope, quoted from the PRD: rows, the modification counter and every other table datum keep G3; no sharing
between open stores; no memory of unsaved statistics across openings; no change of what is saved, when it is
built, the ST5 threshold or the store format; no sharing of EC1's own statistics; no reading of statistics as an
earlier snapshot had them; no memory limit, eviction or option (EC6).

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S9 | inline | done | `9179f5f`: `query_overhead --solo estimada-nueva`, one read per execution; Linux base measured (L3) |
| T2 | S1-S8 | inline | done | store-wide shared statistics: lookup, single read, commit application, own statistics, hooks; `38c202b`, verifier fix `2667c62` (L9), RDD approved (L10) |
| T3 | S1-S8 | inline | done | tests AC-EC1 to AC-EC8 (in-crate, disk and temporary stores); mutations L7; suite 1509/0/38 |
| T4 | S9 | inline | done | N11 A/B on Windows and Linux (L11, L23), EC9 at the end (L12, L23); Codex review approved after six rounds (L13–L21); [closing report](tables-statistics-shared-report.md) |

Routes: inline, no Writer trigger (one behavior, one edit surface).

## Log

- **L1** — 2026-11-29, user: «Implementa el PRD de estadísticas compartidas, usa Kubuntu para las cosas de linux»
- **L2** — 2026-11-29, user, start: «Sí, empieza». Estimate sent: 6 to 10 hours.
- **L3** — T1, `9179f5f`: `query_overhead` takes `--solo estimada-nueva`, the estimated query with a new read per
  execution (EC9). Base on Linux, `--completa` (`work/runner/20261129T140511.749Z-9179f5f81892-run`): the estimated
  query 461,728 rows/s with every execution in one read and 149,733 with a new read per execution; W33/W26 0.60,
  W34/W27 0.32, W35/W32 0.84, the covered query 779,652. Default taken: the run's base commit for EC9 is `9179f5f`,
  the first that has the mode, with no product change after `13d7898`.
- **L4** — T2 design. The store keeps one slot per table and target (column or index prefix): the shared statistics,
  or none, with whether they are saved, or a read in progress with the newest build shared meanwhile. A missing slot
  of a table emptied or deleted, or of a removed column or index, since the store opened is answered none (EC4). A read
  transaction reads the saved ones from its own snapshot: every commit that changes them sets their slot, so a
  missing slot's saved value is the same in every snapshot since the store opened. A write reads them through a new
  read, so that a failure is not the write's (T11, EC5). The commit callback (after the point of no return, before the
  durable wait) retires what the write removed and then shares what it saved, re-read from the write's final view.
  What a write changed (created or emptied table, created column or index; `TableState::base`) or analyzed is its
  own; what any transaction sampled and could not share, or shares and cannot use, is its own where it sees no usable
  shared ones (EC3). Only estimates ask to save shared ones that are only in memory; a read of statistics asks for no
  work (ST16), which `stats_fault_tests::analyze_reports_its_save_failure_and_keeps_memory` caught.
- **L5** — Two earlier tests follow the new rules: `codex::r11_a_removed_column_is_not_republished` (the old read
  now uses its own sample, EC3; another old read sees none), and `codex::r1_a_failed_auxiliary_snapshot_fails_the_write`
  (the first auxiliary snapshot now reads the saved statistics, whose failure samples instead, EC5; the fault moves to
  the second, the sample's, which still fails the write).
- **L6** — T3: `tests/table_statistics/shared.rs` (AC-EC1 to AC-EC6, disk and temporary stores, AC-EC7; AC-EC4 on disk
  only, AC-EC5 reads none on the temporary store) and `estimate_tests.rs` (AC-EC3's write that later finds usable
  shared ones, with a build shared through the store's memory since nothing newer than the committed snapshot can be
  shared while the write holds the turn; AC-EC8). New hooks (EC8): `Store::statistics_reads`, `statistics_waiting`,
  `fail_next_statistics_read`, `StatisticsPoint::SavedRead`. The tests were written after the code: their RED is
  shown by mutations (L7).
- **L7** — Mutation evidence (scratchpad `mutate.py`, one mutation of `estimate.rs` at a time, file restored after
  each): every one fails its test. M1 a commit does not share what it saved → `shared::ac_ec1`; M2 a removal is not
  an answer → `shared::ac_ec2`; M3 an overtaken read is shared → `shared::ac_ec5`; M4 nothing is own after a sample →
  `shared::ac_ec3`; M5 a failed read fails the estimate → `shared::ac_ec6`; M6 no single read, a waiter reads again →
  `shared::ac_ec4`; M7 a tie replaces the shared ones → `estimate::tests::ac_ec3`. M6 first hung instead of failing:
  the failed wait left the read paused at `SavedRead` and its waiters never ended; a guard now releases the point on
  drop, and M6 fails in 10 s. Default taken (EC6): an out-of-memory failure while sharing is not handled, because the
  Rust allocator aborts the process on allocation failure; the injected out-of-memory class of the saved read is
  handled like any other failure (it samples).
- **L8** — T2 and T3 checks: `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets -- -D warnings`
  clean, `cargo test --workspace` 1509 passed, 0 failed, 38 ignored. Risk: item 4 (locks, condition variable and the
  single read of the saved statistics), so an independent verifier and the RDD review follow the commit.
- **L9** — Independent verifier (sonnet, high) of `9179f5f..38c202b`: S1–S8 PASS, no blockers; S9 out of its scope.
  Lock order, no lock across the read or the hook, condition variable and overtaken reads checked. Findings: a
  loader that panics leaves its read in progress and its waiters wait forever (hardening); EC5's waiter after a
  failed read, the write's ST16 failure and the commit-saved statistics asking for no save had no test; the tie rule
  is only seen through the `saved` flag. Fixed: `Unwinding` ends the read in progress on unwind
  (`estimate::tests::a_read_that_unwinds_leaves_no_read_in_progress`, RED at the slot left, then GREEN); the three
  probes became `shared::ac_ec5_a_waiter_reads_again_after_a_failed_read`,
  `shared::ac_ec5_a_write_reports_a_failed_read_of_statistics` and
  `shared::ac_ec7_the_statistics_a_commit_saved_ask_for_no_save`. Tie rule left as is: mutation M7 is caught (L7).
- **L10** — RDD review of `9179f5f..2667c62` (lineage `review-c5bd3d95e762c53e`), risk high (item 4 escalated),
  consent granted (project rule), lenses risk, resilience, reliability: approved and acknowledged (authority burned).
  Findings, all non-blocking: risk none. R4-001 (WARNING, resilience, `estimate.rs:1018-1024`), a write's ST16 read can
  now fail when the new read it opens fails, without poisoning the write: the design EC5 asks for, accepted. R3-removed-id-namespace
  (WARNING, reliability, `estimate.rs:135-141`), column and index identities share the removed set: dismissed, a new
  identity differs from every column and index identity of the schema (`schema.rs:625-632`), as the baseline already
  assumed. R3-pending-share-reports-success (SUGGESTION, reliability, `estimate.rs:162-167`), `share` reports true for
  a build kept behind a newer pending one, which asks for a wasted save: left as a follow-up, answers stay correct.
- **L11** — N11 A/B, base `9179f5f` against `a2d24cd`, `scripts/bench/ab_loads.py`, op/s branch / base of the medians.
  One round of W1–W32 on both machines (Windows `work/ab-windows.md`, Linux
  `work/runner/20261129T175515.991Z-a2d24cd8c645-run`), then ten rounds of every load off ±3% on either machine plus
  the table loads W23–W32. Windows, ten rounds (`work/ab-windows.md`, 18:12–20:03): every load between 0.953 (W1) and
  1.045 (W31), at most 2 of 10 branch rounds slower than the slowest base round (W27). Linux, ten rounds
  (`work/runner/20261129T181505.118Z-a2d24cd8c645-run`): every load between 0.939 (W10) and 1.048 (W25); W10, a tree
  load of about 24 ns/op that the change does not reach (W1–W22 use only trees), has 3 of 10 slower rounds and 1.042
  on Windows: taken as noise. No regression; the PRD sets no threshold.
- **L12** — EC9 at the end, Linux, `a2d24cd`, `query_overhead --completa`
  (`work/runner/20261129T204905.142Z-a2d24cd8c645-run`), against the base of L3: the estimated query with a new read
  per execution 271,468 rows/s (base 149,733, ×1.81), with every execution in one read 478,653 (base 461,728); W33/W26
  0.60, W34/W27 0.32, W35/W32 0.83 (base 0.84), the covered query 774,858 (base 779,652).
- **L13** — Codex code review R1 of `13d7898..c0f02fe`
  ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code.md),
  [resolutions](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-resolutions.md)): `findings`, R1 blocker
  (a failed durable commit shared what it analyzed), R2 major (an equality of columns sampled again over its own
  statistics) and R3 major (no fallback when memory runs out while sharing), all reproduced with a failing test and
  fixed: `de3436c` (R1), `4b76bf2` (R2), `3b59690` (R3). Checks at `3b59690`: fmt and clippy clean, `cargo test
  --workspace` 1517/0/38.
- **L14** — RDD review of `2667c62..555e5f0` (lineage `review-df9ea4d5bb97d3e3`), risk high (item 4 escalated: R1
  moves a durable commit's sharing after its wait), consent granted (project rule), lenses resilience and reliability:
  approved and acknowledged (authority burned). Findings, all advisory. R4-late-share-window and R3-durable-share-window
  (WARNING), a read could load the commit's saved statistics during the wait: dismissed, a new read takes
  `scratch.snapshot()` (`krummi-tx/src/lib.rs:367`) and read transactions see a commit only once it is durable
  (`krummi-tx/src/transaction.rs:622-624`, E3), so nothing reads them before the wait succeeds.
  R3-late-share-emptied-untested (SUGGESTION): fixed, `3a492c73` adds the emptied table to
  `a_durable_commit_shares_late_behind_later_commits`.
- **L15** — Codex follow-up R2 ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-02.md)):
  `findings`. R1 and R2 verified resolved, the L14 dismissal confirmed. R3 still open (the fallback copied and grew a
  map with no reservation), and R4 new, a regression of `de3436c` (a late durable share brought back statistics that a
  later emptying of an empty table removed, with equal counters). Both reproduced and fixed: `a7fee8e` (R4, the late
  share checks the table's last retirement against the commit's id) and `a101fcb` (R3, builds hold `Arc`s, so sharing
  and keeping them copy nothing, and the own map is reserved with `try_reserve`). Checks at `a101fcb`: fmt and clippy
  clean, `cargo test --workspace` 1517/0/38.
- **L16** — RDD review of `555e5f0..e941738` (lineage `review-d9ec4c15f30daa59`), risk high (item 4 escalated: the late
  share's order against later retirements), consent granted, lenses resilience and reliability: approved and
  acknowledged. Advisory findings, all addressed in `3d16f8f`:
  - R4-own-lock-held-across-publish and R3-002 (WARNING): the own-statistics lock no longer covers the sharing.
  - R3-001 (WARNING): `applied` is an `Option`.
  - R3-003 (SUGGESTION): a test of a commit's own emptying.
  - R3-004 (SUGGESTION): a test with a failed reservation of the own map.

  `3d16f8f` assessed medium, `under_budget`: it is pending for the last-slice review. Checks at `3d16f8f`: fmt and
  clippy clean, `cargo test --workspace` 1519/0/38.
- **L17** — Codex follow-up R3 ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-03.md)):
  `findings`. R4 is verified resolved. R3 is still open: when both the sharing and the own map's reservation failed,
  the sample was lost. Fixed in `4bccad6`: the room for the own statistics is reserved before sharing, so a sharing that
  runs out of memory keeps the sample with no allocation. Checks at `4bccad6`: fmt and clippy clean, `cargo test
  --workspace` 1520/0/38.
- **L18** — Codex follow-up R4 ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-04.md)):
  `findings`. R3 was still open: an early reservation that failed lost the sample, and a write skipped keeping a shared
  sample that was too small for it, a regression of `4bccad6`. Fixed in `877f36e`: the room for the own statistics is
  reserved before the sample and counted with the other samples in progress (`OwnStatistics`), so keeping a sample
  never allocates. Default taken (EC6, ST3): an estimate that cannot reserve that room fails with out of memory before
  sampling, the failure the parent PRD gives a sample without memory, and in a write it is the write's failure (T11).
  Checks at `877f36e`: fmt and clippy clean, `cargo test --workspace` 1521/0/38.
- **L19** — Codex follow-up R5 ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-05.md)):
  `approved`, R3 verified resolved, no open findings and no product questions. The loop ends after five rounds, with R1
  to R4 verified resolved.
- **L20** — Last-slice RDD review of `e941738..5df733c` (lineage `review-e5b9826978bf6d42`), risk medium, consent
  granted, lenses resilience and reliability: approved and acknowledged. Findings, all advisory:
  - R3-room-leak-on-write-row-count-error (WARNING) and R4-write-room-not-released-on-row-count-error (SUGGESTION),
    the same point from both lenses: a write's row count failed after its room was reserved and left the room
    counted. Fixed in `251c4e6`: the row count comes first.
  - R3-write-reservation-oom-untested (WARNING): fixed in `251c4e6` by
    `ac_ec6_a_write_without_room_to_keep_a_sample_fails` (out of memory, no sample, the commit fails).
  - R3-concurrent-room-untested (SUGGESTION): left as a follow-up. The accounting of two rooms at once is pinned by
    `ac_ec6_a_sample_keeps_its_room_before_sharing`, and the race between two threads by Codex's probe in
    [round 5](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-05.md).
- **L21** — Checks at `251c4e6`: fmt and clippy clean, `cargo test --workspace` 1522/0/38. RDD review of
  `5df733c..87f8845` (lineage `review-e5c23b6b99eda916`), risk medium, consent granted, lenses resilience and
  reliability: approved and acknowledged. Its one finding, R3-row-count-first-untested (SUGGESTION, no test makes a
  write's row count fail), is left as a follow-up: that count reads the write's live state, which has no fault hook.
  Codex follow-up R6 over `7881209..87f8845`
  ([report](../../../docs/reviews/tables-statistics-shared/2026-11-29-code-06.md)): `approved`.
- **L22** — The fixes after `a2d24cd` change the sampling and the durable commit, so EC9 and the table loads are
  measured again at the final commit, one round of W23–W32 on each machine and `query_overhead --completa` on Linux.
- **L23** — Final measurements at `06d7fda` (the code of `251c4e6`).
  - Linux (`work/runner/20261129T234105.928Z-06d7fda4549b-run`), `query_overhead --completa`:
    - the estimated query with a new read per execution: 273,482 rows/s (base 149,733, ×1.83);
    - with every execution in one read: 470,708 rows/s (base 461,728);
    - W33/W26 0.60, W34/W27 0.33, W35/W32 0.83; the covered query 754,642 rows/s.
  - Linux, one round of W23–W32: between 0.985 (W30) and 1.039 (W25).
  - Windows (`work/ab-windows-final.md`):
    - one round of W23–W32: between 0.925 (W29) and 1.032 (W23);
    - then five rounds: between 0.944 (W27) and 1.042 (W31). W29 is at 0.998 and W30 at 1.006.
  - W27 is a point read of about 53 ns/op that the change does not reach. None of its five branch rounds is slower
    than the slowest base round. It had 0.976 over ten rounds at `a2d24cd` and 0.999 on Linux, so it is taken as noise.

  No regression; the PRD sets no threshold.
- **L24** — Closing report: [tables-statistics-shared-report.md](tables-statistics-shared-report.md).
