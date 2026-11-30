//! The typed reads of the rows of a query (`docs/prd/krummi/queries/queries-typed-rows.prd.md`): AC-LT1 to AC-LT4 and
//! AC-LT7 on the rows of a cursor, by position. The rows bound to a projection are tested in `krummi`'s
//! `table_projections`, and the lifetime of a typed value in `ui/`.

mod support;

use std::borrow::Cow;

use krummi::query::ExecutionLimits;
use krummi::table::json::Json;
use krummi::table::value::{ColumnType, Decimal, UuidOrder, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, ColumnRead, Error, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema,
    Store, StoreOptions, TableMode,
};
use krummi_query::{
    Bytes, Cursor, Date, Duration, ExecuteOptions, JsonDocument, Row, Statement, Text, TextBytes,
    Time, Timestamp, Ulid, Uuid, Vector,
};

/// The value of the column at `at` of `row`, of type `ty`, read by position as `Option<T>`, with `T` the type that
/// reads `ty`, as a [`Value`]; [`Value::Null`] for a null. Reading it as `T` gives the same value, or fails with the
/// misuse of a null (LT3, LT4).
fn typed<'c>(row: &Row<'c, '_>, at: usize, ty: ColumnType) -> Value<'c> {
    macro_rules! get {
        ($read:ty, $variant:ident) => {{
            let value = row.get::<Option<$read>>(at).unwrap();
            match row.get::<$read>(at) {
                Ok(read) => assert_eq!(Some(read), value, "position {at} as T"),
                Err(error) => {
                    assert!(value.is_none(), "position {at}: {error}");
                    assert!(matches!(column_read(error), ColumnRead::Null { .. }));
                }
            }
            value.map(Value::$variant)
        }};
    }
    match ty {
        ColumnType::Bool => get!(bool, Bool),
        ColumnType::I8 => get!(i8, I8),
        ColumnType::I16 => get!(i16, I16),
        ColumnType::I32 => get!(i32, I32),
        ColumnType::I64 => get!(i64, I64),
        ColumnType::U8 => get!(u8, U8),
        ColumnType::U16 => get!(u16, U16),
        ColumnType::U32 => get!(u32, U32),
        ColumnType::U64 => get!(u64, U64),
        ColumnType::F32 => get!(f32, F32),
        ColumnType::F64 => get!(f64, F64),
        ColumnType::Decimal { .. } => get!(Decimal, Decimal),
        ColumnType::String => get!(Text, String),
        ColumnType::Bytes => get!(Bytes, Bytes),
        ColumnType::Date => get!(Date, Date),
        ColumnType::Time => get!(Time, Time),
        ColumnType::Timestamp => get!(Timestamp, Timestamp),
        ColumnType::Duration => get!(Duration, Duration),
        ColumnType::Uuid(_) => get!(Uuid, Uuid),
        ColumnType::Ulid => get!(Ulid, Ulid),
        ColumnType::Vector(_) => get!(Vector, Vector),
        ColumnType::Json => get!(JsonDocument, Json),
    }
    .unwrap_or(Value::Null)
}

/// The text, bytes or vector a value borrows, if it borrows one.
fn borrowed<'v>(value: &'v Value<'_>) -> Option<&'v [u8]> {
    match value {
        Value::String(Cow::Borrowed(text)) => Some(text.as_bytes()),
        Value::Bytes(Cow::Borrowed(bytes)) | Value::Vector(Cow::Borrowed(bytes)) => Some(bytes),
        _ => None,
    }
}

/// The data of a typed read that failed, which must be of the class misuse (LT4).
fn column_read(error: Error) -> ColumnRead {
    assert_eq!(error.kind(), ErrorKind::Misuse, "{error}");
    match error {
        Error::ColumnRead(read) => *read,
        other => panic!("not a column read: {other}"),
    }
}

