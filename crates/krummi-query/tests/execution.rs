//! The cursor, the budgets and the cancellation of an execution (CU14–CU16 of the single-table queries PRD): AC-CU11,
//! AC-CU12, AC-CU17, the budgets of AC-CS6 and AC-CS5.

mod support;

use std::sync::Arc;
use std::time::Duration;

use krummi::query::{ExecutionLimits, PrepareLimits, QueryLimits};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, Detail, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions,
    TableMode,
};
use krummi_query::{CancelToken, ExecuteOptions, Statement};
use support::{numbers, rows};

const SCAN: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
/// A filter that no row passes, on a column without an index, so that only the full scan answers it: `n` is never
/// negative.
const NONE: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"lt","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#;

fn prepare(store: &Store, doc: &str) -> Statement {
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc).unwrap()
}

fn with_batch(rows: u32) -> ExecuteOptions {
    ExecuteOptions {
        batch_rows: Some(rows),
        ..ExecuteOptions::default()
    }
}

fn limits(limits: ExecutionLimits) -> ExecuteOptions {
    ExecuteOptions {
        limits,
        ..ExecuteOptions::default()
    }
}

#[test]
fn ac_cu11_batches_of_1_256_and_65536_rows_the_end_and_the_bounds() {
    let store = numbers(70_000);
    let statement = prepare(&store, SCAN);
    let args = statement.args();
    let read = store.read().unwrap();
    for size in [1u32, 256, 65_536] {
        let mut cursor = statement.execute(&read, &args, &with_batch(size)).unwrap();
        let mut total = 0;
        let mut batches = 0;
        loop {
            let batch = cursor.next_batch().unwrap();
            if batch.is_empty() {
                break;
            }
            assert!(batch.len() <= size as usize);
            total += batch.len();
            batches += 1;
            if size == 1 && batches == 300 {
                break;
            }
        }
        if size == 1 {
            assert_eq!(total, 300);
            continue;
        }
        assert_eq!(total, 70_000, "{size}");
        // After the end, every read says it ended.
        for _ in 0..3 {
            assert!(cursor.next_batch().unwrap().is_empty());
        }
    }
    for size in [0, 65_537] {
        let error = statement
            .execute(&read, &args, &with_batch(size))
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidOptions, "{size}");
    }
}

#[test]
fn ac_cu11_ac_cu16_after_an_error_or_a_cancellation_every_read_is_misuse_and_a_late_cancel_does_nothing()
 {
    let store = numbers(5_000);
    let statement = prepare(&store, SCAN);
    let args = statement.args();
    let read = store.read().unwrap();
    // An error: the rows examined run out.
    let mut cursor = statement
        .execute(
            &read,
            &args,
            &limits(ExecutionLimits {
                rows_examined: Some(300),
                ..ExecutionLimits::default()
            }),
        )
        .unwrap();
    assert_eq!(cursor.next_batch().unwrap().len(), 256);
    let error = cursor.next_batch().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(cursor.next_batch().err().unwrap().kind(), ErrorKind::Misuse);
    // A cancellation.
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(cursor.next_batch().unwrap().len(), 256);
    cancel.cancel();
    assert_eq!(
        cursor.next_batch().err().unwrap().kind(),
        ErrorKind::Cancelled
    );
    assert_eq!(cursor.next_batch().err().unwrap().kind(), ErrorKind::Misuse);
    // A cancellation after the end does nothing; the same token cancels every execution that has it.
    let late = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(late.clone()),
        ..ExecuteOptions::default()
    };
    let mut done = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(rows(&mut done).len(), 5_000);
    let mut other = statement.execute(&read, &args, &options).unwrap();
    late.cancel();
    assert!(done.next_batch().unwrap().is_empty());
    assert_eq!(
        other.next_batch().err().unwrap().kind(),
        ErrorKind::Cancelled
    );
}

#[test]
fn a_far_deadline_does_not_end_the_execution() {
    // CU16: a deadline of `u64::MAX` milliseconds does not end the execution early. It only checks that: the clocks of
    // Windows and Linux hold such a deadline, so it does not reach the branch where one the clock cannot hold counts as
    // none, which no test covers.
    let store = numbers(100);
    let statement = prepare(&store, SCAN);
    let args = statement.args();
    let read = store.read().unwrap();
    let mut cursor = statement
        .execute(
            &read,
            &args,
            &limits(ExecutionLimits {
                deadline_ms: Some(u64::MAX),
                ..ExecutionLimits::default()
            }),
        )
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 100);
}

