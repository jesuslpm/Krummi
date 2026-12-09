//! Multi-entry indexes through the public API (TJ16 and the format and `store/1.1` parts of TJ19 of the text and JSON
//! conditions PRD, T2 of its execution): their definitions and the rules they break, the catalog after reopening, the
//! entries of each row (one per distinct combination, with the null rules), the size of an entry, the maintenance in
//! every row write with its usage counters, IX2, IX3, IX5, IX6 and IX8, and the format (the table parts of AC-TJ9, and
//! AC-TJ14's format). The entries are read through the test hook that gives an index's stored entries.

mod support;

use std::convert::Infallible;

use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::testing::StoredIndexEntry;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    BulkLoadError, Collation, Column, Direction, ElementKey, Error, ErrorKind, IndexDefinition,
    IndexElements, IndexKey, IndexMode, Nulls, Schema, SchemaDifference, SchemaRule, SizeSubject,
    Store, StoreOptions, TableMode, WriteTable, WriteTransaction,
};
use krummi_pager::format::{Header, PAGE_SIZE, header_copies, write_header_pages};
use support::{damage, folder_of, open, stores, value_run};

// ---------------------------------------------------------------------------------------------------------------
// Helpers

fn name(step: &str) -> JsonStep {
    JsonStep::Name(step.to_owned())
}

/// `id i64 not null, doc json, tag string, n i64`, primary key `id`.
fn orders() -> Schema {
    Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("tag", ColumnType::String),
            Column::new("n", ColumnType::I64),
        ],
        &["id"],
    )
}

/// The elements of `doc` at `lineas`, keyed by `producto` read as a `ci` string, then `cantidad` read as an `i64`.
fn lines() -> IndexElements {
    IndexElements::new(
        "doc",
        vec![name("lineas")],
        vec![
            ElementKey::new(vec![name("producto")], JsonRead::String(Collation::Ci)),
            ElementKey::new(vec![name("cantidad")], JsonRead::I64),
        ],
    )
}

/// The multi-entry index `by_line` of [`lines`], with no ordinary columns.
fn by_line() -> IndexDefinition {
    IndexDefinition::new("by_line", Vec::new()).with_elements(lines())
}

fn create_table<'s>(write: &mut WriteTransaction<'s>) -> WriteTable<'s> {
    write
        .open_table_with("t", TableMode::CreateNew(&orders()))
        .unwrap()
}

fn insert(write: &mut WriteTransaction<'_>, table: &WriteTable<'_>, id: i64, doc: Option<&str>) {
    let doc = doc.map_or(Value::Null, |text| Value::Json(Json::new(text)));
    write
        .insert_row(table, &[("id", Value::I64(id)), ("doc", doc)])
        .unwrap();
}

/// The key values and primary key of each entry of `index`, in the index's order.
fn entries(
    write: &WriteTransaction<'_>,
    table: &WriteTable<'_>,
    index: &str,
) -> Vec<(Vec<Value<'static>>, Vec<Value<'static>>)> {
    let found: Vec<StoredIndexEntry> = write.stored_index_entries(table, index).unwrap().unwrap();
    found.into_iter().map(|e| (e.key, e.primary_key)).collect()
}

fn s(text: &str) -> Value<'static> {
    Value::String(text.to_owned().into())
}

fn json(text: &str) -> Value<'static> {
    Value::Json(Json::new(text.to_owned()))
}

/// The size and the position of the element of an entry of `by_line` in `t` too large (IX10, TJ16).
fn entry_too_large(error: Error) -> (u64, Option<u32>) {
    match error {
        Error::InvalidSize {
            what: SizeSubject::IndexEntry,
            received,
            min: 1,
            max: 2048,
            table: Some(table),
            index: Some(index),
            element,
            ..
        } if (&*table, &*index) == ("t", "by_line") => (received, element),
        other => panic!("expected an entry of by_line too large, got {other:?}"),
    }
}

fn entries_written(store: &Store, index: &str) -> u64 {
    let usage = store.usage().unwrap();
    usage
        .table("t")
        .unwrap()
        .index(index)
        .unwrap()
        .entries_written
}

