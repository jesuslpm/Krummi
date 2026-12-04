# queries-row-cursor

Objective: implement the one-row cursor PRD ([queries-row-cursor.prd.md](../../../docs/prd/krummi/queries/queries-row-cursor.prd.md)):
the query cursor lends one row at a time and the batches disappear. Branch `feat/queries-single-table`, delivery
`ask-on-risk`, runner `cargo test --workspace`; measurements on Kubuntu (`scripts/runner/Invoke-Linux.ps1`) and
Windows (`scripts/bench/ab_loads.py`). Estimate 5 to 8 h; start 2026-12-04 06:38:11 UTC.

## Specs

Each spec quotes its PRD decisions and criteria by ID; the PRD's text is the authority (read it until *Referencias*).

- **S1 (CF1, CF2, CF7; AC-CF1).** "cada lectura del cursor avanza a la fila siguiente de la ejecución y la presta, o
  dice que terminó. La fila prestada se lee, columna a columna y tantas veces como haga falta, hasta la siguiente
  lectura del cursor; desde entonces ya no se puede leer." "el final lo dice una lectura sin fila; después, cada
  lectura vuelve a decir que terminó. Los errores de la ejecución aparecen en la lectura que avanza; la lectura que
  falla no presta ninguna fila, y las filas que se prestaron antes eran válidas. Después de un error o de una
  cancelación, cada lectura falla con uso incorrecto." AC-CF1: "Dadas las 10.000 consultas generadas de AC-CS1 (CU23)
  y, además, consultas por la clave primaria, por un índice, por un índice que las cubre, por una unión y una
  intersección de índices, por un recorrido completo, con `limit` y `offset`, con una ordenación en memoria y
  desbordada a disco y con agregados, en una transacción de lectura y en una de escritura después de escribir en la
  tabla, cuando se leen fila a fila, entonces su resultado es admisible frente a su referencia con la regla de AC-CS1
  y CS7, y, en las consultas cuyo resultado está determinado (con una ordenación total), da las mismas filas, en el
  mismo orden y con los mismos valores; y después del final cada lectura vuelve a decir que terminó".
- **S2 (CF3; AC-CF4).** "para prestar una fila, la ejecución examina solo las filas y las entradas que necesita para
  llegar a ella". "La lectura que dice que terminó porque se alcanzó el `limit` no examina nada más." AC-CF4: "Dada una
  consulta por un intervalo de la clave primaria sin filtro residual ni `offset`, con `limit` n, sobre un intervalo
  con al menos n filas, cuando se termina con su fila k (1 ≤ k ≤ n) y antes de la siguiente lectura se leen las filas
  examinadas, entonces son k; y después de la lectura que dice que terminó, n. Por un índice que no la cubre, sobre
  valores distintos, en las mismas condiciones, son 2·k".
- **S3 (CF4; AC-CF3).** "antes del final, la cancelación se comprueba en cada lectura del cursor; el tiempo, en la
  primera lectura y cada 1.024 filas que la ejecución examina o que su ordenación mueve". "Los presupuestos no
  cambian". "Después del final, cancelar no hace nada y el tiempo no cuenta". AC-CF3 as written in the PRD (budget of
  rows examined k on an interval of at least k+1 rows, injected store error on row k+1, cancellation between rows k
  and k+1, a spill budget a sort cannot respect, a deadline, cancel after the end, dropping a cursor removes its
  spill).
- **S4 (CF5; AC-CF5).** "desaparecen la lectura por lotes, el lote y el tamaño de lote de las opciones de ejecución,
  con su intervalo de 1 a 65.536, su valor por defecto de 256 y la situación de opciones no válidas que lo
  comprobaba; no queda una forma antigua ni un periodo de transición." AC-CF5: "Dado un programa que da un tamaño de
  lote al ejecutar, o que lee el cursor por lotes, entonces no compila; y la guía de las consultas, la de los errores
  y sus ejemplos leen las filas una a una y no nombran lotes".
