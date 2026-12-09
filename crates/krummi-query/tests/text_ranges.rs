//! The prefix intervals of plans and the estimates of the text and JSON conditions (TJ14, TJ15, TJ18 and TJ19 of the text
//! and JSON conditions PRD): AC-TJ1 with plans (a scan, an index's `prefix` interval and a prefix past 2,048 bytes),
//! AC-TJ11 but the multi-entry index, AC-TJ12, and AC-CS6 with `max_lookup_points` in a plan with prefix intervals.

mod support;

use std::borrow::Cow;
use std::ops::Bound;

use krummi::query::{Explain, QueryTx};
use krummi::table::Condition;
use krummi::table::collation::fold;
use krummi::table::json::{Json, JsonRead};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ElementKey, ErrorKind, IndexDefinition,
    IndexElements, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode, TableUsage,
    TreeUsage,
};
use krummi_query::{DocumentKind, ExecuteOptions, json_schema};
use support::documents::plan_refs_of;
use support::{member, rows, s, schema::valid};

/// The texts of the first rows of `t`, by `id`; `None` is a null. The same text is in its `b` and `ci` columns.
const TEXTS: [Option<&str>; 14] = [
    Some("Jose"),
    Some("Josefa"),
    Some("JOSE"),
    Some("josefa"),
    Some("José"),
    Some("Straße"),
    Some("STRASSE"),
    Some("x%y"),
    Some("a_b"),
    Some(""),
    None,
    // `José` decomposed: `e` and a combining acute accent.
    Some("Jose\u{301}"),
    Some("back\\slash"),
    Some("Joseph"),
];

/// The rows of `t` after [`TEXTS`], whose texts are `zz0000` and up: what makes an index's interval worth reading.
const FILLER: i64 = 300;

/// The names of the primary key of `k`, a `string` `ci` column, by `v`.
const NAMES: [&str; 10] = [
    "Jose",
    "Josefa",
    "José",
    "Straße",
    "x%y",
    "a_b",
    "",
    "back\\slash",
    "Joseph",
    "STRASSEN",
];

/// The text of the row `id` of `t`.
fn text(id: i64) -> Option<String> {
    match TEXTS.get(id as usize) {
        Some(text) => text.map(str::to_owned),
        None => Some(format!("zz{:04}", id - TEXTS.len() as i64)),
    }
}

fn ids_of_t() -> std::ops::Range<i64> {
    0..TEXTS.len() as i64 + FILLER
}

/// The `bytes` of the row `id` of `t`.
fn raw(id: i64) -> Option<Vec<u8>> {
    match id % 5 {
        0 => Some(vec![1, 2, 3]),
        1 => Some(vec![1, 2]),
        2 => Some(Vec::new()),
        3 => Some(vec![0xff, 1]),
        _ => None,
    }
}

/// A store with `t (id i64 key, n i64, b string, ci string ci, raw bytes, doc json)` and its indexes `ix_b (b)`,
/// `ix_ci (ci desc)`, `ix_raw (raw desc nulls last)` and `ix_nb (n, b)`, holding [`TEXTS`] and the [`FILLER`] rows, `n`
/// being `id % 3`; and `k (name string ci key, v i64)` holding [`NAMES`]. Without statistics.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("n", ColumnType::I64),
            Column::new("b", ColumnType::String),
            Column::new("ci", ColumnType::String).with_collation(Collation::Ci),
            Column::new("raw", ColumnType::Bytes),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for (name, key) in [
        ("ix_b", vec![IndexKey::new("b")]),
        ("ix_ci", vec![IndexKey::new("ci").descending()]),
        (
            "ix_raw",
            vec![IndexKey::new("raw").descending().nulls_last()],
        ),
        ("ix_nb", vec![IndexKey::new("n"), IndexKey::new("b")]),
    ] {
        let ix = IndexDefinition::new(name, key);
        write.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    }
    for id in ids_of_t() {
        let text = text(id).map_or(Value::Null, |t| s(&t));
        let raw = raw(id).map_or(Value::Null, |r| Value::Bytes(Cow::Owned(r)));
        let doc = format!(r#"{{"a":{id},"lines":[{{"c":{id}}}]}}"#);
        let doc = Value::Json(Json::new(&doc));
        write
            .insert_row(
                &t,
                &[
                    ("id", Value::I64(id)),
                    ("n", Value::I64(id % 3)),
                    ("b", text.clone()),
                    ("ci", text),
                    ("raw", raw),
                    ("doc", doc),
                ],
            )
            .unwrap();
    }
    let schema = Schema::new(
        vec![
            Column::new("name", ColumnType::String)
                .not_null()
                .with_collation(Collation::Ci),
            Column::new("v", ColumnType::I64),
        ],
        &["name"],
    );
    let k = write
        .open_table_with("k", TableMode::CreateNew(&schema))
        .unwrap();
    for (v, name) in NAMES.iter().enumerate() {
        write
            .insert_row(&k, &[("name", s(name)), ("v", Value::I64(v as i64))])
            .unwrap();
    }
    write.commit().unwrap();
    store
}

fn model_prefix(collation: Collation, value: &str, prefix: &str) -> bool {
    fold(collation, value)
        .as_bytes()
        .starts_with(fold(collation, prefix).as_bytes())
}

/// The ids of the rows of `t` whose text starts with `prefix` under `collation`, ascending.
fn model_ids(collation: Collation, prefix: &str) -> Vec<i64> {
    ids_of_t()
        .filter(|&id| text(id).is_some_and(|t| model_prefix(collation, &t, prefix)))
        .collect()
}

/// A `plan/1.1` over `table` of `store` that pins `columns` and `indexes`, with `params` and `root`.
fn plan(
    store: &Store,
    table: &str,
    columns: &[&str],
    indexes: &[&str],
    params: &str,
    root: &str,
) -> String {
    format!(
        r#"{{"krummi":"plan/1.1","refs":{},"params":[{params}],"root":{root}}}"#,
        plan_refs_of(store, table, columns, indexes)
    )
}

/// An `index_scan` of `index` over `t` with `ranges`, in `dir`, giving `id`.
fn ix(index: &str, ranges: &str, dir: &str) -> String {
    format!(
        r#"{{"op":"index_scan","index":"{index}","ranges":{ranges},"dir":"{dir}","cols":["id"]}}"#
    )
}

/// The plan of an `index_scan` of the index `index`, over its column `col`, with `ranges` in `dir`.
fn ix_plan(store: &Store, index: &str, col: &str, params: &str, ranges: &str, dir: &str) -> String {
    plan(
        store,
        "t",
        &["id", col],
        &[index],
        params,
        &ix(index, ranges, dir),
    )
}

/// An `execution/1.2` of `statement` with `args`.
fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
}