/// The value of the column at `at` of `row`, of type `ty`, read with a column of `statement` prepared as the type that
/// reads `ty` (LT5), as a [`Value`]; [`Value::Null`] for a null.
fn prepared<'c>(statement: &Statement, row: &Row<'c, '_>, at: usize, ty: ColumnType) -> Value<'c> {
    macro_rules! get {
        ($read:ty, $variant:ident) => {
            row.get(&statement.column::<$read>(at).unwrap())
                .map(Value::$variant)
        };
    }
    match ty {
        ColumnType::Bool => get!(bool, Bool),
        ColumnType::I8 => get!(i8, I8),
        ColumnType::I16 => get!(i16, I16),
        ColumnType::I32 => get!(i32, I32),
        ColumnType::I64 => get!(i64, I64),
        ColumnType::U8 => get!(u8, U8),
        ColumnType::U16 => get!(u16, U16),
        ColumnType::U32 => get!(u32, U32),
        ColumnType::U64 => get!(u64, U64),
        ColumnType::F32 => get!(f32, F32),
        ColumnType::F64 => get!(f64, F64),
        ColumnType::Decimal { .. } => get!(Decimal, Decimal),
        ColumnType::String => get!(Text, String),
        ColumnType::Bytes => get!(Bytes, Bytes),
        ColumnType::Date => get!(Date, Date),
        ColumnType::Time => get!(Time, Time),
        ColumnType::Timestamp => get!(Timestamp, Timestamp),
        ColumnType::Duration => get!(Duration, Duration),
        ColumnType::Uuid(_) => get!(Uuid, Uuid),
        ColumnType::Ulid => get!(Ulid, Ulid),
        ColumnType::Vector(_) => get!(Vector, Vector),
        ColumnType::Json => get!(JsonDocument, Json),
    }
    .unwrap_or(Value::Null)
}

/// Reads every column of every row of `cursor`, an execution of `statement`, by position, as `T` and `Option<T>`, and
/// with a prepared column of `statement`, and checks that each gives the value [`Row::value`] gives, null included,
/// borrowing the same text, bytes and vectors it borrows, and that a `string` is also read as its bytes (AC-LT1 to
/// AC-LT3). Returns the rows read.
fn check(statement: &Statement, cursor: &mut Cursor<'_>) -> usize {
    let types: Vec<_> = cursor.columns().iter().map(|c| c.ty).collect();
    let mut rows = 0;
    loop {
        let batch = cursor.next_batch().unwrap();
        if batch.is_empty() {
            return rows;
        }
        for row in batch.iter() {
            for (at, ty) in types.iter().enumerate() {
                let dynamic = row.value(at).unwrap();
                let value = typed(&row, at, *ty);
                assert_eq!(value, dynamic, "column {at}");
                let with_column = prepared(statement, &row, at, *ty);
                assert_eq!(with_column, dynamic, "column {at}, prepared");
                if let Some(bytes) = borrowed(&dynamic) {
                    let read = borrowed(&value).expect("borrowed as the dynamic value");
                    assert_eq!(
                        read.as_ptr(),
                        bytes.as_ptr(),
                        "column {at}: the same memory"
                    );
                }
                if *ty == ColumnType::String {
                    let text = row.get::<Option<Text>>(at).unwrap();
                    let bytes = row.get::<Option<TextBytes>>(at).unwrap();
                    assert_eq!(
                        bytes.as_deref(),
                        text.as_deref().map(str::as_bytes),
                        "column {at} as bytes"
                    );
                }
            }
            rows += 1;
        }
    }
}

/// A vector column type.
fn vector(element: VectorElement, dimension: u16) -> ColumnType {
    ColumnType::Vector(VectorType {
        element,
        dimension,
        cosine: false,
    })
}