- **S5 (CF1, CF6; AC-CF2).** Borrowed values (the dynamic value, every value of the row, typed text, bytes, vectors and
  JSON) are usable until the next read; typed fixed-width values are the application's copies; the cursor is not used
  while a row is lent. AC-CF2: "cuando el código lee una fila, o usa un valor prestado de ella (un valor dinámico,
  también de un agregado; un texto leído por posición o con una columna preparada), después de la siguiente lectura
  del cursor, o usa el cursor mientras la fila está prestada, entonces no compila; leer la fila antes, todas las veces
  que haga falta, compila y da los mismos valores; y un número leído con la lectura tipada se usa después de avanzar y
  de soltar el cursor".
- **S6 (CF8).** "es una diferencia con la decisión 7 del documento de diseño 6 y con el cursor por lotes de los
  documentos 4, 8 y 11 y del README del diseño, como las de CU24; la ejecución lo anota en esos documentos."
- **S7 (CF9; AC-CF6).** W33–W35 read their rows one at a time, until the end of the cursor, with the same checksum.
  AC-CF6: "medidas en ciclos en Kubuntu y con N11 en Windows y Kubuntu contra el último commit con lotes, en la misma
  sesión, ninguna es más lenta que esa base según la regla de N11, y el informe de cierre dice cuánto sube su razón
  consulta/directa y si alguna llega al umbral de 0,80 de CU22".
- **S8 (closing).** Checks of `CLAUDE.md`, RDD on each work-unit commit, Codex cross review of the whole range, closing
  report.

Out of scope: the PRD's *Fuera de alcance* (several rows at once, `for` loops and iterator adapters, read-ahead, module
18 itself, the 17.2 explanation, CU22's threshold, CS12's capped execution).

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S1–S5 (core) | inline | done | `1b7c8d0b`; RDD L3 |
| T2 | S1–S5 (tests) | inline | done | `5838a20f` |
| T3 | S4, S6 (docs) | inline | done | `9bf4d905` |
| T4 | S7 | inline | done | `f5f8785c` (script); L5, L6, L7; Codex R1 (L9): protocol run, L12 to L15, its rest waived by the user |
| T5 | S8 | inline | done | RDD L3, L8, L11; Codex L9, without follow-up (L15); [closing report](queries-row-cursor-report.md) |