#[test]
fn ac_cu12_a_deadline_already_past_and_a_token_already_cancelled() {
    let store = numbers(100);
    let statement = prepare(&store, SCAN);
    let args = statement.args();
    let read = store.read().unwrap();
    let mut cursor = statement
        .execute(
            &read,
            &args,
            &limits(ExecutionLimits {
                deadline_ms: Some(0),
                ..ExecutionLimits::default()
            }),
        )
        .unwrap();
    let error = cursor.next_batch().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::Timeout);
    assert_eq!(error.query().unwrap().path, None);
    let cancel = CancelToken::new();
    cancel.cancel();
    let options = ExecuteOptions {
        cancel: Some(cancel),
        ..ExecuteOptions::default()
    };
    let error = statement.execute(&read, &args, &options).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    assert_eq!(error.query().unwrap().path, None);
}

#[test]
fn ac_cu12_rows_examined_at_n_ends_and_at_n_minus_1_fails_at_the_scan() {
    const N: u64 = 3_000;
    let store = numbers(N as i64);
    let statement = prepare(&store, NONE);
    let mut args = statement.args();
    args.set(0, Value::I32(0)).unwrap();
    let read = store.read().unwrap();
    let budget = |rows| {
        limits(ExecutionLimits {
            rows_examined: Some(rows),
            ..ExecutionLimits::default()
        })
    };
    let mut cursor = statement.execute(&read, &args, &budget(N)).unwrap();
    assert!(cursor.next_batch().unwrap().is_empty());
    assert_eq!(cursor.rows_examined(), N);
    let mut cursor = statement.execute(&read, &args, &budget(N - 1)).unwrap();
    let error = cursor.next_batch().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    let q = error.query().unwrap();
    assert_eq!(q.path.as_deref(), Some("/root/input"));
    assert_eq!(q.found, Some(Detail::text("rows_examined")));
    assert_eq!(q.expected, Some(Detail::text((N - 1).to_string())));
}

#[test]
fn ac_cu12_cancellation_wins_over_the_deadline_and_the_budget_at_the_same_check() {
    let store = numbers(2_000);
    let statement = prepare(&store, NONE);
    let mut args = statement.args();
    args.set(0, Value::I32(0)).unwrap();
    let read = store.read().unwrap();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(1_000),
            deadline_ms: Some(0),
            ..ExecutionLimits::default()
        },
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    cancel.cancel();
    assert_eq!(
        cursor.next_batch().err().unwrap().kind(),
        ErrorKind::Cancelled
    );
    // Without the cancellation, the deadline wins over the budget.
    let options = ExecuteOptions {
        cancel: None,
        ..options
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(
        cursor.next_batch().err().unwrap().kind(),
        ErrorKind::Timeout
    );
}

#[test]
fn ac_cu12_a_filter_that_drops_every_row_notices_a_cancellation_within_1024_rows() {
    let store = numbers(20_000);
    let statement = prepare(&store, NONE);
    let mut args = statement.args();
    args.set(0, Value::I32(0)).unwrap();
    let read = store.read().unwrap();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    let error = krummi::query::testing::with_cancel_at(5_000, cancel, || {
        cursor.next_batch().err().unwrap()
    });
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    assert!(
        (5_000..=5_000 + 1_024).contains(&cursor.rows_examined()),
        "{}",
        cursor.rows_examined()
    );
}