/// The columns of [`typed_store`] outside the key, by name, type, collation and a value.
fn kinds() -> Vec<(&'static str, ColumnType, Option<Collation>, Value<'static>)> {
    let text = |t: &str| Value::String(Cow::Owned(t.to_owned()));
    let decimal = |precision, scale, mantissa| {
        (
            ColumnType::Decimal { precision, scale },
            Value::Decimal(Decimal { mantissa, scale }),
        )
    };
    let (d2, v2) = decimal(10, 2, -12_345);
    let (d0, v0) = decimal(38, 0, 10_i128.pow(37));
    let (d9, v9) = decimal(18, 9, 1_000_000_001);
    vec![
        ("bool", ColumnType::Bool, None, Value::Bool(true)),
        ("i8", ColumnType::I8, None, Value::I8(-8)),
        ("i16", ColumnType::I16, None, Value::I16(-16)),
        ("i32", ColumnType::I32, None, Value::I32(-32)),
        ("i64", ColumnType::I64, None, Value::I64(-64)),
        ("u8", ColumnType::U8, None, Value::U8(8)),
        ("u16", ColumnType::U16, None, Value::U16(16)),
        ("u32", ColumnType::U32, None, Value::U32(32)),
        ("u64", ColumnType::U64, None, Value::U64(u64::MAX)),
        ("f32", ColumnType::F32, None, Value::F32(3.5)),
        ("f64", ColumnType::F64, None, Value::F64(-6.25)),
        ("dec2", d2, None, v2),
        ("dec0", d0, None, v0),
        ("dec9", d9, None, v9),
        ("text", ColumnType::String, None, text("Texto")),
        (
            "text_ci",
            ColumnType::String,
            Some(Collation::Ci),
            text("Ñandú"),
        ),
        (
            "text_ai",
            ColumnType::String,
            Some(Collation::CiAi),
            text("Ármol"),
        ),
        (
            "raw",
            ColumnType::Bytes,
            None,
            Value::Bytes(vec![1, 0, 2].into()),
        ),
        ("date", ColumnType::Date, None, Value::Date(20_000)),
        ("time", ColumnType::Time, None, Value::Time(3_600_000_000)),
        (
            "ts",
            ColumnType::Timestamp,
            None,
            Value::Timestamp(1_700_000_000_000_000),
        ),
        ("dur", ColumnType::Duration, None, Value::Duration(-5)),
        (
            "uuid_rfc",
            ColumnType::Uuid(UuidOrder::Rfc9562),
            None,
            Value::Uuid(Uuid([7; 16])),
        ),
        (
            "uuid_sql",
            ColumnType::Uuid(UuidOrder::SqlServer),
            None,
            Value::Uuid(Uuid([8; 16])),
        ),
        ("ulid", ColumnType::Ulid, None, Value::Ulid(Ulid([9; 16]))),
        (
            "vec",
            vector(VectorElement::F32, 2),
            None,
            Value::Vector(
                [1.0f32, -2.0]
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>()
                    .into(),
            ),
        ),
        (
            "doc",
            ColumnType::Json,
            None,
            Value::Json(Json::new("{\"a\":[1,2]}")),
        ),
    ]
}

/// A temporary store with the table `t`: a key of `k1` (`i64`) and `k2` (`string`), and for each of [`kinds`] a column
/// `<name>_n` that admits nulls and a column `<name>_v` that does not; rows 1 to 3, with nulls in row 2, written before
/// the column `added` (`i32`, default 7) was added, and row 4 after it; and the index `ix` on `i32_v` including
/// `text_v` and `raw_v`.
fn typed_store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut columns = vec![
        Column::new("k1", ColumnType::I64).not_null(),
        Column::new("k2", ColumnType::String).not_null(),
    ];
    for (name, ty, collation, _) in kinds() {
        for (suffix, not_null) in [("_n", false), ("_v", true)] {
            let mut column = Column::new(format!("{name}{suffix}"), ty);
            if not_null {
                column = column.not_null();
            }
            if let Some(collation) = collation {
                column = column.with_collation(collation);
            }
            columns.push(column);
        }
    }
    let schema = Schema::new(columns, &["k1", "k2"]);
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let row = |k: i64| {
        let mut row: Vec<(String, Value<'static>)> = vec![
            ("k1".into(), Value::I64(k)),
            ("k2".into(), Value::String(format!("k{k}").into())),
        ];
        for (name, _, _, value) in kinds() {
            if k != 2 {
                row.push((format!("{name}_n"), value.clone()));
            }
            row.push((format!("{name}_v"), value));
        }
        row
    };
    let insert = |write: &mut krummi::WriteTransaction<'_>, row: Vec<(String, Value<'static>)>| {
        let row: Vec<_> = row.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        write
            .insert_row(&write.open_table("t").unwrap(), &row)
            .unwrap();
    };
    for k in 1..=3 {
        insert(&mut write, row(k));
    }
    let added = Column::new("added", ColumnType::I32).with_default(Value::I32(7));
    write.add_column(&table, &added).unwrap();
    let mut fourth = row(4);
    fourth.push(("added".into(), Value::I32(8)));
    insert(&mut write, fourth);
    let ix = IndexDefinition::new("ix", vec![IndexKey::new("i32_v")])
        .with_included(&["text_v", "raw_v"]);
    write
        .create_index(&write.open_table("t").unwrap(), &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    store
}

