//! AC-PE12 and the `result/1` part of AC-PE17 (PE15, PE17, PE22 of the plans and explain PRD): the bounded execution of
//! an execution document, its `result/1` document with the forms of the values, its bound of 0 to 10,000 rows, and
//! that Krummi does not read `result/1`.

mod support;

use std::borrow::Cow;

use krummi::query::ScalarType;
use krummi::table::collation::Collation;
use krummi::table::json::Json;
use krummi::table::value::{ColumnType, UuidOrder, Value, VectorElement, VectorType};
use krummi::{Column, DocumentCode, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{
    DocumentKind, ExecuteOptions, MAX_BOUNDED_ROWS, execute_bounded, json_schema, read_value,
    value_text,
};
use support::{member, rows, rows_text, schema::valid};

/// Every row of `t`, by its key.
const ALL: &str = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}},"args":[]}"#;
/// The first five rows of `t`, by its key.
const FIVE: &str = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"scan"}}},"args":["5"]}"#;

fn bounded(store: &Store, document: &str, max_rows: u64) -> krummi::Result<String> {
    let read = store.read().unwrap();
    execute_bounded(&read, document, max_rows, &ExecuteOptions::default())
}

/// The rows of `document` executed whole, in Krummi's form.
fn executed(store: &Store, document: &str) -> Vec<Vec<Value<'static>>> {
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, document, &ExecuteOptions::default()).unwrap();
    rows(&mut cursor)
}

#[test]
fn ac_pe12_a_bounded_execution_returns_at_most_its_maximum_and_says_whether_it_cut() {
    let store = support::numbers(10);
    let all = executed(&store, ALL);
    let columns = r#"[{"name":"id","type":{"type":"i64"},"nullable":false},{"name":"n","type":{"type":"i32"},"nullable":true},{"name":"name","type":{"type":"string","collation":"binary"},"nullable":true}]"#;
    for (max, kept, truncated) in [
        (0, 0, true),
        (9, 9, true),
        (10, 10, false),
        (MAX_BOUNDED_ROWS, 10, false),
    ] {
        let result = bounded(&store, ALL, max).unwrap();
        let expected = format!(
            r#"{{"krummi":"result/1","columns":{columns},"rows":{},"truncated":{truncated}}}"#,
            rows_text(&all[..kept])
        );
        assert_eq!(result, expected, "at most {max}");
    }
    // Its own limit of five, bounded to five: it had no more rows than that.
    let result = bounded(&store, FIVE, 5).unwrap();
    assert_eq!(member(&result, "rows"), Some(rows_text(&all[..5]).as_str()));
    assert_eq!(member(&result, "truncated"), Some("false"));
}

#[test]
fn ac_pe12_a_maximum_above_ten_thousand_fails_with_invalid_options() {
    let store = support::numbers(10);
    let error = bounded(&store, ALL, MAX_BOUNDED_ROWS + 1).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    let q = error.query().unwrap();
    assert_eq!(q.path, None);
    assert!(q.message.contains("10001"), "{error}");
    // An invalid document fails first, as with the other options of the execution.
    let error = bounded(&store, "{", MAX_BOUNDED_ROWS + 1).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidDocument);
}

