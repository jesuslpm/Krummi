//! AC-TJ16 of the text and JSON conditions PRD (TJ24): the documents of the 17.3 tests, stored inside containers over
//! 256 bytes, which carry the navigation index D1, give the same results when a query extracts, filters, compares,
//! quantifies, sorts, aggregates and projects them as the same documents stored small, without the index; and the
//! entries a multi-entry index computes from them are the same.

mod support;

use krummi::table::json::{Json, JsonRead, JsonStep, normalize};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, ElementKey, IndexDefinition, IndexElements, IndexMode, Schema, Store,
    StoreOptions, TableMode,
};
use krummi_query::ExecuteOptions;
use support::documents::plan_refs_of;
use support::{rows, rows_text};

/// The documents of the extraction, quantifier and multi-entry tests of 17.3.
const DOCS: [&str; 22] = [
    r#"{"a":1,"s":"Ana","d":"2024-05-06","ts":"2024-01-02T03:04:05+01:00","b":true,"arr":[10,{"x":"y"}],"z":null}"#,
    r#"{"a":1.0,"s":"ana","b":false,"arr":[],"z":1}"#,
    r#"{"a":1e0,"s":"Bob","arr":"no"}"#,
    r#"{"a":"1","s":2}"#,
    "null",
    "[1,2]",
    r#"{"a":2.5,"s":"ANA","d":"2024-13-01"}"#,
    "5",
    r#"{"a":1,"b":2}"#,
    r#"{"b":2,"a":1.0}"#,
    r#"{"k":[1,{"x":"é"}]}"#,
    r#""1""#,
    "10e-1",
    r#"{"lines":[{"p":"A","c":2},{"p":"B","c":9}],"tags":["x","y"]}"#,
    r#"{"lines":[{"p":"A","c":9}],"tags":[]}"#,
    r#"{"lines":[],"tags":["x"]}"#,
    r#"{"lines":[{"p":"A"},{"p":"B","c":1}]}"#,
    r#"{"lines":"no"}"#,
    "{}",
    r#"{"lines":[{"p":"A","c":7,"sub":[1,2,3]},{"p":"C","c":1,"sub":[]}]}"#,
    r#"{"lines":[{"p":"A","c":2},{"p":"b","c":9},{"p":"a","c":2}]}"#,
    r#"{"lines":[{"p":"C","c":5},7]}"#,
];