#[test]
fn ac_cs6_budgets_at_their_limit_work_one_past_fails_and_one_above_its_maximum_is_named() {
    let store = numbers(10);
    let read = store.read().unwrap();
    // The document's size.
    let len = SCAN.len() as u64;
    let with = |document_bytes| PrepareLimits {
        document_bytes: Some(document_bytes),
        ..PrepareLimits::default()
    };
    assert!(krummi_query::prepare_with(&read, SCAN, &with(len)).is_ok());
    let error = krummi_query::prepare_with(&read, SCAN, &with(len - 1))
        .err()
        .unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::TooLarge)
    );
    // Its parameters and nodes.
    let doc = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"n","value":{"param":0}},{"op":"eq","col":"n","value":{"param":1}}]},"input":{"op":"scan"}}}"#;
    let params = |n| PrepareLimits {
        params: Some(n),
        ..PrepareLimits::default()
    };
    assert!(krummi_query::prepare_with(&read, doc, &params(2)).is_ok());
    let error = krummi_query::prepare_with(&read, doc, &params(1))
        .err()
        .unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::TooManyParams)
    );
    let nodes = |n| PrepareLimits {
        nodes: Some(n),
        ..PrepareLimits::default()
    };
    // filter, or, two eq and scan.
    assert!(krummi_query::prepare_with(&read, doc, &nodes(5)).is_ok());
    let error = krummi_query::prepare_with(&read, doc, &nodes(4))
        .err()
        .unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::TooManyNodes)
    );
    let depth = |n| PrepareLimits {
        depth: Some(n),
        ..PrepareLimits::default()
    };
    assert!(krummi_query::prepare_with(&read, doc, &depth(3)).is_ok());
    let error = krummi_query::prepare_with(&read, doc, &depth(2))
        .err()
        .unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::TooDeep)
    );
    assert_eq!(error.query().unwrap().found, Some(Detail::text("depth")));
    // A budget above its hard maximum names it and its maximum, when preparing, executing and opening.
    let error = krummi_query::prepare_with(&read, SCAN, &with((64 << 20) + 1))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("document_bytes"))
    );
    assert_eq!(
        error.query().unwrap().expected,
        Some(Detail::text((64u64 << 20).to_string()))
    );
    let statement = krummi_query::prepare(&read, SCAN).unwrap();
    let args = statement.args();
    let error = statement
        .execute(
            &read,
            &args,
            &limits(ExecutionLimits {
                memory_bytes: Some((16 << 30) + 1),
                ..ExecutionLimits::default()
            }),
        )
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("memory_bytes"))
    );
    let error = Store::open_temporary(&StoreOptions {
        queries: QueryLimits {
            plan_cache: Some(65_537),
            ..QueryLimits::default()
        },
        ..StoreOptions::default()
    })
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("plan_cache"))
    );
}

#[test]
fn ac_cs6_an_in_list_at_its_budget_runs_and_one_past_fails_at_its_expression() {
    let store = numbers(10);
    let statement = prepare(
        &store,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}"#,
    );
    let mut args = statement.args();
    args.set_list(0, Some((0..5).map(Value::I64).collect()))
        .unwrap();
    let read = store.read().unwrap();
    let budget = |n| {
        limits(ExecutionLimits {
            in_list: Some(n),
            ..ExecutionLimits::default()
        })
    };
    let mut cursor = statement.execute(&read, &args, &budget(5)).unwrap();
    assert_eq!(rows(&mut cursor).len(), 5);
    let error = statement.execute(&read, &args, &budget(4)).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/predicate")
    );
    assert_eq!(error.query().unwrap().found, Some(Detail::text("in_list")));
}

#[test]
fn ac_cs5_sixteen_threads_execute_one_statement_with_their_own_values() {
    let store = Arc::new(numbers(5_000));
    let statement = Arc::new(prepare(
        &store,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#,
    ));
    let threads: Vec<_> = (0..16)
        .map(|t| {
            let store = Arc::clone(&store);
            let statement = Arc::clone(&statement);
            std::thread::spawn(move || {
                let read = store.read().unwrap();
                let mut args = statement.args();
                args.set(0, Value::I32(t % 10)).unwrap();
                let mut cursor = statement
                    .execute(&read, &args, &ExecuteOptions::default())
                    .unwrap();
                // Changing the values after executing changes nothing of the cursor.
                args.set(0, Value::I32(-1)).unwrap();
                let got = rows(&mut cursor);
                assert_eq!(got.len(), 500);
                assert!(got.iter().all(|r| r[1] == Value::I32(t % 10)));
                // One that runs out of memory fails alone.
                if t == 3 {
                    let sorted = krummi_query::prepare(
                        &read,
                        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"name"}],"input":{"op":"scan"}}}"#,
                    )
                    .unwrap();
                    let args = sorted.args();
                    let mut cursor = sorted
                        .execute(
                            &read,
                            &args,
                            &limits(ExecutionLimits {
                                memory_bytes: Some(10_000),
                                ..ExecutionLimits::default()
                            }),
                        )
                        .unwrap();
                    assert_eq!(cursor.next_batch().err().unwrap().kind(), ErrorKind::LimitExceeded);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    // Without every value, an execution is misuse.
    let read = store.read().unwrap();
    let args = statement.args();
    let error = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::Misuse);
}

/// A store whose table `t (id, a, b)` has an index on `a` and on `b` and no statistics, so that the first execution
/// with two indexed conditions samples them.
fn unsampled() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..1_000i64 {
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("a", Value::I32((id % 10) as i32)),
                    ("b", Value::I32((id % 7) as i32)),
                ],
            )
            .unwrap();
    }
    for (name, column) in [("ix_a", "a"), ("ix_b", "b")] {
        let ix = IndexDefinition::new(name, vec![IndexKey::new(column)]);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store
}

