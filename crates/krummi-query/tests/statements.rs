//! Statements across transactions, catalogs and stores (CU13 and CU14 of the single-table queries PRD; CS5 of the
//! queries PRD): AC-CU10, AC-CS4 (the table of invalidation), AC-CS11 and AC-CS13.

mod support;

use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, Detail, DocumentCode, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema, Store,
    TableMode,
};
use krummi_query::{ExecuteOptions, Statement};
use support::{numbers, rows};

const BY_N: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"project","columns":["id","n"],"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}"#;

fn run(store: &Store, statement: &Statement, n: i32) -> krummi::Result<Vec<Vec<Value<'static>>>> {
    let read = store.read()?;
    let mut args = statement.args();
    args.set(0, Value::I32(n))?;
    let mut cursor = statement.execute(&read, &args, &ExecuteOptions::default())?;
    Ok(rows(&mut cursor))
}

fn change(store: &Store, f: impl FnOnce(&mut krummi::WriteTransaction<'_>)) {
    let mut write = store.write().unwrap();
    f(&mut write);
    write.commit().unwrap();
}

#[test]
fn ac_cu10_a_missing_table_a_tree_name_and_unknown_columns() {
    let store = numbers(5);
    change(&store, |w| {
        w.open_tree_with("tree", krummi::OpenMode::CreateNew)
            .unwrap();
    });
    let read = store.read().unwrap();
    let doc = |table: &str| {
        format!(r#"{{"krummi":"query/1","table":"{table}","params":[],"root":{{"op":"scan"}}}}"#)
    };
    assert_eq!(
        krummi_query::prepare(&read, doc("missing"))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::TreeNotFound
    );
    assert_eq!(
        krummi_query::prepare(&read, doc("tree"))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::DifferentTreeType
    );
    // A column that does not exist: unknown column without bind, different schema with it.
    let unknown = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["m"],"input":{"op":"scan"}}}"#;
    let error = krummi_query::prepare(&read, unknown).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(DocumentCode::UnknownColumn)
    );
    let validated = krummi_query::validate(&read, BY_N).unwrap();
    let before = r#""bind":{"table":""#;
    let at = validated.find(before).unwrap() + before.len();
    let table_id = &validated[at..at + "0123456789abcdef".len()];
    let bound = format!(
        r#"{{"krummi":"query/1","table":"t","bind":{{"table":"{table_id}","columns":{{"m":"0000000000000001"}}}},"params":[],"root":{{"op":"project","columns":["m"],"input":{{"op":"scan"}}}}}}"#
    );
    let error = krummi_query::prepare(&read, bound).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    assert_eq!(error.query().unwrap().found, Some(Detail::Null));
    // A bind of a table that was deleted.
    drop(read);
    change(&store, |w| w.delete_table("t").unwrap());
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &validated).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    assert_eq!(error.query().unwrap().found, Some(Detail::Null));
}