fn prepare(tx: &dyn krummi::query::QueryTx, doc: &str) -> Statement {
    krummi_query::prepare(tx, doc).unwrap()
}

const ALL: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;

/// AC-LT1 and AC-LT3: every column of every type, admitting nulls or not, of the key or not, with nulls, `ci` and
/// `ci_ai` text, `uuid` in both orders, decimals of several precisions and scales and rows of an older schema version,
/// read by position as `T` and `Option<T>`, give the dynamic value and borrow the same memory, in a read transaction and
/// in a write that changed rows.
#[test]
fn ac_lt1_every_column_reads_by_position_as_its_dynamic_value() {
    let store = typed_store();
    let read = store.read().unwrap();
    let statement = prepare(&read, ALL);
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(check(&statement, &mut cursor), 4);
    for size in [1u32, 3] {
        let options = ExecuteOptions {
            batch_rows: Some(size),
            ..ExecuteOptions::default()
        };
        let mut cursor = statement
            .execute(&read, &statement.args(), &options)
            .unwrap();
        assert_eq!(check(&statement, &mut cursor), 4, "batches of {size}");
    }
    drop(cursor);
    drop(read);
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    let changed = [
        ("k1", Value::I64(3)),
        ("k2", Value::String("k3".into())),
        ("i8_n", Value::Null),
    ];
    write.update_row(&table, &changed).unwrap();
    let statement = prepare(&write, ALL);
    let mut cursor = statement
        .execute(&write, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(
        check(&statement, &mut cursor),
        4,
        "in a write that changed a row"
    );
}

/// AC-LT2 and AC-LT3: the entries of an index that covers the query (a key column, copied, and included columns,
/// borrowed), a sort in memory, a sort that spills to disk and the aggregates, also over no rows, read by position with
/// the type the cursor describes, give the dynamic value; `Option<u64>` over `count` gives `Some`.
#[test]
fn ac_lt2_every_kind_of_row_reads_by_position() {
    let store = typed_store();
    let read = store.read().unwrap();
    let covered = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"project","columns":["i32_v","text_v","raw_v"],"input":{"op":"filter","predicate":{"op":"ge","col":"i32_v","value":{"param":0}},"input":{"op":"scan"}}}}"#,
    );
    let mut args = covered.args();
    args.set(0, Value::I32(-100)).unwrap();
    let considered = covered.considered(&read, &args).unwrap();
    assert!(
        considered.iter().any(|c| c.description.contains("ix")),
        "{considered:?}"
    );
    for (alternative, path) in considered.iter().enumerate() {
        let options = ExecuteOptions::default();
        let mut cursor = covered
            .execute_alternative(&read, &args, &options, alternative)
            .unwrap();
        assert_eq!(check(&covered, &mut cursor), 4, "{}", path.description);
    }
    let sorted = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"text_ai_n","desc":true}],"input":{"op":"scan"}}}"#,
    );
    let mut cursor = sorted
        .execute(&read, &sorted.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(check(&sorted, &mut cursor), 4, "sorted in memory");
    for filter in ["-100", "100"] {
        let aggregates = prepare(
            &read,
            r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"},{"fn":"count","col":"i8_n","as":"c"},{"fn":"sum","col":"i32_v","as":"s"},{"fn":"sum","col":"u16_n","as":"su"},{"fn":"sum","col":"dec2_v","as":"sd"},{"fn":"avg","col":"f64_v","as":"a"},{"fn":"avg","col":"dec9_n","as":"ad"},{"fn":"min","col":"text_ci_n","as":"lo"},{"fn":"max","col":"ts_v","as":"hi"}],"input":{"op":"filter","predicate":{"op":"ge","col":"i32_v","value":{"param":0}},"input":{"op":"scan"}}}}"#,
        );
        let mut args = aggregates.args();
        args.set(0, Value::I32(filter.parse().unwrap())).unwrap();
        let mut cursor = aggregates
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        let batch = cursor.next_batch().unwrap();
        let row = batch.row(0).unwrap();
        assert!(
            row.get::<Option<u64>>(0).unwrap().is_some(),
            "count is never null"
        );
        let mut cursor = aggregates
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        assert_eq!(
            check(&aggregates, &mut cursor),
            1,
            "aggregates over the rows from {filter}"
        );
    }
}

