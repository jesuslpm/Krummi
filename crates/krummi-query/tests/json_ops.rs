//! The extractions of JSON columns in the queries (TJ5–TJ10, TJ12, TJ13, TJ14, TJ18 and TJ19 of the text and JSON
//! conditions PRD): AC-TJ3 (each `read`, filtered, projected, sorted and aggregated, and read typed from the cursor),
//! AC-TJ4 (`exists` and `is_null`), AC-TJ5 (`json` parameters and equality by meaning), AC-TJ7 (their normalized form),
//! AC-TJ8 (their errors) and AC-TJ14 (the versions of the documents that have them), the fluent API that writes them
//! (TJ1), and the queries PRD's AC-CS10 (values that borrow the stored document) and AC-CS14 (validation and bounded
//! execution) repeated with extractions.

mod support;

use std::borrow::Cow;

use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ErrorKind, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::fluent::{
    Column as Projected, Constant, asc, avg, col, count, count_rows, desc, max, min, sum, table,
};
use krummi_query::{DocumentKind, ExecuteOptions, JsonDocument, Text, json_schema};
use support::{member, rows, schema::valid};

/// The documents of the table `d`, by `id`; `None` is a null column.
const DOCS: [Option<&str>; 9] = [
    Some(
        r#"{"a":1,"s":"Ana","d":"2024-05-06","ts":"2024-01-02T03:04:05+01:00","b":true,"arr":[10,{"x":"y"}],"z":null}"#,
    ),
    Some(r#"{"a":1.0,"s":"ana","b":false,"arr":[],"z":1}"#),
    Some(r#"{"a":1e0,"s":"Bob","arr":"no"}"#),
    Some(r#"{"a":"1","s":2}"#),
    Some("null"),
    None,
    Some("[1,2]"),
    Some(r#"{"a":2.5,"s":"ANA","d":"2024-13-01"}"#),
    Some("5"),
];

/// The documents of the table `j`, to compare by meaning (TJ9).
const MEANINGS: [Option<&str>; 15] = [
    Some(r#"{"a":1,"b":2}"#),
    Some(r#"{"b":2,"a":1.0}"#),
    Some(r#"{"a":1,"b":3}"#),
    Some("[1,2]"),
    Some("[2,1]"),
    Some(r#""1""#),
    Some("1"),
    Some("10e-1"),
    Some(r#""A""#),
    Some(r#""A""#),
    Some("-0"),
    Some("0"),
    Some(r#"{"k":[1,{"x":"é"}]}"#),
    Some(r#"{"k":[1.0,{"x":"é"}]}"#),
    None,
];

/// A store with `d (id i64 key, doc json, n i32)` holding [`DOCS`] and `j (id i64 key, doc json, n i32)` holding
/// [`MEANINGS`]; `n` is the id.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I32),
        ],
        &["id"],
    );
    for (name, docs) in [("d", &DOCS[..]), ("j", &MEANINGS[..])] {
        let t = write
            .open_table_with(name, TableMode::CreateNew(&schema))
            .unwrap();
        for (id, doc) in docs.iter().enumerate() {
            let doc = doc.map_or(Value::Null, |d| Value::Json(Json::new(d)));
            let row = [
                ("id", Value::I64(id as i64)),
                ("doc", doc),
                ("n", Value::I32(id as i32)),
            ];
            write.insert_row(&t, &row).unwrap();
        }
    }
    write.commit().unwrap();
    store
}

/// A `query/1.1` of `table` with the declarations `params`, the filter `predicate` and `columns` projected.
fn query(table: &str, params: &str, predicate: &str, columns: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"{table}","params":[{params}],"root":{{"op":"project","columns":{columns},"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// An `execution/1.2` of `statement` with `args`.
fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
}

/// The rows the document `doc` gives, each in Krummi's form, in their order.
fn texts(store: &Store, doc: &str) -> Vec<String> {
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    (rows(&mut cursor).iter())
        .map(|r| {
            let values: Vec<String> = r.iter().map(krummi_query::value_text).collect();
            format!("[{}]", values.join(","))
        })
        .collect()
}

/// The ids of the rows `predicate` keeps, over `table`, with `params` and `args`, ascending.
fn ids(store: &Store, table: &str, params: &str, predicate: &str, args: &str) -> Vec<i64> {
    let doc = execution(&query(table, params, predicate, r#"["id"]"#), args);
    let mut out: Vec<i64> = (texts(store, &doc).iter())
        .map(|t| t.trim_matches(['[', ']', '"']).parse().unwrap())
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn ac_tj3_each_read_projects_the_values_of_js7_and_null_where_tj6_says() {
    let store = store();
    let columns = r#"["id",{"col":"doc","path":["a"],"read":{"type":"i64"},"as":"a_i64"},{"col":"doc","path":["a"],"read":{"type":"f64"},"as":"a_f64"},{"col":"doc","path":["a"],"read":{"type":"decimal","precision":5,"scale":2},"as":"a_dec"},{"col":"doc","path":["s"],"read":{"type":"string"},"as":"s"},{"col":"doc","path":["b"],"read":{"type":"bool"},"as":"b"},{"col":"doc","path":["d"],"read":{"type":"date"},"as":"d"},{"col":"doc","path":["ts"],"read":{"type":"timestamp"},"as":"ts"},{"col":"doc","path":["arr",1,"x"],"as":"x"},{"col":"doc","path":["arr",0],"read":{"type":"u64"},"as":"u"},{"col":"doc","read":{"type":"i64"},"as":"whole"},{"col":"doc","path":[0],"as":"first"}]"#;
    let statement = format!(
        r#"{{"krummi":"query/1.1","table":"d","params":[],"root":{{"op":"project","columns":{columns},"input":{{"op":"sort","keys":[{{"col":"id"}}],"input":{{"op":"scan"}}}}}}}}"#
    );
    assert_eq!(
        texts(&store, &execution(&statement, "[]")),
        [
            r#"["0","1",1.0,"1.00","Ana",true,"2024-05-06","2024-01-02T02:04:05.000000Z","y","10",null,null]"#,
            r#"["1","1",1.0,"1.00","ana",false,null,null,null,null,null,null]"#,
            r#"["2","1",1.0,"1.00","Bob",null,null,null,null,null,null,null]"#,
            r#"["3",null,null,null,null,null,null,null,null,null,null,null]"#,
            r#"["4",null,null,null,null,null,null,null,null,null,null,null]"#,
            r#"["5",null,null,null,null,null,null,null,null,null,null,null]"#,
            r#"["6",null,null,null,null,null,null,null,null,null,null,1]"#,
            r#"["7",null,2.5,"2.50","ANA",null,null,null,null,null,null,null]"#,
            r#"["8",null,null,null,null,null,null,null,null,null,"5",null]"#,
        ]
    );
    // The result columns: named `as`, of the type of their read or json, always nullable.
    let read = store.read().unwrap();
    let prepared = krummi_query::prepare(&read, &statement).unwrap();
    let described: Vec<(String, ColumnType, bool, Option<Collation>)> = (prepared.columns())
        .into_iter()
        .map(|c| (c.name, c.ty, c.nullable, c.collation))
        .collect();
    assert_eq!(described[1], ("a_i64".into(), ColumnType::I64, true, None));
    assert_eq!(
        described[4],
        (
            "s".into(),
            ColumnType::String,
            true,
            Some(Collation::Binary)
        )
    );
    assert_eq!(described[8], ("x".into(), ColumnType::Json, true, None));
    // The cursor reads each one typed: a read as its type, an extraction without read as JSON.
    let mut cursor = prepared
        .execute(&read, &prepared.args(), &ExecuteOptions::default())
        .unwrap();
    let row = cursor.next().unwrap().unwrap();
    assert_eq!(row.get::<Option<i64>>(1).unwrap(), Some(1));
    assert_eq!(row.get::<Option<f64>>(2).unwrap(), Some(1.0));
    assert_eq!(row.get::<Option<Text>>(4).unwrap().as_deref(), Some("Ana"));
    assert_eq!(row.get::<Option<bool>>(5).unwrap(), Some(true));
    let x = row.get::<Option<JsonDocument>>(8).unwrap().unwrap();
    assert_eq!(x.text(), Some(r#""y""#));
    assert_eq!(row.get::<Option<u64>>(9).unwrap(), Some(10));
}

#[test]
fn ac_tj3_extractions_filter_sort_and_aggregate_without_errors() {
    let store = store();
    let i64_param = r#"{"type":"i64"}"#;
    let a_is = r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#;
    assert_eq!(ids(&store, "d", i64_param, a_is, r#"["1"]"#), [0, 1, 2]);
    let a_over =
        r#"{"op":"gt","col":"doc","path":["a"],"read":{"type":"f64"},"value":{"param":0}}"#;
    assert_eq!(ids(&store, "d", r#"{"type":"f64"}"#, a_over, "[2]"), [7]);
    let s_like = r#"{"op":"like","col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"value":{"param":0}}"#;
    assert_eq!(
        ids(&store, "d", r#"{"type":"string"}"#, s_like, r#"["an_"]"#),
        [0, 1, 7]
    );
    // Sorted by an extraction that is not projected, `ci`, nulls last, then by id.
    let sorted = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"project","columns":["id"],"input":{"op":"sort","keys":[{"col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"nulls":"last"},{"col":"id"}],"input":{"op":"scan"}}}}"#;
    assert_eq!(
        texts(&store, &execution(sorted, "[]")).join(""),
        r#"["0"]["1"]["7"]["2"]["3"]["4"]["5"]["6"]["8"]"#
    );
    let aggregates = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","col":"doc","path":["a"],"as":"c"},{"fn":"sum","col":"doc","path":["a"],"read":{"type":"i64"},"as":"total"},{"fn":"min","col":"doc","path":["s"],"read":{"type":"string"},"as":"low"},{"fn":"max","col":"doc","path":["s"],"read":{"type":"string"},"as":"high"},{"fn":"avg","col":"doc","path":["a"],"read":{"type":"f64"},"as":"mean"}],"input":{"op":"scan"}}}"#;
    assert_eq!(
        texts(&store, &execution(aggregates, "[]")),
        [r#"["5","3","ANA","ana",1.375]"#]
    );
}

#[test]
fn ac_tj4_exists_and_is_null_tell_json_null_from_absence_and_are_never_unknown() {
    let store = store();
    let exists = r#"{"op":"exists","col":"doc","path":["z"]}"#;
    assert_eq!(ids(&store, "d", "", exists, "[]"), [0, 1]);
    let not_exists = format!(r#"{{"op":"not","arg":{exists}}}"#);
    assert_eq!(
        ids(&store, "d", "", &not_exists, "[]"),
        [2, 3, 4, 5, 6, 7, 8]
    );
    let is_null = r#"{"op":"is_null","col":"doc","path":["z"]}"#;
    assert_eq!(
        ids(&store, "d", "", is_null, "[]"),
        [0, 2, 3, 4, 5, 6, 7, 8]
    );
    // JSON's `null` at the path: both true.
    let both = format!(r#"{{"op":"and","args":[{exists},{is_null}]}}"#);
    assert_eq!(ids(&store, "d", "", &both, "[]"), [0]);
    // A stored `null` document is not a null column (CU8); its paths are not there.
    let whole = r#"{"op":"is_null","col":"doc"}"#;
    assert_eq!(ids(&store, "d", "", whole, "[]"), [5]);
    let positions = r#"{"op":"exists","col":"doc","path":[1]}"#;
    assert_eq!(ids(&store, "d", "", positions, "[]"), [6]);
}

#[test]
fn ac_tj5_json_parameters_match_by_meaning_and_not_by_text() {
    let store = store();
    let json = r#"{"type":"json"}"#;
    let eq = r#"{"op":"eq","col":"doc","value":{"param":0}}"#;
    let cases: [(&str, &[i64]); 8] = [
        (r#"[{"b":2,"a":1}]"#, &[0, 1]),
        ("[[1,2]]", &[3]),
        ("[1]", &[6, 7]),
        (r#"["1"]"#, &[5]),
        (r#"["A"]"#, &[8, 9]),
        ("[0]", &[10, 11]),
        (r#"[{"k":[1e0,{"x":"é"}]}]"#, &[12, 13]),
        ("[null]", &[]),
    ];
    for (args, expected) in cases {
        assert_eq!(ids(&store, "j", json, eq, args), expected, "{args}");
    }
    let list = r#"{"type":"list","element":{"type":"json"}}"#;
    let is_in = r#"{"op":"in","col":"doc","values":{"param":0}}"#;
    assert_eq!(
        ids(
            &store,
            "j",
            list,
            is_in,
            r#"[[[2,1],"A",1.00,{"a":1.0,"b":2},1,1e0]]"#
        ),
        [0, 1, 4, 6, 7, 8, 9]
    );
    // An extraction without read is JSON too.
    let at_a = r#"{"op":"eq","col":"doc","path":["a"],"value":{"param":0}}"#;
    assert_eq!(ids(&store, "j", json, at_a, "[1.0]"), [0, 1, 2]);
    // A parameter's value is read by the rules of documents: a repeated member is `duplicate_member`.
    let read = store.read().unwrap();
    let doc = execution(&query("j", json, eq, r#"["id"]"#), r#"[{"a":1,"a":2}]"#);
    let error = krummi_query::execute(&read, &doc, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::DuplicateMember));
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/args/0"));
    // Krummi writes it in its normalized text, without spaces.
    let spaced = execution(
        &query("j", json, eq, r#"["id"]"#),
        r#"[ { "b" : 2 , "a" : 1.0 } ]"#,
    );
    let rewritten = krummi_query::rewrite(&spaced).unwrap();
    assert_eq!(member(&rewritten, "args"), Some(r#"[{"b":2,"a":1.0}]"#));
}

/// TJ10 and CU5: JSON's `null` is the parameter's null, and the elements of a list are never null, so a list of `json`
/// with JSON's `null` fails with invalid value when it is set, as one with a null does, and never reaches an execution.
/// (Found by AC-CS1 with the constructs of 17.3: such a list panicked when the execution sorted it.)
#[test]
fn tj10_a_json_null_in_a_list_fails_as_a_null_element() {
    let store = store();
    let read = store.read().unwrap();
    let list = r#"{"type":"list","element":{"type":"json"}}"#;
    let is_in = r#"{"op":"in","col":"doc","values":{"param":0}}"#;
    let doc = query("j", list, is_in, r#"["id"]"#);
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    for null in [Value::Null, Value::Json(Json::new("null"))] {
        let mut args = statement.args();
        let error = args
            .set_list(0, Some(vec![Value::Json(Json::new("1")), null]))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
        assert_eq!(error.query().unwrap().found, Some(Detail::text("null")));
    }
    // An execution document fails the same way.
    let execution = execution(&doc, "[[1,null]]");
    let error = krummi_query::execute(&read, &execution, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
}

/// The error of preparing `doc` over [`store`].
fn prepare_error(doc: &str) -> krummi::Error {
    let store = store();
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc)
        .err()
        .unwrap_or_else(|| panic!("{doc} is valid"))
}

fn assert_invalid(doc: &str, code: C, path: &str, expected: &str, found: &str) {
    let error = prepare_error(doc);
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{doc}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{doc}");
    assert_eq!(q.path.as_deref(), Some(path), "{doc}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{doc}");
    assert_eq!(q.found, Some(Detail::text(found)), "{doc}");
}

/// A query of `d` filtered by `predicate`, with the declarations `params`.
fn filtered(params: &str, predicate: &str) -> String {
    query("d", params, predicate, r#"["id"]"#)
}

/// A query of `d` projecting `columns`.
fn projecting(columns: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"d","params":[],"root":{{"op":"project","columns":{columns},"input":{{"op":"scan"}}}}}}"#
    )
}

#[test]
fn ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found() {
    let at = "/root/input/predicate";
    let i64_param = r#"{"type":"i64"}"#;
    let with_path = |path: &str| {
        filtered(
            i64_param,
            &format!(
                r#"{{"op":"eq","col":"doc","path":{path},"read":{{"type":"i64"}},"value":{{"param":0}}}}"#
            ),
        )
    };
    let step = "a name or a position from 0 to 4294967295";
    for (path, failing, found) in [
        (r#"["a",-1]"#, "/1", "-1"),
        ("[1.0]", "/0", "1.0"),
        ("[1e0]", "/0", "1e0"),
        ("[-0]", "/0", "-0"),
        ("[4294967296]", "/0", "4294967296"),
        ("[true]", "/0", "true"),
    ] {
        assert_invalid(
            &with_path(path),
            C::InvalidPath,
            &format!("{at}/path{failing}"),
            step,
            found,
        );
    }
    assert_invalid(
        &with_path("[]"),
        C::InvalidPath,
        &format!("{at}/path"),
        "1 to 128 steps",
        "0 steps",
    );
    let long = format!("[{}]", vec!["0"; 129].join(","));
    assert_invalid(
        &with_path(&long),
        C::InvalidPath,
        &format!("{at}/path"),
        "1 to 128 steps",
        "129 steps",
    );
    // The largest position is valid.
    let store = store();
    let read = store.read().unwrap();
    assert!(krummi_query::prepare(&read, with_path("[4294967295]")).is_ok());
    assert_invalid(
        &with_path(r#""a""#),
        C::WrongKind,
        &format!("{at}/path"),
        "an array",
        "a string",
    );
    // Misplaced members.
    let read_in_and = filtered(
        "",
        r#"{"op":"and","read":{"type":"i64"},"args":[{"op":"exists","col":"doc","path":["a"]},{"op":"exists","col":"doc","path":["b"]}]}"#,
    );
    let error = prepare_error(&read_in_and);
    assert_eq!(error.query().unwrap().code, Some(C::UnknownMember));
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/input/predicate/read")
    );
    let collation = with_path(r#"["a"]"#).replace(
        r#""read":{"type":"i64"}"#,
        r#""read":{"type":"i64","collation":"ci"}"#,
    );
    assert_invalid(
        &collation,
        C::UnknownMember,
        &format!("{at}/read/collation"),
        "one of type",
        "collation",
    );
    // Missing members.
    assert_invalid(
        &projecting(r#"[{"col":"doc","as":"x"}]"#),
        C::MissingMember,
        "/root/columns/0",
        "path or read",
        "neither",
    );
    assert_invalid(
        &projecting(r#"[{"col":"doc","path":["a"]}]"#),
        C::MissingMember,
        "/root/columns/0",
        "as",
        "no member as",
    );
    assert_invalid(
        &filtered("", r#"{"op":"exists","col":"doc"}"#),
        C::MissingMember,
        at,
        "path",
        "no member path",
    );
    // Types of reads.
    let read_of = |read: &str| {
        filtered(
            "",
            &format!(r#"{{"op":"is_null","col":"doc","path":["a"],"read":{read}}}"#),
        )
    };
    let reads = "a type of a read: string, bool, i64, u64, f64, decimal, date or timestamp";
    assert_invalid(
        &read_of(r#"{"type":"i32"}"#),
        C::InvalidType,
        &format!("{at}/read"),
        reads,
        "i32 is not a type of a read",
    );
    assert_invalid(
        &read_of(r#"{"type":"decimal","precision":40,"scale":2}"#),
        C::InvalidType,
        &format!("{at}/read"),
        reads,
        "decimal(40, 2)",
    );
    assert_invalid(
        &read_of(r#"{"type":"string","collation":"cs"}"#),
        C::InvalidOption,
        &format!("{at}/read/collation"),
        "binary, ci or ci_ai",
        "cs",
    );
    // The type phase.
    assert_invalid(
        &filtered("", r#"{"op":"is_null","col":"n","path":["a"]}"#),
        C::TypeMismatch,
        at,
        "a json column",
        "path on a i32 column",
    );
    assert_invalid(
        &filtered("", r#"{"op":"is_null","col":"n","read":{"type":"i64"}}"#),
        C::TypeMismatch,
        at,
        "a json column",
        "read on a i32 column",
    );
    assert_invalid(
        &filtered(
            "",
            r#"{"op":"exists","col":"doc","path":["a"],"read":{"type":"i64"}}"#,
        ),
        C::TypeMismatch,
        at,
        "exists without read",
        "exists with read",
    );
    let json = r#"{"type":"json"}"#;
    assert_invalid(
        &filtered(
            json,
            r#"{"op":"lt","col":"doc","path":["a"],"value":{"param":0}}"#,
        ),
        C::TypeMismatch,
        at,
        "eq, in or is_null on a json value",
        "lt with a json parameter",
    );
    assert_invalid(
        &filtered(
            i64_param,
            r#"{"op":"eq","col":"doc","path":["a"],"value":{"param":0}}"#,
        ),
        C::TypeMismatch,
        at,
        "a parameter that matches a json column",
        "eq with a i64 parameter",
    );
    assert_invalid(
        &filtered(
            json,
            r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#,
        ),
        C::TypeMismatch,
        at,
        "a parameter that matches a i64 column",
        "eq with a json parameter",
    );
    let sum_text = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"sum","col":"doc","path":["s"],"read":{"type":"string"},"as":"x"}],"input":{"op":"scan"}}}"#;
    assert_eq!(
        prepare_error(sum_text).query().unwrap().code,
        Some(C::TypeMismatch)
    );
    // Repeated names: two sort keys on the same operand, and a repeated `as`.
    let keys = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"sort","keys":[{"col":"doc","path":["a"],"read":{"type":"i64"}},{"col":"doc","path":["a"],"read":{"type":"i64"},"desc":true}],"input":{"op":"scan"}}}"#;
    assert_invalid(
        keys,
        C::DuplicateName,
        "/root/keys/1/col",
        "an operand that no other sort key has",
        "doc",
    );
    // ... the same path with another read is another operand.
    let other = keys.replace(
        r#""read":{"type":"i64"},"desc""#,
        r#""read":{"type":"f64"},"desc""#,
    );
    assert!(krummi_query::prepare(&read, other).is_ok());
    assert_invalid(
        &projecting(r#"["id",{"col":"doc","path":["a"],"as":"id"}]"#),
        C::DuplicateName,
        "/root/columns/1/as",
        "a name no other result column has",
        "id",
    );
}

#[test]
fn ac_tj7_extractions_normalize_by_operand_then_operation_and_write_their_members_in_order() {
    let store = store();
    let read = store.read().unwrap();
    let args = [
        r#"{"op":"exists","col":"doc","path":["z"]}"#,
        r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#,
        r#"{"op":"is_null","col":"doc","path":["a"]}"#,
        r#"{"op":"eq","col":"doc","path":[0],"value":{"param":1}}"#,
        r#"{"op":"not","arg":{"op":"exists","col":"doc","path":["a"]}}"#,
        r#"{"op":"lt","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#,
        r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"string"},"value":{"param":2}}"#,
        r#"{"op":"exists","col":"doc","path":["z"]}"#,
    ];
    let params = r#"{"type":"i64"},{"type":"json"},{"type":"string"}"#;
    let normalized = |args: &[&str]| {
        let doc = filtered(
            params,
            &format!(r#"{{"op":"and","args":[{}]}}"#, args.join(",")),
        );
        let validated = krummi_query::validate(&read, &doc).unwrap();
        member(&validated, "root").unwrap().to_owned()
    };
    let expected = r#"{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"doc","path":[0],"value":{"param":1}},{"op":"is_null","col":"doc","path":["a"]},{"op":"not","arg":{"op":"exists","col":"doc","path":["a"]}},{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}},{"op":"lt","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}},{"op":"eq","col":"doc","path":["a"],"read":{"type":"string","collation":"binary"},"value":{"param":2}},{"op":"exists","col":"doc","path":["z"]}]},"input":{"op":"scan"}}}"#;
    assert_eq!(normalized(&args), expected);
    let mut reversed = args;
    reversed.reverse();
    assert_eq!(normalized(&reversed), expected);
    // Projection, sort keys and aggregates write `col`, `path`, `read` and then their own members.
    let doc = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"project","columns":["id",{"as":"s","read":{"collation":"ci","type":"string"},"path":["s"],"col":"doc"}],"input":{"op":"sort","keys":[{"nulls":"last","desc":true,"read":{"scale":1,"precision":4,"type":"decimal"},"path":["a"],"col":"doc"}],"input":{"op":"scan"}}}}"#;
    assert_eq!(
        krummi_query::rewrite(doc).unwrap(),
        r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"project","columns":["id",{"col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"as":"s"}],"input":{"op":"sort","keys":[{"col":"doc","path":["a"],"read":{"type":"decimal","precision":4,"scale":1},"desc":true,"nulls":"last"}],"input":{"op":"scan"}}}}"#
    );
}

#[test]
fn ac_tj14_a_document_of_an_earlier_version_fails_on_each_extraction_construct() {
    let store = store();
    let read = store.read().unwrap();
    let old = |doc: String| doc.replace("query/1.1", "query/1");
    let fails = |doc: &str, code: C, path: &str| {
        let error = krummi_query::prepare(&read, doc).err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(code), "{doc}");
        assert_eq!(q.path.as_deref(), Some(path), "{doc}");
    };
    let at = "/root/input/predicate";
    let exists = filtered("", r#"{"op":"exists","col":"doc","path":["a"]}"#);
    assert!(krummi_query::prepare(&read, &exists).is_ok());
    fails(&old(exists), C::UnknownOp, &format!("{at}/op"));
    let path = filtered("", r#"{"op":"is_null","col":"doc","path":["a"]}"#);
    fails(&old(path), C::UnknownMember, &format!("{at}/path"));
    let read_member = filtered("", r#"{"op":"is_null","col":"doc","read":{"type":"i64"}}"#);
    fails(&old(read_member), C::UnknownMember, &format!("{at}/read"));
    let item = projecting(r#"[{"col":"doc","path":["a"],"as":"a"}]"#);
    fails(&old(item), C::WrongKind, "/root/columns/0");
    let json = filtered(
        r#"{"type":"json"}"#,
        r#"{"op":"eq","col":"doc","value":{"param":0}}"#,
    );
    let error = krummi_query::prepare(&read, old(json)).err().unwrap();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(C::InvalidType));
    assert_eq!(q.path.as_deref(), Some("/params/0"));
    assert_eq!(q.found, Some(Detail::text("json parameters do not exist")));
    let key = r#"{"krummi":"query/1","table":"d","params":[],"root":{"op":"sort","keys":[{"col":"doc","path":["a"],"read":{"type":"i64"}}],"input":{"op":"scan"}}}"#;
    fails(key, C::UnknownMember, "/root/keys/0/path");
    let aggregate = r#"{"krummi":"query/1","table":"d","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","col":"doc","path":["a"],"as":"c"}],"input":{"op":"scan"}}}"#;
    fails(aggregate, C::UnknownMember, "/root/aggregates/0/path");
}

#[test]
fn ac_tj14_krummi_writes_query_1_1_for_extractions_and_keeps_older_documents() {
    let item = projecting(r#"[{"col":"doc","path":["a"],"as":"a"}]"#);
    assert_eq!(krummi_query::rewrite(&item).unwrap(), item);
    let json = filtered(
        r#"{"type":"json"}"#,
        r#"{"op":"eq","col":"doc","value":{"param":0}}"#,
    );
    assert_eq!(krummi_query::rewrite(&json).unwrap(), json);
    let run = execution(&json, "[[1]]");
    assert_eq!(krummi_query::rewrite(&run).unwrap(), run);
    // A document without the constructs of 17.3 keeps its version and its bytes.
    let plain = projecting(r#"["id"]"#).replace("query/1.1", "query/1");
    assert_eq!(krummi_query::rewrite(&plain).unwrap(), plain);
}

#[test]
fn ac_tj14_the_documents_with_extractions_pass_their_json_schemas() {
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    let query_schema = schema(DocumentKind::Query);
    let predicate = r#"{"op":"and","args":[{"op":"exists","col":"doc","path":["a",0]},{"op":"eq","col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"value":{"param":0}},{"op":"in","col":"doc","values":{"param":1}}]}"#;
    let params = r#"{"type":"string"},{"type":"list","element":{"type":"json"}}"#;
    let columns = r#"["id",{"col":"doc","path":["a"],"read":{"type":"decimal","precision":4,"scale":1},"as":"a"}]"#;
    let doc = query("d", params, predicate, columns);
    assert!(valid(&query_schema, &value(&doc)));
    let run = execution(&doc, r#"["x",[{"a":1},[1,2]]]"#);
    assert!(valid(&schema(DocumentKind::Execution), &value(&run)));
    for bad in [
        doc.replace(r#""path":["a",0]"#, r#""path":[]"#),
        doc.replace(r#""path":["a",0]"#, r#""path":[-1]"#),
        doc.replace(r#","as":"a""#, ""),
        doc.replace(r#""collation":"ci""#, r#""collation":"cs""#),
    ] {
        assert!(!valid(&query_schema, &value(&bad)), "{bad}");
    }
    let store = store();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    assert!(valid(&schema(DocumentKind::Explain), &value(&explained)));
    let plan = member(&explained, "plan").unwrap();
    assert!(valid(&schema(DocumentKind::Plan), &value(plan)));
}

#[test]
fn ac_tj14_plans_project_sort_and_aggregate_extractions_and_top_k_gives_the_json_column_once() {
    let store = store();
    let read = store.read().unwrap();
    // A query with a projected extraction and a top-k over an extraction: its plan, prepared again, gives the same rows.
    let doc = r#"{"krummi":"query/1.1","table":"d","params":[{"type":"u64"}],"root":{"op":"project","columns":["id",{"col":"doc","path":["s"],"read":{"type":"string"},"as":"s"}],"input":{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"doc","path":["a"],"read":{"type":"f64"},"desc":true,"nulls":"last"},{"col":"id"}],"input":{"op":"scan"}}}}}"#;
    let expected = [r#"["7","ANA"]"#, r#"["0","Ana"]"#, r#"["1","ana"]"#];
    assert_eq!(texts(&store, &execution(doc, r#"["3"]"#)), expected);
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    assert!(plan.starts_with(r#"{"krummi":"plan/1.1""#), "{plan}");
    assert_eq!(
        texts(&store, &execution(plan, r#"["3"]"#)),
        expected,
        "{plan}"
    );
    // The same plan with a `top_k`, whose key on an extraction gives the JSON column it comes from, once, for the
    // extraction its `project` reads.
    let top_k = plan
        .replace(
            r#""op":"limit","count":{"param":0},"input":{"op":"sort","keys":"#,
            r#""op":"top_k","keys":"#,
        )
        .replace(
            r#""nulls":"first"}],"input":{"op":"table_scan""#,
            r#""nulls":"first"}],"k":{"param":0},"input":{"op":"table_scan""#,
        );
    let top_k = &top_k[..top_k.len() - 1];
    assert!(top_k.contains(r#""op":"top_k""#), "{top_k}");
    assert_eq!(
        texts(&store, &execution(top_k, r#"["3"]"#)),
        expected,
        "{top_k}"
    );
    let with_doc = top_k.replace(r#""columns":["id","#, r#""columns":["id","doc","#);
    let rows = texts(&store, &execution(&with_doc, r#"["1"]"#));
    assert_eq!(rows, [format!(r#"["7",{},"ANA"]"#, DOCS[7].unwrap())]);
    // A filter on an extraction is a residual filter of upper bound confidence.
    let filtered = filtered(
        r#"{"type":"i64"}"#,
        r#"{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}}"#,
    );
    let statement = krummi_query::prepare(&read, &filtered).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let text = krummi_query::explain_text(&explained).unwrap();
    assert!(text.contains(r#"filter doc["a"]::i64 = $0"#), "{text}");
    assert!(
        explained.contains(r#""confidence":"upper_bound""#),
        "{explained}"
    );
}

#[test]
fn tj14_a_top_k_over_a_projected_extraction_gives_the_projected_column() {
    let store = store();
    let read = store.read().unwrap();
    // The plan of a scan that projects an extraction, with a `top_k` on its plain column above it: that column is new
    // for the `top_k` (TJ14), so it gives it with its type, not the JSON column it comes from.
    let doc = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"project","columns":["id",{"col":"doc","path":["a"],"read":{"type":"i64"},"as":"a"}],"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    let (head, root) = plan.split_once(r#""root":"#).unwrap();
    let head = head.replace(r#""params":[]"#, r#""params":[{"type":"u64"}]"#);
    let root = &root[..root.len() - 1];
    assert!(root.starts_with(r#"{"op":"project""#), "{plan}");
    let top_k = format!(
        r#"{head}"root":{{"op":"top_k","keys":[{{"col":"a","desc":true,"nulls":"last"}}],"k":{{"param":0}},"input":{root}}}}}"#
    );
    let prepared = krummi_query::prepare(&read, &top_k).unwrap();
    let described: Vec<(String, ColumnType, bool)> = (prepared.columns().into_iter())
        .map(|c| (c.name, c.ty, c.nullable))
        .collect();
    assert_eq!(
        described,
        [
            ("a".into(), ColumnType::I64, true),
            ("id".into(), ColumnType::I64, false)
        ]
    );
    assert_eq!(
        texts(&store, &execution(&top_k, r#"["3"]"#)),
        [r#"["1","0"]"#, r#"["1","1"]"#, r#"["1","2"]"#],
        "{top_k}"
    );
    let mut args = prepared.args();
    krummi_query::set_args(&mut args, r#"["1"]"#).unwrap();
    let mut cursor = prepared
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let row = cursor.next().unwrap().unwrap();
    assert_eq!(row.get::<Option<i64>>(0).unwrap(), Some(1));
    assert_eq!(row.get::<i64>(1).unwrap(), 0);
}

/// Codex `code-08#R2` (TJ14, PE5): two projected columns that read the same extraction under different names are two
/// columns for a `top_k` above them: its rows give both and the primary key, and a `project` above reads its own
/// columns, in the `top_k`'s order.
#[test]
fn tj14_a_top_k_keeps_two_projected_columns_of_one_extraction() {
    let store = store();
    let read = store.read().unwrap();
    let doc = r#"{"krummi":"query/1.1","table":"d","params":[],"root":{"op":"project","columns":["id",{"col":"doc","path":["a"],"read":{"type":"i64"},"as":"a"},{"col":"doc","path":["a"],"read":{"type":"i64"},"as":"again"}],"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    let (head, root) = plan.split_once(r#""root":"#).unwrap();
    let head = head.replace(r#""params":[]"#, r#""params":[{"type":"u64"}]"#);
    let root = &root[..root.len() - 1];
    let top_k = format!(
        r#"{{"op":"top_k","keys":[{{"col":"a","desc":true,"nulls":"last"}},{{"col":"again"}}],"k":{{"param":0}},"input":{root}}}"#
    );
    let whole = format!(r#"{head}"root":{top_k}}}"#);
    let prepared = krummi_query::prepare(&read, &whole).unwrap();
    let names: Vec<String> = prepared.columns().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["a", "again", "id"]);
    let rows = texts(&store, &execution(&whole, r#"["3"]"#));
    // `a` is 1 in the first three rows by `id`, which breaks the ties (PE3).
    let expected = [r#"["1","1","0"]"#, r#"["1","1","1"]"#, r#"["1","1","2"]"#];
    assert_eq!(rows, expected, "{whole}");
    let ids: Vec<String> = (rows.iter())
        .map(|row| {
            let values: Vec<&str> = row.trim_matches(['[', ']']).split(',').collect();
            assert_eq!(values.len(), 3, "{row}");
            assert_eq!(values[0], values[1], "{row}");
            format!("[{}]", values[2])
        })
        .collect();
    let projected =
        format!(r#"{head}"root":{{"op":"project","columns":["id"],"input":{top_k}}}}}"#);
    assert_eq!(texts(&store, &execution(&projected, r#"["3"]"#)), ids);
}

/// A `json` constant of the fluent API.
fn json_constant(text: &str) -> Constant {
    Constant::try_from(Value::Json(Json::new(text))).unwrap()
}

#[test]
fn tj1_the_fluent_api_writes_extractions_exists_and_json_constants_as_their_json() {
    let store = store();
    let read = store.read().unwrap();
    let query = table("d")
        .filter(
            col("doc")
                .path(["a"])
                .read(JsonRead::I64)
                .eq(1i64)
                .and(col("doc").path(["z"]).exists().not()),
        )
        .sort([
            asc(col("doc").path(["s"]).read(JsonRead::String(Collation::Ci))),
            asc("id"),
        ])
        .project([
            Projected::from("id"),
            (col("doc").path([JsonStep::from("arr"), JsonStep::from(0)])).named("first"),
        ]);
    let json = r#"{"krummi":"query/1.1","table":"d","params":[{"type":"i64"}],"root":{"op":"project","columns":["id",{"col":"doc","path":["arr",0],"as":"first"}],"input":{"op":"sort","keys":[{"col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"desc":false,"nulls":"first"},{"col":"id","desc":false,"nulls":"first"}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}},{"op":"not","arg":{"op":"exists","col":"doc","path":["z"]}}]},"input":{"op":"scan"}}}}}"#;
    assert_eq!(query.document(), json);
    assert_eq!(krummi_query::rewrite(json).unwrap(), json);
    // A JSON constant is a `json` parameter, which matches by meaning.
    let by_meaning = table("j")
        .filter(col("doc").eq(json_constant(r#"{ "b": 2, "a": 1.0 }"#)))
        .project(["id"]);
    assert!(
        by_meaning
            .document()
            .contains(r#""params":[{"type":"json"}]"#)
    );
    let mut cursor = by_meaning.run(&read, &ExecuteOptions::default()).unwrap();
    let found: Vec<String> = (rows(&mut cursor).iter())
        .map(|r| krummi_query::value_text(&r[0]))
        .collect();
    assert_eq!(found, [r#""0""#, r#""1""#]);
    // Aggregates of extractions.
    let totals = table("d").aggregate([
        count(col("doc").path(["a"])).named("c"),
        sum(col("doc").path(["a"]).read(JsonRead::I64)).named("t"),
        max(col("doc")
            .path(["s"])
            .read(JsonRead::String(Collation::Binary)))
        .named("m"),
    ]);
    let mut cursor = totals.run(&read, &ExecuteOptions::default()).unwrap();
    let values: Vec<String> = rows(&mut cursor)[0]
        .iter()
        .map(krummi_query::value_text)
        .collect();
    assert_eq!(values, [r#""5""#, r#""3""#, r#""ana""#]);
    // A constant that, embedded, would pass the nesting ceiling fails when prepared, with `too_deep`.
    // A value of 127 levels is a valid JSON value, and passes the ceiling inside `args`.
    let deep = format!("{}1{}", "[".repeat(127), "]".repeat(127));
    let error = table("j")
        .filter(col("doc").eq(json_constant(&deep)))
        .prepare(&read)
        .err()
        .unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::TooDeep));
}

/// The verdict of comparing the plan that `doc` explains, and that plan with its first sort key descending, against
/// `doc`.
fn verdicts(read: &krummi::ReadTransaction<'_>, doc: &str) -> (String, String) {
    let statement = krummi_query::prepare(read, doc).unwrap();
    let explained =
        krummi_query::explain(read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    let verdict = |plan: &str| {
        let compared = krummi_query::compare(
            read,
            execution(plan, "[]"),
            execution(doc, "[]"),
            &ExecuteOptions::default(),
        )
        .unwrap();
        member(&compared, "verdict")
            .unwrap_or_else(|| panic!("{plan} {compared}"))
            .to_owned()
    };
    let reversed = plan.replacen(r#""desc":false"#, r#""desc":true"#, 1);
    assert_ne!(reversed, plan);
    (verdict(plan), verdict(&reversed))
}

#[test]
fn tj14_the_comparison_of_plans_sorts_its_reference_by_extractions_it_does_not_project() {
    let store = store();
    let read = store.read().unwrap();
    let keys = r#"[{"col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"nulls":"last"},{"col":"id"}]"#;
    for root in [
        format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":{keys},"input":{{"op":"scan"}}}}}}"#
        ),
        format!(r#"{{"op":"sort","keys":{keys},"input":{{"op":"scan"}}}}"#),
    ] {
        let doc = format!(r#"{{"krummi":"query/1.1","table":"d","params":[],"root":{root}}}"#);
        // A plan that sorts by the extraction the other way is not admissible.
        let (same, reversed) = verdicts(&read, &doc);
        assert_eq!(same, r#""admissible""#, "{doc}");
        assert_eq!(reversed, r#""not_admissible""#, "{doc}");
    }
}

/// The comparison finds the sort keys the query does not project where its reference plan puts them, whatever the
/// names of the query's result columns: an alias may be the name the reference gives an unprojected extraction, or
/// the name of an unprojected column it sorts by.
#[test]
fn tj14_the_comparison_finds_unprojected_sort_keys_whatever_the_aliases() {
    let store = store();
    let read = store.read().unwrap();
    // The aliased extraction is null in every row: sorted by it, every order would be admissible.
    for (alias, key) in [
        ("n", r#"{"col":"n"}"#),
        (
            r#"\u0000sort key 0"#,
            r#"{"col":"doc","path":["s"],"read":{"type":"string","collation":"binary"},"nulls":"last"}"#,
        ),
    ] {
        let doc = format!(
            r#"{{"krummi":"query/1.1","table":"d","params":[],"root":{{"op":"project","columns":[{{"col":"doc","path":["none"],"as":"{alias}"}},"id"],"input":{{"op":"sort","keys":[{key}],"input":{{"op":"scan"}}}}}}}}"#
        );
        let (same, reversed) = verdicts(&read, &doc);
        assert_eq!(same, r#""admissible""#, "{doc}");
        assert_eq!(reversed, r#""not_admissible""#, "{doc}");
    }
}

/// On a whole JSON column, an operation other than `eq`, `in` and `is_null`, and a parameter that is not `json`, fail
/// with `type_mismatch` and the data of TJ8.
#[test]
fn tj8_a_json_column_fails_lt_and_a_parameter_not_json_with_their_data() {
    let at = "/root/input/predicate";
    for (params, op, found) in [
        (r#"{"type":"json"}"#, "lt", "lt with a json parameter"),
        (r#"{"type":"i64"}"#, "lt", "lt with a i64 parameter"),
    ] {
        assert_invalid(
            &filtered(
                params,
                &format!(r#"{{"op":"{op}","col":"doc","value":{{"param":0}}}}"#),
            ),
            C::TypeMismatch,
            at,
            "eq, in or is_null on a json value",
            found,
        );
    }
    assert_invalid(
        &filtered(
            r#"{"type":"i64"}"#,
            r#"{"op":"eq","col":"doc","value":{"param":0}}"#,
        ),
        C::TypeMismatch,
        at,
        "a parameter that matches a json column",
        "eq with a i64 parameter",
    );
}

/// The default name of an aggregate of an extraction names its column, path and read as explain writes the operand,
/// so that aggregates of other extractions of one column have other names; an aggregate of a column keeps the name
/// `{fn}_{column}` (TJ13).
#[test]
fn tj13_fluent_aggregates_of_extractions_have_distinct_default_names() {
    let store = store();
    let read = store.read().unwrap();
    let query = table("d").aggregate([
        min(col("doc").path(["a"]).read(JsonRead::I64)),
        min(col("doc").path(["s"]).read(JsonRead::String(Collation::Ci))),
        min(col("doc").path(["a"]).read(JsonRead::F64)),
        count(col("doc").path([JsonStep::from("arr"), JsonStep::from(0)])),
        min("n"),
        count("doc"),
        count_rows(),
    ]);
    let document = query.document();
    let names: Vec<&str> = document
        .split(r#""as":"#)
        .skip(1)
        .map(|rest| &rest[..rest.find(['}']).unwrap()])
        .collect();
    assert_eq!(
        names,
        [
            r#""min_doc[\"a\"]::i64""#,
            r#""min_doc[\"s\"]::string(ci)""#,
            r#""min_doc[\"a\"]::f64""#,
            r#""count_doc[\"arr\"][0]""#,
            r#""min_n""#,
            r#""count_doc""#,
            r#""count""#,
        ],
        "{document}"
    );
    let mut cursor = query.run(&read, &ExecuteOptions::default()).unwrap();
    assert_eq!(rows(&mut cursor).len(), 1);
}

/// The column names of sort keys, aggregates and projections take every type of text they took before extractions:
/// whatever a `String` is made from (TJ1 keeps the fluent API's sources compiling).
#[test]
fn tj1_the_fluent_api_takes_column_names_as_every_text_it_took_before() {
    let name = String::from("n");
    assert_eq!(asc(&name), asc("n"));
    assert_eq!(desc(&name), desc("n"));
    for (by_ref, by_str) in [
        (count(&name), count("n")),
        (min(&name), min("n")),
        (max(&name), max("n")),
        (sum(&name), sum("n")),
        (avg(&name), avg("n")),
    ] {
        assert_eq!(by_ref, by_str);
    }
    assert_eq!(table("d").project([&name]), table("d").project(["n"]));
    assert_eq!(
        table("d").project([&name]).document(),
        table("d").project(["n"]).document()
    );
    let mut owned = name.clone();
    assert_eq!(asc(owned.as_mut_str()), asc("n"));
    assert_eq!(asc(Box::<str>::from("n")), asc("n"));
    assert_eq!(asc(std::borrow::Cow::Borrowed("n")), asc("n"));
    assert_eq!(asc('n'), asc("n"));
}

/// AC-CS14 with extractions (PE7, PE15, PE17): validating a query without executing it gives the normalized query its
/// explanation carries; and its bounded execution gives at most its maximum with the mark of the cut, an extraction
/// without `read` as a `json` column, one with a `read` of its type, both admitting nulls, and a null extraction as
/// `null` (*Salida* of the text and JSON conditions PRD).
#[test]
fn ac_cs14_a_query_of_extractions_validates_as_its_explanation_and_runs_bounded() {
    let store = store();
    let read = store.read().unwrap();
    let doc = query(
        "d",
        "",
        r#"{"op":"or","args":[{"op":"is_null","col":"doc","path":["z"]},{"op":"exists","col":"doc","path":["s"]}]}"#,
        r#"["id",{"col":"doc","path":["arr"],"as":"arr"},{"col":"doc","path":["s"],"read":{"type":"string","collation":"ci"},"as":"s"}]"#,
    );
    let validated = krummi_query::validate(&read, &doc).unwrap();
    // The arguments of the `or` sorted by their operand first (TJ12): the path `["s"]` before `["z"]`, so the `exists`
    // precedes the `is_null`, whose operation would come first on the same operand.
    assert!(
        validated.contains(r#"{"op":"or","args":[{"op":"exists","col":"doc","path":["s"]},{"op":"is_null","col":"doc","path":["z"]}]}"#),
        "{validated}"
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    assert_eq!(member(&explained, "query"), Some(validated.as_str()));
    let columns = r#"[{"name":"id","type":{"type":"i64"},"nullable":false},{"name":"arr","type":{"type":"json"},"nullable":true},{"name":"s","type":{"type":"string","collation":"ci"},"nullable":true}]"#;
    let execution = execution(&doc, "[]");
    let all = texts(&store, &execution);
    // The rows with `s` or without `z`: all of them, since the only `z` that is not null, row 1's, comes with `s`.
    assert_eq!(
        all,
        [
            r#"["0",[10,{"x":"y"}],"Ana"]"#,
            r#"["1",[],"ana"]"#,
            r#"["2","no","Bob"]"#,
            r#"["3",null,null]"#,
            r#"["4",null,null]"#,
            r#"["5",null,null]"#,
            r#"["6",null,null]"#,
            r#"["7",null,"ANA"]"#,
            r#"["8",null,null]"#,
        ]
    );
    for (max, truncated) in [(2, true), (9, false)] {
        let result =
            krummi_query::execute_bounded(&read, &execution, max, &ExecuteOptions::default())
                .unwrap();
        let expected = format!(
            r#"{{"krummi":"result/1","columns":{columns},"rows":[{}],"truncated":{truncated}}}"#,
            all[..max as usize].join(",")
        );
        assert_eq!(result, expected);
    }
}

/// Whether `inner` lies within `outer`, by address.
fn within(inner: &[u8], outer: &[u8]) -> bool {
    let range = outer.as_ptr_range();
    range.contains(&inner.as_ptr()) && inner.as_ptr_range().end <= range.end
}

/// AC-CS10 with the extractions of *Salida* (D11): an extraction without `read` and a `string` read of a text without
/// escapes hand out values that borrow the document the table's row holds, without a copy, and a text with escapes, a
/// copy of it decoded. As in the sorts' AC-CS10, a scan of a temporary store hands out copies of some of its first
/// leaves when other tests run at once, so most rows, not all, must point into the stored document.
#[test]
fn ac_cs10_extractions_hand_out_values_that_borrow_the_stored_document() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("e", TableMode::CreateNew(&schema))
        .unwrap();
    const ROWS: i64 = 500;
    for id in 0..ROWS {
        let doc = format!(r#"{{"s":"plain {id}","e":"line\nbreak {id}","o":{{"k":[{id},"x"]}}}}"#);
        let row = [
            ("id", Value::I64(id)),
            ("doc", Value::Json(Json::new(&doc))),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("e").unwrap();
    let doc = query(
        "e",
        "",
        r#"{"op":"exists","col":"doc","path":["s"]}"#,
        r#"["id",{"col":"doc","path":["o"],"as":"o"},{"col":"doc","path":["s"],"read":{"type":"string"},"as":"s"},{"col":"doc","path":["e"],"read":{"type":"string"},"as":"e"}]"#,
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    let (mut rows, mut borrowed) = (0, 0);
    while let Some(row) = cursor.next().unwrap() {
        let Value::I64(id) = row.value(0).unwrap() else {
            panic!("an id")
        };
        let stored = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
        let Some(Value::Json(stored)) = stored.get("doc") else {
            panic!("row {id} has no document")
        };
        let stored = stored.as_bytes();
        let Value::Json(o) = row.value(1).unwrap() else {
            panic!("row {id}: o is not JSON")
        };
        assert_eq!(o.text(), Some(format!(r#"{{"k":[{id},"x"]}}"#).as_str()));
        let Value::String(Cow::Borrowed(s)) = row.value(2).unwrap() else {
            panic!("row {id}: s is not a borrowed text")
        };
        assert_eq!(s, format!("plain {id}"));
        // A text with escapes is decoded into a copy, never borrowed.
        let Value::String(Cow::Owned(e)) = row.value(3).unwrap() else {
            panic!("row {id}: e is not a copy")
        };
        assert_eq!(e, format!("line\nbreak {id}"));
        rows += 1;
        borrowed += usize::from(within(o.as_bytes(), stored) && within(s.as_bytes(), stored));
    }
    assert_eq!(rows, ROWS);
    assert!(
        borrowed * 2 > rows as usize,
        "{borrowed} of {rows} rows borrow the stored document"
    );
}