#[test]
fn ac_cu10_execute_checks_store_values_options_catalog_count_and_lists_in_this_order() {
    let store = numbers(20);
    let other = numbers(20);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}},{"type":"u64"}],
            "root":{"op":"limit","count":{"param":1},"input":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}}"#,
    )
    .unwrap();
    let other_read = other.read().unwrap();
    let mut args = statement.args();
    // Several failures at once: the first of CU14's order wins.
    let bad_options = ExecuteOptions {
        limits: krummi::query::ExecutionLimits {
            memory_bytes: Some(u64::MAX),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    let kind =
        |tx: &dyn krummi::query::QueryTx, args: &krummi_query::Args, options: &ExecuteOptions| {
            statement.execute(tx, args, options).err().unwrap().kind()
        };
    assert_eq!(kind(&other_read, &args, &bad_options), ErrorKind::Misuse);
    assert_eq!(
        kind(&read, &args, &bad_options),
        ErrorKind::Misuse,
        "values missing"
    );
    args.set_list(0, Some((0..20).map(Value::I64).collect()))
        .unwrap();
    args.set(1, Value::Null).unwrap();
    assert_eq!(kind(&read, &args, &bad_options), ErrorKind::InvalidOptions);
    let small_lists = ExecuteOptions {
        limits: krummi::query::ExecutionLimits {
            max_lookup_points: Some(5),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    assert_eq!(
        kind(&read, &args, &small_lists),
        ErrorKind::InvalidValue,
        "count null"
    );
    let error = statement.execute(&read, &args, &small_lists).err().unwrap();
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/root"));
    args.set(1, Value::U64(3)).unwrap();
    assert_eq!(kind(&read, &args, &small_lists), ErrorKind::LimitExceeded);
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 3);
}

#[test]
fn ac_cu10_a_query_in_a_write_sees_what_the_write_did_before_and_projections_stay_free() {
    let store = numbers(5);
    let projections = store.kept_projections();
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    write
        .insert_row(&table, &[("id", Value::I64(100)), ("n", Value::I32(3))])
        .unwrap();
    let statement = krummi_query::prepare(&write, BY_N).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    let mut cursor = statement
        .execute(&write, &args, &ExecuteOptions::default())
        .unwrap();
    let got = rows(&mut cursor);
    drop(cursor);
    assert_eq!(
        got,
        vec![
            vec![Value::I64(3), Value::I32(3)],
            vec![Value::I64(100), Value::I32(3)]
        ]
    );
    drop(write);
    for _ in 0..2_000 {
        let _ = run(&store, &statement, 3).unwrap();
    }
    assert_eq!(store.kept_projections(), projections);
}

#[test]
fn ac_cs11_closing_with_a_live_statement_or_argument_set_is_misuse_and_the_store_stays_open() {
    let store = numbers(3);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, BY_N).unwrap();
    drop(read);
    let error = store.close().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Misuse);
    let store = error.into_store().expect("still open");
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 1);
    let args = statement.args();
    drop(statement);
    let error = store.close().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Misuse, "an argument set lives");
    let store = error.into_store().unwrap();
    drop(args);
    store.close().unwrap();
}

/// The row of key `i` of [`a_query_reads_the_rows_of_every_schema_version_as_their_positions`].
fn versioned_key(i: i64) -> [Value<'static>; 2] {
    [Value::I64(i % 3), Value::String(format!("k{i:02}").into())]
}

#[test]
fn a_query_reads_the_rows_of_every_schema_version_as_their_positions() {
    // Rows written before columns were added (null, a fixed default, a text default), dropped and renamed, with a
    // primary key of two columns, read by one statement in two transactions: the values reading each row by its
    // position gives.
    let store = Store::open_temporary(&krummi::StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("a", ColumnType::I64).not_null(),
            Column::new("b", ColumnType::String).not_null(),
            Column::new("n", ColumnType::I32),
            Column::new("s", ColumnType::String),
            Column::new("gone", ColumnType::U8),
        ],
        &["a", "b"],
    );
    change(&store, |w| {
        let t = w
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        for i in 0..20 {
            let [a, b] = versioned_key(i);
            let n = if i % 4 == 0 {
                Value::Null
            } else {
                Value::I32(i as i32)
            };
            let s = Value::String(format!("text {i}").into());
            let row = [
                ("a", a),
                ("b", b),
                ("n", n),
                ("s", s),
                ("gone", Value::U8(i as u8)),
            ];
            w.insert_row(&t, &row).unwrap();
        }
    });
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        w.add_column(&t, &Column::new("x", ColumnType::F64))
            .unwrap();
        let d = Column::new("d", ColumnType::I64).with_default(Value::I64(7));
        w.add_column(&t, &d).unwrap();
        let fallback = Value::String("fallback".into());
        w.add_column(
            &t,
            &Column::new("u", ColumnType::String).with_default(fallback),
        )
        .unwrap();
        w.drop_column(&t, "gone").unwrap();
        w.rename_column(&t, "s", "text").unwrap();
        for i in 20..30 {
            let [a, b] = versioned_key(i);
            let row = [
                ("a", a),
                ("b", b),
                ("n", Value::I32(i as i32)),
                ("text", Value::Null),
                ("x", Value::F64(i as f64 / 2.0)),
                ("d", Value::I64(-i)),
                ("u", Value::String(format!("new {i}").into())),
            ];
            w.insert_row(&t, &row).unwrap();
        }
    });
    let all = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"a"},{"col":"b"}],"input":{"op":"scan"}}}"#;
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, all).unwrap();
    drop(read);
    // The order of the primary key: `a`, then `b`, whose two digits follow the numbers.
    let mut order: Vec<i64> = (0..30).collect();
    order.sort_by_key(|&i| (i % 3, i));
    let keys: Vec<_> = order.into_iter().map(versioned_key).collect();
    for _ in 0..2 {
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        let expected: Vec<Vec<Value<'static>>> = keys
            .iter()
            .map(|key| {
                let row = read.get_row(&t, key).unwrap().expect("written");
                row.values().map(Value::into_owned).collect()
            })
            .collect();
        let args = statement.args();
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        assert_eq!(rows(&mut cursor), expected);
        // The old rows read their added columns as null and their defaults.
        assert_eq!(
            expected[0][4..],
            [Value::Null, Value::I64(7), Value::String("fallback".into())]
        );
    }
    drop(statement);
    store.close().unwrap();
}

