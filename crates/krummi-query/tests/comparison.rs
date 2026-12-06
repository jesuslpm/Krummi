//! AC-PE13 and the `comparison/1` part of AC-PE17 (PE16, PE17, PE22, PE23 of the plans and explain PRD): the comparison
//! of a candidate with a reference query, its verdicts and differences, the work of C and Q, its memory budget, its
//! failures, and that Krummi does not read `comparison/1`.

mod support;

use krummi::table::collation::Collation;
use krummi::table::json::Json;
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, DocumentCode, ErrorKind, Schema, Store, StoreOptions, TableMode};
use std::sync::{Arc, Mutex};

use krummi_query::{
    DocumentKind, ExecuteOptions, ExecutionSink, Explain, Origin, Outcome, Role, compare,
    json_schema, set_args, with_altered_reference,
};
use support::documents::{plan_doc, plans_fixture};
use support::schema::valid;
use support::{member, s};

fn comparison(store: &Store, candidate: &str, reference: &str) -> krummi::Result<String> {
    let read = store.read().unwrap();
    compare(&read, candidate, reference, &ExecuteOptions::default())
}

/// The members of a comparison: its verdict and its difference.
fn verdict(document: &str) -> (&str, Option<&str>) {
    (
        member(document, "verdict").unwrap(),
        member(document, "difference"),
    )
}

fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.1","statement":{statement},"args":{args}}}"#)
}

/// The rows of `c` of a country, by `id`, at most `$1`, with their `id` and `created`.
const BY_COUNTRY: &str = r#"{"krummi":"query/1","table":"c","params":[{"type":"string"},{"type":"u64"}],"root":{"op":"project","columns":["id","created"],"input":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"eq","col":"country","value":{"param":0}},"input":{"op":"scan"}}}}}}"#;

fn reference(args: &str) -> String {
    execution(BY_COUNTRY, args).replace("execution/1.1", "execution/1")
}

/// A plan over `c` with the parameters of [`BY_COUNTRY`].
fn candidate(store: &Store, columns: &[&str], indexes: &[&str], root: &str, args: &str) -> String {
    let params = r#"[{"type":"string"},{"type":"u64"}]"#;
    execution(&plan_doc(store, columns, indexes, params, root), args)
}

/// The plan by the index `ix_country`.
const BY_INDEX: &str = r#"{"op":"project","columns":["id","created"],"input":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"id","desc":false,"nulls":"last"}],"input":{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["created","id"]}}}}"#;

#[test]
fn ac_pe13_the_verdicts_and_the_first_difference_of_each_candidate() {
    let store = plans_fixture();
    let reference = reference(r#"["ES","3"]"#);
    let index_columns = ["country", "created", "id", "status"];
    let by_index = candidate(
        &store,
        &index_columns,
        &["ix_country"],
        BY_INDEX,
        r#"["ES","3"]"#,
    );
    let result = comparison(&store, &by_index, &reference).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));

    let unfiltered = r#"{"op":"project","columns":["id","created"],"input":{"op":"limit","count":{"param":1},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["created","id"]}}}"#;
    let unfiltered = execution(
        &plan_doc(
            &store,
            &["created", "id"],
            &[],
            r#"[{"type":"u64"}]"#,
            &unfiltered.replace("\"param\":1", "\"param\":0"),
        ),
        r#"["3"]"#,
    );
    let result = comparison(&store, &unfiltered, &reference).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"row","row":["2","20"]}"#)
        )
    );

    let other_columns = BY_INDEX.replace(r#"["id","created"]"#, r#"["id","status"]"#);
    let other_columns =
        other_columns.replace(r#""cols":["created","id"]"#, r#""cols":["id","status"]"#);
    let other_columns = candidate(
        &store,
        &["country", "id", "status"],
        &["ix_country"],
        &other_columns,
        r#"["ES","3"]"#,
    );
    let result = comparison(&store, &other_columns, &reference).unwrap();
    assert_eq!(
        verdict(&result),
        ("\"not_admissible\"", Some(r#"{"kind":"columns"}"#))
    );

    let fewer = candidate(
        &store,
        &index_columns,
        &["ix_country"],
        BY_INDEX,
        r#"["ES","2"]"#,
    );
    let result = comparison(&store, &fewer, &reference).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"count","expected":"3","found":"2"}"#)
        )
    );

    let other_order = BY_INDEX.replace(r#""desc":false"#, r#""desc":true"#);
    let other_order = candidate(
        &store,
        &index_columns,
        &["ix_country"],
        &other_order,
        r#"["ES","3"]"#,
    );
    let result = comparison(&store, &other_order, &reference).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"order","position":"0"}"#)
        )
    );

    // The test hook of PE23 drops the last row of Q: the engine is at fault, whatever the candidate.
    let result = with_altered_reference(|| comparison(&store, &by_index, &reference)).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"engine_defect\"",
            Some(r#"{"kind":"count","expected":"3","found":"2"}"#)
        )
    );
    let result = comparison(&store, &by_index, &reference).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));
}

