//! AC-TJ8 of the text and JSON conditions PRD: one invalid document for each row of *Validaciones y mensajes* that is of
//! a document fails with its class, code, path, `expected` and `found`, with the precedence of CU19. Most rows have
//! their test next to the construct they belong to; this file holds the rest and the precedence:
//!
//! | Row | Test |
//! |---|---|
//! | `invalid_path` (a step, an empty path, more than 128 steps) | `json_ops::ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found`, `quantifiers::ac_tj8_each_invalid_quantifier_fails_with_its_code_path_expected_and_found` (`elem`) |
//! | `wrong_kind` of `path` or `elem` | the same two |
//! | `misplaced_elem` | `quantifiers::ac_tj8_each_invalid_quantifier_fails_with_its_code_path_expected_and_found` |
//! | `unknown_member` (`read` in an `and`, `collation` on a read not `string`) | `json_ops::ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found` |
//! | `missing_member` (an item of `columns`, `exists` without steps) | the same |
//! | `invalid_type`, `invalid_option` of a `read` | the same |
//! | `type_mismatch` of `path` or `read` on a column not JSON, `exists` with `read` | the same |
//! | `type_mismatch` of `prefix` and `like` | `text_ops::ac_tj8_prefix_and_like_on_other_types_or_with_other_parameters_are_type_mismatches` |
//! | `type_mismatch` of an operation the type does not admit, or a parameter | `json_ops::ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found`, `json_ops::tj8_a_json_column_fails_lt_and_a_parameter_not_json_with_their_data` |
//! | `duplicate_name` of sort keys and `as` | `json_ops::ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found` |
//! | `type_mismatch` of `prefix` or `like_prefix` in a plan | `text_ranges::ac_tj11_a_prefix_on_another_type_or_with_another_parameter_is_a_type_mismatch` |
//! | `invalid_range` | `text_ranges::ac_tj11_a_prefix_with_a_bound_another_prefix_or_after_the_whole_key_is_an_invalid_range` |
//! | `duplicate_member` or `too_deep` of a `json` parameter in an execution document | [`ac_tj8_a_json_argument_with_a_repeated_member_or_too_deep_fails_with_its_data`] |
//! | A construct of 17.3 in a document of an earlier version | `text_ops::ac_tj14_a_document_of_an_earlier_version_fails_on_prefix_and_like_as_its_reader_would`, `json_ops::ac_tj14_a_document_of_an_earlier_version_fails_on_each_extraction_construct`, `quantifiers::ac_tj14_quantifiers_are_of_query_1_1_and_pass_their_json_schemas`, `text_ranges::ac_tj19_a_plan_1_fails_on_prefix_like_prefix_and_a_key_union_of_one_input`, [`ac_tj8_a_construct_of_17_3_in_a_query_1_fails_with_its_data`] |
//! | An invalid pattern of `like` or `like_prefix` (invalid value) | `text_ops::ac_tj2_an_invalid_pattern_fails_at_admission_even_over_an_empty_table`, `text_ops::ac_tj2_an_invalid_pattern_fails_a_plan_and_an_explanation_with_values` |
//!
//! The rows of an entry too large and of an invalid multi-entry index are of writes and definitions, not documents:
//! `table_multi_entry.rs` of the `krummi` crate tests them.

use krummi::table::value::ColumnType;
use krummi::{
    Column, Detail, DocumentCode as C, ErrorKind, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::ExecuteOptions;

/// A store with the table `d (id i64 key, doc json, n i32, s string)`, empty.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I32),
            Column::new("s", ColumnType::String),
        ],
        &["id"],
    );
    write
        .open_table_with("d", TableMode::CreateNew(&schema))
        .unwrap();
    write.commit().unwrap();
    store
}

/// A `query/1.1` of `d` filtered by `predicate`, with the declarations `params`.
fn filtered(params: &str, predicate: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"d","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// The error of preparing the query `doc`, or of executing the execution document `doc`.
fn error(store: &Store, doc: &str) -> krummi::Error {
    let read = store.read().unwrap();
    let error = if doc.starts_with(r#"{"krummi":"execution"#) {
        krummi_query::execute(&read, doc, &ExecuteOptions::default()).err()
    } else {
        krummi_query::prepare(&read, doc).err()
    };
    error.unwrap_or_else(|| panic!("{doc} is valid"))
}

/// That `doc` fails as an invalid document with `code` at `path`, with `expected` and `found`.
fn assert_invalid(store: &Store, doc: &str, code: C, path: &str, expected: &str, found: &str) {
    let error = error(store, doc);
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}: {doc}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{error}: {doc}");
    assert_eq!(q.path.as_deref(), Some(path), "{error}: {doc}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{error}: {doc}");
    assert_eq!(q.found, Some(Detail::text(found)), "{error}: {doc}");
}

