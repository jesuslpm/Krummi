# Text and JSON conditions of the queries — PRD

**Version**: 1.1
**Date**: 2026-12-09
**Parent document**: [Krummi Queries — PRD](queries.prd.en.md) (v1.0)

> English translation of [queries-text-json.prd.md](queries-text-json.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

Build **17.3, text and JSON conditions**, the third child PRD of the
[split of the queries](queries.prd.en.md#split-into-child-prds). Today a query only compares a column with a parameter
by equality or order, and of a JSON column it only knows whether it is null, how to project it and how to count it (CU8).
With this PRD an application searches for texts that **start with** something or that match a **`LIKE` pattern**, with
the collation of the column; filters, projects, sorts and aggregates by the value of a **path inside a JSON**, read as
JSON or with a type (also date and instant); asks whether **any** or **all** of the elements of an array meet a
condition on their properties; and creates a **multi-entry index** that makes the «alguno» questions fast over several
properties of the same element. A new load of the benchmark measures the filter by a path and decides whether the
navigation index that 7.5 left reserved is needed.

The requirements come from the tables (annotation of 2026-11-12 to [tables.prd.en.md](../tables/tables.prd.en.md),
«sí»), from *Out of scope* of the [collation](../tables/tables-collation.prd.en.md) (7.7) and of the
[JSON columns](../tables/tables-json.prd.en.md) (7.5), and from the design: document 13 (paths, typed extraction,
quantifiers, JB3 load) and document 14 (multi-entry index over several properties of an element).

This PRD inherits everything from its ancestors ([queries.prd.en.md](queries.prd.en.md),
[krummi.prd.en.md](../krummi.prd.en.md)) and what its earlier siblings fixed
([queries-single-table.prd.en.md](queries-single-table.prd.en.md) (17.1),
[queries-plans-explain.prd.en.md](queries-plans-explain.prd.en.md) (17.2),
[queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md) and
[queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md)), and fixes what the *Fixes* cell of 17.3 assigns to it.
Where design documents 4, 11, 13 and 14 differ from this PRD, this PRD wins (TJ21). What changes or refines earlier
rules is annotated (see [Annotations to other PRDs](#annotations-to-other-prds)).

In this document, a **path** is a list of steps inside a JSON value; an **extraction** is the value that a path gives in
a row, as JSON or read with a type; the **operand** of an operation is the column, or the column with a path, to which
it applies; and a **quantifier** is `any` or `all`.

### Product decisions

| ID | Decision |
|---|---|
| TJ1 | **Surface**: in Rust, in the query, plan and execution documents, and in the fluent API, which gains the new operations and produces the same document as its JSON (CU1, AC-CS2); a JSON constant of the fluent API (a JSON value of 7.5) is a `json` parameter. New filter operations: `prefix`, `like`, `exists`, `any` and `all`; new members of an operand: `path`, `read` and `elem`; a new parameter type, `json`; and a new class of index of 7.2, the **multi-entry index**. The versions of the documents are in TJ19. |
| TJ2 | **Text prefix** (`prefix`): `{"op": "prefix", "col": ..., "value": {"param": i}}`, over a `string` column, a `bytes` column or an extraction read as `string` (TJ6). It is true when the value **starts with** the parameter: in `bytes`, byte by byte; in text, when the folded form of the value with its collation (IC2 of the tables; in `binary`, the text as is) starts, byte by byte in UTF-8, with the folded form of the parameter with the same collation. With the prefix `Jose`, in a `binary` column `Jose` and `Josefa` match; in `ci`, also `JOSE` and `josefa`; in `ci_ai`, also `José` and `JOSÉ`. An empty prefix is true for every non-null value; a null on either side makes it unknown (CS7). The parameter is `string` over text and `bytes` over `bytes`, of any size (CU6): a prefix longer than all the values is not an error, it just matches none. The result is the same with any plan (CS7), also when the folded prefix exceeds the 2,048 bytes of a key (IC7). |
| TJ3 | **`LIKE`** (`like`): `{"op": "like", "col": ..., "value": {"param": i}}`, over a `string` column or an extraction read as `string`, with a `string` parameter that is the **pattern**. The pattern matches the whole value, from start to end: `%` matches any sequence of zero or more characters, `_` exactly one character, and any other character itself. A **character** is a Unicode scalar value of the folded form: the value is folded whole with its collation, and the pattern, literal stretch by literal stretch (what lies between wildcards), with the same one; so, in `ci`, `stra_e` does not match `Straße` (folded `strasse`) and `stra__e` does. **Escape**: `\` is the escape character, fixed: `\%`, `\_` and `\\` are a literal `%`, `_` and `\`; a `\` followed by any other character or at the end of the pattern makes the pattern invalid (TJ18), so that a pattern has a single meaning. User: «\ fijo y estricto (Recomendado)». A null on either side makes it unknown. Comparing a value with a pattern costs at most in proportion to the product of their lengths, never more, whatever the pattern. |
| TJ4 | **Case and accents** (CS3): `prefix` and `like` compare, like `eq` and the order comparisons (CU8), with the **collation of the operand**: that of the column, or that of the `read` of an extraction (TJ6), `binary` if it names none. There are no variants with another name (`cs_like`, `ci_prefix`): case sensitivity is decided by the collation, which is already in the schema or in the read. A case-sensitive search over a `ci` column is out (*Out of scope*). In document 11 the user proposed «añadir cs_like como case sensitive like» so as not to change the meaning of `like`; with this rule no construct changes meaning, because that of `like` is, since its first version, that of the collation of its operand. User: «Intercalación del operando (Recomendado)». |
| TJ5 | **Paths** (document 13): an operand over a JSON column can carry `path`, a list of 1 to 128 **steps**, each one a text (the name of a property, compared after decoding its escapes and without Unicode normalization, JS2) or an integer from 0 to 4,294,967,295 written without sign, fraction or exponent (an array position, from 0; `-0`, `1.0` or `1e0` are not valid positions). There is no path text to parse and no JSON pointer. A step that looks up a property in something that is not an object, a position in something that is not an array, a property that does not exist or a position past the end gives **not there**, and so do the following steps. Without `path`, the operand is the whole value of the column; `"path": []` is an invalid document, so that each operand has a single form. `path`, `read` or a quantifier over a column that is not JSON is an invalid document. |
| TJ6 | **Extraction**: without `read`, the operand is the JSON value at the path, of type `json`. With `read`, a type descriptor, it is the **typed read** of JS7: `{"type": "string", "collation": ...}`, with `"binary"`, `"ci"` or `"ci_ai"` (if missing when reading, `binary`; Krummi always writes it, like the column descriptors of CU20), `{"type": "bool"}`, `{"type": "i64"}`, `{"type": "u64"}` (exact integers in any notation), `{"type": "f64"}` (the nearest, `-0` as `+0`), `{"type": "decimal", "precision": p, "scale": s}` (rounded as E8), `{"type": "date"}` (exactly `AAAA-MM-DD`) and `{"type": "timestamp"}` (`AAAA-MM-DDTHH:MM:SS`, optional fraction and `Z`, `+HH:MM` or `-HH:MM`, converted to UTC and rounded to the microsecond). `read` also applies without `path`, over the whole value of the column. Without `path` or `read`, the operand is the column, as in 17.1: a stored document that is the JSON `null` is not null (CU8). The extraction is **null** when the column is null, the path is not there, the value at the path is the JSON `null`, or, with `read`, the value is of another kind or cannot be represented in the type (JS7); it is never an error. A JSON text is read as the text of its string, without the quotes and with the escapes decoded. |
| TJ7 | **Existence** (`exists`): `{"op": "exists", "col": ..., "path": [...]}`, or with `elem` inside a quantifier (TJ11), always with at least one step and without `read`: true if the path is there, even if its value is `null`; false if it is not there or the column is null. It is never unknown, like `is_null`. With `is_null` over the same path, the application distinguishes the JSON `null` (`exists` and `is_null` true) from absence (`exists` false). |
| TJ8 | **Operations over an extraction**: with `read`, the extraction admits everything that a column of its type admits (CU7, CU8, CU10, CU12): the comparisons, `in`, `is_null`, the order keys, `count`, `min` and `max`, and `sum` and `avg` over numeric ones, and `not` of an order comparison is inverted as in CU7; those of `string` also admit `prefix` and `like`. Their parameters match the type of `read` as with a column of that type (CU5: between numbers, by family and by exact value). Without `read`, the extraction is `json` and admits the same as a JSON column: `eq` and `in` with `json` parameters (TJ9), `is_null`, projection and `count`. Over a JSON column without `path`, `eq` and `in` are now admitted with `json` parameters (changes CU8). Anything else over `json`, and a parameter of another type with a `json` operand, remains an invalid document (`type_mismatch`). |
| TJ9 | **JSON equality**: `eq` and `in` over `json` compare **by meaning**, not by text: two values are equal if they are of the same kind and: two objects have the same property names (decoded, without Unicode normalization) with equal values, in any order; two arrays have the same equal elements in the same order; two numbers have the same exact value (`1`, `1.0`, `1e0` and `10e-1` are equal, and `-0` is `0`); two strings have the same characters after decoding their escapes, without folding; and two booleans are the same. `{"a":1,"b":2}` is equal to `{"b":2,"a":1.0}`. It is the equality that document 13 calls structural, and it does not change the representation equality with which 7.5 stores values (JS5). User: «Por significado (Recomendado)». |
| TJ10 | **`json` parameters**: `{"type": "json"}` is a type of parameter and of element of an `in` list. Its value is written embedded in the document as is, like any JSON value: the rules of the documents read it, so a repeated property is `duplicate_member` and a value that is too deep `too_deep`, by the nesting ceiling of the document that contains it (CU16, CU19). Numbers have no digit limit (JS2). Krummi writes it in the normalized text of JS4 (properties in their order and numbers as they arrived), without spaces. A `null` is the null of the parameter (CS4), not the JSON `null`: there is no parameter with the JSON `null`, because `is_null` and `exists` already distinguish it (TJ7). Vector parameters remain out (17.4). |
| TJ11 | **Quantifiers** (`any`, `all`): `{"op": "any" or "all", "col": ..., "path": [...], "where": <expression>}`, with `path` optional, up to the array. Inside `where`, an operand relative to the element is written with `elem`, a list of 0 to 128 steps from the element, instead of `col` and `path` (`"elem": []` is the element itself, for example each tag of an array of texts), with `read` optional as in TJ6. `where` can also use the columns of the row with `col` and `path`. A quantifier inside `where` takes its array with `elem` instead of `col` and `path`, and the `elem` of its own `where` are relative to its own element. **`any`** is true if some element makes `where` true, and false if none does; an element with `where` unknown does not count. **`all`** is false if some element makes `where` false; if not, unknown if some makes it unknown; if not, true. Over an empty array, `any` is false and `all` true. A single condition is met by a single element: `any` of `producto = 'A' AND cantidad > 5` does not match a row whose `A` has 2 and another product 9. **Without array**: if the column is null, the path is not there or its value is not an array, `any` and `all` are unknown, like any null extraction (document 13); whoever wants those rows asks for them with `exists`. User: «Desconocido (Recomendado)». `not` of a quantifier is its negation in three-valued logic; it is not rewritten as the other quantifier. |
| TJ12 | **Normalization and written form** (extends CU7 and the written form of 17.1): `not` stays over `prefix`, `like`, `exists`, `any` and `all`. The arguments of an `and` or an `or` are sorted: first the operations over an operand, by their operand (those of `elem` before those of `col`; by the name of the column in bytes; by the path step by step, a position before a name, names by their bytes and positions by their value, and a path that is a prefix of another before it; and by `read`, without `read` first and then by the bytes of its written descriptor), then by operation in the order `eq`, `lt`, `le`, `gt`, `ge`, `in`, `prefix`, `like`, `is_null`, `exists`, with its `not` right behind, and then by parameter number; then `any` and after it `all`, each one with its `not` right behind, by their operand and then by their already normalized `where`, compared as a list of one argument with the rules of CU7; and then the nested `and` and `or`, as in CU7. The `where` of a quantifier is normalized with the same rules, and two equal arguments, also two quantifiers, stay as one. When executing, an `in` list over `json` removes the repeated ones by the equality of TJ9. Krummi writes the members in this order: in an expression, `op`, `col` or `elem`, `path`, `read` and then `value`, `values` or `where`; in an element of `columns`, `col`, `path`, `read` and `as`; in an order key, `col`, `path`, `read`, `desc` and `nulls`; in an aggregate, `fn`, `col`, `path`, `read` and `as`; and in `read`, `type` and then `collation`, `precision` and `scale`. |
| TJ13 | **Projection, order and aggregates**: an element of `columns` can be, besides a column name, `{"col": ..., "path": [...], "read": ..., "as": ...}`, with `path` or `read` (at least one) and `as` mandatory (the rules of the column names of 7.1, unique among the columns of the result); the column of the result is named `as`, is of the type of `read` (`string` with its collation) or `json` without it, and always admits nulls. An order key can be `{"col", "path", "read", "desc", "nulls"}` with a `read` of a type that is ordered (not `json`); it is possible to sort by an extraction that is not projected (CU9); two keys with the same operand (`col`, `path` and `read`) are `duplicate_name`. An aggregate can be `{"fn", "col", "path", "read", "as"}`: `count` counts the non-null extractions, also without `read`; `min`, `max`, `sum` and `avg` require a `read` of a type that they admit (CU12), with their rules. The cursor and the typed read read those columns as those of their type (LT2: an extraction without `read` is read as JSON). |
| TJ14 | **Plans** (extends PE2–PE8): `filter` admits the new expressions; `project`, `sort`, `top_k` and `aggregate`, the elements of TJ13. A `top_k` with a key over an extraction gives, instead of that key, the JSON column it comes from, only once (PE5). An extraction projected by `project` is, for the operators above it, a new column with the name `as` and its type (PE5). A range of `table_scan` or `index_scan` can carry, instead of `lower` and `upper`, **`prefix`** (`{"param": i}` of a `string` or `bytes` parameter) or **`like_prefix`** (`{"param": i}` of a `string` pattern), never both, which bound the column following those of `eq` to the values that start with the parameter, or with the literal part of the pattern up to its first unescaped wildcard (empty if it starts with one), folded with the collation of that column; they exclude nulls (IX9), a null parameter matches no entry and a prefix longer than any key does not either, without error. The column must be `string` (or `bytes`, only with `prefix`, with a `bytes` parameter). For the counters (PE18), a range with `prefix` or `like_prefix` starts at a key, in both directions, and adds no points (PE8). An `index_scan` can read a multi-entry index (TJ16): its key is its ordinary columns and then its properties, with the type of their `read`, and its ranges bound it with the rules of PE6; its `cols` (PE3, PE5) can only name its ordinary columns, its included ones and those of the primary key, and it gives one row for each entry that falls in the ranges, so a row of the table comes out once for each entry. A plan that uses a multi-entry index is `plan/1.1`; a `plan/1` that uses it fails with `unsupported_version` at `/krummi`. In `refs`, its columns are the ordinary ones, the JSON column and the included ones (PE2). `key_union` admits **a single input**, and then gives each primary key once, in ascending order (it removes the repeated ones). A plan that uses a multi-entry index for an `any` still needs its `filter` to be exact: Krummi does not check it (CS6). The text explanation (PE14) writes the new operations with their operands and their parameters. The comparison (PE16) compares `json` values by their stored bytes, which are the same with any plan. |
| TJ15 | **Estimates** (ST2, PE12): paths have no statistics, and a JSON column still has none of its own (JS10). The planner does not estimate the selectivity of a condition over an extraction, of `exists`, `all`, nor of an `any` that does not bound a multi-entry index: its confidence is `"upper_bound"` and it counts the rows of its input; there is never an assumed fraction (changes document 13, which gave a default selectivity). A `prefix` over a `string` or `bytes` column with statistics is estimated, with the values, as the interval of the values that start with it, with the statistics of 7.3 over folded forms (IC8): `"estimated"`; without values, `"upper_bound"`, like an interval (PE12). A `like` is estimated, with the values, as an `eq` if its pattern has no unescaped wildcards and as a `prefix` if its only unescaped wildcard is a final `%`; with another pattern, `"upper_bound"`; without values, like an interval, `"upper_bound"`. The estimate of a condition is carried by the node that applies it: the `filter` for its predicate, or the scan for its range; and in an `and`, `or` or `not` it is combined as in 17.2 (PE12). The public estimate of 7.3 does not change. |
| TJ16 | **Multi-entry index** (document 14): an index definition of 7.2 can have, after 0 to 31 ordinary columns of its key, an **`elements`** part: a JSON column, a path of 0 to 128 steps to an array and 1 to 32 **properties** of the element, each one with an `elem` path of 0 to 128 steps from the element, a `read` of a type that is ordered (TJ6) and its direction and its nulls (IX1); the key has at most 32 columns in total, and can have included columns, also the JSON column. Each row has **one entry for each distinct combination** of its ordinary columns and the values of the properties of one of its elements, followed by the primary key, like a non-unique index (IX7); two combinations are the same if they are equal as keys (N5: `-0` is `+0`, two nulls are equal and `ci` or `ci_ai` text is compared by its folded form). A property that is not there, is `null` or is of another kind is **null** in its entry (question 2 of document 14); an element that is not an object gives null in the properties with steps. A row whose column is null, whose path is not there or is not an array, or whose array is empty, has no entries; there is no limit of entries per row other than the size of the row. An entry of more than 2,048 bytes makes the write **fail without effect** with invalid size, and the transaction can commit its other changes, like any index (N7, IX10, IX11; question 1 of document 14); the error carries the data of IX10 with the index and the position in the array of the first element whose entry is too large. Computing the entries of a row uses memory in proportion to the row, whose size is already checked (CS8). The index is maintained **in the same transaction** as the write, like those of 7.2 (N7, IX7; question 5 of document 14): a write applies the difference between the old and the new entries of the row, and the counters of PE18 count as written only the entries that change. It cannot be unique: asking for a unique one fails with invalid schema. Creating, creating if it does not exist (comparing `elements` after the included columns, with the expected and the found as in IX2), describing and dropping the index, and removing or renaming its columns, follow the rules of 7.2 (IX2, IX5, IX6); the JSON column can also be among its included ones. For the IX3 rules on repeated and redundant keys, the key of a multi-entry index is the **full key**: its ordinary columns and its whole `elements` part (the column, the path and each property with its `read`, its direction and its nulls); two indexes have the same key only if they coincide in all that, and then the second fails with the IX3 error for a key equal to that of another index; and a multi-entry index is never redundant with the primary key or with one of its prefixes, because its properties extend the key. User: «Clave completa (Recomendado)». Traversing a multi-entry index with the tables API (IX8) is not admitted: it fails with invalid schema and a new rule, multi-entry index; it is read with queries. The description of the store describes it (TJ19). User, on questions 1, 2 and 5 of document 14 and on uniqueness: «Sí, las cuatro (Recomendado)». |
| TJ17 | **Use of the multi-entry index**: the planner can use it for an `any` over the same column and the same path (an `any` without `path` and an index with an empty path are the same), when its `where`, or one of its `and` branches, bounds its properties in their order (`eq`, `in`, the order comparisons, `prefix` and a `like` with a literal part, with the same `read` and the same collation), and the ordinary columns of its key by conditions of the row outside the quantifier. It reads the entries, removes the repeated rows and checks the whole condition again, so the result is that of traversing the table (CS7). `all`, `not any` and an `any` whose condition does not bound the first column of the key do not use it to bound. The rows examined count the entries it reads (CU16). |
| TJ18 | **Errors** (CU19, PE7): new invalid document codes, in the structure phase: **`invalid_path`**, with the path to the step that fails and, in `expected`, «un nombre o una posición de 0 a 4294967295» and in `found` the step; with the path to `path` or to `elem` and, in `expected`, «de 1 a 128 pasos» («de 0 a 128 pasos» in an `elem` that is not of an `exists`) and in `found` its number, for an empty `path`, an `exists` with an empty `elem` or a path of more steps; and **`misplaced_elem`**, with the path to the operand, in `expected` the member that belongs in that place and in `found` the one that is extra: `col` and `elem` for an `elem` outside a quantifier; `elem` and `col` for a quantifier with `col` inside `where`; and `elem` and `col` or `path` for an `elem` next to one of them. A `path` or an `elem` that is not a list is `wrong_kind`; a member that does not belong (for example `read` in an `and`, or `collation` in a `read` that is not `string`) is `unknown_member`; an element of `columns` without `path` or `read` or without `as`, or an `exists` without `path` or `elem`, is `missing_member`; a `read` with a type that is not one of TJ6, or a `decimal` with a precision or a scale outside N4, is `invalid_type`, and a `collation` that does not exist, `invalid_option`. The other codes of 17.1 and 17.2 carry the data of CU19 and of the plan code table. In the types phase, with `type_mismatch`: `path`, `read` or a quantifier over a column that is not JSON, `exists` with `read`, `prefix` over something that is not `string`, `bytes` or a `string` extraction, `like` over something that is not text, a parameter that does not match the type of its operand, an operation that the type does not admit (TJ8), and a `prefix` or `like_prefix` of a plan over a column of another type or with a parameter of another type. A range with `prefix` or `like_prefix` and also `lower`, `upper` or the other one, or with an `eq` that already covers the whole key, is `invalid_range`. When executing, together with the values of `count`, `offset` and `k` (CU14, PE8), in the order in which they appear in the document, and before the budgets, an invalid `like` or `like_prefix` pattern fails with **invalid value**, with the path of its expression or its range (from `/statement/...` in an execution document), in `found` the pattern and in `expected` «`\` seguido de `%`, `_` o `\`», even if no row is ever compared; also when explaining with values. An invalid multi-entry index definition (without properties, more than 32 columns, a column that does not exist or is not JSON, a path of more than 128 steps, a `read` that is not one of TJ6 or is not ordered, unique) fails with invalid schema and the rule that names it, after the IX3 checks over its ordinary columns. The fluent API that receives a JSON constant that, embedded, would exceed the nesting ceiling fails with `too_deep` when preparing, like PE27, so that every document Krummi writes can be read again. |
| TJ19 | **Documents, versions and format** (CS3, PE22): `query/1.1`, `plan/1.1`, `explain/1.1` and `execution/1.2` add the constructs of TJ1–TJ14, and an execution document whose statement is `query/1.1` or `plan/1.1` is `execution/1.2`; `store/1.1` adds to each multi-entry index the member `elements`, `{"col", "path", "keys": [{"elem", "read", "desc", "nulls"}]}`, after `keys` (its ordinary columns), with all its members always written, also `"path": []`. Krummi writes the lowest version that has the constructs of each document, so the documents of 17.1 and 17.2 keep their bytes. A document that says an earlier version and uses a construct of 17.3 fails like a reader of that version: `unknown_op` with a new operation, `unknown_member` with a new member (`path`, `read`, `elem`, `prefix`, `like_prefix`), `wrong_kind` with an element of `columns` that is an object, `invalid_type` with a `json` parameter, and `invalid_arity` with a one-input `key_union`; an `execution/1` or `execution/1.1` whose statement is `query/1.1` or `plan/1.1` fails with `unsupported_version` at `/statement/krummi` (PE22). The JSON Schema of each type is that of its current version. The catalog stores the new class of index, so the format version becomes `17`: every new store is `17`, and this engine does not open a `16` one (D7, different format). |
| TJ20 | **Measurement** (CS14): two new overhead loads, with the threshold of 0.80 against their direct operation, over a table of 1,000,000 rows with a `u64` key and a JSON column with documents of about 4 KiB of class M of the generator of JS13, with a fixed seed, which have as first property `a` and as last `z`, two integers from 0 to 99 evenly distributed, so each value is held by 1% of the rows: **W36** `consulta-ruta-json-temprana`, a statement that filters by the equality of the `i64` read from the first property, and **W37** `consulta-ruta-json-tardia`, from the last; both traverse the whole table, project the key and read all the rows of their result, with the checksum of their keys equal to that of their reference (CU22); their direct operation traverses the table with 7.1 and reads the property with the navigation of 7.5. The report also shows each one against a traversal of the same table that reads a `string` column with the same text (the floor of JB3), without a threshold. If W37 costs more than twice its floor on Windows or on Linux, 17.3 builds the navigation index D1 of 7.5 (TJ24) and measures W36, W37 and their direct operations again with it; user: «Construir D1 dentro de 17.3». They enter the reduced run with 10,000 rows and without a threshold; Voron and the other engines say `no aplica`. The closing report compares W36, W37, a `prefix` over a text index and an `any` over an array with the same queries in SQLite (`json_extract`, `LIKE` with `case_sensitive_like` and `json_each`), without a threshold, and measures the existing loads before and after with the rule of N11; with D1, also the cost of writing and the stored size of the documents of JS13. |
| TJ21 | **Differences with the design**: compared with documents 4 and 11, `prefix` follows the collation of its operand and does not always compare bytes, and there is no `ci_prefix` (TJ4); compared with document 13, predicates over JSON have no default selectivity (TJ15), array positions are from 0 to 4,294,967,295 and a `-` step is a property name, not an error (JS6); compared with document 14, the multi-entry index gives one entry per distinct combination, is not unique and the plan that uses it checks the whole condition again (TJ14, TJ16, TJ17), instead of giving the exact rows without checking them; compared with document 13, the threshold of D1 stays at the 256 bytes that X4 measured, without a measurement of its own in 17.3 (TJ24). |
| TJ22 | **Tests**: AC-CS1 also generates the operations and operands of 17.3 over `string` columns with the three collations and JSON columns with generated documents (objects, arrays, `null`, numbers in different notations, paths that are not there), with seed 17 and 10,000 queries, like CU23; AC-CS3 also mutates paths, `read`, `elem`, quantifiers and prefix ranges, with 100,000 documents. New test hooks: one that counts the columns the sampling reads (AC-TJ13), one that says whether a stored JSON value carries the D1 index (AC-TJ16) and one that counts the steps of comparing a `like` pattern (AC-TJ2). |
| TJ23 | **Statistics of the multi-entry indexes** (ST1, ST17; changes JS10): each multi-entry index has statistics of its **entries**: their estimated number and, for each prefix of its key from the first column to all of them, those of ST1 if the prefix has one column (fraction of nulls, distinct values, the most frequent and the histogram, over folded forms, IC8) and those of ST17 if it has two or more; each fraction is of the entries, not of the rows. They are built in the same sampling as those of the table (ST3), from the same snapshot and with the same counter (ST4, ST5): from each sampled row only the JSON columns used by its multi-entry indexes are read and their entries are computed as when writing them (TJ16); the sampling still does not read the other JSON columns. Creating the index asks for them like those of an index of 7.2. Those columns are read whole and checked (G6): the exception of ST1 for large values does not apply to them, so sampling a table with large documents costs more. With them, the conditions of an `any` that bound the index are estimated with `"estimated"` with the values, except a bound or a prefix on a key column after the first: that bound does not narrow the estimate, which keeps every entry of the key prefix before it, with `"upper_bound"`, because the statistics do not say how that column is spread within each prefix (user, on 2026-12-09, after the cross review: «Anotar TJ23 (Recomendado)»); and without the values, as a column (PE12): an equality with `"average"` and the others with `"upper_bound"`; the `key_union` that removes the repeated rows has the confidence of its input, and the planner chooses by cost between the multi-entry index and the other paths (CS5). User: «Estadísticas del índice multientrada». They are not read by the public statistics read of 7.3 (ST16). |
| TJ24 | **Navigation index D1** (7.5, document 13), only if W37 asks for it (TJ20): a JSON value is stored with its normalized text, as today (JS4), followed by an index of the containers (objects and arrays) whose text takes more than 256 bytes, the threshold that document 13 measured (X4), marked with the reserved bit of the header; the index counts for the size of the row (E18); reading a property jumps through that index instead of traversing the text. The index changes nothing of what is read: the text, the navigation, the typed read, the equality, the comparison and the output are the same byte by byte, and the maximum of JS2 is still that of the text: if the text with its index does not fit in the row, the value is stored without an index. Every value the engine writes carries its index when it has some container above the threshold and the text with its index fits in the row; if it does not fit, it is stored without it; there are no old values to rebuild, because format `17` is new (TJ19). The stored size and the cost of writing grow; the closing report gives them (TJ20). If W37 does not ask for it, the bit stays reserved and D1 is out. |

*Annotation of 2026-12-10 from the vectors in the queries
([queries-vectors.prd.md](queries-vectors.prd.md), 17.4; Spanish original): TJ12: in the arguments of an `and` or an
`or`, an operand with `distance` goes after the same operand without it, and between two with `distance`, by the
metric in the order `l2`, `dot`, `cosine`, `hamming` and then by the parameter number of `to`; the rest follows TJ12
(VQ12). TJ14: a `top_k` with a distance key gives, instead of that key, the vector column it comes from, only once
(VQ8).*

### Starting state

Verified on 2026-12-08 in the code (HEAD `f69a9ee3`), in the PRDs of the ancestors and siblings and in the design
documents.

| Aspect | Situation |
|---|---|
| Filters | `eq`, `lt`, `le`, `gt`, `ge`, `in`, `is_null`, `and`, `or` and `not`; a comparison is always of a column with a parameter (CU3). Nothing of `prefix`, `like`, paths, `exists`, `any` or `all` exists or is reserved. |
| JSON in queries | A JSON column admits `is_null`, projection (embedded as is in `result/1`, PE17) and `count`; any other operation fails with `type_mismatch` (CU8). There are no `json` or vector parameters: they have no accepted form (CU5, PE17). |
| Plans | Eleven operators (PE3); ranges only have `eq`, `lower` and `upper` (PE6); `key_union` requires two or more inputs (PE4). |
| Documents | `query/1`, `plan/1` and `explain/1` in version 1.0, `execution/1.1`; `store/1`, `result/1` and `comparison/1`. |
| Text | Collations `binary`, `ci` and `ci_ai` with their folded form (7.7); text keys are encoded so that a prefix of the folded form is a prefix of the key. There is no text prefix search or `LIKE`. |
| Stored JSON | Normalized text with a header; the navigation index bit (D1) is reserved and never written, so reading a property traverses the text (7.5). Navigation by properties and positions and typed read as text, boolean, `i64`, `u64`, `f64`, `decimal`, date and instant (JS6, JS7). Up to 256 MiB per value and 128 levels. |
| Indexes | A key of 1 to 32 columns of the table, never JSON or vector (IX1, IX3); entries of up to 2,048 bytes (IX10); synchronous maintenance (IX7); a reserved slot for the condition of a partial index (17.6). There are no multi-entry indexes or indexes over expressions. |
| Statistics | Equality, interval of a column and equality over an index prefix (ST2, ST17, ST18), over folded forms (IC8); nothing for text prefixes or paths; JSON columns have no statistics and are not read when sampling (JS10). |
| Benchmark | Loads W1 to W35; the overhead loads of the queries are W33 to W35 (CU22). There is no JSON load (JS13 measured with an example, without a threshold). The comparison with SQLite exists for W33 to W35. |
| Format | The current format version is `16`. |

## Actors

- **Integrating developer**: filters by prefix, by pattern and by paths of their JSON documents, projects and sorts by
  them, asks about the elements of their arrays and creates multi-entry indexes to make it fast.
- **Agent or tool**: generates documents with the new operands, validates them and fixes them by the path of their
  errors (CS12).
- **Maintainer**: runs the tests, the loads W36 and W37 and the comparison with SQLite on Windows and on Linux, and
  records the decision on D1.

## Flow

1. The application writes a query with `prefix`, `like`, operands with `path` and `read`, `exists`, `any` or `all`,
   with the fluent API or in JSON (TJ1–TJ13).
2. It prepares it: Krummi validates it with the codes of CU19 and TJ18, normalizes it (TJ12) and plans it with the rules
   of TJ15, TJ17 and TJ23.
3. It executes it with its values; an invalid `like` pattern fails before returning the cursor (TJ18). It reads the
   rows, with the extractions projected in their type (TJ13).
4. If it wants, it creates a multi-entry index over the properties of the elements of an array (TJ16); the queries
   with `any` are planned again and can use it (TJ17, [invalidation](queries.prd.en.md#invalidation-of-statements)).
5. It asks for the explanation, sees the prefix ranges, the multi-entry index and the confidence of each estimate, and
   can prepare its plan (TJ14).

## Validations and messages

Those of the ancestors and those of 17.1 and 17.2 apply. This PRD adds, for the library only (the data of each error
in TJ18):

| Situation | Rule | Error class |
|---|---|---|
| A path step that is not a text or an integer from 0 to 4,294,967,295, an empty path or one of more than 128 steps | TJ5, TJ11 | Invalid document, `invalid_path` |
| `path` or `elem` that are not a list | TJ5, TJ11 | Invalid document, `wrong_kind` |
| `elem` outside a quantifier, next to `col` or `path`, or a quantifier with `col` inside `where` | TJ11 | Invalid document, `misplaced_elem` |
| A member that does not belong to its object (`read` in an `and`, `collation` in a `read` that is not `string`) | TJ6, TJ18 | Invalid document, `unknown_member` |
| An element of `columns` without `path` or `read`, or without `as`; an `exists` without steps | TJ7, TJ13 | Invalid document, `missing_member` |
| `read` with a type that is not one of TJ6; a `collation` that does not exist | TJ6 | Invalid document, `invalid_type`, `invalid_option` |
| `path` or `read` over a column that is not JSON; `exists` with `read` | TJ5–TJ7 | Invalid document, `type_mismatch` |
| `prefix` over something that is not `string`, `bytes` or a `string` extraction; `like` over something that is not text | TJ2, TJ3 | Invalid document, `type_mismatch` |
| An operation that the type of the extraction does not admit (for example `lt` over `json`, or `sum` of a text `read`), or a parameter that does not match its operand | TJ8, TJ13 | Invalid document, `type_mismatch` |
| Two order keys with the same operand, or a repeated `as` | TJ13 | Invalid document, `duplicate_name` |
| A `prefix` or `like_prefix` of a plan over a column or with a parameter of another type | TJ14 | Invalid document, `type_mismatch` |
| A range with `prefix` or `like_prefix` next to `lower`, `upper` or the other one, or with an `eq` that covers the whole key | TJ14 | Invalid document, `invalid_range` |
| A `json` parameter with a repeated property or too deep in an execution document | TJ10 | Invalid document, `duplicate_member` or `too_deep` |
| A construct of 17.3 in a document of an earlier version | TJ19 | Invalid document, the code of TJ19 |
| A `like` or `like_prefix` pattern with `\` followed by another character or at the end | TJ3, TJ18 | Invalid value, when executing or explaining with values |
| A write that leaves a multi-entry index entry of more than 2,048 bytes | TJ16 | Invalid size; the write has no effect |
| An invalid multi-entry index definition (without properties, more than 32 columns, a column that is not JSON, a `read` that is not ordered, unique) | TJ16 | Invalid schema |

Null extractions, paths that are not there and values of another kind are never an error (TJ6).

## Output

Existing output keeps its form and its bytes: the documents of 17.1 and 17.2 are still written with their version
(TJ19). Examples of the new forms, which the reference documents of the execution fix:

A query over `pedidos(id u64, cliente string ci, doc json)` with a prefix, a pattern, a path read as an instant and an
`any` over the lines:

```json
{"krummi":"query/1.1","table":"pedidos",
 "params":[{"type":"string"},{"type":"string"},{"type":"timestamp"},{"type":"string"},{"type":"i64"}],
 "root":{"op":"project","columns":["id",{"col":"doc","path":["envio","fecha"],"read":{"type":"timestamp"},"as":"enviado"}],
  "input":{"op":"filter","predicate":{"op":"and","args":[
   {"op":"prefix","col":"cliente","value":{"param":0}},
   {"op":"like","col":"doc","path":["nota"],"read":{"type":"string","collation":"ci"},"value":{"param":1}},
   {"op":"ge","col":"doc","path":["envio","fecha"],"read":{"type":"timestamp"},"value":{"param":2}},
   {"op":"any","col":"doc","path":["lineas"],"where":{"op":"and","args":[
     {"op":"eq","elem":["producto"],"read":{"type":"string","collation":"binary"},"value":{"param":3}},
     {"op":"gt","elem":["cantidad"],"read":{"type":"i64"},"value":{"param":4}}]}}]},
   "input":{"op":"scan"}}}}
```

(It is the query as it was built, not normalized, and without spaces or line breaks in Krummi's form, CS4; here it is
split to read it.) A `json` parameter in an execution document: `"args":[{"talla":"M","color":"rojo"}]`; the null of the
parameter, `null`.

A multi-entry index in `store/1.1`:

```json
{"name":"pedidos_lineas","id":"3f9a0c51e2b74d86","unique":false,"keys":[],
 "elements":{"col":"doc","path":["lineas"],"keys":[
   {"elem":["producto"],"read":{"type":"string","collation":"binary"},"desc":false,"nulls":"first"},
   {"elem":["cantidad"],"read":{"type":"i64"},"desc":false,"nulls":"first"}]},
 "include":[]}
```

A prefix range in a plan: `{"prefix":{"param":0}}`; one with the literal part of a pattern after fixing a column:
`{"eq":[{"param":1}],"like_prefix":{"param":2}}`. In the explanation, `confidence` takes the values of PE12 with the rules
of TJ15. An extraction projected without `read` is written in `result/1` as a `json` column (PE17), and a null
extraction, `null`.

Zero-copy reads (D11, AC-CS10): an extraction without `read`, and a `string` one whose string has no escapes, point to
engine memory, like a JSON value of a row; a string with escapes, as in JS7, and the values of the other `read` types
are copies owned by the application.

## Reuse

- The folded form, its rules and the order of the text keys of 7.7, for `prefix`, `like` and the prefix ranges (IC2,
  IC3, IC7, IC8).
- The navigation and the typed read of 7.5 (JS6, JS7), for the extractions; its normalized form (JS4), to write the
  `json` parameters.
- The indexes of 7.2 (definition, creation, synchronous maintenance, size of the entries, schema rules) for the
  multi-entry index, and the sampling and the statistics of 7.3 (ST1, ST3, ST17) for its own.
- The design of the navigation index D1 of document 13 and its reserved header bit (7.5), if W37 asks for it.
- The phases, the codes and the error object of 17.1 (CU19), the operators, ranges, validation, counters and
  explanation of 17.2 (PE3–PE18), and `key_union` to remove the repeated rows.
- The document generator of JS13 for W36 and W37, and the comparison with SQLite of CU22.

## Out of scope

- Operations that compare with another collation than that of the operand (`cs_like`, `ci_prefix`, a collation per
  operation) and `ILIKE`; an escape character chosen by the query; regular expressions (out of scope of the parent);
  `like` over `bytes`.
- Paths with wildcards, recursive descent, filters inside the path or a path text such as JSONPath; counting the
  elements of an array or reading its length; traversing the properties of an object with a quantifier; functions that
  modify a JSON.
- Comparing a property of an element with a column of the row or with another property (17.5, CU3); referring to the
  element of an outer quantifier from a nested one.
- Sorting or comparing `json` values by order; `min` and `max` of `json`; using extractions as grouping keys, of
  `DISTINCT` or of a join (17.8, 17.9).
- Typed reads such as `i8` to `i32`, `f32`, `uuid`, `time`, `duration` and `bytes` (*Out of scope* of 7.5).
- Statistics of paths without a multi-entry index, reading those of a multi-entry index through the public API,
  indexes over expressions and partial ones, and other classes of index over JSON (inverted): 17.6.
- Traversing a multi-entry index with the tables API (IX8).
- A unique multi-entry index, with more than one array or with nested arrays (a path that crosses an array inside
  another); using the multi-entry index for `all`, `exists` or `is_null`.
- The navigation index D1 of 7.5 if W37 does not ask for it (TJ20, TJ24); the binary form B of document 13.
- Changes in the public estimate of 7.3.
- Vectors and distances in queries (17.4), expressions and comparisons between columns (17.5).
- Full-text search (out of scope of the parent).

## Left to the implementation

- How `prefix`, `like` and paths are evaluated, and whether folding is done once per row or per comparison, as long as
  the result is that of TJ2–TJ11 and the cost of `like` that of TJ3.
- When the planner uses a prefix or pattern range, an ordinary index or a multi-entry one, by its cost model (CS5), and
  how it goes from the estimated entries of a multi-entry index to rows (TJ23).
- The internal representation of the multi-entry index entries, of its definition in the catalog and of the D1 index
  inside a JSON value.
- How the number of entries of a multi-entry index and its statistics are estimated, with the precision of those of 7.3.
- The Rust names of the operations of the fluent API and of the multi-entry index definition (D8 of the parent).

## Acceptance criteria

Those of the ancestors apply; AC-CS1, AC-CS2, AC-CS3, AC-CS4, AC-CS6, AC-CS7, AC-CS8, AC-CS10, AC-CS14 and AC-CS17 are
repeated with the constructs of 17.3: AC-CS4 with creating and dropping a multi-entry index that a plan uses; AC-CS6
with the `nodes` and `depth` budgets filled with nested quantifiers and with `max_lookup_points` in a plan with prefix
ranges; and AC-CS10 with the extractions of [Output](#output).

1. **AC-TJ1** — Given `string` columns `binary`, `ci` and `ci_ai` with texts with capitals, accents, `ß` and decomposed
   forms, and a `bytes` column, when they are filtered with `prefix`, then exactly the values whose folded form starts
   with that of the prefix match, with the example of TJ2; the empty prefix matches all the non-null ones; a null gives
   unknown; and the result is the same with a plan that traverses the table, one with a `prefix` range of an index and
   a prefix of more than 2,048 folded bytes (TJ2, TJ4, TJ14).
2. **AC-TJ2** — Given patterns with `%`, `_`, `\%`, `\_`, `\\`, without wildcards and with several `%`, when filtering
   with `like` over the three collations, then it matches what TJ3 says, also `stra__e` with `Straße` in `ci`; a
   pattern with `\` followed by another character or at the end fails when executing with invalid value, the path of the
   expression, the pattern in `found` and the `expected` of TJ18, without returning a cursor, even if the table is
   empty; and the pattern `%a%a%a%a%a%a%a%a%b` over a text of 100,000 `a` gives no more steps than the product of their
   lengths, according to the hook of TJ22 (TJ3, TJ18).
3. **AC-TJ3** — Given JSON documents with objects, arrays, `null`, numbers `1`, `1.0` and `1e0`, dates and instants with
   zone and properties that are not there, when extractions with each type of `read` are filtered, projected, sorted and
   aggregated, then they give the values of JS7, null where TJ6 says so and no error; a step over something that is not
   an object or array gives not there; and the typed read of the cursor reads each column in its type (TJ5, TJ6, TJ13).
4. **AC-TJ4** — Given a path with `null`, one that is not there, a stored document that is `null` and a null column,
   when they are filtered with `exists` and with `is_null`, then they give the values of TJ7 and none is unknown.
5. **AC-TJ5** — Given pairs of JSON values equal by meaning and different by text (property order, numbers in another
   notation, escapes) and different pairs (another array order, `"1"` and `1`), when they are compared with `eq` and
   `in` and `json` parameters, then the equal ones match and the different ones do not (TJ9, TJ10).
6. **AC-TJ6** — Given arrays with elements that meet the condition, do not meet it or leave it unknown, empty arrays,
   paths that are not there, values that are not arrays and null columns, when they are filtered with `any`, `all` and
   their `not`, and with nested quantifiers and conditions that mix `elem` and `col`, then each row gives what TJ11
   says; and `any` of two conditions does not match a row that meets each one in a different element.
7. **AC-TJ7** — Given queries with the operations of 17.3 in any order, with `not` and repeated arguments, when they are
   validated without executing, then they return the normalized form and the bytes of TJ12, and two queries that only
   differ in the order of their arguments give the same bytes.
8. **AC-TJ8** — Given invalid documents, one for each row of [Validations and messages](#validations-and-messages) that
   is of a document, when they are prepared, then they fail with their class, their code, their path, `expected` and
   `found` (those of TJ18 for the new codes and those of CU19 and PE7 for the others), with the precedence of CU19.
9. **AC-TJ9** — Given a table with a multi-entry index over two properties of the elements of an array, with rows whose
   elements repeat values (also `Ana` and `ANA` in a `ci` property), lack a property, have it of another kind, are not
   objects, or whose array is empty, is not there or is null, when a plan reads the index with an `index_scan` without
   ranges and with ranges over its properties, also with `{"is_null":true}`, then it gives exactly one row for each
   entry of TJ16; when rows are inserted, updated and deleted, then those plans see the entries of the last version of
   each row in the same transaction, and the counters of PE18 count as written only the entries that change; and when a
   write would leave an entry of more than 2,048 bytes, then it fails without effect with invalid size and the
   transaction commits its other changes (TJ14, TJ16).
10. **AC-TJ10** — Given a table of 100,000 rows with statistics in which the product sought is in 10 rows, and a query
    with an `any` that bounds with `eq` the first property of a multi-entry index, when it is explained with values,
    then its plan reads the multi-entry index, with confidence `"estimated"` in its `index_scan` (TJ23), and when
    executing it the counters of PE18 give lookups in that index; when it is executed and compared (PE16) with the
    reference query, then the result is admissible and each row comes out once; and a query with `all` or `not any`
    over the same array does not read the index (TJ14, TJ17).
11. **AC-TJ11** — Given plans with `prefix` and `like_prefix` ranges (also with a pattern that starts with `%`, a null
    parameter and a prefix of more than 2,048 bytes), a one-input `key_union` and an `index_scan` over a multi-entry
    index, when they are prepared and executed, then they give what TJ14 says; and with a `prefix` over an `i64` column
    it fails with `type_mismatch`, in another plan next to `lower` with `invalid_range`, in another with `cols` that the
    multi-entry index does not give with `unavailable_column`, and a `plan/1` that uses a multi-entry index with
    `unsupported_version` (TJ14, TJ18).
12. **AC-TJ12** — Given queries explained with and without values over a table with statistics, each one with a
    predicate of a single condition, when the condition is a `prefix`, a `like` without wildcards, with a final `%` and
    with another pattern, a condition over an extraction, `exists`, `all` and an `any` without a multi-entry index, then
    the confidence of each node is that of TJ15: `"estimated"` in the `prefix` and in the `like` that can be estimated
    with values, and `"upper_bound"`, with `est_rows` equal to the rows of its input, in the others, also in every
    `like` explained without values, whose pattern is not known, in the node that applies the condition (TJ15).
13. **AC-TJ13** — Given a table with a multi-entry index and a JSON column without one, when it is analyzed, then a query
    that bounds the index is explained with `"estimated"` in its `index_scan`, and before analyzing it waits for the
    sampling as ST3; and the hook of TJ22 shows that the sampling reads the column of the index and not the other one;
    and estimating, reading the statistics or analyzing that JSON column still fails with invalid schema (JS10, TJ23).
14. **AC-TJ14** — Given documents of 17.1 and 17.2, when they are read and written again, then they keep their version
    and their bytes; a document of an earlier version with each construct of 17.3 fails with the code of TJ19; the
    reference documents of 17.3 pass their JSON Schema; and a new store has format version `17` and a `16` one is not
    opened, with different format (TJ19).
15. **AC-TJ15** — Given W36 and W37, when the full benchmark is run on Windows and on Linux, then the report gives the
    ratio of each one against its direct operation and whether it reaches 0.80, and against its `string` floor; the
    closing report records whether W37 exceeds twice its floor and, if it does, the measurements of W36 and W37 with D1,
    the cost of writing and the stored size; and it includes the comparison with SQLite and the measurements before and
    after N11 (TJ20).
16. **AC-TJ16** — Only if D1 is built (TJ24): given the documents of the tests of 7.5 and of 17.3, with containers above
    and below 256 bytes, when they are stored and read, navigated, extracted, compared and projected, then they give the
    same bytes and values as without D1; according to the hook of TJ22, those that have a container of more than 256
    bytes and fit in the row with it carry the index, and the others do not; and the largest value that fits in a row
    (that of the tests of 7.5), with a container of more than 256 bytes, is stored without an index and is read the same.
17. **AC-TJ17** — Given AC-CS1 and AC-CS3 with the generators of TJ22, when they are run, then all the results are
    admissible and no mutated document ends in a panic (TJ22).

## Annotations to other PRDs

This PRD changes or refines rules of earlier documents, which will carry the annotations of the day it closes (in their
translations too):

- Queries, CS3 and CS4: there are `json` parameters (TJ10); the versions of TJ19. CS1: the operands of 17.3 are paths
  with `path`, `read` and `elem`.
- Queries, CS3 and the *Fixes* cell of 17.3: the names of the case-sensitive and case-insensitive text operations are
  the same, `prefix` and `like`, with the collation of the operand; there is no `cs_like` (TJ4).
- Single-table queries, CU3, CU4, CU5, CU6 (the form of `json` values), CU7, CU8, CU9, CU10, CU12, CU14 (the order of
  admission), CU20 (`store/1.1` and the multi-entry indexes), the written form and the table of codes: the operations,
  operands, parameters, normalization, written form and codes of TJ2–TJ13 and TJ18; `eq` and `in` are admitted over
  `json` (TJ8).
- Plans and explanation, PE2, PE3, PE4, PE5, PE6, PE8, PE12, PE14, PE16, PE17 (`json` parameters no longer remain
  out), PE18, PE22 and the table of codes: the `prefix` and `like_prefix` ranges, `index_scan` over a multi-entry index,
  a one-input `key_union`, the columns of `top_k` with extractions, the counters, the estimates and the versions (TJ14,
  TJ15, TJ18, TJ19, TJ23).
- Tables, N7, and indexes, IX1, IX2, IX3 (the JSON column of `elements` can be among the included ones, and repeated and
  redundant keys compare the full key), IX6, IX7 (one entry per distinct combination), IX8 (does not traverse a
  multi-entry index), IX9, IX10 and IX11 (the data and the effect of an entry that is too large): an index definition
  can have an `elements` part over a JSON column (TJ16); a JSON column still cannot be an ordinary column of the key; a
  prefix of a plan longer than a key is not an error (TJ14).
- JSON columns, JS10: the sampling reads the JSON columns that multi-entry indexes use, for their statistics (TJ23); the
  JSON column still has no statistics of its own. JS4 and its reserved bit: D1, if W37 asks for it (TJ20, TJ24).
  *Out of scope*: equality by meaning, paths, quantifiers and typed read in queries are covered by 17.3; statistics of
  paths without an index, by 17.6.
- Statistics, ST1, ST3 and ST17: multi-entry indexes have statistics of their entries, also of a prefix of a column,
  built in the same sampling, which reads their JSON columns whole and checked (TJ23).
- Collation, *Out of scope*: the text prefix and `LIKE` are covered by 17.3 (TJ2–TJ4).
- Root parent, D7: the format version becomes `17` (TJ19).
- Design, documents 4, 11, 13 and 14: the differences of TJ21.

## References

- Parent: [queries.prd.en.md](queries.prd.en.md) v1.0 (CS1–CS14, split); root: [krummi.prd.en.md](../krummi.prd.en.md)
  (D7, D8, D11, G3, G6)
- Siblings: [queries-single-table.prd.en.md](queries-single-table.prd.en.md) (CU1–CU24),
  [queries-plans-explain.prd.en.md](queries-plans-explain.prd.en.md) v1.2 (PE1–PE27),
  [queries-typed-rows.prd.en.md](queries-typed-rows.prd.en.md) (LT2, LT6),
  [queries-row-cursor.prd.en.md](queries-row-cursor.prd.en.md)
- Tables: [tables.prd.en.md](../tables/tables.prd.en.md) (N5, N7, annotation of 2026-11-12),
  [tables-indexes.prd.en.md](../tables/tables-indexes.prd.en.md) (IX1–IX11),
  [tables-statistics.prd.en.md](../tables/tables-statistics.prd.en.md) (ST1–ST5, ST16–ST18),
  [tables-json.prd.en.md](../tables/tables-json.prd.en.md) (JS2, JS4–JS7, JS10, JS13),
  [tables-collation.prd.en.md](../tables/tables-collation.prd.en.md) (IC2, IC3, IC7, IC8)
- Benchmark: [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md) (K13, N11 of the tables)
- Design: [docs/design/tables/README.md](../../../design/tables/README.md) and its documents 4, 11, 13 (paths,
  quantifiers, JB3, D1) and 14 (multi-entry index, questions 1, 2 and 5)

## Elaboration time

Measured from the Claude Code session history. When the person takes more than 10 min to reply, 10 min count and the rest is discarded as idle time. Interventions: messages and answers from the person after the initial request.

| Session | Start | Wall clock | Discarded | Active | Agent | Person | Interventions |
|---|---|---|---|---|---|---|---|
| debc9cb4 | 2026-12-08 05:11 UTC+00:00 | 1 h 7 min | 0 min | 1 h 7 min | 50 min | 17 min | 9 |

<!-- prd-time: [{"session": "debc9cb4-89de-4c8c-a7c0-751d9a157671", "start": "2026-12-08T05:11:50.320000+00:00", "wall": 4024, "discarded": 0, "agent": 2981, "human": 1043, "interventions": 9, "idle_minutes": 10}] -->