fn invalid_schema(error: Error) -> (SchemaRule, Option<String>, Option<String>) {
    match error {
        Error::InvalidSchema {
            rule,
            column,
            index,
            ..
        } => (rule, column, index.map(Into::into)),
        other => panic!("expected an invalid schema, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Format (AC-TJ14)

/// AC-TJ14 (TJ19): a new store has the format version 17, and one of format 16, written before the multi-entry
/// indexes, is of a previous format and is left as it was.
#[test]
fn ac_tj14_a_store_of_format_16_is_of_a_previous_format() {
    let tmp = tempfile::tempdir().unwrap();
    let store = open(tmp.path());
    assert_eq!(store.info().format_version, 17);
    let mut write = store.write().unwrap();
    create_table(&mut write);
    write.commit().unwrap();
    store.close().unwrap();
    let data = tmp.path().join(krummi_pager::DATA_FILE);
    let mut bytes = std::fs::read(&data).unwrap();
    let [Some(a), Some(b)] = header_copies(&bytes[..2 * PAGE_SIZE]) else {
        panic!("both header copies")
    };
    assert_eq!((a.format_version, b.format_version), (17, 17));
    let current = if a.revision >= b.revision { a } else { b };
    write_header_pages(
        &mut bytes[..2 * PAGE_SIZE],
        &Header {
            format_version: 16,
            ..current
        },
    );
    std::fs::write(&data, &bytes).unwrap();
    match Store::open(tmp.path(), &StoreOptions::default()).err() {
        Some(Error::DifferentFormat {
            found, expected, ..
        }) => assert_eq!((found, expected), (16, 17)),
        other => panic!("expected a different format, got {other:?}"),
    }
    assert_eq!(std::fs::read(&data).unwrap(), bytes, "left as it was");
}

// ---------------------------------------------------------------------------------------------------------------
// Entries (AC-TJ9)

/// The documents of [`ac_tj9_one_entry_per_distinct_combination`], by primary key.
fn distinct_docs() -> [(i64, Option<&'static str>); 9] {
    [
        (
            1,
            Some(
                r#"{"lineas":[{"producto":"Ana","cantidad":2},{"producto":"ANA","cantidad":2.0},
                {"producto":"Bea","cantidad":1}]}"#,
            ),
        ),
        (
            2,
            Some(
                r#"{"lineas":[{"cantidad":3},{"producto":7,"cantidad":"x"},{"producto":null,"cantidad":3e0}]}"#,
            ),
        ),
        (3, Some(r#"{"lineas":[1,"a",[2],null]}"#)),
        (4, Some(r#"{"lineas":[]}"#)),
        (5, Some(r#"{"otro":[{"producto":"x"}]}"#)),
        (6, None),
        (7, Some(r#"{"lineas":{"producto":"x"}}"#)),
        (8, Some(r#"[{"producto":"x"}]"#)),
        (
            9,
            Some(r#"{"lineas":[{"producto":"bea","cantidad":1,"otra":true}]}"#),
        ),
    ]
}

/// The entries of [`distinct_docs`] in [`by_line`], in the index's order.
fn distinct_entries() -> Vec<(Vec<Value<'static>>, Vec<Value<'static>>)> {
    vec![
        (vec![Value::Null, Value::Null], vec![Value::I64(2)]),
        (vec![Value::Null, Value::Null], vec![Value::I64(3)]),
        (vec![Value::Null, Value::I64(3)], vec![Value::I64(2)]),
        (vec![s("ana"), Value::I64(2)], vec![Value::I64(1)]),
        (vec![s("bea"), Value::I64(1)], vec![Value::I64(1)]),
        (vec![s("bea"), Value::I64(1)], vec![Value::I64(9)]),
    ]
}

/// AC-TJ9 (TJ16): each row has one entry per distinct combination of the properties of its elements, equal as keys
/// (`Ana` and `ANA` in a `ci` property are one); a property that is absent, JSON's `null` or of another class is null,
/// and so are the properties of an element that is not an object; a row whose array is empty, absent, not an array or
/// whose column is null has none. Creating the index over the rows gives the entries that writing them gives.
#[test]
fn ac_tj9_one_entry_per_distinct_combination() {
    let (docs, expected) = (distinct_docs(), distinct_entries());
    stores(|store, _| {
        // Written row by row.
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        for (id, doc) in docs {
            insert(&mut write, &table, id, doc);
        }
        assert_eq!(entries(&write, &table, "by_line"), expected);
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 6);
        // Created over the rows.
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write.drop_index(&table, "by_line").unwrap();
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        assert_eq!(entries(&write, &table, "by_line"), expected);
        write.commit().unwrap();
    });
}

/// AC-TJ9 (TJ16): the ordinary columns of a multi-entry index come before the properties in its key, with their
/// direction and nulls (first, also descending); a property with no steps is the element itself; and the included
/// columns, the JSON column among them, go in every entry.
#[test]
fn ac_tj9_ordinary_columns_and_the_element_itself() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let tags = IndexElements::new(
            "doc",
            vec![name("tags")],
            vec![ElementKey::new(Vec::new(), JsonRead::String(Collation::Binary)).descending()],
        );
        let definition = IndexDefinition::new("by_tag", vec![IndexKey::new("n").nulls_last()])
            .with_elements(tags)
            .with_included(&["doc"]);
        write
            .create_index(&table, &definition, IndexMode::CreateNew)
            .unwrap();
        for (id, n, doc) in [
            (1, Some(5), r#"{"tags":["x","X","y","x"]}"#),
            (2, None, r#"{"tags":["x"]}"#),
            (3, Some(5), r#"{"tags":[{"a":1}]}"#),
        ] {
            let n = n.map_or(Value::Null, Value::I64);
            write
                .insert_row(
                    &table,
                    &[
                        ("id", Value::I64(id)),
                        ("n", n),
                        ("doc", Value::Json(Json::new(doc))),
                    ],
                )
                .unwrap();
        }
        let found = write
            .stored_index_entries(&table, "by_tag")
            .unwrap()
            .unwrap();
        let keys: Vec<_> = (found.iter())
            .map(|e| (e.key.clone(), e.primary_key.clone()))
            .collect();
        assert_eq!(
            keys,
            vec![
                (vec![Value::I64(5), Value::Null], vec![Value::I64(3)]),
                (vec![Value::I64(5), s("y")], vec![Value::I64(1)]),
                (vec![Value::I64(5), s("x")], vec![Value::I64(1)]),
                (vec![Value::I64(5), s("X")], vec![Value::I64(1)]),
                (vec![Value::Null, s("x")], vec![Value::I64(2)]),
            ]
        );
        let included: Vec<String> = (found.iter())
            .map(|e| match &e.included[..] {
                [Value::Json(json)] => json.text().unwrap().to_owned(),
                other => panic!("the JSON column, got {other:?}"),
            })
            .collect();
        assert_eq!(included[0], r#"{"tags":[{"a":1}]}"#);
        assert_eq!(included[1], r#"{"tags":["x","X","y","x"]}"#);
        write.commit().unwrap();
    });
}

/// AC-TJ9 (TJ16, IX7): every row write keeps the index in the same transaction, which sees the entries of the latest
/// version of each row, by the difference between the row's old and new entries: the usage counters count as written
/// only the entries that change (PE18), a value rewritten when an included column changes.
#[test]
fn ac_tj9_writes_apply_the_difference_and_count_only_changed_entries() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let definition = by_line().with_included(&["n"]);
        write
            .create_index(&table, &definition, IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
        let line = |p: &str, c: i64| (vec![s(p), Value::I64(c)], vec![Value::I64(1)]);
        let row = |doc: &str, n: i64| {
            [
                ("id", Value::I64(1)),
                ("doc", Value::Json(Json::new(doc.to_owned()))),
                ("n", Value::I64(n)),
            ]
        };
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        let first = r#"{"lineas":[{"producto":"Ana","cantidad":2},{"producto":"ANA","cantidad":2},{"producto":"Bea","cantidad":1}]}"#;
        write.insert_row(&table, &row(first, 1)).unwrap();
        assert_eq!(
            entries(&write, &table, "by_line"),
            [line("ana", 2), line("bea", 1)]
        );
        // One element changes: one entry goes, one comes.
        let second =
            r#"{"lineas":[{"producto":"Ana","cantidad":2},{"producto":"Bea","cantidad":5}]}"#;
        assert!(write.update_row(&table, &row(second, 1)).unwrap());
        assert_eq!(
            entries(&write, &table, "by_line"),
            [line("ana", 2), line("bea", 5)]
        );
        // The same entries in another order of the elements, an identical update: nothing changes.
        let reordered =
            r#"{"lineas":[{"producto":"Bea","cantidad":5},{"producto":"ana","cantidad":2}]}"#;
        assert!(write.update_row(&table, &row(reordered, 1)).unwrap());
        assert!(write.update_row(&table, &row(reordered, 1)).unwrap());
        // The included column changes: both values are rewritten.
        assert!(write.update_row(&table, &row(reordered, 2)).unwrap());
        let found = write
            .stored_index_entries(&table, "by_line")
            .unwrap()
            .unwrap();
        assert!(found.iter().all(|e| e.included == [Value::I64(2)]));
        assert!(write.delete_row(&table, &[Value::I64(1)]).unwrap());
        assert!(entries(&write, &table, "by_line").is_empty());
        write.commit().unwrap();
        // 2 inserted, 2 for the changed element, 0 for the same entries, 2 rewritten, 2 deleted.
        assert_eq!(entries_written(store, "by_line"), 8);
    });
}

/// AC-TJ9 (TJ16, E12, E3): a range delete removes the entries of its rows, and emptying the table counts its entries,
/// not its rows, as written.
#[test]
fn ac_tj9_range_deletes_and_emptying_remove_every_entry() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        let three = r#"{"lineas":[{"producto":"a"},{"producto":"b"},{"producto":"c"}]}"#;
        for id in 1..=10 {
            insert(&mut write, &table, id, Some(three));
        }
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 30);
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        assert_eq!(write.delete_range(&table, &[], ..Value::I64(6)).unwrap(), 5);
        assert_eq!(entries(&write, &table, "by_line").len(), 15);
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 45);
        let mut write = store.write().unwrap();
        let table = write.open_table_with("t", TableMode::Empty).unwrap();
        assert!(entries(&write, &table, "by_line").is_empty());
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 60);
    });
}

/// AC-TJ9 (TJ16, N7, IX10, IX11): a write that would leave an entry of more than 2,048 bytes fails without effect, with
/// invalid size, the index and the position in the array of the first element whose entry is too large, and the
/// transaction commits its other changes; creating the index over such a row fails the same way.
#[test]
fn ac_tj9_an_entry_too_large_fails_without_effect() {
    stores(|store, folder| {
        let long = "x".repeat(2100);
        let doc = format!(
            r#"{{"lineas":[{{"producto":"a"}},{{"producto":"{long}"}},{{"producto":"{long}y"}}]}}"#
        );
        let check = |error: Error, received: u64| match error {
            Error::InvalidSize {
                folder: f,
                what: SizeSubject::IndexEntry,
                received: r,
                min: 1,
                max: 2048,
                table: Some(table),
                index: Some(index),
                element: Some(1),
            } => {
                assert_eq!(f, folder_of(folder));
                assert_eq!((&*table, &*index, r), ("t", "by_line", received));
            }
            other => panic!("expected an entry too large, got {other:?}"),
        };
        // The key: a text of 2,100 bytes with its type code and terminator, a null `cantidad`, and the primary key of
        // one byte of magnitude.
        let received = (1 + 2100 + 1) + 1 + 2;
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        insert(
            &mut write,
            &table,
            1,
            Some(r#"{"lineas":[{"producto":"b"}]}"#),
        );
        let error = write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(2)),
                    ("doc", Value::Json(Json::new(doc.clone()))),
                ],
            )
            .unwrap_err();
        check(error, received);
        let error = write
            .update_row(
                &table,
                &[
                    ("id", Value::I64(1)),
                    ("doc", Value::Json(Json::new(doc.clone()))),
                ],
            )
            .unwrap_err();
        check(error, received);
        assert!(write.get_row(&table, &[Value::I64(2)]).unwrap().is_none());
        assert_eq!(
            entries(&write, &table, "by_line"),
            [(vec![s("b"), Value::Null], vec![Value::I64(1)])]
        );
        write.commit().unwrap();
        // Over a row the table has.
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write.drop_index(&table, "by_line").unwrap();
        insert(&mut write, &table, 2, Some(&doc));
        let error = write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap_err();
        check(error, received);
        assert!(write.describe_table("t").unwrap().indexes().is_empty());
        write.commit().unwrap();
    });
}

/// AC-TJ9 (TJ16, IX10): an entry of exactly 2,048 bytes is written, and one of 2,049 fails with its size and the
/// position of its element.
#[test]
fn ac_tj9_an_entry_of_2048_bytes_is_the_largest() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        // The key: the text with its type code and terminator, a null `cantidad`, and the primary key of one byte of
        // magnitude.
        let doc = |entry: usize| {
            let text = "x".repeat(entry - 5);
            json(&format!(r#"{{"lineas":[{{"producto":"{text}"}}]}}"#))
        };
        write
            .insert_row(&table, &[("id", Value::I64(1)), ("doc", doc(2048))])
            .unwrap();
        let sizes = |write: &WriteTransaction<'_>, table: &WriteTable<'_>| -> Vec<usize> {
            let found = write.stored_index_entries(table, "by_line").unwrap();
            found.unwrap().iter().map(|e| e.bytes.len()).collect()
        };
        assert_eq!(sizes(&write, &table), [2048]);
        let error = write
            .insert_row(&table, &[("id", Value::I64(2)), ("doc", doc(2049))])
            .unwrap_err();
        assert_eq!(entry_too_large(error), (2049, Some(0)));
        assert!(write.get_row(&table, &[Value::I64(2)]).unwrap().is_none());
        assert_eq!(sizes(&write, &table), [2048]);
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 1);
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Every row write (AC-TJ9; R3 and R4 of the RDD review of T2)

/// AC-TJ9 (TJ16, E13): a bulk load, which inserts, keeps a multi-entry index as inserts do: the entries of each row,
/// counted as written; a row with an entry too large aborts the whole load with the error of the insert.
#[test]
fn ac_tj9_a_bulk_load_writes_the_entries_of_each_row() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
        let row = |id: i64, doc: Option<&str>| {
            Ok::<_, Infallible>(vec![
                ("id", Value::I64(id)),
                ("doc", doc.map_or(Value::Null, json)),
            ])
        };
        let stored = |store: &Store| {
            let write = store.write().unwrap();
            let table = write.open_table("t").unwrap();
            entries(&write, &table, "by_line")
        };
        let rows = distinct_docs().map(|(id, doc)| row(id, doc));
        assert_eq!(store.bulk_load("t", rows).unwrap(), 9);
        assert_eq!(stored(store), distinct_entries());
        assert_eq!(entries_written(store, "by_line"), 6);
        let long = "x".repeat(2100);
        let too_large = format!(r#"{{"lineas":[{{"producto":"a"}},{{"producto":"{long}"}}]}}"#);
        let rows = [
            row(10, Some(r#"{"lineas":[{"producto":"b"}]}"#)),
            row(11, Some(&too_large)),
        ];
        let BulkLoadError::Store(error) = store.bulk_load("t", rows).unwrap_err();
        assert_eq!(entry_too_large(error), ((1 + 2100 + 1) + 1 + 2, Some(1)));
        assert_eq!(stored(store), distinct_entries());
        assert_eq!(entries_written(store, "by_line"), 6);
    });
}

/// AC-TJ9 (TJ16, PE18): updating an ordinary key column of a multi-entry index changes the start of the key of every
/// entry of the row, so all its old entries go and all its new ones come, each counted as written, also those whose
/// element did not change; the entries of another row stay.
#[test]
fn ac_tj9_updating_an_ordinary_key_column_replaces_every_entry() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let definition =
            IndexDefinition::new("by_line", vec![IndexKey::new("n")]).with_elements(lines());
        write
            .create_index(&table, &definition, IndexMode::CreateNew)
            .unwrap();
        let doc = r#"{"lineas":[{"producto":"Ana","cantidad":2},{"producto":"ANA","cantidad":2},{"producto":"Bea","cantidad":1}]}"#;
        for id in [1, 2] {
            write
                .insert_row(
                    &table,
                    &[
                        ("id", Value::I64(id)),
                        ("n", Value::I64(1)),
                        ("doc", json(doc)),
                    ],
                )
                .unwrap();
        }
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 4);
        let line = |n: i64, p: &str, c: i64, id: i64| {
            (
                vec![Value::I64(n), s(p), Value::I64(c)],
                vec![Value::I64(id)],
            )
        };
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        let row = [("id", Value::I64(1)), ("n", Value::I64(2))];
        assert!(write.update_row(&table, &row).unwrap());
        assert_eq!(
            entries(&write, &table, "by_line"),
            [
                line(1, "ana", 2, 2),
                line(1, "bea", 1, 2),
                line(2, "ana", 2, 1),
                line(2, "bea", 1, 1),
            ]
        );
        // The column and one element change together: every entry is still replaced.
        let changed =
            r#"{"lineas":[{"producto":"Ana","cantidad":2},{"producto":"Cid","cantidad":4}]}"#;
        let row = [
            ("id", Value::I64(1)),
            ("n", Value::I64(3)),
            ("doc", json(changed)),
        ];
        assert!(write.update_row(&table, &row).unwrap());
        assert_eq!(
            entries(&write, &table, "by_line"),
            [
                line(1, "ana", 2, 2),
                line(1, "bea", 1, 2),
                line(3, "ana", 2, 1),
                line(3, "cid", 4, 1),
            ]
        );
        write.commit().unwrap();
        // 4 inserted, then twice 2 removed and 2 added.
        assert_eq!(entries_written(store, "by_line"), 12);
    });
}

/// AC-TJ9 (TJ16, PE18; IC5 of the collation PRD): a `ci` key column has its folded form in the key of each entry and
/// its text, as the row holds it, in the entry's value, so changing only its case rewrites the value of every entry of
/// the row, each counted as written; an identical update counts none.
#[test]
fn ac_tj9_changing_the_case_of_a_ci_column_rewrites_every_entry() {
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("tag", ColumnType::String).with_collation(Collation::Ci),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = write
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        let definition =
            IndexDefinition::new("by_line", vec![IndexKey::new("tag")]).with_elements(lines());
        write
            .create_index(&table, &definition, IndexMode::CreateNew)
            .unwrap();
        let doc = json(r#"{"lineas":[{"producto":"a","cantidad":1},{"producto":"b"}]}"#);
        write
            .insert_row(
                &table,
                &[("id", Value::I64(1)), ("tag", s("Ana")), ("doc", doc)],
            )
            .unwrap();
        write.commit().unwrap();
        assert_eq!(entries_written(store, "by_line"), 2);
        let expected = [
            (vec![s("ana"), s("a"), Value::I64(1)], vec![Value::I64(1)]),
            (vec![s("ana"), s("b"), Value::Null], vec![Value::I64(1)]),
        ];
        for written in [4, 4] {
            let mut write = store.write().unwrap();
            let table = write.open_table("t").unwrap();
            let row = [("id", Value::I64(1)), ("tag", s("ANA"))];
            assert!(write.update_row(&table, &row).unwrap());
            assert_eq!(entries(&write, &table, "by_line"), expected);
            write.commit().unwrap();
            assert_eq!(entries_written(store, "by_line"), written);
        }
    });
}