/// TJ10: the value of a `json` parameter is read by the rules of the documents, in the document that holds it: a
/// repeated member is `duplicate_member`, and a value that passes the document's nesting ceiling `too_deep`.
#[test]
fn ac_tj8_a_json_argument_with_a_repeated_member_or_too_deep_fails_with_its_data() {
    let store = store();
    let statement = filtered(
        r#"{"type":"json"}"#,
        r#"{"op":"eq","col":"doc","path":["a"],"value":{"param":0}}"#,
    );
    let execution = |args: &str| {
        format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
    };
    assert_invalid(
        &store,
        &execution(r#"[{"x":{"a":1,"a":2}}]"#),
        C::DuplicateMember,
        "/args/0/x",
        "members with different names",
        "a",
    );
    // The document is the first level, `args` the second, and a value of `args` with 125 arrays has its innermost value,
    // `1`, at the 128th, the ceiling; with one more array, the error points at the innermost array, whose `1` would be
    // at the 129th.
    let args = |arrays: usize| format!("[{}1{}]", "[".repeat(arrays), "]".repeat(arrays));
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    assert!(krummi_query::execute(&read, execution(&args(125)), &options).is_ok());
    assert_invalid(
        &store,
        &execution(&args(126)),
        C::TooDeep,
        &format!("/args/0{}", "/0".repeat(125)),
        "at most 128 levels of JSON nesting",
        "json nesting",
    );
}

/// CU19's precedence with the codes of 17.3: the syntax phase before the structure phase, the structure phase before
/// the type phase, and in a phase the value read first.
#[test]
fn ac_tj8_the_codes_of_17_3_follow_the_precedence_of_cu19() {
    let store = store();
    let and = |a: &str, b: &str| filtered("", &format!(r#"{{"op":"and","args":[{a},{b}]}}"#));
    let at = "/root/input/predicate/args";
    let type_error = r#"{"op":"is_null","col":"n","path":["a"]}"#;
    let bad_step = r#"{"op":"exists","col":"doc","path":[-1]}"#;
    let misplaced = r#"{"op":"exists","elem":["c"]}"#;
    let repeated = r#"{"op":"exists","col":"doc","path":["a"],"path":["b"]}"#;
    let step = "a name or a position from 0 to 4294967295";
    // Each failure alone.
    assert_invalid(
        &store,
        &and(type_error, r#"{"op":"exists","col":"doc","path":["a"]}"#),
        C::TypeMismatch,
        &format!("{at}/0"),
        "a json column",
        "path on a i32 column",
    );
    // A structure failure after a type one: the structure phase first.
    assert_invalid(
        &store,
        &and(type_error, bad_step),
        C::InvalidPath,
        &format!("{at}/1/path/0"),
        step,
        "-1",
    );
    // Two structure failures: the one read first.
    assert_invalid(
        &store,
        &and(misplaced, bad_step),
        C::MisplacedElem,
        &format!("{at}/0/elem"),
        "col",
        "elem",
    );
    assert_invalid(
        &store,
        &and(bad_step, misplaced),
        C::InvalidPath,
        &format!("{at}/0/path/0"),
        step,
        "-1",
    );
    // A syntax failure after a structure one: the syntax phase first.
    assert_invalid(
        &store,
        &and(bad_step, repeated),
        C::DuplicateMember,
        &format!("{at}/1"),
        "members with different names",
        "path",
    );
}

/// TJ19: a `query/1` with a construct of 17.3 fails as a reader of `query/1` would, with the data of CU19.
#[test]
fn ac_tj8_a_construct_of_17_3_in_a_query_1_fails_with_its_data() {
    let store = store();
    let old = |doc: String| doc.replace("query/1.1", "query/1");
    assert_invalid(
        &store,
        &old(filtered("", r#"{"op":"is_null","col":"doc","path":["a"]}"#)),
        C::UnknownMember,
        "/root/input/predicate/path",
        "one of op, col",
        "path",
    );
    assert_invalid(
        &store,
        &old(filtered(
            r#"{"type":"json"}"#,
            r#"{"op":"eq","col":"doc","value":{"param":0}}"#,
        )),
        C::InvalidType,
        "/params/0",
        "a type of a parameter: those of the columns but vectors and JSON, or a list of them",
        "json parameters do not exist",
    );
    assert_invalid(
        &store,
        r#"{"krummi":"query/1","table":"d","params":[],"root":{"op":"project","columns":[{"col":"doc","path":["a"],"as":"a"}],"input":{"op":"scan"}}}"#,
        C::WrongKind,
        "/root/columns/0",
        "a string",
        "an object",
    );
}
