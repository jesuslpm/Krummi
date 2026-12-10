# Queries

A **query** says which rows of one table you want: filtered, sorted, limited, with some of their columns or with
aggregates over all the filtered rows. You write it as a JSON document or build it with a fluent Rust API; Krummi
validates it, plans it by cost over the primary key, the indexes or the whole table, and returns the rows through a
cursor. Queries live in the crate `krummi-query`, next to `krummi`. This guide covers the documents, the plans that say
how to run a query, the explanation of a statement, preparing and executing them, the cursor, the planner, the budgets
and the cancellation, the usage counters, the execution sink, the errors, the bounded execution and the comparison, and
the functions for tools and agents. Queries of several tables, writes and grouping come in later versions.

## Quick path

1. Build a query with `krummi_query::fluent` (or write its `query/1` document).
2. Run it in a read or a write transaction with `query.run(&tx, &options)`, or prepare it once with
   `krummi_query::prepare(&tx, document)` and execute the statement many times with new values.
3. Read the cursor's rows with `next()`, one at a time, until it gives none.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};
use krummi_query::fluent::{col, desc, table};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("country", ColumnType::String),
            Column::new("total", ColumnType::I32),
        ],
        &["id"],
    );
    let customers = write.open_table_with("customers", TableMode::CreateNew(&schema))?;
    for (id, country, total) in [(1, "ES", 40), (2, "PT", 10), (3, "ES", 75), (4, "ES", 5)] {
        let row = [("id", Value::I64(id)), ("country", Value::String(country.into())), ("total", Value::I32(total))];
        write.insert_row(&customers, &row)?;
    }
    let by_country = IndexDefinition::new("by_country", vec![IndexKey::new("country")]);
    write.create_index(&customers, &by_country, IndexMode::CreateNew)?;
    write.commit()?;

    // The two largest totals of Spain.
    let query = table("customers")
        .filter(col("country").eq("ES"))
        .sort([desc("total")])
        .limit(2)
        .project(["id", "total"]);
    let read = store.read()?;
    let mut cursor = query.run(&read, &Default::default())?;
    let mut found = Vec::new();
    while let Some(row) = cursor.next()? {
        found.push((row.value(0).unwrap().into_owned(), row.value(1).unwrap().into_owned()));
    }
    assert_eq!(found, [(Value::I64(3), Value::I32(75)), (Value::I64(1), Value::I32(40))]);
    Ok(())
}
```

## Documents

A `query/1` document names its table, declares its parameters and gives a chain of nodes from the root down to a
`scan`. Every constant is a parameter: a document holds no values. This is the same query as above, as Krummi writes
it (without the spaces):

```json
{ "krummi": "query/1", "table": "customers",
  "params": [ { "type": "string" }, { "type": "u64" } ],
  "root": { "op": "project", "columns": [ "id", "total" ],
    "input": { "op": "limit", "count": { "param": 1 },
      "input": { "op": "sort", "keys": [ { "col": "total", "desc": true, "nulls": "first" } ],
        "input": { "op": "filter",
          "predicate": { "op": "eq", "col": "country", "value": { "param": 0 } },
          "input": { "op": "scan" } } } } } }
```

| Node | Members | Notes |
|---|---|---|
| `scan` | — | The table's rows; the chain ends with it. |
| `filter` | `predicate` | Optional, right above the `scan`. |
| `aggregate` | `aggregates`: `{"fn", "col", "as"}` | `count`, `min`, `max`, `sum`, `avg`; ends the chain, so no sort, limit or projection with it. One row. |
| `sort` | `keys`: `{"col", "desc", "nulls"}` | `desc` false and `nulls` `"first"` when left out. Ties come in any order. |
| `limit` | `count`, `offset` | Parameters of type `u64`, at least one of the two. |
| `project` | `columns` | The result's columns, in that order; without it, all the table's columns. |

The nodes go, from the scan up, in the order `filter`, then `aggregate`, or `sort`, `limit`, `project`, each at most
once; another order is an invalid document (`invalid_chain`).

The expressions of a `filter` compare a column with a parameter: `eq`, `lt`, `le`, `gt`, `ge` (with `value`), `in`
(with `values`, a parameter of type list), `is_null`, and the combinations `and`, `or` (two or more `args`) and `not`
(`arg`). There is no `ne` or `between`: the fluent API writes them as `not` of `eq` and as `and` of `ge` and `le`.
Comparisons use the order of the column's type (N5): `-0` equals `+0`, every NaN is equal to NaN and above `+∞`, text
of a `ci` or `ci_ai` column compares by its folded form, and a `uuid` column by its order. A null on either side makes a
comparison unknown, and a filter keeps only the rows its predicate makes true (three-valued logic, as in SQL).

### Text conditions: `prefix` and `like`

Two more expressions compare a text with a parameter (from `query/1.1` and `plan/1.1`):

- `{"op": "prefix", "col": ..., "value": {"param": i}}` is true when the column's value **starts with** the parameter:
  on a `string` column with a `string` parameter, or on a `bytes` column, byte by byte, with a `bytes` parameter. The
  empty prefix is true on every value that is not null, and a prefix longer than every value matches none, without an
  error.
- `{"op": "like", "col": ..., "value": {"param": i}}` is true when the column's value, a `string`, **matches the
  pattern** of a `string` parameter from start to end: `%` matches any sequence of zero or more characters, `_`
  exactly one, and any other character itself. `\` is the escape: `\%`, `\_` and `\\` are a literal `%`, `_` and `\`;
  a `\` before any other character or at the end of the pattern makes it invalid, so that every pattern has one
  meaning.

Both compare with the **column's collation**, as `eq` does: the folded form of the value starts with, or matches, the
folded form of the parameter. With the prefix `Jose`, a `binary` column matches `Jose` and `Josefa`; a `ci` column
also `JOSE` and `josefa`; a `ci_ai` column also `José` and `JOSÉ`. A character is one Unicode scalar of the folded
form: `like` folds the value whole and the pattern literal run by literal run (the text between two wildcards), so in a
`ci` column `stra_e` does not match `Straße` (folded `strasse`) and `stra__e` does. A null on either side makes them
unknown, and `not` of one stays as it is when Krummi normalizes the predicate. Comparing a value with a pattern costs
at most in proportion to the product of their lengths, whatever the pattern. The fluent API has `col(..).prefix(..)`
and `col(..).like(..)`:

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Collation, Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::fluent::{col, table};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("name", ColumnType::String).with_collation(Collation::Ci),
        ],
        &["id"],
    );
    let people = write.open_table_with("people", TableMode::CreateNew(&schema))?;
    for (id, name) in [(1, "Josefa"), (2, "JOSE"), (3, "Straße"), (4, "Ana")] {
        write.insert_row(&people, &[("id", Value::I64(id)), ("name", Value::String(name.into()))])?;
    }
    write.commit()?;
    let ids = |query: krummi_query::fluent::QueryBuilder| -> Result<Vec<Value<'static>>, krummi::Error> {
        let read = store.read()?;
        let mut cursor = query.project(["id"]).run(&read, &Default::default())?;
        let mut ids = Vec::new();
        while let Some(row) = cursor.next()? {
            ids.push(row.value(0).unwrap().into_owned());
        }
        Ok(ids)
    };
    assert_eq!(ids(table("people").filter(col("name").prefix("jose")))?, [Value::I64(1), Value::I64(2)]);
    assert_eq!(ids(table("people").filter(col("name").like("stra__e")))?, [Value::I64(3)]);
    assert_eq!(
        table("people").filter(col("name").like("a%")).document(),
        r#"{"krummi":"query/1.1","table":"people","params":[{"type":"string"}],"root":{"op":"filter","predicate":{"op":"like","col":"name","value":{"param":0}},"input":{"op":"scan"}}}"#
    );
    Ok(())
}
```

