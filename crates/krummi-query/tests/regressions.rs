//! Regression tests of the review advisories of the first slices (L6 and L7 of the execution document): the budgets of
//! an execution document against the caller's, an `in` list used by two columns of different collations, the plan
//! cache's least used entry, and the forms of the budgets of `limits`.

mod support;

use krummi::query::{ExecutionLimits, QueryLimits};
use krummi::table::value::{ColumnType, Value};
use krummi::{Collation, Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::ExecuteOptions;
use support::{numbers, rows, s};

fn execution(limits: &str) -> String {
    format!(
        r#"{{"krummi":"execution/1","statement":{{"krummi":"query/1","table":"t","params":[],"root":{{"op":"scan"}}}},"args":[]{limits}}}"#
    )
}

#[test]
fn a_documents_budget_takes_the_place_of_the_callers_and_the_callers_stays_otherwise() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let caller = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    // Without limits in the document, the caller's budget of rows examined holds.
    let mut cursor = krummi_query::execute(&read, execution(""), &caller).unwrap();
    let error = loop {
        match cursor.next_batch() {
            Ok(b) if b.is_empty() => panic!("the budget did not hold"),
            Ok(_) => {}
            Err(e) => break e,
        }
    };
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    // The document's takes its place.
    let mut cursor = krummi_query::execute(
        &read,
        execution(r#","limits":{"rows_examined":"1000"}"#),
        &caller,
    )
    .unwrap();
    assert_eq!(rows(&mut cursor).len(), 100);
}

#[test]
fn a_budget_of_limits_is_a_u64_in_its_text_form() {
    let store = numbers(1);
    let read = store.read().unwrap();
    for bad in [r#"1000"#, r#""""#, r#""+1""#, r#""18446744073709551616""#] {
        let error = krummi_query::execute(
            &read,
            execution(&format!(r#","limits":{{"memory_bytes":{bad}}}"#)),
            &ExecuteOptions::default(),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidOptions, "{bad}");
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/limits/memory_bytes")
        );
    }
}

#[test]
fn one_list_used_by_two_columns_of_different_collations_matches_each_by_its_own() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("bin", ColumnType::String),
            Column::new("ci", ColumnType::String).with_collation(Collation::Ci),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for (id, bin, ci) in [(1, "b", "B"), (2, "B", "x"), (3, "x", "a")] {
        write
            .insert_row(
                &table,
                &[("id", Value::I64(id)), ("bin", s(bin)), ("ci", s(ci))],
            )
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"string"}}],
            "root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"or","args":[
            {"op":"in","col":"bin","values":{"param":0}},{"op":"in","col":"ci","values":{"param":0}}]},
            "input":{"op":"scan"}}}}"#,
    )
    .unwrap();
    let mut args = statement.args();
    // In binary order "B" < "a" < "b"; folded, "a" and "b" only.
    args.set_list(0, Some(vec![s("b"), s("B"), s("a")]))
        .unwrap();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let mut got = rows(&mut cursor);
    got.sort_by_key(|r| format!("{r:?}"));
    // Row 1: bin b; row 2: bin B; row 3: ci "a".
    assert_eq!(
        got,
        vec![
            vec![Value::I64(1)],
            vec![Value::I64(2)],
            vec![Value::I64(3)]
        ]
    );
}

#[test]
fn the_plan_cache_drops_its_least_used_entry_and_both_statements_still_run() {
    let store = Store::open_temporary(&StoreOptions {
        queries: QueryLimits {
            plan_cache: Some(1),
            ..QueryLimits::default()
        },
        ..StoreOptions::default()
    })
    .unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..5 {
        write.insert_row(&table, &[("id", Value::I64(id))]).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let queries = krummi::query::QueryTx::queries(&read);
    let all = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
    )
    .unwrap();
    assert_eq!(queries.cached_plans(), 1);
    let count = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    assert_eq!(queries.cached_plans(), 1);
    let run = |statement: &krummi_query::Statement| {
        let args = statement.args();
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        rows(&mut cursor)
    };
    assert_eq!(run(&all).len(), 5);
    assert_eq!(run(&count), vec![vec![Value::U64(5)]]);
}