/// R4 of the RDD review of T2 (TJ16, P13): the entries of a row are reserved in the transaction's fallible way, the
/// list of its elements' entries included, so memory the system does not give fails the write with out of memory,
/// which leaves the index as it was and the transaction unable to commit (T11), instead of ending the process.
#[test]
fn ac_tj9_memory_for_the_entries_of_a_row_fails_with_out_of_memory() {
    use krummi_pager::testing::{self, Action, Op};
    let elements: Vec<String> = (0..100).map(|i| format!(r#"{{"cantidad":{i}}}"#)).collect();
    let doc = format!(r#"{{"lineas":[{}]}}"#, elements.join(","));
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
        let row = [("id", Value::I64(1)), ("doc", json(&doc))];
        let stored = |store: &Store| {
            let read = store.read().unwrap();
            let table = read.open_table("t").unwrap();
            read.stored_index_entries(&table, "by_line")
                .unwrap()
                .unwrap()
                .len()
        };
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        testing::reset();
        write.insert_row(&table, &row).unwrap();
        let reservations = testing::count(Op::Alloc);
        testing::reset();
        assert_eq!(entries(&write, &table, "by_line").len(), 100);
        drop(write);
        let mut requested = Vec::new();
        for nth in 0..reservations {
            let mut write = store.write().unwrap();
            let table = write.open_table("t").unwrap();
            testing::reset();
            testing::inject(
                Op::Alloc,
                nth,
                Action::Fail(std::io::ErrorKind::OutOfMemory),
            );
            let written = write.insert_row(&table, &row);
            testing::reset();
            let Err(error) = written else {
                continue;
            };
            let Error::OutOfMemory { requested: bytes } = error else {
                panic!("{nth}: {error}");
            };
            requested.push(bytes);
            assert_eq!(
                write.commit().unwrap_err().kind(),
                ErrorKind::OutOfMemory,
                "{nth}: T11"
            );
            assert_eq!(stored(store), 0, "{nth}");
        }
        // The list of the row's entries, as it doubles from 64 to 128 of them.
        let parts = 64 * std::mem::size_of::<Vec<u8>>() as u64;
        assert!(requested.contains(&parts), "{requested:?}");
    });
}

/// A change that a write makes in the table `t`.
type Step<'a> = &'a dyn Fn(&mut WriteTransaction<'_>, &WriteTable<'_>) -> krummi::Result<()>;

/// Makes each reservation of `operation`, in a new write of `t` that `prepare` changed first, fail in turn with out of
/// memory (P13): each one that fails it fails with the out-of-memory class and leaves the write unable to commit, its
/// commit failing with that class and applying nothing (T11), which `unchanged` checks on the store afterwards. Gives
/// the sizes the failed reservations requested, in bytes.
fn out_of_memory_sweep(
    store: &Store,
    prepare: Step<'_>,
    operation: Step<'_>,
    unchanged: &dyn Fn(&Store),
) -> Vec<u64> {
    use krummi_pager::testing::{self, Action, Op};
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    prepare(&mut write, &table).unwrap();
    testing::reset();
    operation(&mut write, &table).unwrap();
    let reservations = testing::count(Op::Alloc);
    testing::reset();
    drop(write);
    let mut requested = Vec::new();
    for nth in 0..reservations {
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        prepare(&mut write, &table).unwrap();
        testing::reset();
        testing::inject(
            Op::Alloc,
            nth,
            Action::Fail(std::io::ErrorKind::OutOfMemory),
        );
        let done = operation(&mut write, &table);
        testing::reset();
        let Err(error) = done else {
            continue;
        };
        let Error::OutOfMemory { requested: bytes } = error else {
            panic!("{nth}: {error}");
        };
        requested.push(bytes);
        assert_eq!(
            write.commit().unwrap_err().kind(),
            ErrorKind::OutOfMemory,
            "{nth}: T11"
        );
        unchanged(store);
    }
    assert!(!requested.is_empty(), "no reservation failed");
    requested
}

/// The stored entries of `index` of `t` that a new read sees.
fn stored_entries(store: &Store, index: &str) -> Vec<StoredIndexEntry> {
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    read.stored_index_entries(&table, index).unwrap().unwrap()
}

/// Codex `code#R2` (TJ16, IX2, P13, T11): the lists of the difference that an update applies, of the entries it
/// removes, adds and keeps, are reserved in the transaction's fallible way, so that memory the system does not give
/// fails the update with out of memory and T11, leaving the index as it was, instead of ending the process.
#[test]
fn codex_r2_memory_for_the_difference_of_an_update_fails_with_out_of_memory() {
    let doc = |elements: std::ops::Range<i64>| {
        let elements: Vec<String> = elements.map(|i| format!(r#"{{"cantidad":{i}}}"#)).collect();
        json(&format!(r#"{{"lineas":[{}]}}"#, elements.join(",")))
    };
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        write
            .insert_row(&table, &[("id", Value::I64(1)), ("doc", doc(0..37))])
            .unwrap();
        write.commit().unwrap();
        let before = stored_entries(store, "by_line");
        assert_eq!(before.len(), 37);
        // 37 entries before, 41 after: 20 removed, 24 added, 17 kept.
        let update: Step<'_> = &|write, table| {
            let row = [("id", Value::I64(1)), ("doc", doc(20..61))];
            write
                .update_row(table, &row)
                .map(|updated| assert!(updated))
        };
        let unchanged = |store: &Store| assert_eq!(stored_entries(store, "by_line"), before);
        let requested = out_of_memory_sweep(store, &|_, _| Ok(()), update, &unchanged);
        // The lists of the difference, reserved for every entry before and after: removed, added and in both.
        let word = std::mem::size_of::<usize>() as u64;
        for list in [37 * word, 41 * word, 37 * 2 * word] {
            assert!(requested.contains(&list), "{list}: {requested:?}");
        }
        // The store stays usable: the same update then commits and leaves the 41 entries.
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        update(&mut write, &table).unwrap();
        write.commit().unwrap();
        assert_eq!(stored_entries(store, "by_line").len(), 41);
    });
}

/// Codex `code-04#R1` (TJ23, ST7, T11): memory the system does not give while analyze samples the entries of a
/// multi-entry index fails the write with out of memory, like any operation of a write: it can no longer commit, and
/// committing fails with that class and applies none of its changes, the row it inserted included.
#[test]
fn codex_04_r1_out_of_memory_in_analyze_fails_the_write() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
        let insert: Step<'_> = &|write, table| {
            let doc = json(r#"{"lineas":[{"producto":"a","cantidad":1}]}"#);
            write.insert_row(table, &[("id", Value::I64(1)), ("doc", doc)])
        };
        let unchanged = |store: &Store| {
            let read = store.read().unwrap();
            let table = read.open_table("t").unwrap();
            assert_eq!(read.row_count(&table).unwrap(), 0);
            assert!(read.column_statistics(&table, "id").unwrap().is_none());
            assert!(stored_entries(store, "by_line").is_empty());
        };
        let analyze: Step<'_> = &|write, table| write.analyze(table, None);
        out_of_memory_sweep(store, insert, analyze, &unchanged);
        // The store stays usable: the same write commits once memory is given.
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        insert(&mut write, &table).unwrap();
        write.analyze(&table, None).unwrap();
        write.commit().unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        assert_eq!(read.row_count(&table).unwrap(), 1);
        assert!(read.column_statistics(&table, "id").unwrap().is_some());
    });
}