/// The values of the first column of the rows of the execution document `doc`, in their order.
fn firsts(store: &Store, doc: &str) -> Vec<Value<'static>> {
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    rows(&mut cursor)
        .into_iter()
        .map(|mut r| r.swap_remove(0))
        .collect()
}

/// The ids of the rows of the execution document `doc`, in their order.
fn ids(store: &Store, doc: &str) -> Vec<i64> {
    (firsts(store, doc).into_iter())
        .map(|v| match v {
            Value::I64(id) => id,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn sorted(mut ids: Vec<i64>) -> Vec<i64> {
    ids.sort_unstable();
    ids
}

fn arg(text: &str) -> String {
    format!("[{}]", krummi_query::value_text(&s(text)))
}

const STRING: &str = r#"{"type":"string"}"#;
const PREFIX: &str = r#"[{"prefix":{"param":0}}]"#;
const LIKE_PREFIX: &str = r#"[{"like_prefix":{"param":0}}]"#;

#[test]
fn ac_tj1_an_index_prefix_interval_gives_the_rows_whose_folded_text_starts_with_it() {
    let store = store();
    for (index, col, collation) in [
        ("ix_b", "b", Collation::Binary),
        ("ix_ci", "ci", Collation::Ci),
    ] {
        for prefix in [
            "Jose", "jos", "JOSÉ", "José", "Stra", "strass", "x%", "a_", "back\\", "", "e\u{301}",
            "Josefa", "zz00", "zz0299", "zz03",
        ] {
            let forward = ix_plan(&store, index, col, STRING, PREFIX, "forward");
            let got = ids(&store, &execution(&forward, &arg(prefix)));
            assert_eq!(
                sorted(got.clone()),
                model_ids(collation, prefix),
                "{prefix} on {index}"
            );
            // Backward, the same rows in the reverse order of the index.
            let backward = ix_plan(&store, index, col, STRING, PREFIX, "backward");
            let mut back = ids(&store, &execution(&backward, &arg(prefix)));
            back.reverse();
            assert_eq!(back, got, "{prefix} on {index} backward");
        }
        // A null parameter matches no entry, and a prefix longer than any key matches none either, without an error.
        let doc = ix_plan(&store, index, col, STRING, PREFIX, "forward");
        assert_eq!(ids(&store, &execution(&doc, "[null]")), Vec::<i64>::new());
        for long in ["q".repeat(2_100), "Q".repeat(2_501), "é".repeat(1_100)] {
            assert_eq!(
                ids(&store, &execution(&doc, &arg(&long))),
                Vec::<i64>::new()
            );
        }
    }
}

#[test]
fn ac_tj1_a_prefix_interval_gives_the_rows_of_a_filter_over_a_scan() {
    let store = store();
    for prefix in ["Jose", "jos", "Stra", "zz01", ""] {
        let filter = plan(
            &store,
            "t",
            &["b", "id"],
            &[],
            STRING,
            r#"{"op":"filter","predicate":{"op":"prefix","col":"b","value":{"param":0}},"input":{"op":"table_scan","table":"t","ranges":[{}],"dir":"forward","cols":["id","b"]}}"#,
        );
        let scanned = ids(&store, &execution(&filter, &arg(prefix)));
        let ranged = ix_plan(&store, "ix_b", "b", STRING, PREFIX, "forward");
        assert_eq!(
            sorted(ids(&store, &execution(&ranged, &arg(prefix)))),
            scanned,
            "{prefix}"
        );
    }
}

#[test]
fn ac_tj11_a_prefix_interval_on_bytes_and_on_the_primary_key() {
    let store = store();
    // `bytes`, descending with the nulls last: the empty prefix gives every value and no null.
    let bytes = r#"{"type":"bytes"}"#;
    for prefix in [
        &[][..],
        &[1],
        &[1, 2],
        &[1, 2, 3],
        &[0xff],
        &[2],
        &[0xff, 1, 0],
    ] {
        let doc = ix_plan(&store, "ix_raw", "raw", bytes, PREFIX, "forward");
        let args = format!(
            "[{}]",
            krummi_query::value_text(&Value::Bytes(Cow::Borrowed(prefix)))
        );
        let want: Vec<i64> = ids_of_t()
            .filter(|&id| raw(id).is_some_and(|r| r.starts_with(prefix)))
            .collect();
        assert_eq!(
            sorted(ids(&store, &execution(&doc, &args))),
            want,
            "{prefix:?}"
        );
    }
    // The primary key of `k`, a `ci` text: its keys hold the folded forms.
    let doc = plan(
        &store,
        "k",
        &["name"],
        &[],
        STRING,
        r#"{"op":"table_scan","table":"k","ranges":[{"prefix":{"param":0}}],"dir":"forward","cols":["name"]}"#,
    );
    for prefix in ["jose", "JOSÉ", "strass", "", "x%", "back\\", "zz"] {
        let mut got: Vec<String> = (firsts(&store, &execution(&doc, &arg(prefix))).into_iter())
            .map(|v| match v {
                Value::String(t) => t.into_owned(),
                other => panic!("{other:?}"),
            })
            .collect();
        got.sort();
        let mut want: Vec<String> = (NAMES.iter())
            .filter(|n| model_prefix(Collation::Ci, n, prefix))
            .map(|n| n.to_string())
            .collect();
        want.sort();
        assert_eq!(got, want, "{prefix}");
    }
}

#[test]
fn ac_tj11_a_like_prefix_interval_bounds_by_the_literal_part_of_its_pattern() {
    let store = store();
    for (pattern, literal) in [
        ("Jose%", "Jose"),
        ("Jos_", "Jos"),
        ("Jose", "Jose"),
        ("%ose", ""),
        ("_ose", ""),
        ("x\\%%", "x%"),
        ("a\\_b", "a_b"),
        ("back\\\\%", "back\\"),
        ("zz02%9", "zz02"),
    ] {
        for (index, col, collation) in [
            ("ix_b", "b", Collation::Binary),
            ("ix_ci", "ci", Collation::Ci),
        ] {
            let doc = ix_plan(&store, index, col, STRING, LIKE_PREFIX, "forward");
            assert_eq!(
                sorted(ids(&store, &execution(&doc, &arg(pattern)))),
                model_ids(collation, literal),
                "{pattern} on {index}"
            );
        }
    }
    // After an `eq` on the index's first column; a null pattern matches nothing.
    let doc = plan(
        &store,
        "t",
        &["b", "id", "n"],
        &["ix_nb"],
        r#"{"type":"string"},{"type":"i64"}"#,
        &ix(
            "ix_nb",
            r#"[{"eq":[{"param":1}],"like_prefix":{"param":0}}]"#,
            "forward",
        ),
    );
    let want: Vec<i64> = (model_ids(Collation::Binary, "Jose").into_iter())
        .filter(|id| id % 3 == 1)
        .collect();
    assert_eq!(
        sorted(ids(&store, &execution(&doc, r#"["Jose%","1"]"#))),
        want
    );
    assert_eq!(
        ids(&store, &execution(&doc, r#"[null,"1"]"#)),
        Vec::<i64>::new()
    );
    // With the `like` rechecked over it, the rows of the `like`.
    let doc = plan(
        &store,
        "t",
        &["b", "id"],
        &["ix_b"],
        STRING,
        r#"{"op":"filter","predicate":{"op":"like","col":"b","value":{"param":0}},"input":{"op":"key_lookup","table":"t","cols":["id","b"],"input":{"op":"index_scan","index":"ix_b","ranges":[{"like_prefix":{"param":0}}],"dir":"forward","cols":["id"]}}}"#,
    );
    assert_eq!(sorted(ids(&store, &execution(&doc, r#"["Jos_"]"#))), [0, 4]);
    assert_eq!(sorted(ids(&store, &execution(&doc, r#"["%e"]"#))), [0, 5]);
}

/// The error of preparing `doc` over [`store`].
fn prepare_error(store: &Store, doc: &str) -> krummi::Error {
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc)
        .err()
        .unwrap_or_else(|| panic!("{doc} is valid"))
}

fn assert_invalid(store: &Store, doc: &str, code: C, path: &str, expected: &str, found: &str) {
    let error = prepare_error(store, doc);
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{doc}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{doc}");
    assert_eq!(q.path.as_deref(), Some(path), "{doc}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{doc}");
    assert_eq!(q.found, Some(Detail::text(found)), "{doc}");
}

#[test]
fn ac_tj11_a_prefix_on_another_type_or_with_another_parameter_is_a_type_mismatch() {
    let store = store();
    let bytes = r#"{"type":"bytes"}"#;
    let scan_t = |ranges: &str| {
        format!(
            r#"{{"op":"table_scan","table":"t","ranges":{ranges},"dir":"forward","cols":["id"]}}"#
        )
    };
    for (doc, path, expected, found) in [
        // The primary key of `t` is an `i64`.
        (
            plan(&store, "t", &["id"], &[], STRING, &scan_t(PREFIX)),
            "/root/ranges/0/prefix",
            "a string or bytes column",
            "prefix on a i64 column",
        ),
        (
            plan(&store, "t", &["id"], &[], STRING, &scan_t(LIKE_PREFIX)),
            "/root/ranges/0/like_prefix",
            "a string column",
            "like_prefix on a i64 column",
        ),
        (
            ix_plan(&store, "ix_raw", "raw", bytes, LIKE_PREFIX, "forward"),
            "/root/ranges/0/like_prefix",
            "a string column",
            "like_prefix on a bytes column",
        ),
        (
            ix_plan(&store, "ix_b", "b", bytes, PREFIX, "forward"),
            "/root/ranges/0/prefix",
            "a parameter that matches a string column",
            "prefix with a bytes parameter",
        ),
        (
            ix_plan(&store, "ix_raw", "raw", STRING, PREFIX, "forward"),
            "/root/ranges/0/prefix",
            "a parameter that matches a bytes column",
            "prefix with a string parameter",
        ),
        // The column after the `eq` of `ix_nb` is `b`; with no `eq`, `n`.
        (
            plan(
                &store,
                "t",
                &["b", "id", "n"],
                &["ix_nb"],
                STRING,
                &ix("ix_nb", PREFIX, "forward"),
            ),
            "/root/ranges/0/prefix",
            "a string or bytes column",
            "prefix on a i64 column",
        ),
    ] {
        assert_invalid(&store, &doc, C::TypeMismatch, path, expected, found);
    }
}

#[test]
fn ac_tj11_a_prefix_with_a_bound_another_prefix_or_after_the_whole_key_is_an_invalid_range() {
    let store = store();
    let two = r#"{"type":"string"},{"type":"string"}"#;
    let bound = r#"{"value":{"param":1},"inclusive":true}"#;
    for (ranges, found) in [
        (
            format!(r#"[{{"prefix":{{"param":0}},"lower":[{bound}]}}]"#),
            "lower and prefix",
        ),
        (
            format!(r#"[{{"upper":[{bound}],"like_prefix":{{"param":0}}}}]"#),
            "upper and like_prefix",
        ),
        (
            r#"[{"prefix":{"param":0},"like_prefix":{"param":1}}]"#.to_owned(),
            "prefix and like_prefix",
        ),
    ] {
        let doc = ix_plan(&store, "ix_b", "b", two, &ranges, "forward");
        assert_invalid(
            &store,
            &doc,
            C::InvalidRange,
            "/root/ranges/0",
            "lower and upper, prefix or like_prefix, one of them",
            found,
        );
    }
    // `eq` fixes the whole key of `k`.
    for member in ["prefix", "like_prefix"] {
        let root = format!(
            r#"{{"op":"table_scan","table":"k","ranges":[{{"eq":[{{"param":0}}],"{member}":{{"param":1}}}}],"dir":"forward","cols":["name"]}}"#
        );
        let doc = plan(&store, "k", &["name"], &[], two, &root);
        assert_invalid(
            &store,
            &doc,
            C::InvalidRange,
            "/root/ranges/0",
            "no bounds, since eq fixes the 1 columns of the key",
            member,
        );
    }
}

#[test]
fn ac_tj19_a_plan_1_fails_on_prefix_like_prefix_and_a_key_union_of_one_input() {
    let store = store();
    for (ranges, member) in [(PREFIX, "prefix"), (LIKE_PREFIX, "like_prefix")] {
        let doc =
            ix_plan(&store, "ix_b", "b", STRING, ranges, "forward").replace("plan/1.1", "plan/1");
        assert_invalid(
            &store,
            &doc,
            C::UnknownMember,
            &format!("/root/ranges/0/{member}"),
            "one of eq, lower, upper",
            member,
        );
    }
    let union = union_plan(&store);
    assert_invalid(
        &store,
        &union.replace("plan/1.1", "plan/1"),
        C::InvalidArity,
        "/root/input/inputs",
        "at least two operators",
        "one operator",
    );
    // A `key_union` of `plan/1.1` without inputs still fails.
    assert_invalid(
        &store,
        &plan(
            &store,
            "t",
            &["id"],
            &[],
            "",
            r#"{"op":"key_lookup","table":"t","cols":["id"],"input":{"op":"key_union","inputs":[]}}"#,
        ),
        C::InvalidArity,
        "/root/input/inputs",
        "at least one operator",
        "no operator",
    );
}

/// A `key_lookup` of the `key_union` of one `index_scan` of `ix_raw` whose two intervals overlap, giving each row twice.
fn union_plan(store: &Store) -> String {
    plan(
        store,
        "t",
        &["id", "raw"],
        &["ix_raw"],
        r#"{"type":"bytes"},{"type":"bytes"}"#,
        &format!(
            r#"{{"op":"key_lookup","table":"t","cols":["id"],"input":{{"op":"key_union","inputs":[{}]}}}}"#,
            ix(
                "ix_raw",
                r#"[{"prefix":{"param":0}},{"prefix":{"param":1}}]"#,
                "forward"
            )
        ),
    )
}

#[test]
fn ac_tj11_a_key_union_of_one_input_gives_each_primary_key_once_ascending() {
    let store = store();
    let doc = union_plan(&store);
    let args = format!(
        "[{},{}]",
        krummi_query::value_text(&Value::Bytes(Cow::Borrowed(&[1]))),
        krummi_query::value_text(&Value::Bytes(Cow::Borrowed(&[1, 2])))
    );
    let want: Vec<i64> = ids_of_t()
        .filter(|&id| raw(id).is_some_and(|r| r.starts_with(&[1])))
        .collect();
    assert_eq!(ids(&store, &execution(&doc, &args)), want);
    assert_eq!(krummi_query::rewrite(&doc).unwrap(), doc);
}

/// The rows and confidence of the node at `node` of the explanation `explained`.
fn node_estimate(explained: &str, node: &str) -> (f64, String) {
    let doc: serde_json::Value = serde_json::from_str(explained).unwrap();
    let found = (doc["diagnostics"]["nodes"].as_array().unwrap().iter())
        .find(|n| n["node"] == node)
        .unwrap_or_else(|| panic!("{node}: {explained}"));
    (
        found["est_rows"].as_f64().unwrap(),
        found["confidence"].as_str().unwrap().to_owned(),
    )
}

/// TJ14 and TJ23 (RDD T7 `R3-keyunion-single-input-confidence`): a `key_union` of one input over an ordinary index
/// gives each row once, so it has its input's rows, at most the table's, and its input's confidence: `average` without
/// values, `estimated` with them and `exact` for the whole index.
#[test]
fn ac_tj12_a_key_union_of_one_ordinary_index_scan_has_its_input_s_rows_and_confidence() {
    let store = store();
    store.analyze("t", None).unwrap();
    let union = |params: &str, ranges: &str| {
        plan(
            &store,
            "t",
            &["id", "b"],
            &["ix_b"],
            params,
            &format!(
                r#"{{"op":"key_union","inputs":[{}]}}"#,
                ix("ix_b", ranges, "forward")
            ),
        )
    };
    let read = store.read().unwrap();
    let explain = |doc: &str, values: Option<&str>| {
        let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
        match values {
            None => krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap(),
            Some(values) => {
                let mut args = statement.args();
                krummi_query::set_args(&mut args, values).unwrap();
                krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap()
            }
        }
    };
    let eq = union(STRING, r#"[{"eq":[{"param":0}]}]"#);
    let whole = union("", "[{}]");
    let all = ids_of_t().count() as f64;
    for (doc, values, confidence) in [
        (&eq, None, "average"),
        (&eq, Some(r#"["zz0001"]"#), "estimated"),
        (&whole, None, "exact"),
        (&whole, Some("[]"), "exact"),
    ] {
        let explained = explain(doc, values);
        let input = node_estimate(&explained, "/plan/root/inputs/0");
        assert_eq!(input.1, confidence, "{values:?}: {explained}");
        assert!(input.0 > 0.0 && input.0 <= all, "{values:?}: {explained}");
        assert_eq!(
            node_estimate(&explained, "/plan/root"),
            input,
            "{values:?}: {explained}"
        );
    }
}

#[test]
fn ac_tj19_the_plans_with_prefix_intervals_are_written_as_plan_1_1_with_their_members_in_order() {
    let store = store();
    // The examples of the PRD's output, and the members of an interval in the order Krummi writes them.
    let prefix = ix_plan(&store, "ix_b", "b", STRING, PREFIX, "forward");
    assert_eq!(krummi_query::rewrite(&prefix).unwrap(), prefix);
    let two = r#"{"type":"string"},{"type":"i64"},{"type":"string"}"#;
    let written = plan(
        &store,
        "t",
        &["b", "id", "n"],
        &["ix_nb"],
        two,
        &ix(
            "ix_nb",
            r#"[{"eq":[{"param":1}],"like_prefix":{"param":2}},{"eq":[{"param":1}],"prefix":{"param":0}}]"#,
            "forward",
        ),
    );
    assert_eq!(krummi_query::rewrite(&written).unwrap(), written);
    let reordered = written.replace(
        r#"{"eq":[{"param":1}],"like_prefix":{"param":2}}"#,
        r#"{"like_prefix":{"param":2},"eq":[{"param":1}]}"#,
    );
    assert_eq!(krummi_query::rewrite(&reordered).unwrap(), written);
    // Without the constructs of 17.3, a `plan/1.1` is written as `plan/1`, and its execution as `execution/1.1`; but
    // one with an `index_scan`, which may read a multi-entry index that only the catalog tells, keeps its version.
    let scan = ix_plan(
        &store,
        "ix_b",
        "b",
        STRING,
        r#"[{"eq":[{"param":0}]}]"#,
        "forward",
    );
    assert_eq!(krummi_query::rewrite(&scan).unwrap(), scan);
    let plain = plan(
        &store,
        "t",
        &["b", "id"],
        &[],
        STRING,
        r#"{"op":"filter","predicate":{"op":"eq","col":"b","value":{"param":0}},"input":{"op":"table_scan","table":"t","ranges":[{}],"dir":"forward","cols":["id","b"]}}"#,
    );
    let old = plain.replace("plan/1.1", "plan/1");
    assert_eq!(krummi_query::rewrite(&plain).unwrap(), old);
    let run = execution(&prefix, r#"["Jo"]"#);
    assert_eq!(krummi_query::rewrite(&run).unwrap(), run);
    assert_eq!(
        krummi_query::rewrite(execution(&plain, r#"["Jo"]"#)).unwrap(),
        format!(r#"{{"krummi":"execution/1.1","statement":{old},"args":["Jo"]}}"#)
    );
    // An execution of an earlier version with such a plan fails at the statement's `krummi`.
    let error = krummi_query::rewrite(run.replace("execution/1.2", "execution/1.1")).unwrap_err();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(C::UnsupportedVersion));
    assert_eq!(q.path.as_deref(), Some("/statement/krummi"));
    // The JSON Schemas take them.
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    for doc in [&prefix, &written, &union_plan(&store)] {
        assert!(valid(&schema(DocumentKind::Plan), &value(doc)), "{doc}");
        let run = execution(doc, "[]");
        assert!(
            valid(&schema(DocumentKind::Execution), &value(&run)),
            "{run}"
        );
    }
    let bad = prefix.replace(r#""prefix":{"param":0}"#, r#""prefix":"Jo""#);
    assert!(!valid(&schema(DocumentKind::Plan), &value(&bad)));
}

#[test]
fn ac_tj18_an_invalid_like_prefix_pattern_fails_at_admission_with_the_path_of_its_interval() {
    let store = store();
    let read = store.read().unwrap();
    let doc = ix_plan(&store, "ix_b", "b", STRING, LIKE_PREFIX, "forward");
    let lookup = plan(
        &store,
        "t",
        &["b", "id"],
        &["ix_b"],
        STRING,
        &format!(
            r#"{{"op":"key_lookup","table":"t","cols":["b"],"input":{}}}"#,
            ix(
                "ix_b",
                r#"[{"eq":[{"param":0}]},{"like_prefix":{"param":0}}]"#,
                "forward"
            )
        ),
    );
    for (doc, path) in [
        (&doc, "/statement/root/ranges/0"),
        (&lookup, "/statement/root/input/ranges/1"),
    ] {
        for pattern in ["abc\\", "a\\b"] {
            let error = krummi_query::execute(
                &read,
                execution(doc, &arg(pattern)),
                &ExecuteOptions::default(),
            )
            .err()
            .unwrap();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
            let q = error.query().unwrap();
            assert_eq!(q.code, None);
            assert_eq!(q.path.as_deref(), Some(path));
            assert_eq!(q.found, Some(Detail::text(pattern)));
            assert_eq!(q.expected, Some(Detail::text("\\ followed by %, _ or \\")));
        }
    }
    // Before the budgets: the points of a list.
    let listed = plan(
        &store,
        "t",
        &["b", "id", "n"],
        &["ix_nb"],
        r#"{"type":"string"},{"type":"list","element":{"type":"i64"}}"#,
        &ix(
            "ix_nb",
            r#"[{"eq":[{"param":1}],"like_prefix":{"param":0}}]"#,
            "forward",
        ),
    );
    let limited = |args: &str, max: u64| {
        format!(
            r#"{{"krummi":"execution/1.2","statement":{listed},"args":{args},"limits":{{"max_lookup_points":"{max}"}}}}"#
        )
    };
    let error = krummi_query::execute(
        &read,
        limited(r#"["a\\",["0","1","2"]]"#, 1),
        &ExecuteOptions::default(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/statement/root/ranges/0")
    );
    // AC-CS6: the list's three points reach `max_lookup_points` at 3 and exceed it at 2; the prefix adds none.
    let mut cursor = krummi_query::execute(
        &read,
        limited(r#"["Jose%",["0","1","2"]]"#, 3),
        &ExecuteOptions::default(),
    )
    .unwrap();
    assert_eq!(
        rows(&mut cursor).len(),
        model_ids(Collation::Binary, "Jose").len()
    );
    drop(cursor);
    let error = krummi_query::execute(
        &read,
        limited(r#"["Jose%",["0","1","2"]]"#, 2),
        &ExecuteOptions::default(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("max_lookup_points"))
    );
    // Explaining with values checks the pattern too.
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut args = statement.args();
    krummi_query::set_args(&mut args, r#"["a\\"]"#).unwrap();
    let error = krummi_query::explain(&read, &statement, Explain::WithValues(&args))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/ranges/0")
    );
}

fn usage(store: &Store) -> TableUsage {
    store.usage().unwrap().table("t").unwrap().clone()
}

fn index_usage<'u>(usage: &'u TableUsage, name: &str) -> &'u TreeUsage {
    usage.index(name).unwrap_or_else(|| panic!("{name}"))
}

#[test]
fn ac_tj11_a_prefix_interval_starts_at_a_key_in_both_directions() {
    let store = store();
    for (ranges, dir, args) in [
        (PREFIX, "forward", r#"["Jose"]"#),
        (PREFIX, "backward", r#"["Jose"]"#),
        (PREFIX, "forward", r#"[""]"#),
        (LIKE_PREFIX, "backward", r#"["%"]"#),
        (LIKE_PREFIX, "forward", r#"["Jos_"]"#),
    ] {
        let doc = ix_plan(&store, "ix_b", "b", STRING, ranges, dir);
        let before = usage(&store);
        let n = ids(&store, &execution(&doc, args)).len() as u64;
        let after = usage(&store);
        let (b, a) = (index_usage(&before, "ix_b"), index_usage(&after, "ix_b"));
        assert_eq!(a.seeks - b.seeks, 1, "{ranges} {dir} {args}");
        assert_eq!(a.scans - b.scans, 0, "{ranges} {dir} {args}");
        assert_eq!(a.entries_read - b.entries_read, n, "{ranges} {dir} {args}");
    }
}

#[test]
fn ac_tj11_the_explain_text_writes_the_prefix_members_with_their_parameters() {
    let store = store();
    let read = store.read().unwrap();
    let doc = plan(
        &store,
        "t",
        &["b", "id", "n"],
        &["ix_nb"],
        r#"{"type":"string"},{"type":"i64"},{"type":"string"}"#,
        &ix(
            "ix_nb",
            r#"[{"eq":[{"param":1}],"like_prefix":{"param":2}},{"eq":[{"param":1}],"prefix":{"param":0}}]"#,
            "forward",
        ),
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(explained.starts_with(r#"{"krummi":"explain/1.1","plan":{"krummi":"plan/1.1","#));
    let text = krummi_query::explain_text(&explained).unwrap();
    assert!(
        text.contains(
            "index_scan ix_nb [= $1 and like_prefix $2] [= $1 and prefix $0] forward (id)"
        ),
        "{text}"
    );
}

/// The operators of the plan of `explained`, by the path of their node, with their diagnostics.
fn nodes(explained: &str) -> Vec<(String, String, serde_json::Value)> {
    let doc: serde_json::Value = serde_json::from_str(explained).unwrap();
    let diagnostics = doc["diagnostics"]["nodes"].as_array().unwrap().clone();
    let mut out = Vec::new();
    let mut stack = vec![("/plan/root".to_owned(), doc["plan"]["root"].clone())];
    while let Some((path, op)) = stack.pop() {
        let node = (diagnostics.iter())
            .find(|n| n["node"] == path.as_str())
            .unwrap_or_else(|| panic!("{path}: {explained}"))
            .clone();
        if let Some(input) = op.get("input") {
            stack.push((format!("{path}/input"), input.clone()));
        }
        out.push((path, op["op"].as_str().unwrap().to_owned(), node));
    }
    out
}

/// The confidence of the node of `explained` that applies the condition, and its rows with its input's: the filter, or
/// else the scan that bounds by it.
fn applying(explained: &str) -> (String, f64, Option<f64>) {
    let nodes = nodes(explained);
    let at = (nodes.iter())
        .position(|(_, op, _)| op == "filter")
        .or_else(|| nodes.iter().position(|(_, op, _)| op.ends_with("_scan")))
        .unwrap_or_else(|| panic!("{explained}"));
    let rows = |i: usize| nodes.get(i).map(|n| n.2["est_rows"].as_f64().unwrap());
    let confidence = nodes[at].2["confidence"].as_str().unwrap().to_owned();
    (confidence, rows(at).unwrap(), rows(at + 1))
}

#[test]
fn ac_tj12_the_confidence_of_the_node_that_applies_each_text_or_json_condition() {
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let query = |params: &str, predicate: &str| {
        format!(
            r#"{{"krummi":"query/1.1","table":"t","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
        )
    };
    let text = |op: &str| format!(r#"{{"op":"{op}","col":"b","value":{{"param":0}}}}"#);
    let i64p = r#"{"type":"i64"}"#;
    // Each query, its values and its confidence with them.
    let cases = [
        (query(STRING, &text("prefix")), r#"["zz01"]"#, "estimated"),
        (query(STRING, &text("like")), r#"["zz0100"]"#, "estimated"),
        (query(STRING, &text("like")), r#"["zz01%"]"#, "estimated"),
        (query(STRING, &text("like")), r#"["zz0_00"]"#, "upper_bound"),
        (query(STRING, &text("like")), r#"["%01"]"#, "upper_bound"),
        (
            query(
                i64p,
                r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#,
            ),
            r#"["1"]"#,
            "upper_bound",
        ),
        (
            query("", r#"{"op":"exists","col":"doc","path":["a"]}"#),
            "[]",
            "upper_bound",
        ),
        (
            query(
                i64p,
                r#"{"op":"all","col":"doc","path":["lines"],"where":{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}}"#,
            ),
            r#"["1"]"#,
            "upper_bound",
        ),
        (
            query(
                i64p,
                r#"{"op":"any","col":"doc","path":["lines"],"where":{"op":"eq","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}}"#,
            ),
            r#"["1"]"#,
            "upper_bound",
        ),
    ];
    for (doc, values, confidence) in cases {
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        krummi_query::set_args(&mut args, values).unwrap();
        for with in [true, false] {
            let explain = if with {
                Explain::WithValues(&args)
            } else {
                Explain::WithoutValues
            };
            let explained = krummi_query::explain(&read, &statement, explain).unwrap();
            let want = if with { confidence } else { "upper_bound" };
            let (got, rows, input) = applying(&explained);
            assert_eq!(got, want, "{values} {with}: {explained}");
            if want == "upper_bound" && nodes(&explained).iter().any(|n| n.1 == "filter") {
                assert_eq!(Some(rows), input, "{values} {with}: {explained}");
            }
        }
    }
}

#[test]
fn the_planner_bounds_an_index_by_a_prefix_or_the_literal_part_of_a_like() {
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let query = |op: &str| {
        format!(
            r#"{{"krummi":"query/1.1","table":"t","params":[{STRING}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"{op}","col":"b","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}"#
        )
    };
    for (op, value, member, want) in [
        (
            "prefix",
            "zz010",
            "prefix",
            model_ids(Collation::Binary, "zz010"),
        ),
        (
            "like",
            "zz010%",
            "like_prefix",
            model_ids(Collation::Binary, "zz010"),
        ),
        (
            "like",
            "zz01_5",
            "like_prefix",
            (0..10).map(|x| TEXTS.len() as i64 + 105 + 10 * x).collect(),
        ),
    ] {
        let doc = query(op);
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        krummi_query::set_args(&mut args, arg(value)).unwrap();
        let explained =
            krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
        let plan = member_of(&explained, "plan");
        assert!(
            plan.contains(&format!(
                r#""index":"ix_b","ranges":[{{"{member}":{{"param":0}}}}]"#
            )),
            "{explained}"
        );
        // A `like` stays as a filter over the interval of its literal part.
        assert_eq!(plan.contains(r#""op":"like""#), op == "like", "{explained}");
        let run = execution(plan, &arg(value));
        assert_eq!(sorted(ids(&store, &run)), want, "{op} {value}");
        assert_eq!(sorted(ids(&store, &execution(&doc, &arg(value)))), want);
    }
}

fn member_of<'j>(json: &'j str, name: &str) -> &'j str {
    member(json, name).unwrap_or_else(|| panic!("{name}: {json}"))
}

/// A `plan/1.1` that filters a scan of `t` by `predicate`, with `params` string parameters.
fn filter_plan(store: &Store, params: usize, predicate: &str) -> String {
    let params = vec![STRING; params].join(",");
    plan(
        store,
        "t",
        &["b", "id"],
        &[],
        &params,
        &format!(
            r#"{{"op":"filter","predicate":{predicate},"input":{{"op":"table_scan","table":"t","ranges":[{{}}],"dir":"forward","cols":["id","b"]}}}}"#
        ),
    )
}

/// The confidence and rows of the filter of the explanation of `doc` with `values` in `tx`, and the rows it gives.
fn filter_estimate(tx: &dyn QueryTx, doc: &str, values: &str) -> (String, f64, usize) {
    let statement = krummi_query::prepare(tx, doc).unwrap();
    let mut args = statement.args();
    krummi_query::set_args(&mut args, values).unwrap();
    let explained = krummi_query::explain(tx, &statement, Explain::WithValues(&args))
        .unwrap_or_else(|e| panic!("{values}: {e}"));
    let nodes = nodes(&explained);
    let (_, _, filter) = (nodes.iter())
        .find(|(_, op, _)| op == "filter")
        .unwrap_or_else(|| panic!("{explained}"));
    let mut cursor = statement
        .execute(tx, &args, &ExecuteOptions::default())
        .unwrap();
    (
        filter["confidence"].as_str().unwrap().to_owned(),
        filter["est_rows"].as_f64().unwrap(),
        rows(&mut cursor).len(),
    )
}

fn prefix_of(param: usize) -> String {
    format!(r#"{{"op":"prefix","col":"b","value":{{"param":{param}}}}}"#)
}

#[test]
fn ac_tj12_a_not_or_an_or_of_text_conditions_is_estimated_with_three_valued_logic() {
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let (p0, p1) = (prefix_of(0), prefix_of(1));
    let not = |p: &str| format!(r#"{{"op":"not","arg":{p}}}"#);
    let or = format!(r#"{{"op":"or","args":[{p0},{p1}]}}"#);
    let and = format!(r#"{{"op":"and","args":[{p0},{p1}]}}"#);
    // The public estimates of the statistics PRD (7.3, ST1 and ST2) the filter combines: the values of `b` that start
    // with a prefix, its nulls, and the rows.
    let t = read.open_table("t").unwrap();
    let starting = |lower: &str, upper: &str| {
        let interval = Condition::Range {
            column: "b",
            lower: Bound::Included(s(lower)),
            upper: Bound::Excluded(s(upper)),
        };
        read.estimate(&t, &interval).unwrap().rows
    };
    let null = Condition::Equal {
        column: "b",
        value: Value::Null,
    };
    let (zz01, zz02, zz0) = (
        starting("zz01", "zz02"),
        starting("zz02", "zz03"),
        starting("zz0", "zz1"),
    );
    let (all, nulls) = (
        ids_of_t().count() as f64,
        read.estimate(&t, &null).unwrap().rows,
    );
    let not_of = |rows: f64| all - nulls - rows;
    // Each predicate, its values, the rows its filter is estimated to give, and those it gives; `b` has one null.
    let cases = [
        // A null makes the prefix unknown on every row, and so its `not`.
        (not(&p0), r#"[null]"#, 0.0, 0),
        // The rows whose `b` is neither null nor starts with `zz01`.
        (not(&p0), r#"["zz01"]"#, not_of(zz01), 213),
        (or.clone(), r#"["zz01","zz02"]"#, zz01 + zz02, 200),
        // `not (a or b)` as `not a and not b`: the `zz01` rows are false in it, the rest unknown.
        (not(&or), r#"["zz01",null]"#, 0.0, 0),
        // The fewer, which bounds the rows it gives.
        (
            not(&or),
            r#"["zz01","zz02"]"#,
            not_of(zz01).min(not_of(zz02)),
            113,
        ),
        // `not (a and b)` as `not a or not b`: the sum, which bounds the rows it gives.
        (
            not(&and),
            r#"["zz01","zz0"]"#,
            (not_of(zz01) + not_of(zz0)).min(all),
            213,
        ),
        (not(&not(&p0)), r#"["zz01"]"#, zz01, 100),
    ];
    assert_eq!(nulls, 1.0);
    for (predicate, values, want, gives) in cases {
        let doc = filter_plan(&store, values.matches(',').count() + 1, &predicate);
        let (confidence, rows, given) = filter_estimate(&read, &doc, values);
        assert_eq!(
            (confidence.as_str(), rows, given),
            ("estimated", want, gives),
            "{predicate} {values}"
        );
    }
}

#[test]
fn ac_tj12_a_filter_estimate_without_statistics_samples_them_and_is_estimated() {
    // The store has no statistics: the estimate builds them (ST3) and is `estimated`, as an interval's.
    let store = store();
    let read = store.read().unwrap();
    let doc = filter_plan(&store, 1, &prefix_of(0));
    assert_eq!(
        filter_estimate(&read, &doc, r#"["zz01"]"#),
        ("estimated".to_owned(), 100.0, 100)
    );
}

#[test]
fn ac_tj12_an_explain_with_a_like_literal_the_statistics_cannot_check_still_succeeds() {
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let like = r#"{"op":"like","col":"b","value":{"param":0}}"#;
    let doc = filter_plan(&store, 1, like);
    for literal in ["x".repeat(3_000), "x".repeat(100_000)] {
        let (confidence, rows, given) = filter_estimate(&read, &doc, &arg(&literal));
        assert_eq!(
            (confidence.as_str(), given),
            ("estimated", 0),
            "{}",
            literal.len()
        );
        assert!(rows <= 1.0, "{rows}");
    }
}

#[test]
fn a_write_transaction_scans_and_estimates_the_prefix_of_its_own_rows() {
    let store = store();
    let mut write = store.write().unwrap();
    let t = write.open_table("t").unwrap();
    let k = write.open_table("k").unwrap();
    for id in 1_000..1_050 {
        let text = s(&format!("wq{id}"));
        write
            .insert_row(
                &t,
                &[("id", Value::I64(id)), ("b", text.clone()), ("ci", text)],
            )
            .unwrap();
        write
            .insert_row(
                &k,
                &[("name", s(&format!("WQ{id}"))), ("v", Value::I64(id))],
            )
            .unwrap();
    }
    let want: Vec<i64> = (1_000..1_050).collect();
    let ids_in = |doc: &str| -> Vec<i64> {
        let mut cursor = krummi_query::execute(&write, doc, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{doc}: {e}"));
        let mut ids: Vec<i64> = (rows(&mut cursor).into_iter())
            .map(|r| match r[0] {
                Value::I64(id) => id,
                ref other => panic!("{other:?}"),
            })
            .collect();
        ids.sort_unstable();
        ids
    };
    // An index's prefix interval, and the primary key's, see the transaction's own rows.
    let indexed = ix_plan(&store, "ix_b", "b", STRING, PREFIX, "forward");
    assert_eq!(ids_in(&execution(&indexed, &arg("wq"))), want);
    let keyed = plan(
        &store,
        "k",
        &["v", "name"],
        &[],
        STRING,
        r#"{"op":"table_scan","table":"k","ranges":[{"prefix":{"param":0}}],"dir":"forward","cols":["v"]}"#,
    );
    assert_eq!(ids_in(&execution(&keyed, &arg("wq"))), want);
    // The estimate of a prefix is that of the interval of the values that start with it, as the transaction sees them.
    let doc = filter_plan(&store, 1, &prefix_of(0));
    let interval = Condition::Range {
        column: "b",
        lower: Bound::Included(s("wq")),
        upper: Bound::Excluded(s("wr")),
    };
    let rows = write.estimate(&t, &interval).unwrap().rows;
    assert_eq!(
        filter_estimate(&write, &doc, &arg("wq")),
        ("estimated".to_owned(), rows, 50)
    );
}

#[test]
fn ac_tj12_a_negated_like_is_estimated_as_the_negation_of_its_equality_or_prefix() {
    let store = store();
    store.analyze("t", None).unwrap();
    store.analyze("k", None).unwrap();
    let read = store.read().unwrap();
    let t = read.open_table("t").unwrap();
    let estimate = |condition: Condition<'_>| read.estimate(&t, &condition).unwrap().rows;
    let all = ids_of_t().count() as f64;
    let nulls = estimate(Condition::Equal {
        column: "b",
        value: Value::Null,
    });
    let not_like = r#"{"op":"not","arg":{"op":"like","col":"b","value":{"param":0}}}"#;
    let doc = filter_plan(&store, 1, not_like);
    let given =
        |keep: &dyn Fn(&str) -> bool| (ids_of_t().filter_map(text)).filter(|b| !keep(b)).count();
    // Without wildcards, the negation of an equality: the rows neither null nor equal to it.
    let equal = estimate(Condition::Equal {
        column: "b",
        value: s("zz0001"),
    });
    assert_eq!(
        filter_estimate(&read, &doc, r#"["zz0001"]"#),
        (
            "estimated".to_owned(),
            all - nulls - equal,
            given(&|b| b == "zz0001")
        )
    );
    // With a final `%` alone, the negation of a prefix.
    let starting = estimate(Condition::Range {
        column: "b",
        lower: Bound::Included(s("zz00")),
        upper: Bound::Excluded(s("zz01")),
    });
    assert_eq!(
        filter_estimate(&read, &doc, r#"["zz00%"]"#),
        (
            "estimated".to_owned(),
            all - nulls - starting,
            given(&|b| b.starts_with("zz00"))
        )
    );
    // Any other pattern is not estimated: the filter keeps its input's rows as an upper bound.
    let (confidence, _, gives) = filter_estimate(&read, &doc, r#"["%z%"]"#);
    assert_eq!(
        (confidence.as_str(), gives),
        ("upper_bound", given(&|b| b.contains('z')))
    );
    // The empty prefix starts every value that is not null: its negation gives no row, and its estimate, from
    // approximate statistics, is never below 0 rows.
    let every = estimate(Condition::Range {
        column: "b",
        lower: Bound::Included(s("")),
        upper: Bound::Unbounded,
    });
    assert_eq!(
        filter_estimate(&read, &doc, r#"["%"]"#),
        ("estimated".to_owned(), (all - nulls - every).max(0.0), 0)
    );
    // A column that cannot be null: its nulls are estimated as none, and the explanation does not fail.
    let k = plan(
        &store,
        "k",
        &["name"],
        &[],
        STRING,
        r#"{"op":"filter","predicate":{"op":"not","arg":{"op":"prefix","col":"name","value":{"param":0}}},"input":{"op":"table_scan","table":"k","ranges":[{}],"dir":"forward","cols":["name"]}}"#,
    );
    let (confidence, rows, gives) = filter_estimate(&read, &k, r#"["jos"]"#);
    assert_eq!((confidence.as_str(), gives), ("estimated", 6));
    assert!((0.0..=NAMES.len() as f64).contains(&rows), "{rows}");
}

#[test]
fn tj15_a_text_filter_on_a_projected_extraction_is_an_upper_bound_of_its_input_s_rows() {
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    // A `project` gives the extraction as a new column (TJ14), whose selectivity is not estimated (TJ15).
    let filter = |predicate: &str| {
        plan(
            &store,
            "t",
            &["id", "doc"],
            &[],
            STRING,
            &format!(
                r#"{{"op":"filter","predicate":{predicate},"input":{{"op":"project","columns":["id",{{"col":"doc","path":["a"],"read":{{"type":"string"}},"as":"a"}}],"input":{{"op":"table_scan","table":"t","ranges":[{{}}],"dir":"forward","cols":["id","doc"]}}}}}}"#
            ),
        )
    };
    for op in ["prefix", "like"] {
        let doc = filter(&format!(
            r#"{{"op":"{op}","col":"a","value":{{"param":0}}}}"#
        ));
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        for values in [r#"["x"]"#, r#"["1%"]"#, "[null]"] {
            let mut args = statement.args();
            krummi_query::set_args(&mut args, values).unwrap();
            for explain in [Explain::WithValues(&args), Explain::WithoutValues] {
                let explained = krummi_query::explain(&read, &statement, explain)
                    .unwrap_or_else(|e| panic!("{op} {values}: {e}"));
                let (confidence, rows, input) = applying(&explained);
                assert_eq!(confidence, "upper_bound", "{op} {values}: {explained}");
                assert_eq!(Some(rows), input, "{op} {values}: {explained}");
            }
        }
    }
}

#[test]
fn tj15_a_prefix_longer_than_any_key_keeps_the_large_values_of_an_unindexed_column() {
    // Values have no size limit (ST2), so an unindexed column's prefix past 2,048 bytes is no empty interval.
    long_prefix_keeps_the_large_values(false);
}

/// Codex `code-09#R2` (TJ15, TJ16, ST2): a column in the key of a multi-entry index bounds nothing, because a row
/// without elements has no entry (TJ16) and keeps a value longer than a key: its long prefix keeps the large values.
#[test]
fn tj15_a_prefix_longer_than_any_key_keeps_the_large_values_of_a_multi_entry_key_column() {
    long_prefix_keeps_the_large_values(true);
}

/// A row whose `s` has 5,000 bytes, with `s` in no key or in the key of a multi-entry index the row has no entry in:
/// a prefix of 3,000 bytes, and a `like` with it and a trailing `%`, is estimated as the interval it starts.
fn long_prefix_keeps_the_large_values(multi_entry: bool) {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("s", ColumnType::String),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    if multi_entry {
        let index = IndexDefinition::new("ix", vec![IndexKey::new("s")]).with_elements(
            IndexElements::new("doc", vec![], vec![ElementKey::new(vec![], JsonRead::I64)]),
        );
        write
            .create_index(&t, &index, IndexMode::CreateNew)
            .unwrap();
    }
    let row = [
        ("id", Value::I64(1)),
        ("s", s(&"x".repeat(5_000))),
        ("doc", Value::Json(Json::new("[]"))),
    ];
    write.insert_row(&t, &row).unwrap();
    write.commit().unwrap();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let t = read.open_table("t").unwrap();
    let interval = Condition::Range {
        column: "s",
        lower: Bound::Included(s(&"x".repeat(3_000))),
        upper: Bound::Excluded(s(&format!("{}y", "x".repeat(2_999)))),
    };
    let direct = read.estimate(&t, &interval).unwrap().rows;
    assert!(direct > 0.0, "{direct}");
    for (op, value) in [
        ("prefix", "x".repeat(3_000)),
        ("like", format!("{}%", "x".repeat(3_000))),
    ] {
        let doc = plan(
            &store,
            "t",
            &["id", "s"],
            &[],
            STRING,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"{op}","col":"s","value":{{"param":0}}}},"input":{{"op":"table_scan","table":"t","ranges":[{{}}],"dir":"forward","cols":["id","s"]}}}}"#
            ),
        );
        assert_eq!(
            filter_estimate(&read, &doc, &arg(&value)),
            ("estimated".to_owned(), direct, 1),
            "{op}"
        );
    }
}

#[test]
fn tj15_an_index_prefix_interval_longer_than_any_key_is_estimated_empty() {
    // An index holds no key past 2,048 bytes (IX10): its interval for a longer prefix has no entry, and no row.
    let store = store();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let doc = ix_plan(&store, "ix_b", "b", STRING, PREFIX, "forward");
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    for long in ["q".repeat(2_100), "Q".repeat(2_501)] {
        let mut args = statement.args();
        krummi_query::set_args(&mut args, arg(&long)).unwrap();
        let explained =
            krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
        assert_eq!(
            node_estimate(&explained, "/plan/root"),
            (0.0, "estimated".to_owned()),
            "{explained}"
        );
    }
}
