//! AC-PE7 to AC-PE11, the explanation parts of AC-PE1, AC-PE8, AC-PE17 and AC-PE18 (PE9–PE14 and PE22 of the plans and
//! explain PRD): the `explain/1` document of a query or a plan statement explained without values, with values and with
//! execution; its confidences, its measures and what it completed; the wait for a sample; its rewriting and its text
//! form; and the plan of an explanation, prepared, takes the route its query takes, for each path of 17.1.

mod support;

use std::sync::Arc;
use std::time::Duration;

use krummi::query::ExecutionLimits;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, DocumentCode, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema, Store,
    StoreOptions, TableMode,
};
use krummi_query::{
    Args, CancelToken, DocumentKind, ExecuteOptions, Explain, PrepareLimits, Statement,
};
use serde_json::Value as Json;
use support::documents::{plan_doc, plans_fixture};
use support::{member, rows, s};

/// The 20 most recent customers of a country since a date, as in the PRD's output: `country = $0`, `created >= $1`,
/// sorted by `created` descending, at most `$2`.
const RECENT: &str = r#"{"krummi":"query/1","table":"c","params":[{"type":"string","name":"country"},{"type":"i64","name":"since"},{"type":"u64","name":"n"}],"root":{"op":"limit","count":{"param":2},"input":{"op":"sort","keys":[{"col":"created","desc":true}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"country","value":{"param":0}},{"op":"ge","col":"created","value":{"param":1}}]},"input":{"op":"scan"}}}}}"#;

fn recent_args(statement: &Statement, n: u64) -> Args {
    let mut args = statement.args();
    args.set(0, s("ES")).unwrap();
    args.set(1, Value::I64(0)).unwrap();
    args.set(2, Value::U64(n)).unwrap();
    args
}

/// A plan over `ix_country` looking up the customers of a country: `index_scan` with `eq`, `key_lookup`.
fn by_country(store: &Store) -> String {
    plan_doc(
        store,
        &["country", "id", "name", "status"],
        &["ix_country"],
        r#"[{"type":"string"}]"#,
        r#"{"op":"key_lookup","table":"c","cols":["id","name"],"input":{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id"]}}"#,
    )
}

