# Typed reads of the rows of queries and projections — PRD

**Version**: 1.0
**Date**: 2026-11-30
**Parent document**: [Single-table queries — PRD](queries-single-table.prd.en.md) (v1.0)

> English translation of [queries-typed-rows.prd.md](queries-typed-rows.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

Read each column of a row of a query result **as a Rust type**, as the .NET `DataReader` does with `GetInt32`, and do
it with the same API on the rows read with a projection. There are two ways to read, the same on both surfaces: by the
position of the column, asking for the type in each read, like `row.get::<i64>(at)`; or with a **prepared column**
that fixes the position and the type once, which is what projections already have (PY2, PY3). User: «la api idiomática
algo como row.get::<i64>(at)»; «projection debería tener el mismo api para leer las columnas»; «Las dos en las dos».

**Why**: today a row of a query gives its columns only as a dynamic value, which the application has to examine. It is
half of what separates query W34 from its direct operation, W27, which reads with prepared columns of a projection.
W33 and W34 do not reach the 0.80 threshold of CU22: they give 0.605 and 0.375
([closing report of the query optimization](../../../../odd/done/queries/queries-optimization-report.md)).

This PRD inherits everything from its ancestors ([queries-single-table.prd.en.md](queries-single-table.prd.en.md),
[queries.prd.en.md](queries.prd.en.md) and [krummi.prd.en.md](../krummi.prd.en.md)). It changes the rules of
[tables-projection.prd.en.md](../tables/tables-projection.prd.en.md) that gave no read by position inside a projection
(PY2, PY3), how loads W33 to W35 read their rows (CU22, PY7) and adds misuse situations; all of them carry their
annotation (*Annotations to other PRDs*).

### Product decisions

| ID | Decision |
|---|---|
| LT1 | **Two ways, two surfaces**: a row of a cursor batch (CU15) and a row tied to a projection (PY3) read each column in both ways: **by position** (LT3, LT4) and **with a prepared column** (LT5 for queries; PY2 and PY3, unchanged, for projections). The position starts at 0: in a query, that of the result columns in the order the cursor describes (CU9); in a projection, that of its list (PY1), which is not that of the schema. In a query all its rows are valid: those of the table, those of the entries of an index, those that went through a sort, in memory or spilled, and the row of the aggregates; in a projection, all those of PY3 and its annotation of IX8. |
| LT2 | **Types**: those of the prepared columns of projections (PY2 and its annotations, also JS5). The **type of the column** is asked for: in a query, the one the cursor describes (CU9), which in an aggregate is that of CU12; in a projection, that of its column of the table. The only exception is that of PY2: a `string` column is also read as its bytes, with `T` and with `Option<T>`, in both ways, and that is not a different type in LT4 or in LT5; a JSON column is read only as JSON (JS5). There are no conversions: an `i32` column is not read as `i64`, nor a number as text. |
| LT3 | **By position, the null in the type** (user: «Nulo en el tipo»): asking for a type `T` gives the value and, if in that row the value is null, fails (LT4); asking for `Option<T>` gives `Some` with the value or `None` if it is null, also on a column that does not admit nulls. |
| LT4 | **Errors of the read by position** (user: «Error, uso incorrecto»; «Datos aparte, como D8»): reading a column by position returns a result that can fail with the class **misuse**, with the first of these situations, in this order: (1) a position outside the columns, with `T` or with `Option<T>`; (2) a type, with `Option` or without it, that is not that of the column, also if the value is null in that row; (3) a null value read with a `T` without `Option`. The error carries as separate data, besides its message (D8): in (1), the position and the number of columns; in (2) and (3), the column (its name in the result, also the `as` of an aggregate; in a projection, that of the column of the table), the type asked for and what was found (the type of the column in (2), null in (3)). It does not change the row, the batch, the cursor or the transaction, also in a write: it is a public validation error, like those of B7, and not an internal misuse of T11; it is not the read of a batch of CU15 that fails, so afterwards the other columns and the following batches are read as before. The read by position has no prepare step, so it does not use the classes or the panics of the prepared columns of PY2, which remain unchanged. |
| LT5 | **Prepared columns of a query** (user: «De la sentencia»): they are obtained from the prepared statement, once, by position and type. Obtaining one fails with **misuse** (user: «Uso incorrecto»), with the data of LT4 (1) or (2), if the position is outside the columns of the result or the type is not that of the column; unlike PY2, which gives different schema and a panic, because the type of each column of the result is fixed in the statement and asking for another is a failure of the program. Reading a row with it gives its value or null, like a prepared column of a projection (PY3). It serves for the rows of any statement whose result has the same columns, with the same names, types and order, as the statement it was obtained from (user: «Mismo resultado»): the same document prepared again or in another transaction, in any thread. Two types are the same when their parameters are too (precision and scale of a `decimal`, element and dimension of a vector, order of a `uuid`, collation of a `string`); that the column admits nulls does not count. The result of a statement is the one the statement describes, like the cursor (CU9): that of its binding when preparing, or that of the last execution that bound it again (CS5, CU14). Reading with it a row of a statement with another result ends with a normal panic of the thread, like reading with a prepared column of another projection (PY3); also one of its own statement when, on binding again (CS5), its result changed, like a query without `project` whose table gained a column: it has to be obtained again from the statement, after the execution that bound it again, like a projection after a schema change (PY4). A prepared column does not count as a live statement for closing the store (CU13). |
| LT6 | **Values and borrows**: reading a column, in any way, gives the same value, with the same normalization (N4, E7) and the same borrows and lifetimes as today: in a query, those of reading it as a dynamic value (*Output* of 17.1, with IX8 and JS5), which lives at most as long as its batch; in a projection, those of its prepared column (PY3). Reading a column does not consume it: reading it again, in any valid way, gives the same value. |
| LT7 | **Content of the row**: the typed read follows PY6 (L1, L2), also on the entries of the indexes (IX8): it does not check the content of the row. |
| LT8 | **No effect on the execution**: reading columns, in any way, does not change the rows examined, the budgets or the state of the cursor (CU15, CU16). |
| LT9 | **What already exists**: reading a column of a query as a dynamic value, reading all the values of a row, the number of columns, the prepared columns of projections and the reads of columns of rows by name or position of the schema (E11) remain as today. **Annotation (2026-11-30, user decision after R1 of the Codex code review):** the read with a prepared column of a projection keeps the same call without the written type (`row.get(&column)`), the same values and the same rules; since the same operation also reads by position (LT1, *Output*), the call with the written type (`row.get::<T>(&column)`) and the one that passes a reference to the column's reference (the latter, superseded by the annotation of 2026-12-01) no longer compile. It is an exception to "remain as today" only in those two ways of writing the call. **Annotation (2026-12-01, user decision after the fourth round of the Codex code review):** the call that passes a reference to the column's reference compiles again, also through other pointers to the column; the one that passes the same mutable reference to the column again without reborrowing it no longer compiles (`row.get(column)` twice with `column` a mutable reference; written `row.get(&*column)`). The two forms of the exception are the call with the written type and that one. |
| LT10 | **Benchmark** (user: «Sí, con lectura tipada»): W33, W34 and W35 read each column of each row with a prepared column of their statement, and compute the same checksum as their reference, with the same columns. The prepared columns are obtained with the statement, outside the time measured as it (CU22); unlike W26 and W27, which prepare their projection inside the measured time (PY7). The loads, their data, their references and the 0.80 threshold do not change; no variant that reads dynamic values remains. |

*Annotation of 2026-12-04 from the one-row cursor ([queries-row-cursor.prd.md](queries-row-cursor.prd.md); Spanish original): LT1, LT4, LT6 and LT8: «a row of a
batch of the cursor» becomes «the row the cursor lends», «the batch» and «the following batches» become «the cursor»
and «the following rows», and a borrowed value lives until the cursor's next read (CF6). AC-LT3: a value used after
the cursor's next read does not compile. AC-LT4: «Given a batch» becomes «Given a row of the cursor», and «the
following batches» becomes «the following rows». AC-LT7: «its batches» becomes «its rows». *Out of scope*: «a whole
column of a batch» becomes «a whole column of several rows».*

### Starting state

Verified on 2026-11-30 in the code:

| Aspect | Situation |
|---|---|
| Rows of a query | Each row of a batch gives the value of a column by its position as a **dynamic value**, a value that says its own type and that the application examines to extract the datum (nothing if the position is outside); it also gives all its values and its number of columns. There is no typed read or prepared columns. |
| Result columns | The statement and the cursor describe them with their name, their type, whether they admit nulls and their collation (CU9). |
| Projections | They read their rows only with prepared columns, which give the value or null; they do not read by position (PY2). |
| Rows of the table | They are also read column by column, by the name or the position of the schema (E11). |
| Measurement | Query/direct ratio in Kubuntu cycles, at `ccb401bf`: W33 0.605, W34 0.375 and W35 0.853. W33 to W35 read their rows as dynamic values. |

## Actors

- **Integrating developer**: reads the rows of their queries and projections with the type of each column.
- **Maintainer**: runs loads W33 to W35 and the measurement of CS14.

## Flow

1. The application prepares a query and, if it wants, obtains from the statement a prepared column for each column it
   is going to read (LT5); or prepares a projection and its prepared columns, as today (PY1, PY2).
2. It executes the query, or reads and traverses rows, as today (CU14, E11, E12).
3. In each row it reads each column with its prepared column, or by position with `T` or `Option<T>` (LT1–LT3).
4. A misuse error tells it the column and the type; it fixes the program (LT4).

## Validations and messages

Those of the ancestors apply. This PRD adds these, of the library only:

| Situation | Error class |
|---|---|
| Reading by position a position outside the columns | Misuse, with the position and the number of columns (LT4) |
| Reading by position with a type that is not that of the column | Misuse, with the column, the type asked for and that of the column (LT4) |
| Reading by position a null value with a type without `Option` | Misuse, with the column, the type asked for and null (LT4) |
| Obtaining from a statement a prepared column with a position outside the result or a type that is not that of the column | Misuse, with the data of LT4 (LT5) |
| Reading with a prepared column of a statement a row of a statement with another result | Normal panic of the thread, not an error (LT5) |

None of them changes the row, the cursor, the statement or the transaction (LT4). The validations of the prepared
columns of projections do not change (PY2, PY3).

## Output

The module writes nothing on screen. With the columns `id` (`ulid`), `name` (`string`, admits nulls) and `total`
(`decimal(12, 2)`), by position, in a query or in a projection:

```rust
let id = row.get::<Ulid>(0)?;                 // el valor; error si es nulo
let name = row.get::<Option<Text>>(1)?;       // None si es nulo; el texto, sin copia
```

And with a prepared column of the statement, in a query:

```rust
let total = statement.column::<Decimal>(2)?;  // una vez
let value = row.get(&total);                  // Some(valor) o None
```

Reading `name` with `get::<Text>(1)` in a row where it is null fails with misuse, with the column `name`, the type
asked for and null as data, and a message like `column name is null, read as string`; `get::<i64>(2)` fails with the
column `total`, the type asked for and `decimal(12, 2)`. The exact text is fixed by the implementation (D8). The reads
that already exist do not change their output (LT9). The benchmark report does not change its form.

## Reuse

- The prepared columns of projections: their types, their values, their borrows and their rules (PY2, PY3, PY6).
- The description of the result columns (CU9) and the types of the aggregates (CU12).
- The misuse class and the data of the errors (D8).
- Loads W33 to W35, their checksum and the measurement of CS14 (CU22).

## Out of scope

- Reading a column, or obtaining a prepared column, by its name instead of its position.
- Conversions between types when reading (from `i32` to `i64`, from number to text, from text to number).
- Reading a whole row at once into a tuple or a structure, or a whole column of a batch.
- Prepared columns with the null in the type: they read the value or null, like PY3.
- Prepared columns of a query obtained from the cursor instead of the statement.
- Removing or changing the read as a dynamic value, the prepared columns of projections and the reads of E11
  (LT9), except the two ways of writing the call that LT9 annotates.
- The typed read of rows read or traversed without projection (E11), of the entries of an index read by the
  application (IX8) and of the values outside the rows of the cursor and the rows tied to a projection: the
  explanation (17.2), the JSON documents, the command line (module 12), the C interface and the C# binding (module 18).
- Reading without copy the key columns of the entries of the indexes, the aggregates or what was spilled.
- The rest of the difference of W33 with W26, which is the fixed cost of each execution.

## Left to the implementation

- The names of the types and the methods in Rust, which follow Rust conventions (D8): the examples of
  *Output* are the form, not the names; the English text of the messages and how the types are written in the data
  of the errors.
- Whether the parameters of the type (precision and scale of a `decimal`, element and dimension of a vector, order of a
  `uuid`) count when asking for it, with the same convention as the prepared columns of projections (PY2).
- Whether using a prepared column of a statement with a row of a projection, or the other way round, does not compile
  or ends with a panic; it never gives a value.
- How each kind of row reaches the typed value, as long as it gives the values of LT6 and does not change what LT8
  says.
- When the type asked for by position is checked, as long as it fails as LT4 says.
- How the tests check that W33 to W35 read with prepared columns: it is a test hook, not a contract.

## Acceptance criteria

Those of the ancestors apply; those of 17.1 and those of projections keep passing unchanged (LT9). This PRD adds
these.

1. **AC-LT1** — Given a table with a column outside the key of each type of LT2, one that admits nulls and one that
   does not of each, and a key with columns of the types the key admits (E5, JS1), with null and non-null values,
   binary `string`, `ci` and `ci_ai`, `uuid` in both orders, `decimal` of several precisions and scales and rows
   stored with an earlier version of the schema (N3), in a read transaction and in a write one that changed rows, when
   a query without `project` reads it whole and a projection with the columns in another order than the schema reads
   its rows, also through an index, and each column is read by position with `T` where the value is not null, with
   `Option<T>` in all the rows and with a prepared column, then each value is the one given by reading it as a dynamic
   value in the query, and with its prepared column (PY3) in the projection, `None` where it is null, and each `string`
   is also read as its bytes (LT1–LT3, LT5, LT6).
2. **AC-LT2** — Given that table, when the query reads its rows through an index that covers it, with included
   columns, through a sort in memory and one that spills to disk, and with `count`, `sum`, `avg`, `min` and `max` (also
   over zero rows), then each column is read in both ways with the type the cursor describes and gives the dynamic
   value of that row; `Option<u64>` over `count` gives `Some` (LT1, LT2, LT6).
3. **AC-LT3** — Given a row of the table and an index entry with included columns, with text, bytes, a vector and
   JSON, when they are read in both ways and again, then the text and the bytes of the row of the table and of the
   included columns of the entry point to the same memory as reading them as a dynamic value; those of the key of the
   entry, of an aggregate and of what was spilled are equal to those of the dynamic value and do not point to the
   page; a value of a query does not compile if it is used after its batch; and a copied row of a projection gives
   its values in a copy that lives longer than it (LT6).
4. **AC-LT4** — Given a batch and a row tied to a projection, when a position equal to the number of columns is read
   by position (with `T` and with `Option<T>`), each column with a type of another class (also an `i32` as `i64`, a
   JSON as text and a `bytes` as text), with `T` and with `Option` of another type over a null value, and a null
   value with `T`, then each read fails with misuse, the one that corresponds by the order of LT4, with the position
   and the number of columns in (1), the name of the column, the type asked for and that of the column in (2), and the
   name of the column and null as what was found in (3); a `string` read as its bytes does not fail; and afterwards
   the other columns of that row and the following batches are read correctly, and the transaction, also a write,
   commits (LT4).
5. **AC-LT5** — Given a statement without `project`, another with `project` and `bind` and another with aggregates,
   when a prepared column is obtained with a position outside the result and with another type, then it fails with
   misuse and the data of LT4; when it is obtained correctly, then it reads the rows of two executions of its
   statement and of the same query prepared again in another transaction, and the transaction commits; and when a row
   of a statement with another result is read with it (another column, another order or another `decimal` at a
   position), or, in the statement without `project`, a row of the execution that bound it again after its table
   gained a column, then it ends with a panic (LT5).
6. **AC-LT6** — Given a malformed row with a text that is not UTF-8, when it is read as text in any way, then it ends
   with a panic, and read as its bytes it returns them as they are (LT7).
7. **AC-LT7** — Given an execution, when all the columns of all its rows are read in both ways, then its rows
   examined, its batches and its end are the same as without reading them (LT8).
8. **AC-LT8** — Given W33, W34 and W35 in the reduced run of the benchmark, then they read with prepared columns and
   their checksum is that of their reference; their measurement with the rule of N11, in Windows and in Linux, shows
   no regression in W1 to W32, and the closing report gives their ratios before and after; the 0.80 threshold is not
   a condition for closing (K13) (LT10, CS14).

## Annotations to other PRDs

This PRD makes precise rules of earlier documents, which carry the annotation of 2026-11-30 (in their translations too):

- Projections, PY2, PY3, *Validations and messages* and *Out of scope* («No hay lectura por posición dentro de la
  proyección»; «se lee columna a columna con las columnas preparadas»; «Leer por posición dentro de la proyección, sin
  columnas preparadas»): a row tied to a projection is also read by position, with the null in the type and the misuse
  errors of LT3 and LT4; the prepared columns do not change.
- Projections, PY7, and benchmark, K7: W33 to W35 read their rows with prepared columns of their statement, obtained
  outside the time measured with the statement (LT10).
- Single-table queries, CU15 and *Output*: the rows of a batch are also read as Rust types, by position or with
  prepared columns of the statement (LT1–LT6).
- Single-table queries, *Validations and messages*: the misuse situations of this PRD (LT4, LT5).
- Single-table queries, CU22: W33 to W35 read their rows with prepared columns of their statement (LT10).
- Single-table queries, CU9: the statement also describes the columns of its result, like the cursor, with the result
  of its last binding (LT5).
- Trees, B7, and transactions, T11: the misuses of the typed read are public validation errors, which do not
  invalidate the transaction (LT4, LT5).

## References

- Parent: [queries-single-table.prd.en.md](queries-single-table.prd.en.md) v1.0 (CU9, CU12, CU13, CU15, CU16, CU22,
  *Output*); [queries.prd.en.md](queries.prd.en.md) v1.0 (CS5, CS14); root: [krummi.prd.en.md](../krummi.prd.en.md) (D8)
- Tables: [tables.prd.en.md](../tables/tables.prd.en.md) (N3, N4),
  [tables-schema.prd.en.md](../tables/tables-schema.prd.en.md) (E5, E7, E11),
  [tables-row-reads.prd.en.md](../tables/tables-row-reads.prd.en.md) (L1, L2),
  [tables-projection.prd.en.md](../tables/tables-projection.prd.en.md) (PY1–PY7),
  [tables-indexes.prd.en.md](../tables/tables-indexes.prd.en.md) (IX8),
  [tables-json.prd.en.md](../tables/tables-json.prd.en.md) (JS1, JS5)
- Trees: [trees.prd.en.md](../trees/trees.prd.en.md) (B7); transactions:
  [transactions.prd.en.md](../transactions/transactions.prd.en.md) (T11)
- Benchmark: [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md) (K7, K13)
- Measurement: [queries-optimization-report.md](../../../../odd/done/queries/queries-optimization-report.md) and the
  analysis by Codex [2026-11-30-code.md](../../../reviews/queries-optimization/2026-11-30-code.md)
