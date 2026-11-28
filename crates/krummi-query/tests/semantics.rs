//! The semantics of filters, sorts, limits, projections and aggregates (CU8–CU12 of the single-table queries PRD):
//! AC-CU4 and AC-CS8 against a reference model that compares in the order of N5 with the three-valued logic, AC-CU5,
//! AC-CU6 and AC-CU7.

mod support;

use std::borrow::Cow;
use std::cmp::Ordering;

use krummi::ids::Uuid;
use krummi::table::collation::fold;
use krummi::table::value::{ColumnType, Decimal, UuidOrder, Value, VectorElement, VectorType};
use krummi::{Collation, Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::ExecuteOptions;
use support::{rows, s};

/// The columns of the table of AC-CU4: their names and how the model compares them.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Float,
    Text(Collation),
    Uuid(UuidOrder),
    Int,
}

const COLUMNS: [(&str, Kind); 6] = [
    ("f", Kind::Float),
    ("t", Kind::Text(Collation::Binary)),
    ("ci", Kind::Text(Collation::Ci)),
    ("ai", Kind::Text(Collation::CiAi)),
    ("u", Kind::Uuid(UuidOrder::SqlServer)),
    ("n", Kind::Int),
];

const FLOATS: [f64; 7] = [
    -0.0,
    0.0,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    -1.5,
    2.0,
];
const TEXTS: [&str; 6] = ["a", "A", "á", "B", "Ñ", "ñ"];

fn uuid(i: u8) -> Uuid {
    let mut b = [0u8; 16];
    // Bytes that order differently in RFC 9562 and in SQL Server.
    b[0] = i;
    b[10] = 255 - i;
    Uuid(b)
}

/// The value of a column in the row `id`: a null in one row of every 5.
fn value(id: i64, column: usize) -> Value<'static> {
    if (id + column as i64) % 5 == 0 {
        return Value::Null;
    }
    let i = id as usize;
    match COLUMNS[column].1 {
        Kind::Float => Value::F64(FLOATS[i % FLOATS.len()]),
        Kind::Text(_) => s(TEXTS[(i * 7 + column) % TEXTS.len()]),
        Kind::Uuid(_) => Value::Uuid(uuid((i % 9) as u8)),
        Kind::Int => Value::I32((i % 11) as i32 - 5),
    }
}

const ROWS: i64 = 60;

fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let mut columns = vec![Column::new("id", ColumnType::I64).not_null()];
    for (name, kind) in COLUMNS {
        columns.push(match kind {
            Kind::Float => Column::new(name, ColumnType::F64),
            Kind::Text(c) => Column::new(name, ColumnType::String).with_collation(c),
            Kind::Uuid(o) => Column::new(name, ColumnType::Uuid(o)),
            Kind::Int => Column::new(name, ColumnType::I32),
        });
    }
    let table = write
        .open_table_with("m", TableMode::CreateNew(&Schema::new(columns, &["id"])))
        .unwrap();
    for id in 0..ROWS {
        let mut row = vec![("id", Value::I64(id))];
        for (c, (name, _)) in COLUMNS.iter().enumerate() {
            row.push((name, value(id, c)));
        }
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The model's order of two values of a column, not null (N5).
fn order(kind: Kind, a: &Value<'_>, b: &Value<'_>) -> Ordering {
    match (kind, a, b) {
        (Kind::Float, Value::F64(x), Value::F64(y)) => {
            let rank = |v: f64| if v.is_nan() { (1, 0.0) } else { (0, v + 0.0) };
            let (rx, ry) = (rank(*x), rank(*y));
            rx.0.cmp(&ry.0).then(rx.1.partial_cmp(&ry.1).unwrap())
        }
        (Kind::Text(c), Value::String(x), Value::String(y)) => fold(c, x).cmp(&fold(c, y)),
        (Kind::Uuid(UuidOrder::SqlServer), Value::Uuid(x), Value::Uuid(y)) => {
            let key =
                |u: &Uuid| [10, 11, 12, 13, 14, 15, 8, 9, 7, 6, 5, 4, 3, 2, 1, 0].map(|i| u.0[i]);
            key(x).cmp(&key(y))
        }
        (Kind::Uuid(_), Value::Uuid(x), Value::Uuid(y)) => x.0.cmp(&y.0),
        (Kind::Int, Value::I32(x), Value::I32(y)) => x.cmp(y),
        _ => panic!("values of the column"),
    }
}

/// The model's three-valued result of `op` on a column value and a parameter.
fn holds(kind: Kind, op: &str, v: &Value<'_>, p: &Value<'_>) -> Option<bool> {
    if *v == Value::Null || *p == Value::Null {
        return None;
    }
    let o = order(kind, v, p);
    Some(match op {
        "eq" => o == Ordering::Equal,
        "lt" => o == Ordering::Less,
        "le" => o != Ordering::Greater,
        "gt" => o == Ordering::Greater,
        "ge" => o != Ordering::Less,
        other => panic!("the model has no comparison {other}"),
    })
}

fn ids(store: &Store, doc: &str, set: impl Fn(&mut krummi_query::Args)) -> Vec<i64> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut args = statement.args();
    set(&mut args);
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    rows(&mut cursor)
        .into_iter()
        .map(|r| match r[0] {
            Value::I64(id) => id,
            _ => panic!("an id"),
        })
        .collect()
}

