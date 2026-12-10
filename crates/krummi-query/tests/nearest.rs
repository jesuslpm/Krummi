//! The nearest neighbours, T2 of the 17.4 run (VQ5, VQ7, VQ8, VQ13, VQ14 and VQ17 of the vectors in queries PRD): the
//! `nearest` operator of the plans over each kind of input (AC-VQ11), the distance operand in the other operators of a
//! plan, `top_k` by a distance, the errors of a `nearest` (AC-VQ9), its `k` checked by the admission, its memory and its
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
    // An `index`: in this release, none is a vector index of the table over `v` with that metric (VQ8).
    let root = format!(
        r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"by_g","input":{}}}"#,
        table_scan(r#"["id","v"]"#)
    );
    let doc = plan(&store, &["id", "v"], &[], PARAMS, &root);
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