#[test]
fn ac_cs13_a_bound_query_fails_after_its_column_is_replaced_and_the_unbound_one_binds_the_new_one()
{
    let store = numbers(3);
    let read = store.read().unwrap();
    let bound = krummi_query::validate(&read, BY_N).unwrap();
    drop(read);
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        w.drop_column(&t, "n").unwrap();
        w.add_column(&t, &Column::new("n", ColumnType::I32))
            .unwrap();
    });
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &bound).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    let statement = krummi_query::prepare(&read, BY_N).unwrap();
    drop(read);
    // The new column holds nulls: no row equals 1.
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 0);
}

#[test]
fn ac_cs4_a_statement_follows_the_table_of_invalidation() {
    // A column renamed, dropped, or dropped and added again under its name: different schema.
    type Change = fn(&mut krummi::WriteTransaction<'_>);
    let fails: [(&str, Change); 5] = [
        ("renamed column", |w| {
            let t = w.open_table("t").unwrap();
            w.rename_column(&t, "n", "m").unwrap();
        }),
        ("dropped column", |w| {
            let t = w.open_table("t").unwrap();
            w.drop_column(&t, "n").unwrap();
        }),
        ("column dropped and added", |w| {
            let t = w.open_table("t").unwrap();
            w.drop_column(&t, "n").unwrap();
            w.add_column(&t, &Column::new("n", ColumnType::I32))
                .unwrap();
        }),
        ("table renamed", |w| {
            w.rename_table("t", "u", false).unwrap()
        }),
        ("table dropped and created", |w| {
            w.delete_table("t").unwrap();
            let schema = Schema::new(
                vec![
                    Column::new("id", ColumnType::I64).not_null(),
                    Column::new("n", ColumnType::I32),
                ],
                &["id"],
            );
            w.open_table_with("t", TableMode::CreateNew(&schema))
                .unwrap();
        }),
    ];
    for (case, f) in fails {
        let store = numbers(20);
        let statement = krummi_query::prepare(&store.read().unwrap(), BY_N).unwrap();
        change(&store, f);
        let error = run(&store, &statement, 1).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::DifferentSchema, "{case}");
    }
    // Another schema change binds again; an index created or dropped plans again; rows changed run the same.
    let store = numbers(20);
    let statement = krummi_query::prepare(&store.read().unwrap(), BY_N).unwrap();
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        w.add_column(&t, &Column::new("extra", ColumnType::Bool))
            .unwrap();
    });
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 2);
    let considered = |store: &Store| {
        let read = store.read().unwrap();
        let mut args = statement.args();
        args.set(0, Value::I32(1)).unwrap();
        statement
            .considered(&read, &args)
            .unwrap()
            .into_iter()
            .map(|c| c.description)
            .collect::<Vec<_>>()
    };
    let uses_ix = |store: &Store| {
        considered(store)
            .iter()
            .any(|c| c.starts_with("index ix_n"))
    };
    assert!(!uses_ix(&store));
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        let ix = IndexDefinition::new("ix_n", vec![IndexKey::new("n")]);
        w.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    });
    assert!(uses_ix(&store));
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 2);
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        w.drop_index(&t, "ix_n").unwrap();
    });
    assert!(!uses_ix(&store));
    change(&store, |w| {
        let t = w.open_table("t").unwrap();
        w.insert_row(&t, &[("id", Value::I64(500)), ("n", Value::I32(1))])
            .unwrap();
    });
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 3);
    // Statistics rebuilt: the next execution plans with them, the same rows.
    store.analyze("t", None).unwrap();
    assert_eq!(run(&store, &statement, 1).unwrap().len(), 3);
}