/// Codex `code-04#R2` (TJ23, ST7, P13, T11): finishing the statistics of a multi-entry index copies the prefixes of
/// the entries it sampled in the transaction's fallible way, so that memory the system does not give fails analyze with
/// out of memory and T11, which saves nothing, instead of ending the process.
#[test]
fn codex_04_r2_memory_for_the_prefixes_of_the_entries_fails_with_out_of_memory() {
    let (tag, product) = ("t".repeat(300), "p".repeat(200));
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let index =
            IndexDefinition::new("by_tag_line", vec![IndexKey::new("tag")]).with_elements(lines());
        write
            .create_index(&table, &index, IndexMode::CreateNew)
            .unwrap();
        let doc = json(&format!(
            r#"{{"lineas":[{{"producto":"{product}","cantidad":1}}]}}"#
        ));
        let row = [("id", Value::I64(1)), ("tag", s(&tag)), ("doc", doc)];
        write.insert_row(&table, &row).unwrap();
        write.commit().unwrap();
        let unchanged = |store: &Store| {
            let read = store.read().unwrap();
            let table = read.open_table("t").unwrap();
            assert!(read.column_statistics(&table, "id").unwrap().is_none());
        };
        let analyze: Step<'_> = &|write, table| write.analyze(table, None);
        let requested = out_of_memory_sweep(store, &|_, _| Ok(()), analyze, &unchanged);
        // The copy of the prefix of the tag and the product, without the quantity: the tag's 300 bytes and the
        // product's 200, each with the 2 bytes of its encoding.
        assert!(requested.contains(&504), "{requested:?}");
        store.analyze("t", None).unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        assert!(read.column_statistics(&table, "id").unwrap().is_some());
    });
}

