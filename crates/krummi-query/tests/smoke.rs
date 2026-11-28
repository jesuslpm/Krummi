mod support;

use krummi::table::value::Value;
use support::*;

#[test]
fn a_query_filters_sorts_limits_and_projects() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"u64"}],
            "root":{"op":"project","columns":["id"],"input":{"op":"limit","count":{"param":1},
            "input":{"op":"sort","keys":[{"col":"id","desc":true}],"input":{"op":"filter",
            "predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}}}"#,
    )
    .unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    args.set(1, Value::U64(3)).unwrap();
    drop(read);
    assert_eq!(
        run(&store, &statement, &args),
        vec![
            vec![Value::I64(93)],
            vec![Value::I64(83)],
            vec![Value::I64(73)]
        ]
    );
}

#[test]
fn an_execution_document_runs_and_aggregates() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(
        &read,
        r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],
            "root":{"op":"aggregate","aggregates":[{"fn":"count","as":"rows"},{"fn":"count","col":"name","as":"named"},
            {"fn":"sum","col":"n","as":"total"},{"fn":"avg","col":"n","as":"mean"},{"fn":"max","col":"name","as":"last"}],
            "input":{"op":"scan"}}},"args":[]}"#,
        &Default::default(),
    )
    .unwrap();
    let got = rows(&mut cursor);
    assert_eq!(
        got,
        vec![vec![
            Value::U64(100),
            Value::U64(85),
            Value::I64(450),
            Value::F64(4.5),
            s("row 99")
        ]]
    );
}

#[test]
fn an_unknown_column_is_reported_with_its_path() {
    let store = numbers(1);
    let read = store.read().unwrap();
    let error = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],
            "root":{"op":"filter","predicate":{"op":"eq","col":"m","value":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        krummi_query::error_object(&error),
        r#"{"class":"invalid_document","code":"unknown_column","path":"/root/predicate/col","expected":"a column of table t","found":"m","message":"unknown column m in table t"}"#
    );
}