#[test]
fn ac_pe12_a_failure_of_the_execution_fails_the_call_without_the_rows_read() {
    let store = support::numbers(100);
    let read = store.read().unwrap();
    let options = ExecuteOptions {
        limits: krummi_query::ExecutionLimits {
            rows_examined: Some(5),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    let error = execute_bounded(&read, ALL, 50, &options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    // Also when the failure comes with the row after the maximum.
    let error = execute_bounded(&read, ALL, 5, &options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(execute_bounded(&read, ALL, 4, &options).is_ok());
}

/// A scalar value read from its form in a document.
fn scalar(ty: ScalarType, json: &str) -> Value<'static> {
    read_value(ty, json).unwrap_or_else(|| panic!("{json} is a {ty}"))
}

#[test]
fn ac_pe12_every_type_is_written_in_the_forms_of_cu6_and_pe17() {
    use ScalarType as T;
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = |element, dimension| {
        ColumnType::Vector(VectorType {
            element,
            dimension,
            cosine: false,
        })
    };
    let scalars: Vec<(&str, ColumnType, Value<'static>)> = vec![
        ("b", ColumnType::Bool, scalar(T::Bool, "true")),
        ("i1", ColumnType::I8, scalar(T::I8, "-8")),
        ("i2", ColumnType::I16, scalar(T::I16, "-16")),
        ("i4", ColumnType::I32, scalar(T::I32, "-32")),
        ("i8", ColumnType::I64, scalar(T::I64, "\"-64\"")),
        ("u1", ColumnType::U8, scalar(T::U8, "8")),
        ("u2", ColumnType::U16, scalar(T::U16, "16")),
        ("u4", ColumnType::U32, scalar(T::U32, "32")),
        (
            "u8",
            ColumnType::U64,
            scalar(T::U64, "\"18446744073709551615\""),
        ),
        ("f4", ColumnType::F32, scalar(T::F32, "1.5")),
        ("f8", ColumnType::F64, scalar(T::F64, "\"NaN\"")),
        (
            "dec",
            ColumnType::Decimal {
                precision: 10,
                scale: 2,
            },
            scalar(
                T::Decimal {
                    precision: 10,
                    scale: 2,
                },
                "\"-12.30\"",
            ),
        ),
        ("s", ColumnType::String, scalar(T::String, "\"Añ\\\"o\"")),
        ("by", ColumnType::Bytes, scalar(T::Bytes, "\"AQID\"")),
        ("d", ColumnType::Date, scalar(T::Date, "\"2024-02-29\"")),
        (
            "tm",
            ColumnType::Time,
            scalar(T::Time, "\"12:34:56.789000\""),
        ),
        (
            "ts",
            ColumnType::Timestamp,
            scalar(T::Timestamp, "\"2024-02-29T12:34:56.789000Z\""),
        ),
        ("du", ColumnType::Duration, scalar(T::Duration, "\"-5\"")),
        (
            "uu",
            ColumnType::Uuid(UuidOrder::Rfc9562),
            scalar(T::Uuid, "\"0190a4f6-3c1e-7b2a-9c4d-5e6f7a8b9c0d\""),
        ),
        (
            "ul",
            ColumnType::Ulid,
            scalar(T::Ulid, "\"01ARZ3NDEKTSV4RRFFQ69G5FAV\""),
        ),
    ];
    let mut columns = vec![Column::new("id", ColumnType::I64).not_null()];
    for (name, ty, _) in &scalars {
        let column = Column::new(*name, *ty);
        columns.push(match ty {
            ColumnType::String => column.with_collation(Collation::Ci),
            _ => column,
        });
    }
    columns.push(Column::new("vf", vector(VectorElement::F32, 2)));
    columns.push(Column::new("vh", vector(VectorElement::F16, 2)));
    columns.push(Column::new("vi", vector(VectorElement::I8, 3)));
    columns.push(Column::new("vb", vector(VectorElement::Bit, 16)));
    columns.push(Column::new("j", ColumnType::Json));
    let table = write
        .open_table_with("t", TableMode::CreateNew(&Schema::new(columns, &["id"])))
        .unwrap();
    let f32s: Vec<u8> = [1.5f32, -2.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    // 1.0 and 0.1 as f16, the second the f16 nearest to 0.1.
    let f16s: Vec<u8> = [0x3C00u16, 0x2E66]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut i8s = vec![1u8, 0xFF, 127];
    i8s.extend_from_slice(&0.5f32.to_le_bytes());
    let bits = vec![0b0000_0101u8, 0b10];
    let document = r#"{"tags":["a","b"],"vip":true}"#;
    let mut row: Vec<(&str, Value<'static>)> = vec![("id", Value::I64(1))];
    row.extend(scalars.iter().map(|(n, _, v)| (*n, v.clone())));
    row.extend([
        ("vf", Value::Vector(Cow::Owned(f32s))),
        ("vh", Value::Vector(Cow::Owned(f16s))),
        ("vi", Value::Vector(Cow::Owned(i8s))),
        ("vb", Value::Vector(Cow::Owned(bits))),
        ("j", Value::Json(Json::new(document))),
    ]);
    write.insert_row(&table, &row).unwrap();
    // A row of nulls, and one whose JSON is the stored `null`.
    write.insert_row(&table, &[("id", Value::I64(2))]).unwrap();
    write
        .insert_row(
            &table,
            &[("id", Value::I64(3)), ("j", Value::Json(Json::new("null")))],
        )
        .unwrap();
    write.commit().unwrap();

    let result = bounded(&store, ALL, 10).unwrap();
    let mut first: Vec<String> = vec![value_text(&Value::I64(1))];
    first.extend(scalars.iter().map(|(_, _, v)| value_text(v)));
    first.extend([
        format!(
            "[{},{}]",
            value_text(&Value::F32(1.5)),
            value_text(&Value::F32(-2.0))
        ),
        format!(
            "[{},{}]",
            value_text(&Value::F64(1.0)),
            value_text(&Value::F64(0.1))
        ),
        "[1,-1,127]".to_owned(),
        "[1,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0]".to_owned(),
        document.to_owned(),
    ]);
    let nulls = |id: i64| {
        let mut row = vec![value_text(&Value::I64(id))];
        row.extend(std::iter::repeat_n("null".to_owned(), scalars.len() + 5));
        format!("[{}]", row.join(","))
    };
    let expected = format!("[[{}],{},{}]", first.join(","), nulls(2), nulls(3));
    assert_eq!(member(&result, "rows"), Some(expected.as_str()));
    assert!(
        result
            .contains(r#"{"name":"s","type":{"type":"string","collation":"ci"},"nullable":true}"#)
    );
    assert!(result.contains(
        r#"{"name":"vb","type":{"type":"vector","element":"bit","dim":16,"cosine":false},"nullable":true}"#
    ));
    // The document is JSON, and its schema validates it.
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Result)).unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        value["rows"][0][25],
        serde_json::json!({"tags":["a","b"],"vip":true})
    );
    assert!(valid(&schema, &value));
}

#[test]
fn ac_pe17_the_json_schema_of_result_validates_its_documents_and_refuses_others() {
    let store = support::numbers(10);
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Result)).unwrap();
    for (document, max) in [(ALL, 0), (ALL, 3), (FIVE, 10)] {
        let result = bounded(&store, document, max).unwrap();
        assert!(
            valid(&schema, &serde_json::from_str(&result).unwrap()),
            "{result}"
        );
    }
    let wrong = |text: &str| !valid(&schema, &serde_json::from_str(text).unwrap());
    assert!(wrong(r#"{"krummi":"result/1","columns":[],"rows":[]}"#));
    assert!(wrong(
        r#"{"krummi":"result/2","columns":[],"rows":[],"truncated":false}"#
    ));
    assert!(wrong(
        r#"{"krummi":"result/1","columns":[{"name":"a","type":{"type":"i64"}}],"rows":[],"truncated":false}"#
    ));
    assert!(wrong(
        r#"{"krummi":"result/1","columns":[],"rows":[1],"truncated":false}"#
    ));
}

#[test]
fn ac_pe22_krummi_does_not_read_a_result() {
    let store = support::numbers(10);
    let result = bounded(&store, ALL, 2).unwrap();
    let read = store.read().unwrap();
    let unsupported = |error: krummi::Error| {
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(DocumentCode::UnsupportedVersion), "{error}");
        assert_eq!(q.path.as_deref(), Some("/krummi"));
    };
    unsupported(krummi_query::rewrite(&result).unwrap_err());
    unsupported(krummi_query::prepare(&read, &result).unwrap_err());
    unsupported(krummi_query::validate(&read, &result).unwrap_err());
    unsupported(krummi_query::explain_text(&result).unwrap_err());
    let options = ExecuteOptions::default();
    unsupported(
        krummi_query::execute(&read, &result, &options)
            .err()
            .unwrap(),
    );
}