/// Codex `code-06#R1`, the row's part (P13, T11; TJ24): an insert or an update of a row whose JSON value has a
/// navigation index (D1) builds that index in the transaction's fallible way, so that memory the system does not give
/// fails the write with out of memory and T11, leaving the table as it was, instead of ending the process; the row
/// written afterwards keeps its text and its index.
#[test]
fn codex_06_r1_memory_for_the_navigation_index_of_a_row_fails_with_out_of_memory() {
    let doc = |zeros: usize| format!(r#"{{"lineas":[{}]}}"#, vec!["0"; zeros].join(","));
    // The array's entry in the navigation index: its end, its count and the value and child of each element, in
    // positions of 2 bytes (document 13, *Index (D1)*).
    let entry = |zeros: usize| (2 + 2 * zeros as u64) * 2;
    // The text of the row `1` that a new read sees, and whether it carries its index (the hook of TJ22).
    let stored = |store: &Store| {
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        let row = read.get_row(&table, &[Value::I64(1)]).unwrap()?;
        let Some(Value::Json(json)) = row.value(1) else {
            panic!("a document")
        };
        Some((json.text().unwrap().to_owned(), json.has_navigation_index()))
    };
    stores(|store, _| {
        let mut write = store.write().unwrap();
        create_table(&mut write);
        write.commit().unwrap();
        let insert = |write: &mut WriteTransaction<'_>, table: &WriteTable<'_>| {
            write.insert_row(table, &[("id", Value::I64(1)), ("doc", json(&doc(300)))])
        };
        let requested = out_of_memory_sweep(store, &|_, _| Ok(()), &insert, &|store| {
            assert_eq!(stored(store), None)
        });
        assert!(requested.contains(&entry(300)), "insert: {requested:?}");
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        insert(&mut write, &table).unwrap();
        write.commit().unwrap();
        assert_eq!(stored(store), Some((doc(300), true)));
        let update = |write: &mut WriteTransaction<'_>, table: &WriteTable<'_>| {
            let row = [("id", Value::I64(1)), ("doc", json(&doc(310)))];
            write
                .update_row(table, &row)
                .map(|updated| assert!(updated))
        };
        let requested = out_of_memory_sweep(store, &|_, _| Ok(()), &update, &|store| {
            assert_eq!(stored(store), Some((doc(300), true)))
        });
        assert!(requested.contains(&entry(310)), "update: {requested:?}");
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        update(&mut write, &table).unwrap();
        write.commit().unwrap();
        assert_eq!(stored(store), Some((doc(310), true)));
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Definitions (TJ16: IX1, IX2, IX3, IX5, IX6)

/// TJ16 (IX6, IX14): Describe gives the definition, which the catalog keeps across a reopen, and Create if not exists
/// with the same definition leaves the index as it is.
#[test]
fn tj16_the_definition_is_described_and_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let definition = IndexDefinition::new("by_line", vec![IndexKey::new("tag").descending()])
        .with_elements(IndexElements::new(
            "doc",
            vec![name("a"), JsonStep::Position(4_294_967_295), name("")],
            vec![
                ElementKey::new(
                    vec![name("p"), JsonStep::Position(0)],
                    JsonRead::String(Collation::CiAi),
                )
                .nulls_last(),
                ElementKey::new(
                    Vec::new(),
                    JsonRead::Decimal {
                        precision: 10,
                        scale: 2,
                    },
                )
                .descending(),
                ElementKey::new(vec![name("b")], JsonRead::Bool),
                ElementKey::new(vec![name("u")], JsonRead::U64),
                ElementKey::new(vec![name("f")], JsonRead::F64),
                ElementKey::new(vec![name("d")], JsonRead::Date),
                ElementKey::new(vec![name("t")], JsonRead::Timestamp),
            ],
        ))
        .with_included(&["doc", "id"]);
    let described = |store: &Store| {
        let read = store.read().unwrap();
        let schema = read.describe_table("t").unwrap();
        let index = schema.index("by_line").unwrap().clone();
        let elements = index.elements.clone().unwrap();
        assert!(index.is_multi_entry());
        assert!(!index.unique);
        assert_eq!(index.key.len(), 1);
        assert_eq!(
            (index.key[0].name.as_str(), index.key[0].direction),
            ("tag", Direction::Descending)
        );
        let included: Vec<&str> = index.included.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(included, ["doc"], "the primary key column is left out");
        assert_eq!(elements.name, "doc");
        assert_eq!(elements.id, schema.column("doc").unwrap().id);
        let given = definition.elements.as_ref().unwrap();
        assert_eq!((&elements.path, &elements.keys), (&given.path, &given.keys));
        assert_eq!(elements.keys[0].nulls, Nulls::Last);
        index
    };
    let store = open(tmp.path());
    let mut write = store.write().unwrap();
    let table = create_table(&mut write);
    write
        .create_index(&table, &definition, IndexMode::CreateNew)
        .unwrap();
    write
        .create_index(&table, &definition, IndexMode::CreateIfNotExists)
        .unwrap();
    write.commit().unwrap();
    let before = described(&store);
    store.close().unwrap();
    let store = open(tmp.path());
    assert_eq!(described(&store), before);
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    insert(&mut write, &table, 1, Some(r#"{"a":[]}"#));
    write.commit().unwrap();
}

/// TJ16 (TJ18): a multi-entry definition that breaks a rule fails with invalid schema and the rule that names it,
/// after the rules of IX3 on its ordinary columns, and changes nothing.
#[test]
fn tj16_invalid_definitions_name_their_rule() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let property = || ElementKey::new(vec![name("p")], JsonRead::I64);
        let on = |column: &str, path: Vec<JsonStep>, keys: Vec<ElementKey>| {
            IndexDefinition::new("ix", Vec::new())
                .with_elements(IndexElements::new(column, path, keys))
        };
        let long = vec![name("a"); 129];
        let cases: Vec<(IndexDefinition, SchemaRule, Option<&str>)> = vec![
            // IX3 on the ordinary columns first.
            (
                on("nope", Vec::new(), Vec::new()).with_included(&["missing"]),
                SchemaRule::ColumnNotFound,
                Some("missing"),
            ),
            (
                IndexDefinition {
                    key: vec![IndexKey::new("doc")],
                    ..on("doc", Vec::new(), Vec::new())
                },
                SchemaRule::VectorIndexKey,
                Some("doc"),
            ),
            (
                IndexDefinition {
                    key: vec![IndexKey::new("n"), IndexKey::new("n")],
                    ..on("doc", Vec::new(), Vec::new())
                },
                SchemaRule::RepeatedIndexColumn,
                Some("n"),
            ),
            // Then those of the elements, in their order.
            (
                on("nope", long.clone(), Vec::new()),
                SchemaRule::NoElementKeys,
                Some("nope"),
            ),
            (
                IndexDefinition {
                    key: vec![IndexKey::new("n"), IndexKey::new("tag")],
                    ..on("doc", Vec::new(), vec![property(); 31])
                },
                SchemaRule::TooManyIndexKeyColumns,
                None,
            ),
            (
                on("nope", long.clone(), vec![property()]),
                SchemaRule::ColumnNotFound,
                Some("nope"),
            ),
            (
                on("tag", long.clone(), vec![property()]),
                SchemaRule::ElementsNotJson,
                Some("tag"),
            ),
            (
                on("doc", long.clone(), vec![property()]),
                SchemaRule::ElementPathTooLong,
                Some("doc"),
            ),
            (
                on(
                    "doc",
                    Vec::new(),
                    vec![property(), ElementKey::new(long.clone(), JsonRead::I64)],
                ),
                SchemaRule::ElementPathTooLong,
                Some("doc"),
            ),
            (
                on(
                    "doc",
                    Vec::new(),
                    vec![ElementKey::new(
                        Vec::new(),
                        JsonRead::Decimal {
                            precision: 39,
                            scale: 0,
                        },
                    )],
                ),
                SchemaRule::DecimalOutOfLimits,
                Some("doc"),
            ),
            (
                on("doc", Vec::new(), vec![property()]).unique(),
                SchemaRule::UniqueMultiEntryIndex,
                None,
            ),
        ];
        for (definition, rule, column) in cases {
            let error = write
                .create_index(&table, &definition, IndexMode::CreateNew)
                .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidSchema);
            assert_eq!(
                invalid_schema(error),
                (rule, column.map(str::to_owned), Some("ix".to_owned())),
                "{definition:?}"
            );
        }
        // 32 key columns in all, paths of 128 steps, and the JSON column also included, are valid.
        let mut keys = vec![property(); 31];
        keys.push(ElementKey::new(vec![name("a"); 128], JsonRead::I64));
        let valid = IndexDefinition::new("ix", Vec::new())
            .with_elements(IndexElements::new("doc", vec![name("a"); 128], keys))
            .with_included(&["doc"]);
        write
            .create_index(&table, &valid, IndexMode::CreateNew)
            .unwrap();
        assert_eq!(write.describe_table("t").unwrap().indexes().len(), 1);
        write.commit().unwrap();
    });
}

/// TJ16 (IX3): the key of a multi-entry index is its complete key: two indexes have the same key only when their
/// ordinary columns and their whole `elements` match, and a multi-entry index is never redundant with the primary key.
#[test]
fn tj16_ix3_compares_the_complete_key() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let with_id = |name: &str, elements: IndexElements| {
            IndexDefinition::new(name, vec![IndexKey::new("id")]).with_elements(elements)
        };
        write
            .create_index(&table, &with_id("a", lines()), IndexMode::CreateNew)
            .unwrap();
        let error = write
            .create_index(&table, &with_id("b", lines()), IndexMode::CreateNew)
            .unwrap_err();
        assert_eq!(
            invalid_schema(error),
            (SchemaRule::SameIndexKey, None, Some("b".to_owned()))
        );
        let mut other_nulls = lines();
        other_nulls.keys[1] = other_nulls.keys[1].clone().nulls_last();
        let mut other_read = lines();
        other_read.keys[0].read = JsonRead::String(Collation::Binary);
        let mut other_path = lines();
        other_path.path = vec![name("otras")];
        for (name, elements) in [("c", other_nulls), ("d", other_read), ("e", other_path)] {
            write
                .create_index(&table, &with_id(name, elements), IndexMode::CreateNew)
                .unwrap();
        }
        // Without the ordinary column, and an ordinary index on `id` alone is still redundant.
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        let error = write
            .create_index(
                &table,
                &IndexDefinition::new("f", vec![IndexKey::new("id")]),
                IndexMode::CreateNew,
            )
            .unwrap_err();
        assert_eq!(invalid_schema(error).0, SchemaRule::RedundantIndexKey);
        write.commit().unwrap();
    });
}

