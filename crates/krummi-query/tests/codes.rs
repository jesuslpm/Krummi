//! AC-CU9 and AC-CS7 (CU19 and the table of codes of the single-table queries PRD; CS3 and CS10 of the queries PRD):
//! each code with its path, `expected` and `found`; the precedence of phases and of the reading order; and, with the
//! hook that changes the reader's version, an earlier version accepted, a removed construct and a later version.

mod support;

use krummi::query::PrepareLimits;
use krummi::{Detail, DocumentCode as C, ErrorKind};
use krummi_query::with_reader_version;
use support::numbers;

/// The error of preparing `doc` over the table `t (id i64, n i32, name string)`.
fn fails(doc: &str) -> krummi::Error {
    fails_with(doc, &PrepareLimits::default())
}

fn fails_with(doc: &str, limits: &PrepareLimits) -> krummi::Error {
    let store = numbers(1);
    let read = store.read().unwrap();
    krummi_query::prepare_with(&read, doc, limits)
        .err()
        .unwrap_or_else(|| panic!("{doc} is valid"))
}

/// The code, the path and whether `expected` and `found` are there.
fn code(error: &krummi::Error) -> (Option<C>, Option<String>, bool, bool) {
    let q = error.query().expect("a query error");
    (
        q.code,
        q.path.as_deref().map(str::to_owned),
        q.expected.is_some(),
        q.found.is_some(),
    )
}

fn assert_code(doc: &str, expected: C, path: &str) {
    let error = fails(doc);
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{doc}");
    let (c, p, e, f) = code(&error);
    assert_eq!(c, Some(expected), "{doc}");
    assert_eq!(p.as_deref(), Some(path), "{doc}");
    assert!(e && f, "{expected:?} has expected and found: {doc}");
}

fn query(params: &str, root: &str) -> String {
    format!(r#"{{"krummi":"query/1","table":"t","params":[{params}],"root":{root}}}"#)
}

const SCAN: &str = r#"{"op":"scan"}"#;

fn filter(predicate: &str) -> String {
    format!(r#"{{"op":"filter","predicate":{predicate},"input":{SCAN}}}"#)
}

#[test]
fn ac_cu9_the_codes_of_the_syntax_phase() {
    let error = fails("{\n \"krummi\": ");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(C::MalformedJson));
    assert_eq!(q.path, None);
    assert!(q.position.is_some());
    let doc = query("", SCAN);
    let error = fails_with(
        &doc,
        &PrepareLimits {
            document_bytes: Some(10),
            ..Default::default()
        },
    );
    assert_eq!(code(&error).0, Some(C::TooLarge));
    assert_eq!(code(&error).1.as_deref(), Some(""));
    let deep = format!(
        r#"{{"krummi":"query/1","table":"t","params":[{}],"root":{SCAN}}}"#,
        "[".repeat(200) + &"]".repeat(200)
    );
    let error = fails(&deep);
    assert_eq!(code(&error).0, Some(C::TooDeep));
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("json nesting"))
    );
    assert_code(
        r#"{"krummi":"query/1","krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
        C::DuplicateMember,
        "",
    );
}