fn json(text: &str) -> Json {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// The entries of `nodes` of an explanation.
fn nodes(doc: &str) -> Vec<Json> {
    json(doc)["diagnostics"]["nodes"]
        .as_array()
        .unwrap()
        .clone()
}

fn confidences(doc: &str) -> Vec<String> {
    (nodes(doc).iter())
        .map(|n| n["confidence"].as_str().unwrap().to_owned())
        .collect()
}

fn u64_of(v: &Json) -> u64 {
    v.as_str().unwrap().parse().unwrap()
}

/// Explains `statement` the three ways with `args`; checks each document's form (its members in order, `args` only
/// with values, `execution` and the measures only with execution, a pointer per operator in preorder), that it
/// rewrites to the same bytes and that the schema of `explain/1` validates it; and gives the three documents.
fn three_ways(
    read: &dyn krummi::query::QueryTx,
    statement: &Statement,
    args: &Args,
) -> [String; 3] {
    let options = ExecuteOptions::default();
    let docs = [
        Explain::WithoutValues,
        Explain::WithValues(args),
        Explain::Executed(args, &options),
    ]
    .map(|how| krummi_query::explain(read, statement, how).unwrap());
    let schema = json(&krummi_query::json_schema(DocumentKind::Explain));
    for (i, doc) in docs.iter().enumerate() {
        assert!(
            doc.starts_with(r#"{"krummi":"explain/1","plan":{"krummi":"plan/1","#),
            "{doc}"
        );
        // Where each member's value starts in the document.
        let at =
            |name: &str| member(doc, name).map(|v| v.as_ptr() as usize - doc.as_ptr() as usize);
        let query = statement.query().is_some();
        assert_eq!(at("query").is_some(), query, "{doc}");
        assert_eq!(member(doc, "args").is_some(), i > 0, "{doc}");
        let order: Vec<usize> = ["plan", "query", "args", "diagnostics"]
            .iter()
            .filter_map(|n| at(n))
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{doc}");
        let diagnostics = member(doc, "diagnostics").unwrap();
        assert!(
            diagnostics.starts_with(r#"{"search_truncated":"#),
            "{diagnostics}"
        );
        assert_eq!(member(diagnostics, "execution").is_some(), i == 2);
        for (n, entry) in nodes(doc).iter().enumerate() {
            let keys: Vec<&str> = entry
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            let estimates = ["node", "est_rows", "confidence", "cost"];
            let measures = [
                "rows",
                "completed",
                "time_us",
                "memory_bytes",
                "spill_bytes",
            ];
            let mut expected: Vec<&str> = match i {
                2 => estimates.iter().chain(&measures).copied().collect(),
                _ => estimates.to_vec(),
            };
            // `serde_json` gives an object's members sorted by name: the order is checked by rewriting.
            expected.sort_unstable();
            assert_eq!(keys, expected, "{entry}");
            assert!(
                entry["est_rows"].is_number() && entry["cost"].is_number(),
                "{entry}"
            );
            if i == 2 {
                for k in ["rows", "time_us", "memory_bytes", "spill_bytes"] {
                    u64_of(&entry[k]);
                }
            }
            // The pointer names the operator at its place in the plan.
            let pointer = entry["node"].as_str().unwrap();
            let op = json(doc).pointer(pointer).cloned().unwrap_or(Json::Null);
            assert!(op["op"].is_string(), "node {n}: {pointer} in {doc}");
        }
        if i == 2 {
            let ex = json(member(diagnostics, "execution").unwrap());
            assert!(
                diagnostics.contains(r#""execution":{"outcome":""#),
                "{diagnostics}"
            );
            for k in [
                "rows",
                "rows_examined",
                "pages",
                "cpu_us",
                "duration_us",
                "memory_bytes",
                "spill_bytes",
            ] {
                u64_of(&ex[k]);
            }
        }
        assert_eq!(krummi_query::rewrite(doc).unwrap(), *doc);
        assert!(support::schema::valid(&schema, &json(doc)), "{doc}");
    }
    docs
}

#[test]
fn ac_pe7_a_query_and_a_plan_are_explained_three_ways_with_their_members_and_forms() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let query = krummi_query::prepare(&read, RECENT).unwrap();
    let args = recent_args(&query, 2);
    let [_, with_values, executed] = three_ways(&read, &query, &args);
    // The query is the one validating it returns.
    let validated = krummi_query::validate(&read, RECENT).unwrap();
    assert_eq!(member(&with_values, "query"), Some(validated.as_str()));
    assert_eq!(member(&with_values, "args"), Some(r#"["ES","0","2"]"#));
    // The rows each operator gave, every one completed: the 5 rows the scan reads, the 2 of Spain from 0 with
    // `created` (ids 1 and 3) that the filter keeps, which the sort orders and the limit of 2 gives.
    let op = |name: &str, rows: u64| (name.to_owned(), rows, true);
    assert_eq!(
        measured(&executed),
        [
            op("limit", 2),
            op("sort", 2),
            op("filter", 2),
            op("table_scan", 5)
        ],
        "{executed}"
    );
    let ex = json(&executed)["diagnostics"]["execution"].clone();
    assert_eq!(ex["outcome"], "finished");
    assert_eq!(u64_of(&ex["rows"]), 2);

    // A plan statement: the same plan in Krummi's form, without a query.
    let plan = by_country(&store);
    let statement = krummi_query::prepare(&read, &plan).unwrap();
    let mut args = statement.args();
    args.set(0, s("ES")).unwrap();
    let [without, with_values, executed] = three_ways(&read, &statement, &args);
    assert_eq!(
        member(&without, "plan"),
        Some(krummi_query::rewrite(&plan).unwrap().as_str())
    );
    assert_eq!(member(&without, "query"), None);
    // Without values the equality over a non-unique index has the average frequency; with values, its estimate.
    assert_eq!(confidences(&without), ["average", "average"]);
    assert_eq!(confidences(&with_values), ["estimated", "estimated"]);
    let rows_of: Vec<u64> = nodes(&executed)
        .iter()
        .map(|n| u64_of(&n["rows"]))
        .collect();
    assert_eq!(rows_of, [3, 3], "{executed}");
}

#[test]
fn ac_pe7_confidences_follow_the_estimates_and_an_operator_takes_the_weakest() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let explain = |doc: &str| {
        let statement = krummi_query::prepare(&read, doc).unwrap();
        krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap()
    };
    // An equality over the whole primary key: at most one row, estimated.
    let pk = plan_doc(
        &store,
        &["id", "name"],
        &[],
        r#"[{"type":"i64"}]"#,
        r#"{"op":"table_scan","table":"c","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id","name"]}"#,
    );
    assert_eq!(confidences(&explain(&pk)), ["estimated"]);
    // A range: an upper bound; the lookup over it takes the weakest of its own and its input's.
    let range = plan_doc(
        &store,
        &["created", "id", "name"],
        &["ix_created"],
        r#"[{"type":"i64"}]"#,
        r#"{"op":"key_lookup","table":"c","cols":["id","name"],"input":{"op":"index_scan","index":"ix_created","ranges":[{"lower":[{"value":{"param":0},"inclusive":true}]}],"dir":"forward","cols":["id"]}}"#,
    );
    assert_eq!(
        confidences(&explain(&range)),
        ["upper_bound", "upper_bound"]
    );
    // The whole table: its rows, exact; the aggregate's one row over it is exact too.
    let count = plan_doc(
        &store,
        &["id"],
        &[],
        "[]",
        r#"{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}}"#,
    );
    assert_eq!(confidences(&explain(&count)), ["exact", "exact"]);
    // An empty table gives exact.
    let empty = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = empty.write().unwrap();
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    write.commit().unwrap();
    let read = empty.read().unwrap();
    let scan = r#"{"krummi":"query/1","table":"c","params":[],"root":{"op":"scan"}}"#;
    let statement = krummi_query::prepare(&read, scan).unwrap();
    let doc = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(confidences(&doc).iter().all(|c| c == "exact"), "{doc}");
}

/// PE9 and PE12: without values an interval of the primary key is an upper bound, the whole table, as many rows as the
/// full scan reads; the plan explained without values reads the interval, which never reads more, and not the scan.
#[test]
fn pe9_without_values_an_interval_of_the_primary_key_wins_the_tie_with_the_full_scan() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let table = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..100 {
        write.insert_row(&table, &[("id", Value::I64(id))]).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let query = r#"{"krummi":"query/1","table":"c","params":[{"type":"i64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}}}"#;
    let statement = krummi_query::prepare(&read, query).unwrap();
    let doc = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    let plan = &serde_json::from_str::<serde_json::Value>(&doc).unwrap()["plan"]["root"];
    let scan = &plan["input"]["input"];
    assert_eq!(scan["op"], "table_scan", "{doc}");
    assert_eq!(
        scan["ranges"],
        serde_json::json!([{"lower": [{"value": {"param": 0}, "inclusive": true}]}]),
        "{doc}"
    );
}

/// R3-without-values-unique-row-estimate-untested of T4's review (PE12): without values, an equality with a parameter on
/// the one column of a unique index gives at most one row, estimated; `is_null` on it does not, since a unique index
/// admits many nulls: it gives the fraction of nulls, estimated too.
#[test]
fn pe12_the_one_row_estimate_takes_only_equalities_with_values() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("u", ColumnType::I64),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new("ix_u", vec![IndexKey::new("u")]).unique();
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    // Six nulls in ten rows.
    for id in 0..10 {
        let u = if id < 6 { Value::Null } else { Value::I64(id) };
        write
            .insert_row(&table, &[("id", Value::I64(id)), ("u", u)])
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let estimate = |eq: &str, params: &str| {
        let root = format!(
            r#"{{"op":"index_scan","index":"ix_u","ranges":[{{"eq":[{eq}]}}],"dir":"forward","cols":["id","u"]}}"#
        );
        let plan = plan_doc(&store, &["id", "u"], &["ix_u"], params, &root);
        let statement = krummi_query::prepare(&read, &plan).unwrap();
        let doc = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
        let node = nodes(&doc)[0].clone();
        (
            node["est_rows"].as_f64().unwrap(),
            node["confidence"].as_str().unwrap().to_owned(),
        )
    };
    assert_eq!(
        estimate(r#"{"param":0}"#, r#"[{"type":"i64"}]"#),
        (1.0, "estimated".to_owned())
    );
    let (rows, confidence) = estimate(r#"{"is_null":true}"#, "[]");
    assert_eq!(confidence, "estimated");
    assert!((rows - 6.0).abs() < 0.5, "{rows}");
}

/// R3-scan-covering-flip-untested of T4's review (PE12): an index scan's estimate does not depend on whether it holds
/// every column the plan reads or a `key_lookup` reads the rows through it.
#[test]
fn pe12_an_index_scan_is_estimated_alike_whether_it_covers_or_not() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let scan = |cols: &str| {
        format!(
            r#"{{"op":"index_scan","index":"ix_country","ranges":[{{"eq":[{{"param":0}}]}}],"dir":"forward","cols":{cols}}}"#
        )
    };
    let covering = plan_doc(
        &store,
        &["country", "id", "status"],
        &["ix_country"],
        r#"[{"type":"string"}]"#,
        &scan(r#"["id","country"]"#),
    );
    let looked_up = plan_doc(
        &store,
        &["country", "id", "name", "status"],
        &["ix_country"],
        r#"[{"type":"string"}]"#,
        &format!(
            r#"{{"op":"key_lookup","table":"c","cols":["id","name"],"input":{}}}"#,
            scan(r#"["id"]"#)
        ),
    );
    let scan_estimate = |plan: &str, at: usize| {
        let statement = krummi_query::prepare(&read, plan).unwrap();
        let mut args = statement.args();
        args.set(0, s("ES")).unwrap();
        [Explain::WithoutValues, Explain::WithValues(&args)].map(|how| {
            let doc = krummi_query::explain(&read, &statement, how).unwrap();
            let node = nodes(&doc)[at].clone();
            (
                node["est_rows"].as_f64().unwrap(),
                node["confidence"].as_str().unwrap().to_owned(),
                node["cost"].as_f64().unwrap(),
            )
        })
    };
    assert_eq!(scan_estimate(&covering, 0), scan_estimate(&looked_up, 1));
}

/// R3-window-non-u64-confidence of T4's review (PE12, PE13): a `limit` whose offset is past its input estimates no row,
/// exactly, with values; executed, it gives none and its input is read to its end.
#[test]
fn pe12_a_limit_whose_offset_is_past_its_input_estimates_no_row() {
    let store = support::numbers(100);
    let read = store.read().unwrap();
    let q = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"offset":{"param":1},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(5)).unwrap();
    args.set(1, Value::U64(1_000)).unwrap();
    let doc = krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
    let limit = nodes(&doc)[0].clone();
    assert_eq!(limit["est_rows"].as_f64(), Some(0.0), "{doc}");
    assert_eq!(limit["confidence"], "exact", "{doc}");
    let options = ExecuteOptions::default();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert_eq!(
        measured(&doc),
        [
            ("limit".to_owned(), 0, true),
            ("table_scan".to_owned(), 100, true)
        ],
        "{doc}"
    );
}

/// A temporary store with `t (id i64 key, pad string)` and `rows` rows of 200 bytes of padding.
fn padded(rows: i64) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    fill_padded(&store, rows);
    store
}

fn fill_padded(store: &Store, rows: i64) {
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        write
            .insert_row(
                &table,
                &[("id", Value::I64(id)), ("pad", s(&format!("{id:0200}")))],
            )
            .unwrap();
    }
    write.commit().unwrap();
}

const BY_PAD: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"pad","desc":true}],"input":{"op":"scan"}}}"#;

