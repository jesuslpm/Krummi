//! AC-CU15 and the planner's part of AC-CS1 (CU21 of the single-table queries PRD): the planner considers the primary
//! key, the indexes, their entries alone, the union of an `or`, the intersection of an `and` and the full scan, avoids a
//! sort when a path gives the order, chooses the primary key for an equality on all of it with and without statistics,
//! and every alternative gives an admissible result.

mod support;

use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, ElementKey, IndexDefinition, IndexElements, IndexKey, IndexMode, Schema, Store,
    StoreOptions, TableMode,
};
use krummi_query::{ExecuteOptions, Statement};
use support::{rows, s};

/// A store with `p (id i64 key, a i32, b i32, t string)`, indexes on `a` (with `t` included) and on `b`, and 2,000
/// rows: `a` is `id % 50`, `b` is `id % 7`, `t` is null for every 11th row.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
            Column::new("t", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..2_000i64 {
        let t = if id % 11 == 0 {
            Value::Null
        } else {
            s(&format!("t{}", id % 13))
        };
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("a", Value::I32((id % 50) as i32)),
                    ("b", Value::I32((id % 7) as i32)),
                    ("t", t),
                ],
            )
            .unwrap();
    }
    let ix_a = IndexDefinition::new("ix_a", vec![IndexKey::new("a")]).with_included(&["t"]);
    write
        .create_index(&table, &ix_a, IndexMode::CreateNew)
        .unwrap();
    let ix_b = IndexDefinition::new("ix_b", vec![IndexKey::new("b")]);
    write
        .create_index(&table, &ix_b, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    store
}