/// AC-LT2: the rows of a sort that spills to disk read by position as their dynamic values.
#[test]
fn ac_lt2_the_rows_of_a_spilled_sort_read_by_position() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("k", ColumnType::I64),
            Column::new("pad", ColumnType::String),
            Column::new("raw", ColumnType::Bytes),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    const ROWS: i64 = 6_000;
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("k", Value::I64((id * 7_919) % ROWS)),
            ("pad", support::s(&format!("{id:0200}"))),
            ("raw", Value::Bytes(id.to_le_bytes().to_vec().into())),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"k","desc":true}],"input":{"op":"scan"}}}"#,
    );
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(256 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = statement
        .execute(&read, &statement.args(), &options)
        .unwrap();
    assert_eq!(check(&statement, &mut cursor), ROWS as usize);
}

/// AC-LT4: by position, a position equal to the number of columns (as `T` and `Option<T>`), another type (an `i32` as
/// `i64`, a JSON as text, `bytes` as text, as `Option` and over a null) and a null as `T` fail with misuse and their
/// data, in the order of LT4; then the other columns of the row and the next batches read, and a write commits.
#[test]
fn ac_lt4_a_typed_read_of_a_query_row_fails_with_misuse() {
    let store = typed_store();
    let mut write = store.write().unwrap();
    let statement = prepare(
        &write,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["k1","i32_n","doc_v","raw_v"],"input":{"op":"sort","keys":[{"col":"k1","desc":true}],"input":{"op":"scan"}}}}"#,
    );
    let options = ExecuteOptions {
        batch_rows: Some(3),
        ..ExecuteOptions::default()
    };
    {
        let mut cursor = statement
            .execute(&write, &statement.args(), &options)
            .unwrap();
        let batch = cursor.next_batch().unwrap();
        let null_row = batch.row(2).unwrap();
        assert_eq!(null_row.get::<i64>(0).unwrap(), 2, "the row with nulls");
        let out = ColumnRead::OutOfRange {
            position: 4,
            columns: 4,
        };
        assert_eq!(column_read(null_row.get::<i64>(4).unwrap_err()), out);
        assert_eq!(
            column_read(null_row.get::<Option<i64>>(4).unwrap_err()),
            out
        );
        let other = |column: &str, requested: &str, found: &str| ColumnRead::OtherType {
            column: column.into(),
            requested: requested.into(),
            found: found.into(),
        };
        let wrong = other("i32_n", "i64", "i32");
        assert_eq!(
            column_read(null_row.get::<i64>(1).unwrap_err()),
            wrong,
            "over a null"
        );
        assert_eq!(
            column_read(null_row.get::<Option<i64>>(1).unwrap_err()),
            wrong
        );
        assert_eq!(
            column_read(null_row.get::<Text>(2).unwrap_err()),
            other("doc_v", "string", "json")
        );
        assert_eq!(
            column_read(null_row.get::<Option<Text>>(3).unwrap_err()),
            other("raw_v", "string", "bytes")
        );
        let error = null_row.get::<i32>(1).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("column i32_n is null, read as i32"),
            "{error}"
        );
        let null = ColumnRead::Null {
            column: "i32_n".into(),
            requested: "i32".into(),
        };
        assert_eq!(column_read(error), null);
        assert_eq!(null_row.get::<Option<i32>>(1).unwrap(), None);
        assert_eq!(&*null_row.get::<Bytes>(3).unwrap(), &[1, 0, 2]);
        assert_eq!(batch.row(0).unwrap().get::<i32>(1).unwrap(), -32);
        let next = cursor.next_batch().unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(next.row(0).unwrap().get::<i64>(0).unwrap(), 1);
    }
    let table = write.open_table("t").unwrap();
    write
        .delete_row(&table, &[Value::I64(1), Value::String("k1".into())])
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    assert_eq!(
        read.row_count(&read.open_table("t").unwrap()).unwrap(),
        3,
        "the write committed"
    );
}