fn memory(bytes: u64) -> ExecuteOptions {
    ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(bytes),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    }
}

#[test]
fn ac_pe7_a_sort_that_spills_has_spill_bytes_and_a_long_execution_has_pages_and_cpu() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    fill_padded(&store, 6_000);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_PAD).unwrap();
    let args = statement.args();
    let options = memory(256 << 10);
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let sort = &nodes(&doc)[0];
    assert!(u64_of(&sort["spill_bytes"]) > 0, "{doc}");
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert!(
        u64_of(&ex["spill_bytes"]) > 0 && u64_of(&ex["memory_bytes"]) > 0,
        "{doc}"
    );
    drop(read);
    drop(store);

    let store = support::numbers(100_000);
    let read = store.read().unwrap();
    let q = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    let doc = krummi_query::explain(
        &read,
        &statement,
        Explain::Executed(&args, &ExecuteOptions::default()),
    )
    .unwrap();
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert!(u64_of(&ex["rows_examined"]) >= 100_000, "{doc}");
    assert!(u64_of(&ex["pages"]) > 0, "{doc}");
    // Windows counts a thread's CPU time in ticks of about 15.6 ms, so a short execution may read 0; one that ran for
    // 100 ms on its thread spans several ticks. Elsewhere the clock of the thread is exact.
    let cpu_us = u64_of(&ex["cpu_us"]);
    if cfg!(windows) {
        assert!(cpu_us > 0 || u64_of(&ex["duration_us"]) < 100_000, "{doc}");
    } else {
        assert!(cpu_us > 0, "{doc}");
    }
    assert_eq!(u64_of(&ex["rows"]), 10_000);
}

#[test]
fn ac_pe7_an_execution_past_its_memory_is_in_the_document_and_the_write_still_commits() {
    let store = padded(2_000);
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write
        .insert_row(&table, &[("id", Value::I64(9_999)), ("pad", s("added"))])
        .unwrap();
    let statement = krummi_query::prepare(&write, BY_PAD).unwrap();
    let args = statement.args();
    let options = memory(256 << 10);
    let doc =
        krummi_query::explain(&write, &statement, Explain::Executed(&args, &options)).unwrap();
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert_eq!(ex["outcome"], "failed", "{doc}");
    assert_eq!(ex["error"]["class"], "limit_exceeded", "{doc}");
    // The query's sort, as its execution names it (PE8, CU19), not the operator of the explanation's plan.
    assert_eq!(ex["error"]["path"], "/root", "{doc}");
    assert_eq!(ex["error"]["found"], "memory_bytes", "{doc}");
    assert_eq!(u64_of(&ex["rows"]), 0);
    assert!(
        u64_of(&ex["memory_bytes"]) > 0,
        "what it measured up to the failure: {doc}"
    );
    let scan = &nodes(&doc)[1];
    assert!(
        u64_of(&scan["rows"]) > 0 && scan["completed"] == false,
        "{doc}"
    );
    write.commit().unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    assert!(
        read.get_row(&table, &[Value::I64(9_999)])
            .unwrap()
            .is_some()
    );
}

/// The operators of an explanation's plan in preorder, by their `op`, with their `rows` and `completed`.
fn measured(doc: &str) -> Vec<(String, u64, bool)> {
    let whole = json(doc);
    (nodes(doc).iter())
        .map(|n| {
            let op = whole.pointer(n["node"].as_str().unwrap()).unwrap()["op"]
                .as_str()
                .unwrap();
            (
                op.to_owned(),
                u64_of(&n["rows"]),
                n["completed"].as_bool().unwrap(),
            )
        })
        .collect()
}

#[test]
fn ac_pe8_operators_under_a_limit_that_stopped_and_the_count_shortcut_scan_are_not_completed() {
    let store = support::numbers(100);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    // A limit that stops its input: the limit completed, the filter and the scan under it not.
    let q = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"filter","predicate":{"op":"is_null","col":"name"},"input":{"op":"scan"}}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(2)).unwrap();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let got = measured(&doc);
    assert_eq!(got[0], ("limit".to_owned(), 2, true), "{doc}");
    assert!(got[1..].iter().all(|(_, _, completed)| !completed), "{doc}");
    // A limit its input does not reach: everything completed.
    args.set(0, Value::U64(1_000)).unwrap();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert!(
        measured(&doc).iter().all(|(_, _, completed)| *completed),
        "{doc}"
    );
    // R3-aggregate-completed of T3's review (PE13): an aggregate on a query's stages gives its one row once its input
    // ended, and is completed with it, as are its inputs; here no row passes the filter.
    let q = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"filter","predicate":{"op":"is_null","col":"id"},"input":{"op":"scan"}}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let args = statement.args();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert_eq!(
        measured(&doc),
        [
            ("aggregate".to_owned(), 1, true),
            ("filter".to_owned(), 0, true),
            ("table_scan".to_owned(), 100, true)
        ],
        "{doc}"
    );
    // count(*) by the row count: the table_scan unread, rows 0 and not completed; the aggregate completed.
    let q = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let args = statement.args();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert_eq!(
        measured(&doc),
        [
            ("aggregate".to_owned(), 1, true),
            ("table_scan".to_owned(), 0, false)
        ],
        "{doc}"
    );
    assert_eq!(
        u64_of(&json(&doc)["diagnostics"]["execution"]["rows_examined"]),
        0
    );
}