#[test]
fn ac_cs4_a_statement_prepared_in_a_write_follows_its_changes_commit_and_abort() {
    let store = numbers(10);
    // Bound to a committed state the write does not change: valid in it, after its commit and after its abort.
    for commit in [true, false] {
        let mut write = store.write().unwrap();
        let statement = krummi_query::prepare(&write, BY_N).unwrap();
        let t = write.open_table("t").unwrap();
        write
            .insert_row(&t, &[("id", Value::I64(77)), ("n", Value::I32(1))])
            .unwrap();
        let mut args = statement.args();
        args.set(0, Value::I32(1)).unwrap();
        let mut cursor = statement
            .execute(&write, &args, &ExecuteOptions::default())
            .unwrap();
        assert_eq!(rows(&mut cursor).len(), 2);
        drop(cursor);
        if commit {
            write.commit().unwrap();
            let got = run(&store, &statement, 1).unwrap();
            assert_eq!(got.len(), 2);
            change(&store, |w| {
                let t = w.open_table("t").unwrap();
                w.delete_row(&t, &[Value::I64(77)]).unwrap();
            });
        } else {
            drop(write);
            assert_eq!(run(&store, &statement, 1).unwrap().len(), 1);
        }
    }
    // Bound to a state only the write created: valid in it, elsewhere after its commit, nowhere after its abort.
    for (commit, x) in [(true, "x"), (false, "y")] {
        let mut write = store.write().unwrap();
        let t = write.open_table("t").unwrap();
        write
            .add_column(&t, &Column::new(x, ColumnType::I32))
            .unwrap();
        let statement = krummi_query::prepare(
            &write,
            format!(
                r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i32"}}],"root":{{"op":"filter","predicate":{{"op":"is_null","col":"{x}"}},"input":{{"op":"filter","predicate":{{"op":"eq","col":"n","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}"#
            ),
        );
        // A chain with two filters is not a document: the structure phase says so, at the second filter.
        let error = statement.err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(DocumentCode::InvalidChain));
        assert_eq!(q.path.as_deref(), Some("/root/input"));
        let statement = krummi_query::prepare(
            &write,
            format!(r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i32"}}],"root":{{"op":"project","columns":["id","{x}"],"input":{{"op":"filter","predicate":{{"op":"eq","col":"n","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}"#),
        )
        .unwrap();
        let mut args = statement.args();
        args.set(0, Value::I32(1)).unwrap();
        let mut cursor = statement
            .execute(&write, &args, &ExecuteOptions::default())
            .unwrap();
        assert_eq!(rows(&mut cursor).len(), 1);
        drop(cursor);
        if commit {
            write.commit().unwrap();
            assert_eq!(run(&store, &statement, 1).unwrap().len(), 1);
        } else {
            drop(write);
            let error = run(&store, &statement, 1).err().unwrap();
            assert_eq!(error.kind(), ErrorKind::DifferentSchema);
        }
    }
}

/// The files of `from`, without its subfolders, copied into a new temporary folder.
fn copy_files(from: &std::path::Path) -> tempfile::TempDir {
    let to = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), to.path().join(entry.file_name())).unwrap();
        }
    }
    to
}