/// TJ16 (IX2): Create if not exists compares the elements after the included columns, with what was given and what
/// the index has.
#[test]
fn tj16_ix2_create_if_not_exists_compares_the_elements() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        let ordinary = IndexDefinition::new("ordinary", vec![IndexKey::new("n")]);
        write
            .create_index(&table, &ordinary, IndexMode::CreateNew)
            .unwrap();
        let mut column = lines();
        column.column = "tag".into();
        let mut path = lines();
        path.path = vec![name("lineas"), JsonStep::Position(0)];
        let mut property = lines();
        property.keys[1] = property.keys[1].clone().descending();
        let mut fewer = lines();
        fewer.keys.pop();
        let named = |definition: IndexDefinition| IndexDefinition {
            name: "by_line".into(),
            ..definition
        };
        let cases = [
            (
                named(IndexDefinition::new("", Vec::new())),
                "no elements",
                r#"elements of "doc""#,
                false,
            ),
            (
                ordinary.clone().with_elements(lines()),
                r#"elements of "doc""#,
                "no elements",
                true,
            ),
            (
                named(IndexDefinition::new("", Vec::new()).with_elements(column)),
                r#"elements of "tag""#,
                r#"elements of "doc""#,
                false,
            ),
            (
                named(IndexDefinition::new("", Vec::new()).with_elements(path)),
                r#"path ["lineas", 0]"#,
                r#"path ["lineas"]"#,
                false,
            ),
            (
                named(IndexDefinition::new("", Vec::new()).with_elements(property)),
                r#"["cantidad"] i64 descending nulls first at position 2"#,
                r#"["cantidad"] i64 ascending nulls first at position 2"#,
                false,
            ),
            (
                named(IndexDefinition::new("", Vec::new()).with_elements(fewer)),
                "1 property",
                "2 properties",
                false,
            ),
        ];
        for (definition, expected, found, ordinary_name) in cases {
            let error = write
                .create_index(&table, &definition, IndexMode::CreateIfNotExists)
                .unwrap_err();
            match error {
                Error::DifferentIndex {
                    index,
                    difference,
                    expected: e,
                    found: f,
                    ..
                } => {
                    let index_name = if ordinary_name { "ordinary" } else { "by_line" };
                    assert_eq!(
                        (index.as_str(), difference, &*e, &*f),
                        (index_name, SchemaDifference::IndexElements, expected, found)
                    );
                }
                other => panic!("expected a different index, got {other:?}"),
            }
        }
        write.commit().unwrap();
    });
}