/// AC-LT7: reading every column of every row by position changes neither the rows examined nor the batches nor the end.
#[test]
fn ac_lt7_typed_reads_do_not_change_the_execution() {
    let store = typed_store();
    let read = store.read().unwrap();
    let statement = prepare(&read, ALL);
    let options = ExecuteOptions {
        batch_rows: Some(3),
        ..ExecuteOptions::default()
    };
    let run = |reading: bool| {
        let mut cursor = statement
            .execute(&read, &statement.args(), &options)
            .unwrap();
        let types: Vec<_> = cursor.columns().iter().map(|c| c.ty).collect();
        let mut sizes = Vec::new();
        loop {
            let batch = cursor.next_batch().unwrap();
            sizes.push(batch.len());
            if batch.is_empty() {
                break;
            }
            if reading {
                for row in batch.iter() {
                    for (at, ty) in types.iter().enumerate() {
                        typed(&row, at, *ty);
                    }
                }
            }
        }
        assert!(cursor.next_batch().unwrap().is_empty());
        (sizes, cursor.rows_examined())
    };
    assert_eq!(run(true), run(false));
}

/// Whether `run` panics.
fn panics(run: impl FnOnce()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err()
}

/// AC-LT5: a column prepared from a statement without `project`, one with `project` and `bind` and one with aggregates
/// fails with misuse for a position past the result and another type; prepared well, it reads the rows of two
/// executions of its statement and of the same query prepared again in another transaction, and a write commits; a row
/// of a statement with another result, or of the statement without `project` once its table gained a column, panics.
#[test]
fn ac_lt5_a_prepared_column_of_a_statement_reads_its_rows() {
    let store = typed_store();
    let read = store.read().unwrap();
    let all = prepare(&read, ALL);
    let i32_v = all
        .columns()
        .iter()
        .position(|c| c.name == "i32_v")
        .unwrap();
    let text_n = all
        .columns()
        .iter()
        .position(|c| c.name == "text_n")
        .unwrap();
    let count = all.columns().len();
    assert_eq!(
        column_read(all.column::<i32>(count).unwrap_err()),
        ColumnRead::OutOfRange {
            position: count,
            columns: count,
        }
    );
    assert_eq!(
        column_read(all.column::<i64>(i32_v).unwrap_err()),
        ColumnRead::OtherType {
            column: "i32_v".into(),
            requested: "i64".into(),
            found: "i32".into(),
        }
    );
    let number = all.column::<i32>(i32_v).unwrap();
    let text = all.column::<TextBytes>(text_n).unwrap();
    for _ in 0..2 {
        let mut cursor = all
            .execute(&read, &all.args(), &ExecuteOptions::default())
            .unwrap();
        let batch = cursor.next_batch().unwrap();
        for row in batch.iter() {
            assert_eq!(row.get(&number), Some(-32));
            assert_eq!(
                row.get(&text).as_deref(),
                row.get::<Option<TextBytes>>(text_n).unwrap().as_deref()
            );
        }
        assert_eq!(batch.row(1).unwrap().get(&text), None, "the row with nulls");
    }
    let bound = krummi_query::validate(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["k1","dec2_v"],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    assert!(bound.contains("\"bind\""), "{bound}");
    let projected = prepare(&read, &bound);
    let decimal = projected.column::<Decimal>(1).unwrap();
    assert_eq!(
        column_read(projected.column::<Decimal>(2).unwrap_err()),
        ColumnRead::OutOfRange {
            position: 2,
            columns: 2,
        }
    );
    let aggregates = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"},{"fn":"avg","col":"i32_v","as":"a"}],"input":{"op":"scan"}}}"#,
    );
    let n = aggregates.column::<u64>(0).unwrap();
    let average = aggregates.column::<f64>(1).unwrap();
    assert!(
        aggregates.column::<i32>(1).is_err(),
        "avg of an i32 is an f64"
    );
    let mut cursor = aggregates
        .execute(&read, &aggregates.args(), &ExecuteOptions::default())
        .unwrap();
    let batch = cursor.next_batch().unwrap();
    let row = batch.row(0).unwrap();
    assert_eq!((row.get(&n), row.get(&average)), (Some(4), Some(-32.0)));
    assert!(
        panics(|| {
            row.get(&decimal);
        }),
        "a row of a statement with another result"
    );
    drop(cursor);
    drop(read);
    let mut write = store.write().unwrap();
    let again = prepare(&write, &bound);
    let mut cursor = again
        .execute(&write, &again.args(), &ExecuteOptions::default())
        .unwrap();
    let batch = cursor.next_batch().unwrap();
    assert_eq!(
        batch.row(0).unwrap().get(&decimal),
        Some(Decimal {
            mantissa: -12_345,
            scale: 2
        })
    );
    drop(cursor);
    let table = write.open_table("t").unwrap();
    write
        .add_column(&table, &Column::new("later", ColumnType::I8))
        .unwrap();
    let mut cursor = all
        .execute(&write, &all.args(), &ExecuteOptions::default())
        .unwrap();
    let batch = cursor.next_batch().unwrap();
    let row = batch.row(0).unwrap();
    assert!(
        panics(|| {
            row.get(&number);
        }),
        "the result gained a column"
    );
    let rebound = all.column::<i32>(i32_v).unwrap();
    assert_eq!(
        row.get(&rebound),
        Some(-32),
        "obtained again after the execution that bound again"
    );
    drop(cursor);
    write.commit().unwrap();
}

