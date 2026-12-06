//! AC-PE14 and the counters of AC-PE19 (PE18, PE19, PE21 and PE23 of the plans and explain PRD): the usage counters of
//! the tables, what counts in them and when, through the tables' interface and through queries, and the identity of a
//! transaction.

mod support;

use std::path::Path;

use krummi::query::QueryTx;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, Condition, IndexDefinition, IndexKey, IndexMode, RowUsage, Schema, Store, StoreOptions,
    TableMode, TableUsage, TreeUsage,
};
use krummi_query::ExecuteOptions;
use support::documents::plan_doc;
use support::{rows, s};

/// The row `id` of the table `c`: `k` is `id % 3`, `s` is `s0` or `s1` by `id % 2`.
fn row(id: i64) -> [(&'static str, Value<'static>); 3] {
    [
        ("id", Value::I64(id)),
        ("k", Value::I32((id % 3) as i32)),
        ("s", s(&format!("s{}", id % 2))),
    ]
}

/// The store in `folder` (temporary without one) with the table `c (id i64 key, k i32, s string)`, its index `ix_k (k)`
/// and the rows 0 to 9, written after the index.
fn store(folder: Option<&Path>) -> Store {
    let store = match folder {
        Some(folder) => Store::open(folder, &StoreOptions::default()).unwrap(),
        None => Store::open_temporary(&StoreOptions::default()).unwrap(),
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("k", ColumnType::I32),
            Column::new("s", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new("ix_k", vec![IndexKey::new("k")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    for id in 0..10 {
        write.insert_row(&table, &row(id)).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The counters of the table `c`.
fn usage(store: &Store) -> TableUsage {
    store.usage().unwrap().table("c").unwrap().clone()
}

fn tree(seeks: u64, scans: u64, entries_read: u64, entries_written: u64) -> TreeUsage {
    TreeUsage {
        seeks,
        scans,
        entries_read,
        entries_written,
    }
}

/// `after - before`, counter by counter.
fn delta(before: &TreeUsage, after: &TreeUsage) -> TreeUsage {
    tree(
        after.seeks - before.seeks,
        after.scans - before.scans,
        after.entries_read - before.entries_read,
        after.entries_written - before.entries_written,
    )
}

fn rows_delta(before: &RowUsage, after: &RowUsage) -> RowUsage {
    RowUsage {
        inserted: after.inserted - before.inserted,
        updated: after.updated - before.updated,
        deleted: after.deleted - before.deleted,
        bulk_loaded: after.bulk_loaded - before.bulk_loaded,
    }
}

/// Runs the query or plan `doc` in `tx` with the values `args` and reads every row.
fn run(tx: &dyn QueryTx, doc: &str, args: &[Value<'static>]) -> usize {
    let statement = krummi_query::prepare(tx, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut values = statement.args();
    for (i, v) in args.iter().enumerate() {
        values.set(i, v.clone()).unwrap();
    }
    let mut cursor = statement
        .execute(tx, &values, &ExecuteOptions::default())
        .unwrap();
    rows(&mut cursor).len()
}

const BY_ID: &str = r#"{"krummi":"query/1","table":"c","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#;
const BY_S: &str = r#"{"krummi":"query/1","table":"c","params":[{"type":"string"}],"root":{"op":"filter","predicate":{"op":"eq","col":"s","value":{"param":0}},"input":{"op":"scan"}}}"#;
const COUNT: &str = r#"{"krummi":"query/1","table":"c","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}"#;

/// The plan of a `key_lookup` of the rows whose `k` is `$0`, through `ix_k`.
fn by_k(store: &Store) -> String {
    plan_doc(
        store,
        &["id", "k", "s"],
        &["ix_k"],
        r#"[{"type":"i32"}]"#,
        r#"{"op":"key_lookup","table":"c","cols":["id","s"],"input":{"op":"index_scan","index":"ix_k","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id"]}}"#,
    )
}

/// AC-PE14 (PE18): reads of keys, bounded intervals and scans from an end, by the primary key and by an index, through
/// the tables' interface and through queries, count their seeks, scans and decoded entries when they are made, in a
/// read and in a write that aborts; they write nothing.
#[test]
fn ac_pe14_reads_count_their_seeks_scans_and_entries() {
    let store = store(None);
    let before = usage(&store);
    let read = store.read().unwrap();
    let table = read.open_table("c").unwrap();
    // Keys: three found and one missing, which decodes nothing.
    for id in [0, 4, 9, 42] {
        read.get_row(&table, &[Value::I64(id)]).unwrap();
    }
    // A forward interval with a lower bound (5 rows), a backward one with an upper bound (3 rows), the whole key
    // forward (10 rows) and one row from its end.
    assert_eq!(
        read.range_rows(&table, &[], Value::I64(5)..)
            .unwrap()
            .count(),
        5
    );
    assert_eq!(
        (read.range_rows(&table, &[], ..Value::I64(3)).unwrap())
            .rev()
            .count(),
        3
    );
    assert_eq!(read.range_rows(&table, &[], ..).unwrap().count(), 10);
    assert!(
        read.range_rows(&table, &[], ..)
            .unwrap()
            .next_back()
            .is_some()
    );
    let primary = delta(&before.primary_key, &usage(&store).primary_key);
    assert_eq!(primary, tree(4 + 2, 2, 3 + 5 + 3 + 10 + 1, 0));
    // An index: the entries of an equality (k = 1: 3 entries), and its rows from its start, each read with a seek of
    // the primary key.
    let middle = usage(&store);
    let entries = read
        .index_entries(&table, "ix_k", &[Value::I32(1)], ..)
        .unwrap();
    assert_eq!(entries.count(), 3);
    assert_eq!(
        read.index_rows(&table, "ix_k", &[], ..).unwrap().count(),
        10
    );
    let after = usage(&store);
    assert_eq!(
        delta(middle.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(1, 1, 3 + 10, 0)
    );
    assert_eq!(
        delta(&middle.primary_key, &after.primary_key),
        tree(10, 0, 10, 0)
    );

    // Queries: a lookup by the primary key, a filter over the whole table, and a key_lookup through the index of the
    // rows of k = 2 (3 rows, each a seek and an entry of the primary key).
    let middle = usage(&store);
    assert_eq!(run(&read, BY_ID, &[Value::I64(7)]), 1);
    assert_eq!(run(&read, BY_S, &[s("s1")]), 5);
    assert_eq!(run(&read, &by_k(&store), &[Value::I32(2)]), 3);
    let after = usage(&store);
    assert_eq!(
        delta(&middle.primary_key, &after.primary_key),
        tree(1 + 3, 1, 1 + 10 + 3, 0)
    );
    assert_eq!(
        delta(middle.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(1, 0, 3, 0)
    );
    // An open cursor's reads count as they are made.
    let middle = usage(&store);
    let mut open = read.range_rows(&table, &[], ..).unwrap();
    open.next().unwrap().unwrap();
    open.next().unwrap().unwrap();
    assert_eq!(
        delta(&middle.primary_key, &usage(&store).primary_key),
        tree(0, 1, 2, 0)
    );
    drop(open);
    drop(read);

    // A write's reads count, also when it aborts.
    let middle = usage(&store);
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    write.get_row(&table, &[Value::I64(1)]).unwrap();
    assert_eq!(run(&write, BY_ID, &[Value::I64(2)]), 1);
    write.insert_row(&table, &row(50)).unwrap();
    write.abort();
    let after = usage(&store);
    assert_eq!(
        delta(&middle.primary_key, &after.primary_key),
        tree(2, 0, 2, 0)
    );
    assert_eq!(rows_delta(&middle.rows, &after.rows), RowUsage::default());
    assert_eq!(after.rows, before.rows);
}

/// AC-PE14 and the written entries of AC-PE19 (PE18): inserts, updates, deletes and bulk-loaded rows count when their
/// transaction commits, with the entries they write in the primary key and the index (two for an entry whose key
/// changes, none for an identical update); those of a write that aborts do not; and reads from several threads at
/// once all count.
#[test]
fn ac_pe14_writes_count_when_they_commit() {
    let store = store(None);
    let before = usage(&store);
    assert_eq!(
        before.rows,
        RowUsage {
            inserted: 10,
            ..RowUsage::default()
        }
    );
    assert_eq!(before.primary_key, tree(0, 0, 0, 10));
    assert_eq!(before.index("ix_k"), Some(&tree(0, 0, 0, 10)));

    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    for id in [10, 11] {
        write.insert_row(&table, &row(id)).unwrap();
    }
    // Row 0's k changes (its entry moves: two written), row 1's s (its entry stays), row 2 is left as it is.
    assert!(
        write
            .update_row(&table, &[("id", Value::I64(0)), ("k", Value::I32(5))])
            .unwrap()
    );
    assert!(
        write
            .update_row(&table, &[("id", Value::I64(1)), ("s", s("other"))])
            .unwrap()
    );
    assert!(write.update_row(&table, &row(2)).unwrap());
    assert_eq!(
        write.upsert_row(&table, &row(12)).unwrap(),
        krummi::Upserted::Inserted
    );
    assert!(write.delete_row(&table, &[Value::I64(3)]).unwrap());
    assert!(!write.delete_row(&table, &[Value::I64(99)]).unwrap());
    assert_eq!(
        write
            .delete_range(&table, &[], Value::I64(6)..=Value::I64(7))
            .unwrap(),
        2
    );
    // Not counted until it commits.
    assert_eq!(usage(&store), before);
    write.commit().unwrap();
    let after = usage(&store);
    assert_eq!(
        rows_delta(&before.rows, &after.rows),
        RowUsage {
            inserted: 3,
            updated: 3,
            deleted: 3,
            bulk_loaded: 0
        }
    );
    // Written in the primary key: 3 inserted, 2 updated that changed, 3 deleted.
    assert_eq!(
        delta(&before.primary_key, &after.primary_key),
        tree(0, 0, 0, 3 + 2 + 3)
    );
    // In the index: 3 inserted, the one that moved twice, 3 deleted.
    assert_eq!(
        delta(before.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(0, 0, 0, 3 + 2 + 3)
    );

    // A write that aborts counts no write.
    let middle = usage(&store);
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    write.insert_row(&table, &row(60)).unwrap();
    write.delete_row(&table, &[Value::I64(4)]).unwrap();
    drop(write);
    assert_eq!(usage(&store), middle);

    // A bulk load: its rows are loaded in bulk, not inserted.
    let loaded = store
        .bulk_load::<_, ()>("c", (20..23).map(|id| Ok(row(id))))
        .unwrap();
    assert_eq!(loaded, 3);
    let after = usage(&store);
    assert_eq!(
        rows_delta(&middle.rows, &after.rows),
        RowUsage {
            bulk_loaded: 3,
            ..RowUsage::default()
        }
    );
    assert_eq!(
        delta(&middle.primary_key, &after.primary_key),
        tree(0, 0, 0, 3)
    );
    // R3-bulk-load-index-entries-unasserted of T4's review: each loaded row writes its entry in the index too.
    assert_eq!(
        delta(middle.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(0, 0, 0, 3)
    );

    // Four threads read 25 keys each, at once.
    let middle = usage(&store);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let read = store.read().unwrap();
                let table = read.open_table("c").unwrap();
                for id in 0..25 {
                    read.get_row(&table, &[Value::I64(20 + id % 3)]).unwrap();
                }
            });
        }
    });
    assert_eq!(
        delta(&middle.primary_key, &usage(&store).primary_key),
        tree(100, 0, 100, 0)
    );
}

/// AC-PE14 (PE18, PE19): Krummi's own reads (sampling for statistics, estimating, creating an index, the count(*)
/// without a filter) change no counter; a new index starts at zero; a deleted index is gone from the reading, and
/// the tables and indexes come in the order of the bytes of their names.
#[test]
fn ac_pe14_krummis_own_reads_do_not_count_and_a_deleted_index_is_gone() {
    let store = store(None);
    let before = usage(&store);
    store.analyze("c", None).unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("c").unwrap();
    let condition = Condition::Equal {
        column: "s",
        value: s("s0"),
    };
    read.estimate(&table, &condition).unwrap();
    assert_eq!(run(&read, COUNT, &[]), 1);
    drop(read);
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    let ix = IndexDefinition::new("a_s", vec![IndexKey::new("s")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let after = usage(&store);
    assert_eq!(after.rows, before.rows);
    assert_eq!(after.primary_key, before.primary_key);
    let names: Vec<&str> = after.indexes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["a_s", "ix_k"]);
    assert_eq!(after.index("a_s"), Some(&TreeUsage::default()));
    assert_eq!(after.index("ix_k"), before.index("ix_k"));
    // Another table comes before `c` by its name's bytes; deleting an index removes it from the reading.
    let mut write = store.write().unwrap();
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    write
        .open_table_with("B", TableMode::CreateNew(&schema))
        .unwrap();
    let table = write.open_table("c").unwrap();
    write.drop_index(&table, "ix_k").unwrap();
    write.commit().unwrap();
    let all = store.usage().unwrap();
    let tables: Vec<&str> = all.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tables, ["B", "c"]);
    let c = all.table("c").unwrap();
    assert_eq!(c.indexes.len(), 1);
    assert!(c.index("ix_k").is_none());
    // A table renamed keeps its counters; one deleted is gone.
    let mut write = store.write().unwrap();
    write.rename_table("c", "renamed", false).unwrap();
    write.delete_table("B").unwrap();
    write.commit().unwrap();
    let all = store.usage().unwrap();
    assert_eq!(all.tables.len(), 1);
    let renamed = all.table("renamed").unwrap();
    assert_eq!((renamed.id, renamed.rows), (c.id, c.rows));
    assert_eq!(renamed.primary_key, c.primary_key);
}

/// AC-PE14 (PE19, PE23): counters the test hook sets at or one below `u64::MAX` stay at `u64::MAX` after more reads and
/// writes; reopening a store on disk starts every counter at zero.
#[test]
fn ac_pe14_a_counter_saturates_and_reopening_starts_at_zero() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(Some(folder.path()));
    store.set_usage_counter("c", None, "seeks", u64::MAX - 1);
    store.set_usage_counter("c", Some("ix_k"), "entries_written", u64::MAX);
    store.set_usage_counter("c", None, "deleted", u64::MAX - 1);
    let read = store.read().unwrap();
    let table = read.open_table("c").unwrap();
    for id in 0..3 {
        read.get_row(&table, &[Value::I64(id)]).unwrap();
    }
    drop(read);
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    for id in 0..3 {
        write.delete_row(&table, &[Value::I64(id)]).unwrap();
    }
    write.commit().unwrap();
    let after = usage(&store);
    assert_eq!(after.primary_key.seeks, u64::MAX);
    assert_eq!(after.index("ix_k").unwrap().entries_written, u64::MAX);
    assert_eq!(after.rows.deleted, u64::MAX);
    // Absolute, not a difference: the store's earlier operations were all writes, which read nothing that counts, and
    // the deletes' reads of their rows to remove their index entries are Krummi's own; only the three keys count.
    assert_eq!(after.primary_key.entries_read, 3);
    drop(store);
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    let zero = usage(&store);
    assert_eq!(zero.rows, RowUsage::default());
    assert_eq!(zero.primary_key, TreeUsage::default());
    assert_eq!(zero.index("ix_k"), Some(&TreeUsage::default()));
}

/// AC-PE19 (PE18): emptying a table counts its rows as deleted, and their entries in the primary key and in each index
/// as written, once it commits.
#[test]
fn ac_pe19_emptying_a_table_counts_its_rows_and_entries() {
    let store = store(None);
    let before = usage(&store);
    let mut write = store.write().unwrap();
    write.open_table_with("c", TableMode::Empty).unwrap();
    write.commit().unwrap();
    let after = usage(&store);
    assert_eq!(
        rows_delta(&before.rows, &after.rows),
        RowUsage {
            deleted: 10,
            ..RowUsage::default()
        }
    );
    assert_eq!(
        delta(&before.primary_key, &after.primary_key),
        tree(0, 0, 0, 10)
    );
    assert_eq!(
        delta(before.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(0, 0, 0, 10)
    );
}

/// PE21: each transaction, read or write, has an identity of its own among those of the store's opening, which a
/// query's transaction gives as well.
#[test]
fn pe21_each_transaction_has_an_identity_of_its_own() {
    let store = store(None);
    let (a, b) = (store.read().unwrap(), store.read().unwrap());
    assert_ne!(a.id(), b.id());
    assert_eq!(a.id(), a.id());
    assert_eq!(QueryTx::transaction_id(&a), a.id());
    let write = store.write().unwrap();
    assert!(![a.id(), b.id()].contains(&write.id()));
    assert_eq!(QueryTx::transaction_id(&write), write.id());
    // R3-sequential-identity-unasserted of T4's review: transactions one after another, none open at once, have
    // identities of their own too.
    let mut ids = vec![a.id(), b.id(), write.id()];
    drop((a, b, write));
    for _ in 0..3 {
        ids.push(store.read().unwrap().id());
        ids.push(store.write().unwrap().id());
    }
    let distinct: std::collections::BTreeSet<u64> = ids.iter().copied().collect();
    assert_eq!(distinct.len(), ids.len(), "{ids:?}");
}

/// R3-upsert-update-path-untested of T4's review (PE18): an insert or update that finds its row counts it as updated,
/// with the entries it changes, once it commits; one that leaves the row as it was writes no entry.
#[test]
fn ac_pe14_an_upsert_that_finds_its_row_counts_an_update() {
    let store = store(None);
    let before = usage(&store);
    let mut write = store.write().unwrap();
    let table = write.open_table("c").unwrap();
    // Row 4's k changes from 1 to 2: its row changes and its index entry moves.
    let changed = [("id", Value::I64(4)), ("k", Value::I32(2)), ("s", s("s0"))];
    assert_eq!(
        write.upsert_row(&table, &changed).unwrap(),
        krummi::Upserted::Updated
    );
    assert_eq!(
        write.upsert_row(&table, &row(5)).unwrap(),
        krummi::Upserted::Updated
    );
    write.commit().unwrap();
    let after = usage(&store);
    assert_eq!(
        rows_delta(&before.rows, &after.rows),
        RowUsage {
            updated: 2,
            ..RowUsage::default()
        }
    );
    assert_eq!(
        delta(&before.primary_key, &after.primary_key),
        tree(0, 0, 0, 1)
    );
    assert_eq!(
        delta(before.index("ix_k").unwrap(), after.index("ix_k").unwrap()),
        tree(0, 0, 0, 2)
    );
}

/// R3-doc-claims-unpinned of T4's review (PE18): a vector index has no counters, and a search of the nearest
/// neighbours, through the index or exact, counts nothing.
#[test]
fn ac_pe14_vector_indexes_and_their_searches_count_nothing() {
    use krummi::table::value::{VectorElement, VectorType};
    use krummi::{Nearest, VectorIndexDefinition, VectorMetric};
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let ty = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let vector = |x: f32| {
        Value::Vector(
            [x, 0.0]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>()
                .into(),
        )
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(ty)),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("v", TableMode::CreateNew(&schema))
        .unwrap();
    let definition = VectorIndexDefinition::new("near", "v", VectorMetric::L2);
    write
        .create_vector_index(&table, &definition, IndexMode::CreateNew)
        .unwrap();
    for id in 0..20 {
        let row = [("id", Value::I64(id)), ("v", vector(id as f32))];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    let before = store.usage().unwrap().table("v").unwrap().clone();
    assert!(before.indexes.is_empty(), "{before:?}");
    let read = store.read().unwrap();
    let table = read.open_table("v").unwrap();
    let query = Nearest::new(vector(3.2), 3);
    assert_eq!(read.nearest(&table, "near", &query).unwrap().rows.len(), 3);
    assert_eq!(
        read.nearest_exact(&table, "v", VectorMetric::L2, &query)
            .unwrap()
            .rows
            .len(),
        3
    );
    assert_eq!(store.usage().unwrap().table("v").unwrap(), &before);
}
