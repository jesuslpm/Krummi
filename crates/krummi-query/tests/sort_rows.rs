//! The rows of a sort (CU10, CU15–CU17 of the single-table queries PRD, AC-CS10 and AC-CU12 of the queries PRD): a
//! sort that stays in memory hands out the table's rows themselves, so that their text borrows the transaction's
//! pages as a scan without sort does, also with a top-k; one that spills gives the right rows of its projection; and
//! the sort itself notices a cancellation while it orders the rows.

mod support;

use std::path::Path;

use krummi::query::ExecutionLimits;
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{CancelToken, Cursor, ExecuteOptions};
use support::{numbers, rows, s};

const ROWS: i64 = 6_000;

/// The `k` of row `id`: a permutation of the ids.
fn k_of(id: i64) -> i64 {
    (id * 7_919) % ROWS
}

/// The padding of row `id`: 200 bytes, so that sorting every row takes more than 1 MiB.
fn pad_of(id: i64) -> String {
    format!("{id:0200}")
}

/// `t (id i64 key, k i64, pad string)` with `ROWS` rows, in `store`.
fn fill(store: &Store) {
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
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("k", Value::I64(k_of(id))),
                    ("pad", s(&pad_of(id))),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
}

/// `pad` and `id` of `t` by `k` descending, the first `count` rows (all with `None`), with its arguments.
fn by_k(
    read: &krummi::ReadTransaction<'_>,
    count: Option<u64>,
) -> (krummi_query::Statement, krummi_query::Args) {
    let sort = r#"{"op":"sort","keys":[{"col":"k","desc":true}],"input":{"op":"scan"}}"#;
    let (params, input) = match count {
        None => ("", sort.to_owned()),
        Some(_) => (
            r#"{"type":"u64"}"#,
            format!(r#"{{"op":"limit","count":{{"param":0}},"input":{sort}}}"#),
        ),
    };
    let document = format!(
        r#"{{"krummi":"query/1","table":"t","params":[{params}],"root":{{"op":"project","columns":["pad","id"],"input":{input}}}}}"#
    );
    let statement = krummi_query::prepare(read, &document).unwrap();
    let mut args = statement.args();
    if let Some(count) = count {
        args.set(0, Value::U64(count)).unwrap();
    }
    (statement, args)
}

/// The ids of the rows by `k` descending: the order the sort must give.
fn expected_ids() -> Vec<i64> {
    let mut ids: Vec<i64> = (0..ROWS).collect();
    ids.sort_by_key(|&id| std::cmp::Reverse(k_of(id)));
    ids
}

fn id_of(value: &Value<'_>) -> i64 {
    match value {
        Value::I64(id) => *id,
        other => panic!("an id: {other:?}"),
    }
}

fn text_ptr(value: &Value<'_>) -> *const u8 {
    match value {
        Value::String(text) => text.as_ptr(),
        other => panic!("a text: {other:?}"),
    }
}

/// Reads every batch of `cursor`, checking that each row's `pad` is the text that the table's row holds, and returns
/// the ids in order, after checking that the sort handed out the text at the address where the table's row holds it
/// (AC-CS10). A sort that copied its rows would hand out none so; but a scan of a temporary store, also without a sort,
/// hands out copies of the rows of some of its first leaves when other tests run at once (up to 259 of these 6,000
/// rows, measured), so most of them, not all, must be at the same address.
fn borrowed_ids(read: &krummi::ReadTransaction<'_>, cursor: &mut Cursor<'_>) -> Vec<i64> {
    let table = read.open_table("t").unwrap();
    let mut ids = Vec::new();
    let mut borrowed = 0;
    loop {
        let batch = cursor.next_batch().unwrap();
        if batch.is_empty() {
            break;
        }
        for row in batch.iter() {
            let pad = row.value(0).unwrap();
            let id = id_of(&row.value(1).unwrap());
            let stored = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
            let direct = stored.get("pad").unwrap();
            assert_eq!(pad, direct, "row {id}");
            borrowed += usize::from(text_ptr(&pad) == text_ptr(&direct));
            ids.push(id);
        }
    }
    assert!(
        borrowed * 2 > ids.len(),
        "{borrowed} of {} rows borrow the pages",
        ids.len()
    );
    ids
}

#[test]
fn ac_cs10_a_sort_in_memory_hands_out_values_that_borrow_the_pages() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    fill(&store);
    let read = store.read().unwrap();
    let (statement, args) = by_k(&read, None);
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(borrowed_ids(&read, &mut cursor), expected_ids());
}

