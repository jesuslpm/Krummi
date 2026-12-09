//! Plan documents through their validation (PE2–PE7, PE22 of the plans and explain PRD): AC-PE1, AC-PE4, AC-PE5 and
//! the part of AC-PE18 on validating without executing. Their executions are in `plan_execution.rs`.

mod support;

use krummi::query::{PrepareLimits, QueryLimits};
use krummi::{Detail, DocumentCode as C, ErrorKind, IndexDefinition, IndexKey, IndexMode, Store};
use krummi::{StoreOptions, table::value::ColumnType};
use krummi_query::with_reader_version;
use support::documents::{PLANS, plan_doc, plan_refs, plans_fixture, plans_fixture_with};
use support::{rows, rows_text};

/// The class, code, path, `expected` and `found` of an error.
type Shape = (
    ErrorKind,
    Option<C>,
    Option<String>,
    Option<Detail>,
    Option<Detail>,
);

fn shape(error: &krummi::Error) -> Shape {
    let q = error.query().expect("a query error");
    (
        q.class,
        q.code,
        q.path.as_deref().map(str::to_owned),
        q.expected.clone(),
        q.found.clone(),
    )
}

fn t(text: &str) -> Option<Detail> {
    Some(Detail::text(text))
}

fn json(text: &str) -> Option<Detail> {
    Some(Detail::Json(text.into()))
}

/// The error of validating `doc` in a new read transaction of `store`.
fn fails(store: &Store, doc: &str) -> Shape {
    let read = store.read().unwrap();
    shape(
        &krummi_query::validate(&read, doc)
            .err()
            .unwrap_or_else(|| panic!("{doc} is valid")),
    )
}

/// An invalid document error with `code` at `path`, and its `expected` and `found`.
fn invalid(code: C, path: &str, expected: Option<Detail>, found: Option<Detail>) -> Shape {
    (
        ErrorKind::InvalidDocument,
        Some(code),
        Some(path.to_owned()),
        expected,
        found,
    )
}

/// A different schema error at `path`.
fn different(path: &str, expected: Option<Detail>, found: Option<Detail>) -> Shape {
    (
        ErrorKind::DifferentSchema,
        None,
        Some(path.to_owned()),
        expected,
        found,
    )
}

const SCAN: &str =
    r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","name"]}"#;

/// A plan that reads `id` and `name` of the whole table with `params` and `root`.
fn plan(store: &Store, params: &str, root: &str) -> String {
    plan_doc(store, &["id", "name"], &[], params, root)
}

#[test]
fn ac_pe1_the_reference_plans_validate_and_rewrite_with_the_same_bytes() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    for reference in PLANS {
        let doc = reference.plan(&store);
        assert_eq!(krummi_query::validate(&read, &doc).unwrap(), doc);
        assert_eq!(krummi_query::rewrite(&doc).unwrap(), doc);
        let execution = reference.execution(&store);
        assert_eq!(krummi_query::rewrite(&execution).unwrap(), execution);
    }
}

#[test]
fn ac_pe1_the_reference_plans_execute_with_their_rows() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    for reference in PLANS {
        // As an execution document, and prepared as a statement with the same values.
        let execution = reference.execution(&store);
        let mut cursor = krummi_query::execute(&read, &execution, &Default::default())
            .unwrap_or_else(|e| panic!("{execution}: {e}"));
        assert_eq!(rows_text(&rows(&mut cursor)), reference.rows, "{execution}");
        let statement = krummi_query::prepare(&read, reference.plan(&store)).unwrap();
        let mut args = statement.args();
        krummi_query::set_args(&mut args, reference.args).unwrap();
        let mut cursor = statement
            .execute(&read, &args, &Default::default())
            .unwrap();
        assert_eq!(rows_text(&rows(&mut cursor)), reference.rows, "{execution}");
    }
}