Route evidence: T1 is one behavior (the cursor's read) that only compiles with all its callers migrated, so it cannot
be split into parallel units; the others depend on it. No writer trigger fires.

T1: `next()` lends the cursor's one current row (`RawRow`, vacant at first); the stream, sort and aggregate stages
stop at the first row that passes; cancellation on every read, the full check on the first; `Batch`, `next_batch`,
`batch_rows`, `DEFAULT_BATCH_ROWS`, `MAX_BATCH_ROWS` and `FIRST_BATCH_RESERVE` removed; every caller migrated (test
helper and tests, bench, example, projection test, rustdoc). T2: the new tests of AC-CF1–AC-CF5 and the compile-fail
cases. T3: guides and design notes. T4: measurement against `702f69d5` (the last commit with batches).

## Log

- **L1 (user request, 2026-12-04).** «Implementalo con ODD»; to the estimate «Entre 5 y 8 horas. ¿Arranco?», «Sí».
- **L2 (T1).** `1b7c8d0b`: `Cursor::next` lends the cursor's one current `RawRow` (vacant at first) until the next
  read; the stream, sort and aggregate stages stop at the first row that passes; the first read checks the cancellation
  and the deadline, the others the cancellation only (`Control::check_cancel`), and the work keeps its checks every
  1,024 units. Removed: `Batch`, `next_batch`, `ExecuteOptions::batch_rows` and its validation, `DEFAULT_BATCH_ROWS`,
  `MAX_BATCH_ROWS`, `FIRST_BATCH_RESERVE`. Callers migrated: the test helper `rows`, ~50 call sites in the query tests
  (the batch tests rewritten: `ac_cf1_the_cursor_lends_every_row_one_at_a_time_and_then_the_end`, the three
  `a_row_read_into_the_previous_one_*`, the budget and cancellation reads by rows), the bench (`run_query`, the
  example), the projection test, the `fluent` rustdoc and the guides' examples (doctests); the invalid-options case of
  `statements.rs` uses a memory budget above its maximum instead of a batch of 0; clippy `needless_update` on
  `ExecuteOptions` with both fields removed. trybuild expectations regenerated (`a_typed_value_outlives_its_batch`
  renamed `a_typed_value_outlives_its_row`). fmt, clippy (own exit status) and `cargo test --workspace` 1539 passed, 0
  failed, 38 ignored.
- **L3 (RDD T1).** `702f69d5..1b7c8d0b`, assess high (`high_risk`), lenses risk, resilience, readability, reliability:
  approved, lineage `review-35842cb9a3613d06`, acknowledged. Advisory findings: R2-001 SUGGESTION (double negatives
  `!...is_none()` in `spill.rs`): fixed in `5838a20f`; R3-001 WARNING (AC-CF4 rows examined after each row not tested):
  fixed by `ac_cf4_the_rows_examined_after_a_row_are_those_needed_to_reach_it` in `5838a20f`; R4-001 SUGGESTION (the
  guide should say the cancellation and the deadline are also noticed every 1,024 rows inside a long read): fixed in
  `9bf4d905`.
- **L4 (T2, T3).** `5838a20f`: `tests/row_cursor.rs` (AC-CF1 in a write after its changes over every considered path,
  with the end three times and an aggregate; AC-CF2 a number outlives the row and the cursor; AC-CF3 budget, injected
  store error, cancellation between reads, deadline within 1,024 rows, cancel after the end; AC-CF4 k and 2·k rows
  examined; AC-CF5 the guides) and six compile-fail cases (row, aggregate value and prepared text after the next read,
  the cursor used while a row is lent, `batch_rows`, `next_batch`); test hooks `with_store_error_at` and
  `with_deadline_at`. AC-CF3's spill budget part is the existing
  `ac_cs6_a_spill_past_its_budget_fails_at_the_sort_and_removes_its_files`, and dropping a spilled cursor
  `ac_cu8_cancelling_or_dropping_a_spilled_cursor_removes_its_files`. No RED observed: the tests use the new API, which
  the base does not have. Suite 1548 passed, 0 failed, 38 ignored. `9bf4d905`: the guide's cancellation sentence and
  the dated annotation in design documents 4, 6, 8, 11 and the README. RDD assess of `1b7c8d0b..9bf4d905`: medium,
  `under_budget`.
- **L5 (T4, cycles).** Kubuntu, `work/runner/20261204T072434.890Z-9bf4d9052cec-run`, base `702f69d5` (`tb`) against
  `9bf4d905` (`tr`), alternated, six repetitions, query Mcycles: W34 26,859 / 27,557 / 27,022 → 24,843 / 24,302 / 24,678
  (−9.4 %, each round below the base's fastest), direct W27 13,345 to 13,713 in both; W33 30,358 / 30,886 / 30,811 →
  30,762 / 29,840 / 30,240 (−1.3 %, within the rounds' spread), direct W26 18,721 to 19,098; W35 187,177 / 186,808 →
  181,863 / 180,282 (−3.3 %), direct W32 165,315 to 167,420. Query/direct by cycles: W34 ≈ 0.50 → 0.55, W33 ≈ 0.61 →
  0.62, W35 ≈ 0.89 → 0.92. The run's N11 step failed (exit 1): `ab_loads.py` did not know that W33 and W34 start from
  W23's store and W35 from W30's; the first Windows N11 failed the same way (`tree "table" not found`). Fixed in
  `f5f8785c` (`AFTER` gains W33–W35, `LOADS` goes to W35); both N11 runs relaunched.
- **L6 (T4, Windows N11).** `work/n11-row-cursor/ab-w33-w35.md`, base `702f69d5` against `9bf4d905` (binaries built in
  the scratchpad, `--locked --release`), five rounds, 2026-12-04 07:32:11 to 07:52:41 (local): W33 1,697.7 → 1,611.7
  ns/op (1.053), W34 115.5 → 98.4 (1.174), W35 780.4 → 778.4 (1.003); no round of the branch slower than the base's
  slowest, for any load.
- **L7 (T4, Kubuntu N11).** `work/runner/20261204T073628.745Z-f5f8785c13c7-run/ab-w33-w35.md`, base `702f69d5` against
  `f5f8785c` (same production code as `9bf4d905`), five rounds: W33 970.8 → 946.0 ns/op (1.026), W34 85.1 → 72.7 (1.170),
  W35 612.5 → 592.5 (1.034); no round of the branch slower than the base's slowest. AC-CF6 holds on both machines.
- **L8 (RDD, last slice).** `1b7c8d0b..f45a0e4f` (T2, T3, the bench script and the logs), lenses reliability and
  readability: approved, lineage `review-e8373c06a73a87c7`, acknowledged. R3-001 SUGGESTION (the new hooks' `with_cell`
  does not reset its cell if the closure panics): not applied; it is the pattern of the existing hooks and only matters
  after a test has already failed, on a thread shared by tests.
- **L9 (Codex, code, round 1).** [Report](../../../docs/reviews/queries-row-cursor/2026-12-04-code.md) of
  `702f69d5..a8c721f0`, wrapper status `violation`, never an approval: `.atl/skill-registry.md` (ignored by git, watched by
  the guard) changed during the run. Read-only check: none of Codex's 86 recorded events names it; the system skills of
  `~/.codex/skills/.system` were rewritten at 08:05:35, during the run, and the registry, which Gentle AI generates
  from the installed skills, at 08:09:27; its rows are ordinary skills. Which process wrote it is not proved. Nothing
  was reverted. The user, told so, answered «Sí, sigue con la ronda de Codex». Findings, both correct: R1 (major) AC-CF6
  declared met with five rounds of W33-W35, while N11 (annotation of 2026-11-20 to the tables PRD) asks for one round of
  every load and 10 to 20 of the affected ones and of those more than 3 % apart, so L7's "AC-CF6 holds" was premature;
  R2 (major) AC-CF1's write transaction lacked the covering index, the intersection, the spilled sort, the generated
  queries and the comparison of whole rows.
- **L10 (Codex R2 and the guard).** `c50b0728`: the 10,000 generated queries also in a write that deleted, replaced and
  added rows of every table (`ac_cf1_every_alternative_of_generated_queries_is_admissible_in_a_write_after_its_changes`,
  the same oracle); the directed matrix with the covering entries and the intersection, whole rows, in the write and in
  a read after it (`ac_cf1_every_path_lends_its_rows_one_at_a_time_in_a_write_after_its_changes_and_in_a_read`); and a
  sort that spills in a changed write (`ac_cf1_a_sort_that_spills_in_a_write_lends_the_rows_after_its_changes`). They
  check behavior that was already right: no RED. fmt and clippy exit 0; suite 1550 passed, 0 failed, 38 ignored.
  `e9252cec`, asked by the user («sería conveniente añadirlo como excepción»): the Codex review wrapper no longer counts
  the generated `.atl/skill-registry.md` as a violation; RED (`violation` for `approved`), then 20 Pester tests passed.
- **L11 (RDD).** `f45a0e4f..33c6db42`, assess high, lenses risk and reliability: approved, lineage
  `review-b5113871dca6eb4a`, acknowledged. R1-001 WARNING (an edit of the registry by Codex is no longer reported, and
  Gentle AI's refresh repairs it only at the next prompt): the exception is the user's decision; left pending, with a
  possible fix, that the wrapper regenerates the registry after the run. R3-001 SUGGESTION (the guard's test detects an
  added `.atl` file, not an edited one): not applied, the guard hashes both the same way.
- **L12 (T4, N11 protocol, Kubuntu).** `work/runner/20261204T081036.186Z-a8c721f0b7cf-run`, base `702f69d5` against
  `a8c721f0` (production code of `9bf4d905`). Ten rounds (`ab-w33-w35.md`): W33 983.1 → 1,024.8 ns/op (**0.959**, slower
  than the base's slowest in 1 of 10), W34 87.7 → 74.9 (1.172, 0 of 10), W35 633.3 → 621.5 (1.019, 2 of 10). W33
  contradicts L7's five rounds (1.026) and L5's cycles (-1.3 %): not settled. One round of every load (`ab-all.md`), more
  than 3 % apart besides W33-W35: W1 0.966, W4 0.960, W5 1.392, W6 1.447, W9 1.037, W10 1.049, W19 0.962, W22 0.970, W26
  0.969, W31 0.919, W32 0.797; none runs `crate::query`. Running: 20 rounds of W26 and W33 with the base, the same
  binary again (A/A) and the branch, rotated, each round's value kept; then ten rounds of those eleven loads.
- **L13 (T4, N11 protocol, Windows).** `work/n11-row-cursor/`, base `702f69d5` against `9bf4d905`. Ten rounds
  (`ab-w33-w35-10.md`): W33 1,702.4 → 1,659.0 ns/op (1.026, slower than the base's slowest in 1 of 10), W34 114.3 → 98.9
  (1.156, 0 of 10), W35 760.6 → 774.2 (0.982, 0 of 10). One round of every load (`ab-all.md`), more than 3 % apart
  besides W33 (1.126) and W34 (1.187): W1 0.921, W2 0.944, W4 1.107, W5 1.031, W6 0.893, W7 0.892, W8 1.049, W10 0.812,
  W11 0.916, W12 0.941, W13 0.929 (measured with W12), W16 0.957, W18 0.900, W19 0.958, W20 1.069, W23 1.047, W27 1.037;
  none runs `crate::query`. Repeating those with ten rounds.
- **L14 (T4, Windows, loads apart).** `work/n11-row-cursor/ab-apart.md`, ten rounds: W1 0.966, W2 0.974, W4 0.915, W5
  1.011, W6 1.069, W7 0.949, W8 1.031, W10 0.987, W11 1.006, W12 0.983, W13 1.003, W16 0.920, W18 1.027, W19 0.991, W20
  1.005, W23 0.983, W27 0.972; rounds of the branch slower than the base's slowest: W16 3 of 10, W4, W5, W8, W18 and W27
  2, W2, W10, W12 and W23 1, the rest 0. W1, W4, W7 and W16 stay more than 3 % below the base and are loads of trees:
  running an A/A/B of them (ten rounds of the base, the same binary again and the branch, rotated).
- **L15 (T4 closed by the user).** Told what was left (the A/A/B on Windows, the loads apart on Kubuntu, Codex's follow-up
  and the report, about two hours), the user answered «Yo lo daría por cerrado, quiero avanzar»: the measurement stops
  here and the Codex follow-up is not run. Kubuntu, twenty rounds of base, the same binary (A/A) and branch, rotated
  (`work/n11-row-cursor/kubuntu-w33-aab.txt`): W33 A/A 0.994, branch **1.024**, faster than the base in 15 of 20, so L12's
  0.959 was noise; W26, whose code did not change, A/A 0.999, branch 0.969, faster in 6 of 20: not explained (the
  placement of the code in the binary is a guess). Windows, six complete rounds of ten, stopped
  (`work/n11-row-cursor/aab-rounds.tsv`): W1 A/A 1.016, branch 0.995; W4 0.995, 1.025; W7 1.023, 0.991; W16 1.024, 0.970:
  L14's losses of W1, W4 and W7 are not repeated. The ten rounds of the eleven loads apart on Kubuntu keep running
  alone and are not waited for.
