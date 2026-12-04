//! The one-row cursor PRD (AC-CF1 to AC-CF5): the cursor lends its rows one at a time, each until its next read; its
//! end, its errors, its cancellation and its rows examined are those of the rows it lent.

mod support;

use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, ErrorKind, IndexDefinition, IndexKey, IndexMode, ReadTransaction, Schema, Store,
    StoreOptions, TableMode,
};
use krummi_query::{Args, CancelToken, ExecuteOptions, ExecutionLimits, Statement};
use support::{numbers, rows, s};

/// The rows of `t` from an `id` on, as many as a count: a range of the primary key without a residual filter.
const FROM_ID: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":1},"input":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}}"#;

/// The rows of `t` from an `id` on, all of them.
const ALL_FROM_ID: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#;

/// The alternative of `statement` with `args` the planner describes as `path`.
fn alternative(
    statement: &Statement,
    read: &ReadTransaction<'_>,
    args: &Args,
    path: &str,
) -> usize {
    let considered = statement.considered(read, args).unwrap();
    considered
        .iter()
        .position(|c| c.description == path)
        .unwrap_or_else(|| panic!("{path} among {considered:?}"))
}

/// A cursor of [`FROM_ID`] by the primary key over [`numbers`], from `id` and at most `count` rows.
fn from_id<'t>(
    statement: &Statement,
    read: &'t ReadTransaction<'_>,
    from: i64,
    count: u64,
    options: &ExecuteOptions,
) -> krummi_query::Cursor<'t> {
    let mut args = statement.args();
    args.set(0, Value::I64(from)).unwrap();
    args.set(1, Value::U64(count)).unwrap();
    let at = alternative(statement, read, &args, "primary key");
    statement
        .execute_alternative(read, &args, options, at)
        .unwrap()
}

/// A cursor of [`ALL_FROM_ID`] by the primary key, from `id`.
fn all_from_id<'t>(
    statement: &Statement,
    read: &'t ReadTransaction<'_>,
    from: i64,
    options: &ExecuteOptions,
) -> krummi_query::Cursor<'t> {
    let mut args = statement.args();
    args.set(0, Value::I64(from)).unwrap();
    let at = alternative(statement, read, &args, "primary key");
    statement
        .execute_alternative(read, &args, options, at)
        .unwrap()
}

/// Reads `k` rows of `cursor`, checking that each is the next `id` from `from`.
fn read_ids(cursor: &mut krummi_query::Cursor<'_>, from: i64, k: i64) {
    for id in from..from + k {
        let row = cursor.next().unwrap().expect("a row");
        assert_eq!(row.get::<i64>(0).unwrap(), id);
    }
}

