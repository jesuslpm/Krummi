# queries-row-cursor

Objective: implement the one-row cursor PRD ([queries-row-cursor.prd.md](../../docs/prd/krummi/queries/queries-row-cursor.prd.md)):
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
| T1 | S1–S5 (core) | inline | in progress | |
| T2 | S1–S5 (tests) | inline | pending | |
| T3 | S4, S6 (docs) | inline | pending | |
| T4 | S7 | inline | pending | |
| T5 | S8 | inline | pending | |

Route evidence: T1 is one behavior (the cursor's read) that only compiles with all its callers migrated, so it cannot
be split into parallel units; the others depend on it. No writer trigger fires.

T1: `next()` lends the cursor's one current row (`RawRow`, vacant at first); the stream, sort and aggregate stages
stop at the first row that passes; cancellation on every read, the full check on the first; `Batch`, `next_batch`,
`batch_rows`, `DEFAULT_BATCH_ROWS`, `MAX_BATCH_ROWS` and `FIRST_BATCH_RESERVE` removed; every caller migrated (test
helper and tests, bench, example, projection test, rustdoc). T2: the new tests of AC-CF1–AC-CF5 and the compile-fail
cases. T3: guides and design notes. T4: measurement against `702f69d5` (the last commit with batches).

## Log

- **L1 (user request, 2026-12-04).** «Implementalo con ODD»; to the estimate «Entre 5 y 8 horas. ¿Arranco?», «Sí».
