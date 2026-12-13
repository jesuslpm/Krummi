//! A query whose filter is an equality on every column of the primary key, or a list of values of its only column, looks
//! its rows up without the general path of the keyed reads (S2, S3 and S5 of the queries-specialized execution). Nothing
//! of it shows: each execution here chooses the path that the planner chooses, and gives what that path gives when the
//! test hook forces it, which always takes the general one.

mod support;

use krummi::query::{QueryTx, testing};
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{Args, CancelToken, Cursor, ExecuteOptions, ExecutionLimits, Statement};
use support::{numbers, s};

const BY_ID: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#;

/// The path that an execution of `statement` reads, which must be the one the planner chooses.
fn path(statement: &Statement, tx: &dyn QueryTx, args: &Args) -> (usize, String) {
    let considered = statement.considered(tx, args).unwrap();
    let at = considered.iter().position(|c| c.chosen).unwrap();
    assert_eq!(statement.chosen_position(tx, args).unwrap(), Some(at));
    (at, considered[at].description.clone())
}

/// The execution of `statement` as a program asks for it, and by the same path forced by the test hook.
fn both<'t>(
    statement: &Statement,
    tx: &'t dyn QueryTx,
    args: &Args,
    options: &ExecuteOptions,
) -> [Cursor<'t>; 2] {
    let (at, _) = path(statement, tx, args);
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

/// Keys of other types than `i64`: those of a fixed size, which the lookup takes, and a text, which it leaves to the
/// general path also when no key can be so long.
#[test]
fn keys_of_every_kind_are_looked_up() {
    use krummi_query::Ulid;
    let long = "x".repeat(3_000);
    let cases: [(ColumnType, &str, Vec<Value<'static>>, Vec<Value<'static>>); 4] = [
        (
            ColumnType::Ulid,
            "ulid",
            (1..4).map(|i| Value::Ulid(Ulid([i; 16]))).collect(),
            vec![Value::Ulid(Ulid([9; 16]))],
        ),
        (
            ColumnType::Timestamp,
            "timestamp",
            (-1..2).map(Value::Timestamp).collect(),
            vec![Value::Timestamp(50)],
        ),
        (
            ColumnType::U8,
            "u8",
            [0, 7, 255].map(Value::U8).to_vec(),
            vec![Value::U8(8)],
        ),
        (
            ColumnType::String,
            "string",
            ["", "a", "ab"].map(s).to_vec(),
            vec![s("b"), s(&long)],
        ),
    ];
    let options = ExecuteOptions::default();
    for (ty, name, present, absent) in cases {
        let store = Store::open_temporary(&StoreOptions::default()).unwrap();
        let columns = vec![
            Column::new("id", ty).not_null(),
            Column::new("n", ColumnType::I32),
        ];
        let mut write = store.write().unwrap();
        let t = write
            .open_table_with("t", TableMode::CreateNew(&Schema::new(columns, &["id"])))
            .unwrap();
        for (n, key) in present.iter().enumerate() {
            let row = [("id", key.clone()), ("n", Value::I32(n as i32))];
            write.insert_row(&t, &row).unwrap();
        }
        write.commit().unwrap();
        let read = store.read().unwrap();
        let one = krummi_query::prepare(&read, BY_ID.replace("i64", name)).unwrap();
        let find = |key: &Value<'static>| {
            same(
                &one,
                &read,
                &args(&one, std::slice::from_ref(key)),
                &options,
            )
        };
        for (n, key) in present.iter().enumerate() {
            assert_eq!(find(key), [[key.clone(), Value::I32(n as i32)]], "{name}");
        }
        for key in &absent {
            assert!(find(key).is_empty(), "{name}");
        }
        let doc = format!(
            r#"{{"krummi":"query/1","table":"t","params":[{{"type":"list","element":{{"type":"{name}"}}}}],"root":{{"op":"filter","predicate":{{"op":"in","col":"id","values":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
        );
        let list = krummi_query::prepare(&read, doc).unwrap();
        let mut all: Vec<_> = present.iter().chain(&absent).rev().cloned().collect();
        for wanted in [present.len(), 0] {
            let mut values = list.args();
            values.set_list(0, Some(all)).unwrap();
            let got = same(&list, &read, &values, &options);
            assert_eq!(got.len(), wanted, "{name}");
            all = absent.clone();
        }
    }
}

