//! The statistics the whole store shares (shared statistics PRD): AC-EC1 to AC-EC6, each on a store on disk and on a
//! temporary one (AC-EC7), but for what depends on reopening (ST11). AC-EC3's write that later finds usable shared
//! statistics and AC-EC8 need the store's internals and are unit tests of the crate (`estimate_tests.rs`).

use std::ops::Bound;
use std::time::{Duration, Instant};

use krummi::table::StatisticsPoint;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, Condition, ErrorKind, IndexDefinition, IndexKey, IndexMode, ReadTable, ReadTransaction,
    Schema, Store, StoreOptions, TableMode,
};

use super::support::*;

/// A table of an `i64` key `id`, three `i64` columns and an index `ix` on `a` and `b`.
fn schema() -> Schema {
    Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I64),
            Column::new("b", ColumnType::I64),
            Column::new("c", ColumnType::I64),
        ],
        &["id"],
    )
}

fn row(id: i64) -> [(&'static str, Value<'static>); 4] {
    [
        ("id", Value::I64(id)),
        ("a", Value::I64(id % 4)),
        ("b", Value::I64(id % 3)),
        ("c", Value::I64(id % 5)),
    ]
}

/// Creates the table `name` with its index and the rows `ids`, and commits.
fn create(store: &Store, name: &str, ids: std::ops::Range<i64>) {
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with(name, TableMode::CreateNew(&schema()))
        .unwrap();
    let ix = IndexDefinition::new("ix", vec![IndexKey::new("a"), IndexKey::new("b")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    for id in ids {
        write.insert_row(&table, &row(id)).unwrap();
    }
    write.commit().unwrap();
}

/// Adds the rows `ids` to the table `name` and commits.
fn insert(store: &Store, name: &str, ids: std::ops::Range<i64>) {
    let mut write = store.write().unwrap();
    let table = write.open_table(name).unwrap();
    for id in ids {
        write.insert_row(&table, &row(id)).unwrap();
    }
    write.commit().unwrap();
}

/// Every row: the estimate is exactly the rows the transaction sees (ST2).
fn every(column: &str) -> Condition<'_> {
    Condition::Range {
        column,
        lower: Bound::Unbounded,
        upper: Bound::Unbounded,
    }
}

fn equal(column: &str, n: i64) -> Condition<'_> {
    Condition::Equal {
        column,
        value: Value::I64(n),
    }
}

/// The origin counter of the statistics of `column` that `read` sees, if any (ST16).
fn column_counter(read: &ReadTransaction<'_>, table: &ReadTable<'_>, column: &str) -> Option<u64> {
    let found = read.column_statistics(table, column).unwrap()?;
    assert!(!found.stale, "{column}: {found:?}");
    Some(found.origin_counter)
}

/// The origin counter of the statistics of the prefix of `ix` that `read` sees, if any (ST16).
fn prefix_counter(read: &ReadTransaction<'_>, table: &ReadTable<'_>) -> Option<u64> {
    let found = read.index_statistics(table, "ix").unwrap()?;
    assert!(!found[0].stale, "{found:?}");
    Some(found[0].origin_counter)
}

/// The counter of the table `name` that a new read sees.
fn counter(store: &Store, name: &str) -> u64 {
    let read = store.read().unwrap();
    let table = read.open_table(name).unwrap();
    read.modification_counter(&table).unwrap()
}

/// Releases the read of saved statistics it holds when dropped, also when a test fails, so that the threads held there
/// end and the test does not hang.
struct Held<'s>(&'s Store);