#[test]
fn ac_pe13_candidate_and_reference_give_the_work_of_the_explanations_of_c_and_q() {
    let store = plans_fixture();
    let reference = reference(r#"["ES","3"]"#);
    let index_columns = ["country", "created", "id", "status"];
    let by_index = candidate(
        &store,
        &index_columns,
        &["ix_country"],
        BY_INDEX,
        r#"["ES","3"]"#,
    );
    let result = comparison(&store, &by_index, &reference).unwrap();
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let explained = |statement: &str| {
        let statement = krummi_query::prepare(&read, statement).unwrap();
        let mut args = statement.args();
        set_args(&mut args, r#"["ES","3"]"#).unwrap();
        let explanation = statement
            .explain(&read, Explain::Executed(&args, &options))
            .unwrap();
        let execution = explanation.diagnostics.execution.unwrap();
        (execution.rows_examined, execution.pages)
    };
    let work = |document: &str| {
        let value: serde_json::Value = serde_json::from_str(document).unwrap();
        let number = |name: &str| value[name].as_str().unwrap().parse::<u64>().unwrap();
        (number("rows_examined"), number("pages"))
    };
    let index_plan = plan_doc(
        &store,
        &index_columns,
        &["ix_country"],
        r#"[{"type":"string"},{"type":"u64"}]"#,
        BY_INDEX,
    );
    let c = explained(&index_plan);
    let q = explained(BY_COUNTRY);
    assert_eq!(work(member(&result, "candidate").unwrap()), c);
    assert_eq!(work(member(&result, "reference").unwrap()), q);
    assert!(c.0 > 0 && c.1 > 0 && q.0 > 0 && q.1 > 0, "{c:?} {q:?}");
}

/// The rows of a table of [`ranked`]: `(id, label, rank)`.
type Ranked<'a> = &'a [(i64, &'a str, i32)];

/// A store with the tables `name (id i64 key, label string ci, rank i32)` and `rows` in each.
fn ranked(tables: &[(&str, Ranked<'_>)]) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    for (name, rows) in tables {
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("label", ColumnType::String).with_collation(Collation::Ci),
                Column::new("rank", ColumnType::I32),
            ],
            &["id"],
        );
        let table = write
            .open_table_with(name, TableMode::CreateNew(&schema))
            .unwrap();
        for &(id, label, rank) in *rows {
            write
                .insert_row(
                    &table,
                    &[
                        ("id", Value::I64(id)),
                        ("label", s(label)),
                        ("rank", Value::I32(rank)),
                    ],
                )
                .unwrap();
        }
    }
    write.commit().unwrap();
    store
}

/// A `plan/1` document over the table `table` of `store`, pinning `columns`.
fn plan_over(store: &Store, table: &str, columns: &[&str], params: &str, root: &str) -> String {
    let read = store.read().unwrap();
    let schema = read.describe_table(table).unwrap();
    let mut names = columns.to_vec();
    names.sort_unstable();
    let pinned: Vec<String> = (names.iter())
        .map(|n| format!(r#""{n}":"{:016x}""#, schema.column(n).unwrap().id))
        .collect();
    format!(
        r#"{{"krummi":"plan/1","refs":[{{"table":"{table}","id":"{:016x}","schema_state":"{:016x}","schema_version":{},"columns":{{{}}},"indexes":{{}}}}],"params":{params},"root":{root}}}"#,
        schema.table_id(),
        schema.schema_state(),
        schema.version(),
        pinned.join(",")
    )
}

#[test]
fn ac_pe13_rows_with_the_same_sort_keys_may_come_in_any_order_and_others_not() {
    let store = ranked(&[
        ("two", &[(1, "x", 1), (2, "y", 2)]),
        ("three", &[(1, "x", 1), (2, "y", 2), (3, "z", 2)]),
        ("labels", &[(1, "a", 1), (2, "b", 1), (3, "a", 2)]),
    ]);
    // By `rank`, only `id`: [2,1] when the rank of 1 is lower than that of 2 is out of order at 0.
    let by_rank = |table: &str| {
        format!(
            r#"{{"krummi":"execution/1","statement":{{"krummi":"query/1","table":"{table}","params":[],"root":{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"rank"}}],"input":{{"op":"scan"}}}}}}}},"args":[]}}"#
        )
    };
    let sorted = |table: &str, keys: &str| {
        let root = format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":{keys},"input":{{"op":"table_scan","table":"{table}","ranges":[{{}}],"dir":"forward","cols":["id","rank"]}}}}}}"#
        );
        execution(
            &plan_over(&store, table, &["id", "rank"], "[]", &root),
            "[]",
        )
    };
    let descending = sorted("two", r#"[{"col":"rank","desc":true,"nulls":"last"}]"#);
    let result = comparison(&store, &descending, &by_rank("two")).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"order","position":"0"}"#)
        )
    );
    // Two rows with the same rank swapped: [1,3,2].
    let swapped = sorted(
        "three",
        r#"[{"col":"rank","desc":false,"nulls":"last"},{"col":"id","desc":true,"nulls":"last"}]"#,
    );
    let result = comparison(&store, &swapped, &by_rank("three")).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));

    // By `rank`, the first two, only `label`: ["a","a"] is out of order at 1, where R's group has only "b" left.
    let first_labels = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"labels","params":[{"type":"u64"}],"root":{"op":"project","columns":["label"],"input":{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"rank"}],"input":{"op":"scan"}}}}},"args":["2"]}"#;
    let root = r#"{"op":"project","columns":["label"],"input":{"op":"filter","predicate":{"op":"eq","col":"label","value":{"param":0}},"input":{"op":"table_scan","table":"labels","ranges":[{}],"dir":"forward","cols":["label"]}}}"#;
    let a_a = execution(
        &plan_over(
            &store,
            "labels",
            &["id", "label"],
            r#"[{"type":"string"}]"#,
            root,
        ),
        r#"["a"]"#,
    );
    let result = comparison(&store, &a_a, first_labels).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"order","position":"1"}"#)
        )
    );
}