/// TJ16 (IX5, IX4): the JSON column of a multi-entry index, also when it is included, cannot be dropped while the
/// index has it; renaming it renames it in the index, which keeps working; dropping the index frees its entries.
#[test]
fn tj16_ix5_the_json_column_is_kept_and_renamed() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        let error = write.drop_column(&table, "doc").unwrap_err();
        assert_eq!(
            invalid_schema(error),
            (
                SchemaRule::DropKeyColumn,
                Some("doc".to_owned()),
                Some("by_line".to_owned())
            )
        );
        write.rename_column(&table, "doc", "documento").unwrap();
        let schema = write.describe_table("t").unwrap();
        let elements = schema.index("by_line").unwrap().elements.clone().unwrap();
        assert_eq!(elements.name, "documento");
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(1)),
                    (
                        "documento",
                        Value::Json(Json::new(r#"{"lineas":[{"cantidad":1}]}"#)),
                    ),
                ],
            )
            .unwrap();
        assert_eq!(
            entries(&write, &table, "by_line"),
            [(vec![Value::Null, Value::I64(1)], vec![Value::I64(1)])]
        );
        write.drop_index(&table, "by_line").unwrap();
        write.drop_column(&table, "documento").unwrap();
        write.commit().unwrap();
    });
}

/// TJ16 (IX8): the tables API does not traverse a multi-entry index, for rows or for entries, in a read or a write: it
/// fails with invalid schema and the rule multi-entry index, after a missing index.
#[test]
fn tj16_ix8_the_tables_api_does_not_traverse_a_multi_entry_index() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        write
            .create_index(&table, &by_line(), IndexMode::CreateNew)
            .unwrap();
        insert(
            &mut write,
            &table,
            1,
            Some(r#"{"lineas":[{"cantidad":1}]}"#),
        );
        let refused = (
            SchemaRule::MultiEntryIndex,
            None,
            Some("by_line".to_owned()),
        );
        assert_eq!(
            invalid_schema(write.index_rows(&table, "by_line", &[], ..).err().unwrap()),
            refused
        );
        assert_eq!(
            invalid_schema(
                write
                    .index_entries(&table, "by_line", &[], ..)
                    .err()
                    .unwrap()
            ),
            refused
        );
        assert_eq!(
            write
                .index_rows(&table, "nope", &[], ..)
                .err()
                .unwrap()
                .kind(),
            ErrorKind::DifferentSchema
        );
        write.commit().unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        assert_eq!(
            invalid_schema(read.index_rows(&table, "by_line", &[], ..).err().unwrap()),
            refused
        );
        assert_eq!(
            invalid_schema(
                read.index_entries(&table, "by_line", &[], ..)
                    .err()
                    .unwrap()
            ),
            refused
        );
    });
}

