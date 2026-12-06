//! AC-CU8 and AC-CU13 (CU17 and CU18 of the single-table queries PRD): a sort past its memory budget spills to files
//! of its own in `krummi.sort` and gives the right rows; each execution removes only its files, and the folder goes
//! when none is left, also when the cursor is cancelled or dropped halfway, with another execution and an index
//! creation spilling at once, and after a crash; an altered spill fails with input and output and, in a write, the
//! write still commits its other changes; a temporary store fails with limit exceeded and creates no files.

mod support;

use std::path::Path;

use krummi::query::ExecutionLimits;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::{CancelToken, ExecuteOptions};
use support::{rows, s};

const ROWS: i64 = 6_000;

/// A store on disk in `folder` with `t (id i64 key, k i64, pad string)`: `k` is a permutation of the ids, and each row
/// has 200 bytes of padding, so that sorting it all takes more than 1 MiB.
fn store(folder: &Path) -> Store {
    let store = Store::open(folder, &StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("k", ColumnType::I64),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..ROWS {
        let k = (id * 7_919) % ROWS;
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("k", Value::I64(k)),
                    ("pad", s(&format!("{id:0200}"))),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

const BY_K: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"k","desc":true}],"input":{"op":"scan"}}}"#;

/// Options with a memory budget of 256 KiB, so that the sort spills.
fn small() -> ExecuteOptions {
    ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(256 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    }
}

/// The names of the files in `krummi.sort`, or `None` when the folder is not there.
fn sort_files(folder: &Path) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(folder.join("krummi.sort")).ok()?;
    Some(
        entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
    )
}

fn ks(rows: &[Vec<Value<'static>>]) -> Vec<i64> {
    rows.iter()
        .map(|r| match r[1] {
            Value::I64(k) => k,
            _ => panic!("k"),
        })
        .collect()
}

#[test]
fn ac_cu8_a_sort_past_its_memory_spills_and_removes_its_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_K).unwrap();
    let args = statement.args();
    let mut cursor = statement.execute(&read, &args, &small()).unwrap();
    assert!(cursor.next().unwrap().is_some());
    let files = sort_files(tmp.path()).expect("the sort spilled");
    assert!(
        !files.is_empty() && files.iter().all(|f| f.starts_with("query.")),
        "{files:?}"
    );
    let mut all = rows(&mut cursor);
    assert_eq!(all.len() as i64, ROWS - 1);
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
    all.truncate(3);
    assert_eq!(ks(&all), [ROWS - 2, ROWS - 3, ROWS - 4]);
    // With enough memory, no file.
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let got = rows(&mut cursor);
    assert_eq!(ks(&got), (0..ROWS).rev().collect::<Vec<_>>());
    assert_eq!(sort_files(tmp.path()), None);
}

/// AC-CF1 of the one-row cursor PRD: a sort that spills in a write gives the rows the write left, one at a time.
#[test]
fn ac_cf1_a_sort_that_spills_in_a_write_lends_the_rows_after_its_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    let mut expected = Vec::new();
    for id in 0..ROWS + 100 {
        let mut pad = format!("{id:0200}");
        match id % 10 {
            0 => {
                write.delete_row(&table, &[Value::I64(id)]).unwrap();
                continue;
            }
            1 => pad.push_str(" changed"),
            _ => {}
        }
        // The rows the write adds keep `k` distinct.
        let k = if id < ROWS { (id * 7_919) % ROWS } else { id };
        let row = [Value::I64(id), Value::I64(k), s(&pad)];
        if id % 10 == 1 || id >= ROWS {
            let named = [
                ("id", row[0].clone()),
                ("k", row[1].clone()),
                ("pad", row[2].clone()),
            ];
            write.upsert_row(&table, &named).unwrap();
        }
        expected.push((k, row.to_vec()));
    }
    expected.sort_by_key(|(k, _)| std::cmp::Reverse(*k));
    let expected: Vec<_> = expected.into_iter().map(|(_, row)| row).collect();
    let statement = krummi_query::prepare(&write, BY_K).unwrap();
    let mut cursor = statement
        .execute(&write, &statement.args(), &small())
        .unwrap();
    let first = cursor.next().unwrap().unwrap().values();
    assert_eq!(first, expected[0]);
    assert!(sort_files(tmp.path()).is_some(), "the sort spilled");
    assert_eq!(rows(&mut cursor), expected[1..]);
    for _ in 0..3 {
        assert!(cursor.next().unwrap().is_none());
    }
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
    write.commit().unwrap();
}

