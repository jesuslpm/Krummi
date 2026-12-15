//! The nearest neighbours, T2 of the 17.4 run (VQ5, VQ7, VQ8, VQ13, VQ14 and VQ17 of the vectors in queries PRD): the
//! `nearest` node of the queries, exact, with its order and its ties (AC-VQ3), its filter applied before the search
//! (AC-VQ7), its errors (AC-VQ9), its written form and the fluent API (AC-VQ10) and its version (AC-VQ14); the `nearest`
//! operator of the plans over each kind of input (AC-VQ11), the distance operand in the other operators of a plan,
//! `top_k` by a distance, the errors of a `nearest` (AC-VQ9), its `k` checked by the admission, its memory and its
//! spill (AC-CS6), its vector column as a copy (AC-CS10), and the test hook that counts the distances of its search.
//!
//! The vector indexes and the approximate path (T3), the explanations of 17.4 (T4) and the comparisons (T5) have their
//! own tests.

mod support;

use std::path::Path;

use krummi::query::ExecutionLimits;
use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ElementKey, ErrorKind, IndexDefinition,
    IndexElements, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::ExecuteOptions;
use krummi_query::fluent::{self, col};
use support::documents::plan_refs_of;
use support::{rows, s};

/// The rows of the table `p`.
const ROWS: i64 = 1000;

/// The query vector of the tests: `[10.5, 3]`.
const QUERY: [f32; 2] = [10.5, 3.0];

/// The vector of row `id` of `p`: `[id % 50, id % 7]`, which repeats every 350 rows, so that rows tie; null in the rows
/// whose `id % 10` is 3.
fn vector_of(id: i64) -> Option<[f32; 2]> {
    (id % 10 != 3).then_some([(id % 50) as f32, (id % 7) as f32])
}

fn f32s(v: &[f32]) -> Value<'static> {
    Value::Vector(
        v.iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>()
            .into(),
    )
}

/// The key the exact search compares for `v` against [`QUERY`] (VI8): the square of the Euclidean distance, summed in
/// `f64` in the order of the kernels.
fn key_of(v: [f32; 2]) -> f64 {
    let d = |i: usize| f64::from(v[i]) - f64::from(QUERY[i]);
    d(0) * d(0) + d(1) * d(1)
}