#[test]
fn ac_pe1_rewriting_writes_krummis_form_without_normalizing() {
    let store = plans_fixture();
    let refs = plan_refs(&store, &["id", "status"], &[]);
    // Members out of order, refs pinned out of the order of their bytes, the optional members of order keys missing.
    let (columns, rest) = refs.split_once(r#""columns":{"#).unwrap();
    let (pinned, rest) = rest.split_once('}').unwrap();
    let (id, status) = pinned.split_once(',').unwrap();
    let shuffled = format!(r#"{columns}"columns":{{{status},{id}}}{rest}"#);
    let given = format!(
        r#"{{"root":{{"input":{{"cols":["status","id"],"dir":"backward","ranges":[{{}}],"table":"c","op":"table_scan"}},"keys":[{{"col":"status"}}],"op":"sort"}},"params":[],"refs":{shuffled},"krummi":"plan/1"}}"#
    );
    let expected = format!(
        r#"{{"krummi":"plan/1","refs":{refs},"params":[],"root":{{"op":"sort","keys":[{{"col":"status","desc":false,"nulls":"first"}}],"input":{{"op":"table_scan","table":"c","ranges":[{{}}],"dir":"backward","cols":["status","id"]}}}}}}"#
    );
    assert_eq!(krummi_query::rewrite(&given).unwrap(), expected);
    // Validating returns the same form: a plan is not normalized (PE22).
    let read = store.read().unwrap();
    assert_eq!(krummi_query::validate(&read, &given).unwrap(), expected);
}

#[test]
fn ac_pe1_an_execution_is_written_with_the_lowest_version_that_has_its_statement() {
    let store = plans_fixture();
    let reference = &PLANS[1];
    let plan = reference.plan(&store);
    let args = reference.args;
    // A query is written as execution/1, also when the document says execution/1.1.
    let query = r#"{"krummi":"query/1","table":"c","params":[],"root":{"op":"scan"}}"#;
    let with_query =
        |version: &str| format!(r#"{{"krummi":"{version}","statement":{query},"args":[]}}"#);
    assert_eq!(
        krummi_query::rewrite(with_query("execution/1.1")).unwrap(),
        with_query("execution/1")
    );
    // execution/1 with a plan fails at the version of its statement.
    let old = format!(r#"{{"krummi":"execution/1","statement":{plan},"args":{args}}}"#);
    let error = krummi_query::rewrite(&old).err().unwrap();
    assert_eq!(
        shape(&error),
        invalid(
            C::UnsupportedVersion,
            "/statement/krummi",
            t("query/1 at most; a plan from execution/1.1 on"),
            t("plan/1"),
        )
    );
    let read = store.read().unwrap();
    let error = krummi_query::execute(&read, &old, &Default::default())
        .err()
        .unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::UnsupportedVersion));
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/statement/krummi")
    );
}

#[test]
fn ac_pe1_preparing_an_explanation_a_result_or_a_comparison_fails_with_unsupported_version() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    for kind in ["explain/1", "result/1", "comparison/1"] {
        let doc = format!(r#"{{"krummi":"{kind}"}}"#);
        let error = krummi_query::prepare(&read, &doc).err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(C::UnsupportedVersion), "{kind}");
        assert_eq!(q.path.as_deref(), Some("/krummi"), "{kind}");
        assert_eq!(q.found, t(kind), "{kind}");
    }
}

#[test]
fn ac_pe18_validating_without_executing_a_plan_and_another_kind_of_document() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let reference = &PLANS[3];
    let doc = reference.plan(&store);
    // A plan comes back in Krummi's form, not normalized: its unordered ranges stay as they are.
    let spaced = doc.replace(',', ", ");
    assert_eq!(krummi_query::validate(&read, &spaced).unwrap(), doc);
    for other in [
        reference.execution(&store),
        r#"{"krummi":"store/1","tables":[]}"#.to_owned(),
        r#"{"krummi":"explain/1"}"#.to_owned(),
    ] {
        let error = krummi_query::validate(&read, &other).err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(C::UnsupportedVersion), "{other}");
        assert_eq!(q.path.as_deref(), Some("/krummi"), "{other}");
    }
}

/// A plan over the table `c` that pins `columns` and `indexes`, with `params` and `root`.
fn p(store: &Store, columns: &[&str], indexes: &[&str], params: &str, root: &str) -> String {
    plan_doc(store, columns, indexes, params, root)
}

