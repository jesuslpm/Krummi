# One-row cursor of the queries — PRD

**Version**: 1.0
**Date**: 2026-12-04
**Parent document**: [Single-table queries — PRD](queries-single-table.prd.en.md) (v1.0)

> English translation of [queries-row-cursor.prd.md](queries-row-cursor.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

The cursor of a query stops returning the rows **in batches** and **lends one row at a time**, like SQLite's
`sqlite3_step` or the .NET `DataReader`: each read advances to the next row and lends it; when it advances again, the
previous row can no longer be read. User: «deberíamos quitar el modelo de lotes y seguir el modelo del acceso directo
que presta una fila y la pisa con la siguiente. Una vez que pasamos a la siguiente fila la fila anterior ya no se puede
leer, como un cursor»; «lo de los lotes no deberían haber estado nunca, es como un cursor "gordo"».

**Why**: keeping a batch of rows that can all be read at the same time is what most separates query W34 from its direct
operation, W27, which lends a single row: about 42% of what the query spends in excess, according to the
[performance analysis by Codex](../../../reviews/queries-performance/2026-12-03-code.md). W34 gives 0.51 of W27 and does
not reach the 0.80 threshold of CU22 ([closing report](../../../../odd/done/queries/queries-performance-report.md)); by
K13 of the benchmark, that shortfall is dealt with in separate changes like this one. The reason batches were chosen,
that a batch cursor costs little more than a one-row cursor (design document 4), was not met in the measurement.

This PRD inherits everything from its ancestors ([queries-single-table.prd.en.md](queries-single-table.prd.en.md),
[queries.prd.en.md](queries.prd.en.md) and [krummi.prd.en.md](../krummi.prd.en.md)). It changes rules of its parent
(CU15, CU16, CU24, *Flow*, *Validations and messages*, AC-CU11 and its annotation of 2026-11-30), of the queries (the
definition of cursor, *Flow*, *Output* and the row of 17.2 of the breakdown) and of the typed read (LT1, LT4, LT6, LT8,
their criteria and *Out of scope*); all of them carry their annotation (*Annotations to other PRDs*).

### Product decisions

| ID | Decision |
|---|---|
| CF1 | **One row at a time**: each read of the cursor advances to the next row of the execution and lends it, or says that it ended. The lent row is read, column by column and as many times as needed, until the cursor's next read; from then on it can no longer be read. The application may leave a row without reading its columns. While a row is lent, the cursor is not used for anything else: describing its columns (CU9) and knowing the rows examined is done before the read or after finishing with the row. In Rust, the code that reads a row, or uses a value borrowed from it (CF6), after the cursor's next read, or that uses the cursor while the row is lent, does not compile. It replaces the batches of CU15. |
| CF2 | **End and errors** (CU15, by rows): the end is said by a read without a row; afterwards, each read says again that it ended. The errors of the execution appear in the read that advances; the read that fails lends no row, and the rows lent before were valid. After an error or a cancellation, each read fails with misuse. An error of a typed read of a column (LT4) is not an error of the execution and does not change the cursor. Dropping the cursor without reading it whole ends the execution (CS9). |
| CF3 | **No read-ahead**: to lend a row, the execution examines only the rows and the entries it needs to reach it (CU16); a sort or an aggregate first needs all of theirs, as today. The read that says it ended because the `limit` was reached examines nothing more. |
| CF4 | **Limits and cancellation** (changes CU16; user: «Cancelación en cada lectura»): before the end, cancellation is checked on each read of the cursor; the time, on the first read and every 1,024 rows that the execution examines or that its sort moves, as today, so an execution notices it at most 1,024 rows later. The budgets do not change: the one for rows examined fails at the row that exceeds it, and those for memory and spill, at the reservation that would exceed them, with the sort spilling before exceeding the memory one; when one fails, cancellation and time are checked first, with the precedence of CU16. After the end, cancelling does nothing and the time does not count, as today (CU16). Checking the time reads the clock, and doing it on every row would cost W34 about 18%. |
| CF5 | **No batches in the API**: the batch read, the batch and the batch size of the execution options disappear, with their range of 1 to 65,536, their default value of 256 and the invalid-options situation that checked it; no old form and no transition period remain. The execution document (`execution/1`) and its JSON Schema did not have it and do not change. The other execution options and their validations, in the order of CU14, stay the same. |
| CF6 | **Reading the columns**: the lent row is read as a row of a batch is read today: its number of columns, the value of a column by position as a dynamic value, all its values, and the typed read by position and with prepared columns (LT1–LT8), with the same values, the same normalization and the same classes of error. A **borrowed value** of the row can be used until the cursor's next read, instead of until the next batch read; to keep it longer, the application makes its own copy, as today. Borrowed values are the same ones that today live as long as their batch: the dynamic value of a column and all the values of the row, of any column, also of an aggregate or of what went through a spill; and, in the typed read, the text, the bytes, the vectors and the JSON, which are not copied (*Output* of 17.1). The other values of the typed read (numbers, booleans, dates, identifiers and the other fixed-size types) are copies owned by the application, as today (D11 of the root parent), and do not depend on the row or on the cursor. |
| CF7 | **What does not change**: which rows an execution gives and in what order, also with `limit` and `offset`; the columns the cursor describes (CU9); what counts as a row examined (CU16); the sort and its spill, with what they count in the memory budget; the aggregates, the unions and the intersections; the budgets and the cancellation token; the executions in a write transaction and that a cursor does not survive a change of its own transaction (CS5, CU18). |
| CF8 | **C and C# interface (module 18) and design**: the query cursor of module 18 also lends one row at a time, with these rules, and has no batch read. It is a difference from decision 7 of design document 6 and from the batch cursor of documents 4, 8 and 11 and of the design README, like those of CU24; the execution annotates it in those documents. The explanation of 17.2 gives per operator the rows, the time, the memory and the spill, without batches. |
| CF9 | **Benchmark**: W33, W34 and W35 read their rows one by one with prepared columns of their statement (LT10), up to the end of the cursor, and compute the same checksum as their reference. Their loads, their data, their quantities (also those of the reduced run), their references and the 0.80 threshold of CU22 do not change. |

*Annotation of 2026-12-05 from the queries-planner-io execution (Codex review, R2; user: «Excepción para pistas»): CF3 allows a slow scan through an index to read up to 64 entries ahead of its row only to ask the system for the pages of its next rows. Those entries do not count among the examined ones (CU16) and are not lent; if a damaged page is among them, it is ignored, and the execution fails only if it reaches that row. A write looks at nothing ahead.*

### Starting state

Verified on 2026-12-04 in the code and in the documents:

| Aspect | Situation |
|---|---|
| Cursor | It returns the rows in batches: each read gives a batch of up to the requested size, which is read whole until the next read; an empty batch is the end (CU15). It describes its columns and counts the rows examined. |
| Batch size | A Rust execution option, from 1 to 65,536 and 256 by default; outside the range it fails with invalid options («a batch of N rows is outside 1 to 65536»). It is not in `execution/1` or in its JSON Schema. The errors guide documents it. |
| Errors and end | The read that fails returns no rows; after an error or a cancellation, misuse («the cursor failed or was cancelled»); after the end, empty batches. |
| Limits and cancellation | They are checked at the start of each batch and every 1,024 units of work (CU16). The rows of a batch do not count in the memory budget; the sort and the keys of the unions and intersections do. |
| Typed read | The values of a row of a batch live as long as their batch; a compile test checks that a value used after the next read does not compile (AC-LT3). |
| Consumers | The Rust API, the queries guide (with its examples, which run as tests), the errors guide, the queries tests, the benchmark (W33–W35) and the measurement example. The C and C# interface and the explanation of 17.2 do not exist yet. |
| Design | Documents 4, 6, 8 and 11 and the design README describe the batch cursor; document 6 says that its first draft proposed one row per call and that the batch cursor of document 4 won. |
| Measurement | Query/direct ratio in Kubuntu cycles, at the close of the query performance improvement: W33 ≈ 0.62, W34 ≈ 0.51 and W35 ≈ 0.89. |

## Actors

- **Integrating developer**: reads the rows of their queries one by one.
- **Maintainer**: runs loads W33 to W35 and the measurement of CS14.

## Flow

1. The application prepares and executes a query as today (CU14, CU16), without a batch size.
2. It reads the cursor: each read lends it the next row, which it reads column by column (CF1, CF6).
3. When a read gives no row, the execution ended; if it fails, it corrects or retries (CF2).
4. If needed, it cancels from another thread; the next read notices it (CF4).

## Validations and messages

Those of the ancestors apply, with this change:

| Situation | Rule | Message |
|---|---|---|
| A batch size outside 1 to 65,536 | It disappears: there is no batch size anymore (CF5) | — |
| Reading a row, or using a value borrowed from it, after the cursor's next read; using the cursor while a row is lent | It does not compile (CF1, CF6) | The compiler's |
| Reading the cursor after an error or a cancellation | Misuse, as today (CF2) | «the cursor failed or was cancelled» |

## Output

The module writes nothing on screen. Reading the rows of a query, in Rust, with prepared columns of its statement (LT5)
and by position (LT3):

```rust
let id = statement.column::<Ulid>(0)?;
let mut cursor = statement.execute(&tx, &args, ExecuteOptions::default())?;
while let Some(row) = cursor.next()? {
    let id = row.get(&id).expect("not null");
    let total = row.get::<Option<Decimal>>(1)?;
    // `row` and the values borrowed from it are usable until the next `cursor.next()`;
    // `id` and `total` are the application's own copies.
}
```

The names of the operations are indicative (*Left to the implementation*). The values follow *Output* of 17.1: without
a copy those of `string`, `bytes`, vector and JSON read from a row, and in the execution's own copy those of the keys of
the index entries, the aggregates and what went through a spill; borrowed values are used until the cursor's next read
(CF6).

## Reuse

- The executions, their row sources, the sort, the aggregates, the unions and the intersections, which already produce
  one row at a time.
- The reading of the columns of a row of the cursor and the typed read (LT1–LT8).
- The single-row borrow already used by the direct reads of the tables (W27).

## Out of scope

- Reading several rows at once, or keeping a whole row in an own copy with a single operation.
- Traversing the cursor with Rust's `for` loop or with iterator adapters.
- That the engine reads rows ahead of time or keeps them in an internal buffer (CF3 prevents it).
- The C and C# interface itself (module 18): this PRD only fixes the form of its cursor (CF8).
- The explanation of 17.2 itself: this PRD only removes the batches from what it will give (CF8).
- Changing the 0.80 threshold of CU22 or the loads of the benchmark.
- The execution bounded to a number of rows of CS12, which belongs to 17.2.

## Left to the implementation

- The names of the operations of the cursor and of its row.
- How the code of CF1 is made not to compile.

## Acceptance criteria

Those of the ancestors apply, with rows in place of batches (*Annotations to other PRDs*). This PRD adds these:

1. **AC-CF1** — Given the 10,000 generated queries of AC-CS1 (CU23) and, in addition, queries by the primary key, by an
   index, by an index that covers them, by a union and an intersection of indexes, by a full scan, with `limit` and
   `offset`, with an in-memory sort and one spilled to disk and with aggregates, in a read transaction and in a write
   one after writing to the table, when they are read row by row, then their result is admissible against their
   reference with the rule of AC-CS1 and CS7, and, in the queries whose result is determined (with a total sort), it
   gives the same rows, in the same order and with the same values; and after the end each read says again that it
   ended (CF1, CF2, CF7).
2. **AC-CF2** — Given a cursor, when the code reads a row, or uses a value borrowed from it (a dynamic value, also of
   an aggregate; a text read by position or with a prepared column), after the cursor's next read, or uses the cursor
   while the row is lent, then it does not compile; reading the row before, as many times as needed, compiles and
   gives the same values; and a number read with the typed read is used after advancing and after dropping the cursor
   (CF1, CF6).
3. **AC-CF3** — Given a query by a range of the primary key without a residual filter, `limit` or `offset`, over a
   range with at least k+1 rows, when its budget of rows examined is k, a store error is injected when reading row
   k+1 or the token is cancelled between the reads of rows k and k+1, then the previous k rows were read with their
   values, read k+1 fails (limit exceeded, the store error or cancelled) without lending a row, and each later read
   fails with misuse; with a spill budget that a sort cannot respect, the execution fails with limit exceeded and
   lends no row; with a time that expires during the read, the read that fails is at most 1,024 rows examined after
   the expiry; cancelling after the end changes nothing; and dropping a cursor without reading it whole deletes its
   spill (CF2, CF4).
4. **AC-CF4** — Given a query by a range of the primary key without a residual filter or `offset`, with `limit` n,
   over a range with at least n rows, when one finishes with its row k (1 ≤ k ≤ n) and before the next read the rows
   examined are read, then they are k; and after the read that says it ended, n. Through an index that does not
   cover it, over distinct values, in the same conditions, they are 2·k (CF3).
5. **AC-CF5** — Given a program that gives a batch size when executing, or that reads the cursor in batches, then it
   does not compile; and the queries guide, the errors guide and their examples read the rows one by one and do not
   name batches (CF5).
6. **AC-CF6** — Given W33, W34 and W35, when they run, then they give the same checksum as their reference; and
   measured in cycles in Kubuntu and with N11 in Windows and Kubuntu against the last commit with batches, in the same
   session, none is slower than that base according to the rule of N11, and the closing report says how much its
   query/direct ratio rises and whether any reaches the 0.80 threshold of CU22 (CF9; K13 if it still does not reach it).

## Annotations to other PRDs

This PRD changes rules of earlier documents, which carry the annotation of 2026-12-04 (in their translations too):

- Single-table queries, CU15: the cursor lends one row at a time (CF1, CF2). CU16: without a batch size, and the
  cancellation is checked on each read (CF4, CF5). CU24: the differences with the design from CF8. *Flow*, step 4, and
  *Validations and messages*: without batches or batch size. AC-CU11: it is read row by row, without the batches of 1,
  256 and 65,536 or the sizes 0 and 65,537 (AC-CF1, AC-CF3, AC-CF5). Its annotation of 2026-11-30: the rows that are
  read as Rust types are those the cursor lends.
- Queries, definition of cursor, *Flow*, step 3, and *Output*: the application reads the cursor row by row (CF1). Row
  of 17.2 of the breakdown: the explanation gives no batches per operator (CF8).
- Typed read, LT1, LT4, LT6 and LT8: «a row of a batch of the cursor» becomes «the row the cursor lends», «the batch»
  and «the following batches» become «the cursor» and «the following rows», and a value lives until the cursor's next
  read (CF6). AC-LT3: a value used after the cursor's next read does not compile. AC-LT4: «Given a batch» becomes
  «Given a row of the cursor», and «the following batches» becomes «the following rows». AC-LT7: «its batches» becomes
  «its rows». *Out of scope*: «a whole column of a batch» becomes «a whole column of several rows».

## References

- Parent: [queries-single-table.prd.en.md](queries-single-table.prd.en.md) v1.0 (CU9, CU14, CU15, CU16, CU18, CU22,
  CU23, CU24, AC-CU11); [queries.prd.en.md](queries.prd.en.md) v1.0 (CS5, CS9, CS12, CS14, 17.2); root:
  [krummi.prd.en.md](../krummi.prd.en.md)
- Typed read: [queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md) (LT1–LT10)
- Benchmark: [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md) (K13); N11 of the tables
- Measurement: [analysis by Codex](../../../reviews/queries-performance/2026-12-03-code.md),
  [closing report of queries-performance](../../../../odd/done/queries/queries-performance-report.md)
- Design: [docs/design/tables/](../../../design/tables/README.md) documents 4, 6, 8 and 11