const BOTH: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#;

#[test]
fn ac_cu17_an_execution_waits_for_a_sample_and_fails_when_its_deadline_or_token_ends_in_the_wait() {
    for cancelled in [false, true] {
        let store = Arc::new(unsampled());
        let statement = prepare(&store, BOTH);
        let mut args = statement.args();
        args.set(0, Value::I32(3)).unwrap();
        args.set(1, Value::I32(4)).unwrap();
        store.hold_statistics(krummi::table::StatisticsPoint::EstimateSampled, true);
        let cancel = CancelToken::new();
        let releaser = {
            let store = Arc::clone(&store);
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                if cancelled {
                    cancel.cancel();
                }
                std::thread::sleep(Duration::from_millis(100));
                store.hold_statistics(krummi::table::StatisticsPoint::EstimateSampled, false);
            })
        };
        let read = store.read().unwrap();
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                deadline_ms: (!cancelled).then_some(100),
                ..ExecutionLimits::default()
            },
            cancel: Some(cancel),
            ..ExecuteOptions::default()
        };
        let started = std::time::Instant::now();
        let error = statement.execute(&read, &args, &options).err().unwrap();
        assert!(
            started.elapsed() >= Duration::from_millis(300),
            "it waited for the sample"
        );
        let expected = if cancelled {
            ErrorKind::Cancelled
        } else {
            ErrorKind::Timeout
        };
        assert_eq!(error.kind(), expected);
        releaser.join().unwrap();
    }
}

/// The rows of [`a_batch_read_into_the_previous_one_gives_every_row_of_every_schema_version`]: `(id, n, s, x)`, its
/// even ids written before `x` was added, with its default, except 10, rewritten after.
fn versioned_rows() -> Vec<Vec<Value<'static>>> {
    (0..40)
        .map(|id: i64| {
            let x = if id % 2 == 1 || id == 10 {
                id as f64
            } else {
                1.5
            };
            vec![
                Value::I64(id),
                Value::I32((id % 5) as i32),
                support::s(&format!("s{id}")),
                Value::F64(x),
            ]
        })
        .collect()
}

#[test]
fn a_batch_read_into_the_previous_one_gives_every_row_of_every_schema_version() {
    // A stream reads each batch into the rows of the previous one; rows of two schema versions alternate in key
    // order, so that a row of each takes the place of one of the other, with a filter and an offset that read rows
    // into a place they leave, from both ends and in batches of several sizes: every row as the table has it.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("n", ColumnType::I32),
            Column::new("s", ColumnType::String),
        ],
        &["id"],
    );
    let expected = versioned_rows();
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for row in expected.iter().step_by(2) {
        let row = [
            ("id", row[0].clone()),
            ("n", row[1].clone()),
            ("s", row[2].clone()),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    let x = Column::new("x", ColumnType::F64).with_default(Value::F64(1.5));
    write.add_column(&t, &x).unwrap();
    for row in expected
        .iter()
        .filter(|row| row[0] == Value::I64(10) || row[3] != Value::F64(1.5))
    {
        let row = [
            ("id", row[0].clone()),
            ("n", row[1].clone()),
            ("s", row[2].clone()),
            ("x", row[3].clone()),
        ];
        write.upsert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    const RANGES: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"i32"},{"type":"u64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":2},"offset":{"param":3},"input":{"op":"sort","keys":[{"col":"id","desc":DESC}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"ge","col":"id","value":{"param":0}},{"op":"not","arg":{"op":"eq","col":"n","value":{"param":1}}}]},"input":{"op":"scan"}}}}}"#;
    let ranges = |desc: bool| RANGES.replace("DESC", &desc.to_string());
    let read = store.read().unwrap();
    for desc in [false, true] {
        let statement = prepare(&store, &ranges(desc));
        let mut args = statement.args();
        let (from, n, count, offset) = (5i64, 3i32, 30u64, 2u64);
        args.set(0, Value::I64(from)).unwrap();
        args.set(1, Value::I32(n)).unwrap();
        args.set(2, Value::U64(count)).unwrap();
        args.set(3, Value::U64(offset)).unwrap();
        let mut wanted: Vec<_> = (expected.iter())
            .filter(|row| matches!(row[0], Value::I64(id) if id >= from) && row[1] != Value::I32(n))
            .cloned()
            .collect();
        if desc {
            wanted.reverse();
        }
        let wanted: Vec<_> = wanted
            .into_iter()
            .skip(offset as usize)
            .take(count as usize)
            .collect();
        for size in [1u32, 2, 3, 7, 64] {
            let mut cursor = statement.execute(&read, &args, &with_batch(size)).unwrap();
            assert_eq!(rows(&mut cursor), wanted, "desc {desc}, batches of {size}");
        }
    }
    let scan = prepare(&store, SCAN);
    for size in [1u32, 3, 64] {
        let mut cursor = scan
            .execute(&read, &scan.args(), &with_batch(size))
            .unwrap();
        assert_eq!(rows(&mut cursor), expected, "the scan in batches of {size}");
    }
}