fn param_type(kind: Kind) -> &'static str {
    match kind {
        Kind::Float => "f64",
        Kind::Text(_) => "string",
        Kind::Uuid(_) => "uuid",
        Kind::Int => "i32",
    }
}

#[test]
fn ac_cu4_ac_cs8_each_comparison_in_and_is_null_against_the_model() {
    let store = store();
    for (c, (name, kind)) in COLUMNS.iter().enumerate() {
        let ty = param_type(*kind);
        let probes: Vec<Value<'static>> = (0..12).map(|id| value(id, c)).collect();
        for op in ["eq", "lt", "le", "gt", "ge"] {
            for p in &probes {
                // The comparison and its negation: `not` of unknown is unknown, so both drop the nulls.
                for negated in [false, true] {
                    let leaf = format!(r#"{{"op":"{op}","col":"{name}","value":{{"param":0}}}}"#);
                    let predicate = if negated {
                        format!(r#"{{"op":"not","arg":{leaf}}}"#)
                    } else {
                        leaf
                    };
                    let doc = format!(
                        r#"{{"krummi":"query/1","table":"m","params":[{{"type":"{ty}"}}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
                    );
                    let got = ids(&store, &doc, |a| a.set(0, p.clone()).unwrap());
                    let expected: Vec<i64> = (0..ROWS)
                        .filter(|&id| {
                            holds(*kind, op, &value(id, c), p).map(|b| b != negated) == Some(true)
                        })
                        .collect();
                    assert_eq!(got, expected, "{name} {op} {p:?} not={negated}");
                }
            }
        }
        // in, with repeated values, an empty list and a null list; is_null.
        let in_doc = format!(
            r#"{{"krummi":"query/1","table":"m","params":[{{"type":"list","element":{{"type":"{ty}"}}}}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"in","col":"{name}","values":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}"#
        );
        let list: Vec<Value<'static>> = probes
            .iter()
            .filter(|v| **v != Value::Null)
            .take(3)
            .cloned()
            .collect();
        let got = ids(&store, &in_doc, |a| {
            let mut twice = list.clone();
            twice.extend(list.clone());
            a.set_list(0, Some(twice)).unwrap()
        });
        let expected: Vec<i64> = (0..ROWS)
            .filter(|&id| {
                list.iter()
                    .any(|p| holds(*kind, "eq", &value(id, c), p) == Some(true))
            })
            .collect();
        assert_eq!(got, expected, "{name} in");
        assert!(ids(&store, &in_doc, |a| a.set_list(0, Some(vec![])).unwrap()).is_empty());
        assert!(ids(&store, &in_doc, |a| a.set_list(0, None).unwrap()).is_empty());
        let not_in = in_doc.replace(
            &format!(r#"{{"op":"in","col":"{name}","values":{{"param":0}}}}"#),
            &format!(r#"{{"op":"not","arg":{{"op":"in","col":"{name}","values":{{"param":0}}}}}}"#),
        );
        // `not in` an empty list: true for every row, nulls included; `not in` a null list: unknown everywhere.
        assert_eq!(
            ids(&store, &not_in, |a| a.set_list(0, Some(vec![])).unwrap()).len() as i64,
            ROWS
        );
        assert!(ids(&store, &not_in, |a| a.set_list(0, None).unwrap()).is_empty());
        let is_null = format!(
            r#"{{"krummi":"query/1","table":"m","params":[],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"is_null","col":"{name}"}},"input":{{"op":"scan"}}}}}}}}"#
        );
        let expected: Vec<i64> = (0..ROWS)
            .filter(|&id| value(id, c) == Value::Null)
            .collect();
        assert_eq!(ids(&store, &is_null, |_| {}), expected, "{name} is_null");
    }
}

#[test]
fn ac_cs8_and_and_or_follow_the_three_valued_logic() {
    let store = store();
    // n < 0 or f > 0, and its negation: rows where either is unknown and the other false are in neither.
    let doc = |negated: bool| {
        let or = r#"{"op":"or","args":[{"op":"lt","col":"n","value":{"param":0}},{"op":"gt","col":"f","value":{"param":1}}]}"#;
        let predicate = if negated {
            format!(r#"{{"op":"not","arg":{or}}}"#)
        } else {
            or.to_owned()
        };
        format!(
            r#"{{"krummi":"query/1","table":"m","params":[{{"type":"i32"}},{{"type":"f64"}}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
        )
    };
    let set = |a: &mut krummi_query::Args| {
        a.set(0, Value::I32(0)).unwrap();
        a.set(1, Value::F64(0.0)).unwrap();
    };
    let model = |id: i64| {
        let a = holds(Kind::Int, "lt", &value(id, 5), &Value::I32(0));
        let b = holds(Kind::Float, "gt", &value(id, 0), &Value::F64(0.0));
        match (a, b) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        }
    };
    let yes: Vec<i64> = (0..ROWS).filter(|&id| model(id) == Some(true)).collect();
    let no: Vec<i64> = (0..ROWS).filter(|&id| model(id) == Some(false)).collect();
    assert_eq!(ids(&store, &doc(false), set), yes);
    assert_eq!(ids(&store, &doc(true), set), no);
    assert!(
        yes.len() + no.len() < ROWS as usize,
        "some rows are unknown"
    );
}

#[test]
fn ac_cu4_sorts_by_each_column_both_ways_with_the_nulls_first_last_and_by_default() {
    let store = store();
    for (c, (name, kind)) in COLUMNS.iter().enumerate() {
        for desc in [false, true] {
            for nulls in [Some("first"), Some("last"), None] {
                let nulls_member = nulls.map_or(String::new(), |n| format!(r#","nulls":"{n}""#));
                let doc = format!(
                    r#"{{"krummi":"query/1","table":"m","params":[],"root":{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"{name}","desc":{desc}{nulls_member}}},{{"col":"id"}}],"input":{{"op":"scan"}}}}}}}}"#
                );
                let mut expected: Vec<i64> = (0..ROWS).collect();
                let last = nulls == Some("last");
                expected.sort_by(|&x, &y| {
                    let (a, b) = (value(x, c), value(y, c));
                    let by_value = match (&a, &b) {
                        (Value::Null, Value::Null) => Ordering::Equal,
                        (Value::Null, _) => {
                            if last {
                                Ordering::Greater
                            } else {
                                Ordering::Less
                            }
                        }
                        (_, Value::Null) => {
                            if last {
                                Ordering::Less
                            } else {
                                Ordering::Greater
                            }
                        }
                        _ => {
                            let o = order(*kind, &a, &b);
                            if desc { o.reverse() } else { o }
                        }
                    };
                    by_value.then(x.cmp(&y))
                });
                assert_eq!(
                    ids(&store, &doc, |_| {}),
                    expected,
                    "{name} desc={desc} nulls={nulls:?}"
                );
            }
        }
    }
}

#[test]
fn ac_cu5_the_cursor_describes_and_gives_the_columns_of_its_result() {
    let store = store();
    let read = store.read().unwrap();
    let projected = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"m","params":[],"root":{"op":"project","columns":["ci","id"],"input":{"op":"sort","keys":[{"col":"n"},{"col":"id"}],"input":{"op":"scan"}}}}"#,
    )
    .unwrap();
    let args = projected.args();
    let mut cursor = projected
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let columns: Vec<(String, ColumnType, bool, Option<Collation>)> = cursor
        .columns()
        .iter()
        .map(|c| (c.name.clone(), c.ty, c.nullable, c.collation))
        .collect();
    assert_eq!(
        columns,
        [
            (
                "ci".to_owned(),
                ColumnType::String,
                true,
                Some(Collation::Ci)
            ),
            ("id".to_owned(), ColumnType::I64, false, None)
        ]
    );
    let got = rows(&mut cursor);
    assert_eq!(got.len() as i64, ROWS);
    assert!(got.iter().all(|r| r.len() == 2));
    let all = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"m","params":[],"root":{"op":"scan"}}"#,
    )
    .unwrap();
    let names: Vec<String> = all.columns().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["id", "f", "t", "ci", "ai", "u", "n"]);
}

#[test]
fn ac_cu6_limit_and_offset_give_their_windows() {
    let store = support::numbers(10);
    let doc = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"},{"type":"u64"}],"root":{"op":"project","columns":["id"],"input":{"op":"limit","count":{"param":0},"offset":{"param":1},"input":{"op":"sort","keys":[{"col":"id"}],"input":{"op":"scan"}}}}}"#;
    let window = |count: u64, offset: u64| {
        ids(&store, doc, |a| {
            a.set(0, Value::U64(count)).unwrap();
            a.set(1, Value::U64(offset)).unwrap();
        })
    };
    assert!(window(0, 0).is_empty());
    assert_eq!(window(1, 0), [0]);
    assert_eq!(window(1, 1), [1]);
    assert_eq!(window(10, 0), (0..10).collect::<Vec<_>>());
    assert_eq!(window(20, 0), (0..10).collect::<Vec<_>>());
    assert_eq!(window(3, 8), [8, 9]);
    assert!(window(3, 10).is_empty());
    assert!(window(3, 11).is_empty());
    assert!(window(u64::MAX, u64::MAX).is_empty());
    assert_eq!(window(u64::MAX, 9), [9]);
    // Without a sort, the window has its size.
    let unsorted = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"scan"}}}"#;
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, unsorted).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(4)).unwrap();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 4);
}