/// TJ23 and ST16: the statistics of a multi-entry index's entries, which analyzing builds, are not read by the public
/// read of an index's statistics, also with two ordinary key columns, which keeps those of its columns and other
/// indexes.
#[test]
fn tj23_the_public_read_does_not_give_the_statistics_of_a_multi_entry_index() {
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create_table(&mut write);
        let multi = IndexDefinition::new("multi", vec![IndexKey::new("n"), IndexKey::new("tag")])
            .with_elements(lines());
        let ordinary =
            IndexDefinition::new("ordinary", vec![IndexKey::new("n"), IndexKey::new("tag")]);
        for definition in [&multi, &ordinary] {
            write
                .create_index(&table, definition, IndexMode::CreateNew)
                .unwrap();
        }
        for id in 0..20 {
            write
                .insert_row(
                    &table,
                    &[
                        ("id", Value::I64(id)),
                        ("n", Value::I64(id % 3)),
                        ("tag", s("x")),
                        (
                            "doc",
                            Value::Json(Json::new(r#"{"lineas":[{"cantidad":1},{"cantidad":2}]}"#)),
                        ),
                    ],
                )
                .unwrap();
        }
        write.analyze(&table, None).unwrap();
        assert!(write.index_statistics(&table, "multi").unwrap().is_none());
        assert_eq!(
            write
                .index_statistics(&table, "ordinary")
                .unwrap()
                .unwrap()
                .len(),
            1
        );
        assert!(write.column_statistics(&table, "n").unwrap().is_some());
        write.commit().unwrap();
    });
}

/// The JSON text of the row `id` of [`whole_runs`]: one element, `{"producto":"p"}`, and a padding of 30,000 bytes, so
/// that the row is stored in a value run of several pages.
fn padded_doc(id: i64) -> String {
    format!(
        r#"{{"lineas":[{{"producto":"p{}"}}],"pad":"{}"}}"#,
        id % 2,
        "x".repeat(30_000)
    )
}

/// TJ23, G6: a sample of a table with a multi-entry index reads each row in a value run whole and checks its run, so
/// that damage of a page of a run fails analyze with damage; without the index, the JSON column is not read (JS10) and
/// the run's checksum is not checked (ST1), so the same damage does not.
#[test]
fn tj23_sampling_reads_the_rows_of_a_multi_entry_index_whole_and_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let store = open(tmp.path());
    let mut write = store.write().unwrap();
    let table = create_table(&mut write);
    for id in 0..5 {
        insert(&mut write, &table, id, Some(&padded_doc(id)));
    }
    write.commit().unwrap();
    let before = store.statistics_pages_read();
    store.analyze("t", None).unwrap();
    let without_index = store.statistics_pages_read() - before;
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write
        .create_index(&table, &by_line(), IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let before = store.statistics_pages_read();
    store.analyze("t", None).unwrap();
    let with_index = store.statistics_pages_read() - before;
    // Every page of each run, at least the 30,000 bytes of its padding, against its first page alone.
    let run = 30_000_usize.div_ceil(PAGE_SIZE) as u64;
    assert!(with_index >= 5 * run, "{with_index}");
    assert!(without_index < with_index, "{without_index} {with_index}");
    store.close().unwrap();
    let key = krummi::table::key::encode_key(&[ColumnType::I64], &[Value::I64(2)]).unwrap();
    let (first, count) = value_run(tmp.path(), "t", &key).expect("a row in a run");
    assert!(count > 2);
    damage(tmp.path(), first + count / 2);
    let store = open(tmp.path());
    let error = store.analyze("t", None).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Damaged, "{error}");
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write.drop_index(&table, "by_line").unwrap();
    write.commit().unwrap();
    store.analyze("t", None).unwrap();
}