#[test]
fn a_batch_read_into_the_previous_one_gives_the_rows_of_a_compound_key() {
    // A key of two columns keeps where each starts, so a row of the previous batch cannot take the next one's key and
    // bytes: each row is decoded again, from both ends and in batches of several sizes.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("a", ColumnType::I64).not_null(),
            Column::new("b", ColumnType::String).not_null(),
            Column::new("n", ColumnType::I32),
        ],
        &["a", "b"],
    );
    let expected: Vec<Vec<Value<'static>>> = (0..12i64)
        .map(|i| {
            vec![
                Value::I64(i / 4),
                support::s(&format!("k{i:02}")),
                Value::I32(i as i32),
            ]
        })
        .collect();
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for row in &expected {
        let row = [
            ("a", row[0].clone()),
            ("b", row[1].clone()),
            ("n", row[2].clone()),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    const ORDERED: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"a","desc":DESC},{"col":"b","desc":DESC}],"input":{"op":"scan"}}}"#;
    let read = store.read().unwrap();
    for desc in [false, true] {
        let statement = prepare(&store, &ORDERED.replace("DESC", &desc.to_string()));
        let mut wanted = expected.clone();
        if desc {
            wanted.reverse();
        }
        for size in [1u32, 3, 64] {
            let mut cursor =
                (statement.execute(&read, &statement.args(), &with_batch(size))).unwrap();
            assert_eq!(rows(&mut cursor), wanted, "desc {desc}, batches of {size}");
        }
    }
}

#[test]
fn a_batch_read_into_the_previous_one_gives_the_rows_of_every_keyed_path() {
    // Lookups by key across several keys, and the rows of an index that does not cover the query, read each batch
    // into the rows of the previous one: every alternative the planner considers gives the rows of the table, in
    // batches of several sizes.
    let store = numbers(60);
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    let ix = IndexDefinition::new("ix_n", vec![IndexKey::new("n")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let row = |id: i64| {
        let name = if id % 7 == 0 {
            Value::Null
        } else {
            support::s(&format!("row {id}"))
        };
        vec![Value::I64(id), Value::I32((id % 10) as i32), name]
    };
    const KEYS: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}}],"root":{"op":"sort","keys":[{"col":"id"}],"input":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}}"#;
    const THROUGH: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"sort","keys":[{"col":"n"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"ge","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}"#;
    // A key without a row, a key twice, and keys whose `name` is null.
    let keys = [40i64, 3, 17, 1000, 5, 59, 17, 22, 14, 9, 49];
    let by_key: Vec<_> = [3i64, 5, 9, 14, 17, 22, 40, 49, 59].map(row).to_vec();
    let mut through: Vec<_> = (0..60).filter(|id| id % 10 >= 8).map(row).collect();
    through.sort_by_key(|r| match (&r[1], &r[0]) {
        (Value::I32(n), Value::I64(id)) => (*n, *id),
        _ => unreachable!(),
    });
    let read = store.read().unwrap();
    let keyed = prepare(&store, KEYS);
    let mut keyed_args = keyed.args();
    let list = keys.iter().map(|&id| Value::I64(id)).collect();
    keyed_args.set_list(0, Some(list)).unwrap();
    let indexed = prepare(&store, THROUGH);
    let mut indexed_args = indexed.args();
    indexed_args.set(0, Value::I32(8)).unwrap();
    for (statement, args, wanted, path) in [
        (&keyed, &keyed_args, &by_key, "primary key"),
        (&indexed, &indexed_args, &through, "ix_n"),
    ] {
        let considered = statement.considered(&read, args).unwrap();
        assert!(
            considered.iter().any(|c| c.description.contains(path)),
            "{considered:?}"
        );
        for (alternative, considered) in considered.iter().enumerate() {
            for size in [1u32, 3, 64] {
                let options = with_batch(size);
                let mut cursor =
                    (statement.execute_alternative(&read, args, &options, alternative)).unwrap();
                assert_eq!(
                    &rows(&mut cursor),
                    wanted,
                    "{}, batches of {size}",
                    considered.description
                );
            }
        }
    }
}
