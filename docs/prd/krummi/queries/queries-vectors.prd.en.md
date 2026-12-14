# Vectors in the queries — PRD

**Version**: 1.0
**Date**: 2026-12-10
**Parent document**: [Krummi Queries — PRD](queries.prd.en.md) (v1.0)

> English translation of [queries-vectors.prd.md](queries-vectors.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

Build **17.4, vectors in the queries**, the fourth child PRD of the
[split of the queries](queries.prd.en.md#split-into-child-prds). Today a query only knows of a vector column whether it
is null, how to project it and how to count it (CU8), and the nearest neighbors are searched separately, with the search
of 7.6, which only accepts the conditions of VI7 and returns primary keys. With this PRD the **distance** between a
vector column and a vector of the application is one more operand of a query: it is compared with a **threshold**,
sorted by, projected and aggregated; and a query asks for the **`k` nearest neighbors** with any filter of 17.1 and
17.3. Krummi searches them with the exact distance or, only if the query expressly allows it, through the approximate
vector index of 7.6.

The requirements come from the split (row of 17.4), from the annotation of 2026-11-10 to the
[tables](../tables/tables.prd.en.md) («una operación de búsqueda de los k vecinos más cercanos que la aplicación pide
expresamente como aproximada [...] Las búsquedas exactas por distancia nunca usan el índice»), from *Out of scope* of
the [vector indexes](../tables/tables-vector-indexes.prd.en.md) (7.6, «Filtrar por un umbral de distancia: es exacto y
del módulo 17») and from the design: the README («vector distance as a threshold and as top-k nearest»), documents 4, 5
and 8 (the `Distance` operand, the threshold and the top-k by distance) and 12 (approximate search only on request,
«Exact queries never use the index»).

This PRD inherits everything from its ancestors ([queries.prd.en.md](queries.prd.en.md),
[krummi.prd.en.md](../krummi.prd.en.md)) and what its earlier siblings fixed
([queries-single-table.prd.en.md](queries-single-table.prd.en.md) (17.1),
[queries-plans-explain.prd.en.md](queries-plans-explain.prd.en.md) (17.2),
[queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md), [queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md)
and [queries-text-json.prd.en.md](queries-text-json.prd.en.md) (17.3)), and fixes what the *Fixes* cell of 17.4 assigns
to it. Where design documents 4, 5, 8, 11 and 12 differ from this PRD, this PRD wins (VQ18). What changes or refines
earlier rules is annotated (see [Annotations to other PRDs](#annotations-to-other-prds)).

In this document, the **query vector** is the vector that the application gives as a parameter; the **distance** of a
row is that of its vector column to the query vector with a metric; the rows that **pass** are those that meet the
filter of the query and have a non-null distance; and the **approximate path** is the search through a vector index of
7.6 when it probes lists instead of computing the exact distance of all the rows that pass (VI6).

### Product decisions

| ID | Decision |
|---|---|
| VQ1 | **Surface**: in Rust, in the query, plan and execution documents, and in the fluent API, which gains the distance operand, the `nearest` node and the permission for the approximate path, and produces the same document as its JSON (CU1, AC-CS2); a vector constant of the fluent API is a vector parameter with the element and the dimension of the value. New: a parameter type, **vector** (VQ2); a member of an operand, **`distance`** (VQ3); a query node and a plan operator, **`nearest`** (VQ5, VQ8). The versions are in VQ14. |
| VQ2 | **Vector parameters**: `{"type": "vector", "element": "f32", "f16", "i8" or "bit", "dim": d}`, with `d` from 1 to 4,096, a multiple of 8 in `bit` (N4). It matches only a vector column of the same element and the same dimension, whether or not it has the cosine metric (as a `string` matches any collation, CU5). It is only used as the query vector of a distance (`to`, VQ3): anywhere else it is `type_mismatch`; a list of vectors (`{"type":"list","element":{"type":"vector",...}}`) is `invalid_type`. **Forms** (CU6): an `f32`, `f16` or `bit` vector is the list of its `d` elements. An `f32` or `f16` element is accepted as any JSON number, rounded to the nearest value of its type with the `f32` rules of CU6, and is written as the shortest number that returns to the same bits of its type (PE17); `"NaN"`, `"Infinity"`, `"-Infinity"` and a number that overflows its type when rounded are rejected (N4), and `-0` is read as `+0` (E7). A `bit` element is `0` or `1`. An `i8` vector is `{"scale": x, "elements": [...]}`: the scale is a finite `f32` with the forms of CU6, also zero or negative, like that of a column value (document 5), with `-0` read as `+0`; each element, an integer from -128 to 127 with the `i8` forms of CU6. A list of another length, or an element or a scale in another form or outside its domain, fails with invalid value. A null is the null of the parameter (CS4). A zero vector (all its elements zero or, in `i8`, also a zero scale) is a valid form; with the cosine metric it fails when executing (VQ13). |
| VQ3 | **Distance operand**: an operand over a column (`col`) can carry `distance`, `{"metric": ..., "to": {"param": i}}`, with `metric` one of `"l2"`, `"dot"`, `"cosine"` or `"hamming"` and `to` a vector parameter that matches the column (VQ2). The admitted metrics are those of the exact search of 7.6 (VI2, VI16): in a column with the cosine metric, only `cosine`; in the other `f32`, `f16` and `i8` columns, `l2` and `dot`; in `bit` columns, only `hamming`. Its value is an `f64` in the units of VI8 (`l2`, the Euclidean distance; `dot`, the product with its sign changed; `cosine`, one minus the cosine; `hamming`, the number of different bits), computed with the deterministic kernels of document 5, **identical bit by bit on every platform and with any plan**, with `-0` written and read as `+0`. It is **null** if the column is null or the query vector is null; it is never NaN or infinite. `distance` over a column that is not a vector, or next to `path`, `read` or `elem`, is `type_mismatch`; `distance` without `col` is `missing_member`. An operand with `distance` is valid in a filter, also as the row operand inside the `where` of a quantifier (TJ11), in `columns`, in the order keys and in the aggregates. |
| VQ4 | **Operations over the distance**: the distance operand admits everything that an `f64` column admits (CU7, CU8, CU10, CU12, as TJ8 for an extraction): `eq`, `lt`, `le`, `gt`, `ge` and `in` with floating-point parameters (CU5: `f32` or `f64`, by exact value), `is_null`, `not` of an order comparison inverted as in CU7, order keys, projection, `count`, `min`, `max`, `sum` and `avg`. A comparison uses the value of VQ3, the same one that is projected, so a **threshold** (`lt` or `le` of a distance) returns the same rows with any plan (README). A threshold never uses a vector index (document 12, N1). A distance **order key** sorts by the value that document 5 compares (the square, in `l2`), as VI8: it is the same order as that of the `f64`, except that it does not tie two rows whose Euclidean distances only coincide when rounded. Rows with the same key tie and come out in an unspecified order in `sort` (CU10); in `top_k`, by primary key (PE3). An element of `columns` with `distance` carries `as`, mandatory (TJ13); the result column is `f64` and admits nulls. Two order keys, or two aggregates of the same `fn`, with the same operand (the same column, the same metric and the same `to` parameter) are `duplicate_name`. |
| VQ5 | **Nearest neighbors** (`nearest`): a query node `{"op": "nearest", "col": ..., "distance": {...}, "k": {"param": i}, "approximate": bool, "input": ...}`, which goes in the chain of CU2 after `scan` and the optional `filter`, instead of `sort` and `limit`, and can carry `project` on top; with `sort`, `limit` or `aggregate` in the same chain it is `invalid_chain`. `k` is a `u64` parameter from 0 to 10,000 (the ceiling of CS8); a `k` of 0 gives an empty result. It gives, of the rows that **pass** (meet the filter and have a non-null distance), the `k` with the smallest distance, or all of them if fewer pass, **from smallest to largest distance and with ties broken by primary key in ascending order**; the order and the ties are decided with the value that document 5 compares (the square, in `l2`), as VI8, so two rows whose Euclidean distances coincide when rounded come out in the order of their squares. A row with a null vector is never a neighbor, and with a null query vector the result is empty. Without `approximate`, or with `false`, the result is **exact**: a single sequence, the same with any plan. `approximate` missing when reading is read as `false`; Krummi always writes it. Without `project`, the result has all the columns of the table in the order of its schema (CU2). To paginate the neighbors, the application asks for a larger `k`. A sort by distance with `limit` (VQ4) is still a general exact sort, separate from `nearest`. User: «Los dos». |
| VQ6 | **Approximate path** (CS7, *Fixes* cell): with `"approximate": true`, the query **allows** the approximate path; it does not name an index. Without that permission, the planner never reads a vector index, even if one exists (tables, annotation of 2026-11-10). With it, if the table has a vector index over the same column and with the same metric (VI1 does not admit two), the plan **always uses it**, whatever state it is in, and each execution searches through it as VI6: if at most the row threshold of VI6 pass, or the index has no ready generation (VI5), it computes the exact distance of all that pass and the result is exact; if more pass, it probes the index considering only the rows that pass, and the result is approximate. So the search **becomes approximate by itself** only when the query allows it and enough rows pass. Without such an index, the permission does nothing and the result is exact: it is not an error, because it is a permission and not an order. **Required result** with the permission (the exception of CS7): each returned row passes, appears once and carries its exact distance of VQ3; they are in the order of VQ5; and they are `min(k, rows that pass)` (the widening of the probing of VI6). It may fail to be the `k` exact neighbors only because of the lists it does not probe and the 8-bit codes (VI5). When the path was the exact one, the result is that of VQ5 without the permission. The pending rows of the index are evaluated with the exact distance, so their delay never hides a row (VI5). User: «Siempre con permiso (Recomendado)». |
| VQ7 | **Filter before searching** (*Fixes* cell, VI7): **the whole filter** of the query is applied before searching, whatever its conditions (those of 17.1, those of 17.3, `or`, `not`, JSON paths, quantifiers and distance thresholds), not only those of VI7: the search only considers the rows that meet it, and no condition is applied after searching. So the rule of VQ6 of returning `min(k, rows that pass)` holds with any filter, which is the objective of 7.6 («primero se filtre por los relacionales normales y luego se busquen en los vectores»). User: «Todo antes (Recomendado)». How the planner finds the rows that pass (by primary key, by an index, traversing the table) is decided by cost (CU21). |
| VQ8 | **Plans** (extends PE2–PE8): an operator **`nearest`** (`col`, `distance`, `k`, `index`, `input`) gives, of the rows of its input, those of VQ5, considering each primary key only once even if its input gives it several times (for example, an `index_scan` of a multi-entry index, TJ14); with `index`, the name of a vector index of `refs` over `col` with the metric of `distance`, it searches as VQ6 over the rows of its input, which are those that pass; without `index`, it is exact. It gives its column `col` and then the columns of the primary key, in the order of the key (like `top_k`, PE5); its input has to give `col` (`unavailable_column`) and the whole primary key (`missing_key`), and the other columns are read on top with `key_lookup`. An `index` that is not a vector index of the table over `col` with that metric is `type_mismatch`; in `refs`, a vector index that the plan uses goes in `indexes` with its identity (PE2), and the [invalidation](queries.prd.en.md#invalidation-of-statements) table applies to it as to an index of 7.2. `filter`, `project`, `sort`, `top_k` and `aggregate` admit the distance operand as VQ4; a `project` with a distance gives a new column with its `as` (PE5); a `top_k` with a distance key gives, instead of that key, the vector column it comes from, only once, as TJ14 with an extraction. `index_scan` over a vector index still fails like an index that does not exist (PE7). The `k` of `nearest` is checked by admission (PE8, VQ13). `nearest` is **completed** (PE13) when it has given its `k` rows or all those that passed. |
| VQ9 | **State of the index and statements** (*Fixes* cell): creating or dropping a vector index changes the state mark of the indexes of the table (VI1, IX6), so a query is planned again (with permission, its plan starts or stops using it) and a plan that uses it fails with different schema, as with an index of 7.2 (invalidation table). Training it, building it, bringing it up to date, rebuilding it and publishing a generation do not change the catalog: the statement is not planned again, and each execution searches with the state that its transaction sees (VI5, VI9): exact while there is no ready generation, and with the generation that its snapshot sees, never with a mix. |
| VQ10 | **Explanation** (*Fixes* cell, PE9–PE14): the plan of a query with permission and an index that meets it carries `index` in its `nearest` (VQ6). Estimates (PE12): vector columns have no statistics, so a condition over a distance has the confidence `"upper_bound"` and counts the rows of its input; `nearest` estimates, with values, the smaller of `k` and the estimated rows of its input and, without values, the estimated rows of its input, always with `"upper_bound"`, because it does not estimate how many have a null vector. With execution, the `nodes` entry of each `nearest` ends with **`path`**, after `spill_bytes`: `"approximate"` if it probed lists of a generation of the index, even if it probed all of them (VI6), and `"exact"` in any other case (without `index`, without a ready generation, with few rows that pass, with a `k` of 0, with a null query vector or if it never got to search); the other operators do not carry it. The text explanation writes `nearest` with its column, its metric, `k`, the index if there is one and, with execution, its path. |
| VQ11 | **The cursor says whether the result was exact**: `nearest` finishes searching before giving its first row, so the cursor says it from its first read, whether it gives a row or the end: exact if no `nearest` took the approximate path, and approximate if any took it; before the first read and after an error or a cancellation, it does not know. An execution without `nearest` is always exact. The bounded execution (PE15) adds to `result/1.1` the member **`exact`** (`true` or `false`), after `truncated`, when the statement has a `nearest`, also if the result was cut. |
| VQ12 | **Normalization and written form** (extends CU7 and TJ12): in the arguments of an `and` or an `or`, an operand with `distance` goes after the same operand without it, and between two with `distance`, by the metric in the order `l2`, `dot`, `cosine`, `hamming` and then by the number of the `to` parameter; the rest follows TJ12. `not` of an order comparison over a distance is inverted as in CU7. Krummi writes the members in this order: in an expression, in an element of `columns`, in an order key and in an aggregate, `distance` right after `col` (and before `value`, `values`, `as`, `desc` or `nulls`); in `distance`, `metric` and `to`; in the `nearest` of a query, `op`, `col`, `distance`, `k`, `approximate` and `input`; in the `nearest` of a plan, `op`, `col`, `distance`, `k`, `index` (if present) and `input`; in a vector parameter, `type`, `element` and `dim`; in an `i8` vector, `scale` and `elements`. For the document budgets (CU16), `nearest` is a node, and `distance` and `to` are part of its operand, not nodes. |
| VQ13 | **Errors** (CU19, PE7, TJ18): the invalid document codes of 17.4 are in [Codes of 17.4](#codes-of-174). When executing, together with the values of `count`, `offset` and `k` and the `like` patterns (CU14, PE8, TJ18), in a single sequence in the order in which they appear in the document and before the budgets: a null `k` or one greater than 10,000 fails with invalid value, with the path of the `nearest` node (like a `k` of `top_k`, PE8), in `expected` «de 0 a 10000» and in `found` the value or `null`; and a zero query vector of a distance with the `cosine` metric fails with invalid value, with the path of the expression, the element of `columns`, the key, the aggregate or the node that has that distance, in `expected` «un vector no cero (N4)» and in `found` the vector, even if no row is ever read; also when explaining with values. A query vector in another form or of another length fails when reading the values (CU4, `/args/i`). |
| VQ14 | **Documents, versions and format** (CS3, PE22, TJ19): `query/1.2`, `plan/1.2`, `explain/1.2` and `execution/1.3` add the constructs of VQ2–VQ12, and an execution document whose statement is `query/1.2` or `plan/1.2` is `execution/1.3`; `store/1.2` adds to each vector index `metric`, after `col`, so that a tool knows which distance the approximate path can use; `result/1.1` and `comparison/1.1` write an `i8` vector with its scale, in the form of VQ2, instead of only its elements (corrects PE17, which lost it; user: «Corregir en 17.4 (Recomendado)»), and `result/1.1` carries `exact` (VQ11). Krummi writes the lowest version that has the constructs of each document, so those of 17.1 to 17.3 keep their bytes, with three exceptions: the description of a store with some vector index becomes `store/1.2`, and a `result` or a `comparison` with an `i8` column, `1.1`. A document that says an earlier version and uses a construct of 17.4 fails like a reader of that version: a `query/1.1` or a `plan/1.1` with `nearest`, with `unknown_op`; with `distance`, with `unknown_member`; and with a vector parameter, with `invalid_type`; an `execution/1` to `execution/1.2` whose statement is `query/1.2` or `plan/1.2` fails with `unsupported_version` at `/statement/krummi`. The store format does not change: it stays at `17`. |
| VQ15 | **Comparison** (PE16): when the reference query has a `nearest` with permission, Q and C are judged with the required result of VQ6 against the rows that pass, which Krummi computes with the reference plan and the exact distance, and, as in PE16, **by the visible values** of their rows: the result is `"admissible"` if there exists a selection of `min(k, rows that pass)` **distinct** rows among those that pass, in the order of VQ5, whose projections, one by one and in that order, are its rows. So, if the projection hides the key and the distance and two rows that pass look the same, a repetition or a swap that does not change the visible values cannot be told apart from a valid result. If it is not admissible, the first difference, in this order: `{"kind": "columns"}`; `{"kind": "count", "expected", "found"}` if it does not have `min(k, rows that pass)` rows; and then, going through its rows from position 0 and matching each one with the first row that passes, still unmatched and later in the order of VQ5 than the one matched before, whose projection is equal: `{"kind": "order", "position"}` at the first position without a match whose row is the projection of some row that passes, and otherwise `{"kind": "row", "row"}` with the row, which is not the projection of any row that passes. Without the permission, they are judged with the rule of CS7, where `nearest` is a sort without ties. User, on finding R1 of the Codex review: «Los valores visibles (Recomendado)». |
| VQ16 | **Measurement** (CS14): two new overhead loads, with the threshold of 0.80 against their direct operation, over a table of 100,000 rows with a `u64` key, a `u8` column `cat` with 10 evenly distributed values and an index of 7.2 over it, and a `vector(f32, 128)` column with random vectors of a fixed seed and a ready `l2` vector index: **W38** `consulta-vecinos-exactos`, a statement with an exact `nearest`, `k` of 10 and the filter `cat = v` (10,000 rows pass), against the exact search of 7.6 with the same filter; and **W39** `consulta-vecinos-aproximados`, a statement with a `nearest` with permission, `k` of 10 and no filter (all 100,000 rows pass, more than the threshold of VI6), against the search through the index of 7.6; both project the key and the distance and read all their rows, with the checksum of their keys and distances equal to that of their reference (CU22). They enter the reduced run with 10,000 rows and without a threshold, where W39 takes the exact path; Voron and the other engines say `no aplica`. SQLite has no vectors without extensions: the closing report does not compare 17.4 with SQLite and, instead, compares W38, W39 and a distance threshold with the same queries in PostgreSQL with pgvector, with the script of VI15, without a threshold (user: «pgvector (Recomendado)»); and measures the existing loads before and after with the rule of N11. |
| VQ17 | **Limits and tests** (CS8): `nearest` keeps its candidate rows in the memory of the execution and, past the memory budget, spills to disk like `top_k` (PE3, CU17); the set of rows that pass that the approximate path needs counts in the same memory and spills like `key_union`. Its memory and spill failures carry the path of the `nearest` node. The rows examined (CU16) count each row and each index entry that the execution decodes, also those it reads to compute a distance or to reorder candidates; the codes of the vector index are not rows and do not count. The usage counters (PE18) count the reads of the primary key and of the indexes of 7.2, also those of the approximate path; those of the vector index, no. **Tests**: AC-CS1 also generates distances with each admitted metric, thresholds, order keys and distance projections and `nearest` with and without permission, over vector columns of each element, with and without cosine, with nulls and distance ties, with seed 17 and 10,000 queries (CU23); with the permission, each result is judged with VQ6. AC-CS3 also mutates `distance`, `nearest`, the vector parameters and their values, with 100,000 documents. Test hooks: the row threshold of VI6 (that of AC-VI6), one that stops the worker of 7.6 in a state (training, building or rebuilding) and one that counts the distances that the search of a `nearest` computes, without those of the projections and keys (AC-VQ7). |
| VQ18 | **Differences with the design**: compared with documents 4 and 8, the nearest neighbors are a node of their own, `nearest`, with `k` from 0 to 10,000 and ties by primary key, and not a sort by distance with `LIMIT`; compared with document 12, the approximate search is not an `ApproxNearest` node with a probe or recall target, but the `approximate` permission of `nearest`, and the plan uses the index whenever the query allows it, leaving the choice to VI6 in each execution, instead of a crossover estimated by the planner; the whole filter is applied before searching (VQ7); compared with the README, the cosine metric is only requested over a cosine column, as VI16, instead of computing the norms on every row; and compared with document 8, `nearest` gives its column and the primary key, and the distance is projected on top. |

### Codes of 17.4

Invalid document codes that 17.4 adds to its situations; the phase and the data follow the code table of 17.1 and that
of the plans, and the precedence, CU19.

| Code | Phase | Situation | Path | `expected` / `found` |
|---|---|---|---|---|
| `invalid_type` | Structure | A vector descriptor with an `element` that is not `f32`, `f16`, `i8` or `bit`, a `dim` outside 1 to 4,096 or that is not a multiple of 8 in `bit`, or a list of vectors | The descriptor | «un vector de f32, f16, i8 o bit, de 1 a 4096 dimensiones (múltiplo de 8 en bit), fuera de una lista» / the descriptor |
| `invalid_option` | Structure | A `metric` that is not one of VQ3 | `metric` | «l2, dot, cosine o hamming» / the value |
| `missing_member` | Structure | A `distance` without `metric` or without `to`, or without `col` in its operand; a `nearest` without `col`, `distance` or `k`; an element of `columns` with `distance` without `as` | The object | The missing member / `null` |
| `invalid_chain` | Structure | `nearest` with `sort`, `limit` or `aggregate` in the same chain | The first of those nodes, when reading the document | «nearest sin sort, limit ni aggregate» / the `op` of the node |
| `type_mismatch` | Types | `distance` over a column that is not a vector, or next to `path`, `read` or `elem` | The operand | «una columna vector sin path, read ni elem» / the type of the column or the member that is extra |
| `type_mismatch` | Types | A metric that the column does not admit | `metric` | The metrics that the column admits / the metric |
| `type_mismatch` | Types | A `to` that is not a vector parameter of the element and the dimension of the column | `to` | The vector descriptor of the column, without `cosine` / the descriptor of the parameter |
| `type_mismatch` | Types | A vector parameter outside `to` | The reference to the parameter | The type that place asks for / the vector descriptor |
| `type_mismatch` | Types | An operation that an `f64` does not admit over a distance (`prefix`, `like`, `exists`), or with a parameter that is neither `f32` nor `f64`; a `k` that is not `u64` | The expression, or `k` | The operation or the type it admits / the operation or the type found |
| `type_mismatch` | Types | An `index` of a `nearest` of a plan that is not a vector index of the table over its `col` with its metric | `index` | «un índice vectorial sobre la columna con la métrica» / the column and the metric of the index, or «índice secundario» |
| `duplicate_name` | Types | Two order keys or two aggregates of the same `fn` with the same distance operand | The second | As in CU19 |
*Annotation of 2026-12-14 from the distance kernels ([tables-vector-kernels.prd.md](../tables/tables-vector-kernels.prd.md)): VQ3: the value of a distance is
also bit-for-bit identical with any instruction set the kernels choose (NV2). VQ16: W40 and W41 are added, like W38
and W39 with a 768-dimension cosine column and normalized vectors (NV7), and the comparison with pgvector adds three
cosine queries: W40, W41 and a cosine distance threshold without a filter (NV8).*


### Starting state

Verified on 2026-12-10 in the code (HEAD `b8035aab`), in the PRDs of the ancestors and siblings and in the design
documents.

| Aspect | Situation |
|---|---|
| Vectors in the queries | A vector column admits `is_null`, projection and `count`; any other operation, and an order key over it, is `type_mismatch` (CU8). There are no vector parameters: reading one fails with `invalid_type` (CU5). No distance or neighbors operand, node or operator exists or is reserved. |
| Vector output | `result/1` and `comparison/1` write a vector as the list of its elements; an `i8` without its scale (PE17). |
| Documents | `query/1.1`, `plan/1.1`, `explain/1.1`, `execution/1.2` and `store/1.1`; `result/1` and `comparison/1`. `store/1.1` describes each vector index with `name`, `id` and `col`, without a metric or state (CU20). |
| Plans | Eleven operators (PE3); `top_k` sorts by keys that can be sorted, without a ceiling on `k`, with ties by primary key (PE3, PE7). |
| Planner | It does not know vector indexes; vector columns have no statistics. |
| Search of 7.6 | Exact search by column and metric and search through a vector index, with `k` from 1 to 10,000, a filter of the conditions of VI7 and an optional number of lists to probe; they return the primary key and the `f64` distance of each row, in distance order and with ties by primary key, and an exact or approximate mark. The row threshold of VI6 is 20,000 rows. A missing query vector is an error. |
| Distances | Deterministic kernels for L2, dot product, cosine and Hamming, internal to the engine; there is no public function that computes a distance. The dot product of two orthogonal vectors gives `-0`. An `i8` vector carries an `f32` scale after its elements (document 5). |
| Vector indexes | Creating or dropping them changes the state mark of the indexes of the table; training them, building them and publishing a generation does not (VI1, IX6). States training, building, ready and ready and rebuilding (VI4, VI11). |
| Benchmark | Loads W1 to W37; none with vectors. The measurement of 7.6 against pgvector is a separate script, without a threshold (VI15). |
| Format | The current format version is `17`. |

## Actors

- **Integrating developer**: searches rows by distance threshold, sorts and projects by distance and asks for the `k`
  nearest neighbors with any filter, exact or, if allowed, approximate through a vector index.
- **Agent or tool**: generates documents with distances and `nearest`, validates them, reads in the explanation the path
  that the search took and compares candidates with the required result of VQ6 (CS12).
- **Maintainer**: runs the tests, W38, W39 and the comparison with pgvector on Windows and on Linux.

## Flow

1. The application writes a query with a distance threshold, sort or projection, or with `nearest`, with the fluent API
   or in JSON, and declares the query vector as a parameter (VQ1–VQ5).
2. It prepares it: Krummi validates it with the codes of CU19, TJ18 and VQ13, normalizes it (VQ12) and plans it; with
   permission and a vector index that meets it, the plan uses it (VQ6, VQ7).
3. It executes it with its values; a `k` outside its domain or a zero vector with cosine fail before returning the
   cursor (VQ13). It reads the rows and, from the first read, whether the result was exact (VQ11).
4. It asks for the explanation and sees the index, its estimates and, with execution, the path of each `nearest`
   (VQ10); it can prepare its plan (VQ8).

## Validations and messages

Those of the ancestors and those of 17.1 to 17.3 apply. This PRD adds, for the library only (the data of each error in
[Codes of 17.4](#codes-of-174) and VQ13):

| Situation | Rule | Error class |
|---|---|---|
| A vector descriptor with an element that does not exist or an invalid dimension, or a list of vectors | VQ2 | Invalid document, `invalid_type` |
| A `metric` that is not `l2`, `dot`, `cosine` or `hamming` | VQ3 | Invalid document, `invalid_option` |
| A `distance` without `metric`, without `to` or without `col`; a `nearest` without `col`, `distance` or `k`; a projected distance without `as` | VQ3–VQ5 | Invalid document, `missing_member` |
| `nearest` with `sort`, `limit` or `aggregate` in the same chain | VQ5 | Invalid document, `invalid_chain` |
| `distance` over a column that is not a vector, or with `path`, `read` or `elem` | VQ3 | Invalid document, `type_mismatch` |
| A metric that the column does not admit (`cosine` in a column without cosine; `l2` or `dot` in one with cosine or in a `bit`; `hamming` outside `bit`) | VQ3 | Invalid document, `type_mismatch` |
| A `to` that is not a vector parameter of the element and the dimension of the column; a vector parameter outside `to` | VQ2, VQ3 | Invalid document, `type_mismatch` |
| An operation that an `f64` does not admit over a distance, or with a parameter that is not floating-point; a `k` that is not `u64` | VQ4, VQ5 | Invalid document, `type_mismatch` |
| Two order keys or two aggregates of the same `fn` with the same distance operand | VQ4 | Invalid document, `duplicate_name` |
| An `index` of a `nearest` of a plan that is not a vector index over its column with its metric | VQ8 | Invalid document, `type_mismatch` |
| An `index_scan` over a vector index | PE7 | As an index that does not exist |
| A construct of 17.4 in a document of an earlier version | VQ14 | Invalid document, the code of VQ14 |
| A query vector with another length, or with an element or a scale in another form, NaN, infinite or outside its domain | VQ2 | Invalid value, when reading the values |
| A null `k` or one greater than 10,000 | VQ5, VQ13 | Invalid value, when executing or explaining with values |
| A zero query vector with the `cosine` metric | VQ13 | Invalid value, when executing or explaining with values |
| `nearest` that exceeds its memory in temporary mode, or its spill | VQ17 | Limit exceeded, with the path of the `nearest` (CU17) |

A null query vector is not an error: all the distances are null, a threshold lets no row pass and `nearest` gives an
empty result (VQ3, VQ5); unlike 7.6, where searching without a query vector is invalid value. An empty table, a filter
that lets no row pass, an index that is not ready and an `approximate` permission without a vector index that meets it
are not errors either (VQ6).

## Output

Existing output keeps its form and its bytes: the documents of 17.1 to 17.3 are still written with their version,
except the description of a store with vector indexes and the `result` and `comparison` with an `i8` vector column
(VQ14). Examples of the new forms, which the reference documents of the execution fix:

The 10 nearest neighbors, with the approximate path allowed, among the products of a category whose name matches a
pattern, over `productos(id u64, cat u8, nombre string ci, emb vector(f32, 3))`, projecting the key and the distance:

```json
{"krummi":"query/1.2","table":"productos",
 "params":[{"type":"u8"},{"type":"string"},{"type":"vector","element":"f32","dim":3},{"type":"u64"}],
 "root":{"op":"project","columns":["id",{"col":"emb","distance":{"metric":"l2","to":{"param":2}},"as":"dist"}],
  "input":{"op":"nearest","col":"emb","distance":{"metric":"l2","to":{"param":2}},"k":{"param":3},"approximate":true,
   "input":{"op":"filter","predicate":{"op":"and","args":[
     {"op":"eq","col":"cat","value":{"param":0}},
     {"op":"like","col":"nombre","value":{"param":1}}]},
    "input":{"op":"scan"}}}}}
```

(Without spaces or line breaks in Krummi's form, CS4; here it is split to read it.) Its values in an execution
document: `"args":[3,"%silla%",[0.5,-1.25,2],"10"]`. An `i8` vector: `{"scale":0.0078125,"elements":[12,-3,127]}`.
A threshold: `{"op":"lt","col":"emb","distance":{"metric":"cosine","to":{"param":0}},"value":{"param":1}}`.

A `nearest` in a plan, with the index:
`{"op":"nearest","col":"emb","distance":{"metric":"l2","to":{"param":2}},"k":{"param":3},"index":"productos_emb","input":{...}}`.
A vector index in `store/1.2`: `{"name":"productos_emb","id":"5c1e9a0b7d2f4361","col":"emb","metric":"l2"}`.

In the explanation with execution, the `nodes` entry of a `nearest` ends with `"path":"approximate"` or
`"path":"exact"` (VQ10). In the bounded execution: `{"krummi":"result/1.1","columns":[...],"rows":[...],"truncated":false,"exact":false}`.
A projected distance is an `f64` column that admits nulls, with the `f64` form of CU6, and the typed read of the cursor
reads it as an `f64` (LT2).

Zero-copy reads (D11, AC-CS10): the distance is a value that the execution computes and is returned in a copy owned by
the application, as *Output* of the parent says. So is the vector column that `nearest` gives, even if it has not
spilled to disk: `nearest` keeps its candidates while it searches, so its vectors cannot be lent from the pages of the
store. It is a **new exception** to *Output* of the parent and to AC-CS10, which only copy what has spilled, and to D11
and AC20 of the root, and it carries its annotation. The columns read on top with `key_lookup`, and the vector column of
a query without `nearest`, are still zero-copy, as in 17.1.

## Reuse

- The deterministic distance kernels and the exact and index search of 7.6, with its filter first, the threshold of VI6,
  the widening of the probing and the exact evaluation of the pending rows (VI5–VI8, VI16).
- The rules of vector values of N4 and E7 (dimension, NaN, infinities, zero vector in cosine, `-0`) and the `i8` scale of
  document 5.
- The phases, codes and error object of 17.1 (CU19), the operators, validation, estimates and explanation of 17.2
  (PE3–PE16), and the operands, normalization and written form of 17.3 (TJ8, TJ12–TJ14).
- `top_k`, `key_union` and `key_lookup` of 17.2 as a model for the columns, the spill and the late read of the row of
  `nearest`.
- The data generator and the pgvector comparison script of VI15; the comparison with the direct operations of CU22.

## Out of scope

- Choosing the number of lists to probe or a recall target from the query or the plan (the `nprobe` of document 12): the
  search uses that of 7.6.
- Naming in the query the vector index that must be used; forcing it in another way than by preparing a plan (*Out of
  scope* of the parent).
- Using a vector index for a distance threshold, a sort by distance or a `top_k`; filtering after searching.
- Distances between two columns, from a column to a JSON value, or with another operand than a parameter (17.5); the
  cosine metric over a column without cosine, and `l2` or `dot` over a cosine column; lists of vectors and `in` of
  vectors.
- `offset` in `nearest`, and `nearest` with `sort`, `limit` or `aggregate` in the same query: a decision of this PRD
  (VQ5); it is paginated with a larger `k`.
- Vector indexes over `bit` columns (7.6), and creating, rebuilding or reporting vector indexes from a query.
- Statistics of vector columns or of distances.
- Counting the reads of a vector index in the usage counters (PE18).
- Comparing 17.4 with SQLite (VQ16).

## Left to the implementation

- How the planner finds the rows that pass, by its cost model (CS5, VQ7).
- The number of lists it probes, the number of candidates it reorders and the row threshold of VI6, as in 7.6.
- How `nearest` computes the `k` neighbors (a bounded heap, the late read of the rows) and whether it compares with the
  square of an `l2` threshold, as long as the result is that of VQ4–VQ6.
- The Rust names of the operations of the fluent API and of the exact mark of the cursor (D8 of the parent).

## Acceptance criteria

Those of the ancestors apply; AC-CS1, AC-CS2, AC-CS3, AC-CS4, AC-CS6, AC-CS7, AC-CS8, AC-CS10, AC-CS12, AC-CS14 and
AC-CS17 are repeated with the constructs of 17.4: AC-CS4 with creating and dropping a vector index that a plan uses;
AC-CS6 with the memory of `nearest` reaching its limit and exceeding it in temporary mode, and its spill in a store on
disk; AC-CS8 with null distances; AC-CS10 with the distance and the vector column of `nearest` as copies; and AC-CS12
with the vector forms of VQ2.

1. **AC-VQ1** — Given a table of 1,000 rows with `f32`, `f16`, `i8` and `bit` vector columns, with and without cosine,
   and null rows, when the distance is projected with each admitted metric and a query vector, then each value is, bit
   by bit, the one that the exact search of 7.6 gives for that row with `k` of 1,000, null in the null rows, and `+0`
   instead of `-0` with `dot` and two orthogonal vectors; with a null query vector, all are null; and with each
   non-admitted metric, preparation fails with `type_mismatch` (VQ3).
2. **AC-VQ2** — Given a table with known distances, when it is filtered by `lt`, `le`, `gt`, `ge`, `eq` and `in` of a
   distance, with `not`, and `min`, `max`, `sum`, `avg` and `count` are aggregated, then the result is that of comparing
   and aggregating those `f64` (CU12); and a threshold gives the same rows with a plan that traverses the table, one
   through an index of 7.2 and, with a ready vector index and a query with permission, with the plan that the planner
   chooses (VQ4).
3. **AC-VQ3** — Given rows with distinct distances, equal in `f64` and different in their square, and entirely equal,
   when they are requested with an exact `nearest` with `k` of 0, 1, the number of rows that pass, one more and 10,000,
   then they give the rows of VQ5 in their order, with ties by primary key and by the square in `l2`; no row with a null
   vector; and the same sequence with a plan by primary key, one through an index of 7.2 and one that traverses the
   table (VQ5).
4. **AC-VQ4** — Given a table of 50,000 rows with a ready vector index, when `nearest` is requested without permission,
   then the plan of the explanation has no `index` and the result is exact; when it is requested with permission, then
   the plan has `index`; with the threshold of VI6 set to 1,000 with its hook and a filter that lets 10,000 rows pass,
   the explanation with execution gives `"path":"approximate"`, the cursor says approximate from its first read and the
   result meets VQ6; and with a filter that lets 500 pass, `"path":"exact"`, the cursor says exact and the result is the
   exact one (VQ6, VQ10, VQ11).
5. **AC-VQ5** — Given a filter with conditions that VI7 does not have (`or`, `like`, a JSON path, an `any`, a distance
   threshold), when `nearest` is requested with permission, `k` of 10 and the threshold of VI6 lowered with its hook,
   over a table where the rows that pass are far from the lists that are probed first, then the explanation with
   execution gives `"path":"approximate"`, 10 rows come back and all meet the filter (VQ6, VQ7).
6. **AC-VQ6** — Given a vector index stopped with the hook of VQ17 in training, in building and in rebuilding, and ready
   with pending rows, when the same statement with permission is executed in each state, then its plan has `index` and
   is not planned again; the result is exact and the cursor says exact while there is no ready generation, meets VQ6
   afterwards, and the pending rows appear with their exact distance; and when a vector index is created or dropped,
   then the query is planned again, with `index` or without it, and a plan that uses it fails with different schema
   (VQ9).
7. **AC-VQ7** — Given a query with an exact `nearest`, `k` of 10 and without projecting the distance, over a table of
   100,000 rows and an equality filter over a column with an index of 7.2 that lets 100 pass, when it is executed, then
   the hook of VQ17 counts 100 computed distances: the filter is applied before (VQ7).
8. **AC-VQ8** — Given vector parameters in each accepted and rejected form of VQ2 (elements that are rounded, subnormals,
   `-0`, an `f16` that overflows, `"NaN"`, an `i8` of 128 and of -129, an infinite, zero and negative scale, a `bit` of
   2, another length), when they are read in an execution document, then each accepted one gives its vector and is
   written in the form of VQ2, which read again gives the same bytes, and each rejected one fails with invalid value and
   its path `/args/i` (VQ2).
9. **AC-VQ9** — Given invalid documents, one for each row of [Codes of 17.4](#codes-of-174), when they are prepared,
   then they fail with their code, their path, `expected` and `found` from that table, with the precedence of CU19; and
   when executing over an empty table with a null `k`, with one of 10,001, with a zero vector with `cosine` (also with
   `k` of 0), and with a null `count` before a null `k` in the document, then it fails with invalid value, without a
   cursor, with the data and the path of VQ13 and with the first in the order of the document (VQ13).
10. **AC-VQ10** — Given queries with distances and `nearest` in any order of arguments, when they are validated without
    executing, then they return the normalized form and the bytes of VQ12; two that only differ in the order of their
    arguments give the same bytes; and the fluent API gives the same document as its JSON (VQ1, VQ12).
11. **AC-VQ11** — Given a table of 1,000 rows, when plans with `nearest` with `k` of 5 are prepared and executed, with
    and without `index`, over a `table_scan`, over an `index_scan` with `key_lookup`, over a `filter` and over an
    `index_scan` of a multi-entry index that gives repeated rows, with `key_lookup` and `project` of the distance on top,
    then each one gives 5 distinct rows, with the vector column and the primary key of the `nearest`, the same as the
    equivalent query; a `top_k` by distance gives the vector column and the key; and one with an `index` over another
    column or metric fails with `type_mismatch`, one whose input does not give the key with `missing_key`, one whose
    input does not give the vector column with `unavailable_column` and a `plan/1.1` with `nearest` with `unknown_op`
    (VQ8, VQ14).
12. **AC-VQ12** — Given queries explained with and without values, then a distance threshold has `"upper_bound"` and
    `est_rows` equal to the rows of its input, and `nearest` the `est_rows` and the confidence of VQ10; with execution,
    each `nearest` has `path` as the last member of its `nodes` entry, and the other operators do not have it; and the
    text explanation of a `nearest` with execution contains the word of its path (VQ10).
13. **AC-VQ13** — Given a comparison whose reference has a `nearest` with permission and projects the primary key and
    the distance, when the candidate is the plan of its explanation, then it is `"admissible"`; when a test hook alters
    the candidate (removes a row, adds one that does not pass, changes the distance of one, repeats one or swaps two),
    then it is `"not_admissible"` with `count`, `count`, `row`, `order` or `order`, respectively; and when the reference
    only projects a column in which two rows that pass have the same value, and the candidate repeats one of them or
    swaps them, then it is `"admissible"` (VQ15).
14. **AC-VQ14** — Given documents of 17.1 to 17.3, when they are read and written again, then they keep their version
    and their bytes; a `query/1.1` with `nearest`, with `distance` and with a vector parameter fails with the code of
    VQ14, and an `execution/1.2` with a `query/1.2` with `unsupported_version`; a `result` with an `i8` column is written
    as `result/1.1` with the scale; the description of a store with a vector index is `store/1.2` with its metric and one
    without them stays at `store/1.1`; the reference documents pass their JSON Schema; and the format version stays at
    `17` (VQ14).
15. **AC-VQ15** — Given W38 and W39, when the full benchmark is run on Windows and on Linux, then the report gives the
    ratio of each one against its direct operation and whether it reaches 0.80; and the closing report includes the
    comparison with pgvector and the measurements before and after N11 (VQ16).
16. **AC-VQ16** — Given AC-CS1 and AC-CS3 with the generators of VQ17, when they are run, then all the results are
    admissible with the rule that applies to them and no mutated document ends in a panic (VQ17).

## Annotations to other PRDs

This PRD changes or refines rules of earlier documents, which will carry the annotations of the day it closes (in their
translations too):

- Queries: *Output* and AC-CS10, the vector column that `nearest` gives is returned in a copy owned by the application,
  even if it has not spilled (*Output* of this PRD); CS1, the distance operand is `distance`; CS3 and CS12, the versions
  of VQ14 and the `exact` member of `result/1.1`; CS4, there are vector parameters (VQ2); CS7, the approximate path is
  allowed with `approximate` and requires the result of VQ6; CS8, the `k` of `nearest` goes from 0 to 10,000; CS14, 17.4
  compares with pgvector instead of SQLite (VQ16).
- Single-table queries: CU2 (the `nearest` node in the chain), CU3, CU8, CU9, CU10 and CU12 (the operands, keys and
  aggregates with `distance`), CU4 (`execution/1.3`), CU5 and CU6 (the vector parameters and their forms), CU7 (the
  normalization), CU14 (the checks of `k` and of the zero vector), CU19 and the code table (VQ13), CU20 (`store/1.2`)
  and the written form (VQ12).
- Plans and explanation: PE2, PE3, PE4, PE5, PE7, PE8, PE11, PE12, PE13, PE14, PE15, PE16, PE17 (the `i8` scale, and
  vector parameters no longer remain out), PE18 and PE22 (VQ8, VQ10, VQ11, VQ14, VQ15, VQ17).
- Text and JSON conditions: TJ12, the order of the operands with `distance` (VQ12); TJ14, the columns of `top_k` with a
  distance (VQ8).
- Vector indexes: VI5, the query admits `k` of 0 and a null query vector (VQ5); VI7, the other conditions are applied by
  17.4 before searching (VQ7); *Out of scope*, the distance threshold is covered by 17.4 (VQ4).
- Root parent, D11 and AC20: the vector column that `nearest` gives is returned in a copy owned by the application, like
  what has spilled (*Output* of this PRD).
- Design, documents 4, 5, 8, 12 and README: the differences of VQ18.

## References

- Parent: [queries.prd.en.md](queries.prd.en.md) v1.0 (CS1–CS14, split); root: [krummi.prd.en.md](../krummi.prd.en.md)
  (D8, D11)
- Siblings: [queries-single-table.prd.en.md](queries-single-table.prd.en.md) (CU1–CU24),
  [queries-plans-explain.prd.en.md](queries-plans-explain.prd.en.md) v1.2 (PE1–PE27),
  [queries-text-json.prd.en.md](queries-text-json.prd.en.md) v1.1 (TJ1–TJ24),
  [queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md), [queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md)
- Tables: [tables.prd.en.md](../tables/tables.prd.en.md) (N4, annotation of 2026-11-10 of 7.6),
  [tables-schema.prd.en.md](../tables/tables-schema.prd.en.md) (E7),
  [tables-vector-indexes.prd.en.md](../tables/tables-vector-indexes.prd.en.md) (VI1–VI16)
- Design: [docs/design/tables/README.md](../../../design/tables/README.md) and its documents 4, 5, 8, 11 and 12

## Elaboration time

Measured from the Claude Code session history. When the person takes more than 10 min to reply, 10 min count and the rest is discarded as idle time. Interventions: messages and answers from the person after the initial request.

| Session | Start | Wall clock | Discarded | Active | Agent | Person | Interventions |
|---|---|---|---|---|---|---|---|
| 9516ecc5 | 2026-12-10 09:25 UTC+00:00 | 1 h 1 min | 6 min | 55 min | 34 min | 21 min | 8 |

<!-- prd-time: [{"session": "9516ecc5-6974-480a-a06e-fde92df19af9", "start": "2026-12-10T09:25:10.817000+00:00", "wall": 3677, "discarded": 365, "agent": 2034, "human": 1278, "interventions": 8, "idle_minutes": 10}] -->
