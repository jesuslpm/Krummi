//! A query whose filter is an equality on every column of the primary key looks its row up without the general path of
//! the keyed reads (S2 and S5 of the queries-specialized execution). Nothing of it shows: each execution here gives what
//! the same path gives when the test hook forces it, which always takes the general one.

mod support;

use krummi::query::{QueryTx, testing};
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{Args, CancelToken, Cursor, ExecuteOptions, ExecutionLimits, Statement};
use support::{numbers, s};

const BY_ID: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#;

/// The execution of `statement` as a program asks for it, and by the primary key's path forced by the test hook.
fn both<'t>(
    statement: &Statement,
    tx: &'t dyn QueryTx,
    args: &Args,
    options: &ExecuteOptions,
) -> [Cursor<'t>; 2] {
    let considered = statement.considered(tx, args).unwrap();
    let at = (considered
        .iter()
        .position(|c| c.description == "primary key"))
    .unwrap();
    assert_eq!(statement.chosen_position(tx, args).unwrap(), Some(at));
    [
        statement.execute(tx, args, options).unwrap(),
        statement
            .execute_alternative(tx, args, options, at)
            .unwrap(),
    ]
}

/// What a read gives: a row, the end or the class of its error.
type Read = Result<Option<Vec<Value<'static>>>, ErrorKind>;

/// What each read of a cursor gives, up to two reads after its end or its failure: the row or the error's class, with
/// the rows examined after it.
fn reads(cursor: &mut Cursor<'_>) -> Vec<(Read, u64)> {
    let mut out = Vec::new();
    let mut after = 0;
    while after < 3 {
        let read = match cursor.next() {
            Ok(row) => Ok(row.map(|r| r.values().into_iter().map(Value::into_owned).collect())),
            Err(error) => Err(error.kind()),
        };
        after += usize::from(!matches!(read, Ok(Some(_))));
        out.push((read, cursor.rows_examined()));
    }
    out
}

/// Checks that both executions read the same, and gives the rows they lent.
fn same(
    statement: &Statement,
    tx: &dyn QueryTx,
    args: &Args,
    options: &ExecuteOptions,
) -> Vec<Vec<Value<'static>>> {
    let [direct, general] = &mut both(statement, tx, args, options);
    let got = reads(direct);
    assert_eq!(got, reads(general));
    got.into_iter().filter_map(|(r, _)| r.ok()?).collect()
}

fn args(statement: &Statement, values: &[Value<'static>]) -> Args {
    let mut args = statement.args();
    for (at, value) in values.iter().enumerate() {
        args.set(at, value.clone()).unwrap();
    }
    args
}

#[test]
fn an_equality_on_the_primary_key_gives_its_row_or_none() {
    let store = numbers(50);
    let options = ExecuteOptions::default();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_ID).unwrap();
    let found = |id: i64| {
        same(
            &statement,
            &read,
            &args(&statement, &[Value::I64(id)]),
            &options,
        )
    };
    assert_eq!(
        found(8),
        [[Value::I64(8), Value::I32(8), s("row 8")]],
        "a row"
    );
    assert!(found(50).is_empty(), "no row with that key");
    let null = args(&statement, &[Value::Null]);
    assert!(same(&statement, &read, &null, &options).is_empty(), "null");
    drop(read);
    // In a write, after it changed, deleted and added rows.
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    for id in [8, 60] {
        let row = [("id", Value::I64(id)), ("n", Value::I32(-1))];
        write.upsert_row(&table, &row).unwrap();
    }
    write.delete_row(&table, &[Value::I64(9)]).unwrap();
    for (id, rows) in [(8, 1), (9, 0), (10, 1), (60, 1)] {
        let got = same(
            &statement,
            &write,
            &args(&statement, &[Value::I64(id)]),
            &options,
        );
        assert_eq!(got.len(), rows, "{id}");
        if rows == 1 && id != 10 {
            // A column that the change does not name keeps its value.
            let name = if id == 8 { s("row 8") } else { Value::Null };
            assert_eq!(got[0], [Value::I64(id), Value::I32(-1), name]);
        }
    }
}

