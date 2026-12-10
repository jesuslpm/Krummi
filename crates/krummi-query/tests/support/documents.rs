//! The reference documents of AC-CU1 and AC-CU14: one for each node, expression and type of value, in Krummi's form,
//! with the values of an execution and the rows it gives over [`fixture`], written in Krummi's form; and the reference
//! plans of AC-PE1 over [`plans_fixture`].

#![allow(dead_code)]

use std::borrow::Cow;

use krummi::ids::{Ulid, Uuid};
use krummi::table::value::{ColumnType, Decimal, Value};
use krummi::{
    Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};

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

/// A reference plan of AC-PE1 over [`plans_fixture`], in Krummi's form but for its `refs`: the columns and indexes it
/// pins, its params and root, the `args` of an execution, and the rows it should give. The rows are written for the
/// execution of plans (T2 of 17.2); validation and rewriting do not read them.
pub struct RefPlan {
    pub columns: &'static [&'static str],
    pub indexes: &'static [&'static str],
    pub params: &'static str,
    pub root: &'static str,
    pub args: &'static str,
    pub rows: &'static str,
}

impl RefPlan {
    /// The `plan/1` document, with `refs` filled from the catalog of `store`.
    pub fn plan(&self, store: &Store) -> String {
        plan_doc(store, self.columns, self.indexes, self.params, self.root)
    }

    /// The `execution/1.1` document of the plan with its `args`.
    pub fn execution(&self, store: &Store) -> String {
        format!(
            r#"{{"krummi":"execution/1.1","statement":{},"args":{}}}"#,
            self.plan(store),
            self.args
        )
    }
}

/// The `refs` member of a plan over the table `c` of `store`, pinning `columns` and `indexes` with the identities the
/// catalog has now, in the order of the bytes of their names.
pub fn plan_refs(store: &Store, columns: &[&str], indexes: &[&str]) -> String {
    plan_refs_of(store, "c", columns, indexes)
}