`prefix` on another type, `like` on anything but `string`, or a parameter of another type fails with `type_mismatch`.
An invalid pattern is a value, not part of the document: it fails when the execution is admitted, with invalid value,
the path of its `like` expression, the pattern in `found` and `\ followed by %, _ or \` in `expected`, even over an
empty table and without a cursor; also when explaining with values. It is checked with the null `count`, `offset` and
`k`, in the order the document has them, and before the budgets.

With the values, the planner may read a `prefix` as an interval of the primary key or of an index whose next key column
is that column, and a `like` as the interval of its pattern's literal part, up to its first unescaped wildcard, with
the `like` checked again over its rows; it chooses by cost, as for any other path. An explanation estimates a `prefix`
with the values as the interval of the values that start with it, and a `like` without unescaped wildcards as an
equality, or whose only one is a final `%` as a prefix, all with `estimated`; any other `like`, and every one without
values, counts the rows of its input with `upper_bound`.

### JSON extractions: `path`, `read` and `exists`

From `query/1.1` and `plan/1.1`, an operand on a `json` column can take a **path** into the document and a typed
**read** of the value there (TJ5–TJ8):

- `"path": [...]` is a list of 1 to 128 steps, each a property name (a string, compared after decoding its escapes) or
  an array position from 0 to 4294967295 (an integer without sign, fraction or exponent: `-0`, `1.0` and `1e0` are not
  positions). A step on something that is not an object or an array, a missing property or a position past the end
  finds nothing, and so do the steps after it. `"path": []` is an invalid document: leave `path` out for the whole
  value.
- `"read": {"type": ...}` reads the value as `string` (with `"collation"` `binary`, `ci` or `ci_ai`, `binary` when left
  out and always written), `bool`, `i64`, `u64`, `f64`, `decimal` (with `precision` and `scale`), `date` or
  `timestamp`, with the rules of the typed reads of JSON values (see the JSON guide). Without `read` the extraction is
  JSON. `read` also works without `path`, on the whole value.

The extraction is **null** when the column is null, the path finds nothing, the value there is JSON's `null`, or, with
`read`, the value is of another class or does not fit the type; it is never an error. With `read`, an extraction takes
everything a column of its type takes: comparisons, `in`, `is_null`, `prefix` and `like` on a `string`, sort keys,
`count`, `min`, `max`, and `sum` and `avg` on numbers. Without `read` it takes what a `json` column takes: `eq` and `in`
with `json` parameters, `is_null`, the projection and `count`. `{"op": "exists", "col": ..., "path": [...]}` is true when
the path is there, even when its value is JSON's `null`, and false otherwise, also on a null column: it is never
unknown, so with `is_null` on the same path an application tells JSON's `null` from a missing property.

A `json` parameter (`{"type": "json"}`, also as the element of a list for `in`) holds any JSON value, embedded in
`args` as it is and written in its normalized text, without spaces; a `null` is the parameter's null, not JSON's
`null`. `eq` and `in` on JSON compare **by meaning**: objects with the same properties in any order, arrays with equal
elements in the same order, numbers by their exact value (`1`, `1.0`, `1e0` and `10e-1` are equal) and strings after
decoding their escapes. So `eq` and `in` with a `json` parameter also work on a `json` column without a path.

An item of `columns` can be `{"col", "path", "read", "as"}`, with `path` or `read` and the name `as` of its result
column, of the type of its read or `json`, always nullable; a sort key can be `{"col", "path", "read", "desc", "nulls"}`
with a `read`, and an aggregate `{"fn", "col", "path", "read", "as"}`. Two sort keys on the same operand, or a repeated
`as`, are `duplicate_name`. The planner applies conditions on extractions as residual filters, with an `upper_bound`
estimate. The fluent API has `col(..).path(..)`, `.read(..)`, `.exists()` and `.named(..)`, and a JSON value of the
tables is a `json` constant:

```rust
use krummi::table::json::{Json, JsonRead};
use krummi::table::value::{ColumnType, Value};
use krummi::{Collation, Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::fluent::{Constant, asc, col, table};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![Column::new("id", ColumnType::I64).not_null(), Column::new("doc", ColumnType::Json)],
        &["id"],
    );
    let t = write.open_table_with("orders", TableMode::CreateNew(&schema))?;
    for (id, doc) in [(1, r#"{"city":"Oslo","total":30}"#), (2, r#"{"city":"oslo","total":12.0,"note":null}"#),
        (3, r#"{"city":"Lima"}"#)] {
        write.insert_row(&t, &[("id", Value::I64(id)), ("doc", Value::Json(Json::new(doc)))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let rows = |query: krummi_query::fluent::QueryBuilder| -> Result<Vec<String>, krummi::Error> {
        let mut cursor = query.run(&read, &Default::default())?;
        let mut out = Vec::new();
        while let Some(row) = cursor.next()? {
            let values: Vec<String> = row.values().iter().map(krummi_query::value_text).collect();
            out.push(values.join(","));
        }
        Ok(out)
    };
    let city = col("doc").path(["city"]).read(JsonRead::String(Collation::Ci));
    let query = table("orders")
        .filter(city.clone().eq("OSLO"))
        .sort([asc(col("doc").path(["total"]).read(JsonRead::F64))])
        .project([col("doc").path(["total"]).read(JsonRead::I64).named("total")]);
    assert_eq!(rows(query.clone())?, [r#""12""#, r#""30""#]);
    assert_eq!(
        query.document(),
        r#"{"krummi":"query/1.1","table":"orders","params":[{"type":"string"}],"root":{"op":"project","columns":[{"col":"doc","path":["total"],"read":{"type":"i64"},"as":"total"}],"input":{"op":"sort","keys":[{"col":"doc","path":["total"],"read":{"type":"f64"},"desc":false,"nulls":"first"}],"input":{"op":"filter","predicate":{"op":"eq","col":"doc","path":["city"],"read":{"type":"string","collation":"ci"},"value":{"param":0}},"input":{"op":"scan"}}}}}"#
    );
    // `exists` tells JSON's null from a missing property; a JSON constant compares by meaning.
    assert_eq!(rows(table("orders").filter(col("doc").path(["note"]).exists()).project(["id"]))?, [r#""2""#]);
    let same = Constant::try_from(Value::Json(Json::new(r#"{"total":30.0,"city":"Oslo"}"#)))?;
    assert_eq!(rows(table("orders").filter(col("doc").eq(same)).project(["id"]))?, [r#""1""#]);
    Ok(())
}
```

A step that is not a name or a position, an empty path or one of more than 128 steps fails with `invalid_path`; a
`path` that is not a list with `wrong_kind`; an item of `columns` without `path` and `read`, or without `as`, or an
`exists` without `path`, with `missing_member`; a `read` of another type with `invalid_type`, and an unknown collation
with `invalid_option`. `path` or `read` on a column that is not JSON, `exists` with `read`, an operation the
extraction's type does not take, or a parameter that does not match it fails with `type_mismatch`.

### Quantifiers: `any` and `all`

From `query/1.1` and `plan/1.1`, `{"op": "any", "col": ..., "path": [...], "where": ...}` and the same with `"all"` test
a condition on each element of an array in a JSON column (TJ11), with `path` optional up to the array. Inside `where`,
an operand on the element is written with **`elem`**, a list of 0 to 128 steps from the element, instead of `col` and
`path`: `"elem": []` is the element itself (each tag of an array of texts), and `read` works on it as on an extraction.
`where` can also use the row's columns with `col` and `path`. A quantifier inside `where` takes its array with `elem`
instead of `col` and `path`, and the `elem` operands of its own `where` are relative to its own element. `exists` takes
`elem` with at least one step.

The results follow three-valued logic. `any` is true when some element makes `where` true and false when none does;
an element whose `where` is unknown does not count. `all` is false when some element makes `where` false; otherwise
unknown when some element makes it unknown; otherwise true. On an empty array `any` is false and `all` true. One
element has to meet the whole condition: `any` of `p = 'A' and c > 5` does not match a row whose `A` line has 2 and
another line 9. When there is **no array** (a null column, a path that finds nothing, or a value that is not an array),
both are unknown, like any null extraction; `exists` on the path asks for those rows. `not` of a quantifier is its
negation in three-valued logic, never rewritten as the other quantifier. The planner applies a quantifier as a residual
filter, with an `upper_bound` estimate, and reads the elements in place, without copying them. An `any` over the array
of a [multi-entry index](indexes.md#multi-entry-indexes) can also read that index (see [the planner](#the-planner)).

In the normalized form the quantifiers go after the leaves of an `and` or an `or`: the `any` first and then the `all`,
each with its `not` right behind, ordered by their array operand and then by their normalized `where`; `elem` operands
go before `col` ones. A quantifier writes its members as `op`, `col` or `elem`, `path`, then `where`, and a leaf on the
element writes `elem` where a column's leaf writes `col`. The explanation shows `any(doc["lines"]: elem["c"]::i64 > $0)`.
The fluent API has `any(array, condition)`, `all(array, condition)` and `elem(steps)`, an operand that takes `.read(..)`
and the conditions of a column:

```rust
use krummi::table::json::{Json, JsonRead};
use krummi::table::value::{ColumnType, Value};
use krummi::{Collation, Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::fluent::{all, any, col, elem, table};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![Column::new("id", ColumnType::I64).not_null(), Column::new("doc", ColumnType::Json)],
        &["id"],
    );
    let t = write.open_table_with("orders", TableMode::CreateNew(&schema))?;
    for (id, doc) in [
        (1, r#"{"lines":[{"p":"A","c":2},{"p":"B","c":9}],"tags":["x"]}"#),
        (2, r#"{"lines":[{"p":"A","c":9}],"tags":[]}"#),
        (3, r#"{"lines":[]}"#),
    ] {
        write.insert_row(&t, &[("id", Value::I64(id)), ("doc", Value::Json(Json::new(doc)))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let ids = |query: krummi_query::fluent::QueryBuilder| -> Result<Vec<String>, krummi::Error> {
        let mut cursor = query.run(&read, &Default::default())?;
        let mut out = Vec::new();
        while let Some(row) = cursor.next()? {
            out.push(krummi_query::value_text(&row.values()[0]));
        }
        Ok(out)
    };
    // One line has to be an `A` with more than 5.
    let big_a = any(
        col("doc").path(["lines"]),
        elem(["p"]).read(JsonRead::String(Collation::Binary)).eq("A").and(elem(["c"]).read(JsonRead::I64).gt(5i64)),
    );
    let query = table("orders").filter(big_a).project(["id"]);
    assert_eq!(ids(query.clone())?, [r#""2""#]);
    assert_eq!(
        query.document(),
        r#"{"krummi":"query/1.1","table":"orders","params":[{"type":"string"},{"type":"i64"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"any","col":"doc","path":["lines"],"where":{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string","collation":"binary"},"value":{"param":0}},{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":1}}]}},"input":{"op":"scan"}}}}"#
    );
    // `all` is true on an empty array and unknown without one: row 3 has no `tags`.
    let all_x = all(col("doc").path(["tags"]), elem::<&str>([]).read(JsonRead::String(Collation::Binary)).eq("x"));
    assert_eq!(ids(table("orders").filter(all_x).project(["id"]))?, [r#""1""#, r#""2""#]);
    Ok(())
}
```

An `elem` outside a quantifier's `where`, an `elem` next to `col` or `path`, or a quantifier inside `where` with `col`
fails with `misplaced_elem` at the operand, with the member that goes there in `expected` and the one that does not in
`found`. An `elem` of more than 128 steps, or an empty one in an `exists`, fails with `invalid_path`; an `elem` that is
not a list with `wrong_kind`; a quantifier without `col` or `where` with `missing_member`; and a quantifier on a column
that is not JSON with `type_mismatch`. The `nodes` and `depth` budgets count each quantifier and its `where`.

### Vector distances: `distance`

From `query/1.2`, a parameter can be a **query vector**, `{"type": "vector", "element": "f32", "dim": 4}` (`f32`,
`f16`, `i8` or `bit`, 1 to 4,096 dimensions, a multiple of 8 for `bit`), and an operand on a vector column can take a
**distance** to it, `"distance": {"metric": "l2", "to": {"param": 0}}`. The column admits the metrics of the exact
search of the vector indexes: `cosine` on a column with the cosine metric, `l2` and `dot` on the other `f32`, `f16` and
`i8` columns, and `hamming` on `bit` columns. The query vector must have the column's element and dimension; a vector
parameter anywhere else than a `to` is a `type_mismatch`, and a list of vectors an `invalid_type`.

The distance is an `f64`, bit for bit the one the exact search gives (`l2` the Euclidean distance, `dot` the dot
product negated, `cosine` one minus the cosine, `hamming` the differing bits), `+0` and never `-0`, and null when the
column or the query vector is null. It admits what an `f64` column admits: `eq`, `lt`, `le`, `gt`, `ge` and `in` with
`f32` or `f64` parameters, `is_null`, `not`, sort keys, `count`, `min`, `max`, `sum` and `avg`, and a projection with
its `as`, which gives a nullable `f64` column. A sort key orders by the value the kernels compare, the square in `l2`;
ties come in no given order in `sort` and by primary key in `top_k`. A threshold (`lt` or `le` of a distance) gives the
same rows with any plan and never reads a vector index. Two sort keys, or two aggregates of the same `fn`, with the same
distance fail with `duplicate_name`.

```rust
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{Column, Schema, Store, StoreOptions, TableMode, VectorMetric};
use krummi_query::fluent::{Column as Projected, asc, col, table};

fn main() -> krummi::Result<()> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let ty = VectorType { element: VectorElement::F32, dimension: 2, cosine: false };
    let schema = Schema::new(
        vec![Column::new("id", ColumnType::I64).not_null(), Column::new("emb", ColumnType::Vector(ty))],
        &["id"],
    );
    let t = write.open_table_with("items", TableMode::CreateNew(&schema))?;
    for (id, v) in [(1i64, [0.0f32, 1.0]), (2, [3.0, 4.0]), (3, [1.0, 1.0])] {
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        write.insert_row(&t, &[("id", Value::I64(id)), ("emb", Value::Vector(bytes.into()))])?;
    }
    write.commit()?;
    // The rows within 2.0 of (0, 0), nearest first, with their distance.
    let near = |to: [f32; 2]| col("emb").distance(VectorMetric::L2, &to);
    let query = table("items")
        .filter(near([0.0, 0.0]).le(2.0f64))
        .sort([asc(near([0.0, 0.0]))])
        .project([Projected::from("id"), near([0.0, 0.0]).named("d")]);
    assert!(query.document().starts_with(
        r#"{"krummi":"query/1.2","table":"items","params":[{"type":"vector","element":"f32","dim":2},{"type":"f64"},"#
    ));
    let read = store.read()?;
    let mut cursor = query.run(&read, &Default::default())?;
    let mut found = Vec::new();
    while let Some(row) = cursor.next()? {
        found.push((row.value(0).unwrap().into_owned(), row.value(1).unwrap().into_owned()));
    }
    assert_eq!(found, [(Value::I64(1), Value::F64(1.0)), (Value::I64(3), Value::F64(2f64.sqrt()))]);
    Ok(())
}
```

In the fluent API a `VectorConstant` (from `&[f32]`, `[f32; N]`, `Vec<f32>`, `VectorConstant::null`, or
`VectorConstant::new` with an element and a value in the layout of a column's values, which fails with invalid value
for a value that is neither a vector nor a null) is a vector parameter of its element and dimension, numbered with the
other constants in the order of the calls, the query vector of a distance before the value it is compared with. The
default name of an aggregate of a distance adds its metric and the number of its query vector among the distinct
query vectors of the aggregates, in their order (`min_emb_l2_0`), so two distances that differ only in their query
vector have different names, and the name does not depend on the calls made before `aggregate`.

In `args`, a vector is the list of its elements: an `f32` or `f16` element is any JSON number, rounded once to the
nearest value of its type and written as the shortest number that reads back as the same bits, with `-0` read as `+0`;
`"NaN"`, `"Infinity"`, `"-Infinity"` and a number that rounds past the type's range fail. A `bit` element is `0` or
`1`. An `i8` vector is `{"scale": 0.5, "elements": [1, -128]}`, with a finite `f32` scale, zero or negative too. A
null is the parameter's null. Any other form, or another length, fails with invalid value at `/args/i`. A zero query
vector of a `cosine` distance fails when the statement executes (or is explained with values) with invalid value, at
the path of what holds the distance, with `expected` `un vector no cero (N4)` and the vector in `found`.

A `metric` that is not one of the four fails with `invalid_option`; a distance on a column that is not a vector, or with
`path`, `read` or `elem`, a metric the column does not admit, or a `to` of another type fail with `type_mismatch` at
the operand, at `metric` or at `to`.

### Nearest neighbours: `nearest`

From `query/1.2`, a `nearest` node gives the `k` rows nearest to a query vector:
`{"op": "nearest", "col": "emb", "distance": {"metric": "l2", "to": {"param": 0}}, "k": {"param": 1},
"approximate": false, "input": ...}`. It goes after the `scan` and the optional `filter`, in place of `sort` and
`limit`, and may have a `project` above it; with a `sort`, a `limit` or an `aggregate` in the same chain it fails with
`invalid_chain` at the first of them, with `expected` `nearest sin sort, limit ni aggregate` and that node's `op` in
`found`. `col` with its `distance` is a distance operand, as above; without `col`, `distance` or `k` it fails with
`missing_member`, and a `k` that is not a `u64` parameter with `type_mismatch` at `k`.

Of the rows that **pass** (the whole filter is true and the distance is not null) it gives the `k` with the least
distance, or all of them when fewer pass, nearest first and ties broken by the primary key ascending. The order and
the ties are decided by the value the kernels compare, the square in `l2`, so two rows whose Euclidean distances round
to the same `f64` come in the order of their squares. A row with a null vector is never a neighbour, and a null query
vector gives no row. The filter goes whole before the search, whatever its conditions. Without `project`, the result
has every column of the table in the order of its schema; to give the distance, project it with its `as`. `k` goes
from 0 to 10,000, and a `k` of 0 gives no row: a null `k` or one above 10,000 fails when the statement executes (or
is explained with values) with invalid value at the `nearest`, `expected` `de 0 a 10000` and the value or `null` in
`found`, checked with `count`, `offset`, the `like` patterns and the `cosine` query vectors in the order of the
document. To page through the neighbours, ask for a larger `k`. `approximate` reads as `false` when it is missing and
Krummi always writes it. A `nearest` keeps its candidates in the execution's memory and spills past it as a sort,
with its own path for its memory and spill failures. Because it keeps them while it searches, the vector column a
`nearest` gives is the application's own copy, not borrowed from the transaction's pages, even when nothing spilled;
a projected distance is a value the execution computes, an own copy too. The other columns of its rows, and the vector
column of a query without `nearest`, borrow the row as usual.

`"approximate": true` **permits** the approximate path; it does not name an index. Without it the planner never reads
a vector index. With it, when the table has a vector index on the same column with the same metric, the plan always
uses it, whatever the index's state, and its plan's `nearest` names it in `index`; how the plan finds the rows that
pass is still decided by cost. Each execution then tells the rows that pass and searches as the vector index's own
search does. A query's input gives each row once, so it reads its input only until one row more than the search
threshold has passed (with no filter it takes the count from the index without reading the table), and the search asks
the whole filter of each row it reads through the index; a plan's input may repeat a row, so a plan keeps the primary
keys of the rows that pass (charged to its memory and spilled past it, at the `nearest`'s path). When at most the
search threshold of rows pass, or the index has no generation ready in the execution's snapshot, it computes the exact
distance of every row that passes and the result is exact; when more pass, it probes the index considering only the
rows that pass, widening the probe until it has `min(k, rows that pass)`, reranks them with their exact distances and
evaluates the rows the index does not reflect yet exactly, and the result is approximate. Either way every row it gives
passes the whole filter, comes once, has its exact distance and comes in the order above; an approximate result may
miss a nearer row only through the lists it did not probe and the 8-bit codes. Without such an index the permission
does nothing: the result is exact, and it is not an error. A distance threshold, a `sort` by a distance and a `top_k`
never use a vector index. Creating or dropping a vector index changes the table's index state, so a prepared query is
planned again (with or without `index`) and a prepared plan that uses the index fails with different schema;
training, building, updating, rebuilding and publishing a generation do not, and each execution searches with the
generation its snapshot sees.

The rows examined of the approximate path count every row the execution decodes: those of the input it read, those
the search reads by their keys to rerank its candidates, and the `k` it gives, which are read again; the codes of the vector
index are not rows and do not count. Reading the lists of the index is work the execution's deadline and cancellation
stop. The explanation with execution writes the path each `nearest` took (`"path"` in its entry of `nodes`), and the
cursor says whether the result was exact: `cursor.exact()` is `None` before the first read and after a failure or a
cancellation, and from the first read, whether it gives a row or the end, `Some(true)` when no `nearest` took the
approximate path and `Some(false)` when one did; an execution without `nearest` reads `Some(true)`. The bounded
execution of a statement with a `nearest` writes it as `exact` in its `result/1.1`
([Bounded execution and comparison](#bounded-execution-and-comparison)).

In the fluent API, `nearest(col, k)` takes a distance operand from `Col::distance` and `approximate_nearest(col, k)`
also permits the approximate path; the query vector and `k` are constants numbered in the order of the calls, the
query vector first:

```rust
use krummi::VectorMetric;
use krummi_query::fluent::{col, table};

let query = table("items")
    .nearest(col("emb").distance(VectorMetric::L2, &[0.0f32, 0.0]), 2)
    .project(["id"]);
assert_eq!(
    query.document(),
    r#"{"krummi":"query/1.2","table":"items","params":[{"type":"vector","element":"f32","dim":2},{"type":"u64"}],"root":{"op":"project","columns":["id"],"input":{"op":"nearest","col":"emb","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"approximate":false,"input":{"op":"scan"}}}}"#
);
```

### Versions

Krummi writes each document with the **lowest version** that has its constructs: a query with `prefix`, `like`, an
extraction or a quantifier is `query/1.1` (a plan with them, a `prefix` or `like_prefix` interval, a `key_union` of
one input or an `index_scan` of a multi-entry index `plan/1.1`, an explanation `explain/1.1`, and an execution of
either `execution/1.2`), and a query
without them stays `query/1`, byte for byte. A document that says an earlier version and uses them fails as a reader
of that version would: a `query/1` or `plan/1` with `prefix`, `like`, `exists`, `any` or `all` fails with `unknown_op`, with
`path`, `read` or `elem` (or, in a `plan/1` interval, `prefix` or `like_prefix`) with `unknown_member`, with an object in
`columns` with `wrong_kind`, with a `json` parameter with `invalid_type` and with a `key_union` of one input with
`invalid_arity`; a `plan/1` that reads a multi-entry index, which only the catalog tells, fails when it is prepared or
validated with `unsupported_version` at `/krummi` (`expected` `plan/1.1`); and an `execution/1` or `execution/1.1`
whose statement is `query/1.1` or `plan/1.1` fails with `unsupported_version` at `/statement/krummi`. `rewrite` has no
catalog to tell a multi-entry index from another: a plan with an `index_scan`, alone, as an execution's statement or
in an explanation, keeps its declared version unless its constructs need a later one, so a `plan/1.1` that reads a
multi-entry index stays `plan/1.1` and a `plan/1` stays `plan/1`.

A query with a vector parameter, a distance or a `nearest` is `query/1.2` (a plan with a `nearest` `plan/1.2`), and
an execution of it `execution/1.3`; the documents without them keep their versions and bytes. A `query/1.1` or
`plan/1.1` with a `nearest` fails with `unknown_op`, a `query/1.1` with a `distance` with `unknown_member`, one with a
vector parameter with `invalid_type`, and an `execution/1` to `execution/1.2` whose statement is `query/1.2` with
`unsupported_version` at `/statement/krummi`. An explanation of a statement with any of them is `explain/1.2`, and the
`result` of a bounded execution with a `nearest` is `result/1.1`, with its `exact`; the others keep `explain/1`,
`explain/1.1` and `result/1`.

A parameter's type is that of a column (`bool`, the integers, `f32`, `f64`, `decimal` with its precision and scale,
`string`, `bytes`, `date`, `time`, `timestamp`, `duration`, `uuid`, `ulid`), `json` from `query/1.1`, or a list of one
for `in`. It matches a
column of its own type and, between numbers, any column of its family, comparing exact values: an integer parameter
with any integer column, a float with any float column, a decimal with any decimal. `300` against a `u8` column is
greater than every row's value.

An `execution/1` document carries a query with the values of one run and optional budgets, for tests and tools:

```json
{ "krummi": "execution/1", "statement": { "krummi": "query/1", "...": "the query above" },
  "args": [ "ES", "2" ], "limits": { "memory_bytes": "67108864" } }
```

Each value has one form that Krummi writes and a fixed set it reads: integers up to 32 bits as JSON numbers, `i64`,
`u64` and `duration` as decimal texts, floats as any JSON number or `"NaN"`, `"Infinity"`, `"-Infinity"`, a
`decimal(p, s)` as a text with exactly `s` decimals, `bytes` in base64, dates as `"2026-11-10"`, times with six
decimals, timestamps as `"2026-11-10T13:45:07.123456Z"`, a `uuid` in lowercase and a `ulid` in uppercase. A value in
another form fails with invalid value at `/args/i`.

## Plans

A `plan/1` document says how to run a query instead of what it gives: a tree of operators over one table, which a tool
or an agent writes and Krummi checks. Krummi validates, rewrites, prepares and executes plans: `prepare` takes a
`plan/1` document as it takes a query, and runs it as it is written, without planning.

```json
{ "krummi": "plan/1",
  "refs": [ { "table": "t", "id": "…", "schema_state": "…", "schema_version": 1,
    "columns": { "id": "…" }, "indexes": {} } ],
  "params": [ { "type": "i64" } ],
  "root": { "op": "table_scan", "table": "t",
    "ranges": [ { "lower": [ { "value": { "param": 0 }, "inclusive": true } ] } ],
    "dir": "backward", "cols": [ "id" ] } }
```

`refs` has exactly one table with its identity, its schema state and version, and, sorted by the bytes of their names,
exactly the columns its scans and lookups read plus those of the primary key and of the keys of the indexes it uses,
and exactly those indexes. Identities are 16 lowercase hexadecimal digits, as in `bind` and `store/1`.

| Operator | Members | Gives |
|---|---|---|
| `table_scan` | `table`, `ranges`, `dir`, `cols` | Its `cols`, reading the table by its primary key. |
| `index_scan` | `index`, `ranges`, `dir`, `cols` | Its `cols`, from the index key, its included columns and the primary key; of a multi-entry index, a row for each of its entries. |
| `key_lookup` | `table`, `cols`, `input` | Its `cols`, the row of each primary key its input gives. |
| `filter`, `sort`, `limit` | as in a query, and `input` | The columns of their input. |
| `project` | `columns`, `input` | Its `columns`. |
| `aggregate` | `aggregates`, `input` | One column per aggregate, named by its `as`, even when a column of the table has that name. |
| `top_k` | `keys`, `k`, `offset` (optional), `input` | Its keys, then the primary key columns that are not keys; for a distance key, the vector column it comes from, once. |
| `nearest` (`plan/1.2`) | `col`, `distance`, `k`, `index` (optional), `input` | Its vector column, then the primary key columns. |
| `key_union` | `inputs` (one or more; two or more in `plan/1`) | The primary key. |
| `key_intersect` | `inputs` (two or more) | The primary key. |

`ranges` is a non-empty list of intervals `{"eq", "lower", "upper", "prefix", "like_prefix"}`, all optional and none
empty: `eq` fixes the first columns of the key (the index key followed by the primary key, or the primary key), each
with a parameter, a list parameter or `{"is_null": true}`; `lower` and `upper` bound the next column with
`{"value", "inclusive"}`. In `plan/1.1`, instead of `lower` and `upper`, `prefix` (`{"param": i}` of a `string` or
`bytes` parameter) or `like_prefix` (`{"param": i}` of a `string` pattern), never both, keep the values of the next
column that start with the parameter, or with the pattern's literal part up to its first unescaped wildcard (empty when
it starts with one), folded with that column's collation: `{"prefix":{"param":0}}`, or after fixing a column
`{"eq":[{"param":1}],"like_prefix":{"param":2}}`. They leave out the nulls; a null parameter, or a prefix longer than
any key, matches no entry, without an error. The column must be a `string`, or a `bytes` with `prefix` and a `bytes`
parameter; another column or parameter fails with `type_mismatch` at the member. An interval with `prefix` or
`like_prefix` and also `lower`, `upper` or the other, or whose `eq` fixes the whole key, fails with `invalid_range`. A
`like_prefix` pattern is checked when the execution is admitted, as a `like` one, at the path of its interval. `dir` is
`"forward"` or `"backward"`. `cols` may be empty in a scan, not in a lookup. Each operator resolves the names it uses
among the columns its input gives; the input of `key_lookup`, `top_k` and `nearest`, and each input of `key_union` and
`key_intersect`, must give the whole primary key, read from the table (else `missing_key`), and that of `nearest` its
vector column (else `unavailable_column`). `filter`, `project`, `sort`, `top_k` and `aggregate` take distance operands
as a query's nodes do.

In `plan/1.1` an `index_scan` can read a [multi-entry index](indexes.md#multi-entry-indexes). Its key is its ordinary
columns, then the properties of its elements, each of the type of its `read`, then the primary key: `eq` and the
bounds take parameters of those types, and a `ci` property compares by its folded form. Its `cols` can only name its
ordinary columns, its included columns and those of the primary key (another is `unavailable_column`), never a
property, and it gives a row for each entry in its intervals, so a row of the table comes once for each of its
entries; a `key_union` of that one scan gives each row once. Its `refs` have its ordinary columns, its JSON column and
its included columns. The plan still needs a `filter` with the condition to be exact: Krummi does not check it. The
explanation estimates its intervals from the [statistics of its entries](statistics.md#what-krummi-keeps), in entries,
which may be more than the table's rows: with values, `estimated`, but `upper_bound` when a bound, `prefix` or
`like_prefix` is on a key column after the first, which leaves every entry of the equalities before it; without them,
an equality by the average entries of
a value, `average`, `is_null` alone by the entries of nulls, `estimated`, and bounds or an `in` list every entry,
`upper_bound`; the whole index, every entry, `estimated`. A `key_union` of one input gives at most the table's rows,
with its input's confidence.

Validating a plan checks its `refs` against the catalog, as a `bind`: a table, column or index that no longer has its
identity, or a schema change, fails with different schema at the pinned value, with `expected` the pinned identity and
`found` the current one, or null when the name is gone. An index created later changes nothing; a vector index is not
an index of a plan. `validate` returns the plan in Krummi's form, not normalized, and `prepare` gives a statement
that executes it:

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..5i64 {
        write.insert_row(&t, &[("id", Value::I64(id))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let t = read.describe_table("t")?;
    let id = |v: u64| format!("{v:016x}");
    let plan = format!(
        r#"{{"krummi":"plan/1","refs":[{{"table":"t","id":"{}","schema_state":"{}","schema_version":{},"columns":{{"id":"{}"}},"indexes":{{}}}}],"params":[{{"type":"i64"}}],"root":{{"op":"table_scan","table":"t","ranges":[{{"lower":[{{"value":{{"param":0}},"inclusive":true}}]}}],"dir":"backward","cols":["id"]}}}}"#,
        id(t.table_id()),
        id(t.schema_state()),
        t.version(),
        id(t.column("id").unwrap().id),
    );
    assert_eq!(krummi_query::validate(&read, &plan)?, plan);

    // The ids from 2 on, backward.
    let statement = krummi_query::prepare(&read, &plan)?;
    let mut args = statement.args();
    args.set(0, Value::I64(2))?;
    let mut cursor = statement.execute(&read, &args, &Default::default())?;
    let mut ids = Vec::new();
    while let Some(row) = cursor.next()? {
        if let Some(Value::I64(id)) = row.value(0) {
            ids.push(id);
        }
    }
    assert_eq!(ids, [4, 3, 2]);
    Ok(())
}
```

A plan gives the rows its operators say, in the order they say: a scan gives each entry that falls in one of its
intervals once, in the order of the entries in its `dir`, even when the intervals overlap or come unordered; a null in
`eq` or in a bound matches no entry, and a null or empty list leaves its interval without points. `top_k` gives the
`k` rows after `offset` in the order of its keys, ties broken by the primary key ascending; `key_union` and
`key_intersect` give each primary key once, in ascending order, so a `key_union` of one input removes the keys its
input repeats. The primary key's order is the table's: a `ci` or `ci_ai` text key orders by its folded text, so a
`key_union` gives `a, B, c, D` and a `top_k` breaks its ties in that order, as a query's sort does. `nearest` gives the rows of a query's `nearest` among those of its input, each primary key once even when
its input repeats it (an `index_scan` of a multi-entry index), with its vector column as a copy, not borrowed from the
pages; the other columns are read above it with `key_lookup`. Its `k` is checked as a query's, at the `nearest`. Its
optional `index` names a vector index of the table over its `col` with its metric, which `refs` pins in `indexes` as
any index the plan uses, with the same invalidation; its search then goes through that index as a query's with the
permission does. An `index` that is not such an index fails with `type_mismatch` at `index`, `expected` `un índice
vectorial sobre la columna con la métrica` and, in `found`, the column and the metric of the vector index (`w con l2`)
or `índice secundario`. An `index_scan` of a vector index fails as one of an index the table does not have. Sorts,
`top_k`, `nearest`,
`key_union` and `key_intersect` spill
past their memory as a query's sort does. An `aggregate` of `count` alone over a `table_scan` of the whole table counts
its rows without reading them. A `key_lookup` that does not find the row of a key its input gave fails with damaged:
in a snapshot, an index entry always has its row. A plan that has the shape of a query runs as that query would on the
same path, with its speed: also a `key_lookup` over the `key_union` of two or more scans, or the `key_intersect` of two,
each with one interval, under a query's filter, sort, limit, aggregates and projection, which reads its keys through the
same key set a query's union or intersection spills to.

A `prefix` interval reads an index only where its values start with the parameter, folded with the column's
collation:

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Collation, Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("name", ColumnType::String).with_collation(Collation::Ci),
        ],
        &["id"],
    );
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    let ix = IndexDefinition::new("ix_name", vec![IndexKey::new("name")]);
    write.create_index(&t, &ix, IndexMode::CreateNew)?;
    for (id, name) in [(1, "Jose"), (2, "JOSEFA"), (3, "Juan"), (4, "josé")] {
        write.insert_row(&t, &[("id", Value::I64(id)), ("name", Value::String(name.into()))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let t = read.describe_table("t")?;
    let id = |v: u64| format!("{v:016x}");
    let plan = format!(
        r#"{{"krummi":"plan/1.1","refs":[{{"table":"t","id":"{}","schema_state":"{}","schema_version":{},"columns":{{"id":"{}","name":"{}"}},"indexes":{{"ix_name":"{}"}}}}],"params":[{{"type":"string"}}],"root":{{"op":"index_scan","index":"ix_name","ranges":[{{"prefix":{{"param":0}}}}],"dir":"forward","cols":["id"]}}}}"#,
        id(t.table_id()),
        id(t.schema_state()),
        t.version(),
        id(t.column("id").unwrap().id),
        id(t.column("name").unwrap().id),
        id(t.index("ix_name").unwrap().id),
    );
    assert_eq!(krummi_query::rewrite(&plan)?, plan);

    // `jose` in `ci`: `Jose` and `JOSEFA`, in the order of the index; `josé` has an accent.
    let statement = krummi_query::prepare(&read, &plan)?;
    let mut args = statement.args();
    args.set(0, Value::String("jose".into()))?;
    let mut cursor = statement.execute(&read, &args, &Default::default())?;
    let mut ids = Vec::new();
    while let Some(row) = cursor.next()? {
        if let Some(Value::I64(id)) = row.value(0) {
            ids.push(id);
        }
    }
    assert_eq!(ids, [1, 2]);
    Ok(())
}
```

An `execution/1.1` document can carry a plan as its `statement`; an `"execution/1"` one with a plan fails with
`unsupported_version` at `/statement/krummi`. Krummi writes each document with the lowest version that has what it
holds: an execution with a query stays `"execution/1"`.

## Explaining

`krummi_query::explain(&tx, &statement, how)` writes the `explain/1` document of a statement, a query's or a plan's:
the plan Krummi chooses, written as a `plan/1` that takes the same route when it is prepared, with the estimates of
each operator and, if asked, what each one did. `how` is one of three:

| `Explain` | Explains |
|---|---|
| `WithoutValues` | The plan Krummi would choose without knowing the values. |
| `WithValues(&args)` | The plan it would choose with these values. |
| `Executed(&args, &options)` | That plan, also executed within `options`: its rows are read and dropped. |

```json
{ "krummi": "explain/1", "plan": { "krummi": "plan/1", "…": "…" },
  "query": { "krummi": "query/1", "bind": { "…": "…" }, "…": "the normalized query" },
  "args": [ "ES", "2" ],
  "diagnostics": { "search_truncated": false,
    "nodes": [ { "node": "/plan/root", "est_rows": 2.0, "confidence": "upper_bound", "cost": 5.58,
                 "rows": "2", "completed": true, "time_us": "118", "memory_bytes": "0", "spill_bytes": "0" } ],
    "execution": { "outcome": "finished", "rows": "2", "rows_examined": "5", "pages": "1", "cpu_us": "0",
                   "duration_us": "210", "memory_bytes": "1463", "spill_bytes": "0" } } }
```

`query` is the normalized query with its `bind`, as `validate` gives it, and is missing for a plan statement, whose
`plan` is its own plan in Krummi's form. `args` holds the values, in the forms of an execution's `args`, and is missing
without values; the plan with its `args` is an execution. A query's sort with a limit is written as a `limit` over a
`sort`. The plan of an explanation validates unchanged in every transaction that sees its identities, and gives an
admissible result with its values; the plan of an explanation without values, with any values.

`nodes` has one entry per operator, in preorder: `node` is the operator's JSON Pointer in the explanation, `est_rows`
the rows it is estimated to give and `cost` its cost with its inputs', in the units of the cost model.
`confidence` says how far to trust the estimate, from the strongest: `exact` (the rows of the table, an empty table or
interval, the one row of an `aggregate`), `estimated` (from the statistics with the values; with or without them, an
`is_null` by its fraction of nulls and an equality on the whole primary key or a one-column unique index),
`average` (without values, from the average frequency of the equality's columns) and `upper_bound` (not estimated:
the rows of the input, or the whole table). An operator's is the weakest of its own and its inputs'. Without values,
an equality that is not exact takes the average frequency, and a range, a `prefix` or `like_prefix` interval or an `in`
list is an upper bound. A filter estimates its predicate with the values when the statistics estimate each condition
in it (a `prefix`, and a `like` as in [Text conditions](#text-conditions-prefix-and-like)), the fewest rows of an
`and`, the sum of an `or`, and for a `not` the rows its argument makes false, with `estimated`: those whose column is
neither null nor true, none with a null value, which makes a condition unknown, and `not (a and b)` as `not a or not b`;
otherwise, also with a condition on an extraction, `exists`, `all` or `any`, or on a distance, it counts the rows of
its input with `upper_bound`. Vector columns have no statistics: a `nearest` estimates the rows of its input without
values and the fewer of them and `k` with values, always with `upper_bound`, since it does not know how many rows have
a null vector.

With execution, each entry also has the `rows` the operator gave, `completed`, its `time_us` with its inputs,
`memory_bytes`, the most its own structures kept, and `spill_bytes`, what it wrote to disk; `execution` has its
`outcome` (`finished` or `failed`, with its `error` object), the `rows` it gave, `rows_examined`, the logical `pages`
it read, cached or not, from its start (the reads of its planning are not its own), `cpu_us`, the CPU time of its
thread (zero where the platform does not give it, and in steps of about 15 ms on Windows), `duration_us` and the most
memory and spill of the whole execution. An operator is completed when it gave every row it
had to give: under a `limit` that stopped it, the `table_scan` of a `count(*)` the row count answers, or an input of
`key_intersect` no longer needed, it is not; an operator that was never read has its rows at zero and is not
completed, even a `limit` or a `top_k` of 0 rows. A `nearest` is completed when it gave its `k` rows or every row that
passed, and its entry ends with `path`, after `spill_bytes`: `"approximate"` when it probed lists of a generation of
its vector index, even all of them, also when the execution failed while it searched there, and `"exact"` otherwise
(without `index`, without a ready generation, with few rows passing, with `k` 0, with a null query vector, or when it
never searched, as when the execution failed before it). No other operator has `path`. Counts, times and
bytes are `u64` in their text form; `est_rows` and `cost` are numbers.

`search_truncated` says whether the planning used up its budget and kept the best plan it had found; it is false for
a plan statement. Without execution, explaining waits for a sample of the statistics without a limit, as preparing
does; with execution, the wait counts in its deadline and its token cancels it, failing the call. The call checks
first what executing checks that does not depend on executing (the statement, the catalog and, with values, the values
and the budgets of the `in` lists and the points), and a failure there fails it without a document. It also fails,
with invalid document and `too_deep`, when the explanation would pass the JSON nesting ceiling of 128 levels, which no
budget raises: for example a plan prepared with `depth` raised to its maximum, whose 127 nested objects and arrays the
explanation would nest one level deeper under `plan`. That check comes before anything executes, and its path is the
first value of the explanation past the ceiling (`/plan/...` or `/query/...`), not a path of the statement. Like its
plan, an explanation may pass the default document budgets that `rewrite` and `explain_text` read it with. A failure
of the execution once it started (a budget, the deadline, a cancellation, a damage) is in the document, with what was
measured up to it. Its error has the path the statement's own execution would give: the node of the query (under
`/statement` for the statement of an execution document), or the plan statement's own operator, not the operator's
pointer in the explanation that `node` gives. An explained query is not checked again against the points of the plan
it explains: a query never fails by the points of its path. An execution of an explanation runs with the
instrumentation an ordinary one does not have.

`krummi_query::explain_text(document)` gives an explanation as text for people: a header with the kind, the table,
`search truncated` when it was, and, executed, the outcome and the totals; then one line per operator in preorder,
indented by its depth, with its arguments (a scan's intervals in brackets, such as `[= $1 and like_prefix $2]`, and
each parameter as its value, else its name or `$i`), `est` with its
confidence and, executed, `act` with the rows, `*` when not completed, its time, its memory and spill when not
zero and, for a `nearest`, `path` and its path. A `nearest` shows its column, its metric, `k` and its index, if any:
`nearest emb l2 k="10" index items_emb  est 10 upper_bound  act 10 0.85 ms path approximate`. Its layout is not a contract, and Krummi does not read it:

```text
explain query c, with values, executed: finished, 2 rows, 5 examined, 1 pages, cpu 0.00 ms, 0.21 ms, mem 1.4 KiB
limit count="2"  est 2 upper_bound  act 2 0.12 ms
  sort by created desc nulls first  est 5 upper_bound  act 2* 0.12 ms mem 1.4 KiB
    filter country = "ES"  est 5 upper_bound  act 3 0.12 ms
      table_scan c forward (id, country, status, created, name, doc)  est 5 exact  act 5 0.05 ms
```

`rewrite` takes explanations too: their `nodes` must have one entry per operator of the plan, in preorder and with its
pointer, else `invalid_diagnostics`, and the members of an execution only when `execution` is there. `prepare` and
`validate` do not take them (`unsupported_version`).

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::Explain;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..5i64 {
        write.insert_row(&t, &[("id", Value::I64(id))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#,
    )?;
    let mut args = statement.args();
    args.set(0, Value::I64(2))?;
    let options = Default::default();
    let explanation = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options))?;
    assert!(explanation.contains(r#""outcome":"finished","rows":"3""#));
    assert_eq!(krummi_query::rewrite(&explanation)?, explanation);
    println!("{}", krummi_query::explain_text(&explanation)?);
    Ok(())
}
```

## Preparing and executing

`krummi_query::prepare(&tx, document)` reads a document, validates it against the catalog the transaction sees,
normalizes it and returns a `Statement`. A statement belongs to the store: it runs in any of its transactions, read or
write, also from several threads at once. `statement.args()` gives an argument set; set each parameter with
`args.set(i, value)` (a list with `args.set_list`), then `statement.execute(&tx, &args, &options)` returns a cursor.
A cursor borrows its transaction: its rows' text, bytes, vectors and JSON values point into the transaction's pages,
and a cursor of a write transaction ends at the write's next change.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I32)],
        &["id"],
    );
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..100i64 {
        write.insert_row(&t, &[("id", Value::I64(id)), ("n", Value::I32((id % 10) as i32))])?;
    }
    write.commit()?;

    let read = store.read()?;
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],
            "root":{"op":"aggregate","aggregates":[{"fn":"count","as":"rows"},{"fn":"sum","col":"id","as":"ids"}],
            "input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}"#,
    )?;
    let mut args = statement.args();
    for n in [3, 7] {
        args.set(0, Value::I32(n))?;
        let mut cursor = statement.execute(&read, &args, &Default::default())?;
        let row = cursor.next()?.unwrap();
        assert_eq!(row.value(0), Some(Value::U64(10)));
        assert_eq!(row.value(1), Some(Value::I64((0..10).map(|k| 10 * k + i64::from(n)).sum())));
    }
    drop(read);

    // The store cannot close while a statement or an argument set lives: closing gives it back, still open.
    let error = store.close().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Misuse);
    let store = error.into_store().unwrap();
    drop((args, statement));
    store.close()?;
    Ok(())
}
```

Executing checks, in this order: that the statement is of the transaction's store and every parameter has a value
(misuse), the options (invalid options), the catalog the transaction sees (a statement binds again after a schema
change, or fails with different schema when a column it uses was renamed, dropped or replaced), the values of `count`
and `offset` (a null is an invalid value) and the size of the `in` lists (limit exceeded). A plan is checked the same
way, with the `count` and `offset` of its `limit`, the `k` and `offset` of its `top_k` and the `k` of its `nearest` in the order they appear in
the document, and with the **points** of each scan: the values its `eq` lists fix, one per combination of their values
after removing repeated ones, summed over its intervals with lists, may not pass the `max_lookup_points` budget (limit
exceeded, at the scan). An interval without lists counts no points, even though it is read at one point: it is not a
lookup by lists; nor do `prefix` and `like_prefix`, which start at a key in both directions. So with a `max_lookup_points` of 0 a plan whose scans have no lists runs, like the plan an explanation
of a query without lists wrote. The planner never chooses a path with more points than `max_lookup_points` for a query.
A statement in a write transaction sees the changes the write made before it.

## The cursor

`next()` lends the next row, like `sqlite3_step` or a .NET `DataReader`, and `None` is the end; every read after the
end gives `None` again. The row is readable, as many times as needed, until the cursor's next read: while it is lent,
the cursor is not used, and code that reads the row, or uses a value borrowed from it, after the next read does not
compile. To keep a borrowed value longer, copy it (`into_owned()`, or the owned types). The execution examines only
the rows it needs to reach the row it lends, so `rows_examined()` after a row counts those. The errors of the execution
come with the reads: a read that fails lends no row, the rows lent before were valid, and every read after a failure
or a cancellation fails with misuse. `cursor.columns()` describes the result's columns: name, type, whether they may be
null and, for text, the collation; call it before a read or once done with the row. `cursor.exact()` says, from the
first read, whether the result was exact ([Nearest neighbours](#nearest-neighbours-nearest)). Dropping a cursor ends
its execution.

A row gives each column as a dynamic value with `row.value(at)`, or as a Rust type by its position in the result:
`row.get::<T>(at)` gives the value and fails if it is null, and `row.get::<Option<T>>(at)` gives `None` for a null. `T`
is one of the types projections read with (see the [rows guide](rows.md#projections)), re-exported by `krummi_query`:
the column's own type, with no conversion; a `string` is also read as `TextBytes`. A position past the columns, another
type and a null read as `T` fail with misuse (`Error::ColumnRead`), in that order, and change nothing: the next columns
and rows read as before. The values are those of `row.value(at)`, borrowed or copied as they are: a text, bytes, vector
or JSON value borrows the row, until the cursor's next read; a number, a date or another fixed-size value is the
application's own copy.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{ExecuteOptions, Text};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write()?;
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    write.insert_row(&t, &[("id", Value::I64(1)), ("name", Value::String("Ana".into()))])?;
    write.insert_row(&t, &[("id", Value::I64(2))])?;
    write.commit()?;

    let read = store.read()?;
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
    )?;
    let mut cursor = statement.execute(&read, &statement.args(), &ExecuteOptions::default())?;
    let first = cursor.next()?.unwrap();
    assert_eq!(first.get::<i64>(0)?, 1);
    assert_eq!(first.get::<Text>(1)?, "Ana");
    let second = cursor.next()?.unwrap();
    assert_eq!(second.get::<Option<Text>>(1)?, None);
    assert_eq!(second.get::<Text>(1).unwrap_err().kind(), ErrorKind::Misuse);
    assert_eq!(second.get::<i32>(0).unwrap_err().kind(), ErrorKind::Misuse);
    Ok(())
}
```

In a loop over many rows, prepare the column once from the statement instead: `statement.column::<T>(at)` checks the
position and the type once (both fail with misuse, as above) and gives a `PreparedColumn<T>`; `row.get(&column)` then
gives the value or `None` for a null, with no check per row. A prepared column reads the rows of every execution of
every statement with the same result (the same columns, names, types and collations, in the same order), from any
thread; a row of a statement with another result panics. When a table gains a column, a query without `project` is
bound again at its next execution and its result changes: obtain its columns again from the statement after that
execution.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::{ExecuteOptions, Text};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write()?;
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 1..=3 {
        write.insert_row(&t, &[("id", Value::I64(id)), ("name", Value::String(format!("n{id}").into()))])?;
    }
    write.commit()?;

    let read = store.read()?;
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
    )?;
    let (id, name) = (statement.column::<i64>(0)?, statement.column::<Text>(1)?);
    let mut cursor = statement.execute(&read, &statement.args(), &ExecuteOptions::default())?;
    let mut total = 0;
    while let Some(row) = cursor.next()? {
        total += row.get(&id).unwrap_or(0);
        assert!(row.get(&name).is_some_and(|n| n.starts_with('n')));
    }
    assert_eq!(total, 6);
    Ok(())
}
```

## The planner

The planner chooses by cost, with the estimates of the statistics, between reading by the primary key, by an index
(also by its entries alone, when they hold every column the query needs), the union of the paths of an `or`, the
intersection of two indexes, or the whole table; it avoids the sort when a path already gives the order asked for. An
equality on the whole primary key always reads by it. For an `any` of the top-level `and` over the array of a
[multi-entry index](indexes.md#multi-entry-indexes) (the same column and path; an `any` without `path` and an index
without one are the same), whose `where`, or one branch of its `and`, bounds the index's first property by its order
(`eq`, `in`, `is_null`, the order comparisons, `prefix` or a `like` with a literal part, with the same `read` and
collation), and whose other leaves fix the index's ordinary columns, it considers reading the entries, each row once,
and checks the whole condition again: the result is the full scan's. `all`, `not any` and an `any` that does not bound
the first property do not read it. The rows examined count each entry read with its row. Such a path costs its
entries and their rows, estimated from the statistics of the index's entries with the values, as an equality, an
interval or a prefix of its first column, or an equality on a prefix of two or more; a bound on a later key column,
which has no statistics of its own, leaves its prefix's entries. So the planner reads the index for a value in few rows
and the table for one in many. Every path gives the same result, as the query's semantics fix it. A table without statistics is sampled the first time an execution needs an estimate, and that execution waits for
the sample.

## Budgets and cancellation

Each execution has budgets of memory (64 MiB by default), spill to disk (1 GiB), rows examined and time (no limit by
default), and of the elements of an `in` list (10,000); documents have budgets of size, depth, nodes and parameters,
and plans one of `ranges` (the intervals of all their scans: 10,000 by default, 1,000,000 at most), which fails with
`too_many_ranges`. In a plan, `nodes` counts its operators and expressions, and `depth` their nesting.
Set them for the store in `StoreOptions::queries`, for one document with `prepare_with`, and for one execution in
`ExecuteOptions::limits`; a budget above its hard maximum fails with invalid options naming it and its maximum. A sort
past its memory spills to files of its own in the store's `krummi.sort` folder, which it removes when it ends, and so do
the union of an `or` and the intersection of an `and`, which give the same rows in the same order as in memory; a
temporary store, which cannot spill, fails with limit exceeded. A budget fails where it is passed: the row examined
past it, or the memory or spill that would pass it. An execution notices its cancellation at every read of the cursor,
and its deadline at the first read; both also every 1,024 rows it examines or its sort moves, so a long read, such as a
sort or a filter that keeps few rows, notices them too. Cancel it from any thread with a `CancelToken`:

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{CancelToken, ExecuteOptions, ExecutionLimits};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..5_000i64 {
        write.insert_row(&t, &[("id", Value::I64(id))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let statement = krummi_query::prepare(&read, r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#)?;
    let args = statement.args();

    // At most 1,000 rows examined.
    let options = ExecuteOptions {
        limits: ExecutionLimits { rows_examined: Some(1_000), ..Default::default() },
        ..Default::default()
    };
    let mut cursor = statement.execute(&read, &args, &options)?;
    let error = loop {
        match cursor.next() {
            Ok(row) => assert!(row.is_some()),
            Err(error) => break error,
        }
    };
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);

    // A cancellation, which the same token gives every execution it was given to.
    let cancel = CancelToken::new();
    let options = ExecuteOptions { cancel: Some(cancel.clone()), ..Default::default() };
    let mut cursor = statement.execute(&read, &args, &options)?;
    assert!(cursor.next()?.is_some());
    cancel.cancel();
    assert_eq!(cursor.next().unwrap_err().kind(), ErrorKind::Cancelled);
    Ok(())
}
```

## Usage counters

`store.usage()` gives a copy of the store's usage counters: for each table, what happened to its rows, and how its
primary key and each of its indexes were read and written. They count what the application does, through the tables'
functions and through queries.

| Counter | Counts |
|---|---|
| `rows.inserted`, `rows.updated`, `rows.deleted` | Rows by what happened to each, when the write commits. An update that leaves a row as it was counts as updated; emptying a table counts its rows as deleted. |
| `rows.bulk_loaded` | Rows a `bulk_load` inserted; they do not count as inserted. |
| `seeks` | Reads that start at a key: reading a key, an interval with an equality or a bound on the side it starts from, each row a `key_lookup` or an index's rows read from the primary key. |
| `scans` | Reads that start at an end of the tree. |
| `entries_read` | The entries a read decodes, when it decodes them, also in an open cursor and in a transaction that aborts. |
| `entries_written` | Entries written when the write commits: one inserted or deleted counts one, one whose key changes two, one whose value changes one; an unchanged entry none. Emptying a table counts every entry of its primary key and of its indexes. |

- Only the application's reads and writes count. Krummi's own do not: sampling and estimating statistics, creating an
  index, and the `count(*)` that the table's row count answers.
- Vector indexes have no counters.
- They live in memory: they start at zero when the store opens, are not saved and are never reset. Subtract two
  copies to measure a period.
- Tables and indexes come in the order of the bytes of their names. A renamed table keeps its counters; a deleted
  table or index is gone with them.
- A copy has every read made and every write committed before the call; those made at the same time may be in it or
  not. A counter that reaches `u64::MAX` stays there.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..5i64 {
        write.insert_row(&t, &[("id", Value::I64(id))])?;
    }
    write.commit()?;

    let before = store.usage()?;
    let read = store.read()?;
    let t = read.open_table("t")?;
    read.get_row(&t, &[Value::I64(3)])?;
    assert_eq!(read.range_rows(&t, &[], Value::I64(2)..)?.count(), 3);

    let after = store.usage()?;
    let (before, after) = (before.table("t").unwrap(), after.table("t").unwrap());
    assert_eq!(after.rows.inserted, 5);
    assert_eq!(after.primary_key.seeks - before.primary_key.seeks, 2);
    assert_eq!(after.primary_key.entries_read - before.primary_key.entries_read, 4);
    Ok(())
}
```

## Execution sink

A store can give each execution's record to a sink, a function the application passes when it opens the store, in
`StoreOptions::execution_sink`. There is one per store. Krummi calls it once for each execution that passed the checks
of executing, when the execution ends, on the thread that ends it, and from several threads at once:

- a cursor that gives its end (`finished`), fails (`failed`, with its error), is cancelled (`cancelled`) or is dropped
  before its end (`dropped`), also while its thread unwinds from a panic; a cursor gives one record, so dropping it
  after its end gives none;
- the execution of an explanation with execution, whose record has the explanation's rows, rows examined and rows of
  each operator;
- a bounded execution (`bounded`), also when it stopped at its maximum (`finished`), and each of the three executions
  of a comparison (`compare`, in the order `r`, `q`, `c`).

A call that fails before it returns a cursor, as a parameter without a value or a token already cancelled, gives no
record. Without a sink, Krummi builds nothing: an execution checks whether the store has one when it starts, and its
cursor whether it keeps a record when it ends.

A record, `ExecutionRecord`, has:

| Member | What it is |
|---|---|
| `statement` | The query or the plan, as it was prepared. |
| `plan` | The plan it executed: a plan statement's own, or the plan of the path a query took, as its explanation writes it. `krummi_query::write_plan` writes its `plan/1` document. |
| `planned` | Whether the planner chose the path in this execution. False for a plan statement, a lookup by the whole primary key and the `count(*)` the row count answers. |
| `origin` | `execute` or `explain`; `bounded` and `compare`, with its role `r`, `q` or `c`, for the agents' calls. |
| `transaction_id`, `sequence` | The identity of its transaction (`id()`) and its number among that transaction's executions, from 1. |
| `args` | The values of its parameters. |
| `outcome` | `finished`, `failed` with its error, `cancelled` or `dropped`. |
| `started_at`, `duration_us` | The wall-clock instant of the call, and the time from the call to the end. |
| `cpu_us`, `pages` | The CPU time and the logical pages of the thread from the call to the end, with what its planning read for the statistics and the estimates; an explanation's `execution` and a comparison's work count from the execution's start instead, so the same execution may show fewer pages there. |
| `rows`, `rows_examined` | The rows it gave and the rows it examined. |
| `memory_bytes`, `spill_bytes` | The most memory it kept at once, and what it wrote to disk. |
| `nodes` | For each operator of `plan`, in preorder: its pointer (`/root/input`), its estimated rows with the execution's values, the rows it gave and whether it gave all it had to (`completed`). |

The sink returns nothing and the execution waits for it, so it should be quick: copy what it needs and send it
elsewhere. It may read the usage counters. A panic in it, or while Krummi builds the record, loses that record and
does not change the execution's result. The estimates of `nodes` use the statistics the store already has: an
execution never samples the table to build its record, so an operator whose estimate needs a sample has `est_rows`
`None`.

```rust
use std::sync::{Arc, Mutex};

use krummi::table::value::ColumnType;
use krummi::{Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::{ExecuteOptions, ExecutionSink};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let sink = ExecutionSink::new(move |record| {
        let what = (record.origin.name(), record.outcome.name(), record.sequence, record.rows);
        kept.lock().unwrap().push((what, krummi_query::write_plan(&record.plan)));
    });
    let options = StoreOptions { execution_sink: Some(sink), ..StoreOptions::default() };
    let store = Store::open_temporary(&options)?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    write.open_table_with("t", TableMode::CreateNew(&schema))?;
    write.commit()?;

    let read = store.read()?;
    let statement = krummi_query::prepare(&read, r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#)?;
    let mut cursor = statement.execute(&read, &statement.args(), &ExecuteOptions::default())?;
    while cursor.next()?.is_some() {}

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].0, ("execute", "finished", 1, 0));
    assert!(seen[0].1.starts_with(r#"{"krummi":"plan/1","#));
    Ok(())
}
```

## Errors

An invalid document fails with the class invalid document and a code (`malformed_json`, `unknown_member`,
`unknown_op`, `invalid_chain`, `unknown_column`, `type_mismatch` and the rest of the table of codes of the queries
PRD), the JSON Pointer of the failure in the document as sent, what was expected and what was found; a document that
is not JSON has a line and a column instead. In an execution document the statement's paths are under `/statement`
(`/statement/root/columns/0`), and in a comparison under `/candidate` or `/reference`
(`/candidate/statement/root/columns/0`). The first failure wins, by phase (syntax, structure, binding, types and,
for plans, invariants) and, within one, by the order in which the document is read. Plans have codes of their own:
`invalid_refs` (a `refs` not in the form or with other columns or indexes than the plan uses, or a name not in it),
`too_many_ranges`, `invalid_range` (an interval with more `eq` values than its key has columns, with bounds, `prefix`
or `like_prefix` when `eq` fixes the whole key, or with `prefix` or `like_prefix` beside `lower`, `upper` or the other,
with `lower and upper, prefix or like_prefix, one of them` in `expected` and the members it has, such as
`lower and prefix`, in `found`), `unavailable_column` (a column the input of its operator does not give) and `missing_key` (an
input that does not give the primary key from the table). A `path` into a JSON column fails with `invalid_path` at
the step that is not a name or a position from 0 to 4294967295, or at `path` when it has no steps or more than 128 (at
`elem` when it has more than 128, or none in an `exists`), and an `elem` out of its place with `misplaced_elem`. When
rewriting an explanation, `invalid_diagnostics` (a `node`
that is not the pointer of the operator at its place, at that `node`, or not one entry per operator, at `nodes`). A
call given a kind of document it does not take fails with `unsupported_version` at `/krummi`. An execution's failure
has the path of the node whose work failed: the `scan` for the rows examined and a failure reading the store, the
`sort` for its memory and its spill, the `in` expression for its list. In a plan, the scan or the `key_lookup` for the
rows examined, a damage or a failure reading the store; the `sort`, `top_k`, `nearest`, `key_union` or `key_intersect`
for its memory and its spill (a query's `nearest` too); the scan for its points; the `limit` or `top_k` for a null `count`, `k` or `offset`; the `like`
expression for an invalid pattern.
`krummi_query::error_object(&error)` writes the error as the JSON object of the queries:

```rust
use krummi::table::value::ColumnType;
use krummi::{Column, Schema, Store, StoreOptions, TableMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    write.open_table_with("t", TableMode::CreateNew(&schema))?;
    write.commit()?;
    let read = store.read()?;
    let error = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["idd"],"input":{"op":"scan"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        krummi_query::error_object(&error),
        r#"{"class":"invalid_document","code":"unknown_column","path":"/root/columns/0","expected":"a column of table t","found":"idd","message":"unknown column idd in table t"}"#
    );
    Ok(())
}
```

## Bounded execution and comparison

`krummi_query::execute_bounded` executes an execution document as `execute` does, with at most `max_rows` rows, and
writes its `result` document: `columns`, each `{"name", "type", "nullable"}` with the type descriptor of `store/1`;
`rows`, each the list of its values in the order of `columns`; `truncated`, true when the statement, with its own
`limit`, had more rows than `max_rows`; and, only when the statement has a `nearest`, `exact`, as the cursor says it,
also when the result was cut. A result with `exact` is `result/1.1`
(`{"krummi":"result/1.1","columns":[...],"rows":[...],"truncated":false,"exact":false}`), and so is one with an `i8`
vector column, without `exact`; any other stays `result/1`, byte for byte. To know whether there are more, it reads one row past `max_rows` (so one row
when `max_rows` is 0), and a failure of the execution, also on that row, fails the call without the rows read. A
`max_rows` above `krummi_query::MAX_BOUNDED_ROWS` (10,000) fails with invalid options, checked with the other options
of the execution: after the document is prepared and before it executes, so it leaves no record. The rows of the
document do not count in the execution's memory. Its record, with a sink, has the origin `bounded` and says `finished`
also when it stopped at its maximum.

The values have the forms of the value table, and two more that Krummi only writes: a vector has the form of a vector
parameter, the list of its elements (`f32` as a float, `f16` as the shortest number that reads back as the same `f16`,
`bit` as 0 or 1) or, for `i8`, `{"scale": 0.0078125, "elements": [12, -3, 127]}`, its scale an `f32` written as a
float (`+0` for `-0`) and its elements integers; and a JSON document is itself, copied as stored, without escapes. A
null of the column and a stored JSON `null` are both written `null`. Each vector a result writes reads back as the value
of a vector parameter of its type and is written again with the same bytes.

`krummi_query::compare` compares a candidate execution document, of a query or a plan, with a reference execution
document of a query, in the snapshot of the transaction. It executes three times, in this order: the reference query
with the reference plan (a whole `table_scan`, its `filter`, its `sort` without a limit and its `project` or
`aggregate`), which gives R; the reference query with the plan Krummi chooses, Q; and the candidate, C. Its
`comparison/1` document has the members below; it is `comparison/1.1` when Q or C has an `i8` vector column, whose
values the row of a difference writes with their scale:

| Member | Holds |
|---|---|
| `verdict` | `engine_defect` when Q differs from R; else `not_admissible` when C does, and `admissible` when it does not. |
| `difference` | The first difference of Q (in a defect) or of C, missing when admissible: `{"kind": "columns"}` (other names, types or nulls), `{"kind": "count", "expected", "found"}`, `{"kind": "order", "position"}`, `{"kind": "row", "row"}`, or for a candidate that failed `{"kind": "error", "error"}` with the error object and its path under `/candidate`. |
| `candidate`, `reference` | The work of C and of Q: `rows_examined`, `pages` and `duration_us`, as in an explanation's `execution`; a candidate that failed, until it failed (zeros if it never ran). |

The rows compare by their written forms, a null of the column apart from a stored JSON `null`, and `min` and `max` of
`ci` or `ci_ai` text by their folded form. Rows with the same sort keys, compared as `sort` compares them, may come in
any order, also across the edge of a `limit`: position by position, each row of the result takes an equal one, not yet
taken, among R's rows with the sort keys of R's row at that position. The first position that cannot gives `order` when
its row is still among R's untaken rows, and `row` when R does not have it, or has it fewer times.

A reference with a `nearest` has as R the rows that pass (its filter met and a distance that is not null), sorted by
their exact distance as `sort` compares it (the square in `l2`) and then by the primary key: the order of the
`nearest`, without ties. Without `"approximate": true`, Q and C must be R's first `k` rows, by their visible values,
position by position. With it, they are judged with the result the permission requires, by their visible values: they
are admissible when some `min(k, rows that pass)` distinct rows that pass, in that order, project one by one to their
rows. Otherwise the first difference is, in this order, `columns`, `count` (they do not have `min(k, rows that pass)`
rows), and then, going through their rows from position 0 and pairing each with the first row that passes, after the
one paired before, whose projection is equal: `order` at the first position without a pair whose row is the projection
of some row that passes, else `row` with that row. So when the projection hides the key and the distance, a repeated or
swapped row that another row that passes shows the same is admissible.

R and Q run with the reference's limits and C with its own; their results, and what comparing them holds, count
together in the reference's `memory_bytes`, apart from each execution's memory, and passing it fails the call with
limit exceeded, without a path (`expected` the budget, `found` `memory_bytes`, as an execution's budget). Each row
is admitted by the lengths of its values before the comparison copies or writes it, so a large value fails the budget
without being copied. A failure of the store (damaged, I/O, disk full, out of memory) or a cancellation fails the call, as does a failure of
the reference, with its path under `/reference`; a reference whose statement is a plan fails with
`unsupported_version` at `/reference/statement/krummi`. Each of the three executions gives the sink a record with the
origin `compare` and its role, `r`, `q` and `c` in that order. Krummi does not read `result` or `comparison`, of any version:
every call that takes a document fails with `unsupported_version` on them.

```rust
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::ExecuteOptions;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open_temporary(&StoreOptions::default())?;
    let mut write = store.write()?;
    let schema = Schema::new(
        vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I32)],
        &["id"],
    );
    let table = write.open_table_with("t", TableMode::CreateNew(&schema))?;
    for id in 0..5 {
        write.insert_row(&table, &[("id", Value::I64(id)), ("n", Value::I32(id as i32 % 2))])?;
    }
    write.commit()?;
    let read = store.read()?;
    let all = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}},"args":[]}"#;
    let result = krummi_query::execute_bounded(&read, all, 2, &ExecuteOptions::default())?;
    assert_eq!(
        result,
        r#"{"krummi":"result/1","columns":[{"name":"id","type":{"type":"i64"},"nullable":false},{"name":"n","type":{"type":"i32"},"nullable":true}],"rows":[["0",0],["1",1]],"truncated":true}"#
    );
    let comparison = krummi_query::compare(&read, all, all, &ExecuteOptions::default())?;
    assert!(comparison.starts_with(r#"{"krummi":"comparison/1","verdict":"admissible","candidate":"#));
    Ok(())
}
```

## Functions for tools and agents

| Function | Gives |
|---|---|
| `krummi_query::describe_store(&tx)` | The store description, `store/1`; `store/1.1` when a table has a multi-entry index; `store/1.2` when a table has a vector index: each table with its identity, schema version and state, columns, primary key, indexes (with the `elements` of a multi-entry index) and vector indexes, each `{"name", "id", "col", "metric"}` (`metric` from `store/1.2` on, for example `{"name":"items_emb","id":"5c1e9a0b7d2f4361","col":"emb","metric":"l2"}`). |
| `krummi_query::validate(&tx, document)` | The normalized form of a query with its `bind` (the identities it uses), or a plan in Krummi's form, or its error, without executing it. |
| `krummi_query::rewrite(document)` | A query, plan, execution or explanation document of any version in Krummi's form, not normalized, written with the lowest version that has its constructs. |
| `krummi_query::json_schema(kind)` | The JSON Schema (draft 2020-12) of the current version of a kind: `query/1.2`, `plan/1.2`, `execution/1.3` (which also describes `execution/1` to `execution/1.2`), `explain/1.2`, `store/1.2` (which also describes `store/1` and `store/1.1`), `result/1.1` (which also describes `result/1`) or `comparison/1.1` (which also describes `comparison/1`). |
| `krummi_query::explain(&tx, &statement, how)` | The `explain/1` document of a statement, without values, with values or executed ([Explaining](#explaining)). |
| `krummi_query::explain_text(document)` | An `explain/1` document as text for people. |
| `krummi_query::execute(&tx, document, &options)` | The cursor of an `execution/1` document, of an `execution/1.1` one, whose statement may be a plan, of an `execution/1.2` one, whose statement may be `query/1.1` or `plan/1.1`, or of an `execution/1.3` one, whose statement may be `query/1.2`. |
| `krummi_query::execute_bounded(&tx, document, max_rows, &options)` | The `result` document of an execution document, with at most `max_rows` rows, from 0 to 10,000 ([Bounded execution and comparison](#bounded-execution-and-comparison)). |
| `krummi_query::compare(&tx, candidate, reference, &options)` | The `comparison` document of a candidate execution document against a reference query ([Bounded execution and comparison](#bounded-execution-and-comparison)). |

A document with a `bind` pins the identities of its table and columns: if one no longer matches, also after the
table was dropped, it fails with different schema instead of binding to other columns. `validate` writes the `bind`.
