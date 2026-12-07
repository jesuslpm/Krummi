//! The paths of the errors of an execution document's statement (CU19 of the single-table queries PRD, PE8, PE16 and
//! PE21 of the plans and explain PRD): they are paths of the document sent, `/statement/...` in an execution document,
//! `/candidate/statement/...` and `/reference/statement/...` in a comparison, the same as the statement's own paths
//! with that prefix; and the record of a plan executed from an execution document names its operators by their
//! pointers in the plan (`/root/...`).

mod support;

use std::sync::{Arc, Mutex};

use krummi::query::ExecutionLimits;
use krummi::{Error, ErrorKind, Store, StoreOptions};
use krummi_query::{ExecuteOptions, ExecutionSink, compare};
use support::documents::{plan_doc, plans_fixture, plans_fixture_with};

fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.1","statement":{statement},"args":{args}}}"#)
}

/// The error of executing `document` to its end.
fn execution_error(store: &Store, document: &str, options: &ExecuteOptions) -> Error {
    let read = store.read().unwrap();
    let mut cursor = match krummi_query::execute(&read, document, options) {
        Ok(cursor) => cursor,
        Err(error) => return error,
    };
    loop {
        match cursor.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("{document} ran to its end"),
            Err(error) => return error,
        }
    }
}

/// The error of preparing `statement` and executing it with `args` to its end: the statement's own paths.
fn statement_error(store: &Store, statement: &str, args: &str, options: &ExecuteOptions) -> Error {
    let read = store.read().unwrap();
    let prepared = match krummi_query::prepare(&read, statement) {
        Ok(prepared) => prepared,
        Err(error) => return error,
    };
    let mut values = prepared.args();
    krummi_query::set_args(&mut values, args).unwrap();
    let mut cursor = match prepared.execute(&read, &values, options) {
        Ok(cursor) => cursor,
        Err(error) => return error,
    };
    loop {
        match cursor.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("{statement} ran to its end"),
            Err(error) => return error,
        }
    }
}

fn path(error: &Error) -> String {
    let q = error.query().unwrap_or_else(|| panic!("{error}"));
    q.path
        .as_deref()
        .unwrap_or_else(|| panic!("{error}"))
        .to_owned()
}

/// Every case fails the same way as an execution document and as its statement, at `/statement` followed by the
/// statement's own path, which is `expected`.
fn same_under_statement(
    store: &Store,
    cases: &[(&str, &str, &str, ExecuteOptions)],
    kind: impl Fn(&str) -> ErrorKind,
) {
    for (statement, args, expected, options) in cases {
        let own = statement_error(store, statement, args, options);
        assert_eq!(own.kind(), kind(expected), "{own}");
        assert_eq!(path(&own), *expected, "{own}");
        let sent = execution_error(store, &execution(statement, args), options);
        assert_eq!(sent.kind(), own.kind(), "{sent}");
        assert_eq!(path(&sent), format!("/statement{expected}"), "{sent}");
        assert_eq!(
            sent.query().unwrap().code,
            own.query().unwrap().code,
            "{sent}"
        );
    }
}

fn examined(rows: u64) -> ExecuteOptions {
    ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(rows),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    }
}

#[test]
fn cu19_the_errors_of_a_query_of_an_execution_document_are_at_its_paths_under_statement() {
    let store = support::numbers(100);
    let default = ExecuteOptions::default;
    let cases = [
        // Binding: a column that is not in the table.
        (
            r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["missing"],"input":{"op":"scan"}}}"#,
            "[]",
            "/root/columns/0",
            default(),
        ),
        // Types: a parameter of another type than its column.
        (
            r#"{"krummi":"query/1","table":"t","params":[{"type":"string"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#,
            r#"["x"]"#,
            "/root/predicate",
            default(),
        ),
        // Execution: the rows examined, at the scan.
        (
            r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"filter","predicate":{"op":"is_null","col":"name"},"input":{"op":"scan"}}}"#,
            "[]",
            "/root/input",
            examined(10),
        ),
    ];
    same_under_statement(&store, &cases, |p| match p {
        "/root/input" => ErrorKind::LimitExceeded,
        _ => ErrorKind::InvalidDocument,
    });
}