#[test]
fn ac_cf1_every_path_lends_its_rows_one_at_a_time_in_a_write_after_its_changes() {
    let store = numbers(200);
    let mut write = store.write().unwrap();
    let t = write.open_table("t").unwrap();
    let ix = IndexDefinition::new("ix_n", vec![IndexKey::new("n")]);
    write.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    for id in 200..260i64 {
        let row = [
            ("id", Value::I64(id)),
            ("n", Value::I32((id % 10) as i32)),
            ("name", s(&format!("row {id}"))),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.delete_row(&t, &[Value::I64(13)]).unwrap();
    let ids: Vec<i64> = (0..260).filter(|&id| id != 13).collect();
    let in_order = |keep: &dyn Fn(i64) -> bool| -> Vec<i64> {
        ids.iter().copied().filter(|&id| keep(id)).collect()
    };
    // Each with a total order: by the primary key, by `ix_n`, their union, a full scan, a limit with an offset, and a
    // sort; with its parameters and their values.
    let cases: [(&str, &str, Vec<Value>, Vec<i64>); 5] = [
        (
            r#"[{"type":"i64"}]"#,
            r#"{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"ge","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#,
            vec![Value::I64(150)],
            in_order(&|id| id >= 150),
        ),
        (
            r#"[{"type":"i32"}]"#,
            r#"{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#,
            vec![Value::I32(3)],
            in_order(&|id| id % 10 == 3),
        ),
        (
            r#"[{"type":"i32"},{"type":"i64"}]"#,
            r#"{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"n","value":{"param":0}},{"op":"lt","col":"id","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
            vec![Value::I32(3), Value::I64(20)],
            in_order(&|id| id % 10 == 3 || id < 20),
        ),
        (
            r#"[{"type":"u64"},{"type":"u64"}]"#,
            r#"{"op":"limit","count":{"param":0},"offset":{"param":1},"input":{"op":"sort","keys":[{"col":"id","desc":true}],"input":{"op":"scan"}}}"#,
            vec![Value::U64(40), Value::U64(5)],
            in_order(&|_| true)
                .into_iter()
                .rev()
                .skip(5)
                .take(40)
                .collect(),
        ),
        (
            r#"[{"type":"i32"}]"#,
            r#"{"op":"sort","keys":[{"col":"n"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"lt","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#,
            vec![Value::I32(5)],
            {
                let mut ids = in_order(&|id| id % 10 < 5);
                ids.sort_by_key(|id| (id % 10, *id));
                ids
            },
        ),
    ];
    let mut paths = Vec::new();
    for (params, root, values, wanted) in cases {
        let doc = format!(r#"{{"krummi":"query/1","table":"t","params":{params},"root":{root}}}"#);
        let statement = krummi_query::prepare(&write, &doc).unwrap();
        let mut args = statement.args();
        for (at, value) in values.into_iter().enumerate() {
            args.set(at, value).unwrap();
        }
        let considered = statement.considered(&write, &args).unwrap();
        for (alternative, path) in considered.iter().enumerate() {
            let options = ExecuteOptions::default();
            let mut cursor =
                (statement.execute_alternative(&write, &args, &options, alternative)).unwrap();
            let mut got = Vec::new();
            while let Some(row) = cursor.next().unwrap() {
                got.push(row.get::<i64>(0).unwrap());
            }
            assert_eq!(got, wanted, "{root} by {}", path.description);
            for _ in 0..3 {
                assert!(cursor.next().unwrap().is_none(), "{}", path.description);
            }
            paths.push(path.description.clone());
        }
    }
    for path in ["primary key", "index ix_n", "union of", "full scan"] {
        assert!(
            paths.iter().any(|p| p.starts_with(path)),
            "{path} in {paths:?}"
        );
    }
    // An aggregate lends its one row, then the end.
    let statement = krummi_query::prepare(
        &write,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"rows"}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut cursor =
        (statement.execute(&write, &statement.args(), &ExecuteOptions::default())).unwrap();
    assert_eq!(rows(&mut cursor), [[Value::U64(ids.len() as u64)]]);
    assert!(cursor.next().unwrap().is_none());
    drop(cursor);
    write.commit().unwrap();
}

#[test]
fn ac_cf2_a_number_read_from_a_row_outlives_the_row_and_the_cursor() {
    let store = numbers(10);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let kept: i64;
    {
        let mut cursor = all_from_id(&statement, &read, 4, &ExecuteOptions::default());
        let row = cursor.next().unwrap().unwrap();
        // Read twice, the same value.
        assert_eq!(row.get::<i64>(0).unwrap(), row.get::<i64>(0).unwrap());
        kept = row.get::<i64>(0).unwrap();
        let next = cursor.next().unwrap().unwrap();
        assert_eq!(next.get::<i64>(0).unwrap(), 5);
        drop(cursor);
    }
    assert_eq!(kept, 4);
}

#[test]
fn ac_cf3_a_budget_of_rows_examined_fails_the_read_of_the_row_past_it() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(50),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = all_from_id(&statement, &read, 0, &options);
    read_ids(&mut cursor, 0, 50);
    assert_eq!(
        cursor.next().err().unwrap().kind(),
        ErrorKind::LimitExceeded
    );
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
}

#[test]
fn ac_cf3_an_error_of_the_store_fails_the_read_of_its_row() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let mut cursor = all_from_id(&statement, &read, 0, &ExecuteOptions::default());
    krummi::query::testing::with_store_error_at(51, || {
        read_ids(&mut cursor, 0, 50);
        assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Io);
    });
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
}