/// Code review R5 (PE13): a `limit` or a `top_k` that gave its `count` or `k` rows is completed though the operator
/// above it stopped asking before it read its input's end, in the explanation and in the record alike; the scan under
/// them, stopped, is not.
#[test]
fn pe13_an_inner_limit_or_top_k_that_gave_its_rows_is_completed_when_the_one_above_stops() {
    let records = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&records);
    let sink = krummi_query::ExecutionSink::new(move |record| {
        let nodes: Vec<(String, u64, bool)> = (record.nodes.iter())
            .map(|n| (n.node.clone(), n.rows, n.completed))
            .collect();
        kept.lock().unwrap().push(nodes);
    });
    let store = support::documents::plans_fixture_with(&StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    });
    let read = store.read().unwrap();
    let scan = r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let limits = format!(
        r#"{{"op":"limit","count":{{"param":0}},"input":{{"op":"limit","count":{{"param":0}},"input":{scan}}}}}"#
    );
    let top_k = format!(
        r#"{{"op":"limit","count":{{"param":0}},"input":{{"op":"top_k","keys":[{{"col":"id","desc":true}}],"k":{{"param":0}},"input":{scan}}}}}"#
    );
    for (root, inner) in [(limits, "limit"), (top_k, "top_k")] {
        let plan = plan_doc(&store, &["id"], &[], r#"[{"type":"u64"}]"#, &root);
        let statement = krummi_query::prepare(&read, &plan).unwrap();
        let mut args = statement.args();
        args.set(0, Value::U64(1)).unwrap();
        let options = ExecuteOptions::default();
        let doc =
            krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
        let got = measured(&doc);
        assert_eq!(got[0], ("limit".to_owned(), 1, true), "{doc}");
        assert_eq!(got[1], (inner.to_owned(), 1, true), "{doc}");
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        assert_eq!(rows(&mut cursor).len(), 1);
        drop(cursor);
        let recorded = records.lock().unwrap().pop().unwrap();
        assert_eq!(
            recorded[..2],
            [
                ("/root".to_owned(), 1, true),
                ("/root/input".to_owned(), 1, true)
            ],
            "{inner}: {recorded:?}"
        );
        if inner == "limit" {
            // The scan under two limits of one row stopped after its first row.
            assert_eq!(got[2], ("table_scan".to_owned(), 1, false), "{doc}");
            assert_eq!(recorded[2], ("/root/input/input".to_owned(), 1, false));
        } else {
            // A top_k reads its whole input.
            assert_eq!(got[2], ("table_scan".to_owned(), 5, true), "{doc}");
        }
    }
}

/// Code review round 2, R5 (PE11, PE13): a `limit` or a `top_k` with a `count` or `k` of 0 that was never asked for a
/// row did not start, so it is not completed, in the explanation and in the record; nor is any operator of a cursor
/// dropped before its first read, also on a query's stages, which nothing measures.
#[test]
fn pe11_an_operator_never_asked_for_a_row_is_not_completed_even_with_a_quota_of_0() {
    let records = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&records);
    let sink = krummi_query::ExecutionSink::new(move |record| {
        let nodes: Vec<(String, u64, bool)> = (record.nodes.iter())
            .map(|n| (n.node.clone(), n.rows, n.completed))
            .collect();
        kept.lock().unwrap().push(nodes);
    });
    let store = support::documents::plans_fixture_with(&StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    });
    let read = store.read().unwrap();
    let last = || records.lock().unwrap().pop().unwrap();
    let scan = r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let limits = format!(
        r#"{{"op":"limit","count":{{"param":0}},"input":{{"op":"limit","count":{{"param":0}},"input":{scan}}}}}"#
    );
    let top_k = format!(
        r#"{{"op":"limit","count":{{"param":0}},"input":{{"op":"top_k","keys":[{{"col":"id","desc":true}}],"k":{{"param":0}},"input":{scan}}}}}"#
    );
    let options = ExecuteOptions::default();
    for (root, inner) in [(limits, "limit"), (top_k, "top_k")] {
        let plan = plan_doc(&store, &["id"], &[], r#"[{"type":"u64"}]"#, &root);
        let statement = krummi_query::prepare(&read, &plan).unwrap();
        let mut args = statement.args();
        args.set(0, Value::U64(0)).unwrap();
        // The outer limit, asked once, gave its 0 rows; it never asked its input.
        let doc =
            krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
        let unstarted = [
            ("limit".to_owned(), 0, true),
            (inner.to_owned(), 0, false),
            ("table_scan".to_owned(), 0, false),
        ];
        assert_eq!(measured(&doc), unstarted, "{doc}");
        let explained = last();
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        assert_eq!(rows(&mut cursor).len(), 0);
        drop(cursor);
        let recorded = last();
        assert_eq!(recorded, explained, "{inner}");
        let completed: Vec<bool> = recorded.iter().map(|n| n.2).collect();
        assert_eq!(completed, [true, false, false], "{inner}: {recorded:?}");
        // A cursor dropped before its first read: no operator started.
        drop(statement.execute(&read, &args, &options).unwrap());
        let recorded = last();
        assert!(
            recorded.iter().all(|n| n.1 == 0 && !n.2),
            "{inner}: {recorded:?}"
        );
    }
    // A query's limit of 0 on its stages, dropped before its first read.
    let first = r#"{"krummi":"query/1","table":"c","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, first).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(0)).unwrap();
    drop(statement.execute(&read, &args, &options).unwrap());
    let recorded = last();
    assert!(recorded.iter().all(|n| n.1 == 0 && !n.2), "{recorded:?}");
    // Read to its end, it gave its 0 rows.
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(rows(&mut cursor).len(), 0);
    drop(cursor);
    assert_eq!(last()[0], ("/root".to_owned(), 0, true));
}

