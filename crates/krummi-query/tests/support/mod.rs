//! What the tests of the queries share: stores, tables and reading cursors.

#![allow(dead_code)]

pub mod documents;
pub mod schema;

use std::borrow::Cow;

use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};
use krummi_query::{Cursor, ExecuteOptions, Statement};

pub fn s(text: &str) -> Value<'static> {
    Value::String(Cow::Owned(text.to_owned()))
}

/// A temporary store with the table `t (id i64 key, n i32, name string)` and `rows` rows: `n` is `id % 10`, and
/// `name` is null when `id` is a multiple of 7.
pub fn numbers(rows: i64) -> Store {
    numbers_with(rows, &StoreOptions::default())
}

/// [`numbers`] in a temporary store opened with `options`.
pub fn numbers_with(rows: i64, options: &StoreOptions) -> Store {
    let store = Store::open_temporary(options).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("n", ColumnType::I32),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        let name = if id % 7 == 0 {
            Value::Null
        } else {
            s(&format!("row {id}"))
        };
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("n", Value::I32((id % 10) as i32)),
                    ("name", name),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// Every row of a cursor, its values owned.
pub fn rows(cursor: &mut Cursor<'_>) -> Vec<Vec<Value<'static>>> {
    let mut out = Vec::new();
    while let Some(row) = cursor.next().unwrap() {
        out.push(row.values().into_iter().map(Value::into_owned).collect());
    }
    out
}

/// The rows of `statement` with `args` in a new read transaction of `store`.
pub fn run(
    store: &Store,
    statement: &Statement,
    args: &krummi_query::Args,
) -> Vec<Vec<Value<'static>>> {
    let read = store.read().unwrap();
    let mut cursor = statement
        .execute(&read, args, &ExecuteOptions::default())
        .unwrap();
    rows(&mut cursor)
}

/// Rows in Krummi's form: an array of arrays of values.
pub fn rows_text(rows: &[Vec<Value<'static>>]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|r| {
            let values: Vec<String> = r.iter().map(krummi_query::value_text).collect();
            format!("[{}]", values.join(","))
        })
        .collect();
    format!("[{}]", rows.join(","))
}

/// The text of the member `name` of the top object of the JSON text `json`, as it is written there.
pub fn member<'j>(json: &'j str, name: &str) -> Option<&'j str> {
    let key = format!("\"{name}\":");
    let bytes = json.as_bytes();
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    let mut start = None;
    for (i, &b) in bytes.iter().enumerate() {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => {
                if depth == 1 && start.is_none() && json[i..].starts_with(&key) {
                    start = Some(i + key.len());
                }
                in_string = true;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return start.map(|s| &json[s..i]);
                }
            }
            b',' if depth == 1 => {
                if let Some(s) = start {
                    return Some(&json[s..i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// That no function of Krummi reads `document`, a `result/1` or `comparison/1` it wrote (PE22): every function that
/// takes a document fails with `unsupported_version` at its `krummi` (under `/candidate` or `/reference` in a
/// comparison, where a candidate that fails is not admissible), with `execution` a valid execution document of `store`.
pub fn not_read_anywhere(store: &Store, document: &str, execution: &str) {
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let unsupported = |error: krummi::Error, path: &str| {
        let q = error.query().unwrap_or_else(|| panic!("{error}"));
        assert_eq!(
            q.code,
            Some(krummi::DocumentCode::UnsupportedVersion),
            "{error}"
        );
        assert_eq!(q.path.as_deref(), Some(path), "{error}");
    };
    unsupported(krummi_query::rewrite(document).unwrap_err(), "/krummi");
    unsupported(
        krummi_query::prepare(&read, document).unwrap_err(),
        "/krummi",
    );
    let limits = krummi_query::PrepareLimits::default();
    unsupported(
        krummi_query::prepare_with(&read, document, &limits).unwrap_err(),
        "/krummi",
    );
    unsupported(
        krummi_query::validate(&read, document).unwrap_err(),
        "/krummi",
    );
    unsupported(krummi_query::explain_text(document).unwrap_err(), "/krummi");
    unsupported(
        krummi_query::execute(&read, document, &options)
            .err()
            .unwrap(),
        "/krummi",
    );
    unsupported(
        krummi_query::execute_bounded(&read, document, 1, &options).unwrap_err(),
        "/krummi",
    );
    unsupported(
        krummi_query::compare(&read, execution, document, &options).unwrap_err(),
        "/reference/krummi",
    );
    let compared = krummi_query::compare(&read, document, execution, &options).unwrap();
    let value: serde_json::Value = serde_json::from_str(&compared).unwrap();
    assert_eq!(value["verdict"], "not_admissible", "{compared}");
    assert_eq!(value["difference"]["error"]["code"], "unsupported_version");
    assert_eq!(value["difference"]["error"]["path"], "/candidate/krummi");
}