#[test]
fn ac_pe13_a_min_of_ci_text_is_compared_by_its_folded_form() {
    let store = ranked(&[("m", &[(1, "a", 1), (2, "A", 2)])]);
    let min = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"m","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"min","col":"label","as":"low"}],"input":{"op":"scan"}}},"args":[]}"#;
    // The candidate takes the minimum of the second row only, which is another row with the same folded form.
    let root = r#"{"op":"aggregate","aggregates":[{"fn":"min","col":"label","as":"low"}],"input":{"op":"filter","predicate":{"op":"eq","col":"rank","value":{"param":0}},"input":{"op":"table_scan","table":"m","ranges":[{}],"dir":"forward","cols":["label","rank"]}}}"#;
    let plan = plan_over(
        &store,
        "m",
        &["id", "label", "rank"],
        r#"[{"type":"i32"}]"#,
        root,
    );
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let rows = |document: &str| {
        let result = krummi_query::execute_bounded(&read, document, 10, &options).unwrap();
        member(&result, "rows").unwrap().to_owned()
    };
    let (reference_rows, candidate_rows) = (rows(min), rows(&execution(&plan, "[2]")));
    assert_ne!(reference_rows, candidate_rows);
    assert_eq!(candidate_rows, r#"[["A"]]"#);
    let result = compare(&read, execution(&plan, "[2]"), min, &options).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));
    // Another text is not.
    let other = execution(&plan, "[3]");
    let result = compare(&read, other, min, &options).unwrap();
    assert_eq!(
        verdict(&result),
        ("\"not_admissible\"", Some(r#"{"kind":"row","row":[null]}"#))
    );
}

#[test]
fn ac_pe13_a_stored_json_null_is_not_a_null_of_the_column() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    for (name, j) in [
        ("nulls", Value::Null),
        ("documents", Value::Json(Json::new("null"))),
    ] {
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("j", ColumnType::Json),
            ],
            &["id"],
        );
        let table = write
            .open_table_with(name, TableMode::CreateNew(&schema))
            .unwrap();
        write
            .insert_row(&table, &[("id", Value::I64(1)), ("j", j)])
            .unwrap();
    }
    write.commit().unwrap();
    let reference = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"nulls","params":[],"root":{"op":"scan"}},"args":[]}"#;
    let root = r#"{"op":"table_scan","table":"documents","ranges":[{}],"dir":"forward","cols":["id","j"]}"#;
    let documents = execution(
        &plan_over(&store, "documents", &["id", "j"], "[]", root),
        "[]",
    );
    let result = comparison(&store, &documents, reference).unwrap();
    assert_eq!(
        verdict(&result),
        (
            "\"not_admissible\"",
            Some(r#"{"kind":"row","row":["1",null]}"#)
        )
    );
    // The same rows compare equal.
    let nulls = execution(
        &plan_over(
            &store,
            "nulls",
            &["id", "j"],
            "[]",
            &root.replace("documents", "nulls"),
        ),
        "[]",
    );
    let result = comparison(&store, &nulls, reference).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));
}