#[test]
fn pe8_the_errors_of_a_plan_of_an_execution_document_are_at_its_paths_under_statement() {
    let store = plans_fixture();
    let scan = r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let unavailable = plan_doc(
        &store,
        &["id"],
        &[],
        "[]",
        &format!(r#"{{"op":"project","columns":["name"],"input":{scan}}}"#),
    );
    let mismatched = plan_doc(
        &store,
        &["id"],
        &[],
        r#"[{"type":"string"}]"#,
        r#"{"op":"table_scan","table":"c","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id"]}"#,
    );
    let scanned = plan_doc(&store, &["id"], &[], "[]", scan);
    let cases = [
        // Invariants: a column that the input does not give.
        (
            unavailable.as_str(),
            "[]",
            "/root/columns/0",
            ExecuteOptions::default(),
        ),
        // Types: a parameter of a range of another type than its column.
        (
            mismatched.as_str(),
            r#"["x"]"#,
            "/root/ranges/0/eq/0",
            ExecuteOptions::default(),
        ),
        // Execution: the rows examined, at the scan.
        (scanned.as_str(), "[]", "/root", examined(2)),
    ];
    same_under_statement(&store, &cases, |p| match p {
        "/root" => ErrorKind::LimitExceeded,
        _ => ErrorKind::InvalidDocument,
    });
    // Binding: refs that no longer match the catalog, at the first value that differs.
    let mut stale: serde_json::Value = serde_json::from_str(&scanned).unwrap();
    stale["refs"][0]["id"] = "00000000000000ff".into();
    let stale = stale.to_string();
    let read = store.read().unwrap();
    let own = krummi_query::prepare(&read, &stale).unwrap_err();
    assert_eq!(own.kind(), ErrorKind::DifferentSchema, "{own}");
    assert_eq!(path(&own), "/refs/0/id");
    let sent = execution_error(&store, &execution(&stale, "[]"), &ExecuteOptions::default());
    assert_eq!(sent.kind(), ErrorKind::DifferentSchema, "{sent}");
    assert_eq!(path(&sent), "/statement/refs/0/id");
}

#[test]
fn pe16_the_errors_of_a_comparison_are_at_the_paths_of_its_documents() {
    let store = support::numbers(100);
    let all = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}},"args":[]}"#;
    let missing = all.replace(
        r#"{"op":"scan"}"#,
        r#"{"op":"project","columns":["missing"],"input":{"op":"scan"}}"#,
    );
    let read = store.read().unwrap();
    let result = compare(&read, &missing, all, &ExecuteOptions::default()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["verdict"], "not_admissible");
    assert_eq!(
        value["difference"]["error"]["path"],
        "/candidate/statement/root/columns/0"
    );
    // A reference that does not bind fails the call at its path, under `/reference`.
    let error = compare(&read, all, &missing, &ExecuteOptions::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}");
    assert_eq!(path(&error), "/reference/statement/root/columns/0");
    // An error of R in an expression it took from the query is at the query's expression: a list for `in` past its
    // budget.
    let max_lookup_points = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i32"}}],"root":{"op":"filter","predicate":{"op":"in","col":"n","values":{"param":0}},"input":{"op":"scan"}}},"args":[[1,2,3]],"limits":{"max_lookup_points":"2"}}"#;
    let error = compare(&read, all, max_lookup_points, &ExecuteOptions::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    assert_eq!(path(&error), "/reference/statement/root/predicate");
}

#[test]
fn pe21_the_record_of_a_plan_of_an_execution_document_names_its_operators_in_the_plan() {
    let nodes: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let kept = Arc::clone(&nodes);
    let sink = ExecutionSink::new(move |record| {
        let names = record.nodes.iter().map(|n| n.node.clone()).collect();
        kept.lock().unwrap().push(names);
    });
    let store = plans_fixture_with(&StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    });
    let plan = plan_doc(
        &store,
        &["id", "name"],
        &[],
        "[]",
        r#"{"op":"project","columns":["name"],"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","name"]}}"#,
    );
    let read = store.read().unwrap();
    let mut cursor =
        krummi_query::execute(&read, execution(&plan, "[]"), &ExecuteOptions::default()).unwrap();
    while cursor.next().unwrap().is_some() {}
    drop(cursor);
    assert_eq!(
        *nodes.lock().unwrap(),
        [vec!["/root".to_owned(), "/root/input".to_owned()]]
    );
}