impl<'s> Held<'s> {
    fn new(store: &'s Store) -> Held<'s> {
        store.hold_statistics(StatisticsPoint::SavedRead, true);
        Held(store)
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.hold_statistics(StatisticsPoint::SavedRead, false);
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// AC-EC1 (EC1, EC2): a read open before a write analyzes and commits then uses that analyze's statistics, of a column
/// and of an index prefix, in its estimates and its reads of statistics, not stale for it and without reading the store;
/// before the commit only the write sees them, and an analyze that aborts is seen by no other transaction.
#[test]
fn ac_ec1_an_older_read_uses_what_a_write_analyzed_once_it_commits() {
    stores(|store, _| {
        create(store, "t", 0..1_000);
        store.analyze("t", None).unwrap();
        let before = counter(store, "t");
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        assert_eq!(column_counter(&read, &table, "a"), Some(before));
        assert_eq!(prefix_counter(&read, &table), Some(before));

        let mut write = store.write().unwrap();
        let written = write.open_table("t").unwrap();
        for id in 1_000..1_600 {
            write.insert_row(&written, &row(id)).unwrap();
        }
        write.analyze(&written, None).unwrap();
        let analyzed = write.modification_counter(&written).unwrap();
        assert!(analyzed > before);
        let own = write.column_statistics(&written, "a").unwrap().unwrap();
        assert_eq!(own.origin_counter, analyzed, "the write sees its own");
        let other = store.read().unwrap();
        let other_table = other.open_table("t").unwrap();
        assert_eq!(column_counter(&other, &other_table, "a"), Some(before));
        assert_eq!(column_counter(&read, &table, "a"), Some(before));
        write.commit().unwrap();

        let reads = store.statistics_reads(&table);
        assert!(!read.estimate(&table, &equal("a", 1)).unwrap().stale);
        let pair = Condition::EqualColumns(vec![("a", Value::I64(1)), ("b", Value::I64(1))]);
        let joint = read.estimate(&table, &pair).unwrap();
        assert!(joint.joint && !joint.stale, "{joint:?}");
        assert_eq!(column_counter(&read, &table, "a"), Some(analyzed));
        assert_eq!(prefix_counter(&read, &table), Some(analyzed));
        assert_eq!(
            store.statistics_reads(&table),
            reads,
            "no read of the store"
        );

        let mut write = store.write().unwrap();
        let written = write.open_table("t").unwrap();
        for id in 1_600..2_000 {
            write.insert_row(&written, &row(id)).unwrap();
        }
        write.analyze(&written, None).unwrap();
        write.abort();
        assert_eq!(column_counter(&read, &table, "a"), Some(analyzed));
        let after = store.read().unwrap();
        let after_table = after.open_table("t").unwrap();
        assert_eq!(column_counter(&after, &after_table, "a"), Some(analyzed));
        assert_eq!(prefix_counter(&after, &after_table), Some(analyzed));
    });
}

/// Creates the table `name`, analyzes it and opens a read that sees its statistics.
fn analyzed_read<'s>(store: &'s Store, name: &str) -> ReadTransaction<'s> {
    create(store, name, 0..600);
    store.analyze(name, None).unwrap();
    let read = store.read().unwrap();
    let table = read.open_table(name).unwrap();
    assert!(column_counter(&read, &table, "a").is_some());
    assert!(prefix_counter(&read, &table).is_some());
    read
}

/// AC-EC2 (EC2, ST8): once a write that removes a column or an index, empties the table, deletes it or overwrites it by
/// renaming another commits, no estimate or read of statistics that starts after uses what it removed, the older read's
/// neither, without reading the store; a write that removes and analyzes leaves what it analyzed; and a removal that
/// aborts leaves the shared ones.
#[test]
fn ac_ec2_a_committed_removal_ends_the_shared_statistics_for_everyone() {
    stores(|store, _| {
        let read = analyzed_read(store, "columns");
        let table = read.open_table("columns").unwrap();
        let mut write = store.write().unwrap();
        let written = write.open_table("columns").unwrap();
        write.drop_index(&written, "ix").unwrap();
        write.drop_column(&written, "c").unwrap();
        write.commit().unwrap();
        let reads = store.statistics_reads(&table);
        assert_eq!(read.column_statistics(&table, "c").unwrap(), None);
        assert_eq!(read.index_statistics(&table, "ix").unwrap(), None);
        assert!(
            column_counter(&read, &table, "a").is_some(),
            "the others stay"
        );
        assert_eq!(store.statistics_reads(&table), reads);
        assert!(read.estimate(&table, &equal("c", 1)).is_ok());

        for (name, removal) in [("emptied", 0), ("deleted", 1), ("overwritten", 2)] {
            let read = analyzed_read(store, name);
            let table = read.open_table(name).unwrap();
            let mut write = store.write().unwrap();
            match removal {
                0 => {
                    let _ = write.open_table_with(name, TableMode::Empty).unwrap();
                }
                1 => write.delete_table(name).unwrap(),
                _ => {
                    let schema = schema();
                    let _ = write
                        .open_table_with("other", TableMode::CreateNew(&schema))
                        .unwrap();
                    write.rename_table("other", name, true).unwrap();
                }
            }
            write.commit().unwrap();
            let reads = store.statistics_reads(&table);
            assert_eq!(read.column_statistics(&table, "a").unwrap(), None, "{name}");
            assert_eq!(read.index_statistics(&table, "ix").unwrap(), None, "{name}");
            assert_eq!(store.statistics_reads(&table), reads, "{name}");
        }

        let read = analyzed_read(store, "analyzed");
        let table = read.open_table("analyzed").unwrap();
        let mut write = store.write().unwrap();
        let written = write.open_table("analyzed").unwrap();
        write.drop_column(&written, "c").unwrap();
        write
            .insert_row(&written, &[("id", Value::I64(-1))])
            .unwrap();
        write.analyze(&written, None).unwrap();
        let analyzed = write.modification_counter(&written).unwrap();
        write.commit().unwrap();
        assert_eq!(column_counter(&read, &table, "a"), Some(analyzed));
        assert_eq!(prefix_counter(&read, &table), Some(analyzed));

        let mut write = store.write().unwrap();
        let written = write.open_table("analyzed").unwrap();
        write.drop_index(&written, "ix").unwrap();
        write.drop_column(&written, "b").unwrap();
        write.abort();
        assert_eq!(column_counter(&read, &table, "b"), Some(analyzed));
        assert_eq!(prefix_counter(&read, &table), Some(analyzed));
    });
}

/// AC-EC3 (EC3): a read open before a committed emptying, with rows added after it, samples its snapshot once for two
/// estimates of a column, both of the rows it sees, and asks to save nothing; a new read samples the new rows. The same
/// when the table is deleted and created again with its name.
#[test]
fn ac_ec3_a_sample_that_cannot_be_shared_serves_its_transaction() {
    for recreate in [false, true] {
        stores(|store, _| {
            let name = if recreate { "recreated" } else { "emptied" };
            create(store, name, 0..200);
            let old = store.read().unwrap();
            let mut write = store.write().unwrap();
            if recreate {
                write.delete_table(name).unwrap();
                let _ = write
                    .open_table_with(name, TableMode::CreateNew(&schema()))
                    .unwrap();
            } else {
                let _ = write.open_table_with(name, TableMode::Empty).unwrap();
            }
            write.commit().unwrap();
            insert(store, name, 1_000..1_300);
            let table = old.open_table(name).unwrap();
            let samples = store.statistics_samples();
            for _ in 0..2 {
                let found = old.estimate(&table, &every("a")).unwrap();
                assert_eq!(found.rows, 200.0, "{name}");
            }
            assert_eq!(store.statistics_samples(), samples + 1, "{name}");
            assert_eq!(
                store.statistics_work(),
                (false, 0, 0),
                "{name}: nothing to save"
            );
            let new = store.read().unwrap();
            let new_table = new.open_table(name).unwrap();
            assert_eq!(new.estimate(&new_table, &every("a")).unwrap().rows, 300.0);
            assert_eq!(store.statistics_samples(), samples + 2, "{name}");
            store.wait_statistics_idle();
        });
    }
}

/// AC-EC3 (EC3): a read that samples for a column without statistics, of a table whose other columns have shared ones
/// newer than its snapshot, still reads those shared ones.
#[test]
fn ac_ec3_a_sample_keeps_the_newer_shared_statistics_of_the_other_columns() {
    stores(|store, _| {
        create(store, "t", 0..100);
        let old = store.read().unwrap();
        insert(store, "t", 100..200);
        store.analyze("t", Some("a")).unwrap();
        let analyzed = counter(store, "t");
        let table = old.open_table("t").unwrap();
        let samples = store.statistics_samples();
        assert_eq!(old.estimate(&table, &every("c")).unwrap().rows, 100.0);
        assert_eq!(store.statistics_samples(), samples + 1);
        assert_eq!(column_counter(&old, &table, "a"), Some(analyzed));
        store.wait_statistics_idle();
    });
}

/// AC-EC4 (EC4, EC7): after reopening, ten reads that estimate a column with saved statistics read them from the store
/// once, sample nothing and ask to save nothing; ten that estimate one without read once and sample once; and a second
/// transaction that needs statistics another one is reading waits for that read, and both give the same.
#[test]
fn ac_ec4_the_saved_statistics_are_read_once() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    create(&store, "t", 0..1_000);
    create(&store, "u", 0..1_000);
    store.analyze("t", Some("a")).unwrap();
    store.analyze("u", Some("a")).unwrap();
    store.close().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    let handle = store.read().unwrap();
    let table = handle.open_table("t").unwrap();
    for _ in 0..10 {
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        read.estimate(&t, &equal("a", 1)).unwrap();
    }
    assert_eq!(store.statistics_reads(&table), 1);
    assert_eq!(store.statistics_samples(), 0);
    assert_eq!(store.statistics_work(), (false, 0, 0), "nothing to save");
    for _ in 0..10 {
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        read.estimate(&t, &equal("b", 1)).unwrap();
    }
    assert_eq!(store.statistics_reads(&table), 2);
    assert_eq!(store.statistics_samples(), 1);
    store.wait_statistics_idle();