const ALL_T: &str = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}},"args":[]}"#;

#[test]
fn ac_pe13_results_past_the_memory_of_the_reference_fail_without_a_path() {
    let store = support::numbers(1_000);
    let limited = ALL_T.replace(
        r#""args":[]"#,
        r#""args":[],"limits":{"memory_bytes":"65536"}"#,
    );
    let error = comparison(&store, ALL_T, &limited).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    let q = error.query().unwrap();
    assert_eq!(q.path, None);
    // As a budget of an execution (CU19): its value in `expected`, its name in `found`.
    assert_eq!(q.expected, Some(krummi::Detail::text("65536")));
    assert_eq!(q.found, Some(krummi::Detail::text("memory_bytes")));
    // Within the store's default budget, the same comparison is admissible.
    let result = comparison(&store, ALL_T, ALL_T).unwrap();
    assert_eq!(verdict(&result), ("\"admissible\"", None));
}

#[test]
fn ac_pe13_a_failing_candidate_is_not_admissible_and_a_failing_reference_fails_the_call() {
    let store = support::numbers(1_000);
    let sorted = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"name"}],"input":{"op":"scan"}}},"args":[],"limits":{"memory_bytes":"4096","spill_bytes":"0"}}"#;
    let reference = sorted.replace(r#","limits":{"memory_bytes":"4096","spill_bytes":"0"}"#, "");
    let result = comparison(&store, sorted, &reference).unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["verdict"], "not_admissible");
    assert_eq!(value["difference"]["kind"], "error");
    assert_eq!(value["difference"]["error"]["class"], "limit_exceeded");
    // The execution's own budget error, in the form the comparison's budget error has.
    assert_eq!(value["difference"]["error"]["expected"], "4096");
    assert_eq!(value["difference"]["error"]["found"], "memory_bytes");
    assert_eq!(
        value["difference"]["error"]["path"],
        "/candidate/statement/root"
    );
    // What it did until it failed.
    let examined: u64 = value["candidate"]["rows_examined"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(examined > 0, "{result}");

    // A candidate that does not prepare, with its path, and no work.
    let missing = ALL_T.replace(
        r#"{"op":"scan"}"#,
        r#"{"op":"project","columns":["missing"],"input":{"op":"scan"}}"#,
    );
    let result = comparison(&store, &missing, ALL_T).unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["verdict"], "not_admissible");
    assert_eq!(
        value["difference"]["error"]["path"],
        "/candidate/statement/root/columns/0"
    );
    assert_eq!(
        value["candidate"],
        serde_json::json!({"rows_examined":"0","pages":"0","duration_us":"0"})
    );

    // A reference that fails fails the call, under `/reference`.
    let bad_args = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}},"args":["x"]}"#;
    let error = comparison(&store, ALL_T, bad_args).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/reference/args/0")
    );
    let limited = sorted
        .replace("spill_bytes", "rows_examined")
        .replace("4096", "10");
    let error = comparison(&store, ALL_T, &limited).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    let path = error.query().unwrap().path.as_deref().unwrap().to_owned();
    assert!(path.starts_with("/reference"), "{path}");

    // A reference that is a plan.
    let store = plans_fixture();
    let plan = candidate(
        &store,
        &["country", "created", "id", "status"],
        &["ix_country"],
        BY_INDEX,
        r#"["ES","3"]"#,
    );
    let error = comparison(&store, &plan, &plan).unwrap_err();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(DocumentCode::UnsupportedVersion));
    assert_eq!(q.path.as_deref(), Some("/reference/statement/krummi"));
}

