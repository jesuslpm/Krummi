//! Unit tests of the shared statistics (ST8, EC2): what a commit retires.

use super::{Retired, StatsMemory};

/// RDD follow-up (ST8): the columns and indexes removed from a table are forgotten once the table is deleted, whose
/// floor already keeps every statistic of it out; those of the tables still in the store stay.
#[test]
fn deleting_a_table_prunes_its_removed_targets() {
    let memory = StatsMemory::default();
    let removed = |table, id| Retired {
        columns: vec![(table, id)],
        indexes: vec![(table, id + 1)],
        ..Retired::default()
    };
    memory.commit(&removed(1, 10), 5);
    memory.commit(&removed(2, 10), 6);
    assert_eq!(memory.state().removed.len(), 4);
    let deleted = Retired {
        tables: vec![(1, u64::MAX)],
        ..Retired::default()
    };
    memory.commit(&deleted, 7);
    let state = memory.state();
    assert_eq!(state.removed.len(), 2);
    assert!(state.removed.iter().all(|(table, _)| *table == 2));
    assert_eq!(state.floors.get(&1), Some(&u64::MAX));
}

/// RDD follow-up (ST8): emptying a table keeps its removed targets, since its floor does not cover a build of a later
/// snapshot that still had them.
#[test]
fn emptying_a_table_keeps_its_removed_targets() {
    let memory = StatsMemory::default();
    let removed = Retired {
        columns: vec![(1, 10)],
        ..Retired::default()
    };
    memory.commit(&removed, 5);
    let emptied = Retired {
        tables: vec![(1, 3)],
        ..Retired::default()
    };
    memory.commit(&emptied, 6);
    assert!(memory.state().removed.contains(&(1, 10)));
}

