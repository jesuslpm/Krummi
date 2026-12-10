# Plans and explanation of the queries — PRD

**Version**: 1.2
**Date**: 2026-12-07
**Parent document**: [Krummi Queries — PRD](queries.prd.en.md) (v1.0)

> English translation of [queries-plans-explain.prd.md](queries-plans-explain.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

Build **17.2, plans and explanation**, the second child PRD of the [split of the queries](queries.prd.en.md#split-into-child-prds):
an application sees how Krummi executes a query, with the estimates and, if it executes it, what really happened in
each operator; it can save that plan, change it and prepare it as a statement; an agent or a tool executes a statement
bounded to some rows and compares its result with that of a reference query; and the application reads how much each
index is used and receives the record of each execution. It is what whoever tunes queries needs, by hand or with an
agent, and the basis of the profile of 17.13.

This PRD inherits everything from its ancestors ([queries.prd.en.md](queries.prd.en.md),
[krummi.prd.en.md](../krummi.prd.en.md)) and what its earlier siblings fixed
([queries-single-table.prd.en.md](queries-single-table.prd.en.md),
[queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md),
[queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md)), and fixes what the *Fixes* cell of 17.2 assigns to it.
The technical starting state is design documents 4, 8, 10, 11 and 15
([README](../../../design/tables/README.md)); where they differ, 11 wins, except where this PRD declares otherwise
(PE24). What changes or refines earlier rules is annotated (see
[Annotations to other PRDs](#annotations-to-other-prds)).

### Product decisions

| ID | Decision |
|---|---|
| PE1 | **Surface**: in Rust. Preparing accepts a plan document (`plan/1`) as well as a query one, and the resulting statement is executed, cancelled and read through its cursor like that of a query (CU14–CU18, CF1–CF9). Preparing a plan does not plan or wait for a sampling. New functions: the **explanation** of a statement (PE9), its **text form** (PE14), the **bounded execution** (PE15), the **comparison** (PE16), the store's **usage counters** (PE18) and the **execution receiver** (PE20). There is no fluent API to write plans. |
| PE2 | **Plan document** (`plan/1`, CS3, CS6): an object with `krummi`, `refs`, `params` (the declarations of CU5, with their rules) and `root` (the root operator). `refs` is mandatory and is a list with exactly one table in 17.2: `{"table", "id", "schema_state", "schema_version", "columns", "indexes"}`, with the name of the table, its identity, its schema state mark, its schema version (an integer), `columns`, `{<name>: <identity>}` with exactly the columns of the table that its scans and lookups read (their `cols`) plus those of the primary key and those of the key of each index it uses (the names that an `aggregate` creates are not columns of the table and do not go in `refs`), and `indexes`, `{<name>: <identity>}` with exactly the indexes it uses, empty if it uses none; identities and marks in the form of `bind` (CU5), and `columns` and `indexes` in the order of the bytes of their names. A plan carries no estimates or metrics (CS6): `est_rows`, `est_cost` or any member that is not in PE3 is an unknown member. |
| PE3 | **Operators** (document 8, in `snake_case` by §2.1 of 11), each one an object with `op`, its members and `input` (one operator) or `inputs` (a list of two or more) at the end: **`table_scan`** (`table`, `ranges`, `dir`, `cols`) reads the table by its primary key; **`index_scan`** (`index`, `ranges`, `dir`, `cols`) reads the entries of an index; **`key_lookup`** (`table`, `cols`, `input`) reads, for each row of its input, the row of the table with its primary key; **`filter`** (`predicate`, `input`), with the expressions of CU3; **`project`** (`columns`, `input`), **`sort`** (`keys`, `input`), **`limit`** (`count`, `offset`, `input`) and **`aggregate`** (`aggregates`, `input`), as in the query (CU2, CU9–CU12); **`top_k`** (`keys`, `k`, `offset`, `input`) sorts by `keys` and leaves, after skipping `offset` rows, the next `k`, with ties broken by the primary key in ascending order; a `k` of 0 gives an empty result; `k` and `offset` have no ceiling, and past the memory budget `top_k` spills to disk like `sort` (CU17). User: «sin techo para k ni para offset. Si tiene que ordenar porque no hay índice y se supera el límite de memoria se hace ordenación externa o spill»; **`key_union`** and **`key_intersect`** (`inputs`) give the primary keys that any of their inputs gives, or all of them, once each and in ascending order of the key. `k` and `offset` of `top_k` are `u64` parameters, and `offset` is optional and missing as zero. `dir` is `"forward"` or `"backward"`: the direction of the traversal in the order of the entries of N5. `cols` is the list of columns that the scan or lookup gives, without repeats, in that order; it can be empty in `table_scan` and `index_scan`, not in `key_lookup`. All the members are mandatory except `offset` of `top_k` and those the query already has optional (`count` or `offset` of `limit`, `desc` and `nulls` of the order keys), which are missing as in CU2 and CU10. A sum of `k` and `offset` that exceeds `u64` is not an error (CU11). `key_union` and `key_intersect` spill to disk, like `sort`, past the memory budget. `table` and `index` are names of `refs`. The reserved names of document 8 (`hash_join`, `group_by`, …) and any other are unknown operations. |
| PE4 | **Composition**: a plan is a free tree of those operators. `table_scan` and `index_scan` are leaves; `key_union` and `key_intersect` have two or more inputs; the others, one. Any operator can be the input of any other that has an input, as long as its input gives the columns it uses (PE5): for example, a `filter` over an `aggregate` filters its single row, and a `limit` under a `sort` sorts only the rows it let through. No operator of 17.2 demands an order from its input. A root without columns is valid: its result has rows without columns. User: «Árbol libre (Recomendado)». The plan document is a transport format, not the internal representation of the plan: Krummi can execute a plan however it wants, as long as it gives the result, the errors and the diagnostics that this PRD fixes. Common forms are executed with **specialized paths**, and the general executor is left for the others: at least those that already exist (the lookup by the whole primary key with `eq` or `in`, and the fixed-stage cursor of 17.1 over a scan, a lookup, a union or an intersection), which a plan of the same form uses just like a query; which other forms are specialized is decided by measurements. User: «quisiera que hubiera caminos especializados, generalizar suele dar malos resultados de rendimiento». User: «el JSON que describe el plan no tiene por qué ser la representación interna del plan, es sólo un formato de transporte». |
| PE5 | **Columns of each operator** (document 8, and CU9 for those of the result): `table_scan` gives its `cols`, from among the columns of the table; `index_scan`, its `cols`, from among the columns of the index key, its included ones and those of the primary key; `key_lookup`, its `cols`, from among those of the table, in the order of `cols` and with the rows in the order of its input; `filter`, `sort` and `limit`, those of their input; `project`, its `columns`; `aggregate`, its aggregates with the `as` names and the types of CU12; `top_k`, its order keys, in their order, and then the columns of the primary key that are not keys, in the order of the key; `key_union` and `key_intersect`, those of the primary key, in its order. Each column that an operator uses (in `predicate`, `keys`, `columns`, `aggregates`) must be given by its input; the input of `key_lookup` and of `top_k`, and each input of `key_union` and `key_intersect`, must give all the columns of the primary key. Each operator resolves the names it uses among the columns its input gives, not in the catalog: an `as` of an `aggregate` is a new column, with the type of CU12, even if it is named like one of the table. The columns of the primary key that `key_lookup`, `top_k`, `key_union` and `key_intersect` require must come from the table, through operators that let the columns of their input pass; a column of an `aggregate` with the same name and type is not the key, and the plan fails with `missing_key`. This way a plan never gives an invented key to a lookup by key (CS6). |
| PE6 | **Ranges**: `ranges` is a non-empty list; each range is `{"eq": [...], "lower": [...], "upper": [...]}`, the three optional but none empty. `eq` fixes the first columns of the key (that of the index followed by the primary key, or the primary key in `table_scan`), one per element: `{"param": i}` of a parameter of the type of the column, `{"param": i}` of a list parameter of that type, or `{"is_null": true}`, which asks for the nulls. The values that `eq` fixes are the **points** of the range: one if there are no lists; with lists, each value of the list or, with several, each combination of their values (with an index on `country` and `status`, `country` in `[ES, FR]` and `status` in `[A, B, C]` are six points), and the range is read at each point. `lower` and `upper` bound the column following those of `eq` by its value, also in a descending column (`lower` is the bound of the smaller values): each one is a list of `{"value": {"param": i}, "inclusive": bool}`, both members mandatory, and the effective bound is the tightest one with the values of the execution. A bound excludes the nulls of its column (IX9). A range without members is the whole key, with the nulls. A scan gives each entry that falls in any of its ranges, once, in the order of the entries in the direction `dir`, even if the ranges overlap or come unordered. A null value in `eq` or in a bound matches no entry (CS7); a null or empty list leaves the range without points. User, on the limits of ranges and points (PE8): «Sí, me sirve así». Types match as in CU5, and a value outside the domain of the column is compared by its exact value (300 in a `u8` column matches no entry). `is_null` over a column that does not admit nulls gives no entries. Points are counted after removing the repeated ones of each list, as when executing a query (CU7). |
| PE7 | **Validation of a plan** (CS6, CS10): the phases and the precedence of CU19 (syntax; structure, with the document budgets of 17.1; binding; types), with one more phase, **invariants**, between types and admission (§2.5 of document 11). In binding, each name of `refs` resolves in the catalog the transaction sees to the same identity, the table has the same schema state mark and the same schema version, and each index belongs to the table; if not, it fails with different schema as the [invalidation table](queries.prd.en.md#invalidation-of-statements) says, with the path in `refs` of the first value that does not match and in `expected` and `found` what was fixed and what is current: the identity of the table (null if its name no longer exists), its schema state mark (with its two schema versions in the message), or the identity of a column or an index (null if it no longer exists). A table name that belongs to a tree or a sequence fails with different type (CU13), and that of a vector index, like an index that does not exist. An index created later does not invalidate the plan, which is executed without using it. In types, `top_k` requires keys that can be sorted, like `sort` (CU8). Admission is when executing (PE8). The codes and their application to plans are in [Plan codes](#plan-codes). |
| PE8 | **Admission and execution of a plan**: the call that executes checks what CU14 says and, with the values of `count` and `offset`, those of `k` and `offset` of `top_k`, in the order in which they appear in the document: a null fails with invalid value (CU11). With the budget of the `in` lists it checks that of the **points**: those of a scan, adding up all its ranges with lists, do not exceed `max_lookup_points` (a range without lists does not count, even though it is read at one point: it is not a lookup by lists; user, on 2026-12-07, to the plan of the explanation fitting also with `max_lookup_points` at 0: «vamos con la recomendación»); exceeding it fails with limit exceeded, naming `max_lookup_points`, without reserving memory in proportion to the points before checking it. The number of **ranges** of a plan, the entries of all its `ranges`, is a document budget, `ranges` (10,000 by default, 1,000,000 hard maximum; configured when opening the store and when preparing, like `nodes`), which is checked in the structure phase with the code `too_many_ranges`. A query never fails because of ranges or points of its path: the planner does not choose a path with more points than `max_lookup_points` (it looks up by fewer columns and filters the rest), so the plan of its explanation fits in its budgets. An `aggregate` whose aggregates are all `count` without a column, directly over a `table_scan` with a single range without members, counts the rows without reading them, like the shortcut of a query (CU16): it examines no row. User: «El ejecutor lo reconoce (Recomendado)». A `key_lookup` that does not find the row of a key its input gave it fails with damaged: in a snapshot, the entry of an index always has its row. The errors of the execution of a plan carry the path, in the document sent, of the operator whose work failed, with the rules of CU19: the scan or lookup for the rows examined, damage or an input/output failure; the `sort`, `top_k`, `key_union` or `key_intersect` for their memory and their spilling; the scan for its points; the `top_k` or the `limit` for a null `k`, `count` or `offset`; the `in` expression for its list and the entry of `aggregates` for an overflow, as in CU19. A large `k` or `offset` does not reserve memory in proportion to its value. Those of a query statement keep carrying the path of their query node (CU19), also when explaining it. |
| PE9 | **Explanation** (CS3, CS6): the explanation of a statement, of a query or of a plan, is requested in three ways: **without values** (the plan that Krummi would choose without knowing the values), **with values** (the one it would choose with those values) and **with values and execution** (it also executes it, within the limits of the execution, reads all its rows and discards them). It returns an `explain/1` document: `{"krummi", "plan", "query", "args", "diagnostics"}`, with the plan in a complete `plan/1` document, the normalized query with its `bind` (CU5, CU7), the same one that validating without executing returns, which is missing if the statement is a plan's, the values it was explained with, as `args` of an execution document (CU4), which are missing if it was explained without values, and the diagnostics of PE11. This way an explanation is reproducible: its plan with its `args` is an execution. User: «explain/1 guarda los valores (Recomendado)». Explaining a plan statement returns that same plan in Krummi's form. Before explaining, the call checks what of CU14 does not depend on executing: without values, the statement and the catalog (with the invalidation table); with values, also the values and the budgets of the `in` lists and of the points; a failure makes the call fail without a document. Krummi writes the plan even if it exceeds the store's document budgets, and preparing it may then require raising them; in a plan, `nodes` counts the operators and the expressions, and `depth` their nesting, as in a query, and the entries of `ranges` count in their own budget. The plan of an explanation passes validation unchanged, with sufficient document budgets, in the transaction in which it was written and in every transaction that sees its identities, and with the values it was explained with it returns an admissible result for the statement (CS6); that of an explanation without values, with any value that does not fail by PE8. A new planning (CS5) shows in that the next explanation gives the new plan. An explanation cannot be prepared (CS3). |
| PE10 | **Wait when explaining** (CU21): explaining without execution a query, or a plan by its estimates, waits for a sampling without a limit, like preparing a query (ST3); with execution, the wait counts in the time of the execution and its token cancels it, as when executing (CU14), and an expired or cancelled wait makes the call fail without a document. The failures of the execution already started (a budget, the time, a cancellation, damage, an input/output failure) do not make the call fail: they go in the document (PE11), with what was measured up to the failure. User: «Documento con el error (Recomendado)». Inside a write, a failure of the execution follows CU18. |
| PE11 | **Diagnostics**: `diagnostics` is `{"search_truncated", "nodes", "execution"}`. `search_truncated` says whether planning exhausted its budget and kept the best plan found (CS8); it is false in a plan statement. `nodes` has one entry per operator, in preorder (the root, then each input in its order): `{"node", "est_rows", "confidence", "cost"}` and, with execution, also `{"rows", "completed", "time_us", "memory_bytes", "spill_bytes"}`. `node` is the JSON Pointer of the operator in the `plan` of that explanation (`"/plan/root/input"`); `est_rows` and `cost` are numbers in the `f64` form of CU6; `cost` is the estimated cost of the operator with its inputs, in the units of the cost model; `rows`, the rows it gave; `completed`, PE13; `time_us`, the wall-clock time of the operator with its inputs; `memory_bytes`, the maximum memory of its own structures; `spill_bytes`, what it spilled to disk. An operator that never started has `rows`, `time_us`, `memory_bytes` and `spill_bytes` at zero and `completed` false. `execution` is present only with execution: `{"outcome", "error", "rows", "rows_examined", "pages", "cpu_us", "duration_us", "memory_bytes", "spill_bytes"}`, with `outcome` `"finished"` or `"failed"`, `error` the error object of CU19 only if it failed, `rows` the rows it gave before finishing or failing, `pages` the logical pages it read (cached or from disk), `cpu_us` the CPU time it spent, `duration_us` the time of CU16 and `memory_bytes` the maximum of the execution. Counts, times and bytes are `u64` in their text form (CU6). |
| PE12 | **Confidence** of an estimate: `"exact"` (exact by construction: the number of rows of the table, an empty table, an empty range, the single row of an `aggregate`), `"estimated"` (from the statistics of 7.3 with the values, also for an `in` list; and, with values or without them, `is_null` by the fraction of nulls and an equality over the whole primary key or a unique index of one column, which ST2 estimates at one row at most), `"average"` (without values, from the average frequency of the column or of the prefix in its statistics) and `"upper_bound"` (Krummi did not estimate its selectivity and counts the rows of its input, or the whole table). That of an operator is the weakest, in that order, between its own and those of its inputs. Without values, an equality that is not exact is estimated with the average frequency, and a range or an `in` list, as an upper bound. There is never an assumed fraction (ST2). |
| PE13 | **Completed** (M1): an operator is completed when it gave all the rows it was due to give: its input ended, or, in `limit` and `top_k`, it gave its `count` or `k` rows. It is not when the execution stopped asking it for rows earlier: a `limit` above already served, a cursor dropped halfway, a failure or a cancellation. So, in an execution that finished well, only the operators from which another stopped asking for rows or that were not read have `completed` false: under a `limit` or a `top_k` with a `k` of 0, an input of `key_intersect` that was no longer needed, or the `table_scan` of the `count(*)` shortcut; an operator that was not read has `rows` at zero. |
| PE14 | **Text explanation**: a function converts an `explain/1` document, of those that rewriting accepts (PE22), into text for people; with another kind of document it fails with `unsupported_version`: a header and then one line per operator, in preorder and indented by its depth. Each line has the operator (`op`), its arguments (table or index, ranges, direction, keys, `k`, columns), with the values of `args` when it was explained with values and, when not, the name of each parameter that has one and `$i` (its number) for the others, `est` with its confidence and, with execution, the actual rows with `*` when it was not completed, the time, and the memory and the spilling when they are not zero. The header says whether it is of a query or of a plan and its table, `search truncated` if planning ran out of budget and, with execution, the result and the totals of `execution`. Krummi does not read this text, and the rest of its form is not a contract. |
| PE15 | **Bounded execution** (C6 of document 10, CS12): executes an execution document, in any transaction like executing, with a maximum of N rows, from 0 to 10,000, and returns a `result/1` document: `{"krummi", "columns", "rows", "truncated"}`; `columns` describes the columns of the result like the cursor (`{"name", "type", "nullable"}`, with the column descriptor of `store/1`, CU20); `rows` is the list of rows, each one the list of its values in the order of `columns` and in the form Krummi writes (CU6, and PE17 for vector and JSON), in the order in which the cursor gives them; `truncated` is true if the result of the statement, with its own `limit`, had more than N rows. An N outside 0 to 10,000 fails with invalid options, together with the other options of the execution (CU14). To know whether there are more, it reads one row more than N (with an N of 0, one); an execution error, also when reading that row, makes the call fail, without the rows already read. The rows of the document do not count in the memory of the execution. For a Rust application it adds nothing to the cursor: it is the canonical output for agents and tools (modules 12 and 18). User: «Mantenerla, hasta 10.000 (Recomendado)». |
| PE16 | **Comparison** (C7 of document 10, CS12): compares, in the snapshot of a transaction, a candidate statement (a query or plan execution document) with a reference query (a query execution document), each one with its values and its limits, and returns a `comparison/1` document: `{"krummi", "verdict", "difference", "candidate", "reference"}`. `candidate` and `reference` say the work of C and of Q, so that it is also seen whether the candidate works less: `{"rows_examined", "pages", "duration_us"}`, as in `execution` of PE11, of a single execution each, and, for a candidate that fails, up to the failure; repeating and timing is for the tool of module 12. User, on giving that work: «Sí, agrégalo así». Krummi executes three times: the reference query with the reference plan (a whole `table_scan`, `filter`, `sort` without a limit and `project` or `aggregate`), which gives R; the reference query with the plan Krummi chooses, which gives Q; and the candidate, which gives C. `verdict` is `"engine_defect"` if Q is not admissible (CS7) against R; if not, `"not_admissible"` if C is not, and `"admissible"` if it is. `difference` is missing if it is admissible; if not, it names the first difference of Q (in a defect) or of C, in this order: `{"kind": "columns"}` (other names, types or nulls), `{"kind": "count", "expected", "found"}` (another number of rows, in text `u64`), and then, from a single traversal, `{"kind": "order", "position"}` or `{"kind": "row", "row"}`. The traversal distributes the rows of R in groups with the same order keys (all in one group if the statement does not sort) and goes through the positions of the result from 0: each position takes, from the rows left untaken in the group of the row of the window of R at that same position, one equal to its own, so each row of R is taken only once (CS7). The first position that cannot gives `order`, with the position in text `u64`, if its row is still among the untaken rows of R, in another group; and if not, `row`, with the row: R does not have it, or has it fewer times. Rows are compared by their values with their type (CS7): two values are equal if they have the same written form and are both, or neither, nulls of the column, so a null of the column is not equal to the stored JSON `null` even if they are written the same (PE17); except `min` and `max` of `ci` or `ci_ai` text, by their folded form (CU12); the order keys, as `sort` compares them (CU8, CU10), with the collation of their column, also those that are not projected (CU9): R has them and C does not have to give them. R and Q run with the limits of the reference document, each with its own, and C with those of its own. The three results count together in the memory budget of the reference, apart from the memory of each execution and without spilling; exceeding it fails with limit exceeded, without a path. A failure of the candidate, when preparing or executing it, gives `"not_admissible"` with `{"kind": "error", "error"}`, with the error object of CU19 and its path preceded by `/candidate`, before the other differences, and `candidate` with what was measured up to the failure (zeros if it never ran); except for store failures (damaged, input/output, disk full, out of memory) and cancellation, which make the call fail; a failure of the reference, when giving R or Q, makes the call fail, with the path preceded by `/reference`, and a reference that is a plan fails with `unsupported_version` at `/reference/statement/krummi`. User: «Veredicto no admisible (Recomendado)». |
| PE17 | **Output forms of vector and JSON** in `result/1` and `comparison/1`, written only: a vector is the list of its elements in order (`f32` in the `f32` form of CU6; `f16`, the shortest number that returns to the same `f16`; `i8` as an integer; `bit` as 0 or 1); a JSON, the embedded document as a JSON value, without escapes, copied byte by byte as stored (`{"tags":["a","b"],"vip":true}`); a null of the column and the stored JSON `null` are both written `null`, and are not distinguished in the output. User: «La que no escapa nada, es más simple y más legible». Parameters of those types remain out (17.3, 17.4). |
| PE18 | **Usage counters** (M4): each table counts its rows inserted, updated, deleted and bulk-loaded, by what happened to each row (emptying the table counts its rows as deleted); and its primary key and each index of 7.2, their lookups, their scans, the entries read and the entries written (only those that change). Each read of a tree is a **lookup** if it starts at a key (the read of a key, each range with a bound or equality in its direction, each row of a `key_lookup`) or a **scan** if it starts at an end of the tree; a forward read starts at a key if its range has equality or a lower bound, and a backward one, if it has equality or an upper bound; a `key_lookup` counts, per row, one lookup and one entry read of the primary key; the entries read are those that the read decodes. An inserted or deleted entry counts one written, and one that changes key, two; emptying the table counts its rows as deleted and the entries of its indexes as written. The reads and writes of the application count, through the tables API and through queries; those of Krummi do not (the sampling and the estimates of 7.3, creating an index, checking the store, the `count(*)` shortcut). Reads count when they are made, also those of an open cursor and of transactions that later abort; writes, when their transaction commits. Vector indexes do not count. Counters follow a renamed table or index, and hold the same in temporary mode. |
| PE19 | **Reading the counters**: they live in memory, start at zero when the store is opened, are not saved and are not reset; the application subtracts two readings. A function of the store returns a copy of all of them, with the tables and indexes in the order of the bytes of their names: per table, with its name and its identity, its row counters, those of its primary key and those of each index with its name and its identity. A dropped table or index disappears with its counters. Each counter includes every read made and every write committed before the reading of the counters; those that happen at the same time may or may not be there. A counter that reaches the maximum of `u64` stays at it. User: «En memoria, sin reinicio (Recomendado)». |
| PE20 | **Execution receiver** (M6): the application gives a receiver when opening the store, one per store and for the whole opening; without it no record is built (CS13). Krummi calls it once for each execution that passed the checks of CU14, when it ends (the cursor returns its end, fails, is cancelled or is dropped), in the thread that ends it, and it can call it from several threads at once; also for the executions of the explanation with execution, the bounded execution and the comparison (one for each of its three executions). The receiver returns nothing; whatever time it takes is taken by the execution; the counters can be read from it. A panic of the receiver does not change the result of the execution nor come out through it: that record is lost. User: «Por almacén, en el hilo (Recomendado)». |
| PE21 | **Record of an execution**: the statement (whose document can be requested), the plan it executed (in `plan/1`, on request), whether it was planned in this execution, the origin (`execute`, `explain`, `bounded`, `compare`) and, in a comparison, its role (`r`, `q` or `c`, which run in that order), the identity of the transaction and the sequence number of the execution within it (from 1, counting the executions that passed CU14 in it), the values of the parameters, the result (`finished`, also a bounded execution that stopped at its maximum; `failed` with its error; `cancelled`; `dropped`), the wall-clock instant of its start, the duration of CU16, the CPU time, the logical pages, the rows returned and examined, the maximum memory, what was spilled and, per operator, its JSON Pointer in the plan (`/root/...`), the estimated and actual rows and the completed mark. The **identity of a transaction** is a 64-bit number unique among the transactions of an opening of the store, with no promised order; the transaction gives it to the application too. |
| PE22 | **Documents and versions** (CS3): `plan/1` and `explain/1` are version 1.0 of their types. `execution/1.1` adds that `statement` can be a plan document; a document that says `"execution/1"` with a plan fails with `unsupported_version` at `/statement/krummi`. `result/1` and `comparison/1` are two new types that only Krummi writes, like `store/1`; reading them fails with `unsupported_version`. Krummi writes each document with the lowest version of its type that has all the constructs it uses, so the documents of 17.1 keep their bytes. Rewriting (CU20) also accepts plans and explanations, and checks in an explanation its form (the execution members of each entry of `nodes` are present only if `execution` is) and that `nodes` has one entry per operator of its plan, in preorder and with its pointer (`invalid_diagnostics`); the text form accepts the explanations that rewriting accepts. Validating without executing accepts a query or a plan, and returns the plan in Krummi's form, without normalizing it, or the error; with another kind it fails with `unsupported_version`. The JSON Schema of each type is that of its current version and also validates its earlier versions (CU20). Krummi writes the members in the order of PE2–PE21 (in each operator, `op`, its members in the order of PE3 and `input` or `inputs` at the end), without spaces. |
| PE23 | **Tests**: AC-CS3 extends to plans its property test with 100,000 mutated plans (CU23); test hooks: the one that counts the records built (AC-CS16), the one that removes a row from the table leaving its index entry (AC-PE6), the one that alters Q (AC-PE13, AC-CS14) and the one that puts a counter near the maximum (AC-PE14); AC-PE10 stops the sampling with the hook of 7.3 (AC-N8). |
| PE24 | **Differences with the design**: compared with document 8, a plan names tables, indexes and columns by their name and checks them in `refs` (like 11); ranges may overlap and come unordered (PE6), instead of being required sorted and disjoint; a lookup by points is a range with `eq`, not a one-point range, and its number is limited by `max_lookup_points`, while `ranges` counts the entries the plan writes (PE8); `project` has `columns` and no expressions until 17.5; `top_k` has no ceiling for `k` (the README put it at 10,000) and spills to disk; there is no rejection by estimated cost; the explanation has no batches (CF8); and no execution checks an order again, because no operator of 17.2 requires one. Compared with document 11, `refs` is a list of tables with their columns and indexes, and there are two more document types, `result/1` and `comparison/1` (it changes CS3). Compared with document 10, the comparison neither repeats nor times executions nor puts their explanations side by side: that is for the tool of module 12. |
| PE25 | **Performance**: the change does not worsen any of the loads W23 to W35 by more than 5% against `main`: with 20 alternating rounds on Linux, the ratio branch ÷ base in operations per second is at least 0.95 in each one, without a receiver. W33 to W35 measure the new executor of the query statements; W23 to W32, the cost of the usage counters (PE18). It is a criterion that prevents closing 17.2, unlike K13, which keeps holding for the thresholds against Voron and of 0.80. User: «Deberíamos permitir algo de empeoramiento» and «5 % en todas». |
| PE26 | **Name of the points budget**: the budget that limits the elements of an `in` list (CU16) and the points of a scan of a plan (PE8) is called `max_lookup_points`, and not `in_list`, in every place where it is named: the options when opening, the `limits` of an execution document and of a call, its JSON Schema and the `found` value of an exceeded limit. Its default value (10,000) and its maximum (1,000,000) do not change. The change is clean: `in_list` is no longer accepted and fails like any other unknown name (in a document, as an unknown member of `limits`), with no new version of the documents, because no version has been published. User, on 2026-12-07: «vaya nombre más malo in_list suena a condición IN», then «max_lookup_points» and «Cambio limpio». |
| PE27 | **Nesting ceiling of an explanation** (CS4): Krummi does not write an explanation it could not read again. If the `explain/1` document of a statement, of a query or of a plan, would exceed the JSON nesting ceiling (128 levels, counting the innermost value), for example because the plan reaches the ceiling and the explanation puts it inside `plan`, explaining fails with `too_deep`, in any of the three ways, without executing anything, and `path` is that of the first value of the explanation that would exceed the ceiling. So every explanation Krummi writes stays within the ceiling, which no budget can raise; like its plan (PE9), it may exceed the default document budgets with which rewriting and converting it to text read it. Codex, R1 of 2026-12-07; user, on 2026-12-07: «Explicar falla». |

### Plan codes

The phases are those of PE7. The path points to the value that fails, except where otherwise stated; all carry `expected`
and `found`.

| Code | Phase | Situation | Path | `expected` / `found` |
|---|---|---|---|---|
| `invalid_refs` | Structure | A `refs` with an identity or a mark that is not in the form of CU5, with a `schema_version` that is not a non-negative integer, with more or fewer than one table, or that does not have exactly the columns and the indexes of PE2; a `table`, `index` or `cols` name of a scan or a lookup that is not in `refs` | The value, `refs` or the name | What PE2 asks / the value or the name |
| `too_many_ranges` | Structure | More entries in the `ranges` of the plan than the `ranges` budget | `""` (the document) | The budget / the number of entries |
| `invalid_range` | Binding | A range with more elements in `eq` than columns its key has, or with bounds when `eq` already covers the whole key | The range | The number of columns of the key, and without bounds if `eq` covers them all / the number of elements of `eq`, or the bound |
| `unavailable_column` | Invariants | An operator uses a column that its input does not give, or `cols` names one that the scan cannot give (PE5) | The name | The columns the input gives / the name |
| `missing_key` | Invariants | The input of a `key_lookup` or `top_k`, or of a `key_union` or `key_intersect`, does not give the whole primary key of the table (PE5) | The input | The column of the key that is missing / the `op` of the input |
| `invalid_diagnostics` | Structure | When rewriting an explanation, a `node` that does not point to an operator of its plan, or without one entry per operator | The `node` or `nodes` | The pointer of the operator at that position, or the number of operators / the pointer or the number of entries |

Of the codes of 17.1, these hold for plans, with their meaning and their path: `malformed_json`, `too_large`, `too_deep`,
`duplicate_member`, `unsupported_version`, `removed_construct`, `unknown_member`, `missing_member`, `unknown_op`,
`wrong_kind`, `invalid_option` (also a `dir` or an `is_null` other than `true`), `invalid_type`, `invalid_arity`
(also empty `ranges`, `eq`, `lower`, `upper` or `cols` of `key_lookup`, and `inputs` with fewer than two),
`too_many_nodes`, `too_many_params`, `invalid_param_ref`, `unused_param`, `duplicate_name` (also in `cols`),
`invalid_args` (in an execution), `invalid_name` and `type_mismatch` (also a parameter of a range that does not match
its column). `invalid_chain`, `invalid_bind` and `unknown_column` do not hold: in a plan, a `cols` name that is not in
`refs` is `invalid_refs`, and one that the input of its operator does not give, `unavailable_column`.

*Annotation of 2026-12-08 from the text and JSON conditions of the queries
([queries-text-json.prd.md](queries-text-json.prd.md), 17.3; Spanish original): PE2, PE3, PE4, PE5, PE6, PE8, PE12,
PE14, PE16, PE17 (`json` parameters no longer remain out), PE18, PE22 and the table of codes: the `prefix` and
`like_prefix` ranges, `index_scan` over a multi-entry index, a one-input `key_union`, the columns of `top_k` with
extractions, the counters, the estimates and the versions (TJ14, TJ15, TJ18, TJ19, TJ23).*

*Annotation of 2026-12-10 from the vectors in the queries
([queries-vectors.prd.md](queries-vectors.prd.md), 17.4; Spanish original): PE2, PE3, PE4, PE5, PE7 and PE8: the
`nearest` operator (`col`, `distance`, `k`, `index`, `input`) gives its `col` column and then the primary key,
considers each primary key only once and, with `index`, searches as VQ6; `filter`, `project`, `sort`, `top_k` and
`aggregate` admit the distance operand, and a `top_k` with a distance key gives the vector column it comes from; a
vector index the plan uses goes in the `indexes` of `refs`; `index_scan` over a vector index still fails as an index
that does not exist; admission checks the `k` of `nearest` (VQ8, VQ13). PE11, PE12 and PE14: the `nodes` entry of
each `nearest` ends with `path` (`"approximate"` or `"exact"`), after `spill_bytes`; a condition over a distance and
`nearest` estimate with `"upper_bound"`; the text explanation writes `nearest` with its column, its metric, `k`, the
index if there is one and, with execution, its path (VQ10). PE13: `nearest` is completed when it gave its `k` rows or
all the rows that passed (VQ8). PE15: `result/1.1` carries `exact` after `truncated` when the statement has a
`nearest` (VQ11). PE16: when the reference has a `nearest` with permission, Q and C are judged against the required
result of VQ6 by the visible values (VQ15). PE17: `result/1.1` and `comparison/1.1` write an `i8` vector with its
scale, in the form `{"scale": x, "elements": [...]}`, and vector parameters no longer remain out (VQ2, VQ14). PE18:
the usage counters also count the reads of the approximate path in the primary key and in the 7.2 indexes, and not
those of the vector index (VQ17). PE22: the versions of VQ14.*

### Starting state

Verified on 2026-12-06 in the code and in the design documents:

| Aspect | Situation |
|---|---|
| Documents | `query/1`, `execution/1` and `store/1` exist. A `plan/1` or `explain/1` fails with `unsupported_version` («a plan document is not accepted here»). Rewriting accepts queries and executions; validating without executing accepts a query and returns its normalized form with `bind`; there is a JSON Schema of `query/1`, `execution/1` and `store/1`, which is only written. |
| Internal plan | It is not a tree of operators: an access path (whole scan, primary key or an index, only its entries or with the row, union of several paths, intersection of two) and fixed stages of the cursor (filter, full or top sort, aggregate, skip and limit, projection). The `count(*)` shortcut by the number of rows exists. |
| Planning | It is planned in each execution; preparing binds and enumerates the candidates. There is a plan cache by shape and state marks. Past the planning budget candidates are skipped, but nothing records it. The estimated rows exist only inside the planner; there is no confidence. The list of candidates with their cost exists only as a test hook. |
| Metrics | Per execution, only the rows examined and the memory, for its budgets. There are no metrics per operator, logical pages, CPU time or measured spilled bytes. |
| Counters and receiver | They do not exist. Each table has its modification counter of ST4, which is not a usage one. Transactions have no public identity. |
| Bounded execution and comparison | They do not exist. The differential test of AC-CS1 compares with a reference plan inside the tests. |
| Benchmark | 35 loads, W1 to W35; W33 to W35 measure the overhead of the queries against their direct operations. |

## Actors

- **Integrating developer**: asks for the explanation of a statement, reads it as text or as a document, saves its plan,
  changes it and prepares it; gives a receiver when opening the store and reads the counters.
- **Agent or tool**: writes or fixes plans with their JSON Schema and the errors, executes bounded statements and
  compares candidates with a reference query (CS12).
- **Maintainer**: runs the tests of PE23 and the measurements of AC-PE16.

## Flow

1. The application prepares a query and asks for its explanation, without values, with values or with execution
   (PE9–PE13).
2. It reads the document or its text form (PE14) and, if it wants to fix the plan, saves the plan of the explanation,
   changes it if it wants and prepares it as a statement (PE2–PE8).
3. It executes the statement of the plan like any other; if the catalog changed, it fails with different schema or is
   executed as the [invalidation table](queries.prd.en.md#invalidation-of-statements) says.
4. An agent executes a bounded statement and compares it with the reference query (PE15–PE17).
5. The application reads the usage counters and receives the record of each execution in its receiver (PE18–PE21).

## Validations and messages

Those of the ancestors and those of 17.1 apply. This PRD fixes these, for the library only:

| Situation | Error class |
|---|---|
| A plan that does not meet PE2–PE7, an explanation, result or comparison document when preparing, or one of the last two when reading | Invalid document, with its code |
| A plan whose identities, schema state mark or schema version do not match the catalog, also with its table or an index dropped | Different schema (PE7) |
| A plan with more ranges than `ranges` | Invalid document, `too_many_ranges` (PE8) |
| A scan of a plan with more points than `max_lookup_points`, when executing or when explaining with values | Limit exceeded (PE8) |
| A null `k` or `offset` of `top_k` | Invalid value (PE8) |
| A `key_lookup` that does not find the row of a key | Damaged (PE8) |
| A range budget above its hard maximum, or a maximum of rows of the bounded execution outside 0 to 10,000 | Invalid options |
| A comparison whose results exceed the memory budget of the reference | Limit exceeded (PE16) |
| Explaining a statement whose explanation would exceed the JSON nesting ceiling | Invalid document, `too_deep` (PE27) |
| Explaining with execution when the execution already started fails | No error: the failure goes in the document (PE10) |

## Output

The module writes nothing to the screen. A query for the 20 most recent customers of Spain since a date, with their
name, over an index `ix_country` on `country` that includes `created`, explained with values and execution, in Krummi's
form with spaces added to read it (identities abbreviated with `…`):

```json
{ "krummi": "explain/1",
  "plan": { "krummi": "plan/1",
    "refs": [ { "table": "customers", "id": "9f3a0c7e5b1d2468", "schema_state": "5e0b…", "schema_version": 3,
                "columns": { "country": "03c1…", "created": "77a0…", "id": "1b2c…", "name": "c4d5…" },
                "indexes": { "ix_country": "e6f7…" } } ],
    "params": [ { "type": "string", "name": "country" }, { "type": "timestamp", "name": "since" },
                { "type": "u64", "name": "n" } ],
    "root": { "op": "key_lookup", "table": "customers", "cols": [ "id", "name", "created" ],
      "input": { "op": "top_k", "keys": [ { "col": "created", "desc": true, "nulls": "first" } ], "k": { "param": 2 },
        "input": { "op": "filter", "predicate": { "op": "ge", "col": "created", "value": { "param": 1 } },
          "input": { "op": "index_scan", "index": "ix_country", "ranges": [ { "eq": [ { "param": 0 } ] } ],
                     "dir": "forward", "cols": [ "created", "id" ] } } } } },
  "query": { "krummi": "query/1", "table": "customers", "bind": { "...": "CU5" }, "...": "la consulta normalizada" },
  "args": [ "ES", "2026-01-01T00:00:00.000000Z", "20" ],
  "diagnostics": { "search_truncated": false,
    "nodes": [
      { "node": "/plan/root", "est_rows": 20, "confidence": "upper_bound", "cost": 61.4,
        "rows": "20", "completed": true, "time_us": "412", "memory_bytes": "0", "spill_bytes": "0" },
      { "node": "/plan/root/input", "est_rows": 20, "confidence": "upper_bound", "cost": 21.4,
        "rows": "20", "completed": true, "time_us": "230", "memory_bytes": "1946", "spill_bytes": "0" },
      { "node": "/plan/root/input/input", "est_rows": 840, "confidence": "upper_bound", "cost": 21.4,
        "rows": "655", "completed": true, "time_us": "180", "memory_bytes": "0", "spill_bytes": "0" },
      { "node": "/plan/root/input/input/input", "est_rows": 840, "confidence": "estimated", "cost": 18.8,
        "rows": "912", "completed": true, "time_us": "120", "memory_bytes": "0", "spill_bytes": "0" } ],
    "execution": { "outcome": "finished", "rows": "20", "rows_examined": "932", "pages": "17", "cpu_us": "395",
                   "duration_us": "418", "memory_bytes": "1946", "spill_bytes": "0" } } }
```

Its text form (the layout, the units and the format of the numbers are the implementation's):

```text
explain query customers, with values, executed: finished, 20 rows, 932 examined, 17 pages, cpu 0.40 ms, 0.42 ms, mem 1.9 KiB
key_lookup customers (id, name, created)           est 20 upper_bound    act 20    0.41 ms
└─ top_k k=20 by created desc nulls first           est 20 upper_bound    act 20    0.23 ms  mem 1.9 KiB
   └─ filter created >= 2026-01-01T00:00:00.000000Z  est 840 upper_bound  act 655   0.18 ms
      └─ index_scan ix_country [country = "ES"] forward (created, id)  est 840 estimated  act 912  0.12 ms
```

Executed bounded to 2 rows:

```json
{ "krummi": "result/1",
  "columns": [ { "name": "id", "type": { "type": "u64" }, "nullable": false },
               { "name": "name", "type": { "type": "string", "collation": "ci" }, "nullable": false },
               { "name": "created", "type": { "type": "timestamp" }, "nullable": true } ],
  "rows": [ [ "4117", "Lucía", "2026-12-05T18:02:11.000000Z" ], [ "3990", "Pablo", "2026-12-05T09:40:00.500000Z" ] ],
  "truncated": true }
```

A comparison of a candidate that sorts by `created` ascending: its first row is the oldest customer of Spain since the
date, which R has but with another order key than the row at position 0 of its window, so it gives `order` at
position 0 (a candidate that forgot the country filter would give a customer of France that R does not have, and
`row` with that row):

```json
{ "krummi": "comparison/1", "verdict": "not_admissible",
  "difference": { "kind": "order", "position": "0" },
  "candidate": { "rows_examined": "932", "pages": "17", "duration_us": "431" },
  "reference": { "rows_examined": "932", "pages": "17", "duration_us": "418" } }
```

The documents of 17.1 keep their form and their bytes (PE22).

## Reuse

- The reads of the tables and indexes of 7.1 and 7.2, as scans and lookups of the plans.
- The phased validation, the codes, the error classes and the error object of 17.1 (CU19).
- The normalization, `bind`, rewriting, validating without executing and the JSON Schemas of 17.1 (CU5, CU7, CU20).
- The estimation and sampling of 7.3 (ST2, ST3) and its test hook (AC-N8).
- The sort with spilling, the budgets and the cancellation of 17.1 (CU16, CU17).
- The one-row cursor (CF1–CF9) for plan statements.
- The comparison with a reference plan of the differential test of AC-CS1, as the basis of PE16.
- The loads W23 to W35 of the benchmark and the comparison with SQLite of 17.1 (CU22).

## Out of scope

- What belongs to the following child PRDs (17.3 to 17.13): their operators, their plans and their explanation; `refs`
  with several tables (17.9); aggregates, sampling of executions, regression detection and the forced plan of the
  profile (17.13).
- A fluent API for plans; preparing or validating an explanation (CS3); reading `result/1`, `comparison/1` or `store/1`
  as input; reading the text explanation.
- Rejecting a plan by its estimated cost (`max_estimated_cost` of document 8).
- The alternatives the planner considered, in the explanation: they remain a test hook.
- Explaining an execution that is in progress or an already open cursor.
- The counters of the vector indexes; saving the counters or resetting them.
- A receiver per statement or per execution, more than one receiver per store, or changing or removing it without
  closing the store.
- Comparing results that do not fit in the memory budget (spilling); repeating or timing the executions of a comparison
  and putting their explanations side by side (C7 of document 10); the verification counters (C8).
- The command line, the skill and the MCP server (module 12, CS12); the C interface and the C# binding (module 18).
- Parameters of vector or JSON type (17.3, 17.4); an `index_scan` over a vector index (17.4).
- A comparison reference that is a plan, or comparing two candidates with each other.
- Pages and CPU time per operator; saving records or explanations; controlling the plan cache.
- Batches in the explanation (CF8); explaining writes (17.7).

## Left to the implementation

- The names of the Rust types and functions of the explanation, the counters, the receiver and its record, the Rust types
  of the members of the record, and the English text of the messages and of `expected` and `found` (D8).
- The layout of the text explanation beyond what PE14 fixes: the indentation drawings, columns, alignment, units and
  format of the numbers.
- The cost model and its units, which plan the planner chooses except what PE9 fixes, which estimates each operator
  computes and with what confidence within PE12, how time is distributed among operators, and whether the explanation
  uses or fills the plan cache (CS5, CS8).
- The internal representation of the plans and how they are executed (PE4), as the parent left it.
- How CPU time and pages are measured, and when, as long as the explanation and the receiver give them.
- How the counters are stored (for example, spread per thread), as long as they meet PE19, and whether a transaction
  that executes nothing spends an identity.

## Acceptance criteria

Those of the ancestors apply; this PRD checks with its rules those of its parent that name 17.2 (AC-CS2, AC-CS3,
AC-CS4 and AC-CS14 in what concerns plans and the explanation, AC-CS15, AC-CS16 and AC-CS17) and, applied to plans,
AC-CS6, AC-CS7 and AC-CS8; and adds these.

1. **AC-PE1** — Given the reference documents of each operator, each form of range and each optional member,
   saved in Krummi's form, when they are prepared, executed and rewritten, then they give the expected result and
   the same bytes; an `explain/1` document written by Krummi is rewritten with the same bytes; a plan of 127 nested JSON containers
   (124 operators, 123 `project` over a `table_scan`, with `depth` at 128) is prepared and executed, and explaining it,
   in the three ways, fails with `too_deep`, while the one of 126 containers is explained and its explanation
   stays within the ceiling (PE27); preparing an
   explanation, a `result/1` or a `comparison/1` fails with `unsupported_version`; an execution document with a plan
   is written as `"execution/1.1"`, one with a query as `"execution/1"`, and one that says
   `"execution/1"` with a plan fails (PE2, PE3, PE22, PE27).
2. **AC-PE2** — Given the 10,000 generated queries of AC-CS1 with seed 17, when they are explained without values and
   with values and the plan of each explanation is prepared in the same transaction, then each plan validates unchanged
   and, executed with the values it was explained with, and that of the explanation without values also with other
   values, gives an admissible result against the reference plan (PE9).
3. **AC-PE3** — Given hand-written plans for each composition of PE4 (a `filter` over an `aggregate`, a `limit`
   under a `sort`, a `key_lookup` over a `top_k`, a `key_intersect` of a `filter` and an `index_scan`, two `limit`s
   in a row, a root without columns, a `top_k` with `k` 0), with overlapping and unordered ranges, with lists (also
   null ones), with `is_null`, with a null value, with several bounds, over ascending and descending columns and in both
   directions, when they are executed, then they give an admissible result (CS7) against that of a reference interpreter
   of PE3–PE6, and the same rows when the order keys include the primary key (PE3–PE6).
4. **AC-PE4** — Given each code of the table of plan codes and each code of 17.1 that holds for them, when
   a plan that causes it is prepared, then it fails with that code, its path, `expected` and `found`; two failures of
   different phases give that of the earlier phase and two of the same phase, the one that appears first; a `filter` by the `as` of an
   `aggregate` is prepared, also with the name of a column of the table; and a `key_lookup` over an `aggregate`
   whose `as` is named and has the type of the primary key fails with `missing_key` (PE5, PE7).
5. **AC-PE5** — Given a plan that uses an index, when the transaction that executes it sees each case of the
   invalidation table, then it does what the *Plan* column says: with an index created later it is executed without using it;
   with its index dropped or created again, or a schema change, it fails with different schema with the data of PE7; with
   rebuilt statistics it is executed the same and only its estimates change; and the paragraph on writes, as
   AC-CS4 (PE7).
6. **AC-PE6** — Given a plan with as many ranges as `ranges` and another with one more; a scan of a plan with two
   lists whose points (their product) reach exactly `max_lookup_points` and exceed it by one, without a test allocator
   recording a reservation proportional to the points before checking it; the query that plan came from, which with
   more points than `max_lookup_points` looks up by fewer columns and gives an admissible result; a `ranges` of 1,000,000 and of
   1,000,001; and a null `k` and `offset` of `top_k`, then what arrives is executed and the rest fails with
   `too_many_ranges`, limit exceeded, invalid options or invalid value; a `top_k` with `k` of 1,000,000 and with
   `offset` of 1,000,000 that exceeds its memory spills and gives the rows of a `sort` with `limit` by the same keys and the
   primary key; a `k` of maximum `u64` makes no proportional reservation; with `max_lookup_points` at 0, the plan of the explanation of a
   query without lists executes and gives the rows of the query; an execution document whose `limits` has `in_list` fails like
   any unknown member of `limits`, at `/limits/in_list` (PE26); and a `key_lookup` whose row
   the hook of PE23 removed fails with damaged (PE8).
7. **AC-PE7** — Given a query statement and a plan one, when they are explained in the three ways, then the
   document has the members, the order and the forms of PE9 and PE11, with `args` only when it was explained with values; each `node` points to an operator of the `plan`; the
   query is the one that validating without executing returns; without values, an equality over a non-unique index has confidence
   `average`, one over the primary key `estimated`, a range `upper_bound` and that of an operator, the weakest of
   its own; an empty table gives `exact`; with values, an equality over a non-unique
   index has `estimated`; with execution, the rows of each operator are those it gave, a sort that
   spills has `spill_bytes` greater than zero, and an execution that examines at least 100,000 rows has `pages` and
   `cpu_us` greater than zero; an execution that exhausts its memory gives `outcome` `"failed"` with the error and what was measured up to
   it; and inside a write, after that failure, the write commits its other changes (PE9–PE12).
8. **AC-PE8** — Given an execution with explanation in which a `limit` stops an operator, and a cursor dropped
   halfway with a receiver, then the operators under the `limit` that stopped have `completed` false, and the `limit` and
   those that finish have it true; with the dropped cursor, those that did not reach their end have it false; and a
   `count(*)` by the shortcut has its `table_scan` with `completed` false and `rows` at zero (PE13, AC-CS16).
9. **AC-PE9** — Given a planning with a budget of a single estimation operation, when it is explained with
   execution, then the result is admissible and `search_truncated` is true; with the default budget, and
   in a plan statement, false (PE11, AC-CS15).
10. **AC-PE10** — Given a statement whose statistics are missing and the sampling stopped at the hook of 7.3, when it is
    explained without execution, then it waits and returns the explanation when released; and with execution and a time that expires
    or a cancellation during the wait, it fails with timeout or with cancelled, without a document (PE10).
11. **AC-PE11** — Given the explanations of AC-PE7 and AC-PE9, when they are converted to text, then they have a
    header and one line per operator in preorder, each one with its operator, its arguments, its estimate with its
    confidence and, with execution, its actual rows with `*` when it was not completed; the header says `search truncated` only
    when it is (PE14).
12. **AC-PE12** — Given a query of 10 rows, when it is executed bounded to 0, 9, 10 and 10,000 rows, and with its own
    `limit` of 5 bounded to 5, then it returns those rows with `truncated` true in the first two and false in the
    others; with 10,001 it fails with invalid options; and a table with a column of each type, vector and JSON included,
    with nulls and with the JSON `null`, gives the values in the forms of CU6 and PE17 (PE15, PE17, AC-CS14).
13. **AC-PE13** — Given a reference query, when it is compared with a plan by index, with one that removes its filter,
    with one that gives other columns, with one that gives fewer rows, with one that gives another order and with the hook of PE23 that
    alters Q, then the verdicts are `admissible`, `not_admissible` with `row`, with `columns`, with `count` and with
    `order`, and `engine_defect`; `candidate` and `reference` give the rows examined and the pages that the
    explanations with execution of C and of Q give; a `min` of `ci` text that returns another row with the same folded form is
    admissible; a candidate that gives the stored JSON `null` where the reference gives a null of the column is not
    admissible; with a reference that sorts by `rank` and only projects `id`, a candidate that gives `[2,1]` when `rank`
    of 1 is less than that of 2 gives `order` at position `"0"`, and one that swaps two rows with the same `rank` is
    admissible; with the rows `(1,"a",1)`, `(2,"b",1)` and `(3,"a",2)` of `(id, label, rank)` and a reference that sorts
    by `rank`, takes 2 and only projects `label`, a candidate that gives `["a","a"]` gives `order` at position `"1"`; a
    comparison that exceeds the memory fails with limit exceeded; a candidate that exhausts its memory gives `not_admissible`
    with `error` and a path that starts with `/candidate`; and a reference that fails makes the call fail with a path
    that starts with `/reference` (PE16, AC-CS14).
14. **AC-PE14** — Given a test that makes a known number of key reads, ranges with a bound and scans
    from an end by the primary key and by an index, through the tables API and through queries, and inserts,
    updates, deletes and bulk-loaded rows, in a transaction that commits and another that aborts, from several
    threads, when it reads the counters, then they give those numbers, without the writes of the one that aborted; the sampling, creating
    an index and `count(*)` without a filter do not change them; a dropped index disappears from the reading; a counter put
    near the maximum by the hook of PE23 stays at it; and when the store is reopened they are at zero (PE18, PE19, AC-CS16).
15. **AC-PE15** — Given a store without a receiver, when statements are executed, then the test hook counts
    no record built; with a receiver, each execution, also of the explanation with execution, the bounded
    execution and the three of a comparison, delivers a record in the thread that ends it with its transaction (the same
    identity that the transaction gives), its sequence number from 1, its values, its origin, its result (`finished`,
    `failed`, `cancelled`, `dropped`) and, for an execution also explained, the same rows returned and examined and
    the same rows per operator as its explanation; an execution that fails in CU14 delivers none; two
    transactions have different identities; the receiver can read the counters; and a receiver that panics
    does not change the result of the execution (PE20, PE21, AC-CS16).
16. **AC-PE16** — Given the loads W23 to W35, when the benchmark is run before and after the change on Windows and on
    Linux with the rule of N11, then the closing report shows the effect of the usage counters on W23 to W32
    against Voron (K7) and that of the plans on W33 to W35, without a receiver, and repeats the comparison with SQLite of CU22; an
    unmet threshold against Voron or of 0.80 follows K13 and does not prevent closing; and with 20 alternating rounds on Linux,
    branch ÷ base in operations per second is at least 0.95 in each load of W23 to W35, and the statement of the explained plan
    of W33, W34 and W35, executed in its place, performs at least 0.95 times that of its query, citing the folder of the
    run in `work/runner/` (PE4, PE25, AC-CS17).
17. **AC-PE17** — Given the reference documents of `plan/1`, `explain/1`, `result/1`, `comparison/1` and of
    `execution/1` and `execution/1.1`, when they are validated with their JSON Schema, then all pass (PE22, AC-CS14).
18. **AC-PE18** — Given a `count(*)` without a filter prepared as a plan, an explanation whose prior check fails,
    the explanation of a plan statement, validating without executing a plan and another kind of document, and an explanation
    rewritten with its `nodes` entries out of order, then the plan examines no row; the call fails without a
    document; it returns the same plan; it returns the plan in Krummi's form and fails with `unsupported_version`; and
    fails with `invalid_diagnostics` (PE8, PE9, PE22).
19. **AC-PE19** — Given a receiver that executions from several threads call at the same time, when they finish, then each
    one delivers a record with all the members of PE21 (its plan, whether it was planned, the instant, the duration, the CPU
    time, the pages, the memory, what was spilled and its operators), a bounded execution that stopped at its maximum with
    `finished`, and the three of a comparison with their roles in the order `r`, `q`, `c`; and the counters of entries
    written, those of emptying a table and those of the primary key give the numbers of PE18 (PE18, PE21).

## Annotations to other PRDs

This PRD refines rules of earlier documents, which carry their annotation of 2026-12-06 (in their translations too):

- Queries, CS3 and CS12: two more document types, `result/1` and `comparison/1`, which only Krummi writes; Krummi
  writes the lowest version of each type that has its constructs (PE22). CS6: the explanation without values gives a
  valid plan with any value that does not fail by PE8, and a plan also fixes the schema version (PE7, PE9). CS7: the
  points of a plan (`in_list`) can also fail with one plan and not with another (PE8). CS8: `k` and `offset` of `top_k` have
  no ceiling, and `top_k` spills to disk (PE3; the `k` of the nearest neighbors is fixed by 17.4); the budget of
  the ranges of a plan is called `ranges`, is a document one and has 1,000,000 as its hard maximum; the points of a
  scan are limited by that of the `in` lists (PE8). CS13: the record and the
  counters are those of PE18–PE21, and the primary key also counts. CS12: the bounded execution gives from 0 to 10,000
  rows (PE15). CS3: there are seven document types. AC-CS2: `result/1` and `comparison/1` are not read, so they are not rewritten (PE22). The
  *Fixes* cell of 17.2: it is fixed here.
- Single-table queries: CU4, `execution/1.1` accepts a plan in `statement`; CU16, `ranges` is configured when opening and when
  preparing, and `in_list` also limits the points of a scan of a plan; CU14, the checks of `k` and of the
  points (PE8); CU21, the planner does not choose a path with more points than `in_list` (PE8); CU19 and AC-CU9, the invariants phase and the new
  codes (PE7); CU24, seven document types; CU20, rewriting and validating without executing accept plans, and the JSON Schemas cover the new types;
  CU21, the wait when explaining is that of PE10; the table of codes, `unsupported_version` no longer covers `plan/1` when
  preparing and always covers `result/1` and `comparison/1`; the table of limits, the `ranges` budget.
- Transactions ([transactions.prd.en.md](../transactions/transactions.prd.en.md)): each transaction has an identity,
  unique among those of an opening of the store (PE21).
- Tables with schema (7.1, [tables-schema.prd.en.md](../tables/tables-schema.prd.en.md)) and indexes (7.2,
  [tables-indexes.prd.en.md](../tables/tables-indexes.prd.en.md)): the reads and writes of the application count in the usage counters (PE18), and
  a range of a plan can fix with `eq` also columns of the primary key after those of the index (PE6).
- Benchmark ([benchmark.prd.en.md](../benchmark/benchmark.prd.en.md)), K13: in 17.2, a worsening of more than 5% of W23 to W35 against `main` prevents closing (PE25).

Version 1.2 adds an annotation of 2026-12-07 (in their translations too): in Queries (CS7 and CS8) and in
Single-table queries (CU4, CU16, CU21 and the limits table), the budget `in_list` is called `max_lookup_points`
(PE26); and in Queries (CS4), explaining fails with `too_deep` when the explanation would exceed the JSON nesting
ceiling (PE27). The annotations of 2026-12-06 above keep the name of that time.

## References

- Parent: [queries.prd.en.md](queries.prd.en.md) v1.0 (CS3, CS5–CS8, CS10, CS12–CS14, AC-CS2–AC-CS4, AC-CS6–AC-CS8,
  AC-CS14–AC-CS17); root: [krummi.prd.en.md](../krummi.prd.en.md)
- Siblings: [queries-single-table.prd.en.md](queries-single-table.prd.en.md) (CU1–CU24),
  [queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md), [queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md) (CF1–CF9)
- Tables: [tables.prd.en.md](../tables/tables.prd.en.md) (N5, N11), [tables-indexes.prd.en.md](../tables/tables-indexes.prd.en.md)
  (IX9), [tables-statistics.prd.en.md](../tables/tables-statistics.prd.en.md) (ST2, ST3, ST4)
- Benchmark: [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md) (K7, K13)
- Design: [docs/design/tables/](../../../design/tables/README.md) documents 4, 8, 10, 11 and 15

## Elaboration time

Measured from the Claude Code session history. When the person takes more than 10 min to reply, 10 min count and the rest is discarded as idle time. Interventions: messages and answers from the person after the initial request.

| Session | Start | Wall clock | Discarded | Active | Agent | Person | Interventions |
|---|---|---|---|---|---|---|---|
| 0c306c45 | 2026-12-05 20:06 UTC+00:00 | 38 h 15 min | 15 h 48 min | 22 h 27 min | 20 h 15 min | 2 h 12 min | 60 |

<!-- prd-time: [{"session": "0c306c45-7890-4d0c-abd8-c4c2288a87d6", "start": "2026-12-05T20:06:24.790000+00:00", "wall": 137715, "discarded": 56906, "agent": 72884, "human": 7924, "interventions": 60, "idle_minutes": 10}] -->