/// AC-LT1: a key of a `ulid`, a `uuid` in the SQL Server order, a `decimal`, a `date` and a `ci` text reads by position
/// and with prepared columns as its dynamic values.
#[test]
fn ac_lt1_key_columns_of_every_kind_read_by_position() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let decimal = ColumnType::Decimal {
        precision: 10,
        scale: 2,
    };
    let schema = Schema::new(
        vec![
            Column::new("l", ColumnType::Ulid).not_null(),
            Column::new("u", ColumnType::Uuid(UuidOrder::SqlServer)).not_null(),
            Column::new("d", decimal).not_null(),
            Column::new("day", ColumnType::Date).not_null(),
            Column::new("name", ColumnType::String)
                .not_null()
                .with_collation(Collation::Ci),
            Column::new("v", ColumnType::I32),
        ],
        &["l", "u", "d", "day", "name"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("k", TableMode::CreateNew(&schema))
        .unwrap();
    for i in 0..5u8 {
        let row = [
            ("l", Value::Ulid(Ulid([i; 16]))),
            ("u", Value::Uuid(Uuid([i + 1; 16]))),
            (
                "d",
                Value::Decimal(Decimal {
                    mantissa: i128::from(i) * 101 - 202,
                    scale: 2,
                }),
            ),
            ("day", Value::Date(19_000 + i32::from(i))),
            ("name", support::s(&format!("Nombre {i}"))),
            ("v", Value::I32(i32::from(i))),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let statement = prepare(
        &read,
        r#"{"krummi":"query/1","table":"k","params":[],"root":{"op":"scan"}}"#,
    );
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(check(&statement, &mut cursor), 5);
}

/// AC-LT4: a `string` read as `Bytes`, `bytes` read as `TextBytes`, an aggregate read as another type and an aggregate
/// that is null over no rows read as `T` fail with misuse and the data of LT4, the aggregate named by its `as`.
#[test]
fn ac_lt4_text_bytes_and_aggregates_read_as_another_type_fail() {
    let store = typed_store();
    let read = store.read().unwrap();
    let statement = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["text_v","raw_v"],"input":{"op":"scan"}}}"#,
    );
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    let batch = cursor.next_batch().unwrap();
    let row = batch.row(0).unwrap();
    let other = |column: &str, requested: &str, found: &str| ColumnRead::OtherType {
        column: column.into(),
        requested: requested.into(),
        found: found.into(),
    };
    assert_eq!(
        column_read(row.get::<Bytes>(0).unwrap_err()),
        other("text_v", "bytes", "string")
    );
    assert_eq!(
        column_read(row.get::<TextBytes>(1).unwrap_err()),
        other("raw_v", "string", "bytes")
    );
    let sum = prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"aggregate","aggregates":[{"fn":"sum","col":"i32_v","as":"s"}],"input":{"op":"filter","predicate":{"op":"ge","col":"i32_v","value":{"param":0}},"input":{"op":"scan"}}}}"#,
    );
    let mut args = sum.args();
    args.set(0, Value::I32(1_000)).unwrap();
    let mut cursor = sum
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let batch = cursor.next_batch().unwrap();
    let row = batch.row(0).unwrap();
    assert_eq!(
        column_read(row.get::<i32>(0).unwrap_err()),
        other("s", "i32", "i64")
    );
    assert_eq!(
        column_read(row.get::<i64>(0).unwrap_err()),
        ColumnRead::Null {
            column: "s".into(),
            requested: "i64".into(),
        },
        "a sum over no rows is null"
    );
    assert_eq!(row.get::<Option<i64>>(0).unwrap(), None);
}

