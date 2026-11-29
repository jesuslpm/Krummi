//! The ranges that need no filter (step 3 of the query overhead work, `odd/done/queries/queries-overhead.md`, S4): a keyed path
//! that consumes every leaf of the predicate reads its rows without filtering them again when the key's elements order
//! and equal exactly as the filter compares the values. For each such type, the integers of every width, the temporal
//! types and `ulid`, as a primary key and as an index key without nulls, every comparison with parameters inside and
//! outside the type, of another width and null, and an `in` list, gives with every path the rows of the full scan,
//! which always filters.

mod support;

use krummi::ids::Ulid;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::{ExecuteOptions, Statement};
use support::rows;

/// A type of the test: the column's type, the values its rows hold, in order, and the parameters its comparisons
/// take, each with its document type.
struct Case {
    ty: ColumnType,
    values: Vec<Value<'static>>,
    params: Vec<(&'static str, Value<'static>)>,
}

fn ulid(byte: u8) -> Value<'static> {
    Value::Ulid(Ulid([byte; 16]))
}

fn cases() -> Vec<Case> {
    let i = |v: i64| ("i64", Value::I64(v));
    let u = |v: u64| ("u64", Value::U64(v));
    let integers =
        |ty: ColumnType,
         values: Vec<Value<'static>>,
         params: Vec<(&'static str, Value<'static>)>| Case { ty, values, params };
    vec![
        integers(
            ColumnType::I8,
            [-128, -1, 0, 1, 127].map(Value::I8).to_vec(),
            vec![
                i(-200),
                i(-128),
                i(-1),
                i(0),
                i(5),
                i(127),
                i(200),
                ("i8", Value::I8(1)),
            ],
        ),
        integers(
            ColumnType::I16,
            [i16::MIN, -1, 0, 1, i16::MAX].map(Value::I16).to_vec(),
            vec![
                i(-40_000),
                i(i16::MIN.into()),
                i(0),
                i(i16::MAX.into()),
                i(40_000),
            ],
        ),
        integers(
            ColumnType::I32,
            [i32::MIN, -1, 0, 1, i32::MAX].map(Value::I32).to_vec(),
            vec![
                i(-3_000_000_000),
                i(i32::MIN.into()),
                i(0),
                i(i32::MAX.into()),
                i(3_000_000_000),
            ],
        ),
        integers(
            ColumnType::I64,
            [i64::MIN, -1, 0, 1, i64::MAX].map(Value::I64).to_vec(),
            vec![i(i64::MIN), i(-1), i(0), i(i64::MAX), u(u64::MAX)],
        ),
        integers(
            ColumnType::U8,
            [0, 1, 255].map(Value::U8).to_vec(),
            vec![i(-1), i(0), i(255), i(256), u(u64::MAX)],
        ),
        integers(
            ColumnType::U16,
            [0, 1, u16::MAX].map(Value::U16).to_vec(),
            vec![i(-1), i(0), i(u16::MAX.into()), i(70_000)],
        ),
        integers(
            ColumnType::U32,
            [0, 1, u32::MAX].map(Value::U32).to_vec(),
            vec![i(-1), i(0), i(u32::MAX.into()), i(5_000_000_000)],
        ),
        integers(
            ColumnType::U64,
            [0, 1, u64::MAX].map(Value::U64).to_vec(),
            vec![i(-1), i(0), u(1), u(u64::MAX), i(i64::MAX)],
        ),
        Case {
            ty: ColumnType::Date,
            values: [-1_000, 0, 1_000].map(Value::Date).to_vec(),
            params: [-2_000, 0, 1_000, 2_000]
                .map(|d| ("date", Value::Date(d)))
                .to_vec(),
        },
        Case {
            ty: ColumnType::Time,
            values: [0, 1, 86_399_999_999].map(Value::Time).to_vec(),
            params: [0, 1, 86_399_999_999]
                .map(|t| ("time", Value::Time(t)))
                .to_vec(),
        },
        Case {
            ty: ColumnType::Timestamp,
            values: [-5, 0, 5].map(Value::Timestamp).to_vec(),
            params: [-10, -5, 0, 7]
                .map(|t| ("timestamp", Value::Timestamp(t)))
                .to_vec(),
        },
        Case {
            ty: ColumnType::Duration,
            values: [-5, 0, 5].map(Value::Duration).to_vec(),
            params: [-10, 0, 5, 9]
                .map(|d| ("duration", Value::Duration(d)))
                .to_vec(),
        },
        Case {
            ty: ColumnType::Ulid,
            values: [0, 7, 255].map(ulid).to_vec(),
            params: [0, 6, 7, 255].map(|b| ("ulid", ulid(b))).to_vec(),
        },
    ]
}