/// An array of 30 objects, about 1 KiB: a container over the threshold.
fn padding() -> String {
    let items: Vec<String> = (0..30)
        .map(|i| format!(r#"{{"x":{i},"y":"sku-{i:04}"}}"#))
        .collect();
    format!("[{}]", items.join(","))
}

/// The document of `doc` in the table `s`, small, with no index: `doc` at `["v","w"]`.
fn small(doc: &str) -> String {
    format!(r#"{{"v":{{"w":{doc}}}}}"#)
}

/// The document of `doc` in the table `b`, with the index: `doc` at `["v","w"]` too, past an array over the threshold
/// in the root and another in `v`, and before the root's last member `z`, the row's id.
fn large(doc: &str, id: usize) -> String {
    let pad = padding();
    format!(r#"{{"l":{pad},"v":{{"p":{pad},"w":{doc}}},"z":{id}}}"#)
}

fn name(step: &str) -> JsonStep {
    JsonStep::Name(step.to_owned())
}

/// A store with the tables `s` and `b` of `id i64 key, doc json`, holding [`DOCS`] as [`small`] and [`large`]
/// documents, each with a multi-entry index `m` of the property `p` of the elements of `["v","w","lines"]`.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    for table in ["s", "b"] {
        let t = write
            .open_table_with(table, TableMode::CreateNew(&schema))
            .unwrap();
        let index = IndexDefinition::new("m", vec![]).with_elements(IndexElements::new(
            "doc",
            vec![name("v"), name("w"), name("lines")],
            vec![ElementKey::new(
                vec![name("p")],
                JsonRead::String(Collation::Binary),
            )],
        ));
        write
            .create_index(&t, &index, IndexMode::CreateNew)
            .unwrap();
        for (id, doc) in DOCS.iter().enumerate() {
            let doc = if table == "s" {
                small(doc)
            } else {
                large(doc, id)
            };
            let row = [
                ("id", Value::I64(id as i64)),
                ("doc", Value::Json(Json::new(doc))),
            ];
            write.insert_row(&t, &row).unwrap();
        }
    }
    write.commit().unwrap();
    store
}

/// The rows, in Krummi's form, of the `query/1.1` of `table` whose root is `root` (with `{table}` replaced), with
/// `params` and `args`.
fn run(store: &Store, table: &str, params: &str, root: &str, args: &str) -> String {
    let root = root.replace("{table}", table);
    let doc = format!(
        r#"{{"krummi":"execution/1.2","statement":{{"krummi":"query/1.1","table":"{table}","params":[{params}],"root":{root}}},"args":{args}}}"#
    );
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, &doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    rows_text(&rows(&mut cursor))
}

/// The ids, in Krummi's form, of the rows of a filter by `predicate`.
fn filtered(predicate: &str) -> String {
    format!(
        r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
    )
}

const W: &str = r#""v","w""#;

#[test]
fn ac_tj16_queries_give_the_same_results_through_the_index() {
    let store = store();
    let projected = format!(
        r#"{{"op":"project","columns":["id",{{"col":"doc","path":[{W},"a"],"read":{{"type":"i64"}},"as":"i"}},{{"col":"doc","path":[{W},"a"],"read":{{"type":"f64"}},"as":"f"}},{{"col":"doc","path":[{W},"a"],"read":{{"type":"decimal","precision":5,"scale":2}},"as":"m"}},{{"col":"doc","path":[{W},"s"],"read":{{"type":"string"}},"as":"s"}},{{"col":"doc","path":[{W},"b"],"read":{{"type":"bool"}},"as":"b"}},{{"col":"doc","path":[{W},"d"],"read":{{"type":"date"}},"as":"d"}},{{"col":"doc","path":[{W},"ts"],"read":{{"type":"timestamp"}},"as":"ts"}},{{"col":"doc","path":[{W},"arr",1,"x"],"as":"x"}},{{"col":"doc","path":[{W},"arr",0],"read":{{"type":"u64"}},"as":"u"}},{{"col":"doc","path":[{W}],"as":"w"}},{{"col":"doc","path":[{W},0],"as":"first"}},{{"col":"doc","path":[{W},"lines",1],"as":"line"}},{{"col":"doc","path":[{W},"nope"],"as":"nope"}}],"input":{{"op":"scan"}}}}"#
    );
    let sorted = format!(
        r#"{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"doc","path":[{W},"s"],"read":{{"type":"string","collation":"ci"}},"nulls":"last"}},{{"col":"id"}}],"input":{{"op":"scan"}}}}}}"#
    );
    let aggregated = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"count","col":"doc","path":[{W},"a"],"as":"c"}},{{"fn":"sum","col":"doc","path":[{W},"a"],"read":{{"type":"i64"}},"as":"t"}},{{"fn":"min","col":"doc","path":[{W},"s"],"read":{{"type":"string"}},"as":"lo"}},{{"fn":"max","col":"doc","path":[{W},"s"],"read":{{"type":"string"}},"as":"hi"}}],"input":{{"op":"scan"}}}}"#
    );
    let i64 = r#"{"type":"i64"}"#;
    let json = r#"{"type":"json"}"#;
    let string = r#"{"type":"string"}"#;
    let queries: Vec<(String, &str, &str)> = vec![
        (projected, "", "[]"),
        (sorted, "", "[]"),
        (aggregated, "", "[]"),
        (
            filtered(&format!(
                r#"{{"op":"eq","col":"doc","path":[{W},"a"],"read":{{"type":"i64"}},"value":{{"param":0}}}}"#
            )),
            i64,
            r#"["1"]"#,
        ),
        (
            filtered(&format!(
                r#"{{"op":"like","col":"doc","path":[{W},"s"],"read":{{"type":"string","collation":"ci"}},"value":{{"param":0}}}}"#
            )),
            string,
            r#"["an%"]"#,
        ),
        (
            filtered(&format!(
                r#"{{"op":"exists","col":"doc","path":[{W},"z"]}}"#
            )),
            "",
            "[]",
        ),
        (
            filtered(&format!(
                r#"{{"op":"is_null","col":"doc","path":[{W},"z"]}}"#
            )),
            "",
            "[]",
        ),
        (
            filtered(&format!(
                r#"{{"op":"eq","col":"doc","path":[{W}],"value":{{"param":0}}}}"#
            )),
            json,
            r#"[{"a":1,"b":2}]"#,
        ),
        (
            filtered(&format!(
                r#"{{"op":"in","col":"doc","path":[{W}],"values":{{"param":0}}}}"#
            )),
            r#"{"type":"list","element":{"type":"json"}}"#,
            r#"[[[2,1],"1",1.00,{"a":1.0,"b":2}]]"#,
        ),
        (
            filtered(&format!(
                r#"{{"op":"any","col":"doc","path":[{W},"lines"],"where":{{"op":"eq","elem":["p"],"read":{{"type":"string"}},"value":{{"param":0}}}}}}"#
            )),
            string,
            r#"["A"]"#,
        ),
        (
            filtered(&format!(
                r#"{{"op":"all","col":"doc","path":[{W},"lines"],"where":{{"op":"gt","elem":["c"],"read":{{"type":"i64"}},"value":{{"param":0}}}}}}"#
            )),
            i64,
            r#"["1"]"#,
        ),
    ];
    for (root, params, args) in &queries {
        let small = run(&store, "s", params, root, args);
        assert_eq!(run(&store, "b", params, root, args), small, "{root}");
        assert_ne!(small, "[]", "{root}");
    }
    // The same entries in the multi-entry index, computed through the index in `b`, read in its order.
    let entries = |table: &str| {
        let refs = plan_refs_of(&store, table, &["doc", "id"], &["m"]);
        let plan = format!(
            r#"{{"krummi":"plan/1.1","refs":{refs},"params":[],"root":{{"op":"index_scan","index":"m","ranges":[{{}}],"dir":"forward","cols":["id"]}}}}"#
        );
        let doc = format!(r#"{{"krummi":"execution/1.2","statement":{plan},"args":[]}}"#);
        let read = store.read().unwrap();
        let mut cursor = krummi_query::execute(&read, &doc, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{doc}: {e}"));
        rows_text(&rows(&mut cursor))
    };
    assert_eq!(entries("b"), entries("s"));
    assert!(entries("s").len() > 20, "{}", entries("s"));
}

/// The large documents carry the index (the TJ22 hook) and the small ones do not; the whole document projects as its
/// normalized text, without the index; and paths into and past the large arrays read what the text holds.
#[test]
fn ac_tj16_the_large_documents_carry_the_index_and_project_their_text() {
    let store = store();
    let read = store.read().unwrap();
    for (table, indexed) in [("s", false), ("b", true)] {
        let t = read.open_table(table).unwrap();
        for row in read.range_rows(&t, &[], ..).unwrap() {
            let row = row.unwrap();
            assert_eq!(
                row.json(1).unwrap().has_navigation_index(),
                indexed,
                "{table}"
            );
        }
    }
    let root = r#"{"op":"project","columns":["doc",{"col":"doc","path":["z"],"read":{"type":"i64"},"as":"z"},{"col":"doc","path":["l",29,"x"],"read":{"type":"i64"},"as":"x"},{"col":"doc","path":["v","p",3,"y"],"as":"y"}],"input":{"op":"scan"}}"#;
    let expected: Vec<String> = (DOCS.iter().enumerate())
        .map(|(id, doc)| {
            let text = normalize(large(doc, id).as_bytes()).unwrap();
            format!(r#"[{text},"{id}","29","sku-0003"]"#)
        })
        .collect();
    assert_eq!(
        run(&store, "b", "", root, "[]"),
        format!("[{}]", expected.join(","))
    );
}