#[test]
fn ac_cu9_the_codes_of_the_structure_phase() {
    // `plan/1` is prepared since 17.2 (PE1): its document is read as a plan, in `plans.rs`.
    for kind in [
        "query/2",
        "query/1.2",
        "explain/1",
        "store/1",
        "query",
        "query/01",
    ] {
        let doc = format!(r#"{{"krummi":"{kind}","table":"t","params":[],"root":{SCAN}}}"#);
        assert_code(&doc, C::UnsupportedVersion, "/krummi");
    }
    assert_code(
        &query("", r#"{"op":"scan","x":1}"#),
        C::UnknownMember,
        "/root/x",
    );
    assert_code(
        r#"{"krummi":"query/1","table":"t","root":{"op":"scan"}}"#,
        C::MissingMember,
        "",
    );
    assert_code(
        &query(
            r#"{"type":"i32"}"#,
            &filter(r#"{"op":"ne","col":"n","value":{"param":0}}"#),
        ),
        C::UnknownOp,
        "/root/predicate/op",
    );
    assert_code(
        r#"{"krummi":"query/1","table":1,"params":[],"root":{"op":"scan"}}"#,
        C::WrongKind,
        "/table",
    );
    assert_code(
        &query(
            "",
            &format!(r#"{{"op":"sort","keys":[{{"col":"n","nulls":"middle"}}],"input":{SCAN}}}"#),
        ),
        C::InvalidOption,
        "/root/keys/0/nulls",
    );
    assert_code(
        &query(
            "",
            &format!(
                r#"{{"op":"aggregate","aggregates":[{{"fn":"median","col":"n","as":"m"}}],"input":{SCAN}}}"#
            ),
        ),
        C::InvalidOption,
        "/root/aggregates/0/fn",
    );
    for ty in [
        r#"{"type":"decimal","precision":40,"scale":2}"#,
        r#"{"type":"list","element":{"type":"list","element":{"type":"i32"}}}"#,
        r#"{"type":"vector"}"#,
        r#"{"type":"json"}"#,
    ] {
        assert_code(
            &query(ty, &filter(r#"{"op":"in","col":"n","values":{"param":0}}"#)),
            C::InvalidType,
            "/params/0",
        );
    }
    assert_code(
        &query(
            r#"{"type":"i32"}"#,
            &filter(r#"{"op":"and","args":[{"op":"eq","col":"n","value":{"param":0}}]}"#),
        ),
        C::InvalidArity,
        "/root/predicate/args",
    );
    assert_code(
        &query(
            "",
            &format!(r#"{{"op":"project","columns":[],"input":{SCAN}}}"#),
        ),
        C::InvalidArity,
        "/root/columns",
    );
    // The first node, from the root, out of the order of CU2.
    assert_code(
        &query(
            r#"{"type":"i32"}"#,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"eq","col":"n","value":{{"param":0}}}},"input":{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"n"}}],"input":{SCAN}}}}}}}"#
            ),
        ),
        C::InvalidChain,
        "/root/input",
    );
    let many = format!(
        r#"{{"op":"or","args":[{}]}}"#,
        [r#"{"op":"eq","col":"n","value":{"param":0}}"#; 3].join(",")
    );
    let error = fails_with(
        &query(r#"{"type":"i32"}"#, &filter(&many)),
        &PrepareLimits {
            nodes: Some(4),
            ..Default::default()
        },
    );
    assert_eq!(code(&error).0, Some(C::TooManyNodes));
    assert_eq!(code(&error).1.as_deref(), Some(""));
    let error = fails_with(
        &query(
            r#"{"type":"i32"},{"type":"i32"}"#,
            &filter(
                r#"{"op":"or","args":[{"op":"eq","col":"n","value":{"param":0}},{"op":"eq","col":"n","value":{"param":1}}]}"#,
            ),
        ),
        &PrepareLimits {
            params: Some(1),
            ..Default::default()
        },
    );
    assert_eq!(code(&error).0, Some(C::TooManyParams));
    assert_eq!(code(&error).1.as_deref(), Some("/params"));
    // A reference to a parameter that does not exist (the declared one used elsewhere, so that it is not unused).
    assert_code(
        &query(
            r#"{"type":"i32"}"#,
            &filter(
                r#"{"op":"or","args":[{"op":"eq","col":"n","value":{"param":0}},{"op":"eq","col":"n","value":{"param":5}}]}"#,
            ),
        ),
        C::InvalidParamRef,
        "/root/predicate/args/1/value",
    );
    assert_code(
        &query(r#"{"type":"i32"}"#, SCAN),
        C::UnusedParam,
        "/params/0",
    );
    assert_code(
        &query(
            "",
            &format!(r#"{{"op":"project","columns":["id","id"],"input":{SCAN}}}"#),
        ),
        C::DuplicateName,
        "/root/columns/1",
    );
    assert_code(
        &query(
            r#"{"type":"i32","name":"a"},{"type":"i32","name":"a"}"#,
            &filter(
                r#"{"op":"or","args":[{"op":"eq","col":"n","value":{"param":0}},{"op":"eq","col":"n","value":{"param":1}}]}"#,
            ),
        ),
        C::DuplicateName,
        "/params/1/name",
    );
    assert_code(
        r#"{"krummi":"query/1","table":"","params":[],"root":{"op":"scan"}}"#,
        C::InvalidName,
        "/table",
    );
    assert_code(
        &query(
            "",
            &format!(
                r#"{{"op":"aggregate","aggregates":[{{"fn":"count","as":""}}],"input":{SCAN}}}"#
            ),
        ),
        C::InvalidName,
        "/root/aggregates/0/as",
    );
    assert_code(
        r#"{"krummi":"query/1","table":"t","bind":{"table":"XYZ","columns":{}},"params":[],"root":{"op":"scan"}}"#,
        C::InvalidBind,
        "/bind/table",
    );
    assert_code(
        r#"{"krummi":"query/1","table":"t","bind":{"table":"0123456789abcdef","columns":{}},"params":[],"root":{"op":"project","columns":["id"],"input":{"op":"scan"}}}"#,
        C::InvalidBind,
        "/bind/columns",
    );
    // invalid_args, in an execution document.
    let store = numbers(1);
    let read = store.read().unwrap();
    let execution = format!(
        r#"{{"krummi":"execution/1","statement":{},"args":[]}}"#,
        query(
            r#"{"type":"i32"}"#,
            &filter(r#"{"op":"eq","col":"n","value":{"param":0}}"#)
        )
    );
    let error = krummi_query::execute(&read, execution, &Default::default())
        .err()
        .unwrap();
    assert_eq!(code(&error).0, Some(C::InvalidArgs));
    assert_eq!(code(&error).1.as_deref(), Some("/args"));
}

#[test]
fn ac_cu9_the_codes_of_the_binding_and_type_phases() {
    assert_code(
        &query(
            "",
            &format!(r#"{{"op":"project","columns":["zz"],"input":{SCAN}}}"#),
        ),
        C::UnknownColumn,
        "/root/columns/0",
    );
    assert_code(
        &query(
            r#"{"type":"string"}"#,
            &filter(r#"{"op":"eq","col":"n","value":{"param":0}}"#),
        ),
        C::TypeMismatch,
        "/root/predicate",
    );
    assert_code(
        &query(
            r#"{"type":"i32"}"#,
            &format!(r#"{{"op":"limit","count":{{"param":0}},"input":{SCAN}}}"#),
        ),
        C::TypeMismatch,
        "/root",
    );
}

#[test]
fn ac_cu9_the_first_phase_wins_and_in_a_phase_the_first_value_read() {
    // A syntax failure after a structure one: the syntax phase first.
    let error =
        fails(r#"{"krummi":"query/9","table":"t","params":[],"root":{"op":"scan","op":"scan"}}"#);
    assert_eq!(code(&error).0, Some(C::DuplicateMember));
    // A structure failure after a binding one in the text: the structure phase first.
    let error = fails(
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["zz"],"input":{"op":"scan","x":1}}}"#,
    );
    assert_eq!(code(&error).0, Some(C::UnknownMember));
    // Two structure failures: the one read first, whatever the order of the members.
    let error = fails(
        r#"{"params":[{"type":"bad"}],"krummi":"query/1","table":"t","root":{"op":"scan","x":1}}"#,
    );
    assert_eq!(code(&error).0, Some(C::InvalidType));
    let error = fails(
        r#"{"root":{"op":"scan","x":1},"krummi":"query/1","table":"t","params":[{"type":"bad"}]}"#,
    );
    assert_eq!(code(&error).0, Some(C::UnknownMember));
    // Two binding failures: the first column read.
    let error = fails(&query(
        "",
        &format!(r#"{{"op":"project","columns":["yy","zz"],"input":{SCAN}}}"#),
    ));
    assert_eq!(error.query().unwrap().found, Some(Detail::text("yy")));
}

#[test]
fn ac_cs7_versions_of_the_reader_an_earlier_document_a_removed_construct_and_a_later_one() {
    let store = numbers(3);
    let read = store.read().unwrap();
    let with_in = query(
        r#"{"type":"list","element":{"type":"i32"}}"#,
        &filter(r#"{"op":"in","col":"n","values":{"param":0}}"#),
    );
    // A reader of version 2.0 accepts a document of 1.0 with its meaning ...
    with_reader_version(2, 0, &[], || {
        assert!(krummi_query::prepare(&read, &with_in).is_ok());
        // ... and writes its own version.
        assert!(
            krummi_query::rewrite(&with_in)
                .unwrap()
                .starts_with(r#"{"krummi":"query/2","#)
        );
    });
    // ... but fails on a construct that 2.0 removed, naming it with its version.
    with_reader_version(2, 0, &[("in", 2, 0)], || {
        let error = krummi_query::prepare(&read, &with_in).err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(C::RemovedConstruct));
        assert_eq!(q.path.as_deref(), Some("/root/predicate/op"));
        assert_eq!(q.found, Some(Detail::text("in (removed in 2.0)")));
    });
    // A document of a later version than the reader's fails with unsupported version.
    with_reader_version(1, 2, &[], || {
        let later = with_in.replace("query/1", "query/1.3");
        let error = krummi_query::prepare(&read, later).err().unwrap();
        assert_eq!(error.query().unwrap().code, Some(C::UnsupportedVersion));
        assert!(krummi_query::prepare(&read, with_in.replace("query/1", "query/1.2")).is_ok());
    });
}

/// A repeated plain column in the sort keys or in the projection keeps the texts of 17.1: only an extraction of 17.3
/// says "operand" or "result column" (review finding `R3-sort-key-duplicate-message` of the text and JSON conditions run).
#[test]
fn ac_cu9_a_repeated_plain_column_keeps_its_sort_and_projection_texts() {
    let sorted = fails(&query(
        "",
        &format!(
            r#"{{"op":"sort","keys":[{{"col":"n"}},{{"col":"n","desc":true}}],"input":{SCAN}}}"#
        ),
    ));
    let q = sorted.query().unwrap();
    assert_eq!(q.code, Some(C::DuplicateName));
    assert_eq!(q.path.as_deref(), Some("/root/keys/1/col"));
    assert_eq!(
        q.expected,
        Some(Detail::text("a column that no other sort key has"))
    );
    assert_eq!(q.found, Some(Detail::text("n")));
    assert!(
        sorted
            .to_string()
            .contains("the sort key column n is repeated"),
        "{sorted}"
    );
    let projected = fails(&query(
        "",
        &format!(r#"{{"op":"project","columns":["n","n"],"input":{SCAN}}}"#),
    ));
    let q = projected.query().unwrap();
    assert_eq!(q.code, Some(C::DuplicateName));
    assert_eq!(q.path.as_deref(), Some("/root/columns/1"));
    assert_eq!(
        q.expected,
        Some(Detail::text("a column not projected before"))
    );
    assert_eq!(q.found, Some(Detail::text("n")));
    assert!(
        projected
            .to_string()
            .contains("the column n is projected twice"),
        "{projected}"
    );
}