fn query(params: &str, root: &str) -> String {
    format!(r#"{{"krummi":"query/1","table":"p","params":[{params}],"root":{root}}}"#)
}

/// The descriptions of what the planner considered for `args`, and the chosen one.
fn considered(
    store: &Store,
    statement: &Statement,
    args: &krummi_query::Args,
) -> (Vec<String>, String) {
    let read = store.read().unwrap();
    let all = statement.considered(&read, args).unwrap();
    let chosen = all.iter().find(|c| c.chosen).unwrap().description.clone();
    (all.into_iter().map(|c| c.description).collect(), chosen)
}

/// Every alternative's rows equal the full scan's, as multisets, or as sequences when `ordered`.
fn every_alternative_agrees(
    store: &Store,
    statement: &Statement,
    args: &krummi_query::Args,
    ordered: bool,
) -> usize {
    let read = store.read().unwrap();
    let n = statement.considered(&read, args).unwrap().len();
    let run = |i: usize| {
        let mut cursor = statement
            .execute_alternative(&read, args, &ExecuteOptions::default(), i)
            .unwrap();
        let mut got = rows(&mut cursor);
        if !ordered {
            got.sort_by_key(|r| format!("{r:?}"));
        }
        got
    };
    let reference = run(0);
    for i in 1..n {
        assert_eq!(run(i), reference, "alternative {i}");
    }
    reference.len()
}

#[test]
fn ac_cu15_an_equality_on_the_whole_primary_key_reads_by_it_with_and_without_statistics() {
    let store = store();
    let doc = query(
        r#"{"type":"i64"}"#,
        r#"{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}"#,
    );
    for analyzed in [false, true] {
        if analyzed {
            store.analyze("p", None).unwrap();
        }
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        args.set(0, Value::I64(42)).unwrap();
        drop(read);
        let (_, chosen) = considered(&store, &statement, &args);
        assert_eq!(chosen, "primary key");
        assert_eq!(
            every_alternative_agrees(&store, &statement, &args, false),
            1
        );
    }
}

#[test]
fn ac_cu15_the_planner_considers_indexes_entries_unions_intersections_and_the_full_scan() {
    let store = store();
    let read = store.read().unwrap();
    // An equality on an index, projecting what its entries hold: the entries alone.
    let covered = krummi_query::prepare(
        &read,
        query(
            r#"{"type":"i32"}"#,
            r#"{"op":"project","columns":["id","t"],"input":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
        ),
    )
    .unwrap();
    // Two equalities on two indexes: each index and their intersection.
    let both = krummi_query::prepare(
        &read,
        query(
            r#"{"type":"i32"},{"type":"i64"}"#,
            r#"{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}"#,
        ),
    )
    .unwrap();
    // An `or` of two indexes: their union.
    let either = krummi_query::prepare(
        &read,
        query(
            r#"{"type":"i32"},{"type":"i32"}"#,
            r#"{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"lt","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}"#,
        ),
    )
    .unwrap();
    drop(read);
    let mut args = covered.args();
    args.set(0, Value::I32(7)).unwrap();
    let (all, chosen) = considered(&store, &covered, &args);
    assert!(all.contains(&"full scan".to_owned()), "{all:?}");
    assert!(all.contains(&"index ix_a entries".to_owned()), "{all:?}");
    assert_eq!(chosen, "index ix_a entries");
    assert_eq!(every_alternative_agrees(&store, &covered, &args, false), 40);

    let mut args = both.args();
    args.set(0, Value::I32(7)).unwrap();
    args.set(1, Value::I64(3)).unwrap();
    let (all, _) = considered(&store, &both, &args);
    for path in [
        "index ix_a",
        "index ix_b",
        "intersection of index ix_a and index ix_b",
    ] {
        assert!(all.contains(&path.to_owned()), "{path}: {all:?}");
    }
    // Rows with id % 50 = 7 and id % 7 = 3: id = 157, 507, 857, ...
    assert_eq!(every_alternative_agrees(&store, &both, &args, false), 6);

    let mut args = either.args();
    args.set(0, Value::I32(7)).unwrap();
    args.set(1, Value::I32(1)).unwrap();
    let (all, _) = considered(&store, &either, &args);
    assert!(
        all.contains(&"union of index ix_a, index ix_b".to_owned()),
        "{all:?}"
    );
    let expected = (0..2_000).filter(|id| id % 50 == 7 || id % 7 < 1).count();
    assert_eq!(
        every_alternative_agrees(&store, &either, &args, false),
        expected
    );
}

#[test]
fn ac_cu15_an_order_that_an_index_gives_needs_no_sort() {
    let store = store();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        query(
            r#"{"type":"u64"}"#,
            r#"{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"a"},{"col":"id"}],"input":{"op":"scan"}}}"#,
        ),
    )
    .unwrap();
    drop(read);
    let mut args = statement.args();
    args.set(0, Value::U64(5)).unwrap();
    let read = store.read().unwrap();
    let all = statement.considered(&read, &args).unwrap();
    let index = all
        .iter()
        .find(|c| c.description == "index ix_a (all)")
        .unwrap();
    assert!(index.ordered && index.chosen, "{all:?}");
    let full = all.iter().find(|c| c.description == "full scan").unwrap();
    assert!(!full.ordered);
    drop(read);
    assert_eq!(every_alternative_agrees(&store, &statement, &args, true), 5);
}