/// The query of the rows whose `id` is in a list, with `root` in the place of `FILTER` and more parameters.
fn listed(tx: &dyn QueryTx, params: &str, root: &str) -> Statement {
    let filter = r#"{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}"#;
    let root = root.replace("FILTER", filter);
    let doc = format!(
        r#"{{"krummi":"query/1","table":"t","params":[{{"type":"list","element":{{"type":"i64"}}}}{params}],"root":{root}}}"#
    );
    krummi_query::prepare(tx, doc).unwrap()
}

fn with_list(statement: &Statement, list: Option<&[i64]>, more: &[Value<'static>]) -> Args {
    let mut args = statement.args();
    let list = list.map(|l| l.iter().map(|id| Value::I64(*id)).collect());
    args.set_list(0, list).unwrap();
    for (at, value) in more.iter().enumerate() {
        args.set(at + 1, value.clone()).unwrap();
    }
    args
}

fn ids(rows: Vec<Vec<Value<'static>>>) -> Vec<i64> {
    let id = |row: Vec<Value<'static>>| match row[0] {
        Value::I64(id) => id,
        _ => panic!("an id: {row:?}"),
    };
    rows.into_iter().map(id).collect()
}

#[test]
fn a_list_of_keys_gives_its_rows_once_each() {
    let store = numbers(1_000);
    let options = ExecuteOptions::default();
    let check = |tx: &dyn QueryTx, list: Option<&[i64]>, wanted: &[i64]| {
        let statement = listed(tx, "", "FILTER");
        let args = with_list(&statement, list, &[]);
        assert_eq!(path(&statement, tx, &args).1, "primary key", "{list:?}");
        assert_eq!(
            ids(same(&statement, tx, &args, &options)),
            wanted,
            "{list:?}"
        );
    };
    let read = store.read().unwrap();
    // Out of order, repeated and without a row.
    check(
        &read,
        Some(&[40, 3, 1_000, 17, 3, -1, 999, 40]),
        &[3, 17, 40, 999],
    );
    check(&read, Some(&[7]), &[7]);
    check(&read, Some(&[7, 7]), &[7]);
    check(&read, Some(&[5_000, 6_000]), &[]);
    check(&read, Some(&[]), &[]);
    check(&read, None, &[]);
    drop(read);
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write.delete_row(&table, &[Value::I64(3)]).unwrap();
    let row = [("id", Value::I64(1_000)), ("n", Value::I32(0))];
    write.insert_row(&table, &row).unwrap();
    check(&write, Some(&[1_000, 3, 4]), &[4, 1_000]);
}

#[test]
fn a_list_of_keys_competes_with_the_full_scan() {
    let options = ExecuteOptions::default();
    for rows in [0, 1, 7, 8, 9, 20, 400] {
        let store = numbers(rows);
        let read = store.read().unwrap();
        let mut paths = Vec::new();
        for root in [
            "FILTER",
            r#"{"op":"sort","keys":[{"col":"id"}],"input":FILTER}"#,
            r#"{"op":"sort","keys":[{"col":"id","desc":true}],"input":FILTER}"#,
            r#"{"op":"sort","keys":[{"col":"name"},{"col":"id"}],"input":FILTER}"#,
        ] {
            let statement = listed(&read, "", root);
            for keys in [1, 2, 3, 5, 50, 100, 101, 150] {
                let list: Vec<i64> = (0..keys).map(|i| (i * 7) % 400).collect();
                let args = with_list(&statement, Some(&list), &[]);
                paths.push(path(&statement, &read, &args).1);
                let mut got = ids(same(&statement, &read, &args, &options));
                got.sort_unstable();
                let mut wanted = list;
                wanted.retain(|id| *id < rows);
                wanted.sort_unstable();
                assert_eq!(got, wanted, "{rows} rows, {keys} keys, {root}");
            }
        }
        let some = |path: &str| paths.iter().any(|p| p.starts_with(path));
        assert!(
            some("primary key") && some("full scan"),
            "{rows}: {paths:?}"
        );
    }
}