#[test]
fn ac_cs10_a_top_k_in_memory_hands_out_values_that_borrow_the_pages() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    fill(&store);
    let read = store.read().unwrap();
    // Fewer rows than the table, so that the sort cuts them back as they come.
    let (statement, args) = by_k(&read, Some(100));
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let mut expected = expected_ids();
    expected.truncate(100);
    assert_eq!(borrowed_ids(&read, &mut cursor), expected);
}

/// Whether the store in `folder` has a sort's files now.
fn spilled(folder: &Path) -> bool {
    std::fs::read_dir(folder.join("krummi.sort")).is_ok_and(|mut entries| entries.next().is_some())
}

#[test]
fn ac_cu8_a_sort_that_spills_gives_the_rows_of_its_projection() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    fill(&store);
    let read = store.read().unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            // Runs that one merge reads at once: `spill.rs` merges in passes.
            memory_bytes: Some(512 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    for count in [None, Some(3_000)] {
        let (statement, args) = by_k(&read, count);
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        let first = cursor.next_batch().unwrap().len();
        assert!(spilled(tmp.path()), "{count:?}: the sort spilled");
        assert_eq!(first, 256);
        // The rest of the rows, then the first batch's again, to compare them all.
        let rest = rows(&mut cursor);
        drop(cursor);
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        let mut all = rows(&mut cursor);
        drop(cursor);
        assert_eq!(all.len(), first + rest.len());
        let mut expected = expected_ids();
        expected.truncate(count.map_or(usize::MAX, |c| c as usize));
        let ids: Vec<i64> = all.iter().map(|r| id_of(&r[1])).collect();
        assert_eq!(ids, expected, "{count:?}");
        for row in all.drain(..) {
            assert_eq!(row[0], s(&pad_of(id_of(&row[1]))), "{count:?}");
        }
    }
    assert!(!spilled(tmp.path()));
}

/// The rows of the scan of [`sort_5120`]: examined and pushed, they are 10 checks exactly, so that only the sort's own
/// checks can notice a cancellation between the end of the scan and the first batch's 256 rows.
const SCANNED: i64 = 5_120;

/// The first batch of a sort of `SCANNED` rows, with a token cancelled when the sort has moved `cancel_at` rows: its
/// error, if any, and the rows examined.
fn sort_5120(cancel_at: Option<u64>) -> (Option<ErrorKind>, u64) {
    let store = numbers(SCANNED);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"name","desc":true}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let args = statement.args();
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        cancel: Some(cancel.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    let error =
        krummi::query::testing::with_cancel_at_sorted(cancel_at.unwrap_or(0), cancel, || {
            cursor.next_batch().err().map(|e| e.kind())
        });
    (error, cursor.rows_examined())
}

#[test]
fn ac_cu12_a_cancellation_while_the_sort_orders_its_rows_fails_the_call() {
    // Cancelled when the sort moves its first row, after the scan examined every row.
    assert_eq!(
        sort_5120(Some(1)),
        (Some(ErrorKind::Cancelled), SCANNED as u64)
    );
}

#[test]
fn ac_cu12_a_cancellation_after_the_sort_of_its_runs_is_noticed_before_it_merges_them() {
    // Cancelled once the five runs of 1,024 rows are sorted, before their merge moves a row: noticed there.
    assert_eq!(
        sort_5120(Some(SCANNED as u64)),
        (Some(ErrorKind::Cancelled), SCANNED as u64)
    );
    assert_eq!(krummi::query::testing::rows_sorted(), SCANNED as u64);
}

#[test]
fn ac_cu12_the_sort_checks_its_cancellation_every_1024_rows_it_moves() {
    assert_eq!(sort_5120(None), (None, SCANNED as u64));
    // The runs, then their merges.
    assert!(krummi::query::testing::rows_sorted() > SCANNED as u64);
    let longest = krummi::query::testing::longest_unchecked_sort();
    assert!(longest <= 1_024, "{longest} rows moved between two checks");
}