/// Statically, that `T` can be shared and sent between threads.
fn send_and_sync<T: Send + Sync>() {}

/// AC-LT5: a prepared column can be used from any thread and does not keep the store open; it serves a statement whose
/// result differs only in which columns admit nulls, and panics with one whose column at a position has another
/// `decimal` scale or collation, under the same names.
#[test]
fn ac_lt5_a_prepared_column_compares_the_whole_result() {
    send_and_sync::<krummi_query::PreparedColumn<i32>>();
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let table = |name: &str, scale: u8, collation: Collation, nullable: bool| {
        let mut d = Column::new(
            "d",
            ColumnType::Decimal {
                precision: 10,
                scale,
            },
        );
        if !nullable {
            d = d.not_null();
        }
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                d,
                Column::new("s", ColumnType::String).with_collation(collation),
            ],
            &["id"],
        );
        (name.to_owned(), schema)
    };
    let tables = [
        table("a", 2, Collation::Ci, true),
        table("b", 2, Collation::Ci, false),
        table("c", 3, Collation::Ci, true),
        table("e", 2, Collation::CiAi, true),
    ];
    let mut write = store.write().unwrap();
    for (name, schema) in &tables {
        let t = write
            .open_table_with(name, TableMode::CreateNew(schema))
            .unwrap();
        let row = [
            ("id", Value::I64(1)),
            (
                "d",
                Value::Decimal(Decimal {
                    mantissa: 5,
                    scale: if name == "c" { 3 } else { 2 },
                }),
            ),
            ("s", support::s("x")),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let scan = |name: &str| {
        prepare(
            &read,
            &format!(
                r#"{{"krummi":"query/1","table":"{name}","params":[],"root":{{"op":"scan"}}}}"#
            ),
        )
    };
    let a = scan("a");
    let d = a.column::<Decimal>(1).unwrap();
    let reads = |statement: &Statement| {
        let mut cursor = statement
            .execute(&read, &statement.args(), &ExecuteOptions::default())
            .unwrap();
        let batch = cursor.next_batch().unwrap();
        let row = batch.row(0).unwrap();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| row.get(&d).is_some())).ok()
    };
    assert_eq!(reads(&a), Some(true));
    assert_eq!(reads(&scan("b")), Some(true), "nullability does not count");
    assert_eq!(reads(&scan("c")), None, "another decimal scale");
    assert_eq!(reads(&scan("e")), None, "another collation");
    let kept = a.column::<i64>(0).unwrap();
    drop(a);
    drop(read);
    store.close().unwrap();
    let _ = kept;
}