/// A cancellation of C fails the call rather than make C not admissible: the token is cancelled when Q ends, from the
/// sink, so R and Q run to their end and C is cancelled.
#[test]
fn ac_pe13_a_cancelled_candidate_fails_the_call() {
    let token = krummi_query::CancelToken::new();
    let ended: Arc<Mutex<Vec<(Origin, &'static str)>>> = Arc::default();
    let (cancel, kept) = (token.clone(), Arc::clone(&ended));
    let sink = ExecutionSink::new(move |record| {
        let outcome = match record.outcome {
            Outcome::Finished => "finished",
            Outcome::Failed(_) => "failed",
            Outcome::Cancelled => "cancelled",
            Outcome::Dropped => "dropped",
        };
        kept.lock().unwrap().push((record.origin, outcome));
        if record.origin == Origin::Compare(Role::Query) {
            cancel.cancel();
        }
    });
    let store = support::numbers_with(
        100,
        &StoreOptions {
            execution_sink: Some(sink),
            ..StoreOptions::default()
        },
    );
    let read = store.read().unwrap();
    let options = ExecuteOptions {
        cancel: Some(token),
        ..ExecuteOptions::default()
    };
    let error = compare(&read, ALL_T, ALL_T, &options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    // C failed its checks before it started: it gives no record (PE20).
    assert_eq!(
        *ended.lock().unwrap(),
        [
            (Origin::Compare(Role::Reference), "finished"),
            (Origin::Compare(Role::Query), "finished")
        ]
    );
}

#[test]
fn ac_pe17_the_json_schema_of_comparison_validates_its_documents_and_refuses_others() {
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Comparison)).unwrap();
    let store = plans_fixture();
    let reference = reference(r#"["ES","3"]"#);
    let index_columns = ["country", "created", "id", "status"];
    let mut documents = Vec::new();
    for (root, args) in [
        (BY_INDEX.to_owned(), r#"["ES","3"]"#),
        (BY_INDEX.to_owned(), r#"["ES","2"]"#),
        (
            BY_INDEX.replace(r#""desc":false"#, r#""desc":true"#),
            r#"["ES","3"]"#,
        ),
        (
            BY_INDEX.replace("ix_country", "ix_nothing"),
            r#"["ES","3"]"#,
        ),
    ] {
        let c = candidate(&store, &index_columns, &["ix_country"], &root, args);
        documents.push(comparison(&store, &c, &reference).unwrap());
    }
    let c = candidate(
        &store,
        &index_columns,
        &["ix_country"],
        BY_INDEX,
        r#"["ES","3"]"#,
    );
    documents.push(with_altered_reference(|| comparison(&store, &c, &reference)).unwrap());
    let kinds: Vec<&str> = documents.iter().map(|d| verdict(d).0).collect();
    assert_eq!(
        kinds,
        [
            "\"admissible\"",
            "\"not_admissible\"",
            "\"not_admissible\"",
            "\"not_admissible\"",
            "\"engine_defect\""
        ]
    );
    for document in &documents {
        assert!(
            valid(&schema, &serde_json::from_str(document).unwrap()),
            "{document}"
        );
    }
    let work = r#"{"rows_examined":"1","pages":"2","duration_us":"3"}"#;
    let wrong = |text: String| !valid(&schema, &serde_json::from_str(&text).unwrap());
    assert!(wrong(format!(
        r#"{{"krummi":"comparison/1","verdict":"admissible","difference":{{"kind":"columns"}},"candidate":{work},"reference":{work}}}"#
    )));
    assert!(wrong(format!(
        r#"{{"krummi":"comparison/1","verdict":"not_admissible","candidate":{work},"reference":{work}}}"#
    )));
    assert!(wrong(format!(
        r#"{{"krummi":"comparison/1","verdict":"not_admissible","difference":{{"kind":"order","position":1}},"candidate":{work},"reference":{work}}}"#
    )));
    assert!(wrong(format!(
        r#"{{"krummi":"comparison/1","verdict":"same","candidate":{work},"reference":{work}}}"#
    )));
}

#[test]
fn ac_pe22_krummi_does_not_read_a_comparison() {
    let store = support::numbers(10);
    let result = comparison(&store, ALL_T, ALL_T).unwrap();
    support::not_read_anywhere(&store, &result, ALL_T);
}