fn pair_table(store: &crate::Store, rows: std::ops::Range<i64>) {
    use crate::table::value::{ColumnType, Value};
    let schema = crate::Schema::new(
        vec![
            crate::Column::new("id", ColumnType::I64).not_null(),
            crate::Column::new("n", ColumnType::I64),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("t", crate::TableMode::OpenOrCreate(&schema))
        .unwrap();
    for id in rows {
        let row = [("id", Value::I64(id)), ("n", Value::I64(id % 7))];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
}

fn insert(write: &mut crate::WriteTransaction<'_>, rows: std::ops::Range<i64>) {
    use crate::table::value::Value;
    let table = write.open_table("t").unwrap();
    for id in rows {
        let row = [("id", Value::I64(id)), ("n", Value::I64(id % 7))];
        write.insert_row(&table, &row).unwrap();
    }
}

/// AC-EC3 (EC3): a write that sees more than double the rows of shared statistics of fewer than 500 samples once for
/// two estimates, reads what it built and asks to save nothing; once another transaction shares statistics it can
/// use, its next estimate uses them. Nothing newer than the committed snapshot can be shared while the write holds the
/// turn, so the test shares them through the store's memory, as another transaction's sample would.
#[test]
fn ac_ec3_a_write_uses_its_own_until_it_can_use_shared_ones() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    store.analyze("t", None).unwrap();
    let mut write = store.write().unwrap();
    insert(&mut write, 100..400);
    let table = write.open_table("t").unwrap();
    let condition = crate::Condition::Equal {
        column: "n",
        value: Value::I64(1),
    };
    let samples = store.statistics_samples();
    for _ in 0..2 {
        write.estimate(&table, &condition).unwrap();
    }
    assert_eq!(store.statistics_samples(), samples + 1);
    let own = write.column_statistics(&table, "n").unwrap().unwrap();
    assert_eq!((own.origin_rows, own.origin_counter), (100, 100));
    assert_eq!(store.statistics_work(), (false, 0, 0), "nothing to save");

    let read = store.read().unwrap();
    let handle = read.open_table("t").unwrap();
    let mut built = read.build_statistics(&handle, None).unwrap();
    for (_, stats) in &mut built.columns {
        stats.rows = 1_000;
        stats.counter = 101;
    }
    store.shared().statistics.publish(&built);
    write.estimate(&table, &condition).unwrap();
    assert_eq!(
        store.statistics_samples(),
        samples + 2,
        "the build above only"
    );
    let shared = write.column_statistics(&table, "n").unwrap().unwrap();
    assert_eq!((shared.origin_rows, shared.origin_counter), (1_000, 101));
}

/// Codex R2 (EC3, ST18): an equality over a list of columns keeps using what a write built as its own, of a column and
/// of an index prefix, as the equality of one column does: two estimates sample once.
#[test]
fn ac_ec3_an_equality_of_columns_uses_its_own_statistics() {
    use crate::table::value::Value;
    for indexed in [false, true] {
        let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
        pair_table(&store, 0..100);
        if indexed {
            let mut write = store.write().unwrap();
            let table = write.open_table("t").unwrap();
            let ix = crate::IndexDefinition::new("ix_n", vec![crate::IndexKey::new("n")]);
            (write.create_index(&table, &ix, crate::IndexMode::CreateNew)).unwrap();
            write.commit().unwrap();
        }
        store.analyze("t", None).unwrap();
        let mut write = store.write().unwrap();
        insert(&mut write, 100..400);
        let table = write.open_table("t").unwrap();
        let condition = crate::Condition::EqualColumns(vec![("n", Value::I64(1))]);
        let samples = store.statistics_samples();
        for _ in 0..2 {
            write.estimate(&table, &condition).unwrap();
        }
        assert_eq!(store.statistics_samples(), samples + 1, "indexed {indexed}");
    }
}

/// AC-EC8 (EC2): on a store on disk, the statistics a write analyzed are shared once its deferred commit returns,
/// before it is durable; a commit that fails changes nothing; and when making a commit durable fails (T12), what it
/// shared stays until the store closes.
#[test]
fn ac_ec8_the_shared_statistics_change_when_the_commit_returns() {
    use crate::table::value::Value;
    struct Resume<'s>(&'s crate::Store);
    impl Drop for Resume<'_> {
        fn drop(&mut self) {
            self.0.shared().engine.set_journal_paused(false);
        }
    }
    let origin = |store: &crate::Store| {
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        let found = read.column_statistics(&table, "n").unwrap();
        (
            read.row_count(&table).unwrap(),
            found.map(|s| s.origin_counter),
        )
    };
    let analyzed = |write: &mut crate::WriteTransaction<'_>, rows| {
        insert(write, rows);
        let table = write.open_table("t").unwrap();
        write.analyze(&table, None).unwrap();
        write.modification_counter(&table).unwrap()
    };
    let tmp = tempfile::tempdir().unwrap();
    let store = crate::Store::open(tmp.path(), &crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);

    store.shared().engine.set_journal_paused(true);
    let resume = Resume(&store);
    let mut write = store.write().unwrap();
    let first = analyzed(&mut write, 100..200);
    write.commit_deferred().unwrap();
    assert_eq!(
        origin(&store),
        (100, Some(first)),
        "shared before it is durable"
    );
    drop(resume);
    store.make_durable().unwrap();

    let mut write = store.write().unwrap();
    analyzed(&mut write, 200..300);
    let full = crate::Error::DiskFull {
        folder: tmp.path().to_path_buf(),
    };
    store.shared().engine.set_page_fault(Some((0, full)));
    let failed = write.open_table("t").and_then(|table| {
        let row = [("id", Value::I64(-1)), ("n", Value::I64(0))];
        write.insert_row(&table, &row)
    });
    assert!(failed.is_err());
    assert!(write.commit().is_err());
    assert_eq!(
        origin(&store),
        (200, Some(first)),
        "a failed commit changes nothing"
    );

    store.shared().engine.set_journal_paused(true);
    let resume = Resume(&store);
    let mut write = store.write().unwrap();
    let last = analyzed(&mut write, 300..400);
    write.commit_deferred().unwrap();
    krummi_pager::testing::reset();
    krummi_pager::testing::inject(
        krummi_pager::testing::Op::Write,
        0,
        krummi_pager::testing::Action::Fail(std::io::ErrorKind::Other),
    );
    drop(resume);
    assert!(store.make_durable().is_err());
    krummi_pager::testing::reset();
    assert_eq!(origin(&store).1, Some(last), "until the store closes");
    drop(store.close());
}

/// Verifier follow-up (EC4): a read of the saved statistics that unwinds ends its read in progress, so the next
/// transaction that needs them reads them instead of waiting forever.
#[test]
fn a_read_that_unwinds_leaves_no_read_in_progress() {
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    let shared = store.shared();
    let target = super::Target::Column(1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared.shared_statistics(7, target, &|| panic!("injected"))
    }));
    assert!(unwound.is_err());
    assert!(!shared.statistics.state().slots.contains_key(&(7, target)));
    assert!(shared.shared_statistics(7, target, &|| Ok(None)).is_ok());
}