#[test]
fn a_limit_and_an_offset_apply_to_the_rows_of_a_list() {
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let list = [40, 3, 5_000, 17, 999, 8];
    for (order, sorted) in [
        ("FILTER", false),
        (
            r#"{"op":"sort","keys":[{"col":"id"}],"input":FILTER}"#,
            true,
        ),
    ] {
        let root = format!(
            r#"{{"op":"limit","count":{{"param":1}},"offset":{{"param":2}},"input":{order}}}"#
        );
        let statement = listed(&read, r#",{"type":"u64"},{"type":"u64"}"#, &root);
        for count in 0..7 {
            for offset in 0..7 {
                let more = [Value::U64(count), Value::U64(offset)];
                let args = with_list(&statement, Some(&list), &more);
                let got = ids(same(&statement, &read, &args, &options));
                let all = [3, 8, 17, 40, 999].into_iter();
                let wanted: Vec<i64> = all.skip(offset as usize).take(count as usize).collect();
                if sorted {
                    assert_eq!(got, wanted, "limit {count} offset {offset}");
                } else {
                    assert_eq!(got.len(), wanted.len(), "limit {count} offset {offset}");
                }
            }
        }
    }
}

#[test]
fn a_list_of_another_type_or_with_more_filter_gives_the_same_rows() {
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let other = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"u64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut values = other.args();
    let list = [u64::MAX, 8, 3].map(Value::U64).to_vec();
    values.set_list(0, Some(list)).unwrap();
    assert_eq!(ids(same(&other, &read, &values, &options)), [3, 8]);
    let more = listed(
        &read,
        r#",{"type":"i32"}"#,
        r#"{"op":"filter","predicate":{"op":"and","args":[{"op":"in","col":"id","values":{"param":0}},{"op":"eq","col":"n","value":{"param":1}}]},"input":{"op":"scan"}}"#,
    );
    let args = with_list(&more, Some(&[13, 3, 4]), &[Value::I32(3)]);
    assert_eq!(ids(same(&more, &read, &args, &options)), [3, 13]);
}

#[test]
fn the_limits_the_cancellation_and_the_errors_of_a_list_show_in_the_same_reads() {
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let statement = listed(&read, "", "FILTER");
    let args = with_list(&statement, Some(&[1, 2, 5_000, 3, 4]), &[]);
    for rows_examined in 0..6 {
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                rows_examined: Some(rows_examined),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let got = same(&statement, &read, &args, &options);
        assert_eq!(got.len() as u64, rows_examined.min(4));
    }
    let long: Vec<i64> = (0..200).collect();
    let small = ExecuteOptions {
        limits: ExecutionLimits {
            max_lookup_points: Some(199),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let error = (statement.execute(&read, &with_list(&statement, Some(&long), &[]), &small)).err();
    assert_eq!(error.unwrap().kind(), ErrorKind::LimitExceeded);
    for fail_at in 1..5 {
        let [direct, general] = &mut both(&statement, &read, &args, &ExecuteOptions::default());
        let direct = testing::with_store_error_at(fail_at, || reads(direct));
        assert_eq!(
            direct,
            testing::with_store_error_at(fail_at, || reads(general))
        );
        assert_eq!(direct[fail_at as usize - 1].0, Err(ErrorKind::Io));
    }
    for at in 0..2 {
        let cancel = CancelToken::new();
        let options = ExecuteOptions {
            cancel: Some(cancel.clone()),
            ..ExecuteOptions::default()
        };
        let cursor = &mut both(&statement, &read, &args, &options)[at];
        for _ in 0..4 {
            assert!(cursor.next().unwrap().is_some());
        }
        cancel.cancel();
        assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Cancelled);
    }
}

/// Codex R1: a key whose columns fit one by one and not together, which no row can have, gives no row (CU6, CS7).
#[test]
fn a_key_of_many_columns_past_the_maximum_gives_no_row() {
    const COLUMNS: usize = 228;
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let names: Vec<String> = (0..COLUMNS).map(|i| format!("k{i}")).collect();
    let keys: Vec<&str> = names.iter().map(String::as_str).collect();
    let columns = (names.iter()).map(|name| Column::new(name.clone(), ColumnType::I64).not_null());
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with(
            "t",
            TableMode::CreateNew(&Schema::new(columns.collect(), &keys)),
        )
        .unwrap();
    let row: Vec<_> = keys.iter().map(|name| (*name, Value::I64(0))).collect();
    write.insert_row(&t, &row).unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let params = vec![r#"{"type":"i64"}"#; COLUMNS].join(",");
    let equal = |i| format!(r#"{{"op":"eq","col":"k{i}","value":{{"param":{i}}}}}"#);
    let equals: Vec<_> = (0..COLUMNS).map(equal).collect();
    let doc = format!(
        r#"{{"krummi":"query/1","table":"t","params":[{params}],"root":{{"op":"filter","predicate":{{"op":"and","args":[{}]}},"input":{{"op":"scan"}}}}}}"#,
        equals.join(",")
    );
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let options = ExecuteOptions::default();
    for (value, rows) in [(0, 1), (1, 0), (i64::MAX, 0)] {
        let values = args(&statement, &vec![Value::I64(value); COLUMNS]);
        assert_eq!(
            same(&statement, &read, &values, &options).len(),
            rows,
            "{value}"
        );
    }
}

/// Codex R2: with no work of planning allowed, a list of several keys keeps the full scan, as any other query; one key, or
/// the rows of a limit in their order, need no work.
#[test]
fn a_list_of_keys_respects_the_budget_of_planning() {
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let filter = r#"{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}"#;
    let limited = format!(
        r#"{{"op":"limit","count":{{"param":1}},"input":{{"op":"sort","keys":[{{"col":"id"}}],"input":{filter}}}}}"#
    );
    for budget in [Some(0), Some(1), None] {
        let limits = krummi_query::PrepareLimits {
            planning: budget,
            ..Default::default()
        };
        for (root, more, keys) in [
            (filter, "", &[1, 2][..]),
            (filter, "", &[1][..]),
            (filter, "", &[][..]),
            (&limited, r#",{"type":"u64"}"#, &[1, 2, 3][..]),
        ] {
            let doc = format!(
                r#"{{"krummi":"query/1","table":"t","params":[{{"type":"list","element":{{"type":"i64"}}}}{more}],"root":{root}}}"#
            );
            let statement = krummi_query::prepare_with(&read, doc, &limits).unwrap();
            let count = [Value::U64(2)];
            let values = with_list(
                &statement,
                Some(keys),
                if more.is_empty() { &[] } else { &count },
            );
            let scans = budget == Some(0) && keys.len() == 2;
            let wanted = if scans { "full scan" } else { "primary key" };
            assert_eq!(
                path(&statement, &read, &values).1,
                wanted,
                "{budget:?} {keys:?}"
            );
            for rows_examined in [None, Some(2)] {
                let options = ExecuteOptions {
                    limits: ExecutionLimits {
                        rows_examined,
                        ..ExecutionLimits::default()
                    },
                    ..ExecuteOptions::default()
                };
                same(&statement, &read, &values, &options);
            }
        }
    }
}