/// A store with the table `x (k key, v, id i64)` of `case`'s type, `k` and `v` each value of `case` in turn, and an
/// index on `v`, which takes no nulls.
fn store(case: &Case) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("k", case.ty).not_null(),
            Column::new("v", case.ty).not_null(),
            Column::new("id", ColumnType::I64).not_null(),
        ],
        &["k"],
    );
    let table = write
        .open_table_with("x", TableMode::CreateNew(&schema))
        .unwrap();
    for (id, value) in case.values.iter().enumerate() {
        let row = [
            ("k", value.clone()),
            ("v", value.clone()),
            ("id", Value::I64(id as i64)),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    let ix_v = IndexDefinition::new("ix_v", vec![IndexKey::new("v")]);
    write
        .create_index(&table, &ix_v, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    store
}

/// The rows of every path the planner considers for `statement` with `args`, which must all equal those of the full
/// scan, the first path, which filters; and how many of the others read without the filter. There is at least one
/// other path.
fn every_path_agrees(
    store: &Store,
    statement: &Statement,
    args: &krummi_query::Args,
    doc: &str,
) -> usize {
    let read = store.read().unwrap();
    let considered = statement.considered(&read, args).unwrap();
    assert_eq!(considered[0].description, "full scan", "{doc}");
    assert!(considered[0].filtered, "{doc}");
    assert!(considered.len() > 1, "a keyed path for {doc}");
    let run = |i: usize| {
        let mut cursor = statement
            .execute_alternative(&read, args, &ExecuteOptions::default(), i)
            .unwrap();
        let mut got = rows(&mut cursor);
        got.sort_by_key(|r| format!("{r:?}"));
        got
    };
    let reference = run(0);
    for (i, c) in considered.iter().enumerate().skip(1) {
        assert_eq!(run(i), reference, "path {i} ({}) of {doc}", c.description);
    }
    considered.iter().filter(|c| !c.filtered).count()
}

fn prepare(store: &Store, doc: &str) -> Statement {
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"))
}

#[test]
fn every_exact_type_gives_the_full_scans_rows_without_the_filter() {
    for case in cases() {
        let store = store(&case);
        // The paths of the type's statements that read without the filter.
        let mut unfiltered = 0;
        for col in ["k", "v"] {
            for op in ["eq", "ge", "gt", "le", "lt"] {
                for (ty, value) in &case.params {
                    let doc = format!(
                        r#"{{"krummi":"query/1","table":"x","params":[{{"type":"{ty}"}}],"root":{{"op":"filter","predicate":{{"op":"{op}","col":"{col}","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
                    );
                    let statement = prepare(&store, &doc);
                    for value in [value.clone(), Value::Null] {
                        let mut args = statement.args();
                        args.set(0, value).unwrap();
                        unfiltered += every_path_agrees(&store, &statement, &args, &doc);
                    }
                }
            }
            // An `in` list of every parameter of the type's document type, and a null list.
            let ty = case.params[0].0;
            let doc = format!(
                r#"{{"krummi":"query/1","table":"x","params":[{{"type":"list","element":{{"type":"{ty}"}}}}],"root":{{"op":"filter","predicate":{{"op":"in","col":"{col}","values":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
            );
            let statement = prepare(&store, &doc);
            let list: Vec<Value<'_>> = (case.params.iter())
                .filter(|(t, _)| *t == ty)
                .map(|(_, v)| v.clone())
                .collect();
            for list in [Some(list), None] {
                let mut args = statement.args();
                args.set_list(0, list).unwrap();
                unfiltered += every_path_agrees(&store, &statement, &args, &doc);
            }
        }
        drop(store);
        assert!(unfiltered > 0, "a path of {:?} without the filter", case.ty);
    }
}