    let other = handle.open_table("u").unwrap();
    std::thread::scope(|scope| {
        let held = Held::new(&store);
        let estimate = || {
            let read = store.read().unwrap();
            let u = read.open_table("u").unwrap();
            read.estimate(&u, &equal("a", 1)).unwrap()
        };
        let first = scope.spawn(estimate);
        wait_until("the first read", || store.statistics_reads(&other) == 1);
        let second = scope.spawn(estimate);
        wait_until("a waiter", || store.statistics_waiting() == 1);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!second.is_finished(), "it waits for the read");
        drop(held);
        assert_eq!(first.join().unwrap(), second.join().unwrap());
    });
    assert_eq!(store.statistics_reads(&other), 1);
    drop(handle);
    store.close().unwrap();
}

/// AC-EC5 (EC2, EC4): a read of statistics whose read of the saved ones is held after reading gives what it read when
/// released, while a write that analyzes commits without waiting for it, and every estimate or read of statistics that
/// starts after the commit uses that analyze's; when the write empties the table instead, none uses what was read. On
/// a temporary store what was read is that there are none, as it keeps nothing it would read again (ST11).
#[test]
fn ac_ec5_a_read_overtaken_by_a_commit_is_not_shared() {
    for disk in [true, false] {
        for empty in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let store = if disk {
                let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
                create(&store, "t", 0..1_000);
                store.analyze("t", None).unwrap();
                store.close().unwrap();
                Store::open(tmp.path(), &StoreOptions::default()).unwrap()
            } else {
                let store = Store::open_temporary(&StoreOptions::default()).unwrap();
                create(&store, "t", 0..1_000);
                store
            };
            let saved = disk.then(|| counter(&store, "t"));
            overtaken(&store, saved, empty);
            store.close().unwrap();
        }
    }
}