#[test]
fn ac_cu8_cancelling_or_dropping_a_spilled_cursor_removes_its_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_K).unwrap();
    let args = statement.args();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..small()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert!(cursor.next().unwrap().is_some());
    assert!(sort_files(tmp.path()).is_some());
    cancel.cancel();
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Cancelled);
    assert_eq!(cursor.next().err().unwrap().kind(), ErrorKind::Misuse);
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
    let mut cursor = statement.execute(&read, &args, &small()).unwrap();
    assert!(cursor.next().unwrap().is_some());
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
}

#[test]
fn ac_cu8_two_executions_and_an_index_creation_spill_at_once_each_removing_only_its_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_K).unwrap();
    let args = statement.args();
    let mut a = statement.execute(&read, &args, &small()).unwrap();
    let mut b = statement.execute(&read, &args, &small()).unwrap();
    assert!(a.next().unwrap().is_some());
    assert!(b.next().unwrap().is_some());
    let both = sort_files(tmp.path()).unwrap();
    // An index created meanwhile, with its own sort, removes only its own files.
    krummi::table::testing::with_sort_memory(64 << 10, || {
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        let ix = IndexDefinition::new("ix_pad", vec![IndexKey::new("pad")]);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
    });
    assert_eq!(sort_files(tmp.path()).unwrap(), both);
    let a_rows = rows(&mut a);
    drop(a);
    let left = sort_files(tmp.path()).unwrap();
    assert!(
        !left.is_empty() && left.len() < both.len(),
        "{left:?} of {both:?}"
    );
    let b_rows = rows(&mut b);
    drop(b);
    assert_eq!(a_rows, b_rows);
    assert_eq!(sort_files(tmp.path()), None);
}

#[test]
fn ac_cu8_opening_after_a_crash_removes_what_spills_left() {
    let tmp = tempfile::tempdir().unwrap();
    drop(store(tmp.path()));
    // What a crash in the middle of a spill leaves.
    std::fs::create_dir(tmp.path().join("krummi.sort")).unwrap();
    std::fs::write(
        tmp.path().join("krummi.sort").join("query.7.0000000001"),
        b"x",
    )
    .unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    assert_eq!(sort_files(tmp.path()), None);
    drop(store);
}

#[test]
fn ac_cu8_ac_cu13_an_altered_spill_fails_with_io_and_the_write_still_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write
        .insert_row(&table, &[("id", Value::I64(ROWS)), ("k", Value::I64(-1))])
        .unwrap();
    let error = krummi_pager::testing::with_altered_sort_files(|| {
        let statement = krummi_query::prepare(&write, BY_K).unwrap();
        let args = statement.args();
        let mut cursor = statement.execute(&write, &args, &small()).unwrap();
        cursor.next().err().unwrap()
    });
    assert_eq!(error.kind(), ErrorKind::Io);
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/root"));
    assert_eq!(sort_files(tmp.path()), None);
    write.commit().unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    assert!(read.get_row(&table, &[Value::I64(ROWS)]).unwrap().is_some());
}

#[test]
fn ac_cu8_a_temporary_store_fails_past_its_memory_without_files() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..2_000i64 {
        write
            .insert_row(
                &table,
                &[("id", Value::I64(id)), ("pad", s(&format!("{id:0200}")))],
            )
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"pad","desc":true}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let args = statement.args();
    let mut cursor = statement.execute(&read, &args, &small()).unwrap();
    let error = cursor.next().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    let q = error.query().unwrap();
    assert_eq!(q.path.as_deref(), Some("/root"));
    assert_eq!(q.found, Some(krummi::Detail::text("memory_bytes")));
}

