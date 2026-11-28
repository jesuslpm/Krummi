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
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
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
    loop {
        let batch = cursor.next_batch().unwrap();
        if batch.is_empty() {
            return out;
        }
        for row in batch.iter() {
            out.push(row.values().into_iter().map(Value::into_owned).collect());
        }
    }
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