fn overtaken(store: &Store, saved: Option<u64>, empty: bool) {
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let analyzed = std::thread::scope(|scope| {
        let hold = Held::new(store);
        let held = scope.spawn(|| {
            read.column_statistics(&table, "a")
                .unwrap()
                .map(|s| s.origin_counter)
        });
        wait_until("the held read", || store.statistics_reads(&table) == 1);
        let mut write = store.write().unwrap();
        let written = write.open_table("t").unwrap();
        if empty {
            let _ = write.open_table_with("t", TableMode::Empty).unwrap();
            write.insert_row(&written, &row(5_000)).unwrap();
        } else {
            write.insert_row(&written, &row(5_000)).unwrap();
            write.analyze(&written, None).unwrap();
        }
        let analyzed = write.modification_counter(&written).unwrap();
        write.commit().unwrap();
        drop(hold);
        assert_eq!(held.join().unwrap(), saved, "it gives what it read");
        analyzed
    });
    let expected = (!empty).then_some(analyzed);
    assert_eq!(column_counter(&read, &table, "a"), expected);
    let new = store.read().unwrap();
    let new_table = new.open_table("t").unwrap();
    assert_eq!(column_counter(&new, &new_table, "a"), expected);
    assert_eq!(store.statistics_reads(&table), 1);
}

/// AC-EC6 (EC5): with each class, a failed read of the saved statistics makes an estimate of a read sample and give its
/// rows, and the next transaction does not sample again; an estimate in a write samples and the write commits; and a
/// read of statistics fails with the class.
#[test]
fn ac_ec6_a_failed_read_of_the_saved_statistics_samples() {
    stores(|store, _| {
        for (at, kind) in [ErrorKind::Damaged, ErrorKind::Io, ErrorKind::OutOfMemory]
            .into_iter()
            .enumerate()
        {
            let name = format!("read{at}");
            create(store, &name, 0..100);
            store.fail_next_statistics_read(Some(kind));
            let samples = store.statistics_samples();
            let read = store.read().unwrap();
            let table = read.open_table(&name).unwrap();
            assert_eq!(read.estimate(&table, &every("a")).unwrap().rows, 100.0);
            assert_eq!(store.statistics_samples(), samples + 1, "{kind:?}");
            assert_eq!(store.statistics_reads(&table), 1);
            let next = store.read().unwrap();
            let next_table = next.open_table(&name).unwrap();
            next.estimate(&next_table, &every("a")).unwrap();
            assert_eq!(store.statistics_samples(), samples + 1, "{kind:?}");

            let name = format!("write{at}");
            create(store, &name, 0..100);
            store.fail_next_statistics_read(Some(kind));
            let samples = store.statistics_samples();
            let write = store.write().unwrap();
            let table = write.open_table(&name).unwrap();
            assert_eq!(write.estimate(&table, &every("a")).unwrap().rows, 100.0);
            assert_eq!(store.statistics_samples(), samples + 1, "{kind:?}");
            write.commit().unwrap();

            let name = format!("statistics{at}");
            create(store, &name, 0..100);
            store.fail_next_statistics_read(Some(kind));
            let read = store.read().unwrap();
            let table = read.open_table(&name).unwrap();
            let error = read.column_statistics(&table, "a").unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(store.statistics_reads(&table), 1);
            store.wait_statistics_idle();
        }
    });
}