/// The one row of the aggregates of `aggregates` over the rows of `table` that `predicate` (or all) keeps.
fn aggregate(
    store: &Store,
    table: &str,
    aggregates: &str,
    predicate: Option<&str>,
) -> krummi::Result<Vec<Value<'static>>> {
    let input = match predicate {
        Some(p) => format!(r#"{{"op":"filter","predicate":{p},"input":{{"op":"scan"}}}}"#),
        None => r#"{"op":"scan"}"#.to_owned(),
    };
    let doc = format!(
        r#"{{"krummi":"query/1","table":"{table}","params":[],"root":{{"op":"aggregate","aggregates":[{aggregates}],"input":{input}}}}}"#
    );
    let read = store.read()?;
    let statement = krummi_query::prepare(&read, &doc)?;
    let args = statement.args();
    let mut cursor = statement.execute(&read, &args, &ExecuteOptions::default())?;
    let batch = cursor.next_batch()?;
    Ok(batch
        .row(0)
        .unwrap()
        .values()
        .into_iter()
        .map(Value::into_owned)
        .collect())
}

#[test]
fn ac_cu7_aggregates_over_zero_rows_nulls_ci_ai_vectors_and_json() {
    let store = store();
    let all = r#"{"fn":"count","as":"n"},{"fn":"count","col":"f","as":"cf"},{"fn":"min","col":"n","as":"lo"},{"fn":"max","col":"n","as":"hi"},{"fn":"sum","col":"n","as":"s"},{"fn":"avg","col":"n","as":"a"}"#;
    // Zero rows: count 0, the others null.
    let none = aggregate(&store, "m", all, Some(r#"{"op":"is_null","col":"id"}"#)).unwrap();
    assert_eq!(
        none,
        [
            Value::U64(0),
            Value::U64(0),
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null
        ]
    );
    // Only nulls of `n`: the rows where it is null.
    let nulls = aggregate(&store, "m", all, Some(r#"{"op":"is_null","col":"n"}"#)).unwrap();
    assert_eq!(nulls[0], Value::U64(12));
    assert_eq!(
        &nulls[2..],
        [Value::Null, Value::Null, Value::Null, Value::Null]
    );
    // min and max of ci_ai text: a stored text of one of the rows with the least and the greatest folded form.
    let texts = aggregate(
        &store,
        "m",
        r#"{"fn":"min","col":"ai","as":"lo"},{"fn":"max","col":"ai","as":"hi"}"#,
        None,
    )
    .unwrap();
    let forms: Vec<String> = (0..ROWS)
        .filter_map(|id| match value(id, 3) {
            Value::String(t) => Some(fold(Collation::CiAi, &t).into_owned()),
            _ => None,
        })
        .collect();
    let (lo, hi) = (forms.iter().min().unwrap(), forms.iter().max().unwrap());
    match (&texts[0], &texts[1]) {
        (Value::String(a), Value::String(b)) => {
            assert_eq!(fold(Collation::CiAi, a), lo.as_str());
            assert_eq!(fold(Collation::CiAi, b), hi.as_str());
        }
        other => panic!("{other:?}"),
    }
    // count over vector and JSON columns.
    let vstore = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = vstore.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new(
                "v",
                ColumnType::Vector(VectorType {
                    element: VectorElement::F32,
                    dimension: 1,
                    cosine: false,
                }),
            ),
            Column::new("j", ColumnType::Json),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    write
        .insert_row(
            &t,
            &[
                ("id", Value::I64(1)),
                ("v", Value::Vector(Cow::Owned(1f32.to_le_bytes().to_vec()))),
                (
                    "j",
                    Value::Json(krummi::table::json::Json::new("{\"a\":1}")),
                ),
            ],
        )
        .unwrap();
    write.insert_row(&t, &[("id", Value::I64(2))]).unwrap();
    write.commit().unwrap();
    assert_eq!(
        aggregate(
            &vstore,
            "w",
            r#"{"fn":"count","col":"v","as":"a"},{"fn":"count","col":"j","as":"b"}"#,
            None
        )
        .unwrap(),
        [Value::U64(1), Value::U64(1)]
    );
    let error = aggregate(&vstore, "w", r#"{"fn":"min","col":"v","as":"a"}"#, None)
        .err()
        .unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::TypeMismatch)
    );
}

/// A store with `x (id i64, i i64, u u64, f f64, d decimal(38, 0))` and `values` in the rows.
fn numeric(
    values: &[(
        Value<'static>,
        Value<'static>,
        Value<'static>,
        Value<'static>,
    )],
) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("i", ColumnType::I64),
            Column::new("u", ColumnType::U64),
            Column::new("f", ColumnType::F64),
            Column::new(
                "d",
                ColumnType::Decimal {
                    precision: 38,
                    scale: 0,
                },
            ),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("x", TableMode::CreateNew(&schema))
        .unwrap();
    for (id, (i, u, f, d)) in values.iter().enumerate() {
        write
            .insert_row(
                &t,
                &[
                    ("id", Value::I64(id as i64)),
                    ("i", i.clone()),
                    ("u", u.clone()),
                    ("f", f.clone()),
                    ("d", d.clone()),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

#[test]
fn ac_cu7_sums_and_averages_at_the_extremes_and_their_overflows() {
    let dec = |m: i128| {
        Value::Decimal(Decimal {
            mantissa: m,
            scale: 0,
        })
    };
    let nines = 10i128.pow(38) - 1;
    let store = numeric(&[
        (
            Value::I64(i64::MAX),
            Value::U64(u64::MAX),
            Value::F64(1e308),
            dec(nines),
        ),
        (
            Value::I64(i64::MAX),
            Value::U64(1),
            Value::F64(1e308),
            dec(1),
        ),
        (
            Value::I64(i64::MIN),
            Value::U64(0),
            Value::F64(-1e308),
            dec(-1),
        ),
        (
            Value::I64(i64::MIN),
            Value::Null,
            Value::F64(-1e308),
            dec(-nines),
        ),
        (Value::I64(1), Value::Null, Value::F64(1.0), dec(0)),
    ]);
    // The exact sum fits even though partial sums would not.
    assert_eq!(
        aggregate(&store, "x", r#"{"fn":"sum","col":"i","as":"s"},{"fn":"sum","col":"f","as":"t"},{"fn":"sum","col":"d","as":"e"},{"fn":"avg","col":"f","as":"m"},{"fn":"avg","col":"d","as":"a"}"#, None).unwrap(),
        [
            Value::I64(-1),
            Value::F64(1.0),
            Value::Decimal(Decimal { mantissa: 0, scale: 0 }),
            Value::F64(0.2),
            Value::Decimal(Decimal { mantissa: 0, scale: 0 }),
        ]
    );
    // A sum past u64, i64 or 38 digits fails with invalid value, naming the aggregate: all of `u`, and the rows above
    // zero of `i` (i64::MAX twice and 1) and of `d` (10^38 - 1 and 1).
    let positive = |col: &str, ty: &str| {
        format!(
            r#"{{"krummi":"query/1","table":"x","params":[{ty}],"root":{{"op":"aggregate","aggregates":[{{"fn":"sum","col":"{col}","as":"over"}}],"input":{{"op":"filter","predicate":{{"op":"gt","col":"{col}","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}"#
        )
    };
    let read = store.read().unwrap();
    let failure = |doc: &str, zero: Option<Value<'static>>| {
        let statement = krummi_query::prepare(&read, doc).unwrap();
        let mut args = statement.args();
        if let Some(zero) = zero {
            args.set(0, zero).unwrap();
        }
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        cursor.next_batch().err().unwrap()
    };
    let all_u = r#"{"krummi":"query/1","table":"x","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"sum","col":"u","as":"over"}],"input":{"op":"scan"}}}"#;
    for error in [
        failure(all_u, None),
        failure(&positive("i", r#"{"type":"i64"}"#), Some(Value::I64(0))),
        failure(
            &positive("d", r#"{"type":"decimal","precision":38,"scale":0}"#),
            Some(Value::Decimal(Decimal {
                mantissa: 0,
                scale: 0,
            })),
        ),
    ] {
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        let q = error.query().unwrap();
        assert_eq!(q.found, Some(krummi::Detail::text("over")));
        assert_eq!(q.path.as_deref(), Some("/root/aggregates/0"));
    }
    // NaN and infinities of floats.
    let special = numeric(&[
        (
            Value::Null,
            Value::Null,
            Value::F64(f64::INFINITY),
            Value::Null,
        ),
        (
            Value::Null,
            Value::Null,
            Value::F64(f64::NEG_INFINITY),
            Value::Null,
        ),
    ]);
    let r = aggregate(
        &special,
        "x",
        r#"{"fn":"sum","col":"f","as":"s"},{"fn":"avg","col":"f","as":"a"}"#,
        None,
    )
    .unwrap();
    assert!(
        matches!(r[0], Value::F64(v) if v.is_nan()) && matches!(r[1], Value::F64(v) if v.is_nan())
    );
    let inf = numeric(&[(
        Value::Null,
        Value::Null,
        Value::F64(f64::INFINITY),
        Value::Null,
    )]);
    assert_eq!(
        aggregate(&inf, "x", r#"{"fn":"sum","col":"f","as":"s"}"#, None).unwrap(),
        [Value::F64(f64::INFINITY)]
    );
}
