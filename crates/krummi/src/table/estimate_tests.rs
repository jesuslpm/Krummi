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
    memory.commit(&removed(1, 10), 5, true);
    memory.commit(&removed(2, 10), 6, true);
    assert_eq!(memory.state().removed.len(), 4);
    let deleted = Retired {
        tables: vec![(1, u64::MAX)],
        ..Retired::default()
    };
    memory.commit(&deleted, 7, true);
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
    memory.commit(&removed, 5, true);
    let emptied = Retired {
        tables: vec![(1, 3)],
        ..Retired::default()
    };
    memory.commit(&emptied, 6, true);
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
        let stats = std::sync::Arc::make_mut(stats);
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
/// of a two-column index prefix, as the equality of one column does: two estimates sample once.
#[test]
fn ac_ec3_an_equality_of_columns_uses_its_own_statistics() {
    use crate::table::value::Value;
    for indexed in [false, true] {
        let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
        pair_table(&store, 0..100);
        if indexed {
            let mut write = store.write().unwrap();
            let table = write.open_table("t").unwrap();
            let keys = vec![crate::IndexKey::new("n"), crate::IndexKey::new("id")];
            let ix = crate::IndexDefinition::new("ix_n_id", keys);
            (write.create_index(&table, &ix, crate::IndexMode::CreateNew)).unwrap();
            write.commit().unwrap();
        }
        store.analyze("t", None).unwrap();
        let mut write = store.write().unwrap();
        insert(&mut write, 100..400);
        let table = write.open_table("t").unwrap();
        let pairs = vec![("n", Value::I64(1)), ("id", Value::I64(8))];
        let condition = crate::Condition::EqualColumns(pairs);
        let samples = store.statistics_samples();
        for _ in 0..2 {
            write.estimate(&table, &condition).unwrap();
        }
        assert_eq!(store.statistics_samples(), samples + 1, "indexed {indexed}");
    }
}

/// Codex R1 (EC2): a durable commit that fails while it waits for the disk (T12) shares nothing its write analyzed,
/// also for a read opened before.
#[test]
fn ac_ec8_a_durable_commit_that_fails_shares_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let store = crate::Store::open(tmp.path(), &crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let handle = read.open_table("t").unwrap();
    let origin = || {
        let found = read.column_statistics(&handle, "n").unwrap();
        found.map(|s| s.origin_counter)
    };
    let before = origin();
    assert!(before.is_some());
    let mut write = store.write().unwrap();
    insert(&mut write, 100..200);
    let table = write.open_table("t").unwrap();
    write.analyze(&table, None).unwrap();
    krummi_pager::testing::reset();
    krummi_pager::testing::inject(
        krummi_pager::testing::Op::Write,
        0,
        krummi_pager::testing::Action::Fail(std::io::ErrorKind::Other),
    );
    let committed = write.commit();
    krummi_pager::testing::reset();
    assert_eq!(committed.unwrap_err().kind(), crate::ErrorKind::Io);
    assert_eq!(origin(), before, "a failed commit changes nothing");
    drop(read);
    drop(store.close());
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

/// Codex R1 (EC2): what a durable commit saved, shared once it is durable, brings back nothing that a later commit
/// removed or emptied in between, and does not replace newer statistics a later commit saved.
#[test]
fn a_durable_commit_shares_late_behind_later_commits() {
    use std::sync::Arc;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let read = store.read().unwrap();
    let handle = read.open_table("t").unwrap();
    let built = read.build_statistics(&handle, None).unwrap();
    let (table, (column, stats)) = (built.table, built.columns[0].clone());
    let target = super::Target::Column(column);
    let memory = StatsMemory::default();
    let saved = |counter| {
        let mut stats = (*stats).clone();
        stats.counter = counter;
        Retired {
            saved: vec![(table, target, Arc::new(stats))],
            ..Retired::default()
        }
    };
    let counter = |memory: &StatsMemory| match memory.state().slots.get(&(table, target)) {
        Some(super::Slot::Known { stats, .. }) => stats.as_ref().map(|s| s.counter),
        _ => None,
    };

    let durable = saved(10);
    memory.commit(&durable, 5, false);
    assert_eq!(counter(&memory), None, "nothing before it is durable");
    memory.commit(&saved(20), 6, true);
    memory.share_saved(&durable, 5);
    assert_eq!(counter(&memory), Some(20), "the newer ones stay");

    let durable = saved(30);
    memory.commit(&durable, 7, false);
    let removed = Retired {
        columns: vec![(table, column)],
        ..Retired::default()
    };
    memory.commit(&removed, 8, true);
    memory.share_saved(&durable, 7);
    assert!(
        !memory.state().slots.contains_key(&(table, target)),
        "removed"
    );

    let memory = StatsMemory::default();
    let durable = saved(40);
    memory.commit(&durable, 9, false);
    let emptied = Retired {
        tables: vec![(table, 50)],
        ..Retired::default()
    };
    memory.commit(&emptied, 10, true);
    memory.share_saved(&durable, 9);
    assert!(
        !memory.state().slots.contains_key(&(table, target)),
        "emptied"
    );

    // Codex R4 (EC2): emptying an empty table keeps its counter, so only the order of the commits bars the late share.
    let memory = StatsMemory::default();
    let durable = saved(50);
    memory.commit(&durable, 11, false);
    memory.commit(&emptied, 12, true);
    memory.share_saved(&durable, 11);
    assert!(
        !memory.state().slots.contains_key(&(table, target)),
        "emptied with the same counter"
    );
}

/// Codex R3 (EC6, EC3): when memory runs out while sharing what an estimate sampled, the estimate uses it as its own:
/// nothing is shared nor asked to be saved, and its next estimate does not sample again.
#[test]
fn ac_ec6_a_sample_that_memory_cannot_share_is_its_own() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let condition = crate::Condition::Equal {
        column: "n",
        value: Value::I64(1),
    };
    store.shared().statistics.state().fail_share = true;
    let samples = store.statistics_samples();
    for _ in 0..2 {
        read.estimate(&table, &condition).unwrap();
    }
    assert_eq!(store.statistics_samples(), samples + 1);
    let state = store.shared().statistics.state();
    let shared = |slot: &super::Slot| matches!(slot, super::Slot::Known { stats: Some(_), .. });
    assert!(!state.slots.values().any(shared), "nothing shared");
    drop(state);
    assert_eq!(store.statistics_work(), (false, 0, 0), "nothing to save");
}