#[test]
fn a_limit_an_offset_an_order_a_projection_and_aggregates_apply_to_the_row() {
    let store = numbers(50);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let filter = r#"{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}"#;
    let doc = |params: &str, root: String| {
        format!(
            r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i64"}}{params}],"root":{root}}}"#
        )
    };
    let limited = krummi_query::prepare(
        &read,
        doc(
            r#",{"type":"u64"},{"type":"u64"}"#,
            format!(
                r#"{{"op":"limit","count":{{"param":1}},"offset":{{"param":2}},"input":{filter}}}"#
            ),
        ),
    )
    .unwrap();
    for (count, offset, rows) in [(0, 0, 0), (1, 0, 1), (5, 0, 1), (5, 1, 0), (0, 1, 0)] {
        let values = [Value::I64(7), Value::U64(count), Value::U64(offset)];
        let got = same(&limited, &read, &args(&limited, &values), &options);
        assert_eq!(got.len(), rows, "limit {count} offset {offset}");
    }
    for column in ["id", "name"] {
        let sorted = format!(
            r#"{{"op":"project","columns":["name","id"],"input":{{"op":"sort","keys":[{{"col":"{column}","desc":true}}],"input":{filter}}}}}"#
        );
        let sorted = krummi_query::prepare(&read, doc("", sorted)).unwrap();
        let got = same(&sorted, &read, &args(&sorted, &[Value::I64(8)]), &options);
        assert_eq!(got, [[s("row 8"), Value::I64(8)]], "by {column}");
    }
    let count = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"count","as":"n"}},{{"fn":"max","col":"n","as":"m"}}],"input":{filter}}}"#
    );
    let count = krummi_query::prepare(&read, doc("", count)).unwrap();
    for (id, wanted) in [
        (8, [Value::U64(1), Value::I32(8)]),
        (99, [Value::U64(0), Value::Null]),
    ] {
        let got = same(&count, &read, &args(&count, &[Value::I64(id)]), &options);
        assert_eq!(got, [wanted]);
    }
}

#[test]
fn a_parameter_of_another_type_or_a_filter_with_more_gives_the_same_rows() {
    let store = numbers(50);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let other = BY_ID.replace("i64", "u64");
    let other = krummi_query::prepare(&read, &other).unwrap();
    for (id, rows) in [(8, 1), (50, 0), (u64::MAX, 0)] {
        let got = same(&other, &read, &args(&other, &[Value::U64(id)]), &options);
        assert_eq!(got.len(), rows, "{id}");
    }
    let more = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"id","value":{"param":0}},{"op":"eq","col":"n","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    for (n, rows) in [(8, 1), (9, 0)] {
        let values = [Value::I64(8), Value::I32(n)];
        let got = same(&more, &read, &args(&more, &values), &options);
        assert_eq!(got.len(), rows, "n = {n}");
    }
    // The same column twice: no row can equal both values.
    let twice = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"id","value":{"param":0}},{"op":"eq","col":"id","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    for (second, rows) in [(8, 1), (9, 0)] {
        let values = [Value::I64(8), Value::I64(second)];
        let got = same(&twice, &read, &args(&twice, &values), &options);
        assert_eq!(got.len(), rows, "id = 8 and id = {second}");
    }
}

#[test]
fn a_key_of_several_columns_is_looked_up_whatever_the_order_of_the_filter() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("v", ColumnType::String),
            Column::new("b", ColumnType::I32).not_null(),
            Column::new("a", ColumnType::I64).not_null(),
        ],
        &["a", "b"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for a in 0..5i64 {
        for b in 0..5i32 {
            let row = [
                ("v", s(&format!("{a}-{b}"))),
                ("b", Value::I32(b)),
                ("a", Value::I64(a)),
            ];
            write.insert_row(&t, &row).unwrap();
        }
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"b","value":{"param":0}},{"op":"eq","col":"a","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let find = |b: Value<'static>, a: Value<'static>| {
        same(&statement, &read, &args(&statement, &[b, a]), &options)
    };
    assert_eq!(
        find(Value::I32(3), Value::I64(1)),
        [[s("1-3"), Value::I32(3), Value::I64(1)]]
    );
    assert!(find(Value::I32(5), Value::I64(1)).is_empty());
    assert!(find(Value::Null, Value::I64(1)).is_empty());
    assert!(find(Value::I32(3), Value::Null).is_empty());
}

#[test]
fn the_limits_the_cancellation_and_the_errors_show_in_the_same_reads() {
    let store = numbers(50);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_ID).unwrap();
    let values = args(&statement, &[Value::I64(8)]);
    let with = |limits: ExecutionLimits| ExecuteOptions {
        limits,
        ..ExecuteOptions::default()
    };
    // No row may be examined, and one may.
    for rows_examined in [0, 1] {
        let options = with(ExecutionLimits {
            rows_examined: Some(rows_examined),
            ..ExecutionLimits::default()
        });
        let got = same(&statement, &read, &values, &options);
        assert_eq!(got.len() as u64, rows_examined);
    }
    // A deadline already passed at the first read.
    let late = with(ExecutionLimits {
        deadline_ms: Some(0),
        ..ExecutionLimits::default()
    });
    assert!(same(&statement, &read, &values, &late).is_empty());
    // An error of the store at the row.
    let [direct, general] = &mut both(&statement, &read, &values, &ExecuteOptions::default());
    for cursor in [direct, general] {
        let got = testing::with_store_error_at(1, || reads(cursor));
        assert_eq!(got[0].0, Err(ErrorKind::Io));
        assert_eq!(got[1].0, Err(ErrorKind::Misuse));
    }
    // A cancellation between the row and the end fails the read that would say the end (CF4).
    for at in 0..2 {
        let cancel = CancelToken::new();
        let options = ExecuteOptions {
            cancel: Some(cancel.clone()),
            ..ExecuteOptions::default()
        };
        let cursor = &mut both(&statement, &read, &values, &options)[at];
        assert!(cursor.next().unwrap().is_some());
        cancel.cancel();
        assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Cancelled);
        assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
    }
}