/// Code review R3 (PE8): a query never fails by the points of its path, also when it is explained with execution: a
/// query without an `in` list runs with `max_lookup_points` 0, executed and explained alike, as does the plan of its
/// explanation (PRD v1.1: a range without lists counts no points); and one whose list fits the budget runs its
/// explanation too.
#[test]
fn pe8_an_explained_query_is_not_admitted_again_against_the_points_of_its_plan() {
    let store = support::numbers(10);
    let read = store.read().unwrap();
    let max_lookup_points = |n: u64| ExecuteOptions {
        limits: ExecutionLimits {
            max_lookup_points: Some(n),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let scan = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let statement = krummi_query::prepare(&read, scan).unwrap();
    let args = statement.args();
    let options = max_lookup_points(0);
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(rows(&mut cursor).len(), 10);
    drop(cursor);
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert_eq!(ex["outcome"], "finished", "{doc}");
    assert!(ex.get("error").is_none(), "{doc}");
    assert_eq!(u64_of(&ex["rows"]), 10, "{doc}");
    // PRD v1.1: a range without lists counts no points, so the plan of that explanation runs with `max_lookup_points` 0
    // too and gives the rows of the query.
    let plan = json(&doc)["plan"].to_string();
    let replayed = krummi_query::prepare(&read, &plan).unwrap();
    let mut cursor = replayed.execute(&read, &replayed.args(), &options).unwrap();
    assert_eq!(rows(&mut cursor).len(), 10, "{plan}");
    drop(cursor);
    // The plan statement, explained with execution, passes the same points check before it explains.
    let doc = krummi_query::explain(
        &read,
        &replayed,
        Explain::Executed(&replayed.args(), &options),
    )
    .unwrap();
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert_eq!(ex["outcome"], "finished", "{doc}");
    assert_eq!(u64_of(&ex["rows"]), 10, "{doc}");
    // An `in` list of the primary key within the budget: its points are the list's values, and they fit.
    let by_ids = r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, by_ids).unwrap();
    let mut args = statement.args();
    args.set_list(0, Some(vec![Value::I64(1), Value::I64(4)]))
        .unwrap();
    let options = max_lookup_points(2);
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let ex = &json(&doc)["diagnostics"]["execution"];
    assert_eq!(ex["outcome"], "finished", "{doc}");
    assert_eq!(u64_of(&ex["rows"]), 2, "{doc}");
}

/// The path of the error of an explained execution, and the operator of its plan under the root.
fn explained_error(
    read: &krummi::ReadTransaction,
    statement: &Statement,
    args: &Args,
) -> (Json, Json) {
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(2),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let doc = krummi_query::explain(read, statement, Explain::Executed(args, &options)).unwrap();
    let doc = json(&doc);
    let ex = &doc["diagnostics"]["execution"];
    assert_eq!(ex["error"]["found"], "rows_examined", "{doc}");
    let error = ex["error"]["path"].clone();
    // The ordinary execution names the same path.
    let mut cursor = statement.execute(read, args, &options).unwrap();
    let failed = loop {
        match cursor.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("the execution did not fail"),
            Err(e) => break e,
        }
    };
    let object = json(&krummi_query::error_object(&failed));
    assert_eq!(object["path"], error, "{doc}");
    (error, doc["plan"]["root"]["input"]["op"].clone())
}

/// Code review R4 (PE8, CU19): the error of an explained execution carries the path of the submitted statement, as its
/// execution's does: a query's node, also when the plan of its explanation has fewer operators than the query has
/// nodes, under `/statement` for the statement of an execution document; and a plan statement's own operator.
#[test]
fn pe8_an_explained_execution_fails_at_the_path_of_its_submitted_statement() {
    let store = support::numbers(100);
    let read = store.read().unwrap();
    // The filter on the primary key becomes the interval of the plan's scan: the scan is the query's third node and
    // the plan's second operator.
    let q = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"sort","keys":[{"col":"name"}],"input":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}}"#;
    let statement = krummi_query::prepare(&read, q).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I64(95)).unwrap();
    let (path, under_root) = explained_error(&read, &statement, &args);
    assert_eq!(
        (path.as_str(), under_root.as_str()),
        (Some("/root/input/input"), Some("table_scan"))
    );
    // The same query as the statement of an execution document.
    let query = statement.query().unwrap().clone();
    let limits = PrepareLimits::default();
    let in_document = Statement::prepare(&read, query, "/statement", &limits).unwrap();
    let mut args = in_document.args();
    args.set(0, Value::I64(95)).unwrap();
    let (path, _) = explained_error(&read, &in_document, &args);
    assert_eq!(path, "/statement/root/input/input");
    // A plan statement: its own filter's scan, also under `/statement`.
    let store = plans_fixture();
    let read = store.read().unwrap();
    let plan = plan_doc(
        &store,
        &["id"],
        &[],
        "[]",
        r#"{"op":"filter","predicate":{"op":"is_null","col":"id"},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}}"#,
    );
    let statement = krummi_query::prepare(&read, &plan).unwrap();
    let (path, _) = explained_error(&read, &statement, &statement.args());
    assert_eq!(path, "/root/input");
    let plan = statement.plan().unwrap().clone();
    let in_document = Statement::prepare_plan(&read, plan, "/statement", &limits).unwrap();
    let (path, _) = explained_error(&read, &in_document, &in_document.args());
    assert_eq!(path, "/statement/root/input");
}

#[test]
fn ac_pe9_a_planning_of_one_estimation_is_truncated_and_admissible() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let tight = PrepareLimits {
        planning: Some(1),
        ..PrepareLimits::default()
    };
    let statement = krummi_query::prepare_with(&read, RECENT, &tight).unwrap();
    let args = recent_args(&statement, 20);
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert_eq!(json(&doc)["diagnostics"]["search_truncated"], true, "{doc}");
    // Admissible: the rows of the query, which sorts by `created` with distinct values.
    let reference = krummi_query::prepare(&read, RECENT).unwrap();
    let expected = support::run(&store, &reference, &recent_args(&reference, 20));
    let plan = krummi_query::prepare(&read, member(&doc, "plan").unwrap()).unwrap();
    assert_eq!(
        support::run(&store, &plan, &recent_args(&plan, 20)),
        expected
    );
    assert_eq!(
        u64_of(&json(&doc)["diagnostics"]["execution"]["rows"]),
        expected.len() as u64
    );
    assert!(
        krummi_query::explain_text(&doc)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .contains("search truncated")
    );
    // With the default budget, and for a plan statement, it is not.
    let doc = krummi_query::explain(
        &read,
        &reference,
        Explain::Executed(&recent_args(&reference, 20), &options),
    )
    .unwrap();
    assert_eq!(json(&doc)["diagnostics"]["search_truncated"], false);
    assert!(
        !krummi_query::explain_text(&doc)
            .unwrap()
            .contains("search truncated")
    );
    let doc = krummi_query::explain(
        &read,
        &plan,
        Explain::Executed(&recent_args(&plan, 20), &options),
    )
    .unwrap();
    assert_eq!(json(&doc)["diagnostics"]["search_truncated"], false);
}

/// A store whose table `t (id, a, b)` has 1,000 rows, two indexes and no statistics yet.
fn unsampled() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..1_000i64 {
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 10) as i32)),
            ("b", Value::I32((id % 7) as i32)),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    for (name, column) in [("ix_a", "a"), ("ix_b", "b")] {
        let ix = IndexDefinition::new(name, vec![IndexKey::new(column)]);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store
}

const BOTH: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#;

