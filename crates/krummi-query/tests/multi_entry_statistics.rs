//! The statistics of the multi-entry indexes' entries in the queries (TJ23, TJ15, TJ17 and TJ22 of the text and JSON
//! conditions PRD): AC-TJ10, a query whose `any` bounds a multi-entry index is explained from them with `"estimated"`
//! and the planner chooses between that index and the other paths by cost; AC-TJ13, they are built in the sampling,
//! which reads the JSON column of the index and not another, while that JSON column still has no statistics of its own
//! (JS10); and they are saved and seen by a write.

mod support;

use std::convert::Infallible;

use krummi::query::Explain;
use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Condition, ElementKey, ErrorKind, IndexDefinition, IndexElements, IndexMode,
    Schema, SchemaRule, Store, StoreOptions, TableMode,
};
use krummi_query::ExecuteOptions;
use support::rows;

const STRING: &str = r#"{"type":"string"}"#;

fn name(step: &str) -> JsonStep {
    JsonStep::Name(step.to_owned())
}

/// The document of the row `id` of a table of `distinct` products: two elements of `lines`, the product
/// `p{id % distinct}` and the product `q{id % 7}`, and the JSON column `other`.
fn row(id: i64, distinct: i64) -> Vec<(&'static str, Value<'static>)> {
    let doc = format!(
        r#"{{"lines":[{{"p":"p{}"}},{{"p":"q{}"}}]}}"#,
        id % distinct,
        id % 7
    );
    vec![
        ("id", Value::I64(id)),
        ("doc", Value::Json(Json::new(doc))),
        ("other", Value::Json(Json::new(r#"{"x":1}"#))),
    ]
}

/// Creates in `store` the table `o (id i64 key, doc json, other json)` with the multi-entry index `by_product` over
/// the elements of `doc` at `lines` keyed by `p` read as a `binary` string, and loads `rows` rows of `distinct`
/// products ([`row`]).
fn load(store: &Store, rows: i64, distinct: i64) {
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("other", ColumnType::Json),
        ],
        &["id"],
    );
    let o = write
        .open_table_with("o", TableMode::CreateNew(&schema))
        .unwrap();
    let index = IndexDefinition::new("by_product", Vec::new()).with_elements(IndexElements::new(
        "doc",
        vec![name("lines")],
        vec![ElementKey::new(
            vec![name("p")],
            JsonRead::String(Collation::Binary),
        )],
    ));
    write
        .create_index(&o, &index, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let loaded = store
        .bulk_load(
            "o",
            (0..rows).map(|id| Ok::<_, Infallible>(row(id, distinct))),
        )
        .unwrap();
    assert_eq!(loaded, rows as u64);
}

/// A `query/1.1` of `o` giving `id`, filtered by `predicate` with one string parameter.
fn query(predicate: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"o","params":[{STRING}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// The quantifier `op` over `doc` at `lines` whose elements have `p`, read as a `binary` string, equal to the parameter.
fn quantifier(op: &str) -> String {
    format!(
        r#"{{"op":"{op}","col":"doc","path":["lines"],"where":{{"op":"eq","elem":["p"],"read":{{"type":"string","collation":"binary"}},"value":{{"param":0}}}}}}"#
    )
}

/// The explanation of the query `doc` with the value `value`, or without values.
fn explained(tx: &dyn krummi::query::QueryTx, doc: &str, value: Option<&str>) -> serde_json::Value {
    let statement = krummi_query::prepare(tx, doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
    let text = match value {
        None => krummi_query::explain(tx, &statement, Explain::WithoutValues).unwrap(),
        Some(value) => {
            let mut args = statement.args();
            krummi_query::set_args(&mut args, format!(r#"["{value}"]"#)).unwrap();
            krummi_query::explain(tx, &statement, Explain::WithValues(&args)).unwrap()
        }
    };
    serde_json::from_str(&text).unwrap()
}

/// The path of the first `index_scan` of the operator `op` at `path`, depth first.
fn index_scan_path(op: &serde_json::Value, path: &str) -> Option<String> {
    if op["op"] == "index_scan" {
        return Some(path.to_owned());
    }
    if let Some(input) = op.get("input") {
        return index_scan_path(input, &format!("{path}/input"));
    }
    let inputs = op.get("inputs")?.as_array()?;
    (inputs.iter().enumerate())
        .find_map(|(i, input)| index_scan_path(input, &format!("{path}/inputs/{i}")))
}

/// The index of the first `index_scan` of the explanation `explained`, with the rows and the confidence of its node, or
/// `None` without an `index_scan`.
fn index_scan(explained: &serde_json::Value) -> Option<(String, f64, String)> {
    let path = index_scan_path(&explained["plan"]["root"], "/plan/root")?;
    let node = (explained["diagnostics"]["nodes"].as_array().unwrap().iter())
        .find(|n| n["node"] == path.as_str())
        .unwrap_or_else(|| panic!("{path}: {explained}"));
    let pointer = path.trim_start_matches("/plan/root");
    let scan = &explained["plan"]["root"].pointer(pointer).unwrap();
    Some((
        scan["index"].as_str().unwrap().to_owned(),
        node["est_rows"].as_f64().unwrap(),
        node["confidence"].as_str().unwrap().to_owned(),
    ))
}

/// The description of the path the planner chooses for the query `doc` with `value`.
fn chosen(store: &Store, doc: &str, value: &str) -> String {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut args = statement.args();
    krummi_query::set_args(&mut args, format!(r#"["{value}"]"#)).unwrap();
    let considered = statement.considered(&read, &args).unwrap();
    (considered.iter())
        .find(|c| c.chosen)
        .map(|c| c.description.clone())
        .unwrap_or_else(|| panic!("{considered:?}"))
}

/// The ids the query `doc` gives with `value`, in their order, through the planner's path or the alternative `at`.
fn ids(store: &Store, doc: &str, value: &str, at: Option<usize>) -> Vec<i64> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut args = statement.args();
    krummi_query::set_args(&mut args, format!(r#"["{value}"]"#)).unwrap();
    let options = ExecuteOptions::default();
    let mut cursor = match at {
        None => statement.execute(&read, &args, &options).unwrap(),
        Some(at) => statement
            .execute_alternative(&read, &args, &options, at)
            .unwrap(),
    };
    (rows(&mut cursor).iter())
        .map(|r| match r[0] {
            Value::I64(id) => id,
            ref other => panic!("{other:?}"),
        })
        .collect()
}

/// The seeks of `by_product` that the store counted.
fn seeks(store: &Store) -> u64 {
    let usage = store.usage().unwrap();
    usage.table("o").unwrap().index("by_product").unwrap().seeks
}

/// AC-TJ10: in a table of 100,000 rows with statistics where the product sought is in 10 rows, the `any` that bounds
/// the first property of the multi-entry index with `eq` is explained with values through the index, `"estimated"` in
/// its `index_scan`, and runs through it, each row once, as the scan gives them; the planner chooses by cost (CS5): the
/// full scan for a product of one row in seven; and `all` and `not any` do not read the index.
#[test]
fn ac_tj10_the_planner_chooses_a_multi_entry_index_by_the_statistics_of_its_entries() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    load(&store, 100_000, 10_000);
    store.analyze("o", None).unwrap();
    let doc = query(&quantifier("any"));
    let read = store.read().unwrap();
    let explanation = explained(&read, &doc, Some("p42"));
    let (index, rows, confidence) = index_scan(&explanation).expect("an index_scan");
    assert_eq!(
        (index.as_str(), confidence.as_str()),
        ("by_product", "estimated")
    );
    // The 10 entries of `p42`, from a sample of about 30,000 rows of 200,000 entries (ST1, TJ23).
    assert!((1.0..=100.0).contains(&rows), "{rows}: {explanation}");
    drop(read);
    assert_eq!(chosen(&store, &doc, "p42"), "union of index by_product");
    let want: Vec<i64> = (0..10).map(|i| 42 + i * 10_000).collect();
    let before = seeks(&store);
    let mut got = ids(&store, &doc, "p42", None);
    assert!(seeks(&store) > before);
    assert_eq!(got.len(), want.len(), "{got:?}");
    got.sort_unstable();
    assert_eq!(got, want);
    // The reference: the full scan, the planner's first alternative (PE16).
    let mut scanned = ids(&store, &doc, "p42", Some(0));
    scanned.sort_unstable();
    assert_eq!(scanned, want);
    // A product in one row of every seven: its entries and their rows cost more than reading the table.
    assert_eq!(chosen(&store, &doc, "q3"), "full scan");
    // `all` and `not any` do not bound the index (TJ17).
    let not_any = format!(r#"{{"op":"not","arg":{}}}"#, quantifier("any"));
    for predicate in [quantifier("all"), not_any] {
        let doc = query(&predicate);
        let read = store.read().unwrap();
        assert_eq!(index_scan(&explained(&read, &doc, Some("p42"))), None);
        drop(read);
        let before = seeks(&store);
        ids(&store, &doc, "p42", None);
        assert_eq!(seeks(&store), before, "{doc}");
    }
}

/// AC-TJ13: before it is analyzed, a query that bounds the multi-entry index is explained with `"estimated"` in its
/// `index_scan` after waiting for a sample (ST3); analyzing samples again; the hook of TJ22 shows that the samples read
/// the index's JSON column and not the other; and estimating, reading the statistics of or analyzing either JSON column
/// still fails with invalid schema (JS10), while the public read of the index's statistics gives none (ST16).
#[test]
fn ac_tj13_the_sampling_reads_the_json_column_of_a_multi_entry_index_and_not_another() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    load(&store, 1_000, 100);
    let doc = query(&quantifier("any"));
    let samples = store.statistics_samples();
    let read = store.read().unwrap();
    let (index, _, confidence) = index_scan(&explained(&read, &doc, Some("p1"))).unwrap();
    assert_eq!(
        (index.as_str(), confidence.as_str()),
        ("by_product", "estimated")
    );
    assert_eq!(store.statistics_samples(), samples + 1);
    drop(read);
    store.analyze("o", None).unwrap();
    assert_eq!(store.statistics_samples(), samples + 2);
    let read = store.read().unwrap();
    let table = read.open_table("o").unwrap();
    // Each sample read the 1,000 rows whole (ST1): their key and the index's column, never the other JSON column.
    assert_eq!(store.statistics_columns_read(&table, "id"), 2_000);
    assert_eq!(store.statistics_columns_read(&table, "doc"), 2_000);
    assert_eq!(store.statistics_columns_read(&table, "other"), 0);
    // Read whole, the 2,000 entries of 107 products give `p1`, among the ten most frequent values, and `p2`, which is
    // not, their 10 entries each: the 1,000 of `q0` to `q6` and the 30 of `p0`, `p1` and `p10` are the frequent ones,
    // and `(1 - 1,030 / 2,000) / (107 - 10)` the fraction of each other value (ST2 over the entries, TJ23).
    for value in ["p1", "p2"] {
        let (_, rows, confidence) = index_scan(&explained(&read, &doc, Some(value))).unwrap();
        assert_eq!(confidence, "estimated");
        assert!((rows - 10.0).abs() < 1e-9, "{value}: {rows}");
    }
    let json_column = |error: krummi::Error| match error {
        krummi::Error::InvalidSchema { rule, column, .. } => (rule, column),
        other => panic!("{other}"),
    };
    for column in ["doc", "other"] {
        let want = (SchemaRule::JsonColumn, Some(column.to_owned()));
        let condition = Condition::Equal {
            column,
            value: Value::Null,
        };
        assert_eq!(
            json_column(read.estimate(&table, &condition).unwrap_err()),
            want
        );
        assert_eq!(
            json_column(read.column_statistics(&table, column).unwrap_err()),
            want
        );
        let error = store.analyze("o", Some(column)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidSchema);
        assert_eq!(json_column(error), want);
    }
    assert!(
        read.index_statistics(&table, "by_product")
            .unwrap()
            .is_none()
    );
}

/// TJ23: the statistics of the entries are saved with those of the table, so that a reopened store estimates the
/// entries from them without sampling again; and a write that changed the table estimates them from what it sees.
#[test]
fn tj23_the_statistics_of_the_entries_are_saved_and_a_write_sees_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    load(&store, 1_000, 100);
    store.analyze("o", None).unwrap();
    store.wait_statistics_idle();
    let doc = query(&quantifier("any"));
    let estimate = |tx: &dyn krummi::query::QueryTx, value: &str| {
        let (_, rows, confidence) = index_scan(&explained(tx, &doc, Some(value))).unwrap();
        assert_eq!(confidence, "estimated");
        rows
    };
    let read = store.read().unwrap();
    let saved = estimate(&read, "p1");
    drop(read);
    store.close().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    let read = store.read().unwrap();
    assert_eq!(estimate(&read, "p1"), saved);
    assert_eq!(store.statistics_samples(), 0);
    drop(read);
    // A write that adds 20 rows of `p1`, each with one entry of it, and analyzes the table, sees its own: 30 entries.
    let mut write = store.write().unwrap();
    let o = write.open_table("o").unwrap();
    for id in 0..20 {
        let mut row = row(1_000 + id, 100);
        row[1].1 = Value::Json(Json::new(r#"{"lines":[{"p":"p1"},{"p":"p1"}]}"#));
        write.insert_row(&o, &row).unwrap();
    }
    write.analyze(&o, None).unwrap();
    assert_eq!(estimate(&write, "p1"), 30.0);
    drop(write);
    let read = store.read().unwrap();
    assert_eq!(estimate(&read, "p1"), saved);
}