/// Codex R3 (EC6, ST3): the room to keep a sample as the transaction's own is memory the sample needs: without it the
/// estimate fails with out of memory before sampling, and the next one, with memory back, samples and keeps it.
#[test]
fn ac_ec6_a_sample_without_room_to_keep_it_runs_out_of_memory() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let condition = crate::Condition::Equal {
        column: "n",
        value: Value::I64(1),
    };
    let samples = store.statistics_samples();
    (store.shared().statistics.fail_keep).store(true, std::sync::atomic::Ordering::Relaxed);
    let failed = read.estimate(&table, &condition).unwrap_err();
    assert_eq!(failed.kind(), crate::ErrorKind::OutOfMemory);
    assert_eq!(store.statistics_samples(), samples, "no sample");
    store.shared().statistics.state().fail_share = true;
    for _ in 0..2 {
        read.estimate(&table, &condition).unwrap();
    }
    assert_eq!(store.statistics_samples(), samples + 1, "kept as its own");
}

/// RDD R3-003 (EC2): a durable commit that empties a table and saves its statistics still shares them once durable:
/// its own emptying does not bar them.
#[test]
fn a_durable_commit_shares_what_it_saved_after_its_own_emptying() {
    use std::sync::Arc;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let read = store.read().unwrap();
    let handle = read.open_table("t").unwrap();
    let built = read.build_statistics(&handle, None).unwrap();
    let (table, (column, stats)) = (built.table, built.columns[0].clone());
    let target = super::Target::Column(column);
    let mut stats = (*stats).clone();
    stats.counter = 50;
    let durable = Retired {
        tables: vec![(table, 50)],
        saved: vec![(table, target, Arc::new(stats))],
        ..Retired::default()
    };
    let memory = StatsMemory::default();
    memory.commit(&durable, 7, false);
    memory.share_saved(&durable, 7);
    let shared = match memory.state().slots.get(&(table, target)) {
        Some(super::Slot::Known { stats, saved }) => stats.as_ref().map(|s| (s.counter, *saved)),
        _ => None,
    };
    assert_eq!(shared, Some((50, true)));
}

/// Codex R3 (EC6, EC3): the room to keep a sample as the transaction's own is reserved before the sample, also for
/// two samples in progress at once, so keeping them after a sharing that runs out of memory allocates nothing.
#[test]
fn ac_ec6_a_sample_keeps_its_room_before_sharing() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let mut own = super::OwnStatistics::default();
    let first = store.shared().reserve_own(&table.schema, &mut own).unwrap();
    let second = store.shared().reserve_own(&table.schema, &mut own).unwrap();
    assert_eq!(first, super::most_statistics(&table.schema));
    assert!(own.map.capacity() >= first + second, "room for both");
    let capacity = own.map.capacity();
    let built = read.build_statistics(&table, None).unwrap();
    crate::Shared::keep_own(&built, &[], 100, first, &mut own);
    assert_eq!(own.map.capacity(), capacity, "no allocation to keep");
    assert_eq!(own.room, second);

    let condition = crate::Condition::Equal {
        column: "n",
        value: Value::I64(1),
    };
    let samples = store.statistics_samples();
    store.shared().statistics.state().fail_share = true;
    read.estimate(&table, &condition).unwrap();
    read.estimate(&table, &condition).unwrap();
    assert_eq!(store.statistics_samples(), samples + 1);
    let kept = read.column_statistics(&table, "n").unwrap();
    assert_eq!(kept.map(|s| s.origin_rows), Some(100), "kept as its own");
}

/// Codex R3, round 4 (EC3): a write whose sample is shared but stays too small for it keeps it as its own, so its next
/// estimate does not sample, whatever memory did before sharing.
#[test]
fn ac_ec3_a_shared_sample_too_small_for_a_write_is_its_own() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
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
    let shared = store.shared().statistics.state().slots.len();
    assert!(shared > 0, "the sample was shared");
}