#[test]
fn ac_cu8_more_runs_than_a_merge_reads_merge_in_passes_and_leave_no_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_K).unwrap();
    let args = statement.args();
    // 64 KiB: runs of about 64 KiB, merged two at a time.
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(64 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    let got = rows(&mut cursor);
    drop(cursor);
    assert_eq!(ks(&got), (0..ROWS).rev().collect::<Vec<_>>());
    assert_eq!(sort_files(tmp.path()), None);
}

#[test]
fn ac_cs6_a_spill_past_its_budget_fails_at_the_sort_and_removes_its_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = store(tmp.path());
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_K).unwrap();
    let args = statement.args();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(256 << 10),
            spill_bytes: Some(300_000),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    let error = cursor.next().err().unwrap();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    let q = error.query().unwrap();
    assert_eq!(q.found, Some(krummi::Detail::text("spill_bytes")));
    assert_eq!(q.path.as_deref(), Some("/root"));
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
}

/// A store on disk in `folder`, or a temporary one, with `u (id i64 key, a i32, b i32, pad string)` and an index on each
/// of `a` and `b`: `a` is the id modulo 7 and `b` modulo 11.
fn indexed(folder: Option<&Path>) -> Store {
    let store = match folder {
        Some(folder) => Store::open(folder, &StoreOptions::default()).unwrap(),
        None => Store::open_temporary(&StoreOptions::default()).unwrap(),
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("u", TableMode::CreateNew(&schema))
        .unwrap();
    for name in ["a", "b"] {
        let ix = IndexDefinition::new(format!("ix_{name}"), vec![IndexKey::new(name)]);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
    }
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 7) as i32)),
            ("b", Value::I32((id % 11) as i32)),
            ("pad", s(&format!("{id:040}"))),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The rows of `doc` read by the path the planner describes as `path`, with `options`, and the rows it examined; and
/// whether the spill's files were in `folder` while it was read, none left after.
fn by_path(
    store: &Store,
    doc: &str,
    path: &str,
    options: &ExecuteOptions,
    folder: &Path,
) -> krummi::Result<(Vec<Vec<Value<'static>>>, u64, bool)> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    args.set(1, Value::I32(4)).unwrap();
    let considered = statement.considered(&read, &args).unwrap();
    let at = (considered.iter())
        .position(|c| c.description == path)
        .unwrap_or_else(|| panic!("{path} in {considered:?}"));
    let mut cursor = statement
        .execute_alternative(&read, &args, options, at)
        .unwrap();
    let mut got = Vec::new();
    let mut spilled = false;
    while let Some(row) = cursor.next()? {
        got.push(row.values().into_iter().map(Value::into_owned).collect());
        spilled |= sort_files(folder).is_some();
    }
    let examined = cursor.rows_examined();
    drop(cursor);
    assert_eq!(sort_files(folder), None);
    Ok((got, examined, spilled))
}