#[test]
fn ac_cs4_a_lost_deferred_commit_and_later_changes_fail_with_different_schema() {
    use krummi_pager::testing::{self as faults, Model};
    const U: &str = r#"{"krummi":"query/1","table":"u","params":[],"root":{"op":"scan"}}"#;
    const T: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let create_u = |w: &mut krummi::WriteTransaction<'_>| {
        let schema = Schema::new(vec![Column::new("k", ColumnType::I64).not_null()], &["k"]);
        w.open_table_with("u", TableMode::CreateNew(&schema))
            .unwrap();
    };
    // The starting state: `t`, durable, in a closed store.
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &krummi::StoreOptions::default()).unwrap();
    change(&store, |w| {
        let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
        w.open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
    });
    store.close().unwrap();
    let start = copy_files(folder.path());
    // A deferred commit creates `u`; the next write binds a document to it and one to `t`.
    faults::reset();
    faults::start_recording();
    let store = Store::open(folder.path(), &krummi::StoreOptions::default()).unwrap();
    let cut = faults::recorded_len();
    let mut write = store.write().unwrap();
    create_u(&mut write);
    write.commit_deferred().unwrap();
    let write = store.write().unwrap();
    let bound_u = krummi_query::validate(&write, U).unwrap();
    let bound_t = krummi_query::validate(&write, T).unwrap();
    write.abort();
    let ops = faults::take_recording();
    faults::reset();
    drop(store);
    // A crash that loses the deferred commit: what the folder keeps of the operations before it.
    faults::materialize(&ops, cut, folder.path(), start.path(), Model::Written);
    let store = Store::open(start.path(), &krummi::StoreOptions::default()).unwrap();
    assert_eq!(
        store.read().unwrap().open_table("u").err().unwrap().kind(),
        ErrorKind::TreeNotFound
    );
    // Then other changes: `u` created again, with identities of its own.
    change(&store, create_u);
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &bound_u).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    let execution = format!(r#"{{"krummi":"execution/1","statement":{bound_u},"args":[]}}"#);
    let error = krummi_query::execute(&read, &execution, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    // What the crash kept is unchanged: the document bound to `t` still runs.
    let statement = krummi_query::prepare(&read, &bound_t).unwrap();
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert!(rows(&mut cursor).is_empty());
}

#[test]
fn ac_cs4_a_bound_table_replaced_by_a_tree_fails_with_different_schema() {
    const SCAN: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let store = numbers(3);
    let statement = {
        let read = store.read().unwrap();
        krummi_query::prepare(&read, SCAN).unwrap()
    };
    let bound = krummi_query::validate(&store.read().unwrap(), SCAN).unwrap();
    change(&store, |w| {
        w.delete_table("t").unwrap();
        w.open_tree_with("t", krummi::OpenMode::CreateNew).unwrap();
    });
    let read = store.read().unwrap();
    let error = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    let error = krummi_query::prepare(&read, &bound).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    // Unbound, the name is opened as it is: a tree is not a table.
    let error = krummi_query::prepare(&read, SCAN).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentTreeType);
}

#[test]
fn ac_cs4_an_implicit_projection_pins_every_column_it_returns() {
    const SCAN: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let store = numbers(3);
    let statement = {
        let read = store.read().unwrap();
        krummi_query::prepare(&read, SCAN).unwrap()
    };
    let bound = krummi_query::validate(&store.read().unwrap(), SCAN).unwrap();
    // Every column the scan returns is pinned, with its identity.
    let doc: serde_json::Value = serde_json::from_str(&bound).unwrap();
    let pinned = doc["bind"]["columns"].as_object().unwrap();
    assert_eq!(pinned.len(), 3, "{bound}");
    change(&store, |w| {
        let table = w.open_table("t").unwrap();
        w.drop_column(&table, "n").unwrap();
        w.add_column(&table, &Column::new("n", ColumnType::String))
            .unwrap();
    });
    let read = store.read().unwrap();
    let error = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    let error = krummi_query::prepare(&read, &bound).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
}

#[test]
fn ac_cs4_a_column_added_after_an_implicit_projection_is_bound_again_and_returned() {
    const SCAN: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let store = numbers(3);
    let statement = {
        let read = store.read().unwrap();
        krummi_query::prepare(&read, SCAN).unwrap()
    };
    let bound = krummi_query::validate(&store.read().unwrap(), SCAN).unwrap();
    change(&store, |w| {
        let table = w.open_table("t").unwrap();
        w.add_column(&table, &Column::new("extra", ColumnType::Bool))
            .unwrap();
    });
    let read = store.read().unwrap();
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(cursor.columns().len(), 4);
    assert_eq!(rows(&mut cursor).len(), 3);
    let again = krummi_query::prepare(&read, &bound).unwrap();
    assert_eq!(again.columns().len(), 4);
}

#[test]
fn ac_cs5_an_older_snapshot_runs_an_implicit_projection_after_a_newer_one_bound_it_again() {
    const SCAN: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let store = numbers(1);
    let old = store.read().unwrap();
    let statement = krummi_query::prepare(&old, SCAN).unwrap();
    let args = statement.args();
    let columns = |read: &krummi::ReadTransaction<'_>| {
        let mut cursor = statement
            .execute(read, &args, &ExecuteOptions::default())
            .unwrap();
        let n = cursor.columns().len();
        assert_eq!(rows(&mut cursor).len(), 1);
        n
    };
    assert_eq!(columns(&old), 3);
    change(&store, |w| {
        let table = w.open_table("t").unwrap();
        w.add_column(&table, &Column::new("extra", ColumnType::Bool))
            .unwrap();
    });
    let new = store.read().unwrap();
    assert_eq!(columns(&new), 4);
    // Validity depends only on what the executing transaction sees (CS5): the old snapshot still runs it.
    assert_eq!(columns(&old), 3);
    assert_eq!(columns(&new), 4);
}