#[test]
fn ac_cf3_a_cancellation_between_two_reads_fails_the_next_one() {
    let store = numbers(100);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = all_from_id(&statement, &read, 0, &options);
    read_ids(&mut cursor, 0, 50);
    cancel.cancel();
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Cancelled);
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
    assert_eq!(
        cursor.rows_examined(),
        50,
        "the cancelled read examined nothing"
    );
}

#[test]
fn ac_cf3_a_deadline_is_noticed_at_most_1024_rows_examined_after_it_passes() {
    let store = numbers(3_000);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            deadline_ms: Some(3_600_000),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = all_from_id(&statement, &read, 0, &options);
    let (lent, error) = krummi::query::testing::with_deadline_at(100, || {
        let mut lent = 0;
        loop {
            match cursor.next() {
                Ok(Some(_)) => lent += 1,
                Ok(None) => panic!("the deadline passed"),
                Err(error) => return (lent, error),
            }
        }
    });
    assert_eq!(error.kind(), ErrorKind::Timeout);
    let examined = cursor.rows_examined();
    assert!(
        lent >= 100 && examined > 100 && examined <= 100 + 1_024,
        "{lent}, {examined}"
    );
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
}

#[test]
fn ac_cf3_a_cancellation_after_the_end_changes_nothing() {
    let store = numbers(30);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, ALL_FROM_ID).unwrap();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = all_from_id(&statement, &read, 0, &options);
    read_ids(&mut cursor, 0, 30);
    assert!(cursor.next().unwrap().is_none());
    cancel.cancel();
    assert!(cursor.next().unwrap().is_none());
}

#[test]
fn ac_cf4_the_rows_examined_after_a_row_are_those_needed_to_reach_it() {
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, FROM_ID).unwrap();
    let mut cursor = from_id(&statement, &read, 100, 50, &ExecuteOptions::default());
    for k in 1..=50u64 {
        assert!(cursor.next().unwrap().is_some());
        assert_eq!(cursor.rows_examined(), k);
    }
    assert!(cursor.next().unwrap().is_none());
    assert_eq!(
        cursor.rows_examined(),
        50,
        "the end by the limit examines nothing more"
    );

    // Through an index that does not cover the query, on distinct values: its entry and its row.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::I64).not_null(),
            Column::new("w", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..1_000i64 {
        let row = [
            ("id", Value::I64(id)),
            ("v", Value::I64(5_000 - id)),
            ("w", s("w")),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    let ix = IndexDefinition::new("ix_v", vec![IndexKey::new("v")]);
    write.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":1},"input":{"op":"filter","predicate":{"op":"ge","col":"v","value":{"param":0}},"input":{"op":"scan"}}}}"#,
    )
    .unwrap();
    let mut args = statement.args();
    args.set(0, Value::I64(4_500)).unwrap();
    args.set(1, Value::U64(50)).unwrap();
    let at = alternative(&statement, &read, &args, "index ix_v");
    let mut cursor = statement
        .execute_alternative(&read, &args, &ExecuteOptions::default(), at)
        .unwrap();
    for k in 1..=50u64 {
        assert!(cursor.next().unwrap().is_some());
        assert_eq!(cursor.rows_examined(), 2 * k);
    }
    assert!(cursor.next().unwrap().is_none());
    assert_eq!(cursor.rows_examined(), 100);
}

#[test]
fn ac_cf5_the_guides_read_rows_one_at_a_time_and_name_no_batches() {
    let guides = [
        ("queries", include_str!("../../../docs/guides/queries.md")),
        ("errors", include_str!("../../../docs/guides/errors.md")),
    ];
    for (name, text) in guides {
        assert!(!text.to_lowercase().contains("batch"), "the {name} guide");
    }
    assert!(guides[0].1.contains("while let Some(row) = cursor.next()?"));
}