/// A store with `p (id i64 key, v vector f32 2, g i32, name string, doc json)` holding [`ROWS`] rows: `g` is
/// `id % 100`, `name` is `"name {id}"`, and `doc` has the tags `a` and `b`. Its indexes: `by_g` over `g`, and the
/// multi-entry `by_tag`, over the elements of `doc` at `tags` read as strings, so that it has two entries of each row.
/// On disk in `folder`, else temporary.
fn store(folder: Option<&Path>) -> Store {
    let store = match folder {
        Some(folder) => Store::open(folder, &StoreOptions::default()).unwrap(),
        None => Store::open_temporary(&StoreOptions::default()).unwrap(),
    };
    let mut write = store.write().unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
            Column::new("g", ColumnType::I32),
            Column::new("name", ColumnType::String),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("v", vector_of(id).map_or(Value::Null, |v| f32s(&v))),
            ("g", Value::I32((id % 100) as i32)),
            ("name", s(&format!("name {id}"))),
            ("doc", Value::Json(Json::new(r#"{"tags":["a","b"]}"#))),
        ];
        write.insert_row(&p, &row).unwrap();
    }
    let by_g = IndexDefinition::new("by_g", vec![IndexKey::new("g")]);
    let by_tag = IndexDefinition::new("by_tag", Vec::new()).with_elements(IndexElements::new(
        "doc",
        vec![JsonStep::Name("tags".to_owned())],
        vec![ElementKey::new(
            Vec::new(),
            JsonRead::String(Collation::Binary),
        )],
    ));
    for index in [by_g, by_tag] {
        write
            .create_index(&p, &index, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// The ids of the rows of `p` that `passes`, nearest first, ties by the id (VQ5), the first `k`; none with a null
/// vector.
fn nearest_ids(passes: impl Fn(i64) -> bool, k: usize) -> Vec<i64> {
    let mut rows: Vec<(f64, i64)> = (0..ROWS)
        .filter(|&id| passes(id))
        .filter_map(|id| Some((key_of(vector_of(id)?), id)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    rows.into_iter().take(k).map(|(_, id)| id).collect()
}

/// The distance member, `l2` to the parameter 0.
const DISTANCE: &str = r#""distance":{"metric":"l2","to":{"param":0}}"#;

/// The declarations of the query vector and of `k`.
const PARAMS: &str = r#"{"type":"vector","element":"f32","dim":2},{"type":"u64"}"#;

/// A `plan/1.2` over `p` that pins `columns` and `indexes`, with `params` and `root`.
fn plan(store: &Store, columns: &[&str], indexes: &[&str], params: &str, root: &str) -> String {
    format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{params}],"root":{root}}}"#,
        plan_refs_of(store, "p", columns, indexes)
    )
}

/// A whole `table_scan` of `p` giving `cols`.
fn table_scan(cols: &str) -> String {
    format!(r#"{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":{cols}}}"#)
}

/// A `nearest` of `v` by [`DISTANCE`] with `k` the parameter 1, over `input`.
fn nearest(input: &str) -> String {
    format!(r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"input":{input}}}"#)
}

/// The rows of the document `doc` with the values `args`.
fn run(store: &Store, doc: &str, args: &[Value<'_>]) -> Vec<Vec<Value<'static>>> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut a = statement.args();
    for (at, v) in args.iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    support::run(store, &statement, &a)
}

/// The error of preparing `doc`, or of executing it with `args`.
fn error(store: &Store, doc: &str, args: &[Value<'_>]) -> krummi::Error {
    let read = store.read().unwrap();
    let statement = match krummi_query::prepare(&read, doc) {
        Ok(statement) => statement,
        Err(e) => return e,
    };
    let mut a = statement.args();
    for (at, v) in args.iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    match statement.execute(&read, &a, &ExecuteOptions::default()) {
        Ok(mut cursor) => match cursor.next() {
            Ok(_) => panic!("{doc} did not fail"),
            Err(e) => e,
        },
        Err(e) => e,
    }
}

fn id_of(value: &Value<'_>) -> i64 {
    match value {
        Value::I64(id) => *id,
        other => panic!("an id: {other:?}"),
    }
}

/// The arguments of the query vector and of `k`.
fn args(k: u64) -> [Value<'static>; 2] {
    [f32s(&QUERY), Value::U64(k)]
}

fn assert_invalid(error: &krummi::Error, code: C, path: &str, expected: &str, found: &str) {
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{error}");
    assert_eq!(q.path.as_deref(), Some(path), "{error}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{error}");
    assert_eq!(q.found, Some(Detail::text(found)), "{error}");
}

fn assert_invalid_value(error: &krummi::Error, path: &str, expected: &str, found: Detail) {
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
    let q = error.query().unwrap();
    assert_eq!(q.path.as_deref(), Some(path), "{error}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{error}");
    assert_eq!(q.found, Some(found), "{error}");
}

/// AC-VQ11: a `nearest` with a `k` of 5 over a `table_scan`, over an `index_scan` with `key_lookup`, over a `filter`,
/// and over an `index_scan` of a multi-entry index that gives each row twice, with `key_lookup` and `project` of the
/// distance above it, gives 5 distinct rows, nearest first and ties by the primary key, with the vector column and the
/// primary key of the `nearest`.
#[test]
fn ac_vq11_a_nearest_over_each_input_gives_the_k_nearest_rows_once() {
    let store = store(None);
    let by_g = r#"{"op":"index_scan","index":"by_g","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let by_tag =
        r#"{"op":"index_scan","index":"by_tag","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let lookup = |input: &str| {
        format!(r#"{{"op":"key_lookup","table":"p","cols":["id","v"],"input":{input}}}"#)
    };
    let filter = format!(
        r#"{{"op":"filter","predicate":{{"op":"lt","col":"g","value":{{"param":2}}}},"input":{}}}"#,
        table_scan(r#"["id","v","g"]"#)
    );
    let inputs: [(&str, String, &[&str], &[&str]); 4] = [
        ("table_scan", table_scan(r#"["v","id"]"#), &["id", "v"], &[]),
        ("index_scan", lookup(by_g), &["g", "id", "v"], &["by_g"]),
        ("filter", filter, &["g", "id", "v"], &[]),
        (
            "multi-entry",
            lookup(by_tag),
            &["doc", "id", "v"],
            &["by_tag"],
        ),
    ];
    let everything: Vec<i64> = nearest_ids(|_| true, 5);
    // Ties among the five, so that the primary key decides between rows at the same distance.
    assert!(everything.len() == 5, "{everything:?}");
    for (name, input, columns, indexes) in inputs {
        let filtered = name == "filter";
        let params = format!(r#"{PARAMS},{{"type":"i32"}}"#);
        let root = format!(
            r#"{{"op":"project","columns":["id","name",{{"col":"v",{DISTANCE},"as":"d"}},"v"],"input":{{"op":"key_lookup","table":"p","cols":["id","name","v"],"input":{}}}}}"#,
            nearest(&input)
        );
        let mut columns = columns.to_vec();
        columns.push("name");
        let doc = plan(
            &store,
            &columns,
            indexes,
            if filtered { &params } else { PARAMS },
            &root,
        );
        let mut values = args(5).to_vec();
        if filtered {
            values.push(Value::I32(40));
        }
        let rows = run(&store, &doc, &values);
        let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
        let want = match filtered {
            true => nearest_ids(|id| id % 100 < 40, 5),
            false => everything.clone(),
        };
        assert_eq!(ids, want, "{name}");
        for row in &rows {
            let id = id_of(&row[0]);
            let v = vector_of(id).unwrap();
            assert_eq!(row[1], s(&format!("name {id}")), "{name}");
            assert_eq!(row[2], Value::F64(key_of(v).sqrt()), "{name}");
            assert_eq!(row[3], f32s(&v), "{name}");
        }
    }
}

/// AC-VQ11 (VQ8): a `nearest` gives its vector column, then the primary key's columns, whatever order its input gives
/// them in; with `k` 0 no row; with a `k` greater than the rows with a distance, all of them, none with a null vector.
#[test]
fn ac_vq11_a_nearest_gives_its_column_and_the_key() {
    let store = store(None);
    let doc = plan(
        &store,
        &["g", "id", "v"],
        &[],
        PARAMS,
        &nearest(&table_scan(r#"["g","id","v"]"#)),
    );
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["v", "id"]);
    let rows = run(&store, &doc, &args(3));
    let want = nearest_ids(|_| true, 3);
    assert_eq!(rows.len(), 3);
    for (row, id) in rows.iter().zip(&want) {
        assert_eq!(row, &vec![f32s(&vector_of(*id).unwrap()), Value::I64(*id)]);
    }
    assert!(run(&store, &doc, &args(0)).is_empty());
    let all = run(&store, &doc, &args(10_000));
    let ids: Vec<i64> = all.iter().map(|r| id_of(&r[1])).collect();
    assert_eq!(ids, nearest_ids(|_| true, usize::MAX));
    assert_eq!(ids.len(), 900);
}

/// AC-VQ11 (VQ8): a `top_k` by a distance gives, in place of that key, the vector column it comes from, once, and the
/// primary key; its rows are the nearest.
#[test]
fn ac_vq11_a_top_k_by_a_distance_gives_the_vector_column_and_the_key() {
    let store = store(None);
    let root = format!(
        r#"{{"op":"top_k","keys":[{{"col":"v",{DISTANCE},"nulls":"last"}},{{"col":"id"}}],"k":{{"param":1}},"input":{}}}"#,
        table_scan(r#"["id","g","v"]"#)
    );
    let doc = plan(&store, &["g", "id", "v"], &[], PARAMS, &root);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["v", "id"]);
    let rows = run(&store, &doc, &args(5));
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[1])).collect();
    assert_eq!(ids, nearest_ids(|_| true, 5));
    assert!(
        rows.iter()
            .all(|r| r[0] == f32s(&vector_of(id_of(&r[1])).unwrap()))
    );
}

/// VQ8: `filter`, `project`, `sort` and `aggregate` of a plan take the distance operand, also over an input whose
/// columns are not in the order of the table's.
#[test]
fn vq8_the_operators_of_a_plan_take_the_distance_operand() {
    let store = store(None);
    let scan = table_scan(r#"["v","id"]"#);
    let model = |id: i64| vector_of(id).map(|v| key_of(v).sqrt());
    // `filter` by a threshold, `project` of the distance and `sort` by it, the nearest first.
    let root = format!(
        r#"{{"op":"project","columns":["id",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"sort","keys":[{{"col":"v",{DISTANCE}}},{{"col":"id"}}],"input":{{"op":"filter","predicate":{{"op":"lt","col":"v",{DISTANCE},"value":{{"param":1}}}},"input":{scan}}}}}}}"#
    );
    let doc = plan(
        &store,
        &["id", "v"],
        &[],
        r#"{"type":"vector","element":"f32","dim":2},{"type":"f64"}"#,
        &root,
    );
    let rows = run(&store, &doc, &[f32s(&QUERY), Value::F64(3.0)]);
    let mut want: Vec<(f64, i64)> = (0..ROWS)
        .filter_map(|id| Some((model(id)?, id)))
        .filter(|(d, _)| *d < 3.0)
        .collect();
    want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let found: Vec<(f64, i64)> = (rows.iter())
        .map(|r| match (&r[0], &r[1]) {
            (Value::I64(id), Value::F64(d)) => (*d, *id),
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(!want.is_empty());
    assert_eq!(found, want);
    // `aggregate` of the distance.
    let root = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"min","col":"v",{DISTANCE},"as":"near"}},{{"fn":"count","col":"v",{DISTANCE},"as":"n"}}],"input":{scan}}}"#
    );
    let doc = plan(
        &store,
        &["id", "v"],
        &[],
        r#"{"type":"vector","element":"f32","dim":2}"#,
        &root,
    );
    let rows = run(&store, &doc, &[f32s(&QUERY)]);
    let min = (0..ROWS).filter_map(model).min_by(f64::total_cmp).unwrap();
    assert_eq!(rows, vec![vec![Value::F64(min), Value::U64(900)]]);
}

/// AC-VQ9 and AC-VQ11: the errors of preparing a `nearest` of a plan, each with its code, its path, `expected` and
/// `found`.
#[test]
fn ac_vq9_the_errors_of_a_nearest_of_a_plan() {
    let store = store(None);
    let prepare = |doc: &str| {
        let read = store.read().unwrap();
        krummi_query::prepare(&read, doc).err().unwrap()
    };
    // An input without the primary key, or without the vector column.
    let doc = plan(
        &store,
        &["id", "v"],
        &[],
        PARAMS,
        &nearest(&table_scan(r#"["v"]"#)),
    );
    assert_invalid(
        &prepare(&doc),
        C::MissingKey,
        "/root/input",
        "the primary key column id",
        "table_scan",
    );
    let doc = plan(
        &store,
        &["id"],
        &[],
        PARAMS,
        &nearest(&table_scan(r#"["id"]"#)),
    );
    assert_invalid(
        &prepare(&doc),
        C::UnavailableColumn,
        "/root/col",
        "a column its input gives: id",
        "v",
    );
    // A `k` that is not a `u64`.
    let doc = plan(
        &store,
        &["id", "v"],
        &[],
        r#"{"type":"vector","element":"f32","dim":2},{"type":"i64"}"#,
        &nearest(&table_scan(r#"["id","v"]"#)),
    );
    assert_invalid(
        &prepare(&doc),
        C::TypeMismatch,
        "/root/k",
        "a u64 parameter",
        "a i64 parameter",
    );
    // A metric the column does not admit.
    let root = nearest(&table_scan(r#"["id","v"]"#)).replace("l2", "cosine");
    let doc = plan(&store, &["id", "v"], &[], PARAMS, &root);
    assert_eq!(prepare(&doc).query().unwrap().code, Some(C::TypeMismatch));
    // Its members.
    for member in ["col", "distance", "k", "input"] {
        let root = format!(
            r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"input":{}}}"#,
            table_scan(r#"["id","v"]"#)
        );
        let root = match member {
            "col" => root.replace(r#""col":"v","#, ""),
            "distance" => root.replace(&format!("{DISTANCE},"), ""),
            "k" => root.replace(r#""k":{"param":1},"#, ""),
            _ => root.replace(&format!(r#","input":{}"#, table_scan(r#"["id","v"]"#)), ""),
        };
        let doc = plan(&store, &["id", "v"], &[], PARAMS, &root);
        let e = prepare(&doc);
        let q = e.query().unwrap();
        assert_eq!(
            (q.code, q.path.as_deref(), q.expected.clone()),
            (
                Some(C::MissingMember),
                Some("/root"),
                Some(Detail::text(member))
            ),
            "{e}"
        );
    }
    // An `index` that `refs` pins and that is a secondary index, not a vector index of the table over `v` with that
    // metric (VQ8).
    let root = format!(
        r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"by_g","input":{}}}"#,
        table_scan(r#"["id","v"]"#)
    );
    let doc = plan(&store, &["id", "v"], &["by_g"], PARAMS, &root);
    assert_invalid(
        &prepare(&doc),
        C::TypeMismatch,
        "/root/index",
        "un índice vectorial sobre la columna con la métrica",
        "índice secundario",
    );
    // A `plan/1.1` does not have it (VQ14).
    let root = r#"{"op":"nearest","col":"v","k":{"param":0},"input":{"op":"table_scan","table":"p","ranges":[{}],"dir":"forward","cols":["id","v"]}}"#;
    let doc =
        plan(&store, &["id", "v"], &[], r#"{"type":"u64"}"#, root).replace("plan/1.2", "plan/1.1");
    assert_invalid(
        &prepare(&doc),
        C::UnknownOp,
        "/root/op",
        "table_scan, index_scan, key_lookup, filter, project, sort, limit, aggregate, top_k, key_union or key_intersect",
        "nearest",
    );
}

/// AC-VQ9 (VQ13): the admission of an execution fails a null `k` and one greater than 10,000 with invalid value at the
/// `nearest`, also over an empty table, and a zero query vector of a cosine distance also with a `k` of 0; the first in
/// the order of the document: a null `count` of a `limit` above it before a null `k`.
#[test]
fn ac_vq9_the_k_of_a_nearest_is_checked_at_its_execution() {
    let store = store(None);
    let empty = Store::open_temporary(&StoreOptions::default()).unwrap();
    {
        let mut write = empty.write().unwrap();
        let read = store.read().unwrap();
        let schema = read.describe_table("p").unwrap();
        let columns: Vec<Column> = (schema.columns().iter())
            .map(|c| {
                let column = Column::new(&c.name, c.ty);
                if c.nullable {
                    column
                } else {
                    column.not_null()
                }
            })
            .collect();
        let schema = Schema::new(columns, &["id"]);
        write
            .open_table_with("p", TableMode::CreateNew(&schema))
            .unwrap();
        write.commit().unwrap();
    }
    for store in [&store, &empty] {
        let doc = plan(
            store,
            &["id", "v"],
            &[],
            PARAMS,
            &nearest(&table_scan(r#"["id","v"]"#)),
        );
        let null = error(store, &doc, &[f32s(&QUERY), Value::Null]);
        assert_invalid_value(&null, "/root", "de 0 a 10000", Detail::Null);
        let over = error(store, &doc, &args(10_001));
        assert_invalid_value(&over, "/root", "de 0 a 10000", Detail::Json("10001".into()));
    }
    // A zero query vector of a cosine distance, at the `nearest` that has it, also with a `k` of 0.
    let cosine = Store::open_temporary(&StoreOptions::default()).unwrap();
    {
        let mut write = cosine.write().unwrap();
        let vector = VectorType {
            element: VectorElement::F32,
            dimension: 2,
            cosine: true,
        };
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("v", ColumnType::Vector(vector)),
            ],
            &["id"],
        );
        let p = write
            .open_table_with("p", TableMode::CreateNew(&schema))
            .unwrap();
        write
            .insert_row(&p, &[("id", Value::I64(1)), ("v", f32s(&[1.0, 2.0]))])
            .unwrap();
        write.commit().unwrap();
    }
    let root = nearest(&table_scan(r#"["id","v"]"#)).replace("l2", "cosine");
    let doc = plan(&cosine, &["id", "v"], &[], PARAMS, &root);
    for k in [0, 1] {
        let zero = error(&cosine, &doc, &[f32s(&[0.0, 0.0]), Value::U64(k)]);
        assert_invalid_value(
            &zero,
            "/root",
            "un vector no cero (N4)",
            Detail::Json("[0.0,0.0]".into()),
        );
    }
    // In an execution document, under `/statement`, with the `/statement` of its statement once.
    let read = cosine.read().unwrap();
    let execution =
        format!(r#"{{"krummi":"execution/1.3","statement":{doc},"args":[[0.0,0.0],"1"]}}"#);
    let zero = krummi_query::execute(&read, &execution, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_invalid_value(
        &zero,
        "/statement/root",
        "un vector no cero (N4)",
        Detail::Json("[0.0,0.0]".into()),
    );
    drop(read);
    // A null `count` of a `limit` above a null `k`: the `count`, first in the document.
    let root = format!(
        r#"{{"op":"limit","count":{{"param":2}},"input":{}}}"#,
        nearest(&table_scan(r#"["id","v"]"#))
    );
    let doc = plan(
        &store,
        &["id", "v"],
        &[],
        &format!(r#"{PARAMS},{{"type":"u64"}}"#),
        &root,
    );
    let e = error(&store, &doc, &[f32s(&QUERY), Value::Null, Value::Null]);
    assert_eq!(e.kind(), ErrorKind::InvalidValue, "{e}");
    assert_eq!(e.query().unwrap().path.as_deref(), Some("/root"), "{e}");
    assert_eq!(e.query().unwrap().expected, None, "{e}");
}

/// VQ12: a plan with a `nearest` is written with its members in their order, `index` when it has one, and the lowest
/// version that has it.
#[test]
fn vq12_a_plan_with_a_nearest_is_written_in_its_form() {
    let store = store(None);
    let root = format!(
        r#"{{"input":{},"k":{{"param":1}},"distance":{{"to":{{"param":0}},"metric":"l2"}},"col":"v","op":"nearest"}}"#,
        table_scan(r#"["id","v"]"#)
    );
    let doc = plan(&store, &["id", "v"], &[], PARAMS, &root);
    let read = store.read().unwrap();
    let written = krummi_query::validate(&read, &doc).unwrap();
    assert_eq!(krummi_query::rewrite(&doc).unwrap(), written);
    assert!(written.starts_with(r#"{"krummi":"plan/1.2","#), "{written}");
    let expected = format!(
        r#""root":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"input":{}}}}}"#,
        table_scan(r#"["id","v"]"#)
    );
    assert!(written.ends_with(&expected), "{written}");
}

/// VQ17: the test hook counts the distances that the search of a `nearest` computes, one for each row that passes its
/// filter, without those of the operators above it.
#[test]
fn vq17_the_hook_counts_the_distances_of_the_search() {
    let store = store(None);
    let root = format!(
        r#"{{"op":"project","columns":["id",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{}}}"#,
        nearest(&format!(
            r#"{{"op":"filter","predicate":{{"op":"eq","col":"g","value":{{"param":2}}}},"input":{}}}"#,
            table_scan(r#"["id","v","g"]"#)
        ))
    );
    let doc = plan(
        &store,
        &["g", "id", "v"],
        &[],
        &format!(r#"{PARAMS},{{"type":"i32"}}"#),
        &root,
    );
    let rows = run(&store, &doc, &[f32s(&QUERY), Value::U64(3), Value::I32(7)]);
    assert_eq!(rows.len(), 3);
    assert_eq!(krummi::query::testing::nearest_distances(), 10);
}

/// The memory limit of [`ac_cs6_a_nearest_past_its_memory_fails_or_spills`]: less than the rows of `p` need.
const SMALL: u64 = 64 << 10;

/// AC-CS6 (VQ17): a `nearest` keeps its candidates in the execution's memory: past the budget, in a temporary store
/// it fails with limit exceeded at its path, and in a store on disk it spills to `krummi.sort` and gives the same rows.
#[test]
fn ac_cs6_a_nearest_past_its_memory_fails_or_spills() {
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(SMALL),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let root = |store: &Store| {
        plan(
            store,
            &["doc", "id", "v"],
            &["by_tag"],
            PARAMS,
            &nearest(&format!(
                r#"{{"op":"key_lookup","table":"p","cols":["id","v"],"input":{}}}"#,
                r#"{"op":"index_scan","index":"by_tag","ranges":[{}],"dir":"forward","cols":["id"]}"#
            )),
        )
    };
    let temporary = store(None);
    let doc = root(&temporary);
    let read = temporary.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut a = statement.args();
    for (at, v) in args(900).iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    let mut cursor = statement.execute(&read, &a, &options).unwrap();
    let e = cursor.next().err().unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(e.query().unwrap().path.as_deref(), Some("/root"), "{e}");
    drop(cursor);
    drop(read);
    let tmp = tempfile::tempdir().unwrap();
    let on_disk = store(Some(tmp.path()));
    let doc = root(&on_disk);
    let read = on_disk.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut a = statement.args();
    for (at, v) in args(900).iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    let mut cursor = statement.execute(&read, &a, &options).unwrap();
    let first = cursor.next().unwrap().map(|r| r.values().len());
    assert_eq!(first, Some(2));
    assert!(
        std::fs::read_dir(tmp.path().join("krummi.sort"))
            .is_ok_and(|mut entries| entries.next().is_some()),
        "the nearest spilled"
    );
    drop(cursor);
    let mut cursor = statement.execute(&read, &a, &options).unwrap();
    let all = rows(&mut cursor);
    let ids: Vec<i64> = all.iter().map(|r| id_of(&r[1])).collect();
    assert_eq!(ids, nearest_ids(|_| true, 900));
    assert!(
        all.iter()
            .all(|r| r[0] == f32s(&vector_of(id_of(&r[1])).unwrap()))
    );
}

/// A `sort`, a `top_k` or a `nearest` over the rows of a `nearest` that spills keeps the vector column they come with,
/// so that the distance read above it is the one it gives in memory, never null.
#[test]
fn a_sort_over_a_nearest_that_spills_keeps_its_vector_column() {
    let spilling = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(SMALL),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let on_disk = store(Some(tmp.path()));
    let ordered = [
        r#""op":"sort","keys":[{"col":"id","desc":true}]"#.to_owned(),
        format!(r#""op":"top_k","keys":[{{"col":"v",{DISTANCE},"desc":true}}],"k":{{"param":1}}"#),
        format!(r#""op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}}"#),
    ];
    for op in &ordered {
        let root = format!(
            r#"{{"op":"project","columns":["id",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{{op},"input":{}}}}}"#,
            nearest(&table_scan(r#"["id","v"]"#))
        );
        let doc = plan(&on_disk, &["id", "v"], &[], PARAMS, &root);
        let in_memory = run(&on_disk, &doc, &args(900));
        assert_eq!(in_memory.len(), 900, "{op}");
        assert!(in_memory.iter().all(|r| r[1] != Value::Null), "{op}");
        let read = on_disk.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        for (at, v) in args(900).iter().enumerate() {
            a.set(at, v.clone()).unwrap();
        }
        let mut cursor = statement.execute(&read, &a, &spilling).unwrap();
        assert!(cursor.next().unwrap().is_some(), "{op}");
        assert!(
            std::fs::read_dir(tmp.path().join("krummi.sort"))
                .is_ok_and(|mut entries| entries.next().is_some()),
            "{op} spilled"
        );
        drop(cursor);
        let mut cursor = statement.execute(&read, &a, &spilling).unwrap();
        let spilled = rows(&mut cursor);
        assert_eq!(spilled, in_memory, "{op}");
    }
}

/// A `sort` over the results of an `aggregate` over a `nearest` measures each result once, wherever its position falls:
/// a result whose position matches that of the vector column the `nearest` gives is not taken for it, and a row that
/// fits the memory budget does not fail.
#[test]
fn a_sort_over_an_aggregate_over_a_nearest_measures_its_results() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    let text = "x".repeat(40 << 10);
    let row = [
        ("id", Value::I64(1)),
        ("v", f32s(&[1.0, 2.0])),
        ("name", s(&text)),
    ];
    write.insert_row(&p, &row).unwrap();
    write.commit().unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(SMALL),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let input = format!(
        r#"{{"op":"key_lookup","table":"p","cols":["id","name"],"input":{}}}"#,
        nearest(&table_scan(r#"["id","v"]"#))
    );
    let counts = r#"{"fn":"count","col":"id","as":"c"},{"fn":"min","col":"id","as":"lo"},{"fn":"max","col":"id","as":"hi"}"#;
    // With three columns, the nearest's distance is extraction 0 and its vector column extraction 1, at position 4:
    // the position of the last result. The text is the first or the second result, so a result taken for the vector
    // column would measure the text twice in the second order.
    let (one, id) = (Value::U64(1), Value::I64(1));
    for (first, text_at) in [
        (
            r#"{"fn":"max","col":"name","as":"text"},{"fn":"count","as":"n"}"#,
            0,
        ),
        (
            r#"{"fn":"count","as":"n"},{"fn":"max","col":"name","as":"text"}"#,
            1,
        ),
    ] {
        let root = format!(
            r#"{{"op":"sort","keys":[{{"col":"n"}}],"input":{{"op":"aggregate","aggregates":[{first},{counts}],"input":{input}}}}}"#
        );
        let doc = plan(&store, &["id", "v", "name"], &[], PARAMS, &root);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        for (at, v) in [f32s(&[1.0, 2.0]), Value::U64(1)].iter().enumerate() {
            a.set(at, v.clone()).unwrap();
        }
        let mut cursor = statement.execute(&read, &a, &options).unwrap();
        let all = rows(&mut cursor);
        // Each result as it is, `max(id)` at the position of the vector column included.
        let mut expected = vec![one.clone(), one.clone(), id.clone(), id.clone()];
        expected.insert(text_at, s(&text));
        assert_eq!(all, [expected], "{first}");
    }
}

/// AC-CS10 (*Salida* of the vectors in queries PRD): the vector column that a `nearest` gives is an owned copy, while
/// the columns read above it with `key_lookup`, the vector column too, borrow the store's pages.
#[test]
fn ac_cs10_the_vector_column_of_a_nearest_is_a_copy() {
    let store = store(None);
    let read = store.read().unwrap();
    let table = read.open_table("p").unwrap();
    let ids = nearest_ids(|_| true, 20);
    // How many values of each column of the rows of `root`, by `id` at `id_at`, are at the address of the stored row's
    // value of the column of that name.
    let at_the_page = |root: &str, columns: &[&str], id_at: usize| -> Vec<usize> {
        let doc = plan(&store, columns, &[], PARAMS, root);
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
        let mut a = statement.args();
        for (at, v) in args(20).iter().enumerate() {
            a.set(at, v.clone()).unwrap();
        }
        let mut cursor = statement
            .execute(&read, &a, &ExecuteOptions::default())
            .unwrap();
        let mut same = vec![0; names.len()];
        let mut n = 0;
        let ptr = |value: &Value<'_>| match value {
            Value::Vector(b) => Some(b.as_ptr()),
            Value::String(t) => Some(t.as_ptr()),
            _ => None,
        };
        while let Some(row) = cursor.next().unwrap() {
            let id = id_of(&row.value(id_at).unwrap());
            assert_eq!(id, ids[n]);
            let stored = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
            for (at, name) in names.iter().enumerate() {
                let (value, direct) = (row.value(at).unwrap(), stored.get(name).unwrap());
                assert_eq!(value, direct);
                same[at] += usize::from(ptr(&value).is_some() && ptr(&value) == ptr(&direct));
            }
            n += 1;
        }
        assert_eq!(n, 20);
        same
    };
    // The nearest's own `v`, a copy in every row.
    let own = at_the_page(&nearest(&table_scan(r#"["id","v"]"#)), &["id", "v"], 1);
    assert_eq!(own[0], 0, "{own:?}");
    // `v` and `name` read above it: as in the sorts' AC-CS10, most of them, not all, at the address of the page.
    let root = format!(
        r#"{{"op":"key_lookup","table":"p","cols":["id","v","name"],"input":{}}}"#,
        nearest(&table_scan(r#"["id","v"]"#))
    );
    let above = at_the_page(&root, &["id", "name", "v"], 0);
    assert!(above[1] > 10 && above[2] > 10, "{above:?}");
}

/// How many values of each result column of the execution of `doc` with `args`, whose rows are those of `ids` in that
/// order with the `id` at `id_at`, are at the address of the stored row's value of the column of that name: a borrowed
/// value of the store's pages (AC-CS10). Columns that are not of the table, a distance, count none.
fn borrowed_from_the_page(
    store: &Store,
    doc: &str,
    args: &[Value<'_>],
    ids: &[i64],
    id_at: usize,
) -> Vec<usize> {
    let read = store.read().unwrap();
    let table = read.open_table("p").unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    let mut a = statement.args();
    for (at, v) in args.iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    let mut cursor = statement
        .execute(&read, &a, &ExecuteOptions::default())
        .unwrap();
    let ptr = |value: &Value<'_>| match value {
        Value::Vector(b) => Some(b.as_ptr()),
        Value::String(t) => Some(t.as_ptr()),
        _ => None,
    };
    let mut same = vec![0; names.len()];
    let mut n = 0;
    while let Some(row) = cursor.next().unwrap() {
        let id = id_of(&row.value(id_at).unwrap());
        assert_eq!(id, ids[n], "{doc}");
        let stored = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
        for (at, name) in names.iter().enumerate() {
            let value = row.value(at).unwrap();
            if let Some(direct) = stored.get(name) {
                assert_eq!(value, direct, "{doc}");
                same[at] += usize::from(ptr(&value).is_some() && ptr(&value) == ptr(&direct));
            }
        }
        n += 1;
    }
    assert_eq!(n, ids.len(), "{doc}");
    same
}

/// AC-CS10 (*Salida* of the vectors in queries PRD) for the queries: the vector column of a query's `nearest` is an
/// owned copy, though the `nearest` did not spill, with or without `project`; its distance is a value the execution
/// computes; the other columns of its rows, and the vector column of a query without `nearest`, borrow the store's pages
/// as in 17.1 (most of them, not all, as in the sorts' AC-CS10).
#[test]
fn ac_cs10_the_vector_column_of_a_query_nearest_is_a_copy() {
    let store = store(None);
    let ids = nearest_ids(|_| true, 20);
    let projected = query(
        PARAMS,
        &format!(
            r#"{{"op":"project","columns":["id","v","name",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{}}}"#,
            nearest_node(r#"{"op":"scan"}"#)
        ),
    );
    let same = borrowed_from_the_page(&store, &projected, &args(20), &ids, 0);
    assert_eq!(same[1], 0, "the vector column of the nearest: {same:?}");
    assert!(same[2] > 10, "the name read with it: {same:?}");
    // The distance is an `f64` of the execution, not a value of the store.
    let rows = run(&store, &projected, &args(20));
    assert!(rows.iter().all(|r| matches!(r[3], Value::F64(_))));
    // Without `project`, every column of the table in the schema's order: `id`, `v`, `g`, `name`, `doc`.
    let whole = query(PARAMS, &nearest_node(r#"{"op":"scan"}"#));
    let same = borrowed_from_the_page(&store, &whole, &args(20), &ids, 0);
    assert_eq!(same[1], 0, "the vector column of the nearest: {same:?}");
    assert!(same[3] > 10, "the name read with it: {same:?}");
    // A query without `nearest` that sorts its rows: its vector column borrows the pages.
    let sorted = query(
        r#"{"type":"u64"}"#,
        r#"{"op":"project","columns":["id","v","name"],"input":{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"g"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"not","arg":{"op":"is_null","col":"v"}},"input":{"op":"scan"}}}}}"#,
    );
    let mut by_g: Vec<i64> = (0..ROWS).filter(|&id| vector_of(id).is_some()).collect();
    by_g.sort_by_key(|&id| (id % 100, id));
    by_g.truncate(20);
    let same = borrowed_from_the_page(&store, &sorted, &[Value::U64(20)], &by_g, 0);
    assert!(same[1] > 10 && same[2] > 10, "{same:?}");
}

/// A `query/1.2` of `p` with `params` and `root`.
fn query(params: &str, root: &str) -> String {
    format!(r#"{{"krummi":"query/1.2","table":"p","params":[{params}],"root":{root}}}"#)
}

/// A query `nearest` of `v` by [`DISTANCE`] with `k` the parameter 1, over `input`.
fn nearest_node(input: &str) -> String {
    format!(r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"input":{input}}}"#)
}

/// The filter `g < param 2` of the queries over the scan.
const BELOW: &str = r#"{"op":"filter","predicate":{"op":"lt","col":"g","value":{"param":2}},"input":{"op":"scan"}}"#;

/// A store with `t (id i64 key, v vector f32 2, g i32)`, whose distances to `[0, 0]` are distinct, equal in `f64` and
/// different in their square, and equal: by id, the keys (the squares) are 9, 2^24 + 2^-28, 2^24, 2, null, 2^24 and 1,
/// so that the distances of ids 1, 2 and 5 are all 4096 in `f64`. `g` is 1 in every row, under the index `by_g`.
fn ties() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
            Column::new("g", ColumnType::I32),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let tiny = 2f32.powi(-14);
    let vectors: [Option<[f32; 2]>; 7] = [
        Some([3.0, 0.0]),
        Some([4096.0, tiny]),
        Some([0.0, 4096.0]),
        Some([1.0, 1.0]),
        None,
        Some([-4096.0, 0.0]),
        Some([0.0, -1.0]),
    ];
    for (id, v) in vectors.iter().enumerate() {
        let row = [
            ("id", Value::I64(id as i64)),
            ("v", v.map_or(Value::Null, |v| f32s(&v))),
            ("g", Value::I32(1)),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    let by_g = IndexDefinition::new("by_g", vec![IndexKey::new("g")]);
    write.create_index(&t, &by_g, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    store
}

/// AC-VQ3 (VQ5): an exact `nearest` with `k` of 0, 1, the rows that pass, one more and 10,000 gives the rows in the
/// order of their keys, the squares in `l2`, ties by the primary key, none with a null vector; the same sequence with a
/// plan by the primary key, one by an index of 7.2 and one that scans the table; without `project`, every column in the
/// order of the schema; with a null query vector, no row.
#[test]
fn ac_vq3_an_exact_nearest_gives_the_rows_in_order_with_their_ties() {
    let store = ties();
    let read = store.read().unwrap();
    let order: Vec<i64> = vec![6, 3, 0, 2, 5, 1];
    let params = r#"{"type":"vector","element":"f32","dim":2},{"type":"u64"}"#;
    let doc = format!(
        r#"{{"krummi":"query/1.2","table":"t","params":[{params}],"root":{{"op":"project","columns":["id",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{}}}}}"#,
        nearest_node(r#"{"op":"scan"}"#)
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let run_k = |statement: &krummi_query::Statement, k: u64, q: Value<'static>| {
        let mut a = statement.args();
        a.set(0, q).unwrap();
        a.set(1, Value::U64(k)).unwrap();
        support::run(&store, statement, &a)
    };
    let zero = f32s(&[0.0, 0.0]);
    for k in [0u64, 1, 6, 7, 10_000] {
        let rows = run_k(&statement, k, zero.clone());
        let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
        let want: Vec<i64> = order.iter().copied().take(k as usize).collect();
        assert_eq!(ids, want, "k {k}");
    }
    // Ids 2, 5 and 1 are at the same distance in `f64`; id 1 after the others, by its square.
    let rows = run_k(&statement, 6, zero.clone());
    let distances: Vec<&Value<'_>> = rows.iter().map(|r| &r[1]).collect();
    assert_eq!(distances[3..], [&Value::F64(4096.0); 3]);
    assert!(run_k(&statement, 6, Value::Null).is_empty());
    // The same sequence with a plan by the primary key, one by `by_g` and one that scans the table.
    let refs = |columns: &[&str], indexes: &[&str]| plan_refs_of(&store, "t", columns, indexes);
    let inputs = [
        (
            r#"{"op":"table_scan","table":"t","ranges":[{"lower":[{"value":{"param":2},"inclusive":true}]}],"dir":"forward","cols":["id","v"]}"#,
            refs(&["id", "v"], &[]),
            r#",{"type":"i64"}"#,
        ),
        (
            r#"{"op":"key_lookup","table":"t","cols":["id","v"],"input":{"op":"index_scan","index":"by_g","ranges":[{}],"dir":"forward","cols":["id"]}}"#,
            refs(&["g", "id", "v"], &["by_g"]),
            "",
        ),
        (
            r#"{"op":"table_scan","table":"t","ranges":[{}],"dir":"forward","cols":["v","id"]}"#,
            refs(&["id", "v"], &[]),
            "",
        ),
    ];
    for (input, refs, lower) in inputs {
        let plan = format!(
            r#"{{"krummi":"plan/1.2","refs":{refs},"params":[{params}{lower}],"root":{{"op":"project","columns":["id"],"input":{}}}}}"#,
            nearest(input)
        );
        let statement = krummi_query::prepare(&read, &plan).unwrap_or_else(|e| panic!("{e}"));
        for k in [0u64, 1, 6, 7, 10_000] {
            let mut a = statement.args();
            a.set(0, zero.clone()).unwrap();
            a.set(1, Value::U64(k)).unwrap();
            if !lower.is_empty() {
                a.set(2, Value::I64(-1)).unwrap();
            }
            let ids: Vec<i64> = support::run(&store, &statement, &a)
                .iter()
                .map(|r| id_of(&r[0]))
                .collect();
            let want: Vec<i64> = order.iter().copied().take(k as usize).collect();
            assert_eq!(ids, want, "{input} k {k}");
        }
    }
    // Without `project`, every column of the table in the order of its schema.
    let doc = format!(
        r#"{{"krummi":"query/1.2","table":"t","params":[{params}],"root":{}}}"#,
        nearest_node(r#"{"op":"scan"}"#)
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["id", "v", "g"]);
    let rows = run_k(&statement, 2, zero);
    assert_eq!(
        rows,
        [
            vec![Value::I64(6), f32s(&[0.0, -1.0]), Value::I32(1)],
            vec![Value::I64(3), f32s(&[1.0, 1.0]), Value::I32(1)],
        ]
    );
}

/// AC-VQ11 (VQ5, VQ7): a query with a filter and a `nearest` gives the rows of the plans of
/// [`ac_vq11_a_nearest_over_each_input_gives_the_k_nearest_rows_once`], and the plan of its explanation, prepared and
/// executed, gives them too.
#[test]
fn ac_vq11_a_query_with_a_nearest_gives_the_rows_of_its_plans() {
    let store = store(None);
    let params = format!(r#"{PARAMS},{{"type":"i32"}}"#);
    let doc = query(
        &params,
        &format!(
            r#"{{"op":"project","columns":["id","name",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{}}}"#,
            nearest_node(BELOW)
        ),
    );
    let values = [f32s(&QUERY), Value::U64(5), Value::I32(40)];
    let want = nearest_ids(|id| id % 100 < 40, 5);
    let rows = run(&store, &doc, &values);
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, want);
    for row in &rows {
        let id = id_of(&row[0]);
        assert_eq!(row[1], s(&format!("name {id}")));
        assert_eq!(row[2], Value::F64(key_of(vector_of(id).unwrap()).sqrt()));
    }
    // The plan of its explanation: a `key_lookup` over the `nearest`.
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = support::member(&explained, "plan").unwrap();
    assert!(plan.contains(r#""op":"key_lookup""#), "{plan}");
    assert!(plan.contains(r#""op":"nearest""#), "{plan}");
    assert_eq!(run(&store, plan, &values), rows, "{plan}");
    // Without `project`, every column, also through the plan of its explanation.
    let doc = query(&params, &nearest_node(BELOW));
    let rows = run(&store, &doc, &values);
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = support::member(&explained, "plan").unwrap();
    assert_eq!(run(&store, plan, &values), rows, "{plan}");
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].len(), 5);
}

/// The rows of `big`: 100,000.
const BIG: i64 = 100_000;

/// AC-VQ7 (VQ7, VQ17): an exact `nearest` with `k` of 10, without the distance projected, over a table of 100,000 rows
/// with an equality filter on a column with an index of 7.2 that lets 100 pass: the hook counts 100 distances, the
/// filter goes before the search.
#[test]
fn ac_vq7_the_filter_goes_before_the_search() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
            Column::new("g", ColumnType::I32),
        ],
        &["id"],
    );
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..BIG {
        let v = [(id % 97) as f32, (id % 89) as f32];
        let row = [
            ("id", Value::I64(id)),
            ("v", f32s(&v)),
            ("g", Value::I32((id % 1000) as i32)),
        ];
        write.insert_row(&p, &row).unwrap();
    }
    let by_g = IndexDefinition::new("by_g", vec![IndexKey::new("g")]);
    write.create_index(&p, &by_g, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let doc = query(
        &format!(r#"{PARAMS},{{"type":"i32"}}"#),
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{}}}"#,
            nearest_node(
                r#"{"op":"filter","predicate":{"op":"eq","col":"g","value":{"param":2}},"input":{"op":"scan"}}"#
            )
        ),
    );
    let rows = run(&store, &doc, &[f32s(&QUERY), Value::U64(10), Value::I32(7)]);
    assert_eq!(krummi::query::testing::nearest_distances(), 100);
    let mut want: Vec<(f64, i64)> = (0..BIG)
        .filter(|id| id % 1000 == 7)
        .map(|id| (key_of([(id % 97) as f32, (id % 89) as f32]), id))
        .collect();
    want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let want: Vec<i64> = want.into_iter().take(10).map(|(_, id)| id).collect();
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, want);
}

/// AC-VQ9 (VQ5, VQ13, *Códigos de 17.4*): the errors of a query's `nearest`: `invalid_chain` with a `sort`, a `limit`
/// or an `aggregate` in its chain, at the first of them; `missing_member` without `col`, `distance` or `k`;
/// `type_mismatch` for a `k` that is not `u64`, at `k`; and, executing, invalid value for a null `k` or one above
/// 10,000, at the `nearest`, also over an empty table.
#[test]
fn ac_vq9_the_errors_of_a_nearest_of_a_query() {
    let store = store(None);
    let chain = "nearest sin sort, limit ni aggregate";
    let near = |input: &str| nearest_node(input);
    let sort = |input: &str| format!(r#"{{"op":"sort","keys":[{{"col":"id"}}],"input":{input}}}"#);
    let limit = |input: &str| format!(r#"{{"op":"limit","count":{{"param":1}},"input":{input}}}"#);
    let aggregate = |input: &str| {
        format!(r#"{{"op":"aggregate","aggregates":[{{"fn":"count","as":"n"}}],"input":{input}}}"#)
    };
    let scan = r#"{"op":"scan"}"#;
    let cases = [
        (near(&sort(scan)), "/root/input", "sort"),
        (limit(&near(scan)), "/root", "limit"),
        (sort(&near(scan)), "/root", "sort"),
        (near(&aggregate(scan)), "/root/input", "aggregate"),
        (aggregate(&near(scan)), "/root", "aggregate"),
        (limit(&sort(&near(scan))), "/root", "limit"),
    ];
    for (root, path, found) in cases {
        let doc = query(PARAMS, &root);
        assert_invalid(
            &error(&store, &doc, &[]),
            C::InvalidChain,
            path,
            chain,
            found,
        );
    }
    // Under a `project` of the distance, which uses the query vector when the `nearest` has no `distance`.
    for member in ["col", "distance", "k"] {
        let node = match member {
            "col" => near(scan).replace(r#""col":"v","#, ""),
            "distance" => near(scan).replace(&format!("{DISTANCE},"), ""),
            _ => near(scan).replace(r#""k":{"param":1},"#, ""),
        };
        let root = format!(
            r#"{{"op":"project","columns":[{{"col":"v",{DISTANCE},"as":"d"}}],"input":{node}}}"#
        );
        let params = match member {
            "k" => r#"{"type":"vector","element":"f32","dim":2}"#,
            _ => PARAMS,
        };
        let e = error(&store, &query(params, &root), &[]);
        let q = e.query().unwrap();
        assert_eq!(q.code, Some(C::MissingMember), "{member}: {e}");
        assert_eq!(q.path.as_deref(), Some("/root/input"), "{member}: {e}");
        assert_eq!(q.expected, Some(Detail::text(member)), "{member}: {e}");
    }
    let doc = query(
        r#"{"type":"vector","element":"f32","dim":2},{"type":"i64"}"#,
        &near(scan),
    );
    assert_invalid(
        &error(&store, &doc, &[]),
        C::TypeMismatch,
        "/root/k",
        "a u64 parameter",
        "a i64 parameter",
    );
    // Executing: a null `k` and one past 10,000, at the `nearest`, under a `project`.
    let doc = query(
        PARAMS,
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{}}}"#,
            near(scan)
        ),
    );
    let empty = Store::open_temporary(&StoreOptions::default()).unwrap();
    {
        let mut write = empty.write().unwrap();
        let vector = VectorType {
            element: VectorElement::F32,
            dimension: 2,
            cosine: false,
        };
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("v", ColumnType::Vector(vector)),
            ],
            &["id"],
        );
        write
            .open_table_with("p", TableMode::CreateNew(&schema))
            .unwrap();
        write.commit().unwrap();
    }
    for store in [&store, &empty] {
        let null = error(store, &doc, &[f32s(&QUERY), Value::Null]);
        assert_invalid_value(&null, "/root/input", "de 0 a 10000", Detail::Null);
        let over = error(store, &doc, &[f32s(&QUERY), Value::U64(10_001)]);
        assert_invalid_value(
            &over,
            "/root/input",
            "de 0 a 10000",
            Detail::Json("10001".into()),
        );
        assert!(run(store, &doc, &[f32s(&QUERY), Value::U64(10_000)]).len() <= 900);
    }
}

/// AC-VQ10, AC-VQ14 (VQ1, VQ5, VQ12, VQ14): a query's `nearest` is written with its members in their order and
/// `approximate` always, `false` when it was missing, in a `query/1.2`; the fluent API gives the same document as its
/// JSON; a `query/1.1` with a `nearest` fails with `unknown_op`; and with `"approximate": true` the result is the exact
/// one while no path is approximate (T2).
#[test]
fn ac_vq10_a_nearest_is_written_in_its_form() {
    let store = store(None);
    let read = store.read().unwrap();
    let shuffled = format!(
        r#"{{"root":{{"op":"project","input":{{"input":{BELOW},"k":{{"param":1}},"distance":{{"to":{{"param":0}},"metric":"l2"}},"col":"v","op":"nearest"}},"columns":["id"]}},"params":[{PARAMS},{{"type":"i32"}}],"table":"p","krummi":"query/1.2"}}"#
    );
    let written = without_bind(&krummi_query::validate(&read, &shuffled).unwrap());
    let expected = format!(
        r#"{{"krummi":"query/1.2","table":"p","params":[{PARAMS},{{"type":"i32"}}],"root":{{"op":"project","columns":["id"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"approximate":false,"input":{BELOW}}}}}}}"#
    );
    assert_eq!(written, expected);
    assert_eq!(krummi_query::rewrite(&shuffled).unwrap(), expected);
    // The fluent API: the query vector first, then `k`, then the filter's value, in the order of the calls.
    let fluent = fluent::table("p")
        .nearest(
            col("v").distance(
                krummi::table::VectorMetric::L2,
                fluent::VectorConstant::new(VectorElement::F32, 2, f32s(&QUERY)).unwrap(),
            ),
            5,
        )
        .filter(col("g").lt(40i32))
        .project(["id"]);
    assert_eq!(fluent.document(), expected);
    let approximate = fluent::table("p")
        .approximate_nearest(
            col("v").distance(
                krummi::table::VectorMetric::L2,
                fluent::VectorConstant::new(VectorElement::F32, 2, f32s(&QUERY)).unwrap(),
            ),
            5,
        )
        .document();
    assert!(
        approximate.contains(r#""approximate":true"#),
        "{approximate}"
    );
    let (statement, args) = fluent.prepare(&read).unwrap();
    let rows = support::run(&store, &statement, &args);
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, nearest_ids(|id| id % 100 < 40, 5));
    // `"approximate": true`, exact while T2 has no approximate path.
    let permitted = expected.replace(r#""approximate":false"#, r#""approximate":true"#);
    assert_eq!(
        without_bind(&krummi_query::validate(&read, &permitted).unwrap()),
        permitted
    );
    let values = [f32s(&QUERY), Value::U64(5), Value::I32(40)];
    let rows = run(&store, &permitted, &values);
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, nearest_ids(|id| id % 100 < 40, 5));
    // A `query/1.1` does not have it (VQ14): its `root` before its vector parameter, whose `invalid_type` would come
    // first.
    let root = &expected[expected.find(r#""root":"#).unwrap()..expected.len() - 1];
    let old = format!(
        r#"{{"krummi":"query/1.1","table":"p",{root},"params":[{PARAMS},{{"type":"i32"}}]}}"#
    );
    let e = krummi_query::validate(&read, &old).err().unwrap();
    let q = e.query().unwrap();
    assert_eq!(q.code, Some(C::UnknownOp), "{e}");
    assert_eq!(q.path.as_deref(), Some("/root/input/op"), "{e}");
}

/// AC-CS6 (VQ17): a query's `nearest` past its memory in a temporary store fails with limit exceeded at its path, and
/// in a store on disk spills and gives its rows.
#[test]
fn ac_cs6_a_query_nearest_past_its_memory_fails_at_its_path() {
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(SMALL),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let doc = query(
        PARAMS,
        &format!(
            r#"{{"op":"project","columns":["id","name","v","doc"],"input":{}}}"#,
            nearest_node(r#"{"op":"scan"}"#)
        ),
    );
    let execute = |store: &Store| {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        for (at, v) in args(900).iter().enumerate() {
            a.set(at, v.clone()).unwrap();
        }
        let mut cursor = statement.execute(&read, &a, &options)?;
        let rows = rows_or_error(&mut cursor)?;
        Ok::<_, krummi::Error>(rows)
    };
    let e = execute(&store(None)).err().unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(
        e.query().unwrap().path.as_deref(),
        Some("/root/input"),
        "{e}"
    );
    let tmp = tempfile::tempdir().unwrap();
    let rows = execute(&store(Some(tmp.path()))).unwrap();
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, nearest_ids(|_| true, 900));
}

/// AC-CS6 (VQ17): a query's `nearest` in a temporary store works with the least memory budget it needs, found by a
/// bisection, and gives its rows; with one byte less it fails with limit exceeded at its path.
#[test]
fn ac_cs6_a_query_nearest_at_its_memory_works_and_one_byte_less_fails() {
    let store = store(None);
    let read = store.read().unwrap();
    let doc = query(
        PARAMS,
        &format!(
            r#"{{"op":"project","columns":["id","v"],"input":{}}}"#,
            nearest_node(r#"{"op":"scan"}"#)
        ),
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut a = statement.args();
    for (at, v) in args(300).iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    let execute = |memory: u64| {
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                memory_bytes: Some(memory),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &a, &options)?;
        rows_or_error(&mut cursor)
    };
    // The least budget that works: it fails at `low` and works at `high`.
    let (mut low, mut high) = (0, 16 << 20);
    assert!(execute(low).is_err() && execute(high).is_ok());
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        match execute(middle) {
            Ok(_) => high = middle,
            Err(_) => low = middle,
        }
    }
    let rows = execute(high).unwrap();
    let ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
    assert_eq!(ids, nearest_ids(|_| true, 300));
    let e = execute(high - 1).err().unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(
        e.query().unwrap().path.as_deref(),
        Some("/root/input"),
        "{e}"
    );
}

/// The rows of `cursor`, or its first error.
fn rows_or_error(
    cursor: &mut krummi::query::Cursor<'_>,
) -> krummi::Result<Vec<Vec<Value<'static>>>> {
    let mut out = Vec::new();
    while let Some(row) = cursor.next()? {
        out.push(row.values().into_iter().map(Value::into_owned).collect());
    }
    Ok(out)
}

/// `doc`, a document `validate` wrote, without its `bind`.
fn without_bind(doc: &str) -> String {
    match (doc.find(r#","bind":"#), doc.find(r#","params":"#)) {
        (Some(from), Some(to)) => format!("{}{}", &doc[..from], &doc[to..]),
        _ => doc.to_owned(),
    }
}

/// The dimension of the vectors of [`wide`]: the query vector an `l2` distance prepares from them holds `8 * WIDE`
/// bytes.
const WIDE: usize = 4096;

/// A temporary store with `p (id i64 key, v vector(f32, WIDE))` and one row whose vector is all zeros.
fn wide() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: WIDE as u16,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    let row = [("id", Value::I64(0)), ("v", f32s(&[0.0; WIDE]))];
    write.insert_row(&table, &row).unwrap();
    write.commit().unwrap();
    store
}

/// VQ5, VQ17: the query vector an `l2` distance of `f32` prepares counts in the memory of the `nearest` that orders by
/// it, which fails at its own path past the budget, of a query and of a plan; and a `nearest` of `k` 0 gives no row
/// whatever the budget, because it prepares nothing.
#[test]
fn vq17_the_prepared_query_vector_counts_at_the_path_of_its_nearest() {
    let store = wide();
    let params = format!(r#"{{"type":"vector","element":"f32","dim":{WIDE}}},{{"type":"u64"}}"#);
    let of_query = query(&params, &nearest_node(r#"{"op":"scan"}"#));
    let of_plan = plan(
        &store,
        &["id", "v"],
        &[],
        &params,
        &nearest(&table_scan(r#"["id","v"]"#)),
    );
    let execute = |doc: &str, k: u64, memory: u64| {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, doc).unwrap();
        let mut a = statement.args();
        a.set(0, f32s(&[0.0; WIDE])).unwrap();
        a.set(1, Value::U64(k)).unwrap();
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                memory_bytes: Some(memory),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &a, &options)?;
        rows_or_error(&mut cursor)
    };
    for doc in [&of_query, &of_plan] {
        assert_eq!(
            execute(doc, 0, 0).unwrap(),
            Vec::<Vec<Value>>::new(),
            "{doc}"
        );
        let e = execute(doc, 1, 8 * WIDE as u64 - 1).err().unwrap();
        assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
        assert_eq!(e.query().unwrap().path.as_deref(), Some("/root"), "{e}");
    }
}

/// VQ5: a `nearest` of `k` 0 gives no row, but another of the same plan still gives its own: the query vector their
/// distance shares is prepared for it.
#[test]
fn vq5_a_nearest_of_k_0_leaves_the_other_nearest_of_its_plan_its_rows() {
    let store = store(None);
    let nearest_k = |param: usize| {
        format!(
            r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":{param}}},"input":{}}}"#,
            table_scan(r#"["id","v"]"#)
        )
    };
    let root = format!(
        r#"{{"op":"key_union","inputs":[{},{}]}}"#,
        nearest_k(1),
        nearest_k(2)
    );
    let params = format!(r#"{PARAMS},{{"type":"u64"}}"#);
    let doc = plan(&store, &["id", "v"], &[], &params, &root);
    let query = f32s(&QUERY);
    for (first, second) in [(0, 5), (5, 0)] {
        let rows = run(
            &store,
            &doc,
            &[query.clone(), Value::U64(first), Value::U64(second)],
        );
        let mut ids: Vec<i64> = rows.iter().map(|r| id_of(&r[0])).collect();
        ids.sort_unstable();
        let mut expected = nearest_ids(|_| true, 5);
        expected.sort_unstable();
        assert_eq!(ids, expected, "k {first} and {second}");
    }
}

/// VQ5, VQ8, VQ17: in a plan, only a `nearest` that searches prepares its query vector, counted at its own path: a
/// branch of `k` 0, or a `nearest` over one, prepares none and gives no row whatever the budget.
#[test]
fn vq17_a_plan_prepares_the_query_vectors_of_the_branches_that_search() {
    let store = wide();
    let vector = format!(r#"{{"type":"vector","element":"f32","dim":{WIDE}}}"#);
    let params = format!(r#"{vector},{vector},{{"type":"u64"}},{{"type":"u64"}}"#);
    let scan = table_scan(r#"["id","v"]"#);
    let near = |q: usize, k: usize, input: &str| {
        format!(
            r#"{{"op":"nearest","col":"v","distance":{{"metric":"l2","to":{{"param":{q}}}}},"k":{{"param":{k}}},"input":{input}}}"#
        )
    };
    let union = format!(
        r#"{{"op":"key_union","inputs":[{},{}]}}"#,
        near(0, 2, &scan),
        near(1, 3, &scan)
    );
    let nested = near(1, 3, &near(0, 2, &scan));
    let execute = |root: &str, q0: Value<'static>, k0: u64, k1: u64, memory: u64| {
        let doc = plan(&store, &["id", "v"], &[], &params, root);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        a.set(0, q0).unwrap();
        a.set(1, f32s(&[0.0; WIDE])).unwrap();
        a.set(2, Value::U64(k0)).unwrap();
        a.set(3, Value::U64(k1)).unwrap();
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                memory_bytes: Some(memory),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &a, &options)?;
        rows_or_error(&mut cursor)
    };
    let zeros = || f32s(&[0.0; WIDE]);
    let none = Vec::<Vec<Value>>::new();
    assert_eq!(
        execute(&union, zeros(), 0, 0, 0).unwrap(),
        none,
        "both of k 0"
    );
    assert_eq!(
        execute(&nested, zeros(), 0, 1, 0).unwrap(),
        none,
        "over one of k 0"
    );
    // Only the second branch searches, with a query vector.
    let e = execute(&union, Value::Null, 0, 1, 8 * WIDE as u64 - 1)
        .err()
        .unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(
        e.query().unwrap().path.as_deref(),
        Some("/root/inputs/1"),
        "{e}"
    );
    assert_eq!(
        execute(&union, Value::Null, 0, 1, 100_000).unwrap().len(),
        1
    );
}

/// VQ5, VQ8, VQ17: in a plan, each `nearest` prepares only its own query vector, when it reads its first row, counted
/// at its own path; a `nearest` of `k` 0 beside other inputs prepares nothing, whatever reads the rest of the plan.
#[test]
fn vq17_each_nearest_of_a_plan_prepares_its_own_query_vector() {
    let store = wide();
    let vector = format!(r#"{{"type":"vector","element":"f32","dim":{WIDE}}}"#);
    let params = format!(r#"{vector},{vector},{{"type":"u64"}},{{"type":"u64"}}"#);
    let near = |q: usize, k: usize| {
        format!(
            r#"{{"op":"nearest","col":"v","distance":{{"metric":"l2","to":{{"param":{q}}}}},"k":{{"param":{k}}},"input":{}}}"#,
            table_scan(r#"["id","v"]"#)
        )
    };
    let union = format!(
        r#"{{"op":"key_union","inputs":[{},{}]}}"#,
        near(0, 2),
        near(1, 3)
    );
    let beside = format!(
        r#"{{"op":"key_union","inputs":[{},{},{}]}}"#,
        table_scan(r#"["id"]"#),
        near(0, 2),
        near(1, 3)
    );
    let execute = |root: &str, k0: u64, k1: u64, memory: u64| {
        let doc = plan(&store, &["id", "v"], &[], &params, root);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        a.set(0, f32s(&[0.0; WIDE])).unwrap();
        a.set(1, f32s(&[0.0; WIDE])).unwrap();
        a.set(2, Value::U64(k0)).unwrap();
        a.set(3, Value::U64(k1)).unwrap();
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                memory_bytes: Some(memory),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &a, &options)?;
        rows_or_error(&mut cursor)
    };
    // One vector of 32,768 bytes fits in 50,000, two do not.
    assert_eq!(
        execute(&union, 0, 1, 50_000).unwrap().len(),
        1,
        "the first of k 0"
    );
    let e = execute(&union, 1, 1, 50_000).err().unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(
        e.query().unwrap().path.as_deref(),
        Some("/root/inputs/1"),
        "{e}"
    );
    assert_eq!(
        execute(&beside, 0, 0, 1_000).unwrap().len(),
        1,
        "beside a scan"
    );
}

/// VQ5, VQ17: the columns of an aggregate's rows are its results, never the extractions of the rows below it, so an
/// aggregate over a `nearest` of `k` 0 gives its row without preparing the query vector, whatever the budget.
#[test]
fn vq17_an_aggregate_over_a_nearest_prepares_no_query_vector_for_its_results() {
    let store = wide();
    let params = format!(r#"{{"type":"vector","element":"f32","dim":{WIDE}}},{{"type":"u64"}}"#);
    let root = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"min","col":"id","as":"lo"}},{{"fn":"max","col":"id","as":"hi"}},{{"fn":"count","col":"id","as":"n"}}],"input":{{"op":"nearest","col":"v","distance":{{"metric":"l2","to":{{"param":0}}}},"k":{{"param":1}},"input":{}}}}}"#,
        table_scan(r#"["id","v"]"#)
    );
    let doc = plan(&store, &["id", "v"], &[], &params, &root);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut a = statement.args();
    a.set(0, f32s(&[0.0; WIDE])).unwrap();
    a.set(1, Value::U64(0)).unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(0),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &a, &options).unwrap();
    assert_eq!(rows_or_error(&mut cursor).unwrap().len(), 1);
}

/// RR8, VQ17: preparing a plan reserves the list of the distances its `nearest` reads fallibly: every allocation that
/// fails makes `prepare` fail with the out-of-memory class, one of them at that list, of one number.
#[test]
fn vq17_preparing_a_plan_fails_with_out_of_memory_at_the_list_of_its_distances() {
    use krummi_pager::testing::{self as faults, Action, Op};
    let store = wide();
    let params = format!(r#"{{"type":"vector","element":"f32","dim":{WIDE}}},{{"type":"u64"}}"#);
    let root = format!(
        r#"{{"op":"nearest","col":"v","distance":{{"metric":"l2","to":{{"param":0}}}},"k":{{"param":1}},"input":{}}}"#,
        table_scan(r#"["id","v"]"#)
    );
    let doc = plan(&store, &["id", "v"], &[], &params, &root);
    let read = store.read().unwrap();
    faults::reset();
    krummi_query::prepare(&read, &doc).unwrap();
    let reservations = faults::count(Op::Alloc);
    let mut requested = Vec::new();
    for nth in 0..reservations {
        faults::reset();
        faults::inject(
            Op::Alloc,
            nth,
            Action::Fail(std::io::ErrorKind::OutOfMemory),
        );
        let prepared = krummi_query::prepare(&read, &doc);
        faults::reset();
        let Err(error) = prepared else { continue };
        let krummi::Error::OutOfMemory { requested: bytes } = error else {
            panic!("{nth}: {error}");
        };
        requested.push(bytes);
    }
    assert!(
        requested.contains(&(size_of::<usize>() as u64)),
        "{requested:?}"
    );
}
