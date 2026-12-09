//! The use of the multi-entry indexes by the plans and the planner (TJ14, TJ15, TJ17 and TJ19 of the text and JSON
//! conditions PRD): AC-TJ11's `index_scan` over a multi-entry index (a row per entry, its intervals over its ordinary
//! columns and its properties, `unavailable_column` and `unsupported_version`), the PE18 counters, its `refs` and its
//! explanation with the estimates of TJ23, and AC-TJ10: the planner's path through it for an `any`, which reads each row
//! once and gives what a scan gives, and none for `all`, `not any` or an `any` that does not bound its first property.
//! The planner's choice by the statistics of its entries is in `multi_entry_statistics.rs`.

mod support;

use krummi::query::Explain;
use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ElementKey, ErrorKind, IndexDefinition,
    IndexElements, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::{ExecuteOptions, Statement};
use support::documents::plan_refs_of;
use support::rows;

/// The documents of the table `o`, by `id`. The entries of `by_line` (`p` folded, `c`) are: row 0 `(a, 2)` once and
/// `(b, 9)`; row 1 `(a, 9)`; row 3 `(b, null)` and `(a, 1)`; row 6 `(c, 5)` and, for an element that is no object,
/// `(null, null)`; row 7 `(a, 3)` and `(a, 4)`; and none for the rows 2, 4 and 5.
const DOCS: [Option<&str>; 8] = [
    Some(r#"{"lines":[{"p":"A","c":2},{"p":"b","c":9},{"p":"a","c":2}]}"#),
    Some(r#"{"lines":[{"p":"A","c":9}]}"#),
    Some(r#"{"lines":[]}"#),
    Some(r#"{"lines":[{"p":"B"},{"p":"A","c":1}]}"#),
    Some(r#"{"lines":"no"}"#),
    None,
    Some(r#"{"lines":[{"p":"C","c":5},7]}"#),
    Some(r#"{"lines":[{"p":"a","c":3},{"p":"a","c":4}]}"#),
];

/// The region of the row `id`.
fn region(id: i64) -> &'static str {
    if id % 2 == 0 { "N" } else { "S" }
}

fn name(step: &str) -> JsonStep {
    JsonStep::Name(step.to_owned())
}

/// A store with `o (id i64 key, region string, doc json, n i64)` holding [`DOCS`], `n` ten times the id, and the
/// multi-entry indexes `by_line`, over the elements of `doc` at `lines` keyed by `p` read as a `ci` string and `c` read
/// as an `i64`, including `n`; and `by_region`, keyed by `region` and then `p` read as a `binary` string.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("region", ColumnType::String),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I64),
        ],
        &["id"],
    );
    let o = write
        .open_table_with("o", TableMode::CreateNew(&schema))
        .unwrap();
    let lines = by_line_index();
    let regions = IndexDefinition::new("by_region", vec![IndexKey::new("region")]).with_elements(
        IndexElements::new(
            "doc",
            vec![name("lines")],
            vec![ElementKey::new(
                vec![name("p")],
                JsonRead::String(Collation::Binary),
            )],
        ),
    );
    for index in [lines, regions] {
        write
            .create_index(&o, &index, IndexMode::CreateNew)
            .unwrap();
    }
    for (id, doc) in DOCS.iter().enumerate() {
        let id = id as i64;
        let doc = doc.map_or(Value::Null, |d| Value::Json(Json::new(d)));
        let row = [
            ("id", Value::I64(id)),
            ("region", Value::String(region(id).into())),
            ("doc", doc),
            ("n", Value::I64(id * 10)),
        ];
        write.insert_row(&o, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The multi-entry index `by_line` of [`store`].
fn by_line_index() -> IndexDefinition {
    IndexDefinition::new("by_line", Vec::new())
        .with_elements(IndexElements::new(
            "doc",
            vec![name("lines")],
            vec![
                ElementKey::new(vec![name("p")], JsonRead::String(Collation::Ci)),
                ElementKey::new(vec![name("c")], JsonRead::I64),
            ],
        ))
        .with_included(&["n"])
}

/// A `plan/1.1` over `o` that pins `columns` and `indexes`, with `params` and `root`.
fn plan(store: &Store, columns: &[&str], indexes: &[&str], params: &str, root: &str) -> String {
    format!(
        r#"{{"krummi":"plan/1.1","refs":{},"params":[{params}],"root":{root}}}"#,
        plan_refs_of(store, "o", columns, indexes)
    )
}

/// An `index_scan` of `index` with `ranges`, in `dir`, giving `cols`.
fn ix(index: &str, ranges: &str, dir: &str, cols: &str) -> String {
    format!(
        r#"{{"op":"index_scan","index":"{index}","ranges":{ranges},"dir":"{dir}","cols":{cols}}}"#
    )
}

/// The plan of an `index_scan` of `by_line` with `ranges` in `dir`, giving `id`.
fn by_line(store: &Store, params: &str, ranges: &str, dir: &str) -> String {
    plan(
        store,
        &["doc", "id", "n"],
        &["by_line"],
        params,
        &ix("by_line", ranges, dir, r#"["id"]"#),
    )
}

/// An `execution/1.2` of `statement` with `args`.
fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
}

/// The rows of the execution document `doc`, in their order.
fn run(store: &Store, doc: &str) -> Vec<Vec<Value<'static>>> {
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    rows(&mut cursor)
}

fn as_i64(v: &Value<'_>) -> i64 {
    match v {
        Value::I64(v) => *v,
        other => panic!("{other:?}"),
    }
}

/// The ids of the rows of the execution document `doc`, in their order.
fn ids(store: &Store, doc: &str) -> Vec<i64> {
    run(store, doc).iter().map(|r| as_i64(&r[0])).collect()
}

const STRING: &str = r#"{"type":"string"}"#;
const I64: &str = r#"{"type":"i64"}"#;

#[test]
fn ac_tj11_an_index_scan_of_a_multi_entry_index_gives_a_row_per_entry_in_its_order() {
    let store = store();
    let all = by_line(&store, "", "[{}]", "forward");
    // The entries in the index's order: `p` folded with its nulls first, `c`, the primary key.
    assert_eq!(
        ids(&store, &execution(&all, "[]")),
        [6, 3, 0, 7, 7, 1, 3, 0, 6]
    );
    let all = by_line(&store, "", "[{}]", "backward");
    assert_eq!(
        ids(&store, &execution(&all, "[]")),
        [6, 0, 3, 1, 7, 7, 0, 3, 6]
    );
    // `eq` on the first property, folded as the index keeps it: a row once for each of its entries in the interval.
    let a = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    assert_eq!(ids(&store, &execution(&a, r#"["A"]"#)), [3, 0, 7, 7, 1]);
    // `eq` on both properties, bounds on the second, `prefix` on the first and `is_null`.
    let both = by_line(
        &store,
        &format!("{STRING},{I64}"),
        r#"[{"eq":[{"param":0},{"param":1}]}]"#,
        "forward",
    );
    assert_eq!(ids(&store, &execution(&both, r#"["a","2"]"#)), [0]);
    let above = by_line(
        &store,
        &format!("{STRING},{I64}"),
        r#"[{"eq":[{"param":0}],"lower":[{"value":{"param":1},"inclusive":false}]}]"#,
        "backward",
    );
    assert_eq!(ids(&store, &execution(&above, r#"["a","2"]"#)), [1, 7, 7]);
    let prefix = by_line(&store, STRING, r#"[{"prefix":{"param":0}}]"#, "forward");
    assert_eq!(ids(&store, &execution(&prefix, r#"["B"]"#)), [3, 0]);
    let null = by_line(&store, "", r#"[{"eq":[{"is_null":true}]}]"#, "forward");
    assert_eq!(ids(&store, &execution(&null, "[]")), [6]);
    let null_c = by_line(
        &store,
        STRING,
        r#"[{"eq":[{"param":0},{"is_null":true}]}]"#,
        "forward",
    );
    assert_eq!(ids(&store, &execution(&null_c, r#"["b"]"#)), [3]);
    // Two intervals over the same entries give each entry once, in the index's order.
    let two = by_line(
        &store,
        &format!("{STRING},{STRING}"),
        r#"[{"eq":[{"param":1}]},{"eq":[{"param":0}]}]"#,
        "forward",
    );
    assert_eq!(
        ids(&store, &execution(&two, r#"["a","A"]"#)),
        [3, 0, 7, 7, 1]
    );
    assert_eq!(
        ids(&store, &execution(&two, r#"["b","a"]"#)),
        [3, 0, 7, 7, 1, 3, 0]
    );
}

#[test]
fn ac_tj11_an_index_scan_of_a_multi_entry_index_gives_its_included_and_primary_key_columns() {
    let store = store();
    let doc = plan(
        &store,
        &["doc", "id", "n"],
        &["by_line"],
        STRING,
        &ix(
            "by_line",
            r#"[{"eq":[{"param":0}]}]"#,
            "forward",
            r#"["n","id"]"#,
        ),
    );
    let got: Vec<(i64, i64)> = run(&store, &execution(&doc, r#"["c"]"#))
        .iter()
        .map(|r| (as_i64(&r[0]), as_i64(&r[1])))
        .collect();
    assert_eq!(got, [(60, 6)]);
    // Ordinary columns then properties: `region`, then `p` read as a `binary` string.
    let doc = plan(
        &store,
        &["doc", "id", "region"],
        &["by_region"],
        &format!("{STRING},{STRING}"),
        &ix(
            "by_region",
            r#"[{"eq":[{"param":0},{"param":1}]}]"#,
            "forward",
            r#"["region","id"]"#,
        ),
    );
    let got: Vec<Vec<Value<'static>>> = run(&store, &execution(&doc, r#"["N","A"]"#));
    assert_eq!(got, [vec![Value::String("N".into()), Value::I64(0)]]);
    assert_eq!(
        ids(
            &store,
            &execution(
                &plan(
                    &store,
                    &["doc", "id", "region"],
                    &["by_region"],
                    &format!("{STRING},{STRING}"),
                    &ix(
                        "by_region",
                        r#"[{"eq":[{"param":0},{"param":1}]}]"#,
                        "forward",
                        r#"["id"]"#,
                    ),
                ),
                r#"["S","A"]"#
            )
        ),
        [1, 3]
    );
}

#[test]
fn ac_tj11_a_key_union_of_one_multi_entry_index_scan_gives_each_row_once_ascending() {
    let store = store();
    let doc = plan(
        &store,
        &["doc", "id", "n"],
        &["by_line"],
        STRING,
        &format!(
            r#"{{"op":"key_lookup","table":"o","cols":["id","n"],"input":{{"op":"key_union","inputs":[{}]}}}}"#,
            ix(
                "by_line",
                r#"[{"eq":[{"param":0}]}]"#,
                "forward",
                r#"["id"]"#
            )
        ),
    );
    assert_eq!(ids(&store, &execution(&doc, r#"["a"]"#)), [0, 1, 3, 7]);
}

/// The error of preparing `doc` over `store`.
fn prepare_error(store: &Store, doc: &str) -> krummi::Error {
    let read = store.read().unwrap();
    match krummi_query::prepare(&read, doc) {
        Ok(_) => panic!("{doc} prepared"),
        Err(e) => e,
    }
}

#[test]
fn ac_tj11_a_column_a_multi_entry_index_does_not_give_is_unavailable() {
    let store = store();
    for (cols, column, refs) in [
        (r#"["doc"]"#, "doc", &["doc", "id", "n"][..]),
        (
            r#"["id","region"]"#,
            "region",
            &["doc", "id", "n", "region"],
        ),
    ] {
        let doc = plan(
            &store,
            refs,
            &["by_line"],
            "",
            &ix("by_line", "[{}]", "forward", cols),
        );
        let error = prepare_error(&store, &doc);
        let query = error.query().unwrap_or_else(|| panic!("{error}"));
        assert_eq!(query.code, Some(C::UnavailableColumn), "{error}");
        let at = if column == "doc" { 0 } else { 1 };
        assert_eq!(
            query.path.as_deref(),
            Some(format!("/root/cols/{at}").as_str())
        );
        assert_eq!(
            query.expected,
            Some(Detail::text("a column index by_line gives: n, id")),
            "{error}"
        );
    }
}

#[test]
fn ac_tj14_the_refs_of_a_multi_entry_index_are_its_ordinary_json_and_included_columns() {
    let store = store();
    // `by_region`: `region`, `doc` and the primary key; `by_line`: `doc`, `n` and the primary key.
    let region = |columns: &[&str]| {
        plan(
            &store,
            columns,
            &["by_region"],
            "",
            &ix("by_region", "[{}]", "forward", r#"["id"]"#),
        )
    };
    let read = store.read().unwrap();
    krummi_query::prepare(&read, region(&["doc", "id", "region"])).unwrap();
    for columns in [
        &["id", "region"][..],
        &["doc", "id"],
        &["doc", "id", "n", "region"],
    ] {
        let error = prepare_error(&store, &region(columns));
        let query = error.query().unwrap_or_else(|| panic!("{error}"));
        assert_eq!(query.code, Some(C::InvalidRefs), "{columns:?}: {error}");
        assert_eq!(query.path.as_deref(), Some("/refs/0/columns"));
        assert_eq!(
            query.expected,
            Some(Detail::text(
                "exactly the columns the plan reads, those of the primary key and those of the keys of its indexes: doc, id, region"
            )),
            "{error}"
        );
    }
    let line = |columns: &[&str]| {
        plan(
            &store,
            columns,
            &["by_line"],
            "",
            &ix("by_line", "[{}]", "forward", r#"["id"]"#),
        )
    };
    krummi_query::prepare(&read, line(&["doc", "id", "n"])).unwrap();
    let error = prepare_error(&store, &line(&["doc", "id"]));
    assert_eq!(error.query().unwrap().code, Some(C::InvalidRefs), "{error}");
}

#[test]
fn ac_tj11_a_plan_1_that_reads_a_multi_entry_index_is_an_unsupported_version() {
    let store = store();
    let doc = by_line(&store, "", "[{}]", "forward").replace("plan/1.1", "plan/1");
    let error = prepare_error(&store, &doc);
    let query = error.query().unwrap_or_else(|| panic!("{error}"));
    assert_eq!(error.kind(), ErrorKind::InvalidDocument);
    assert_eq!(query.code, Some(C::UnsupportedVersion), "{error}");
    assert_eq!(query.path.as_deref(), Some("/krummi"));
    assert_eq!(query.expected, Some(Detail::text("plan/1.1")));
    assert_eq!(query.found, Some(Detail::text("plan/1")));
    // In an execution, at the statement's member; and validating it.
    let read = store.read().unwrap();
    let error = krummi_query::execute(
        &read,
        format!(r#"{{"krummi":"execution/1.1","statement":{doc},"args":[]}}"#),
        &ExecuteOptions::default(),
    )
    .err()
    .unwrap();
    let query = error.query().unwrap_or_else(|| panic!("{error}"));
    assert_eq!(query.code, Some(C::UnsupportedVersion), "{error}");
    assert_eq!(query.path.as_deref(), Some("/statement/krummi"));
    let error = krummi_query::validate(&read, &doc).unwrap_err();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::UnsupportedVersion),
        "{error}"
    );
    // The same plan as plan/1.1 is valid, and is written as plan/1.1.
    let current = by_line(&store, "", "[{}]", "forward");
    assert_eq!(krummi_query::validate(&read, &current).unwrap(), current);
}

#[test]
fn ac_tj11_the_counters_count_the_seeks_and_entries_of_a_multi_entry_index() {
    let store = store();
    let doc = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    let usage = || store.usage().unwrap().table("o").unwrap().clone();
    let before = usage();
    assert_eq!(ids(&store, &execution(&doc, r#"["a"]"#)).len(), 5);
    let after = usage();
    let (b, a) = (
        before.index("by_line").unwrap(),
        after.index("by_line").unwrap(),
    );
    assert_eq!(a.seeks - b.seeks, 1);
    assert_eq!(a.scans - b.scans, 0);
    assert_eq!(a.entries_read - b.entries_read, 5);
}

/// The diagnostics of the scan of `explained`: its rows and confidence.
fn scan_estimate(explained: &str, node: &str) -> (f64, String) {
    let doc: serde_json::Value = serde_json::from_str(explained).unwrap();
    let found = (doc["diagnostics"]["nodes"].as_array().unwrap().iter())
        .find(|n| n["node"] == node)
        .unwrap_or_else(|| panic!("{node}: {explained}"))
        .clone();
    (
        found["est_rows"].as_f64().unwrap(),
        found["confidence"].as_str().unwrap().to_owned(),
    )
}

/// The explanation of `doc` over `store`, without values or with `args`.
fn explained(store: &Store, doc: &str, args: Option<&str>) -> String {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
    match args {
        None => krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap(),
        Some(args) => {
            let mut values = statement.args();
            krummi_query::set_args(&mut values, args).unwrap();
            krummi_query::explain(&read, &statement, Explain::WithValues(&values)).unwrap()
        }
    }
}

/// TJ23 and the multi-entry parts of AC-TJ12: the entries of `by_line` are 9, of which 5 are `a`, 2 `b`, 1 `c` and 1
/// has a null `p`, all among the frequent values of its first column, since the table is read whole (ST1). With values
/// an interval is estimated from those statistics; without them an equality by the average entries of a value,
/// `(1 - 1/9) × 9 / 3`, and bounds by every entry; the whole index by every entry, with values or not.
#[test]
fn ac_tj12_a_multi_entry_index_scan_is_estimated_from_the_statistics_of_its_entries() {
    let store = store();
    let eq = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    let without = explained(&store, &eq, None);
    assert!(
        without.starts_with(r#"{"krummi":"explain/1.1","plan":{"krummi":"plan/1.1","#),
        "{without}"
    );
    let average = (1.0 - 1.0 / 9.0) * 9.0 / 3.0;
    let (rows, confidence) = scan_estimate(&without, "/plan/root");
    assert!((rows - average).abs() < 1e-9, "{without}");
    assert_eq!(confidence, "average");
    for (value, want) in [("a", 5.0), ("B", 2.0), ("c", 1.0), ("z", 0.0)] {
        let with = explained(&store, &eq, Some(&format!(r#"["{value}"]"#)));
        assert_eq!(
            scan_estimate(&with, "/plan/root"),
            (want, "estimated".to_owned()),
            "{value}"
        );
    }
    // Bounds: every entry without values, the entries from `b` with them.
    let from = by_line(
        &store,
        STRING,
        r#"[{"lower":[{"value":{"param":0},"inclusive":true}]}]"#,
        "forward",
    );
    assert_eq!(
        scan_estimate(&explained(&store, &from, None), "/plan/root"),
        (9.0, "upper_bound".to_owned())
    );
    assert_eq!(
        scan_estimate(&explained(&store, &from, Some(r#"["b"]"#)), "/plan/root"),
        (3.0, "estimated".to_owned())
    );
    // The whole index: every entry, more than the table's 8 rows.
    let whole = by_line(&store, "", "[{}]", "forward");
    for args in [None, Some("[]")] {
        assert_eq!(
            scan_estimate(&explained(&store, &whole, args), "/plan/root"),
            (9.0, "estimated".to_owned())
        );
    }
    let text = krummi_query::explain_text(&without).unwrap();
    assert!(
        text.contains("index_scan by_line [= $0] forward (id)"),
        "{text}"
    );
    // Validated against the catalog, the plan is written as plan/1.1.
    let read = store.read().unwrap();
    assert_eq!(krummi_query::validate(&read, &eq).unwrap(), eq);
}

/// TJ23: the `key_union` that gives each row of a multi-entry index once has its input's confidence, and the rows of
/// its entries up to the table's rows.
#[test]
fn ac_tj12_a_key_union_of_one_multi_entry_index_scan_has_its_input_s_confidence() {
    let store = store();
    let doc = plan(
        &store,
        &["doc", "id", "n"],
        &["by_line"],
        STRING,
        &format!(
            r#"{{"op":"key_union","inputs":[{}]}}"#,
            ix(
                "by_line",
                r#"[{"eq":[{"param":0}]}]"#,
                "forward",
                r#"["id"]"#
            )
        ),
    );
    let average = (1.0 - 1.0 / 9.0) * 9.0 / 3.0;
    let without = explained(&store, &doc, None);
    let (rows, confidence) = scan_estimate(&without, "/plan/root");
    assert!((rows - average).abs() < 1e-9, "{without}");
    assert_eq!(confidence, "average");
    let with = explained(&store, &doc, Some(r#"["a"]"#));
    assert_eq!(
        scan_estimate(&with, "/plan/root"),
        (5.0, "estimated".to_owned())
    );
    assert_eq!(
        scan_estimate(&with, "/plan/root/inputs/0"),
        (5.0, "estimated".to_owned())
    );
    // Of the whole index, its 9 entries are at most the table's 8 rows.
    let whole = plan(
        &store,
        &["doc", "id", "n"],
        &["by_line"],
        "",
        &format!(
            r#"{{"op":"key_union","inputs":[{}]}}"#,
            ix("by_line", "[{}]", "forward", r#"["id"]"#)
        ),
    );
    assert_eq!(
        scan_estimate(&explained(&store, &whole, None), "/plan/root"),
        (8.0, "estimated".to_owned())
    );
}

/// TJ15 and TJ23: a bound on a key column of a multi-entry index after the first does not narrow the estimate, which is
/// every entry of the prefix before it: with values an upper bound, not an estimate. `by_region` has 5 entries of `N`
/// (row 0 `A`, `b` and `a`; row 6 `C` and a null) and 9 in all; an equality alone, every bound used, stays estimated.
#[test]
fn ac_tj12_a_bound_after_the_first_key_column_of_a_multi_entry_index_is_an_upper_bound() {
    let store = store();
    let by_region = |params: &str, ranges: &str| {
        plan(
            &store,
            &["doc", "id", "region"],
            &["by_region"],
            params,
            &ix("by_region", ranges, "forward", r#"["id"]"#),
        )
    };
    let two = format!("{STRING},{STRING}");
    for ranges in [
        r#"[{"eq":[{"param":0}],"upper":[{"value":{"param":1},"inclusive":false}]}]"#,
        r#"[{"eq":[{"param":0}],"lower":[{"value":{"param":1},"inclusive":true}]}]"#,
        r#"[{"eq":[{"param":0}],"prefix":{"param":1}}]"#,
    ] {
        let doc = by_region(&two, ranges);
        assert_eq!(
            scan_estimate(&explained(&store, &doc, Some(r#"["N","b"]"#)), "/plan/root"),
            (5.0, "upper_bound".to_owned()),
            "{ranges}"
        );
        assert_eq!(
            scan_estimate(&explained(&store, &doc, None), "/plan/root"),
            (9.0, "upper_bound".to_owned()),
            "{ranges}"
        );
    }
    let eq = by_region(STRING, r#"[{"eq":[{"param":0}]}]"#);
    assert_eq!(
        scan_estimate(&explained(&store, &eq, Some(r#"["N"]"#)), "/plan/root"),
        (5.0, "estimated".to_owned())
    );
}

#[test]
fn ac_tj19_rewrite_keeps_the_declared_version_of_a_plan_with_an_index_scan() {
    let store = store();
    let read = store.read().unwrap();
    // A plan/1.1 whose only 1.1 construct is an index_scan of a multi-entry index, which `rewrite` cannot tell without
    // the catalog: it keeps its version, and what it writes validates and prepares.
    let doc = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    let rewritten = krummi_query::rewrite(&doc).unwrap();
    assert_eq!(rewritten, doc);
    assert_eq!(krummi_query::validate(&read, &rewritten).unwrap(), doc);
    krummi_query::prepare(&read, &rewritten).unwrap();
    // As the statement of an execution, which stays execution/1.2 and runs.
    let exec = execution(&doc, r#"["a"]"#);
    let rewritten = krummi_query::rewrite(&exec).unwrap();
    assert_eq!(rewritten, exec);
    assert_eq!(ids(&store, &rewritten), [3, 0, 7, 7, 1]);
    // A plan/1 stays plan/1, alone and in an execution/1.1: the documents of 17.2 keep their bytes.
    let old = doc.replace("plan/1.1", "plan/1");
    assert_eq!(krummi_query::rewrite(&old).unwrap(), old);
    let old_exec = format!(r#"{{"krummi":"execution/1.1","statement":{old},"args":["a"]}}"#);
    assert_eq!(krummi_query::rewrite(&old_exec).unwrap(), old_exec);
    // Without an index_scan, the lowest version with its constructs: a plan/1.1 of a table_scan is a plan/1.
    let scan = plan(
        &store,
        &["id"],
        &[],
        "",
        r#"{"op":"table_scan","table":"o","ranges":[{}],"dir":"forward","cols":["id"]}"#,
    );
    let lowest = scan.replace("plan/1.1", "plan/1");
    assert_eq!(krummi_query::rewrite(&scan).unwrap(), lowest);
    assert_eq!(
        krummi_query::rewrite(execution(&scan, "[]")).unwrap(),
        format!(r#"{{"krummi":"execution/1.1","statement":{lowest},"args":[]}}"#)
    );
}

/// A `query/1.1` of `o` projecting `id`, filtered by `predicate`, with the declarations `params`.
fn query(params: &str, predicate: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"o","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// A quantifier `op` over `doc` at `lines` with `condition`.
fn quantifier(op: &str, condition: &str) -> String {
    format!(r#"{{"op":"{op}","col":"doc","path":["lines"],"where":{condition}}}"#)
}

/// `p` of an element read as a string of `collation` compared by `op` with the parameter `param`.
fn p(op: &str, collation: &str, param: usize) -> String {
    format!(
        r#"{{"op":"{op}","elem":["p"],"read":{{"type":"string","collation":"{collation}"}},"value":{{"param":{param}}}}}"#
    )
}

/// `c` of an element read as an `i64` compared by `op` with the parameter `param`.
fn c(op: &str, param: usize) -> String {
    format!(r#"{{"op":"{op}","elem":["c"],"read":{{"type":"i64"}},"value":{{"param":{param}}}}}"#)
}

fn and(args: &[&str]) -> String {
    format!(r#"{{"op":"and","args":[{}]}}"#, args.join(","))
}

/// The query `doc` prepared over `store`, with `args`.
fn prepared(store: &Store, doc: &str, args: &str) -> (Statement, krummi_query::Args) {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
    let mut values = statement.args();
    krummi_query::set_args(&mut values, args).unwrap();
    (statement, values)
}

/// The descriptions of the paths the planner considers for `doc` with `args`.
fn considered(store: &Store, doc: &str, args: &str) -> Vec<String> {
    let (statement, args) = prepared(store, doc, args);
    let read = store.read().unwrap();
    let considered = statement.considered(&read, &args).unwrap();
    considered.into_iter().map(|c| c.description).collect()
}

/// The position of the path described as `description` among those the planner considers for `doc` with `args`.
fn alternative(store: &Store, doc: &str, args: &str, description: &str) -> usize {
    let paths = considered(store, doc, args);
    (paths.iter())
        .position(|d| d == description)
        .unwrap_or_else(|| panic!("{description}: {doc}: {paths:?}"))
}

/// The ids, sorted, and the rows examined of `doc` with `args` through the path the planner considered at `at`.
fn through(store: &Store, doc: &str, args: &str, at: usize) -> (Vec<i64>, u64) {
    let (statement, args) = prepared(store, doc, args);
    let read = store.read().unwrap();
    let mut cursor = statement
        .execute_alternative(&read, &args, &ExecuteOptions::default(), at)
        .unwrap();
    let mut out: Vec<i64> = rows(&mut cursor).iter().map(|r| as_i64(&r[0])).collect();
    out.sort_unstable();
    (out, cursor.rows_examined())
}

#[test]
fn ac_tj10_the_planner_reads_a_multi_entry_index_for_an_any_and_gives_each_row_once() {
    let store = store();
    let cases = [
        // `eq` on the first property; with the second bounded; `prefix` and `like` with a literal part; `in`.
        (
            query(STRING, &quantifier("any", &p("eq", "ci", 0))),
            r#"["A"]"#,
            vec![0, 1, 3, 7],
            "by_line",
        ),
        (
            query(
                &format!("{STRING},{I64}"),
                &quantifier("any", &and(&[&p("eq", "ci", 0), &c("gt", 1)])),
            ),
            r#"["a","2"]"#,
            vec![1, 7],
            "by_line",
        ),
        (
            query(STRING, &quantifier("any", &p("prefix", "ci", 0))),
            r#"["B"]"#,
            vec![0, 3],
            "by_line",
        ),
        (
            query(STRING, &quantifier("any", &p("like", "ci", 0))),
            r#"["c%"]"#,
            vec![6],
            "by_line",
        ),
        (
            query(
                r#"{"type":"list","element":{"type":"string"}}"#,
                &quantifier(
                    "any",
                    r#"{"op":"in","elem":["p"],"read":{"type":"string","collation":"ci"},"values":{"param":0}}"#,
                ),
            ),
            r#"[["b","C"]]"#,
            vec![0, 3, 6],
            "by_line",
        ),
        // The ordinary column by a condition of the row outside the quantifier, the property by the `any`.
        (
            query(
                &format!("{STRING},{STRING}"),
                &and(&[
                    r#"{"op":"eq","col":"region","value":{"param":0}}"#,
                    &quantifier("any", &p("eq", "binary", 1)),
                ]),
            ),
            r#"["S","A"]"#,
            vec![1, 3],
            "by_region",
        ),
    ];
    for (doc, args, want, index) in &cases {
        let scan = alternative(&store, doc, args, "full scan");
        let (rows, _) = through(&store, doc, args, scan);
        assert_eq!(&rows, want, "{doc}");
        let union = alternative(&store, doc, args, &format!("union of index {index}"));
        let (got, examined) = through(&store, doc, args, union);
        assert_eq!(&got, want, "{doc}");
        // Each entry read is examined with its row (CU16), at least one for each row it gives.
        assert!(examined >= 2 * want.len() as u64, "{doc}: {examined}");
    }
    // The entries of `a`: rows 0, 1 and 3 once and row 7 twice, each examined with its row.
    let (doc, args, ..) = &cases[0];
    let union = alternative(&store, doc, args, "union of index by_line");
    let (_, examined) = through(&store, doc, args, union);
    assert_eq!(examined, 10);
}

#[test]
fn ac_tj17_all_not_any_and_an_any_that_does_not_bound_the_first_property_do_not_read_it() {
    let store = store();
    let not_any = format!(
        r#"{{"op":"not","arg":{}}}"#,
        quantifier("any", &p("eq", "ci", 0))
    );
    for (doc, args) in [
        (
            query(STRING, &quantifier("all", &p("eq", "ci", 0))),
            r#"["a"]"#,
        ),
        (query(STRING, &not_any), r#"["a"]"#),
        // Only the second property; another collation than the index's; another read.
        (query(I64, &quantifier("any", &c("eq", 0))), r#"["2"]"#),
        (
            query(STRING, &quantifier("any", &p("eq", "binary", 0))),
            r#"["a"]"#,
        ),
        (
            query(
                I64,
                &quantifier(
                    "any",
                    r#"{"op":"eq","elem":["p"],"read":{"type":"i64"},"value":{"param":0}}"#,
                ),
            ),
            r#"["1"]"#,
        ),
        // `by_region` without a condition on `region`.
        (
            query(STRING, &quantifier("any", &p("eq", "binary", 0))),
            r#"["A"]"#,
        ),
        // Another array.
        (
            query(
                STRING,
                r#"{"op":"any","col":"doc","path":["other"],"where":{"op":"eq","elem":["p"],"read":{"type":"string","collation":"ci"},"value":{"param":0}}}"#,
            ),
            r#"["a"]"#,
        ),
    ] {
        let paths = considered(&store, &doc, args);
        assert!(paths.iter().all(|d| !d.contains("by_")), "{doc}: {paths:?}");
    }
}

#[test]
fn ac_tj10_the_plan_of_an_any_through_a_multi_entry_index_is_a_plan_1_1() {
    // On an empty table every path reads nothing, and the explanation without values takes the first bounded one.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let o = write
        .open_table_with("o", TableMode::CreateNew(&schema))
        .unwrap();
    let index = IndexDefinition::new("by_line", Vec::new()).with_elements(IndexElements::new(
        "doc",
        vec![name("lines")],
        vec![ElementKey::new(
            vec![name("p")],
            JsonRead::String(Collation::Ci),
        )],
    ));
    write
        .create_index(&o, &index, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let doc = query(STRING, &quantifier("any", &p("eq", "ci", 0)));
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&explained).unwrap();
    let plan = &parsed["plan"];
    assert_eq!(plan["krummi"], "plan/1.1", "{explained}");
    let lookup = &plan["root"]["input"]["input"];
    assert_eq!(lookup["op"], "key_lookup", "{explained}");
    assert_eq!(lookup["input"]["op"], "key_union", "{explained}");
    let scan = &lookup["input"]["inputs"][0];
    assert_eq!(scan["op"], "index_scan", "{explained}");
    assert_eq!(scan["index"], "by_line", "{explained}");
    assert_eq!(
        scan["ranges"],
        serde_json::json!([{"eq":[{"param":0}]}]),
        "{explained}"
    );
    // The filter keeps the whole condition, and the plan prepares and runs.
    assert_eq!(plan["root"]["input"]["op"], "filter", "{explained}");
    let plan_doc = serde_json::to_string(plan).unwrap();
    let prepared = krummi_query::prepare(&read, &plan_doc).unwrap();
    let mut args = prepared.args();
    krummi_query::set_args(&mut args, r#"["a"]"#).unwrap();
    let mut cursor = prepared
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert!(rows(&mut cursor).is_empty());
}

#[test]
fn ac_tj11_an_index_scan_of_a_multi_entry_index_in_a_write_reads_its_own_changes() {
    let store = store();
    let doc = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    let doc = execution(&doc, r#"["a"]"#);
    let mut write = store.write().unwrap();
    let o = write.open_table("o").unwrap();
    let row = [
        ("id", Value::I64(8)),
        ("region", Value::String("N".into())),
        (
            "doc",
            Value::Json(Json::new(r#"{"lines":[{"p":"a","c":0},{"p":"z","c":1}]}"#)),
        ),
        ("n", Value::I64(80)),
    ];
    write.insert_row(&o, &row).unwrap();
    assert!(write.delete_row(&o, &[Value::I64(1)]).unwrap());
    // The entries of `a` in the write: the new row's first, by `c`, and none of the deleted row 1.
    let mut cursor = krummi_query::execute(&write, &doc, &ExecuteOptions::default()).unwrap();
    let got: Vec<i64> = rows(&mut cursor).iter().map(|r| as_i64(&r[0])).collect();
    assert_eq!(got, [8, 3, 0, 7, 7]);
    drop(cursor);
    drop(write);
    // Without the write, the committed entries.
    assert_eq!(ids(&store, &doc), [3, 0, 7, 7, 1]);
}

/// The rows of `w` in [`spilling_store`].
const TAGGED: i64 = 2_000;

/// The padding of the row `id`: 200 bytes.
fn pad(id: i64) -> String {
    format!("{id:0>200}")
}

/// The distinct tags of the row `id`.
fn tags(id: i64) -> Vec<i64> {
    let mut tags = vec![id % 7, id % 5, id % 3];
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// A store on disk in `folder` with `w (id i64 key, doc json, pad string)` holding [`TAGGED`] rows, each with the
/// [`tags`] of its id as the elements `{"t":tag}` of `doc` at `tags` and its [`pad`], and the multi-entry index
/// `by_tag` keyed by `t` read as an `i64` and including `pad`, so that sorting its entries passes 256 KiB.
fn spilling_store(folder: &std::path::Path) -> Store {
    let store = Store::open(folder, &StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let w = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    let index = IndexDefinition::new("by_tag", Vec::new())
        .with_elements(IndexElements::new(
            "doc",
            vec![name("tags")],
            vec![ElementKey::new(vec![name("t")], JsonRead::I64)],
        ))
        .with_included(&["pad"]);
    write
        .create_index(&w, &index, IndexMode::CreateNew)
        .unwrap();
    for id in 0..TAGGED {
        let elements: Vec<String> = tags(id).iter().map(|t| format!(r#"{{"t":{t}}}"#)).collect();
        let doc = format!(r#"{{"tags":[{}]}}"#, elements.join(","));
        let row = [
            ("id", Value::I64(id)),
            ("doc", Value::Json(Json::new(&doc))),
            ("pad", Value::String(pad(id).into())),
        ];
        write.insert_row(&w, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The ids and the paddings of `rows`, each checked to be its id's.
fn padded_ids(rows: &[Vec<Value<'static>>]) -> Vec<i64> {
    rows.iter()
        .map(|r| {
            let id = as_i64(&r[0]);
            assert_eq!(r[1], Value::String(pad(id).into()), "{id}");
            id
        })
        .collect()
}

#[test]
fn ac_tj11_a_sort_and_a_filter_over_a_multi_entry_index_scan_give_its_rows_also_when_it_spills() {
    let tmp = tempfile::tempdir().unwrap();
    let store = spilling_store(tmp.path());
    let small = ExecuteOptions {
        limits: krummi::query::ExecutionLimits {
            memory_bytes: Some(256 << 10),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    let refs = plan_refs_of(&store, "w", &["doc", "id", "pad"], &["by_tag"]);
    let scan = |cols: &str| {
        ix(
            "by_tag",
            r#"[{"lower":[{"value":{"param":0},"inclusive":true}]}]"#,
            "forward",
            cols,
        )
    };
    let sorted = |input: String| {
        format!(
            r#"{{"krummi":"plan/1.1","refs":{refs},"params":[{I64},{I64}],"root":{{"op":"sort","keys":[{{"col":"id","desc":true}}],"input":{{"op":"filter","predicate":{{"op":"gt","col":"id","value":{{"param":1}}}},"input":{input}}}}}}}"#
        )
    };
    let args = r#"["2","100"]"#;
    // A row for each of its entries with a tag from 2 on, by `id` descending.
    let per_entry = execution(&sorted(scan(r#"["id","pad"]"#)), args);
    let mut want: Vec<i64> = (101..TAGGED)
        .flat_map(|id| tags(id).into_iter().filter(|t| *t >= 2).map(move |_| id))
        .collect();
    want.sort_unstable_by(|a, b| b.cmp(a));
    // Each row once, through the union and the lookup: the rows of the query of an `any`.
    let once = execution(
        &sorted(format!(
            r#"{{"op":"key_lookup","table":"w","cols":["id","pad"],"input":{{"op":"key_union","inputs":[{}]}}}}"#,
            scan(r#"["id"]"#)
        )),
        args,
    );
    let query = format!(
        r#"{{"krummi":"query/1.1","table":"w","params":[{I64},{I64}],"root":{{"op":"project","columns":["id","pad"],"input":{{"op":"sort","keys":[{{"col":"id","desc":true}}],"input":{{"op":"filter","predicate":{{"op":"and","args":[{{"op":"gt","col":"id","value":{{"param":1}}}},{{"op":"any","col":"doc","path":["tags"],"where":{{"op":"ge","elem":["t"],"read":{{"type":"i64"}},"value":{{"param":0}}}}}}]}},"input":{{"op":"scan"}}}}}}}}}}"#
    );
    let query = execution(&query, args);
    let read = store.read().unwrap();
    let mut by_query = krummi_query::execute(&read, &query, &ExecuteOptions::default()).unwrap();
    let by_query = padded_ids(&rows(&mut by_query));
    let mut distinct = want.clone();
    distinct.dedup();
    assert_eq!(by_query, distinct);
    for (doc, want) in [(&per_entry, &want), (&once, &distinct)] {
        let mut cursor = krummi_query::execute(&read, doc, &ExecuteOptions::default()).unwrap();
        assert_eq!(&padded_ids(&rows(&mut cursor)), want, "{doc}");
        // Past its memory budget the sort spills, and gives the same rows: this execution adds its own files to the
        // sort folder, whatever an earlier one left there.
        let files = || std::fs::read_dir(tmp.path().join("krummi.sort")).map_or(0, |d| d.count());
        let before = files();
        let mut cursor = krummi_query::execute(&read, doc, &small).unwrap();
        let first = (cursor.next().unwrap())
            .map(|r| r.values().into_iter().map(Value::into_owned).collect());
        assert!(files() > before, "{doc}");
        let mut got = vec![first.expect("a row")];
        got.extend(rows(&mut cursor));
        assert_eq!(&padded_ids(&got), want, "{doc}");
    }
}

#[test]
fn ac_tj19_rewrite_keeps_the_version_of_an_explanation_whose_plan_reads_a_multi_entry_index() {
    let store = store();
    let read = store.read().unwrap();
    let doc = by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward");
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    assert!(
        explained.starts_with(r#"{"krummi":"explain/1.1","plan":{"krummi":"plan/1.1""#),
        "{explained}"
    );
    // `rewrite` has no catalog: the plan keeps its declared version, and so the explanation.
    assert_eq!(krummi_query::rewrite(&explained).unwrap(), explained);
}

/// AC-CS4 with a multi-entry index that a plan uses (CS5, the table of invalidation): a query plans again when the index
/// is dropped and when it is created again, and its next explanation shows it; a plan that reads it fails with
/// different schema once it is dropped, and also once it is created again; a plan that does not read it runs while an
/// index is created. The table is emptied first, so that every path reads nothing and the explanation without values
/// takes the multi-entry index, as `ac_tj10_the_plan_of_an_any_through_a_multi_entry_index_is_a_plan_1_1` shows.
#[test]
fn ac_cs4_a_multi_entry_index_dropped_and_created_again_plans_the_query_again_and_fails_its_plan() {
    let store = store();
    let mut write = store.write().unwrap();
    let o = write.open_table("o").unwrap();
    for id in 0..DOCS.len() as i64 {
        write.delete_row(&o, &[Value::I64(id)]).unwrap();
    }
    write.commit().unwrap();
    let doc = query(STRING, &quantifier("any", &p("eq", "ci", 0)));
    let args = r#"["C"]"#;
    let (statement, values) = prepared(&store, &doc, args);
    let reads_by_line = |store: &Store| {
        let read = store.read().unwrap();
        let considered = statement.considered(&read, &values).unwrap();
        let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
        (
            considered.iter().any(|c| c.description.contains("by_line")),
            explained.contains(r#""index":"by_line""#),
        )
    };
    let rows_of = |store: &Store| {
        let read = store.read().unwrap();
        let mut cursor = statement
            .execute(&read, &values, &ExecuteOptions::default())
            .unwrap();
        let mut ids: Vec<i64> = rows(&mut cursor).iter().map(|r| as_i64(&r[0])).collect();
        ids.sort_unstable();
        ids
    };
    // The planner reads `by_line` for this `any` (AC-TJ10): its explanation shows it.
    assert_eq!(reads_by_line(&store), (true, true));
    let by_index = execution(
        &by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward"),
        args,
    );
    let by_region = execution(
        &plan(
            &store,
            &["doc", "id", "region"],
            &["by_region"],
            "",
            &ix("by_region", "[{}]", "forward", r#"["id"]"#),
        ),
        "[]",
    );
    let fails = |store: &Store, doc: &str| {
        let read = store.read().unwrap();
        let error = krummi_query::execute(&read, doc, &ExecuteOptions::default())
            .err()
            .unwrap_or_else(|| panic!("{doc} ran"));
        assert_eq!(error.kind(), ErrorKind::DifferentSchema, "{error}");
    };
    let change = |drop: bool| {
        let mut write = store.write().unwrap();
        let o = write.open_table("o").unwrap();
        if drop {
            write.drop_index(&o, "by_line").unwrap();
        } else {
            write
                .create_index(&o, &by_line_index(), IndexMode::CreateNew)
                .unwrap();
        }
        write.commit().unwrap();
    };
    let before = rows_of(&store);
    assert!(before.is_empty());
    change(true);
    assert_eq!(reads_by_line(&store), (false, false));
    assert_eq!(rows_of(&store), before);
    fails(&store, &by_index);
    // A plan that does not read the index runs while one is created; the query plans again with it.
    assert!(ids(&store, &by_region).is_empty());
    change(false);
    assert!(ids(&store, &by_region).is_empty());
    assert_eq!(reads_by_line(&store), (true, true));
    assert_eq!(rows_of(&store), before);
    fails(&store, &by_index);
}

/// AC-CS14's comparison with a multi-entry index (PE16, TJ14): the plan that reads it for an `any` and keeps its
/// `filter` is admissible; without its `filter` it gives every row with an entry in the interval, once per entry, and
/// is not admissible; and with the test hook that alters the reference, the engine is at fault.
#[test]
fn ac_cs14_a_plan_through_a_multi_entry_index_compares_admissible_only_with_its_filter() {
    let store = store();
    let any = quantifier("any", &p("eq", "ci", 0));
    let doc = query(STRING, &any);
    // The plan the planner writes for it (`ac_tj10_the_plan_of_an_any_through_a_multi_entry_index_is_a_plan_1_1`).
    let through_index = plan(
        &store,
        &["doc", "id", "n"],
        &["by_line"],
        STRING,
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{any},"input":{{"op":"key_lookup","table":"o","cols":["doc","id"],"input":{{"op":"key_union","inputs":[{}]}}}}}}}}"#,
            ix(
                "by_line",
                r#"[{"eq":[{"param":0}]}]"#,
                "forward",
                r#"["id"]"#
            )
        ),
    );
    let reference = execution(&doc, r#"["A"]"#);
    let candidate = execution(&through_index, r#"["A"]"#);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let verdict = |candidate: &str| {
        let compared = krummi_query::compare(&read, candidate, &reference, &options).unwrap();
        support::member(&compared, "verdict").unwrap().to_owned()
    };
    assert_eq!(verdict(&candidate), r#""admissible""#);
    // Without its filter, the plan gives a row for each entry of `a`, in the order of `c`: row 7 twice.
    let unfiltered = execution(
        &by_line(&store, STRING, r#"[{"eq":[{"param":0}]}]"#, "forward"),
        r#"["A"]"#,
    );
    assert_eq!(ids(&store, &unfiltered), [3, 0, 7, 7, 1]);
    assert_eq!(verdict(&unfiltered), r#""not_admissible""#);
    let altered = krummi_query::with_altered_reference(|| {
        krummi_query::compare(&read, &candidate, &reference, &options)
    })
    .unwrap();
    assert_eq!(
        support::member(&altered, "verdict"),
        Some(r#""engine_defect""#),
        "{altered}"
    );
}