/// The `refs` of a plan over the table `name` of `store` that uses `columns` and `indexes`.
pub fn plan_refs_of(store: &Store, name: &str, columns: &[&str], indexes: &[&str]) -> String {
    let read = store.read().unwrap();
    let table = read.describe_table(name).unwrap();
    let id = |v: u64| format!("{v:016x}");
    let pinned = |names: &[&str], of: &dyn Fn(&str) -> u64| {
        let mut names = names.to_vec();
        names.sort_unstable();
        let parts: Vec<String> = names
            .iter()
            .map(|n| format!(r#""{n}":"{}""#, id(of(n))))
            .collect();
        format!("{{{}}}", parts.join(","))
    };
    format!(
        r#"[{{"table":"{name}","id":"{}","schema_state":"{}","schema_version":{},"columns":{},"indexes":{}}}]"#,
        id(table.table_id()),
        id(table.schema_state()),
        table.version(),
        pinned(columns, &|n| table.column(n).unwrap().id),
        // A secondary index, or a vector index that a `nearest` goes through.
        pinned(indexes, &|n| {
            (table.index(n).map(|i| i.id))
                .or_else(|| table.vector_index(n).map(|v| v.id))
                .unwrap()
        }),
    )
}

/// A `plan/1` document over the table `c` of `store`.
pub fn plan_doc(
    store: &Store,
    columns: &[&str],
    indexes: &[&str],
    params: &str,
    root: &str,
) -> String {
    format!(
        r#"{{"krummi":"plan/1","refs":{},"params":{params},"root":{root}}}"#,
        plan_refs(store, columns, indexes)
    )
}

/// A store with the table `c (id i64 key, country string, status string, created i64, name string, doc json)`, the
/// indexes `ix_country (country, status) include created` and `ix_created (created desc nulls last)`, and five rows:
/// `(1, ES, A, 10, Ana)`, `(2, FR, B, 20, Bea)`, `(3, ES, B, 30, Cid)`, `(4, ES, A, null, Dan)` and
/// `(5, null, C, 50, null)`.
pub fn plans_fixture() -> Store {
    plans_fixture_with(&StoreOptions::default())
}

/// [`plans_fixture`] opened with `options`.
pub fn plans_fixture_with(options: &StoreOptions) -> Store {
    let store = Store::open_temporary(options).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("country", ColumnType::String),
            Column::new("status", ColumnType::String),
            Column::new("created", ColumnType::I64),
            Column::new("name", ColumnType::String),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new(
        "ix_country",
        vec![IndexKey::new("country"), IndexKey::new("status")],
    )
    .with_included(&["created"]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    let ix = IndexDefinition::new(
        "ix_created",
        vec![IndexKey::new("created").descending().nulls_last()],
    );
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    let text = |s: &str| Value::String(Cow::Owned(s.to_owned()));
    type Row<'a> = (i64, Option<&'a str>, &'a str, Option<i64>, Option<&'a str>);
    let rows: [Row<'_>; 5] = [
        (1, Some("ES"), "A", Some(10), Some("Ana")),
        (2, Some("FR"), "B", Some(20), Some("Bea")),
        (3, Some("ES"), "B", Some(30), Some("Cid")),
        (4, Some("ES"), "A", None, Some("Dan")),
        (5, None, "C", Some(50), None),
    ];
    for (id, country, status, created, name) in rows {
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("country", country.map_or(Value::Null, text)),
                    ("status", text(status)),
                    ("created", created.map_or(Value::Null, Value::I64)),
                    ("name", name.map_or(Value::Null, text)),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// The reference plans of AC-PE1: each operator, each form of range (none, `eq` by a value, by a list and by
/// `is_null`, `lower`, `upper`, and the three together) and each optional member (`count` or `offset` of `limit`,
/// `offset` of `top_k`), with both directions and empty `cols`.
pub const PLANS: &[RefPlan] = &[
    // table_scan of the whole table, forward.
    RefPlan {
        columns: &["id", "name"],
        indexes: &[],
        params: "[]",
        root: r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","name"]}"#,
        args: "[]",
        rows: r#"[["1","Ana"],["2","Bea"],["3","Cid"],["4","Dan"],["5",null]]"#,
    },
    // table_scan with an inclusive lower and an exclusive upper bound, backward.
    RefPlan {
        columns: &["id"],
        indexes: &[],
        params: r#"[{"type":"i64"},{"type":"i64"}]"#,
        root: r#"{"op":"table_scan","table":"c","ranges":[{"lower":[{"value":{"param":0},"inclusive":true}],"upper":[{"value":{"param":1},"inclusive":false}]}],"dir":"backward","cols":["id"]}"#,
        args: r#"["2","5"]"#,
        rows: r#"[["4"],["3"],["2"]]"#,
    },
    // table_scan with eq by a list of keys, and two overlapping ranges.
    RefPlan {
        columns: &["id", "name"],
        indexes: &[],
        params: r#"[{"type":"list","element":{"type":"i64"}},{"type":"i64","name":"one"}]"#,
        root: r#"{"op":"table_scan","table":"c","ranges":[{"eq":[{"param":0}]},{"eq":[{"param":1}]}],"dir":"forward","cols":["name"]}"#,
        args: r#"[["3","1"],"1"]"#,
        rows: r#"[["Ana"],["Cid"]]"#,
    },
    // index_scan with eq by two values and by is_null, unordered.
    RefPlan {
        columns: &["country", "id", "status"],
        indexes: &["ix_country"],
        params: r#"[{"type":"string"},{"type":"string"}]"#,
        root: r#"{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0},{"param":1}]},{"eq":[{"is_null":true}]}],"dir":"forward","cols":["country","status","id"]}"#,
        args: r#"["ES","A"]"#,
        rows: r#"[[null,"C","5"],["ES","A","1"],["ES","A","4"]]"#,
    },
    // index_scan by a descending key with an exclusive lower bound, backward, and an included column.
    RefPlan {
        columns: &["created", "id"],
        indexes: &["ix_created"],
        params: r#"[{"type":"i64"}]"#,
        root: r#"{"op":"index_scan","index":"ix_created","ranges":[{"lower":[{"value":{"param":0},"inclusive":false}]}],"dir":"backward","cols":["created"]}"#,
        args: r#"["10"]"#,
        rows: r#"[["20"],["30"],["50"]]"#,
    },
    // index_scan with eq, lower and upper together, then key_lookup and project.
    RefPlan {
        columns: &["country", "created", "id", "name", "status"],
        indexes: &["ix_country"],
        params: r#"[{"type":"string"},{"type":"string"},{"type":"string"}]"#,
        root: r#"{"op":"project","columns":["name","created"],"input":{"op":"key_lookup","table":"c","cols":["created","name"],"input":{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}],"lower":[{"value":{"param":1},"inclusive":true}],"upper":[{"value":{"param":2},"inclusive":false}]}],"dir":"forward","cols":["id"]}}}"#,
        args: r#"["ES","A","B"]"#,
        rows: r#"[["Ana","10"],["Dan",null]]"#,
    },
    // index_scan by two lists (their points), with empty cols: rows without columns.
    RefPlan {
        columns: &["country", "id", "status"],
        indexes: &["ix_country"],
        params: r#"[{"type":"list","element":{"type":"string"}},{"type":"list","element":{"type":"string"}}]"#,
        root: r#"{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0},{"param":1}]}],"dir":"backward","cols":[]}"#,
        args: r#"[["ES","FR"],["A","B","C"]]"#,
        rows: "[[],[],[],[]]",
    },
    // filter and project over a table_scan.
    RefPlan {
        columns: &["id", "status"],
        indexes: &[],
        params: r#"[{"type":"list","element":{"type":"string"}}]"#,
        root: r#"{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"in","col":"status","values":{"param":0}},{"op":"not","arg":{"op":"is_null","col":"status"}}]},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","status"]}}}"#,
        args: r#"[["A"]]"#,
        rows: r#"[["1"],["2"],["3"],["4"],["5"]]"#,
    },
    // sort, and limit with count and offset.
    RefPlan {
        columns: &["created", "id"],
        indexes: &[],
        params: r#"[{"type":"u64"},{"type":"u64"}]"#,
        root: r#"{"op":"limit","count":{"param":0},"offset":{"param":1},"input":{"op":"sort","keys":[{"col":"created","desc":true,"nulls":"last"}],"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","created"]}}}"#,
        args: r#"["2","1"]"#,
        rows: r#"[["3","30"],["2","20"]]"#,
    },
    // limit with only count, under a sort: the sort orders only the rows the limit let through.
    RefPlan {
        columns: &["id"],
        indexes: &[],
        params: r#"[{"type":"u64"}]"#,
        root: r#"{"op":"sort","keys":[{"col":"id","desc":true,"nulls":"first"}],"input":{"op":"limit","count":{"param":0},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}}}"#,
        args: r#"["2"]"#,
        rows: r#"[["2"],["1"]]"#,
    },
    // limit with only offset.
    RefPlan {
        columns: &["id"],
        indexes: &[],
        params: r#"[{"type":"u64"}]"#,
        root: r#"{"op":"limit","offset":{"param":0},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}}"#,
        args: r#"["3"]"#,
        rows: r#"[["4"],["5"]]"#,
    },
    // aggregate, and a filter over its single row by an `as` named like a column of the table.
    RefPlan {
        columns: &["created", "id", "name"],
        indexes: &[],
        params: r#"[{"type":"i64"}]"#,
        root: r#"{"op":"filter","predicate":{"op":"ge","col":"created","value":{"param":0}},"input":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"},{"fn":"count","col":"name","as":"named"},{"fn":"min","col":"created","as":"low"},{"fn":"max","col":"name","as":"last"},{"fn":"sum","col":"created","as":"created"},{"fn":"avg","col":"created","as":"mean"}],"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["created","name"]}}}"#,
        args: r#"["0"]"#,
        rows: r#"[["5","4","10","Dan","110",27.5]]"#,
    },
    // top_k without offset: its keys and then the primary key.
    RefPlan {
        columns: &["created", "id"],
        indexes: &["ix_created"],
        params: r#"[{"type":"u64"}]"#,
        root: r#"{"op":"top_k","keys":[{"col":"created","desc":false,"nulls":"last"}],"k":{"param":0},"input":{"op":"index_scan","index":"ix_created","ranges":[{}],"dir":"forward","cols":["created","id"]}}"#,
        args: r#"["2"]"#,
        rows: r#"[["10","1"],["20","2"]]"#,
    },
    // top_k with offset.
    RefPlan {
        columns: &["id", "status"],
        indexes: &[],
        params: r#"[{"type":"u64"},{"type":"u64","name":"skip"}]"#,
        root: r#"{"op":"top_k","keys":[{"col":"status","desc":true,"nulls":"first"}],"k":{"param":0},"offset":{"param":1},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id","status"]}}"#,
        args: r#"["2","1"]"#,
        rows: r#"[["B","2"],["B","3"]]"#,
    },
    // key_union of two index scans, then key_lookup.
    RefPlan {
        columns: &["country", "created", "id", "name", "status"],
        indexes: &["ix_country", "ix_created"],
        params: r#"[{"type":"string"},{"type":"i64"}]"#,
        root: r#"{"op":"key_lookup","table":"c","cols":["name"],"input":{"op":"key_union","inputs":[{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id"]},{"op":"index_scan","index":"ix_created","ranges":[{"upper":[{"value":{"param":1},"inclusive":true}]}],"dir":"forward","cols":["id"]}]}}"#,
        args: r#"["ES","30"]"#,
        rows: r#"[["Ana"],["Bea"],["Cid"],["Dan"]]"#,
    },
    // key_intersect of an index scan and a table scan.
    RefPlan {
        columns: &["country", "id", "status"],
        indexes: &["ix_country"],
        params: r#"[{"type":"string"},{"type":"i64"}]"#,
        root: r#"{"op":"key_intersect","inputs":[{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["id"]},{"op":"table_scan","table":"c","ranges":[{"lower":[{"value":{"param":1},"inclusive":true}]}],"dir":"backward","cols":["id"]}]}"#,
        args: r#"["ES","3"]"#,
        rows: r#"[["3"],["4"]]"#,
    },
];