#[test]
fn ac_pe10_an_explanation_waits_for_a_sample_without_a_limit_unless_it_executes() {
    use krummi::table::StatisticsPoint::EstimateSampled;
    // Without execution: it waits, however long, and gives the explanation when released.
    let store = Arc::new(unsampled());
    let statement = krummi_query::prepare(&store.read().unwrap(), BOTH).unwrap();
    store.hold_statistics(EstimateSampled, true);
    let read = store.read().unwrap();
    // Before the releaser starts, so that its 300 ms are all within the measured time.
    let started = std::time::Instant::now();
    let releaser = {
        let store = Arc::clone(&store);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            store.hold_statistics(EstimateSampled, false);
        })
    };
    let doc = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "it waited for the sample"
    );
    assert!(doc.starts_with(r#"{"krummi":"explain/1""#));
    releaser.join().unwrap();
    // With execution: a deadline that passes or a token cancelled in the wait fails the call when the wait ends, as an
    // execution does (PE10, CU14, AC-CU17).
    for cancelled in [false, true] {
        let store = Arc::new(unsampled());
        let statement = krummi_query::prepare(&store.read().unwrap(), BOTH).unwrap();
        let mut args = statement.args();
        args.set(0, Value::I32(3)).unwrap();
        args.set(1, Value::I32(4)).unwrap();
        store.hold_statistics(EstimateSampled, true);
        let cancel = CancelToken::new();
        let read = store.read().unwrap();
        let started = std::time::Instant::now();
        let releaser = {
            let store = Arc::clone(&store);
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                if cancelled {
                    cancel.cancel();
                }
                std::thread::sleep(Duration::from_millis(100));
                store.hold_statistics(EstimateSampled, false);
            })
        };
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                deadline_ms: (!cancelled).then_some(100),
                ..ExecutionLimits::default()
            },
            cancel: Some(cancel),
        };
        let error = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options))
            .err()
            .unwrap();
        let expected = if cancelled {
            ErrorKind::Cancelled
        } else {
            ErrorKind::Timeout
        };
        assert_eq!(error.kind(), expected);
        assert!(
            started.elapsed() >= Duration::from_millis(400),
            "it failed once the sample was released (cancelled: {cancelled})"
        );
        releaser.join().unwrap();
    }
}

#[test]
fn ac_pe11_the_text_form_has_a_header_and_a_line_per_operator() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let query = krummi_query::prepare(&read, RECENT).unwrap();
    let args = recent_args(&query, 2);
    let [without, with_values, executed] = three_ways(&read, &query, &args);
    let text = krummi_query::explain_text(&executed).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("explain query c, with values, executed: finished, 2 rows"),
        "{text}"
    );
    assert!(!lines[0].contains("search truncated"));
    let ops = measured(&executed);
    assert_eq!(lines.len(), 1 + ops.len(), "{text}");
    for ((line, (op, rows, completed)), n) in lines[1..].iter().zip(&ops).zip(nodes(&executed)) {
        let est = format!("est {}", n["est_rows"].as_f64().unwrap().round());
        assert!(line.trim_start().starts_with(op.as_str()), "{line}");
        assert!(
            line.contains(&est) && line.contains(n["confidence"].as_str().unwrap()),
            "{line}"
        );
        let star = if *completed { "" } else { "*" };
        assert!(line.contains(&format!("act {rows}{star} ")), "{line}");
    }
    // Indented by depth: each line one step deeper than its parent in this chain.
    let indents: Vec<usize> = lines[1..]
        .iter()
        .map(|l| l.len() - l.trim_start().len())
        .collect();
    assert!(indents.windows(2).all(|w| w[1] > w[0]), "{text}");
    // With values, the values; without, the parameters' names.
    assert!(
        krummi_query::explain_text(&with_values)
            .unwrap()
            .contains(r#""ES""#)
    );
    let text = krummi_query::explain_text(&without).unwrap();
    assert!(
        text.contains("country") && text.lines().next().unwrap() == "explain query c",
        "{text}"
    );
    assert!(!text.contains("act "));
    // Another kind of document fails with unsupported_version.
    let error = krummi_query::explain_text(RECENT).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(DocumentCode::UnsupportedVersion)
    );
}

#[test]
fn ac_pe18_explanations_fail_before_explaining_are_not_prepared_and_check_their_nodes() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, RECENT).unwrap();
    // A prior check that fails: a parameter without its value, a list past its budget; no document.
    let mut args = statement.args();
    args.set(0, s("ES")).unwrap();
    let error = krummi_query::explain(&read, &statement, Explain::WithValues(&args))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::Misuse);
    let q = r#"{"krummi":"query/1","table":"c","params":[{"type":"list","element":{"type":"string"}}],"root":{"op":"filter","predicate":{"op":"in","col":"country","values":{"param":0}},"input":{"op":"scan"}}}"#;
    let listed = krummi_query::prepare(&read, q).unwrap();
    let mut args = listed.args();
    args.set_list(0, Some(vec![s("ES"), s("FR"), s("IT")]))
        .unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            max_lookup_points: Some(2),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let error = krummi_query::explain(&read, &listed, Explain::Executed(&args, &options))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    // An explanation is not prepared nor validated.
    let args = recent_args(&statement, 2);
    let doc = krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
    for error in [
        krummi_query::prepare(&read, &doc).err().unwrap(),
        krummi_query::validate(&read, &doc).err().unwrap(),
    ] {
        assert_eq!(
            error.query().unwrap().code,
            Some(DocumentCode::UnsupportedVersion)
        );
    }
    // Its nodes out of order, one missing or with the members of an execution it does not have.
    let entries = nodes(&doc);
    let raw = |n: &Json| {
        let pointer = n["node"].as_str().unwrap();
        let start = doc.find(&format!(r#"{{"node":"{pointer}""#)).unwrap();
        let end = start + doc[start..].find('}').unwrap() + 1;
        doc[start..end].to_owned()
    };
    let (a, b) = (raw(&entries[0]), raw(&entries[1]));
    let swapped = doc.replacen(&format!("{a},{b}"), &format!("{b},{a}"), 1);
    let error = krummi_query::rewrite(&swapped).err().unwrap();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(DocumentCode::InvalidDiagnostics), "{error}");
    assert_eq!(q.path.as_deref(), Some("/diagnostics/nodes/0/node"));
    let missing = doc.replacen(&format!("{a},"), "", 1);
    let q = krummi_query::rewrite(&missing).err().unwrap();
    assert_eq!(
        q.query().unwrap().code,
        Some(DocumentCode::InvalidDiagnostics),
        "{q}"
    );
    let measured = doc.replacen(
        &a,
        &a.replace(
            '}',
            r#","rows":"1","completed":true,"time_us":"1","memory_bytes":"0","spill_bytes":"0"}"#,
        ),
        1,
    );
    let q = krummi_query::rewrite(&measured).err().unwrap();
    assert_eq!(
        q.query().unwrap().code,
        Some(DocumentCode::UnknownMember),
        "{q}"
    );
    // The text form takes only what rewriting takes.
    assert!(krummi_query::explain_text(&swapped).is_err());
}