/// Verifier follow-up (EC4, EC5): a transaction waiting for a read of the saved statistics that fails reads them
/// itself, without failing or sampling.
#[test]
fn ac_ec5_a_waiter_reads_again_after_a_failed_read() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    create(&store, "u", 0..1_000);
    store.analyze("u", Some("a")).unwrap();
    store.close().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    let handle = store.read().unwrap();
    let other = handle.open_table("u").unwrap();
    std::thread::scope(|scope| {
        let held = Held::new(&store);
        store.fail_next_statistics_read(Some(ErrorKind::Io));
        let first = scope.spawn(|| {
            let read = store.read().unwrap();
            let u = read.open_table("u").unwrap();
            read.column_statistics(&u, "a").map(|s| s.is_some())
        });
        wait_until("the first read", || store.statistics_reads(&other) == 1);
        let second = scope.spawn(|| {
            let read = store.read().unwrap();
            let u = read.open_table("u").unwrap();
            read.estimate(&u, &equal("a", 1)).unwrap()
        });
        wait_until("a waiter", || store.statistics_waiting() == 1);
        drop(held);
        assert_eq!(first.join().unwrap().unwrap_err().kind(), ErrorKind::Io);
        let est = second.join().unwrap();
        assert!(!est.stale);
    });
    assert_eq!(store.statistics_reads(&other), 2);
    assert_eq!(store.statistics_samples(), 0);
    drop(handle);
    store.close().unwrap();
}

/// Verifier follow-up (EC5): in a write, a failed read of the saved statistics fails a read of statistics (ST16)
/// with its class, and the next one reads them.
#[test]
fn ac_ec5_a_write_reports_a_failed_read_of_statistics() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    create(&store, "u", 0..1_000);
    store.analyze("u", None).unwrap();
    store.close().unwrap();
    let store = Store::open(tmp.path(), &StoreOptions::default()).unwrap();
    let write = store.write().unwrap();
    let t = write.open_table("u").unwrap();
    store.fail_next_statistics_read(Some(ErrorKind::Damaged));
    assert_eq!(
        write.column_statistics(&t, "a").unwrap_err().kind(),
        ErrorKind::Damaged
    );
    assert!(write.column_statistics(&t, "a").unwrap().is_some());
    store.fail_next_statistics_read(Some(ErrorKind::Io));
    assert_eq!(
        write.index_statistics(&t, "ix").unwrap_err().kind(),
        ErrorKind::Io
    );
    assert!(write.index_statistics(&t, "ix").unwrap().is_some());
    write.abort();
    store.close().unwrap();
}

/// Verifier follow-up (EC2, EC7): the statistics a commit saved are shared as saved, so the estimates that use
/// them sample nothing and ask for no save.
#[test]
fn ac_ec7_the_statistics_a_commit_saved_ask_for_no_save() {
    stores(|store, _| {
        create(store, "t", 0..1_000);
        store.analyze("t", None).unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        let mut write = store.write().unwrap();
        let written = write.open_table("t").unwrap();
        for id in 1_000..1_600 {
            write.insert_row(&written, &row(id)).unwrap();
        }
        write.analyze(&written, None).unwrap();
        write.commit().unwrap();
        store.wait_statistics_idle();
        let samples = store.statistics_samples();
        read.estimate(&table, &equal("a", 1)).unwrap();
        let pair = Condition::EqualColumns(vec![("a", Value::I64(1)), ("b", Value::I64(1))]);
        read.estimate(&table, &pair).unwrap();
        assert_eq!(store.statistics_work(), (false, 0, 0));
        assert_eq!(store.statistics_samples(), samples);
    });
}