/// T2b of the plans and explain run: past its memory, the union of an `or` and the intersection of an `and` spill and
/// give the rows they give in memory, in the same order and examining the same rows, also when the order is the one the
/// sort asked for; a temporary store fails with limit exceeded at the same path as before.
#[test]
fn a_querys_union_and_intersection_spill_and_give_the_same_rows_in_the_same_order() {
    let tmp = tempfile::tempdir().unwrap();
    let store = indexed(Some(tmp.path()));
    let doc = |root: &str| {
        format!(
            r#"{{"krummi":"query/1","table":"u","params":[{{"type":"i32"}},{{"type":"i32"}}],"root":{root}}}"#
        )
    };
    let union = doc(
        r#"{"op":"project","columns":["id","b","pad"],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"lt","col":"a","value":{"param":0}},{"op":"lt","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    );
    // Sorted by a column no path gives: the sort's memory counts with the union's.
    let sorted_union = doc(
        r#"{"op":"sort","keys":[{"col":"pad","desc":true}],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"lt","col":"a","value":{"param":0}},{"op":"lt","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    );
    // Sorted by the order of the second index's entries: the intersection gives it, without a sort.
    let intersect = doc(
        r#"{"op":"sort","keys":[{"col":"b"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"gt","col":"a","value":{"param":0}},{"op":"gt","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#,
    );
    let tight = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(32 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    // Each with the path where a temporary store fails: the scan's, for the union's and the intersection's memory, or the
    // sort's, which passes the budget first.
    let scan = "/root/input/input";
    for (doc, path, expected, fails_at) in [
        (&union, "union of index ix_a, index ix_b", 3_820, scan),
        (
            &sorted_union,
            "union of index ix_a, index ix_b",
            3_820,
            "/root",
        ),
        (
            &intersect,
            "intersection of index ix_a and index ix_b",
            1_401,
            scan,
        ),
    ] {
        let (in_memory, examined, spilled) =
            by_path(&store, doc, path, &ExecuteOptions::default(), tmp.path()).unwrap();
        assert!(!spilled);
        assert_eq!(in_memory.len(), expected, "{path}");
        let (got, spilled_examined, spilled) =
            by_path(&store, doc, path, &tight, tmp.path()).unwrap();
        assert!(spilled, "{path}");
        assert_eq!(got, in_memory, "{path}");
        assert_eq!(spilled_examined, examined, "{path}");
        // A temporary store cannot spill: limit exceeded, as before the key sets.
        let temporary = indexed(None);
        let error = by_path(&temporary, doc, path, &tight, tmp.path())
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{path}");
        let q = error.query().unwrap();
        assert_eq!(q.found, Some(krummi::Detail::text("memory_bytes")));
        assert_eq!(q.path.as_deref(), Some(fails_at), "{path}");
    }
    let ordered = by_path(
        &store,
        &intersect,
        "intersection of index ix_a and index ix_b",
        &tight,
        tmp.path(),
    )
    .unwrap()
    .0;
    let keys: Vec<(i32, i64)> = (ordered.iter())
        .map(|r| match (&r[2], &r[0]) {
            (Value::I32(b), Value::I64(id)) => (*b, *id),
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(keys.is_sorted(), "{keys:?}");
}

/// R4/R3-union-spill-error-state of T2b's review: a union that fails while it hands its rows to a key set, past its spill
/// budget, fails with limit exceeded at the scan's path; every later read of its cursor fails with misuse, never a clean
/// end or rows the union gave before (CF1, CF2 of the one-row cursor PRD), and no spill file is left.
#[test]
fn a_union_that_fails_while_spilling_turns_later_reads_into_misuse() {
    let tmp = tempfile::tempdir().unwrap();
    let store = indexed(Some(tmp.path()));
    let doc = r#"{"krummi":"query/1","table":"u","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"project","columns":["id","b","pad"],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"lt","col":"a","value":{"param":0}},{"op":"lt","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}}"#;
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(32 << 10),
            spill_bytes: Some(1),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    args.set(1, Value::I32(4)).unwrap();
    let considered = statement.considered(&read, &args).unwrap();
    let at = (considered.iter())
        .position(|c| c.description == "union of index ix_a, index ix_b")
        .unwrap();
    let mut cursor = statement
        .execute_alternative(&read, &args, &options, at)
        .unwrap();
    let mut given = 0;
    let error = loop {
        match cursor.next() {
            Ok(Some(_)) => given += 1,
            Ok(None) => panic!("a clean end after {given} rows"),
            Err(error) => break error,
        }
    };
    assert!(given > 0, "the union gave rows in memory first");
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    let q = error.query().unwrap();
    assert_eq!(q.found, Some(krummi::Detail::text("spill_bytes")));
    assert_eq!(q.path.as_deref(), Some("/root/input/input"));
    for _ in 0..2 {
        let Err(later) = cursor.next() else {
            panic!("misuse after the failure")
        };
        assert_eq!(later.kind(), ErrorKind::Misuse);
    }
    drop(cursor);
    assert_eq!(sort_files(tmp.path()), None);
}