#[test]
fn ac_pe17_the_schema_of_explain_rejects_what_its_form_does_not_have() {
    let schema = json(&krummi_query::json_schema(DocumentKind::Explain));
    let store = plans_fixture();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, RECENT).unwrap();
    let args = recent_args(&statement, 2);
    let options = ExecuteOptions::default();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert!(support::schema::valid(&schema, &json(&doc)));
    let plan_schema = json(&krummi_query::json_schema(DocumentKind::Plan));
    assert!(!support::schema::valid(&plan_schema, &json(&doc)));
    for bad in [
        doc.replacen(r#""outcome":"finished""#, r#""outcome":"failed""#, 1),
        doc.replacen(r#","rows":"#, r#","extra":1,"rows":"#, 1),
        doc.replacen(r#""confidence":"#, r#""confidence":"guess","x":"#, 1),
        doc.replacen("explain/1", "explain/x", 1),
    ] {
        assert!(!support::schema::valid(&schema, &json(&bad)), "{bad}");
    }
}

/// The route of the plan of `query`'s explanation with `args`, prepared: the route its execution takes.
fn explained_route(store: &Store, query: &str, set: impl Fn(&mut Args)) -> String {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, query).unwrap();
    let mut args = statement.args();
    set(&mut args);
    let doc = krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
    let plan = krummi_query::prepare(&read, member(&doc, "plan").unwrap()).unwrap();
    let mut plan_args = plan.args();
    set(&mut plan_args);
    // The plan gives the query's rows, in its order when it sorts.
    let ordered = query.contains(r#""op":"sort""#);
    let run = |statement: &Statement, args: &Args| {
        let mut c = statement
            .execute(&read, args, &ExecuteOptions::default())
            .unwrap();
        let mut got: Vec<String> = rows(&mut c).iter().map(|r| format!("{r:?}")).collect();
        if !ordered {
            got.sort();
        }
        got
    };
    assert_eq!(run(&plan, &plan_args), run(&statement, &args), "{doc}");
    // The query's own route, from the path the planner chose.
    let chosen = statement.considered(&read, &args).unwrap();
    let at = statement.chosen_position(&read, &args).unwrap();
    let route = plan.plan_route(&plan_args).unwrap();
    match at {
        None => assert_eq!(route, "row count"),
        Some(at) if route != "lookup" => {
            // A query's key set reads as the plan's operator: `union of` is a `key_union`.
            let path = &chosen[at].description;
            let path = match path.split_once(' ') {
                Some(("union" | "intersection", _)) => format!("key {path}"),
                _ => path.clone(),
            };
            assert_eq!(route, format!("stages over {path}"), "{doc}")
        }
        Some(_) => {}
    }
    route
}

/// A store with `p (id i64 key, a i32, b i32, c i32)`, the indexes `ix_a (a)`, `ix_b (b)` and `ix_ab (a, b) include
/// c`, and 20,000 rows, so that the planner prefers each keyed path where it is selective.
fn paths_store() -> Store {
    paths_store_with(&StoreOptions::default())
}

/// [`paths_store`] opened with `options`.
fn paths_store_with(options: &StoreOptions) -> Store {
    let store = Store::open_temporary(options).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
            Column::new("c", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..20_000i64 {
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 1_000) as i32)),
            ("b", Value::I32((id / 7 % 2_000) as i32)),
            ("c", Value::I32((id % 3) as i32)),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    for (name, cols, include) in [
        ("ix_a", &["a"][..], &[][..]),
        ("ix_b", &["b"], &[]),
        ("ix_ab", &["a", "b"], &["c"]),
    ] {
        let ix = IndexDefinition::new(name, cols.iter().map(|c| IndexKey::new(*c)).collect())
            .with_included(include);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store.analyze("p", None).unwrap();
    store
}

#[test]
fn the_plan_of_an_explanation_takes_the_route_of_its_query_on_each_path() {
    let store = paths_store();
    let q = |params: &str, root: &str| {
        format!(r#"{{"krummi":"query/1","table":"p","params":[{params}],"root":{root}}}"#)
    };
    let int = |v: i32| move |a: &mut Args| a.set(0, Value::I32(v)).unwrap();
    // Each query, how its values are set, and its route when the test fixes it.
    type Case = (String, Box<dyn Fn(&mut Args)>, &'static str);
    let cases: Vec<Case> = vec![
        // The whole table, which `ix_ab` covers whole.
        (q("", r#"{"op":"scan"}"#), Box::new(|_: &mut Args| {}), ""),
        // The row count of count(*).
        (
            q(
                "",
                r#"{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}"#,
            ),
            Box::new(|_: &mut Args| {}),
            "row count",
        ),
        // A lookup by the primary key.
        (
            q(
                r#"{"type":"i64"}"#,
                r#"{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}"#,
            ),
            Box::new(|a: &mut Args| a.set(0, Value::I64(42)).unwrap()),
            "lookup",
        ),
        // A range of the primary key.
        (
            q(
                r#"{"type":"i64"}"#,
                r#"{"op":"filter","predicate":{"op":"lt","col":"id","value":{"param":0}},"input":{"op":"scan"}}"#,
            ),
            Box::new(|a: &mut Args| a.set(0, Value::I64(10)).unwrap()),
            "stages over primary key",
        ),
        // A covering index.
        (
            q(
                r#"{"type":"i32"}"#,
                r#"{"op":"project","columns":["a","b","c"],"input":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
            ),
            Box::new(int(5)),
            "",
        ),
        // An index and its lookups.
        (
            q(
                r#"{"type":"i32"}"#,
                r#"{"op":"filter","predicate":{"op":"eq","col":"b","value":{"param":0}},"input":{"op":"scan"}}"#,
            ),
            Box::new(int(5)),
            "",
        ),
        // A union of two indexes.
        (
            q(
                r#"{"type":"i32"},{"type":"i32"}"#,
                r#"{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}"#,
            ),
            Box::new(|a: &mut Args| {
                a.set(0, Value::I32(5)).unwrap();
                a.set(1, Value::I32(9)).unwrap();
            }),
            "",
        ),
        // An order an index gives, under a limit.
        (
            q(
                r#"{"type":"u64"}"#,
                r#"{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"b"},{"col":"id"}],"input":{"op":"scan"}}}"#,
            ),
            Box::new(|a: &mut Args| a.set(0, Value::U64(5)).unwrap()),
            "",
        ),
        // A sort with a limit, without an index for it.
        (
            q(
                r#"{"type":"u64"}"#,
                r#"{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"c","desc":true},{"col":"id"}],"input":{"op":"scan"}}}"#,
            ),
            Box::new(|a: &mut Args| a.set(0, Value::U64(5)).unwrap()),
            "",
        ),
    ];
    let mut routes = Vec::new();
    for (query, set, expected) in &cases {
        let route = explained_route(&store, query, set);
        if !expected.is_empty() {
            assert_eq!(route, *expected, "{query}");
        }
        routes.push(route);
    }
    // The keyed paths are reached: an index, its lookups and a key union.
    assert!(
        routes.iter().any(|r| r.contains("index ix_ab")),
        "{routes:?}"
    );
    assert!(routes.iter().any(|r| r.contains("key union")), "{routes:?}");
    assert!(
        routes.iter().any(|r| r.contains("index ix_b")),
        "{routes:?}"
    );
}

/// The pointers of the operators of the plan `plan`, a `plan/1` document, in preorder, under `/plan`.
fn preorder_pointers(plan: &str) -> Vec<String> {
    fn walk(op: &Json, at: String, out: &mut Vec<String>) {
        out.push(at.clone());
        if let Some(input) = op.get("input") {
            walk(input, format!("{at}/input"), out);
        }
        for (i, input) in (op
            .get("inputs")
            .and_then(Json::as_array)
            .into_iter()
            .flatten())
        .enumerate()
        {
            walk(input, format!("{at}/inputs/{i}"), out);
        }
    }
    let plan: Json = serde_json::from_str(plan).unwrap();
    let mut out = Vec::new();
    walk(&plan["root"], "/plan/root".to_owned(), &mut out);
    out
}

/// A query's union keeps the shape of its explanation (T5 review, R3-explain-union-extra-wrappers): one entry per
/// operator of its plan, in preorder, with the scans under the key set measured as they read; the measures a recorded
/// execution of the query takes for the inputs of its union do not reach the explanation. And the record of the same
/// query executed through its cursor has the rows and completion of each operator its explanation shows (AC-PE15).
#[test]
fn a_union_explains_one_entry_per_operator_and_records_what_its_explanation_shows() {
    use std::sync::Mutex;
    type Operators = Vec<(String, u64, bool)>;
    let seen: Arc<Mutex<Vec<Operators>>> = Arc::default();
    let kept = Arc::clone(&seen);
    let sink = krummi_query::ExecutionSink::new(move |record| {
        let nodes = (record.nodes.iter())
            .map(|n| (n.node.clone(), n.rows, n.completed))
            .collect();
        kept.lock().unwrap().push(nodes);
    });
    let store = paths_store_with(&StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    });
    let read = store.read().unwrap();
    let union = r#"{"krummi":"query/1","table":"p","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, union).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(5)).unwrap();
    args.set(1, Value::I32(9)).unwrap();
    let options = ExecuteOptions::default();
    let explained = statement
        .explain(&read, Explain::Executed(&args, &options))
        .unwrap();
    let plan = krummi_query::write_plan(&explained.plan);
    assert!(plan.contains(r#""op":"key_union""#), "{plan}");
    let pointers: Vec<&str> = explained
        .diagnostics
        .nodes
        .iter()
        .map(|n| n.node.as_str())
        .collect();
    assert_eq!(pointers, preorder_pointers(&plan), "{plan}");
    let shown: Vec<(String, u64, bool)> = (explained.diagnostics.nodes.iter())
        .map(|n| {
            let m = n.measured.unwrap();
            (n.node.replacen("/plan", "", 1), m.rows, m.completed)
        })
        .collect();
    // The two scans under the key set read their entries: 20 rows of `a = 5` and 14 of `b = 9`, to their end.
    let scans: Vec<(u64, bool)> = (shown.iter())
        .filter(|(node, ..)| node.contains("/inputs/"))
        .map(|(_, rows, completed)| (*rows, *completed))
        .collect();
    assert_eq!(scans, [(20, true), (14, true)], "{shown:?}");
    let explained_record = seen.lock().unwrap().remove(0);
    assert_eq!(explained_record, shown);

    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(rows(&mut cursor).len(), 34);
    let executed = seen.lock().unwrap().remove(0);
    assert_eq!(executed, shown);
}

/// PE27, AC-PE1: Krummi does not write an explanation it could not read back. A plan of 127 nested JSON containers (124
/// operators: 123 `project` over a `table_scan`), prepared with `depth` at 128, runs, and explaining it fails with
/// `too_deep` the three ways, without executing anything: the usage counters do not move and the store's execution
/// sink gets no record. A query statement at the ceiling fails alike, at the first value of its plan past it. The plan
/// of 126 is explained the three ways, and each explanation stays within the ceiling.
#[test]
fn pe27_an_explanation_past_the_json_nesting_ceiling_fails_with_too_deep() {
    let records = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&records);
    let sink = krummi_query::ExecutionSink::new(move |_| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let store = support::documents::plans_fixture_with(&StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    });
    let recorded = || records.load(std::sync::atomic::Ordering::SeqCst);
    let deep = PrepareLimits {
        depth: Some(128),
        ..PrepareLimits::default()
    };
    let nested = |projects: usize| {
        let scan = r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}"#;
        let root = (0..projects).fold(scan.to_owned(), |input, _| {
            format!(r#"{{"op":"project","columns":["id"],"input":{input}}}"#)
        });
        plan_doc(&store, &["id"], &[], "[]", &root)
    };
    let options = ExecuteOptions::default();
    let read = store.read().unwrap();
    let scan = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"c","params":[],"root":{"op":"scan"}}"#,
    )
    .unwrap();
    let all = rows(&mut scan.execute(&read, &scan.args(), &options).unwrap()).len();
    // Explaining `statement` the three ways fails with `too_deep` at a path that starts with `at`, and executes nothing.
    let refused = |statement: &Statement, at: &str| {
        let args = statement.args();
        for how in [
            Explain::WithoutValues,
            Explain::WithValues(&args),
            Explain::Executed(&args, &options),
        ] {
            let (usage, records) = (store.usage().unwrap(), recorded());
            let error = krummi_query::explain(&read, statement, how).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}");
            let q = error.query().unwrap();
            assert_eq!(q.code, Some(DocumentCode::TooDeep), "{error}");
            assert!(
                q.path.as_deref().is_some_and(|p| p.starts_with(at)),
                "{error}"
            );
            assert_eq!(store.usage().unwrap(), usage, "nothing was read");
            assert_eq!(recorded(), records, "no execution was recorded");
        }
    };

    let at_ceiling = krummi_query::prepare_with(&read, nested(123), &deep).unwrap();
    let before = recorded();
    let mut cursor = at_ceiling
        .execute(&read, &at_ceiling.args(), &options)
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), all);
    drop(cursor);
    assert_eq!(recorded(), before + 1, "the sink records executions");
    refused(&at_ceiling, "/plan/root/input/input/");

    // A query statement at the ceiling: a filter whose predicate alternates 62 levels of `and` and `or`, which do not
    // flatten (a double `not` would cancel out), 127 containers. The explanation writes its plan first, under `plan`.
    let predicate = (0..62).fold(r#"{"op":"is_null","col":"id"}"#.to_owned(), |arg, level| {
        let op = if level % 2 == 0 { "and" } else { "or" };
        format!(r#"{{"op":"{op}","args":[{{"op":"is_null","col":"name"}},{arg}]}}"#)
    });
    let query = format!(
        r#"{{"krummi":"query/1","table":"c","params":[],"root":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
    );
    let at_ceiling = krummi_query::prepare_with(&read, &query, &deep).unwrap();
    refused(&at_ceiling, "/plan/root/predicate/args/1/args/1/");

    // The plan of 126 is explained the three ways, and each explanation stays within the ceiling: a JSON reader with the
    // ceiling of 128 reads it. Like its plan (PE9), it may pass the default budgets that rewriting reads it with.
    let below = krummi_query::prepare_with(&read, nested(122), &deep).unwrap();
    let args = below.args();
    for how in [
        Explain::WithoutValues,
        Explain::WithValues(&args),
        Explain::Executed(&args, &options),
    ] {
        let doc = krummi_query::explain(&read, &below, how).unwrap();
        serde_json::from_str::<Json>(&doc).unwrap();
    }
}