/// RDD R3-write-reservation-oom-untested (EC6, T11): a write that cannot reserve the room to keep its sample fails its
/// estimate with out of memory before sampling, and that failure is the write's: its commit fails.
#[test]
fn ac_ec6_a_write_without_room_to_keep_a_sample_fails() {
    use crate::table::value::Value;
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    pair_table(&store, 0..100);
    let write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    let condition = crate::Condition::Equal {
        column: "n",
        value: Value::I64(1),
    };
    let samples = store.statistics_samples();
    (store.shared().statistics.fail_keep).store(true, std::sync::atomic::Ordering::Relaxed);
    let failed = write.estimate(&table, &condition).unwrap_err();
    assert_eq!(failed.kind(), crate::ErrorKind::OutOfMemory);
    assert_eq!(store.statistics_samples(), samples, "no sample");
    let committed = write.commit().unwrap_err();
    assert_eq!(committed.kind(), crate::ErrorKind::OutOfMemory);
}

/// RDD T3 R3-average-rows-expect-panic (PE12 of the plans and explain PRD): the average frequency of an equality on a
/// column without statistics, a vector or a JSON column, fails with an invalid schema in a read and in a write,
/// without panicking; on a column with them it is its rows over its distinct values.
#[test]
fn average_rows_of_a_column_without_statistics_fails_without_panicking() {
    use crate::table::value::{ColumnType, Value, VectorElement, VectorType};
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    let vector = ColumnType::Vector(VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    });
    let schema = crate::Schema::new(
        vec![
            crate::Column::new("id", ColumnType::I64).not_null(),
            crate::Column::new("n", ColumnType::I64),
            crate::Column::new("v", vector),
            crate::Column::new("j", ColumnType::Json),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("t", crate::TableMode::OpenOrCreate(&schema))
        .unwrap();
    for id in 0..40 {
        let row = [("id", Value::I64(id)), ("n", Value::I64(id % 4))];
        write.insert_row(&table, &row).unwrap();
    }
    let rule = |error: crate::Error| match error {
        crate::Error::InvalidSchema { rule, .. } => rule,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        rule(write.average_rows(&table, "v").unwrap_err()),
        crate::SchemaRule::VectorColumn
    );
    assert_eq!(
        rule(write.average_rows(&table, "j").unwrap_err()),
        crate::SchemaRule::JsonColumn
    );
    assert_eq!(write.average_rows(&table, "n").unwrap(), 10.0);
    write.commit().unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    assert_eq!(
        rule(read.average_rows(&table, "v").unwrap_err()),
        crate::SchemaRule::VectorColumn
    );
    assert_eq!(
        rule(read.average_rows(&table, "j").unwrap_err()),
        crate::SchemaRule::JsonColumn
    );
    assert_eq!(read.average_rows(&table, "n").unwrap(), 10.0);
}

/// RDD T7 `R4-sample-expect-panic` (TJ23 of the text and JSON conditions PRD): a sample without the statistics of a
/// multi-entry index's prefix, as a cancelled build would give, which no estimate's sample is, estimates the table's
/// rows, as a planning budget spent before any prefix, instead of panicking.
#[test]
fn an_estimate_of_entries_without_the_prefix_in_its_sample_gives_the_tables_rows() {
    use crate::table::json::{JsonRead, JsonStep};
    use crate::table::value::{ColumnType, Value};
    let store = crate::Store::open_temporary(&crate::StoreOptions::default()).unwrap();
    let schema = crate::Schema::new(
        vec![
            crate::Column::new("id", ColumnType::I64).not_null(),
            crate::Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("t", crate::TableMode::CreateNew(&schema))
        .unwrap();
    let index =
        crate::IndexDefinition::new("by_p", Vec::new()).with_elements(crate::IndexElements::new(
            "doc",
            vec![JsonStep::Name("lines".to_owned())],
            vec![crate::ElementKey::new(
                vec![JsonStep::Name("p".to_owned())],
                JsonRead::I64,
            )],
        ));
    write
        .create_index(&table, &index, crate::IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let source = super::Source {
        lookup: &|_| Ok((None, false)),
        sample: &|| {
            Ok(crate::table::statistics::Built {
                table: table.id,
                name: "t".to_owned(),
                columns: Vec::new(),
                prefixes: Vec::new(),
                epoch: 0,
                pages: 0,
                columns_read: Vec::new(),
            })
        },
    };
    let value = [Value::I64(1)];
    for condition in [
        super::EntryCondition::All,
        super::EntryCondition::Average(1),
        super::EntryCondition::Values {
            prefix: &value,
            lower: std::ops::Bound::Unbounded,
            upper: std::ops::Bound::Unbounded,
            start: None,
        },
    ] {
        let estimate =
            super::estimate_entries(&table.schema, "by_p", 40, table.stats, &condition, &source)
                .unwrap();
        assert_eq!(estimate.rows, 40.0);
        assert!(!estimate.stale);
    }
}