#[test]
fn ac_cu15_a_long_text_on_an_indexed_column_gives_the_same_rows_with_every_path() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("t", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    // The rows' texts fit an index entry; the parameter's 4,096 bytes do not fit a bound (IX9).
    let long = "x".repeat(4_096);
    for (id, t) in [
        (1, "x".repeat(1_000)),
        (2, "x".repeat(2_000)),
        (3, "y".to_owned()),
        (4, "x".to_owned()),
    ] {
        write
            .insert_row(&table, &[("id", Value::I64(id)), ("t", s(&t))])
            .unwrap();
    }
    let ix = IndexDefinition::new("ix_t", vec![IndexKey::new("t")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    for op in ["eq", "lt", "le", "gt", "ge"] {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(
            &read,
            query(
                r#"{"type":"string"}"#,
                &format!(
                    r#"{{"op":"filter","predicate":{{"op":"{op}","col":"t","value":{{"param":0}}}},"input":{{"op":"scan"}}}}"#
                ),
            ),
        )
        .unwrap();
        drop(read);
        let mut args = statement.args();
        args.set(0, s(&long)).unwrap();
        let n = every_alternative_agrees(&store, &statement, &args, false);
        let expected = match op {
            "eq" => 0,
            "lt" | "le" => 3,
            _ => 1,
        };
        assert_eq!(n, expected, "{op}");
    }
}

/// CU16: the rows examined are the rows and the index entries an execution decodes, so a path through an index that
/// does not cover the query counts each entry and its row; one that covers it, each entry.
#[test]
fn ac_cu12_a_path_through_an_index_counts_its_entries_and_their_rows() {
    let store = store();
    let read = store.read().unwrap();
    let by_b = query(
        r#"{"type":"i32"}"#,
        r#"{"op":"filter","predicate":{"op":"eq","col":"b","value":{"param":0}},"input":{"op":"scan"}}"#,
    );
    let statement = krummi_query::prepare(&read, &by_b).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    let matching = (0..2_000).filter(|id| id % 7 == 3).count() as u64;
    let (all, _) = considered(&store, &statement, &args);
    let at = all
        .iter()
        .position(|d| d == "index ix_b")
        .unwrap_or_else(|| panic!("{all:?}"));
    let limited = |rows| ExecuteOptions {
        limits: krummi::query::ExecutionLimits {
            rows_examined: Some(rows),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = statement
        .execute_alternative(&read, &args, &limited(2 * matching), at)
        .unwrap();
    assert_eq!(rows(&mut cursor).len() as u64, matching);
    assert_eq!(cursor.rows_examined(), 2 * matching);
    let mut cursor = statement
        .execute_alternative(&read, &args, &limited(2 * matching - 1), at)
        .unwrap();
    let error = loop {
        match cursor.next() {
            Ok(None) => panic!("the budget passes"),
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(error.kind(), krummi::ErrorKind::LimitExceeded);
    // Covered by its entries alone (`t` is included in `ix_a`): one per entry.
    let by_a = query(
        r#"{"type":"i32"}"#,
        r#"{"op":"project","columns":["id","t"],"input":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
    );
    let statement = krummi_query::prepare(&read, &by_a).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(3)).unwrap();
    let (all, _) = considered(&store, &statement, &args);
    let at = all
        .iter()
        .position(|d| d == "index ix_a entries")
        .unwrap_or_else(|| panic!("{all:?}"));
    let mut cursor = statement
        .execute_alternative(&read, &args, &ExecuteOptions::default(), at)
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 40);
    assert_eq!(cursor.rows_examined(), 40);
}

/// The position of the chosen path in what the planner considered for `args`, and the one an execution reads.
fn chosen_both_ways(
    store: &Store,
    statement: &Statement,
    args: &krummi_query::Args,
) -> (Option<usize>, Option<usize>) {
    let read = store.read().unwrap();
    let considered = statement.considered(&read, args).unwrap();
    (
        considered.iter().position(|c| c.chosen),
        statement.chosen_position(&read, args).unwrap(),
    )
}

#[test]
fn an_equality_that_an_index_covers_reads_its_entries_unless_the_table_is_tiny() {
    // `ix_a` covers `id` and `a`; its entries and the full scan are the only candidates. An execution, which does not
    // estimate them, reads the entries past a few rows, and the full scan of a table of three rows, as the planner's
    // search does.
    let doc = query(
        r#"{"type":"i32"}"#,
        r#"{"op":"project","columns":["id","a"],"input":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
    );
    let big = store();
    let tiny = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = tiny.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..3i64 {
        let row = [("id", Value::I64(id)), ("a", Value::I32(id as i32 % 2))];
        write.insert_row(&table, &row).unwrap();
    }
    let ix_a = IndexDefinition::new("ix_a", vec![IndexKey::new("a")]);
    write
        .create_index(&table, &ix_a, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    for (store, expected, rows) in [(&big, "index ix_a entries", 40), (&tiny, "full scan", 2)] {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        drop(read);
        let mut args = statement.args();
        args.set(0, Value::I32(0)).unwrap();
        let (names, chosen) = considered(store, &statement, &args);
        assert_eq!(names, ["full scan", "index ix_a entries"]);
        assert_eq!(chosen, expected);
        let (searched, executed) = chosen_both_ways(store, &statement, &args);
        assert_eq!(executed, searched);
        assert_eq!(
            every_alternative_agrees(store, &statement, &args, false),
            rows
        );
    }
}

#[test]
fn an_equality_on_a_unique_index_reads_it_without_estimating() {
    // `email` has a unique index and `nick` the same values with one that is not unique. An equality on `email` gives
    // at most one row, so the planner reads its index without estimating any path (the costs the test hook shows stay
    // unknown); one on `nick` estimates them. A null `email` gives no row.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("email", ColumnType::String),
            Column::new("nick", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("u", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..1_000i64 {
        let name = s(&format!("u{id}@x"));
        let row = [
            ("id", Value::I64(id)),
            ("email", name.clone()),
            ("nick", name),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    let unique = IndexDefinition::new("ix_email", vec![IndexKey::new("email")]).unique();
    write
        .create_index(&table, &unique, IndexMode::CreateNew)
        .unwrap();
    let ix_nick = IndexDefinition::new("ix_nick", vec![IndexKey::new("nick")]);
    write
        .create_index(&table, &ix_nick, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    for (column, index, estimated) in [
        ("email", "index ix_email", false),
        ("nick", "index ix_nick", true),
    ] {
        let doc = format!(
            r#"{{"krummi":"query/1","table":"u","params":[{{"type":"string"}}],"root":{{"op":"filter","predicate":{{"op":"eq","col":"{column}","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
        );
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        args.set(0, s("u42@x")).unwrap();
        let considered = statement.considered(&read, &args).unwrap();
        drop(read);
        let chosen = considered.iter().find(|c| c.chosen).unwrap();
        assert_eq!(chosen.description, index);
        let scan = considered
            .iter()
            .find(|c| c.description == "full scan")
            .unwrap();
        assert_eq!(!scan.cost.is_nan(), estimated, "{column}: {considered:?}");
        let (searched, executed) = chosen_both_ways(&store, &statement, &args);
        assert_eq!(executed, searched);
        assert_eq!(
            every_alternative_agrees(&store, &statement, &args, false),
            1
        );
        args.set(0, Value::Null).unwrap();
        assert_eq!(
            every_alternative_agrees(&store, &statement, &args, false),
            0
        );
    }
}

#[test]
fn a_filter_on_an_included_column_reads_the_covering_index_whole() {
    // `t` is only included in `ix_a`, whose entries also hold `id`: they cover the query, so the planner reads all of
    // them and filters, as it does the full scan, because entries cost less to read than rows.
    let store = store();
    let doc = query(
        r#"{"type":"string"}"#,
        r#"{"op":"project","columns":["id","t"],"input":{"op":"filter","predicate":{"op":"eq","col":"t","value":{"param":0}},"input":{"op":"scan"}}}"#,
    );
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    drop(read);
    let mut args = statement.args();
    args.set(0, s("t5")).unwrap();
    let (names, chosen) = considered(&store, &statement, &args);
    assert_eq!(names, ["full scan", "index ix_a entries (all)"]);
    assert_eq!(chosen, "index ix_a entries (all)");
    let (searched, executed) = chosen_both_ways(&store, &statement, &args);
    assert_eq!(executed, searched);
    // 2,000 rows: `t` is `t5` for each `id % 13 == 5` whose `id % 11` is not 0.
    let expected = (0..2_000).filter(|id| id % 13 == 5 && id % 11 != 0).count();
    assert_eq!(
        every_alternative_agrees(&store, &statement, &args, false),
        expected
    );
}

/// Under a limit, two paths that read the same entries and filter them pay the same predicate: the one that fetches each
/// row as well does not pay less of it for costing more to read, so the covering index still wins.
#[test]
fn under_a_limit_a_path_that_fetches_rows_pays_the_same_predicate() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("t", ColumnType::I32),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..2_000i64 {
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 100) as i32)),
            ("t", Value::I32((id % 3) as i32)),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    let ix_a = IndexDefinition::new("ix_a", vec![IndexKey::new("a")]);
    write
        .create_index(&table, &ix_a, IndexMode::CreateNew)
        .unwrap();
    let cover = IndexDefinition::new("ix_a_cover", vec![IndexKey::new("a"), IndexKey::new("id")])
        .with_included(&["t"]);
    write
        .create_index(&table, &cover, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let doc = query(
        r#"{"type":"i32"},{"type":"i32"},{"type":"u64"}"#,
        r#"{"op":"project","columns":["id","t"],"input":{"op":"limit","count":{"param":2},"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"t","value":{"param":1}}]},"input":{"op":"scan"}}}}"#,
    );
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    drop(read);
    for limit in [1, 5, 100] {
        let mut args = statement.args();
        args.set(0, Value::I32(1)).unwrap();
        args.set(1, Value::I32(1)).unwrap();
        args.set(2, Value::U64(limit)).unwrap();
        let (names, chosen) = considered(&store, &statement, &args);
        assert!(names.contains(&"index ix_a".to_owned()), "{names:?}");
        assert_eq!(chosen, "index ix_a_cover entries", "limit {limit}");
    }
}

/// A store with the table `q (a i64, b i64 key, n i32, m i64)`, `a` 0 to 39 by `b` 0 to 39, `n` null for every 4th row
/// and `(a + b) % 10` otherwise, `m` their product, and four indexes on `n`, none holding `m`: `ix_n` ascending with
/// its nulls first, `ix_n_last` with them last, `ix_n_desc` descending and `ix_n_desc_last` descending with them last.
fn store_with_nulls() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("a", ColumnType::I64).not_null(),
            Column::new("b", ColumnType::I64).not_null(),
            Column::new("n", ColumnType::I32),
            Column::new("m", ColumnType::I64),
        ],
        &["a", "b"],
    );
    let table = write
        .open_table_with("q", TableMode::CreateNew(&schema))
        .unwrap();
    for a in 0..40i64 {
        for b in 0..40i64 {
            let n = if (a * 40 + b) % 4 == 0 {
                Value::Null
            } else {
                Value::I32(((a + b) % 10) as i32)
            };
            let row = [
                ("a", Value::I64(a)),
                ("b", Value::I64(b)),
                ("n", n),
                ("m", Value::I64(a * b)),
            ];
            write.insert_row(&table, &row).unwrap();
        }
    }
    for (name, key) in [
        ("ix_n", IndexKey::new("n")),
        ("ix_n_last", IndexKey::new("n").nulls_last()),
        ("ix_n_desc", IndexKey::new("n").descending()),
        (
            "ix_n_desc_last",
            IndexKey::new("n").descending().nulls_last(),
        ),
    ] {
        let index = IndexDefinition::new(name, vec![key]);
        write
            .create_index(&table, &index, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// The rows of `q` with `n` not null that `keep` keeps.
fn rows_of_q(keep: impl Fn(i64, i64, i64) -> bool) -> usize {
    (0..40i64)
        .flat_map(|a| (0..40i64).map(move |b| (a, b)))
        .filter(|(a, b)| (a * 40 + b) % 4 != 0 && keep(*a, *b, (a + b) % 10))
        .count()
}

#[test]
fn a_range_on_an_index_column_with_nulls_keeps_the_filter() {
    // On the unbounded side of a range an index of `n` holds its nulls, which only the filter leaves out; a bound beyond
    // every `i32` leaves the range unbounded on both sides. Every path through each of the four indexes gives the full
    // scan's rows.
    let store = store_with_nulls();
    let beyond = 3_000_000_000i64;
    for (op, value) in [("ge", 5), ("le", 5), ("le", beyond), ("ge", -beyond)] {
        let doc = format!(
            r#"{{"krummi":"query/1","table":"q","params":[{{"type":"i64"}}],"root":{{"op":"filter","predicate":{{"op":"{op}","col":"n","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
        );
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        drop(read);
        let mut args = statement.args();
        args.set(0, Value::I64(value)).unwrap();
        let (names, _) = considered(&store, &statement, &args);
        // Their entries lack `m`: each path reads the rows.
        for index in ["ix_n", "ix_n_last", "ix_n_desc", "ix_n_desc_last"] {
            assert!(names.contains(&format!("index {index}")), "{names:?}");
        }
        let expected = rows_of_q(|_, _, n| if op == "ge" { n >= value } else { n <= value });
        assert_eq!(
            every_alternative_agrees(&store, &statement, &args, false),
            expected
        );
    }
}

#[test]
fn lists_past_the_planners_prefix_limit_keep_the_filter() {
    // Two lists of 1,000 values on the primary key `(a, b)` would make a million prefixes, past the planner's limit,
    // so the prefix stops after `a` and the filter applies the list of `b`.
    let store = store_with_nulls();
    let doc = r#"{"krummi":"query/1","table":"q","params":[{"type":"list","element":{"type":"i64"}},{"type":"list","element":{"type":"i64"}}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"in","col":"a","values":{"param":0}},{"op":"in","col":"b","values":{"param":1}}]},"input":{"op":"scan"}}}"#;
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    drop(read);
    let mut args = statement.args();
    args.set_list(0, Some((0..1_000).map(Value::I64).collect()))
        .unwrap();
    let b: Vec<Value<'_>> = [3, 7]
        .into_iter()
        .chain(1_000..1_998)
        .map(Value::I64)
        .collect();
    args.set_list(1, Some(b)).unwrap();
    let (searched, executed) = chosen_both_ways(&store, &statement, &args);
    assert_eq!(executed, searched);
    // Every row whose `b` is 3 or 7, nulls of `n` included: 40 values of `a` by two of `b`.
    assert_eq!(
        every_alternative_agrees(&store, &statement, &args, false),
        80
    );
}

/// In a table of few rows the planner does not look at whether an index that does not cover the query follows its order,
/// and leaves it near 10 % of the rows, where its fetches cost as much as reading and filtering every row; one that
/// covers it, or the rows of a limit, do not.
#[test]
fn an_index_of_a_small_table_is_read_up_to_about_ten_per_cent_of_the_rows() {
    const ROWS: i64 = 10_000;
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::I64).not_null(),
            Column::new("w", ColumnType::I64).not_null(),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..ROWS {
        // `v` is a permutation of `id`.
        let row = [
            ("id", Value::I64(id)),
            ("v", Value::I64((id * 7_919) % ROWS)),
            ("w", Value::I64(id % 3)),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    let ix = IndexDefinition::new("ix_v", vec![IndexKey::new("v")]);
    write.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let chosen = |params: &str, root: &str, below: i64, more: &[Value<'static>]| {
        let doc = format!(
            r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i64"}}{params}],"root":{root}}}"#
        );
        let statement = krummi_query::prepare(&read, doc).unwrap();
        let mut args = statement.args();
        args.set(0, Value::I64(below)).unwrap();
        for (at, value) in more.iter().enumerate() {
            args.set(at + 1, value.clone()).unwrap();
        }
        let considered = statement.considered(&read, &args).unwrap();
        let chosen = considered.into_iter().find(|c| c.chosen).unwrap();
        chosen.description
    };
    let filter = r#"{"op":"filter","predicate":{"op":"lt","col":"v","value":{"param":0}},"input":{"op":"scan"}}"#;
    let percent = |p: i64| ROWS * p / 100;
    for (p, path) in [
        (1, "index ix_v"),
        (5, "index ix_v"),
        (8, "index ix_v"),
        (12, "full scan"),
        (20, "full scan"),
        (30, "full scan"),
    ] {
        assert_eq!(chosen("", filter, percent(p), &[]), path, "{p} %");
    }
    // Covered by the entries: it costs less than the table whatever it keeps.
    let covered = format!(r#"{{"op":"project","columns":["v","id"],"input":{filter}}}"#);
    for p in [1, 10, 30, 90] {
        let path = chosen("", &covered, percent(p), &[]);
        assert_eq!(path, "index ix_v entries", "{p} %");
    }
    // The rows of a limit, with another condition that the index does not hold.
    let limited = r#"{"op":"limit","count":{"param":2},"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"lt","col":"v","value":{"param":0}},{"op":"eq","col":"w","value":{"param":1}}]},"input":{"op":"scan"}}}"#;
    let params = r#",{"type":"i64"},{"type":"u64"}"#;
    let more = [Value::I64(1), Value::U64(1_000)];
    assert_eq!(chosen(params, limited, percent(2), &more), "index ix_v");
}

/// The path the planner chooses for an execution.
fn chosen_path(
    statement: &krummi_query::Statement,
    tx: &dyn krummi::query::QueryTx,
    args: &krummi_query::Args,
) -> String {
    let considered = statement.considered(tx, args).unwrap();
    let chosen = considered.into_iter().find(|c| c.chosen).unwrap();
    chosen.description
}

/// Between about 4 % and nearly half of the rows, an index that does not cover the query is read as far as the entries at
/// both ends of its interval tell how its rows follow one another in the table: together, going one way each far from the
/// one before, or apart; and as the leaves they reach tell how large the rows are (S1, S3 of queries-planner-io). In a
/// read and in a write, and for a list of values, whose entries are told apart from one value to the next.
fn check_the_order_of_the_indexes(text: usize) {
    use krummi::query::QueryTx;
    const ROWS: i64 = 20_000;
    const GROUPS: i64 = 500;
    let half = |id: i64| match id - ROWS * 2 / 5 {
        at if (0..ROWS / 10).contains(&at) => ROWS * 2 / 5 + at * 7_919 % (ROWS / 10),
        _ => id,
    };
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("seq", ColumnType::I64).not_null(),
            Column::new("desc", ColumnType::I64).not_null(),
            Column::new("rnd", ColumnType::I64).not_null(),
            Column::new("grp", ColumnType::I64).not_null(),
            Column::new("half", ColumnType::I64).not_null(),
            Column::new("block", ColumnType::I64).not_null(),
            Column::new("text", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for column in ["seq", "desc", "rnd", "grp", "half", "block"] {
        let index = IndexDefinition::new(format!("ix_{column}"), vec![IndexKey::new(column)]);
        write
            .create_index(&t, &index, IndexMode::CreateNew)
            .unwrap();
    }
    let text = "x".repeat(text);
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("seq", Value::I64(id)),
            // The table backwards, in pairs of rows swapped: almost in order.
            ("desc", Value::I64(ROWS - 1 - (id ^ 1))),
            ("rnd", Value::I64(id * 7_919 % ROWS)),
            // The entries of a group are in the order of the table, each far from the one before.
            ("grp", Value::I64(id % GROUPS * (ROWS / GROUPS))),
            // In the order of the table but for the 10 % before the middle, as the date of a change of rows of which
            // only the last ones change.
            ("half", Value::I64(half(id))),
            ("block", Value::I64(id / 40)),
            ("text", Value::String(text.as_str().into())),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let write = store.write().unwrap();
    let chosen = |tx: &dyn QueryTx, column: &str, op: &str, value: i64| {
        let doc = format!(
            r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i64"}}],"root":{{"op":"filter","predicate":{{"op":"{op}","col":"{column}","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
        );
        let statement = krummi_query::prepare(tx, doc).unwrap();
        let mut args = statement.args();
        args.set(0, Value::I64(value)).unwrap();
        chosen_path(&statement, tx, &args)
    };
    for tx in [&read as &dyn QueryTx, &write] {
        // Where each index stops paying, as the costs of the planner put it, against a full scan that filters every
        // row: together, about 46 % of the rows; going one way, about 11 % of small rows and 37 % when two fit in a
        // leaf; apart, about 5.6 % and 20 to 30 % (an estimate apart at each end).
        let large = text.len() > 1_000;
        let pays_up_to = |column: &str| match (column, large) {
            ("seq" | "desc", _) => 46,
            ("grp", false) => 10,
            ("grp", true) => 37,
            (_, false) => 5,
            (_, true) => 17,
        };
        for column in ["seq", "desc", "rnd", "grp"] {
            let index = format!("ix_{column}");
            for percent in [2, 5, 10, 17, 45, 55] {
                let path = if percent <= pays_up_to(column) {
                    format!("index {index}")
                } else {
                    "full scan".into()
                };
                let limit = ROWS * percent / 100;
                let what = format!("{} bytes, {column}, {percent} %", text.len());
                assert_eq!(chosen(tx, column, "lt", limit), path, "{what}");
                assert_eq!(
                    chosen(tx, column, "ge", ROWS - limit),
                    path,
                    "{what}, the end"
                );
            }
        }
        // Both ends count: with the disorder at one of them, the index is not in order.
        let between = |from: i64, to: i64| {
            let doc = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"},{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"ge","col":"half","value":{"param":0}},{"op":"lt","col":"half","value":{"param":1}}]},"input":{"op":"scan"}}}"#;
            let statement = krummi_query::prepare(tx, doc).unwrap();
            let mut args = statement.args();
            args.set(0, Value::I64(ROWS * from / 100)).unwrap();
            args.set(1, Value::I64(ROWS * to / 100)).unwrap();
            chosen_path(&statement, tx, &args)
        };
        assert_eq!(between(25, 40), "index ix_half");
        assert_eq!(between(10, 45), "full scan", "in disorder at the end");
        assert_eq!(between(45, 80), "full scan", "in disorder at the start");
        // Lists: 100 blocks of 40 rows together, 100 groups of 40 rows apart, and values of one row, whose entries tell
        // nothing.
        let listed = |column: &str, values: &mut dyn Iterator<Item = i64>| {
            let doc = format!(
                r#"{{"krummi":"query/1","table":"t","params":[{{"type":"list","element":{{"type":"i64"}}}}],"root":{{"op":"filter","predicate":{{"op":"in","col":"{column}","values":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
            );
            let statement = krummi_query::prepare(tx, doc).unwrap();
            let mut args = statement.args();
            let values = values.map(Value::I64).collect();
            args.set_list(0, Some(values)).unwrap();
            chosen_path(&statement, tx, &args)
        };
        let blocks = listed("block", &mut (0..100).map(|b| b * 5));
        assert_eq!(blocks, "index ix_block");
        // 20 % of the rows, groups that go one way.
        let groups = listed("grp", &mut (0..100).map(|g| g * 5 * (ROWS / GROUPS)));
        assert_eq!(groups, if large { "index ix_grp" } else { "full scan" });
        let rows = listed("seq", &mut (0..900).map(|id| id * 20));
        assert_eq!(rows, "index ix_seq");
    }
}

#[test]
fn an_index_in_the_order_of_the_table_is_read_up_to_nearly_half_of_the_rows() {
    check_the_order_of_the_indexes(10);
}

/// Also when only two rows fit in a page, so that those in order change of page every other one.
#[test]
fn an_index_in_the_order_of_a_table_of_large_rows_is_read_up_to_nearly_half_of_them() {
    check_the_order_of_the_indexes(3_500);
}

/// A multi-entry index (TJ16), whose entries are one per distinct element and none for a row without elements, is not
/// an alternative of the planner until it reads one (TJ17): an equality on its ordinary column reads the table, and
/// gives each row once.
#[test]
fn a_multi_entry_index_is_not_a_path_of_the_planner_yet() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    let elements = IndexElements::new(
        "doc",
        vec![JsonStep::Name("tags".into())],
        vec![ElementKey::new(Vec::new(), JsonRead::I64)],
    );
    let multi = IndexDefinition::new("mx", vec![IndexKey::new("a")]).with_elements(elements);
    write
        .create_index(&table, &multi, IndexMode::CreateNew)
        .unwrap();
    for id in 0..200_i64 {
        let doc = if id % 3 == 0 {
            r#"{"tags":[]}"#
        } else {
            r#"{"tags":[1,2,3]}"#
        };
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 4) as i32)),
            ("doc", Value::Json(Json::new(doc))),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        query(
            r#"{"type":"i32"}"#,
            r#"{"op":"sort","keys":[{"col":"a"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
        ),
    )
    .unwrap();
    drop(read);
    let mut args = statement.args();
    args.set(0, Value::I32(1)).unwrap();
    let (all, _) = considered(&store, &statement, &args);
    assert!(all.iter().all(|c| !c.contains("mx")), "{all:?}");
    assert_eq!(
        every_alternative_agrees(&store, &statement, &args, true),
        50
    );
}

/// The full scan pays for evaluating the predicate on every row it reads, which a path whose interval holds exactly the
/// rows does not (R1 of the vector query performance analysis): an equality that keeps a tenth of a table of wide rows,
/// whose entries lead to rows each one or two leaves after the one before, reads the index, as W38 does.
#[test]
fn a_full_scan_pays_for_filtering_every_row() {
    const ROWS: i64 = 20_000;
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("cat", ColumnType::I64).not_null(),
            Column::new("text", ColumnType::String),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let text = "x".repeat(500);
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("cat", Value::I64(id % 10)),
            ("text", Value::String(text.as_str().into())),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    let ix = IndexDefinition::new("ix_cat", vec![IndexKey::new("cat")]);
    write.create_index(&t, &ix, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let doc = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"cat","value":{"param":0}},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I64(3)).unwrap();
    let considered = statement.considered(&read, &args).unwrap();
    let chosen = considered.iter().find(|c| c.chosen).unwrap();
    assert_eq!(chosen.description, "index ix_cat", "{considered:?}");
    assert!(!chosen.filtered);
    let scan = considered
        .iter()
        .find(|c| c.description == "full scan")
        .unwrap();
    assert!(scan.filtered);
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let mut count = 0;
    while cursor.next().unwrap().is_some() {
        count += 1;
    }
    assert_eq!(count, ROWS / 10);
}