/// The plans of AC-PE4 over [`plans_fixture`]: each one with what it fails with.
fn cases(store: &Store) -> Vec<(&'static str, String, Shape)> {
    let good = plan(store, "[]", SCAN);
    let scan = |ranges: &str, cols: &str| {
        format!(
            r#"{{"op":"table_scan","table":"c","ranges":{ranges},"dir":"forward","cols":{cols}}}"#
        )
    };
    let ix = |index: &str, ranges: &str, cols: &str| {
        format!(
            r#"{{"op":"index_scan","index":"{index}","ranges":{ranges},"dir":"forward","cols":{cols}}}"#
        )
    };
    let id = &["id"][..];
    let i64p = r#"[{"type":"i64"}]"#;
    vec![
        (
            "dup",
            good.replace(r#""dir":"forward""#, r#""dir":"forward","dir":"forward""#),
            invalid(
                C::DuplicateMember,
                "/root",
                t("members with different names"),
                t("dir"),
            ),
        ),
        (
            "version",
            good.replace("plan/1", "plan/2"),
            invalid(
                C::UnsupportedVersion,
                "/krummi",
                t("plan/1.1 at most"),
                t("plan/2"),
            ),
        ),
        (
            "unknown_member",
            good.replace(r#""dir":"forward""#, r#""dir":"forward","est_rows":3"#),
            invalid(
                C::UnknownMember,
                "/root/est_rows",
                t("one of op, table, ranges, dir, cols"),
                t("est_rows"),
            ),
        ),
        (
            "missing_member",
            good.replace(r#","dir":"forward""#, ""),
            invalid(C::MissingMember, "/root", t("dir"), t("no member dir")),
        ),
        (
            "unknown_op",
            plan(store, "[]", r#"{"op":"hash_join","inputs":[]}"#),
            invalid(
                C::UnknownOp,
                "/root/op",
                t(
                    "table_scan, index_scan, key_lookup, filter, project, sort, limit, aggregate, top_k, key_union or key_intersect",
                ),
                t("hash_join"),
            ),
        ),
        (
            "wrong_kind_dir",
            good.replace(r#""dir":"forward""#, r#""dir":1"#),
            invalid(C::WrongKind, "/root/dir", t("a string"), t("a number")),
        ),
        (
            "option_dir",
            good.replace(r#""dir":"forward""#, r#""dir":"sideways""#),
            invalid(
                C::InvalidOption,
                "/root/dir",
                t("forward or backward"),
                t("sideways"),
            ),
        ),
        (
            "option_is_null",
            p(
                store,
                id,
                &[],
                "[]",
                &scan(r#"[{"eq":[{"is_null":false}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidOption,
                "/root/ranges/0/eq/0/is_null",
                t("true"),
                json("false"),
            ),
        ),
        (
            "invalid_type",
            p(
                store,
                id,
                &[],
                r#"[{"type":"vector"}]"#,
                &scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidType,
                "/params/0",
                t(
                    "a type of a parameter: those of the columns but vectors and JSON, or a list of them",
                ),
                t("vector parameters do not exist"),
            ),
        ),
        (
            "arity_ranges",
            p(store, id, &[], "[]", &scan("[]", r#"["id"]"#)),
            invalid(
                C::InvalidArity,
                "/root/ranges",
                t("at least one interval"),
                t("an empty array"),
            ),
        ),
        (
            "arity_eq",
            p(store, id, &[], "[]", &scan(r#"[{"eq":[]}]"#, r#"["id"]"#)),
            invalid(
                C::InvalidArity,
                "/root/ranges/0/eq",
                t("at least one value"),
                t("an empty array"),
            ),
        ),
        (
            "arity_lower",
            p(
                store,
                id,
                &[],
                "[]",
                &scan(r#"[{"lower":[]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidArity,
                "/root/ranges/0/lower",
                t("at least one bound"),
                t("an empty array"),
            ),
        ),
        (
            "arity_upper",
            p(
                store,
                id,
                &[],
                "[]",
                &scan(r#"[{"upper":[]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidArity,
                "/root/ranges/0/upper",
                t("at least one bound"),
                t("an empty array"),
            ),
        ),
        (
            "arity_lookup_cols",
            p(
                store,
                id,
                &[],
                "[]",
                &format!(
                    r#"{{"op":"key_lookup","table":"c","cols":[],"input":{}}}"#,
                    scan("[{}]", r#"["id"]"#)
                ),
            ),
            invalid(
                C::InvalidArity,
                "/root/cols",
                t("at least one column"),
                t("an empty array"),
            ),
        ),
        (
            "arity_inputs",
            p(
                store,
                id,
                &[],
                "[]",
                &format!(
                    r#"{{"op":"key_union","inputs":[{}]}}"#,
                    scan("[{}]", r#"["id"]"#)
                ),
            ),
            invalid(
                C::InvalidArity,
                "/root/inputs",
                t("at least two operators"),
                t("one operator"),
            ),
        ),
        (
            "bound_missing_inclusive",
            p(
                store,
                id,
                &[],
                i64p,
                &scan(r#"[{"lower":[{"value":{"param":0}}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::MissingMember,
                "/root/ranges/0/lower/0",
                t("inclusive"),
                t("no member inclusive"),
            ),
        ),
        (
            "param_ref",
            p(
                store,
                id,
                &[],
                "[]",
                &scan(r#"[{"eq":[{"param":3}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidParamRef,
                "/root/ranges/0/eq/0",
                t("a parameter below 0"),
                t("3"),
            ),
        ),
        (
            "unused_param",
            p(store, id, &[], i64p, &scan("[{}]", r#"["id"]"#)),
            invalid(
                C::UnusedParam,
                "/params/0",
                t("a parameter that the plan uses"),
                t("parameter 0"),
            ),
        ),
        (
            "duplicate_name",
            p(store, id, &[], "[]", &scan("[{}]", r#"["id","id"]"#)),
            invalid(
                C::DuplicateName,
                "/root/cols/1",
                t("a column not named before"),
                t("id"),
            ),
        ),
        (
            "invalid_name",
            p(
                store,
                id,
                &[],
                "[]",
                &format!(
                    r#"{{"op":"aggregate","aggregates":[{{"fn":"count","as":""}}],"input":{}}}"#,
                    scan("[{}]", "[]")
                ),
            ),
            invalid(
                C::InvalidName,
                "/root/aggregates/0/as",
                t("a column name of 1 to 1,024 bytes"),
                t(""),
            ),
        ),
        (
            "refs_identity",
            good.replacen(r#""id":""#, r#""id":"XYZ","x":""#, 1),
            invalid(
                C::InvalidRefs,
                "/refs/0/id",
                t("16 lowercase hexadecimal digits"),
                t("XYZ"),
            ),
        ),
        (
            "refs_version",
            {
                let r = plan_refs(store, &["id", "name"], &[]);
                let v = r
                    .split(r#""schema_version":"#)
                    .nth(1)
                    .unwrap()
                    .split(',')
                    .next()
                    .unwrap()
                    .to_owned();
                good.replace(
                    &format!(r#""schema_version":{v}"#),
                    r#""schema_version":-1"#,
                )
            },
            invalid(
                C::InvalidRefs,
                "/refs/0/schema_version",
                t("a non-negative integer"),
                json("-1"),
            ),
        ),
        (
            "refs_two",
            {
                let r = plan_refs(store, &["id", "name"], &[]);
                let inner = &r[1..r.len() - 1];
                good.replace(&r, &format!("[{inner},{inner}]"))
            },
            invalid(
                C::InvalidRefs,
                "/refs",
                t("exactly one table"),
                t("2 tables"),
            ),
        ),
        (
            "refs_table_name",
            plan(
                store,
                "[]",
                &SCAN.replace(r#""table":"c""#, r#""table":"d""#),
            ),
            invalid(
                C::InvalidRefs,
                "/root/table",
                t("the table of refs, c"),
                t("d"),
            ),
        ),
        (
            "refs_index_missing",
            p(
                store,
                &["country", "id", "status"],
                &[],
                "[]",
                &ix("ix_country", "[{}]", r#"["id"]"#),
            ),
            invalid(
                C::InvalidRefs,
                "/root/index",
                t("an index of refs: "),
                t("ix_country"),
            ),
        ),
        (
            "refs_index_unused",
            p(store, &["id", "name"], &["ix_created"], "[]", SCAN),
            invalid(
                C::InvalidRefs,
                "/refs/0/indexes/ix_created",
                t("an index that the plan uses"),
                t("ix_created"),
            ),
        ),
        (
            "refs_col_missing",
            plan(store, "[]", &scan("[{}]", r#"["id","status"]"#)),
            invalid(
                C::InvalidRefs,
                "/root/cols/1",
                t("a column of refs: id, name"),
                t("status"),
            ),
        ),
        (
            "refs_columns_inexact",
            p(store, &["id", "name", "status"], &[], "[]", SCAN),
            invalid(
                C::InvalidRefs,
                "/refs/0/columns",
                t(
                    "exactly the columns the plan reads, those of the primary key and those of the keys of its indexes: id, name",
                ),
                t("id, name, status"),
            ),
        ),
        (
            "refs_columns_missing_key",
            p(
                store,
                &["country", "id"],
                &["ix_country"],
                "[]",
                &ix("ix_country", "[{}]", r#"["id"]"#),
            ),
            invalid(
                C::InvalidRefs,
                "/refs/0/columns",
                t(
                    "exactly the columns the plan reads, those of the primary key and those of the keys of its indexes: country, id, status",
                ),
                t("country, id"),
            ),
        ),
        (
            "range_eq_too_long",
            p(
                store,
                id,
                &[],
                r#"[{"type":"i64"},{"type":"i64"}]"#,
                &scan(r#"[{"eq":[{"param":0},{"param":1}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::InvalidRange,
                "/root/ranges/0",
                t("at most 1 elements in eq, one per column of the key"),
                t("2 elements in eq"),
            ),
        ),
        (
            "range_bound_after_full_eq",
            p(
                store,
                id,
                &[],
                r#"[{"type":"i64"},{"type":"i64"}]"#,
                &scan(
                    r#"[{"eq":[{"param":0}],"upper":[{"value":{"param":1},"inclusive":true}]}]"#,
                    r#"["id"]"#,
                ),
            ),
            invalid(
                C::InvalidRange,
                "/root/ranges/0",
                t("no bounds, since eq fixes the 1 columns of the key"),
                t("upper"),
            ),
        ),
        (
            "type_eq",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"}]"#,
                &scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::TypeMismatch,
                "/root/ranges/0/eq/0",
                t("a parameter or a list that matches a i64 column"),
                t("a string parameter"),
            ),
        ),
        (
            "type_eq_list",
            p(
                store,
                id,
                &[],
                r#"[{"type":"list","element":{"type":"string"}}]"#,
                &scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#),
            ),
            invalid(
                C::TypeMismatch,
                "/root/ranges/0/eq/0",
                t("a parameter or a list that matches a i64 column"),
                t("a list of string parameter"),
            ),
        ),
        (
            "type_bound",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"}]"#,
                &scan(
                    r#"[{"lower":[{"value":{"param":0},"inclusive":true}]}]"#,
                    r#"["id"]"#,
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root/ranges/0/lower/0/value",
                t("a parameter that matches a i64 column"),
                t("a string parameter"),
            ),
        ),
        (
            "type_bound_list",
            p(
                store,
                id,
                &[],
                r#"[{"type":"list","element":{"type":"i64"}}]"#,
                &scan(
                    r#"[{"lower":[{"value":{"param":0},"inclusive":true}]}]"#,
                    r#"["id"]"#,
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root/ranges/0/lower/0/value",
                t("a parameter that matches a i64 column"),
                t("a list of i64 parameter"),
            ),
        ),
        (
            "type_filter",
            plan(
                store,
                i64p,
                &format!(
                    r#"{{"op":"filter","predicate":{{"op":"eq","col":"name","value":{{"param":0}}}},"input":{SCAN}}}"#
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root/predicate",
                t("a parameter that matches a string column"),
                t("eq with a i64 parameter"),
            ),
        ),
        (
            "type_sort",
            p(
                store,
                &["doc", "id"],
                &[],
                "[]",
                &format!(
                    r#"{{"op":"sort","keys":[{{"col":"doc"}}],"input":{}}}"#,
                    scan("[{}]", r#"["id","doc"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root",
                t("a column with an order"),
                t("a json column"),
            ),
        ),
        (
            "type_top_k_key",
            p(
                store,
                &["doc", "id"],
                &[],
                r#"[{"type":"u64"}]"#,
                &format!(
                    r#"{{"op":"top_k","keys":[{{"col":"doc"}}],"k":{{"param":0}},"input":{}}}"#,
                    scan("[{}]", r#"["id","doc"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root",
                t("a column with an order"),
                t("a json column"),
            ),
        ),
        (
            "type_limit",
            p(
                store,
                id,
                &[],
                i64p,
                &format!(
                    r#"{{"op":"limit","count":{{"param":0}},"input":{}}}"#,
                    scan("[{}]", r#"["id"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root",
                t("a u64 parameter"),
                t("a i64 parameter"),
            ),
        ),
        (
            "type_top_k_k",
            p(
                store,
                id,
                &[],
                r#"[{"type":"i32"}]"#,
                &format!(
                    r#"{{"op":"top_k","keys":[{{"col":"id"}}],"k":{{"param":0}},"input":{}}}"#,
                    scan("[{}]", r#"["id"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root",
                t("a u64 parameter"),
                t("a i32 parameter"),
            ),
        ),
        (
            "type_aggregate",
            plan(
                store,
                "[]",
                &format!(
                    r#"{{"op":"aggregate","aggregates":[{{"fn":"sum","col":"name","as":"s"}}],"input":{SCAN}}}"#
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root",
                t("a column that sum admits"),
                t("a string column"),
            ),
        ),
        (
            "unavailable_filter",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"}]"#,
                &format!(
                    r#"{{"op":"filter","predicate":{{"op":"eq","col":"status","value":{{"param":0}}}},"input":{}}}"#,
                    scan("[{}]", r#"["id"]"#)
                ),
            ),
            invalid(
                C::UnavailableColumn,
                "/root/predicate/col",
                t("a column its input gives: id"),
                t("status"),
            ),
        ),
        (
            "unavailable_index_cols",
            p(
                store,
                &["created", "id", "name"],
                &["ix_created"],
                "[]",
                &ix("ix_created", "[{}]", r#"["name"]"#),
            ),
            invalid(
                C::UnavailableColumn,
                "/root/cols/0",
                t("a column index ix_created gives: created, id"),
                t("name"),
            ),
        ),
        (
            "unavailable_project_over_aggregate",
            plan(
                store,
                "[]",
                &format!(
                    r#"{{"op":"project","columns":["name"],"input":{{"op":"aggregate","aggregates":[{{"fn":"count","as":"n"}}],"input":{SCAN}}}}}"#
                ),
            ),
            invalid(
                C::UnavailableColumn,
                "/root/columns/0",
                t("a column its input gives: n"),
                t("name"),
            ),
        ),
        (
            "missing_key_lookup_over_aggregate",
            p(
                store,
                &["created", "id", "name"],
                &[],
                "[]",
                &format!(
                    r#"{{"op":"key_lookup","table":"c","cols":["name"],"input":{{"op":"aggregate","aggregates":[{{"fn":"min","col":"created","as":"id"}}],"input":{}}}}}"#,
                    scan("[{}]", r#"["created"]"#)
                ),
            ),
            invalid(
                C::MissingKey,
                "/root/input",
                t("the primary key column id"),
                t("aggregate"),
            ),
        ),
        (
            "missing_key_top_k",
            plan(
                store,
                r#"[{"type":"u64"}]"#,
                &format!(
                    r#"{{"op":"top_k","keys":[{{"col":"name"}}],"k":{{"param":0}},"input":{{"op":"project","columns":["name"],"input":{SCAN}}}}}"#
                ),
            ),
            invalid(
                C::MissingKey,
                "/root/input",
                t("the primary key column id"),
                t("project"),
            ),
        ),
        (
            "missing_key_union",
            p(
                store,
                &["created", "id"],
                &["ix_created"],
                "[]",
                &format!(
                    r#"{{"op":"key_union","inputs":[{},{}]}}"#,
                    scan("[{}]", r#"["id"]"#),
                    ix("ix_created", "[{}]", r#"["created"]"#)
                ),
            ),
            invalid(
                C::MissingKey,
                "/root/inputs/1",
                t("the primary key column id"),
                t("index_scan"),
            ),
        ),
        (
            "prec_structure_over_types",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"}]"#,
                &scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#)
                    .replace(r#""cols""#, r#""x":1,"cols""#),
            ),
            invalid(
                C::UnknownMember,
                "/root/x",
                t("one of op, table, ranges, dir, cols"),
                t("x"),
            ),
        ),
        (
            "prec_binding_over_types",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"},{"type":"i64"}]"#,
                &format!(
                    r#"{{"op":"key_union","inputs":[{},{}]}}"#,
                    scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#),
                    scan(r#"[{"eq":[{"param":1},{"param":1}]}]"#, r#"["id"]"#)
                ),
            ),
            invalid(
                C::InvalidRange,
                "/root/inputs/1/ranges/0",
                t("at most 1 elements in eq, one per column of the key"),
                t("2 elements in eq"),
            ),
        ),
        (
            "prec_types_over_invariants",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"},{"type":"string"}]"#,
                &format!(
                    r#"{{"op":"filter","predicate":{{"op":"eq","col":"status","value":{{"param":0}}}},"input":{}}}"#,
                    scan(r#"[{"eq":[{"param":1}]}]"#, r#"["id"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root/input/ranges/0/eq/0",
                t("a parameter or a list that matches a i64 column"),
                t("a string parameter"),
            ),
        ),
        (
            "prec_first_of_types",
            p(
                store,
                id,
                &[],
                r#"[{"type":"string"},{"type":"i32"}]"#,
                &format!(
                    r#"{{"op":"key_union","inputs":[{},{}]}}"#,
                    scan(r#"[{"eq":[{"param":0}]}]"#, r#"["id"]"#),
                    scan(r#"[{"eq":[{"param":1}]}]"#, r#"["id"]"#)
                ),
            ),
            invalid(
                C::TypeMismatch,
                "/root/inputs/0/ranges/0/eq/0",
                t("a parameter or a list that matches a i64 column"),
                t("a string parameter"),
            ),
        ),
        (
            "prec_first_of_structure",
            good.replace(r#""dir":"forward""#, r#""dir":"sideways","y":1"#),
            invalid(
                C::InvalidOption,
                "/root/dir",
                t("forward or backward"),
                t("sideways"),
            ),
        ),
    ]
}

#[test]
fn ac_pe4_each_code_with_its_path_expected_and_found_and_the_precedence() {
    let store = plans_fixture();
    for (label, doc, expected) in cases(&store) {
        assert_eq!(fails(&store, &doc), expected, "{label}: {doc}");
    }
}

#[test]
fn ac_pe4_an_aggregate_gives_new_columns_that_a_filter_reads() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    // By an `as` that is not a column of the table, and by one named like a column of the table (`created`).
    for name in ["total", "created"] {
        let doc = p(
            &store,
            &["created", "id"],
            &[],
            r#"[{"type":"i64"}]"#,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"ge","col":"{name}","value":{{"param":0}}}},"input":{{"op":"aggregate","aggregates":[{{"fn":"sum","col":"created","as":"{name}"}}],"input":{{"op":"table_scan","table":"c","ranges":[{{}}],"dir":"forward","cols":["created"]}}}}}}"#
            ),
        );
        assert_eq!(krummi_query::validate(&read, &doc).unwrap(), doc);
    }
}

#[test]
fn ac_pe4_the_budgets_of_a_plan_document() {
    let limited = |prepare: PrepareLimits| {
        plans_fixture_with(&StoreOptions {
            queries: QueryLimits {
                prepare,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let two_ranges = |store: &Store| {
        p(
            store,
            &["id"],
            &[],
            r#"[{"type":"i64"}]"#,
            r#"{"op":"table_scan","table":"c","ranges":[{"eq":[{"param":0}]},{}],"dir":"forward","cols":["id"]}"#,
        )
    };
    // As many ranges as the budget, and one more.
    let store = limited(PrepareLimits {
        ranges: Some(2),
        ..Default::default()
    });
    let doc = two_ranges(&store);
    assert_eq!(
        krummi_query::validate(&store.read().unwrap(), &doc).unwrap(),
        doc
    );
    let store = limited(PrepareLimits {
        ranges: Some(1),
        ..Default::default()
    });
    assert_eq!(
        fails(&store, &two_ranges(&store)),
        invalid(
            C::TooManyRanges,
            "",
            t("at most 1 entries in ranges"),
            t("2 entries")
        )
    );
    // Operators and expressions count as nodes; their nesting, as depth.
    let store = limited(PrepareLimits {
        nodes: Some(2),
        ..Default::default()
    });
    let filtered = |store: &Store| {
        plan(
            store,
            r#"[{"type":"string"}]"#,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"eq","col":"name","value":{{"param":0}}}},"input":{SCAN}}}"#
            ),
        )
    };
    assert_eq!(fails(&store, &filtered(&store)).1, Some(C::TooManyNodes));
    let store = limited(PrepareLimits {
        nodes: Some(3),
        ..Default::default()
    });
    let doc = filtered(&store);
    assert_eq!(
        krummi_query::validate(&store.read().unwrap(), &doc).unwrap(),
        doc
    );
    // The root is at depth 1, its predicate and its input at 2.
    let store = limited(PrepareLimits {
        depth: Some(1),
        ..Default::default()
    });
    assert_eq!(
        fails(&store, &filtered(&store)),
        invalid(
            C::TooDeep,
            "/root/predicate",
            t("at most 1 levels of nodes and expressions"),
            t("depth")
        )
    );
    let store = limited(PrepareLimits {
        depth: Some(2),
        ..Default::default()
    });
    assert!(krummi_query::validate(&store.read().unwrap(), filtered(&store)).is_ok());
    let store = limited(PrepareLimits {
        params: Some(0),
        ..Default::default()
    });
    assert_eq!(fails(&store, &two_ranges(&store)).1, Some(C::TooManyParams));
    let store = limited(PrepareLimits {
        document_bytes: Some(10),
        ..Default::default()
    });
    assert_eq!(fails(&store, &two_ranges(&store)).1, Some(C::TooLarge));
    // A ranges budget above its hard maximum, when opening and when preparing.
    let above = PrepareLimits {
        ranges: Some(1_000_001),
        ..Default::default()
    };
    let error = Store::open_temporary(&StoreOptions {
        queries: QueryLimits {
            prepare: above,
            ..Default::default()
        },
        ..Default::default()
    })
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    let store = plans_fixture();
    let read = store.read().unwrap();
    let error = krummi_query::prepare_with(&read, two_ranges(&store), &above)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    assert_eq!(error.query().unwrap().found, t("ranges"));
    assert_eq!(error.query().unwrap().expected, t("1000000"));
    let at_max = PrepareLimits {
        ranges: Some(1_000_000),
        ..Default::default()
    };
    // At the maximum the budget is accepted, and the plan is prepared.
    assert!(krummi_query::prepare_with(&read, two_ranges(&store), &at_max).is_ok());
}

#[test]
fn ac_pe4_a_removed_operator_a_later_version_and_the_args_of_an_execution() {
    let store = plans_fixture();
    let read = store.read().unwrap();
    let reference = &PLANS[12];
    let doc = reference.plan(&store);
    assert!(doc.contains(r#""op":"top_k""#));
    with_reader_version(2, 0, &[], || {
        // A reader of 2.0 accepts plan/1 and writes its own version.
        let written = krummi_query::validate(&read, &doc).unwrap();
        assert_eq!(written, doc.replace("plan/1", "plan/2"));
    });
    with_reader_version(2, 0, &[("top_k", 2, 0)], || {
        assert_eq!(
            fails(&store, &doc),
            invalid(
                C::RemovedConstruct,
                "/root/op",
                t("a construct of the reader's version"),
                t("top_k (removed in 2.0)")
            )
        );
    });
    // An execution with fewer args than its plan has params.
    let execution = format!(r#"{{"krummi":"execution/1.1","statement":{doc},"args":[]}}"#);
    let error = krummi_query::rewrite(&execution).err().unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::InvalidArgs));
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/args"));
}

fn change(store: &Store, f: impl FnOnce(&mut krummi::WriteTransaction<'_>)) {
    let mut write = store.write().unwrap();
    f(&mut write);
    write.commit().unwrap();
}

#[test]
fn ac_pe5_a_plan_against_the_invalidation_table() {
    let store = plans_fixture();
    let reference = &PLANS[3];
    let doc = reference.plan(&store);
    let validate = |store: &Store| krummi_query::validate(&store.read().unwrap(), &doc);
    let id = |v: u64| t(&format!("{v:016x}"));
    let (table_id, state, index_id) = {
        let read = store.read().unwrap();
        let c = read.describe_table("c").unwrap();
        (
            c.table_id(),
            c.schema_state(),
            c.index("ix_country").unwrap().id,
        )
    };
    // An index created later does not invalidate it.
    change(&store, |w| {
        let c = w.open_table("c").unwrap();
        let ix = IndexDefinition::new("ix_status", vec![IndexKey::new("status")]);
        w.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    });
    assert_eq!(validate(&store).unwrap(), doc);
    // Its index dropped: null; created again: its new identity.
    change(&store, |w| {
        let c = w.open_table("c").unwrap();
        w.drop_index(&c, "ix_country").unwrap();
    });
    let error = validate(&store).err().unwrap();
    assert_eq!(
        shape(&error),
        different(
            "/refs/0/indexes/ix_country",
            id(index_id),
            Some(Detail::Null)
        )
    );
    change(&store, |w| {
        let c = w.open_table("c").unwrap();
        let ix = IndexDefinition::new(
            "ix_country",
            vec![IndexKey::new("country"), IndexKey::new("status")],
        );
        w.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    });
    let again = store
        .read()
        .unwrap()
        .describe_table("c")
        .unwrap()
        .index("ix_country")
        .unwrap()
        .id;
    assert_ne!(again, index_id);
    let error = validate(&store).err().unwrap();
    assert_eq!(
        shape(&error),
        different("/refs/0/indexes/ix_country", id(index_id), id(again))
    );
    // A schema change: its state mark, with both versions in the message.
    change(&store, |w| {
        let c = w.open_table("c").unwrap();
        w.add_column(&c, &krummi::Column::new("extra", ColumnType::Bool))
            .unwrap();
    });
    let now = store
        .read()
        .unwrap()
        .describe_table("c")
        .unwrap()
        .schema_state();
    let error = validate(&store).err().unwrap();
    assert_eq!(
        shape(&error),
        different("/refs/0/schema_state", id(state), id(now))
    );
    let message = &error.query().unwrap().message;
    assert!(
        message.contains("version 1") && message.contains("version 2"),
        "{message}"
    );
    // The table deleted: its identity, null; a tree with its name: different type.
    change(&store, |w| w.delete_table("c").unwrap());
    let error = validate(&store).err().unwrap();
    assert_eq!(
        shape(&error),
        different("/refs/0/id", id(table_id), Some(Detail::Null))
    );
    change(&store, |w| {
        w.open_tree_with("c", krummi::OpenMode::CreateNew).unwrap();
    });
    assert_eq!(
        validate(&store).err().unwrap().kind(),
        ErrorKind::DifferentTreeType
    );
}

#[test]
fn ac_pe5_a_vector_index_in_refs_is_an_index_that_does_not_exist() {
    use krummi::table::VectorMetric;
    use krummi::table::value::{VectorElement, VectorType};
    let store = plans_fixture();
    change(&store, |w| {
        let c = w.open_table("c").unwrap();
        let v = ColumnType::Vector(VectorType {
            element: VectorElement::F32,
            dimension: 2,
            cosine: false,
        });
        w.add_column(&c, &krummi::Column::new("v", v)).unwrap();
        let c = w.open_table("c").unwrap();
        w.create_vector_index(
            &c,
            &krummi::VectorIndexDefinition::new("vx", "v", VectorMetric::L2),
            IndexMode::CreateNew,
        )
        .unwrap();
    });
    let vx = store
        .read()
        .unwrap()
        .describe_table("c")
        .unwrap()
        .vector_index("vx")
        .unwrap()
        .id;
    let refs = plan_refs(&store, &["id"], &[]);
    let refs = refs.replace(
        r#""indexes":{}"#,
        &format!(r#""indexes":{{"vx":"{vx:016x}"}}"#),
    );
    let doc = format!(
        r#"{{"krummi":"plan/1","refs":{refs},"params":[],"root":{{"op":"index_scan","index":"vx","ranges":[{{}}],"dir":"forward","cols":["id"]}}}}"#
    );
    assert_eq!(
        fails(&store, &doc),
        different(
            "/refs/0/indexes/vx",
            t(&format!("{vx:016x}")),
            Some(Detail::Null)
        )
    );
}

#[test]
fn an_operator_without_op_reports_as_a_query_node_does() {
    let store = plans_fixture();
    // The same members around the missing op: the first fault in the document is the unknown member, in both kinds.
    let query = r#"{"krummi":"query/1","table":"c","params":[],"root":{"table":"c"}}"#;
    let doc = plan(&store, "[]", r#"{"table":"c"}"#);
    let unknown = |path: &str| invalid(C::UnknownMember, path, t("one of op"), t("table"));
    assert_eq!(fails(&store, query), unknown("/root/table"));
    assert_eq!(fails(&store, &doc), unknown("/root/table"));
    let query = r#"{"krummi":"query/1","table":"c","params":[],"root":{}}"#;
    let doc = plan(&store, "[]", "{}");
    let missing = invalid(C::MissingMember, "/root", t("op"), t("no member op"));
    assert_eq!(fails(&store, query), missing);
    assert_eq!(fails(&store, &doc), missing);
}

#[test]
fn rewriting_an_execution_with_a_malformed_version_fails_as_an_execution() {
    // A krummi text that starts with execution/ is read as an execution, as in 17.1; any other is read as a query.
    for (krummi, expected) in [
        ("execution/x", "execution/1.2 at most"),
        ("execution/1.", "execution/1.2 at most"),
        ("execution/9.0", "execution/1.2 at most"),
        ("execution", "query/1.1 at most"),
    ] {
        let doc = format!(r#"{{"krummi":"{krummi}","statement":{{}},"args":[]}}"#);
        let error = krummi_query::rewrite(&doc).err().unwrap();
        assert_eq!(
            shape(&error),
            invalid(C::UnsupportedVersion, "/krummi", t(expected), t(krummi)),
            "{krummi}"
        );
    }
}

/// A `plan/1` cannot read a multi-entry index (TJ14): its `index_scan` fails with `unsupported_version` at `/krummi`,
/// which only the catalog tells, once its `refs` have the index's ordinary columns, its JSON column and the primary key.
#[test]
fn a_plan_1_does_not_read_a_multi_entry_index() {
    use krummi::table::json::{JsonRead, JsonStep};
    use krummi::{ElementKey, IndexElements};
    let store = plans_fixture();
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    let elements = IndexElements::new(
        "doc",
        vec![JsonStep::Name("tags".into())],
        vec![ElementKey::new(Vec::new(), JsonRead::I64)],
    );
    let multi = IndexDefinition::new("mx", vec![IndexKey::new("country")]).with_elements(elements);
    write
        .create_index(&table, &multi, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let doc = plan_doc(
        &store,
        &["country", "doc", "id"],
        &["mx"],
        "[]",
        r#"{"op":"index_scan","index":"mx","ranges":[{}],"dir":"forward","cols":["id"]}"#,
    );
    let (class, code, path, expected, found) = fails(&store, &doc);
    assert_eq!(
        (class, code, path.as_deref(), expected, found),
        (
            ErrorKind::InvalidDocument,
            Some(C::UnsupportedVersion),
            Some("/krummi"),
            t("plan/1.1"),
            t("plan/1"),
        )
    );
}
