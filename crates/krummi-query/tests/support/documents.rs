//! The reference documents of AC-CU1 and AC-CU14: one for each node, expression and type of value, in Krummi's form,
//! with the values of an execution and the rows it gives over [`fixture`], written in Krummi's form.

#![allow(dead_code)]

use std::borrow::Cow;

use krummi::ids::{Ulid, Uuid};
use krummi::table::value::{ColumnType, Decimal, Value};
use krummi::{Column, Schema, Store, StoreOptions, TableMode};

/// A reference document: the query, its `args` and the rows of its execution.
pub struct RefDoc {
    pub query: &'static str,
    pub args: &'static str,
    pub rows: &'static str,
}

impl RefDoc {
    pub fn execution(&self) -> String {
        format!(
            r#"{{"krummi":"execution/1","statement":{},"args":{}}}"#,
            self.query, self.args
        )
    }
}

pub const UUID_1: &str = "0192f1a2-3b4c-7d5e-8f60-718293a4b5c6";
pub const ULID_1: &str = "01JD3V7Z5K6M8N9P0Q1R2S3T4V";

/// A store with the table `f`: a column of each type of a parameter, and three rows, the third null but its key.
pub fn fixture() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let columns = vec![
        Column::new("id", ColumnType::I64).not_null(),
        Column::new("b", ColumnType::Bool),
        Column::new("i8", ColumnType::I8),
        Column::new("i16", ColumnType::I16),
        Column::new("i32", ColumnType::I32),
        Column::new("u8", ColumnType::U8),
        Column::new("u16", ColumnType::U16),
        Column::new("u32", ColumnType::U32),
        Column::new("u64", ColumnType::U64),
        Column::new("f32", ColumnType::F32),
        Column::new("f64", ColumnType::F64),
        Column::new(
            "dec",
            ColumnType::Decimal {
                precision: 10,
                scale: 2,
            },
        ),
        Column::new("s", ColumnType::String),
        Column::new("bin", ColumnType::Bytes),
        Column::new("d", ColumnType::Date),
        Column::new("tm", ColumnType::Time),
        Column::new("ts", ColumnType::Timestamp),
        Column::new("du", ColumnType::Duration),
        Column::new(
            "u",
            ColumnType::Uuid(krummi::table::value::UuidOrder::Rfc9562),
        ),
        Column::new("l", ColumnType::Ulid),
    ];
    let schema = Schema::new(columns, &["id"]);
    let table = write
        .open_table_with("f", TableMode::CreateNew(&schema))
        .unwrap();
    let text = |s: &str| Value::String(Cow::Owned(s.to_owned()));
    let rows: [Vec<(&str, Value<'static>)>; 3] = [
        vec![
            ("id", Value::I64(1)),
            ("b", Value::Bool(true)),
            ("i8", Value::I8(-1)),
            ("i16", Value::I16(-300)),
            ("i32", Value::I32(70_000)),
            ("u8", Value::U8(200)),
            ("u16", Value::U16(60_000)),
            ("u32", Value::U32(4_000_000_000)),
            ("u64", Value::U64(u64::MAX)),
            ("f32", Value::F32(1.5)),
            ("f64", Value::F64(-2.25)),
            (
                "dec",
                Value::Decimal(Decimal {
                    mantissa: 1234,
                    scale: 2,
                }),
            ),
            ("s", text("Ana")),
            ("bin", Value::Bytes(Cow::Owned(vec![1, 2]))),
            ("d", Value::Date(20_420)),
            ("tm", Value::Time(49_507_123_456)),
            ("ts", Value::Timestamp(1_764_337_507_123_456)),
            ("du", Value::Duration(90_000_000)),
            ("u", Value::Uuid(UUID_1.parse::<Uuid>().unwrap())),
            ("l", Value::Ulid(ULID_1.parse::<Ulid>().unwrap())),
        ],
        vec![
            ("id", Value::I64(2)),
            ("b", Value::Bool(false)),
            ("i8", Value::I8(5)),
            ("i16", Value::I16(7)),
            ("i32", Value::I32(-5)),
            ("u8", Value::U8(1)),
            ("u16", Value::U16(2)),
            ("u32", Value::U32(3)),
            ("u64", Value::U64(4)),
            ("f32", Value::F32(-0.5)),
            ("f64", Value::F64(1e300)),
            (
                "dec",
                Value::Decimal(Decimal {
                    mantissa: -5,
                    scale: 2,
                }),
            ),
            ("s", text("Bea")),
            ("bin", Value::Bytes(Cow::Owned(vec![]))),
            ("d", Value::Date(-719_162)),
            ("tm", Value::Time(0)),
            ("ts", Value::Timestamp(0)),
            ("du", Value::Duration(-1)),
        ],
        vec![("id", Value::I64(3))],
    ];
    for row in rows {
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// An equality on a column: the document, of one parameter of `ty`.
macro_rules! eq_doc {
    ($col:literal, $ty:literal) => {
        concat!(
            r#"{"krummi":"query/1","table":"f","params":[{"type":""#,
            $ty,
            r#""}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"eq","col":""#,
            $col,
            r#"","value":{"param":0}},"input":{"op":"scan"}}}}"#
        )
    };
}

pub const QUERIES: &[RefDoc] = &[
    // scan, and project.
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[],"root":{"op":"project","columns":["id","s"],"input":{"op":"scan"}}}"#,
        args: "[]",
        rows: r#"[["1","Ana"],["2","Bea"],["3",null]]"#,
    },
    // Every type, by equality.
    RefDoc {
        query: eq_doc!("b", "bool"),
        args: "[true]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("i8", "i8"),
        args: "[-1]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("i16", "i16"),
        args: "[7]",
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("i32", "i32"),
        args: "[70000]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("u8", "u8"),
        args: "[200]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("u16", "u16"),
        args: "[2]",
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("u32", "u32"),
        args: "[4000000000]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("u64", "u64"),
        args: r#"["18446744073709551615"]"#,
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("i32", "i64"),
        args: r#"["-5"]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("f32", "f32"),
        args: "[-0.5]",
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("f64", "f64"),
        args: "[1e+300]",
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[{"type":"decimal","precision":12,"scale":2}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"eq","col":"dec","value":{"param":0}},"input":{"op":"scan"}}}}"#,
        args: r#"["12.34"]"#,
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("s", "string"),
        args: r#"["Bea"]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("bin", "bytes"),
        args: r#"["AQI="]"#,
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("d", "date"),
        args: r#"["0001-01-01"]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("tm", "time"),
        args: r#"["13:45:07.123456"]"#,
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("ts", "timestamp"),
        args: r#"["1970-01-01T00:00:00.000000Z"]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("du", "duration"),
        args: r#"["-1"]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: eq_doc!("u", "uuid"),
        args: concat!(r#"[""#, "0192f1a2-3b4c-7d5e-8f60-718293a4b5c6", r#""]"#),
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: eq_doc!("l", "ulid"),
        args: concat!(r#"[""#, "01JD3V7Z5K6M8N9P0Q1R2S3T4V", r#""]"#),
        rows: r#"[["1"]]"#,
    },
    // Every comparison, in, is_null, and, or and not.
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"lt","col":"i32","value":{"param":0}},{"op":"ge","col":"i32","value":{"param":1}}]},"input":{"op":"scan"}}}}"#,
        args: "[0,70000]",
        rows: r#"[["1"],["2"]]"#,
    },
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"le","col":"i32","value":{"param":0}},{"op":"gt","col":"i32","value":{"param":1}}]},"input":{"op":"scan"}}}}"#,
        args: "[70000,-5]",
        rows: r#"[["1"]]"#,
    },
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[{"type":"list","element":{"type":"string"}}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"in","col":"s","values":{"param":0}},"input":{"op":"scan"}}}}"#,
        args: r#"[["Bea","Zoe"]]"#,
        rows: r#"[["2"]]"#,
    },
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"not","arg":{"op":"is_null","col":"s"}},"input":{"op":"scan"}}}}"#,
        args: "[]",
        rows: r#"[["1"],["2"]]"#,
    },
    // sort, limit with offset, and aggregate.
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[{"type":"u64"},{"type":"u64"}],"root":{"op":"project","columns":["id"],"input":{"op":"limit","count":{"param":0},"offset":{"param":1},"input":{"op":"sort","keys":[{"col":"i32","desc":true,"nulls":"last"}],"input":{"op":"scan"}}}}}"#,
        args: r#"["2","1"]"#,
        rows: r#"[["2"],["3"]]"#,
    },
    RefDoc {
        query: r#"{"krummi":"query/1","table":"f","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"},{"fn":"count","col":"s","as":"named"},{"fn":"min","col":"i32","as":"low"},{"fn":"max","col":"s","as":"last"},{"fn":"sum","col":"dec","as":"total"},{"fn":"avg","col":"f32","as":"mean"}],"input":{"op":"scan"}}}"#,
        args: "[]",
        rows: r#"[["3","2",-5,"Bea","12.29",0.5]]"#,
    },
];
