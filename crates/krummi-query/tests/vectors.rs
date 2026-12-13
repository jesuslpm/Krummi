//! The vectors in queries, T1 of the 17.4 run (VQ1–VQ4, VQ12–VQ14 of the vectors in queries PRD): the vector
//! parameters and their forms (AC-VQ8), the distance operand and its values, bit for bit those of the exact search of
//! 7.6 (AC-VQ1), the operations over it (AC-VQ2), the errors of the codes of 17.4 that are of types and values (AC-VQ9),
//! the normalized and written forms and the fluent API (AC-VQ10), and the versions of the documents (AC-VQ14).
//!
//! `nearest` and its `k` (T2), the vector indexes and the approximate path (T3), the explanations of 17.4 (T4) and
//! the comparisons (T5) have their own tests. A threshold never uses a vector index (VQ4): AC-VQ2's part over a vector
//! index is T3's; here a threshold gives the same rows with a table scan and with a plan of a 7.2 index.

mod support;

use std::collections::BTreeMap;

use krummi::query::Explain;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, Detail, DocumentCode as C, ErrorKind, IndexDefinition, IndexKey, IndexMode, Nearest,
    Schema, Store, StoreOptions, TableMode, VectorMetric,
};
use krummi_query::fluent::{Column as Projected, VectorConstant, asc, col, count, max, min, table};
use krummi_query::{DocumentKind, ExecuteOptions, json_schema};
use support::schema::valid;

/// The rows of the table `v`.
const ROWS: i64 = 1000;

/// The columns of `v` that are vectors, with their types: `f` (f32), `c` (f32 with the cosine metric), `h` (f16),
/// `q` (i8) and `b` (bit), each with the metrics it admits (VI16).
fn vector_columns() -> Vec<(&'static str, VectorType, Vec<VectorMetric>)> {
    let ty = |element, dimension, cosine| VectorType {
        element,
        dimension,
        cosine,
    };
    vec![
        (
            "f",
            ty(VectorElement::F32, 4, false),
            vec![VectorMetric::L2, VectorMetric::Dot],
        ),
        (
            "c",
            ty(VectorElement::F32, 4, true),
            vec![VectorMetric::Cosine],
        ),
        (
            "h",
            ty(VectorElement::F16, 4, false),
            vec![VectorMetric::L2, VectorMetric::Dot],
        ),
        (
            "q",
            ty(VectorElement::I8, 4, false),
            vec![VectorMetric::L2, VectorMetric::Dot],
        ),
        (
            "b",
            ty(VectorElement::Bit, 16, false),
            vec![VectorMetric::Hamming],
        ),
    ]
}

fn f32s(v: &[f32]) -> Value<'static> {
    Value::Vector(
        v.iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>()
            .into(),
    )
}

fn f16s(bits: &[u16]) -> Value<'static> {
    Value::Vector(
        bits.iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>()
            .into(),
    )
}

fn i8s(elements: &[i8], scale: f32) -> Value<'static> {
    let mut bytes: Vec<u8> = elements.iter().map(|e| *e as u8).collect();
    bytes.extend_from_slice(&scale.to_le_bytes());
    Value::Vector(bytes.into())
}

fn bits(bytes: &[u8]) -> Value<'static> {
    Value::Vector(bytes.to_vec().into())
}

/// Some `f16` values, by their bits: 1, -0.5, 0, 2, 0.25, -3, 0.1 and 1.5.
const F16: [u16; 8] = [
    0x3C00, 0xB800, 0x0000, 0x4000, 0x3400, 0xC200, 0x2E66, 0x3E00,
];

/// The value of the column `name` in the row `id`: a deterministic mix, null in one row of each 17 (another for each
/// column), never zero in `c`.
fn value(name: &str, id: i64) -> Value<'static> {
    let x = |k: i64| ((id * 7919 + k * 104_729) % 201 - 100) as f32 / 16.0;
    let null = |offset: i64| (id + offset) % 17 == 0;
    match name {
        "f" if !null(1) => f32s(&[x(1), x(2), x(3), x(4)]),
        "c" if !null(2) => {
            f32s(&[x(5) + 0.125, x(6), x(7), x(8)].map(|v| if v == 0.0 { 1.0 } else { v }))
        }
        "h" if !null(3) => f16s(&[0, 1, 2, 3].map(|k| F16[((id * 3 + k * 5) % 8) as usize])),
        "q" if !null(4) => i8s(
            &[0, 1, 2, 3].map(|k| ((id * 37 + k * 91) % 256 - 128) as i8),
            [0.5, -0.25, 0.0, 1.5][(id % 4) as usize],
        ),
        "b" if !null(5) => bits(&[(id * 13 % 256) as u8, (id * 29 % 256) as u8]),
        _ => Value::Null,
    }
}

/// A store with `v (id i64 key, f, c, h, q, b, n i32)` holding [`ROWS`] rows; `n` is `id % 250`. With `indexed`, a 7.2
/// index `by_n` over `n`.
fn store(indexed: bool) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let mut columns = vec![Column::new("id", ColumnType::I64).not_null()];
    for (name, ty, _) in vector_columns() {
        columns.push(Column::new(name, ColumnType::Vector(ty)));
    }
    columns.push(Column::new("n", ColumnType::I32));
    let schema = Schema::new(columns, &["id"]);
    let t = write
        .open_table_with("v", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..ROWS {
        let mut row: Vec<(&str, Value)> =
            vec![("id", Value::I64(id)), ("n", Value::I32((id % 250) as i32))];
        for (name, _, _) in vector_columns() {
            row.push((name, value(name, id)));
        }
        write.insert_row(&t, &row).unwrap();
    }
    if indexed {
        let definition = IndexDefinition::new("by_n", vec![IndexKey::new("n")]);
        write
            .create_index(&t, &definition, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// The query vector of each vector column, nonzero.
fn query_vector(name: &str) -> Value<'static> {
    match name {
        "f" | "c" => f32s(&[0.5, -1.0, 0.25, 2.0]),
        "h" => f16s(&[0x3C00, 0xB800, 0x0000, 0x4000]),
        "q" => i8s(&[3, -2, 1, 0], 0.5),
        _ => bits(&[0xA5, 0x0F]),
    }
}

/// The descriptor of the vector parameter of the column of type `ty`.
fn descriptor(ty: &VectorType) -> String {
    format!(
        r#"{{"type":"vector","element":"{}","dim":{}}}"#,
        ty.element.name(),
        ty.dimension
    )
}

/// A `query/1.2` of `v` with the declarations `params` and the root `root`.
fn query(params: &str, root: &str) -> String {
    format!(r#"{{"krummi":"query/1.2","table":"v","params":[{params}],"root":{root}}}"#)
}

/// The distance member `metric` to the parameter `to`.
fn distance(metric: VectorMetric, to: usize) -> String {
    format!(r#""distance":{{"metric":"{metric}","to":{{"param":{to}}}}}"#)
}

/// The rows of the query `doc` with the values `args`.
fn run(store: &Store, doc: &str, args: &[Value<'_>]) -> Vec<Vec<Value<'static>>> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut a = statement.args();
    for (at, v) in args.iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    support::run(store, &statement, &a)
}

/// The distance of each row of `v` from `id`, as the query projects it: `None` for a null distance.
fn projected(
    store: &Store,
    name: &str,
    ty: &VectorType,
    metric: VectorMetric,
    to: &Value<'_>,
) -> BTreeMap<i64, Option<f64>> {
    let doc = query(
        &descriptor(ty),
        &format!(
            r#"{{"op":"project","columns":["id",{{"col":"{name}",{},"as":"d"}}],"input":{{"op":"scan"}}}}"#,
            distance(metric, 0)
        ),
    );
    (run(store, &doc, std::slice::from_ref(to)).into_iter())
        .map(|row| match (&row[0], &row[1]) {
            (Value::I64(id), Value::F64(d)) => (*id, Some(*d)),
            (Value::I64(id), Value::Null) => (*id, None),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// AC-VQ1: the distance of each row, projected, is bit for bit the one the exact search of 7.6 gives it with a `k` of
/// 1000 (with its `-0` as `+0`), for every element type, cosine or not, and every metric each column admits; null when the vector is null, and
/// for every row with a null query vector; never `-0`.
#[test]
fn ac_vq1_distances_are_bit_for_bit_those_of_the_exact_search() {
    let store = store(false);
    for (name, ty, metrics) in vector_columns() {
        for metric in metrics {
            let to = query_vector(name);
            let found = projected(&store, name, &ty, metric, &to);
            assert_eq!(found.len(), ROWS as usize);
            let read = store.read().unwrap();
            let t = read.open_table("v").unwrap();
            let exact = read
                .nearest_exact(&t, name, metric, &Nearest::new(to.clone(), 1000))
                .unwrap();
            let expected: BTreeMap<i64, f64> = (exact.rows.iter())
                .map(|n| match n.key[..] {
                    [Value::I64(id)] => (id, n.distance),
                    _ => panic!("{n:?}"),
                })
                .collect();
            for (id, d) in &found {
                // The exact search may give `-0` for `dot`; a distance is `+0` there (VQ3).
                let want = expected.get(id).map(|d| d + 0.0);
                assert_eq!(
                    d.map(f64::to_bits),
                    want.map(f64::to_bits),
                    "{name} {metric} row {id}"
                );
                assert_eq!(
                    d.is_none(),
                    value(name, *id) == Value::Null,
                    "{name} {metric} row {id}"
                );
                assert!(
                    d.is_none_or(|d| d.to_bits() != (-0.0f64).to_bits()),
                    "{name} {metric}"
                );
            }
            // A null query vector gives a null distance in every row (VQ3).
            let nulls = projected(&store, name, &ty, metric, &Value::Null);
            assert!(nulls.values().all(Option::is_none), "{name} {metric}");
        }
    }
}

/// AC-VQ1: the dot product of orthogonal vectors is `+0`, written and read as `+0` (VQ3).
#[test]
fn ac_vq1_the_dot_product_of_orthogonal_vectors_is_positive_zero() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let ty = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("f", ColumnType::Vector(ty)),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("v", TableMode::CreateNew(&schema))
        .unwrap();
    write
        .insert_row(&t, &[("id", Value::I64(1)), ("f", f32s(&[1.0, 0.0]))])
        .unwrap();
    write.commit().unwrap();
    let found = projected(&store, "f", &ty, VectorMetric::Dot, &f32s(&[0.0, 3.0]));
    assert_eq!(found[&1].map(f64::to_bits), Some(0));
}

/// AC-VQ1 and AC-VQ9: each metric a column does not admit is a `type_mismatch` at `metric`, with the metrics it admits
/// (VQ3, VI16).
#[test]
fn ac_vq1_each_metric_a_column_does_not_admit_is_a_type_mismatch() {
    let store = store(false);
    let read = store.read().unwrap();
    let all = [
        VectorMetric::L2,
        VectorMetric::Dot,
        VectorMetric::Cosine,
        VectorMetric::Hamming,
    ];
    for (name, ty, admitted) in vector_columns() {
        let expected = match name {
            "c" => "cosine",
            "b" => "hamming",
            _ => "l2 o dot",
        };
        for metric in all.into_iter().filter(|m| !admitted.contains(m)) {
            let doc = query(
                &descriptor(&ty),
                &format!(
                    r#"{{"op":"project","columns":[{{"col":"{name}",{},"as":"d"}}],"input":{{"op":"scan"}}}}"#,
                    distance(metric, 0)
                ),
            );
            let error = krummi_query::prepare(&read, &doc).err().unwrap();
            assert_invalid(
                &error,
                C::TypeMismatch,
                "/root/columns/0/distance/metric",
                expected,
                &metric.to_string(),
            );
        }
    }
}

/// That `error` is an invalid document with `code` at `path`, with the texts `expected` and `found`.
fn assert_invalid(error: &krummi::Error, code: C, path: &str, expected: &str, found: &str) {
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{error}");
    assert_eq!(q.path.as_deref(), Some(path), "{error}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{error}");
    assert_eq!(q.found, Some(Detail::text(found)), "{error}");
}

/// What a filter's model passes of a distance.
type Pass = Box<dyn Fn(f64) -> bool>;

/// AC-VQ2: the filters `lt`, `le`, `gt`, `ge`, `eq` and `in` on a distance, with `f64` and `f32` parameters and under
/// `not`, and `is_null`, keep the rows whose projected distance passes them, as SQL would; and the aggregates of a
/// distance are those of its values.
#[test]
fn ac_vq2_filters_and_aggregates_of_a_distance_follow_its_values() {
    let store = store(false);
    let (name, ty) = ("f", vector_columns()[0].1);
    let to = query_vector(name);
    let model = projected(&store, name, &ty, VectorMetric::L2, &to);
    let threshold = {
        let mut values: Vec<f64> = model.values().flatten().copied().collect();
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let ids = |rows: Vec<Vec<Value<'static>>>| -> Vec<i64> {
        rows.into_iter()
            .map(|r| match r[0] {
                Value::I64(id) => id,
                _ => panic!(),
            })
            .collect()
    };
    let filtered = |predicate: &str, ty_t: &str, t: Value<'static>| {
        let doc = query(
            &format!(r#"{},{{"type":"{ty_t}"}}"#, descriptor(&ty)),
            &format!(
                r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
            ),
        );
        ids(run(&store, &doc, &[to.clone(), t]))
    };
    let d = distance(VectorMetric::L2, 0);
    let cases: Vec<(String, Pass)> = vec![
        (
            format!(r#"{{"op":"lt","col":"f",{d},"value":{{"param":1}}}}"#),
            Box::new(move |v| v < threshold),
        ),
        (
            format!(r#"{{"op":"le","col":"f",{d},"value":{{"param":1}}}}"#),
            Box::new(move |v| v <= threshold),
        ),
        (
            format!(r#"{{"op":"gt","col":"f",{d},"value":{{"param":1}}}}"#),
            Box::new(move |v| v > threshold),
        ),
        (
            format!(r#"{{"op":"ge","col":"f",{d},"value":{{"param":1}}}}"#),
            Box::new(move |v| v >= threshold),
        ),
        (
            format!(r#"{{"op":"eq","col":"f",{d},"value":{{"param":1}}}}"#),
            Box::new(move |v| v == threshold),
        ),
        (
            format!(r#"{{"op":"not","arg":{{"op":"lt","col":"f",{d},"value":{{"param":1}}}}}}"#),
            Box::new(move |v| v >= threshold),
        ),
    ];
    for (predicate, pass) in &cases {
        let want: Vec<i64> = (model.iter())
            .filter(|(_, d)| d.is_some_and(pass))
            .map(|(id, _)| *id)
            .collect();
        assert!(!want.is_empty(), "{predicate}");
        assert_eq!(
            filtered(predicate, "f64", Value::F64(threshold)),
            want,
            "{predicate}"
        );
    }
    // An `f32` parameter compares by its exact value (CU5).
    let t32 = threshold as f32;
    let want: Vec<i64> = (model.iter())
        .filter(|(_, d)| d.is_some_and(|d| d < f64::from(t32)))
        .map(|(id, _)| *id)
        .collect();
    let lt = format!(r#"{{"op":"lt","col":"f",{d},"value":{{"param":1}}}}"#);
    assert_eq!(filtered(&lt, "f32", Value::F32(t32)), want);
    // `in` with a list of `f64`, and `is_null`.
    let some: Vec<f64> = model.values().flatten().copied().step_by(97).collect();
    let doc = query(
        &format!(
            r#"{},{{"type":"list","element":{{"type":"f64"}}}}"#,
            descriptor(&ty)
        ),
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"in","col":"f",{d},"values":{{"param":1}}}},"input":{{"op":"scan"}}}}}}"#
        ),
    );
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut args = statement.args();
    args.set(0, to.clone()).unwrap();
    args.set_list(1, Some(some.iter().map(|v| Value::F64(*v)).collect()))
        .unwrap();
    let want: Vec<i64> = (model.iter())
        .filter(|(_, d)| d.is_some_and(|d| some.contains(&d)))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(ids(support::run(&store, &statement, &args)), want);
    let is_null = format!(r#"{{"op":"is_null","col":"f",{d}}}"#);
    let doc = query(
        &descriptor(&ty),
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{is_null},"input":{{"op":"scan"}}}}}}"#
        ),
    );
    let nulls: Vec<i64> = model
        .iter()
        .filter(|(_, d)| d.is_none())
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(ids(run(&store, &doc, std::slice::from_ref(&to))), nulls);
    // The aggregates: `count` of the distances that are not null, `min`, `max`, `sum` and `avg` of their values.
    let doc = query(
        &descriptor(&ty),
        &format!(
            r#"{{"op":"aggregate","aggregates":[{{"fn":"count","col":"f",{d},"as":"n"}},{{"fn":"min","col":"f",{d},"as":"lo"}},{{"fn":"max","col":"f",{d},"as":"hi"}},{{"fn":"sum","col":"f",{d},"as":"s"}},{{"fn":"avg","col":"f",{d},"as":"a"}}],"input":{{"op":"scan"}}}}"#
        ),
    );
    let values: Vec<f64> = model.values().flatten().copied().collect();
    let row = &run(&store, &doc, std::slice::from_ref(&to))[0];
    assert_eq!(row[0], Value::U64(values.len() as u64));
    assert_eq!(
        row[1],
        Value::F64(values.iter().copied().fold(f64::INFINITY, f64::min))
    );
    assert_eq!(
        row[2],
        Value::F64(values.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    );
    let sum: f64 = values.iter().sum();
    let close = |v: &Value<'_>, want: f64| matches!(v, Value::F64(v) if (v - want).abs() <= want.abs() * 1e-12);
    assert!(close(&row[3], sum), "{:?} {sum}", row[3]);
    assert!(close(&row[4], sum / values.len() as f64), "{:?}", row[4]);
}

/// AC-CS8 with null distances (VQ3, CS7): a distance is null in the rows whose vector is null and in every row when the
/// query vector is null; a comparison with it is unknown, so `not` of it is unknown too, `and` with it passes no row and
/// `or` with it passes the rows the other operand passes; `is_null` and `not` of `is_null` are true or false.
#[test]
fn ac_cs8_null_distances_follow_the_logic_of_three_values() {
    let store = store(false);
    let ty = vector_columns()[0].1;
    let d = distance(VectorMetric::L2, 0);
    let model = projected(&store, "f", &ty, VectorMetric::L2, &query_vector("f"));
    let ids = |predicate: &str, to: &Value<'static>| -> Vec<i64> {
        // The query vector, the threshold and `n`'s value, as many as the predicate uses: it uses them in that order.
        let used = 1
            + (1..3)
                .filter(|p| predicate.contains(&format!(r#""param":{p}"#)))
                .count();
        let params = [
            descriptor(&ty),
            r#"{"type":"f64"}"#.to_owned(),
            r#"{"type":"i32"}"#.to_owned(),
        ];
        let doc = query(
            &params[..used].join(","),
            &format!(
                r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
            ),
        );
        let values = [to.clone(), Value::F64(1e9), Value::I32(7)];
        let rows = run(&store, &doc, &values[..used]);
        rows.iter()
            .map(|r| match r[0] {
                Value::I64(id) => id,
                _ => panic!(),
            })
            .collect()
    };
    let lt = format!(r#"{{"op":"lt","col":"f",{d},"value":{{"param":1}}}}"#);
    let n = r#"{"op":"eq","col":"n","value":{"param":2}}"#;
    let is_null = format!(r#"{{"op":"is_null","col":"f",{d}}}"#);
    let cases = [
        lt.clone(),
        format!(r#"{{"op":"not","arg":{lt}}}"#),
        format!(r#"{{"op":"and","args":[{lt},{n}]}}"#),
        format!(r#"{{"op":"or","args":[{lt},{n}]}}"#),
        format!(r#"{{"op":"not","arg":{{"op":"and","args":[{lt},{n}]}}}}"#),
        is_null.clone(),
        format!(r#"{{"op":"not","arg":{is_null}}}"#),
    ];
    // With every distance below the threshold where it is not null, the truth of each case for a row with distance `d`
    // and `n` 7 or not: `None` is unknown.
    let truth = |case: usize, d: Option<f64>, seven: bool| -> Option<bool> {
        let lt = d.map(|_| true);
        let and = |a: Option<bool>, b: bool| match (a, b) {
            (_, false) | (Some(false), _) => Some(false),
            (Some(true), true) => Some(true),
            (None, true) => None,
        };
        let or = |a: Option<bool>, b: bool| match (a, b) {
            (_, true) | (Some(true), _) => Some(true),
            (Some(false), false) => Some(false),
            (None, false) => None,
        };
        match case {
            0 => lt,
            1 => lt.map(|t| !t),
            2 => and(lt, seven),
            3 => or(lt, seven),
            4 => and(lt, seven).map(|t| !t),
            5 => Some(d.is_none()),
            _ => Some(d.is_some()),
        }
    };
    let n_of = |id: i64| id % 250 == 7;
    for (to, nulls) in [(query_vector("f"), false), (Value::Null, true)] {
        for (case, predicate) in cases.iter().enumerate() {
            let want: Vec<i64> = (model.iter())
                .filter(|&(&id, &d)| {
                    let d = if nulls { None } else { d };
                    truth(case, d, n_of(id)) == Some(true)
                })
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(
                ids(predicate, &to),
                want,
                "{predicate}, null query vector {nulls}"
            );
        }
    }
    // The rows with a null vector make the cases differ: some pass `is_null`, none passes `lt` or its `not`.
    assert!(model.values().any(Option::is_none) && model.values().any(Option::is_some));
}

/// VQ3: a distance is a row operand inside a quantifier's `where` (TJ11), and a null distance there acts as any null
/// operand of the row does. Independent verifier's probe.
#[test]
fn vq3_a_distance_is_a_row_operand_in_a_quantifiers_where() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let ty = VectorType {
        element: VectorElement::F32,
        dimension: 2,
        cosine: false,
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("f", ColumnType::Vector(ty)),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::F64),
        ],
        &["id"],
    );
    let w = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    // Row `i` is at distance `i` from the origin, and `n` holds that distance; row 2's array is empty, row 5 is null.
    for id in 0..6i64 {
        let array = if id == 2 {
            r#"{"t":[]}"#
        } else {
            r#"{"t":[1,2]}"#
        };
        let (f, n) = if id == 5 {
            (Value::Null, Value::Null)
        } else {
            (f32s(&[id as f32, 0.0]), Value::F64(id as f64))
        };
        let doc = Value::Json(krummi::table::json::Json::new(array));
        let row = [("id", Value::I64(id)), ("f", f), ("doc", doc), ("n", n)];
        write.insert_row(&w, &row).unwrap();
    }
    write.commit().unwrap();
    // The rows that pass the quantifier with `operand`, which takes the query vector as parameter 0 when it is a distance.
    let ids = |operand: &str, quantifier: &str| -> Vec<i64> {
        let vector = operand.contains("distance");
        let threshold = usize::from(vector);
        let any = format!(
            r#"{{"op":"any","col":"doc","path":["t"],"where":{{"op":"lt",{operand},"value":{{"param":{threshold}}}}}}}"#
        );
        let predicate = match quantifier {
            "not any" => format!(r#"{{"op":"not","arg":{any}}}"#),
            "all" => any.replacen(r#""op":"any""#, r#""op":"all""#, 1),
            _ => any,
        };
        let (params, args) = if vector {
            (
                format!(r#"{},{{"type":"f64"}}"#, descriptor(&ty)),
                vec![f32s(&[0.0, 0.0]), Value::F64(2.5)],
            )
        } else {
            (r#"{"type":"f64"}"#.to_owned(), vec![Value::F64(2.5)])
        };
        let doc = format!(
            r#"{{"krummi":"query/1.2","table":"w","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
        );
        let rows = run(&store, &doc, &args);
        let mut ids: Vec<i64> = rows
            .iter()
            .map(|row| match row[0] {
                Value::I64(id) => id,
                ref other => panic!("{other:?}"),
            })
            .collect();
        ids.sort_unstable();
        ids
    };
    let distance = format!(r#""col":"f",{}"#, distance(VectorMetric::L2, 0));
    for (quantifier, expected) in [
        ("any", vec![0, 1]),
        ("all", vec![0, 1, 2]),
        ("not any", vec![2, 3, 4, 5]),
    ] {
        assert_eq!(ids(&distance, quantifier), expected, "{quantifier}");
        assert_eq!(
            ids(r#""col":"n""#, quantifier),
            expected,
            "{quantifier} of n"
        );
    }
}

/// AC-VQ2: a threshold gives the same rows with a table scan and with a plan of a 7.2 index over another condition of
/// the filter (README; VQ4), and keeps only the rows whose distance passes it. The part over a vector index is T3's.
#[test]
fn ac_vq2_a_threshold_gives_the_same_rows_with_a_table_scan_and_an_index_plan() {
    let ty = vector_columns()[0].1;
    let d = distance(VectorMetric::L2, 0);
    let doc = query(
        &format!(r#"{},{{"type":"i32"}},{{"type":"f64"}}"#, descriptor(&ty)),
        &format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"and","args":[{{"op":"eq","col":"n","value":{{"param":1}}}},{{"op":"lt","col":"f",{d},"value":{{"param":2}}}}]}},"input":{{"op":"scan"}}}}}}"#
        ),
    );
    // A threshold between the distances of the rows with `n` 3, so that it keeps some of them and drops the others.
    let model = projected(
        &store(false),
        "f",
        &ty,
        VectorMetric::L2,
        &query_vector("f"),
    );
    let mut with_n: Vec<(f64, i64)> = (model.iter())
        .filter(|(id, _)| *id % 250 == 3)
        .filter_map(|(id, d)| Some(((*d)?, *id)))
        .collect();
    with_n.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(with_n.len() >= 2, "{with_n:?}");
    let half = with_n.len() / 2;
    let threshold = (with_n[half - 1].0 + with_n[half].0) / 2.0;
    let mut kept: Vec<i64> = with_n.iter().take(half).map(|(_, id)| *id).collect();
    kept.sort_unstable();
    let args = [query_vector("f"), Value::I32(3), Value::F64(threshold)];
    let mut results = Vec::new();
    for indexed in [false, true] {
        let store = store(indexed);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut a = statement.args();
        for (at, v) in args.iter().enumerate() {
            a.set(at, v.clone()).unwrap();
        }
        let explained = krummi_query::explain(&read, &statement, Explain::WithValues(&a)).unwrap();
        assert_eq!(
            explained.contains(r#""op":"index_scan""#),
            indexed,
            "{explained}"
        );
        let rows = support::run(&store, &statement, &a);
        let ids: Vec<i64> = (rows.iter())
            .map(|r| match r[0] {
                Value::I64(id) => id,
                _ => panic!("{r:?}"),
            })
            .collect();
        assert_eq!(ids, kept, "indexed {indexed}");
        results.push(rows);
    }
    assert_eq!(results[0], results[1]);
}

/// AC-VQ9: a plan that projects a distance of a column that is not a vector fails with `type_mismatch` at its element
/// of `columns`, as a query does (VQ3, VQ8).
#[test]
fn ac_vq9_a_plan_projecting_a_distance_of_a_column_that_is_not_a_vector_is_a_type_mismatch() {
    let store = store(false);
    let d = distance(VectorMetric::L2, 0);
    let plan = format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{}],"root":{{"op":"project","columns":[{{"col":"n",{d},"as":"x"}}],"input":{{"op":"table_scan","table":"v","ranges":[{{}}],"dir":"forward","cols":["id","n"]}}}}}}"#,
        support::documents::plan_refs_of(&store, "v", &["id", "n"], &[]),
        descriptor(&vector_columns()[0].1),
    );
    let read = store.read().unwrap();
    assert_invalid(
        &krummi_query::prepare(&read, &plan).err().unwrap(),
        C::TypeMismatch,
        "/root/columns/0",
        "una columna vector sin path, read ni elem",
        "i32",
    );
}

/// AC-VQ9 (VQ4): a plan whose sort keys, or whose aggregates of the same `fn`, repeat a distance fails with
/// `duplicate_name` at the second, as a query does (Codex code review R4).
#[test]
fn ac_vq9_a_plan_repeating_a_distance_is_a_duplicate_name() {
    let store = store(false);
    let d = distance(VectorMetric::L2, 0);
    let plan = |root: String| {
        format!(
            r#"{{"krummi":"plan/1.2","refs":{},"params":[{}],"root":{root}}}"#,
            support::documents::plan_refs_of(&store, "v", &["id", "f"], &[]),
            descriptor(&vector_columns()[0].1),
        )
    };
    let scan = r#"{"op":"table_scan","table":"v","ranges":[{}],"dir":"forward","cols":["id","f"]}"#;
    let read = store.read().unwrap();
    let sort = plan(format!(
        r#"{{"op":"sort","keys":[{{"col":"f",{d}}},{{"col":"f",{d},"desc":true}}],"input":{scan}}}"#
    ));
    let error = krummi_query::prepare(&read, &sort).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::DuplicateName),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/keys/1"),
        "{error}"
    );
    let aggregate = plan(format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"min","col":"f",{d},"as":"a"}},{{"fn":"max","col":"f",{d},"as":"b"}},{{"fn":"min","col":"f",{d},"as":"c"}}],"input":{scan}}}"#
    ));
    let error = krummi_query::prepare(&read, &aggregate).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::DuplicateName),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/aggregates/2"),
        "{error}"
    );
    // Distinct distances, or the same one under distinct functions, prepare.
    let e = distance(VectorMetric::Dot, 0);
    let distinct = [
        format!(r#"{{"op":"sort","keys":[{{"col":"f",{d}}},{{"col":"f",{e}}}],"input":{scan}}}"#),
        format!(
            r#"{{"op":"aggregate","aggregates":[{{"fn":"min","col":"f",{d},"as":"a"}},{{"fn":"max","col":"f",{d},"as":"b"}}],"input":{scan}}}"#
        ),
    ];
    for root in distinct {
        krummi_query::prepare(&read, plan(root)).unwrap();
    }
}

/// AC-VQ2 (VQ4): sort keys order by the distance, the ties in no given order; a projection of a distance is a
/// nullable `f64` column.
#[test]
fn ac_vq2_sort_keys_order_by_the_distance() {
    let store = store(false);
    let (ty, to) = (vector_columns()[4].1, query_vector("b"));
    let model = projected(&store, "b", &ty, VectorMetric::Hamming, &to);
    let d = distance(VectorMetric::Hamming, 0);
    let doc = query(
        &format!(r#"{},{{"type":"u64"}}"#, descriptor(&ty)),
        &format!(
            r#"{{"op":"project","columns":["id",{{"col":"b",{d},"as":"d"}}],"input":{{"op":"limit","count":{{"param":1}},"input":{{"op":"sort","keys":[{{"col":"b",{d},"nulls":"last"}}],"input":{{"op":"scan"}}}}}}}}"#
        ),
    );
    let rows = run(&store, &doc, &[to.clone(), Value::U64(20)]);
    let mut want: Vec<(f64, i64)> = model
        .iter()
        .filter_map(|(id, d)| Some(((*d)?, *id)))
        .collect();
    want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let found: Vec<(f64, i64)> = (rows.iter())
        .map(|r| match (&r[0], &r[1]) {
            (Value::I64(id), Value::F64(d)) => (*d, *id),
            other => panic!("{other:?}"),
        })
        .collect();
    // The 20 smallest distances, each of its row; rows with the same distance come in any order (CU10).
    let distances = |rows: &[(f64, i64)]| rows.iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(distances(&found), distances(&want[..20]));
    assert!(found.iter().all(|(d, id)| model[id] == Some(*d)));
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let column = &statement.columns()[1];
    assert_eq!((column.ty, column.nullable), (ColumnType::F64, true));
    // A whole `sort` gives the distances in order.
    let doc = query(
        &descriptor(&ty),
        &format!(
            r#"{{"op":"project","columns":[{{"col":"b",{d},"as":"d"}}],"input":{{"op":"sort","keys":[{{"col":"b",{d},"desc":true,"nulls":"last"}}],"input":{{"op":"scan"}}}}}}"#
        ),
    );
    let distances: Vec<Option<f64>> = (run(&store, &doc, std::slice::from_ref(&to)).into_iter())
        .map(|r| match r[0] {
            Value::F64(d) => Some(d),
            _ => None,
        })
        .collect();
    let mut sorted: Vec<Option<f64>> = model.values().copied().collect();
    sorted.sort_by(|a, b| match (a, b) {
        (Some(a), Some(b)) => b.total_cmp(a),
        (a, b) => b.is_none().cmp(&a.is_none()).reverse(),
    });
    assert_eq!(distances, sorted);
}

/// The `args` of the execution document of a query with the vector parameters of `descriptors`, rewritten in Krummi's
/// form, or the error of reading them.
fn rewritten_args(descriptors: &[&str], args: &str) -> krummi::Result<String> {
    let columns: Vec<String> = (0..descriptors.len())
        .map(|i| {
            format!(
                r#"{{"col":"x{i}",{},"as":"d{i}"}}"#,
                distance(VectorMetric::L2, i)
            )
        })
        .collect();
    let doc = format!(
        r#"{{"krummi":"execution/1.3","statement":{},"args":{args}}}"#,
        query(
            &descriptors.join(","),
            &format!(
                r#"{{"op":"project","columns":[{}],"input":{{"op":"scan"}}}}"#,
                columns.join(",")
            )
        )
    );
    let out = krummi_query::rewrite(&doc)?;
    Ok(out[out.find(r#","args":"#).unwrap() + 8..out.len() - 1].to_owned())
}

/// AC-VQ8: every form of a vector value (VQ2): `f32` and `f16` elements rounded to the nearest value of their type,
/// once, and written as the shortest number that reads back as the same bits, `-0` read as `+0`; `bit` elements 0 or
/// 1; an `i8` vector as `{"scale", "elements"}`; a null; and the forms that fail with invalid value at `/args/i`.
#[test]
fn ac_vq8_every_form_of_a_vector_value() {
    let f32_2 = r#"{"type":"vector","element":"f32","dim":2}"#;
    let f16_2 = r#"{"type":"vector","element":"f16","dim":2}"#;
    let i8_2 = r#"{"type":"vector","element":"i8","dim":2}"#;
    let bit_8 = r#"{"type":"vector","element":"bit","dim":8}"#;
    let valid = [
        (f32_2, "[0.1,-0]", "[[0.1,0.0]]"),
        (f32_2, "[1e-50,3]", "[[0.0,3.0]]"),
        (f32_2, "[16777217,-2.5e2]", "[[16777216.0,-250.0]]"),
        (f32_2, "null", "[null]"),
        (f16_2, "[0.1,65504]", "[[0.1,65500.0]]"),
        (f16_2, "[-0,1e-10]", "[[0.0,0.0]]"),
        // A decimal just above the midpoint of 1 and 1.0009765625 rounds up, although it reads as that midpoint as
        // an `f64`; the midpoint itself rounds to even.
        (
            f16_2,
            "[1.00048828125000000001,1.00048828125]",
            "[[1.001,1.0]]",
        ),
        (
            f16_2,
            "[1.00146484374999999999,1.00146484375]",
            "[[1.001,1.002]]",
        ),
        // Just below 65520, the midpoint to infinity, is the largest finite `f16`.
        (
            f16_2,
            "[65519.999999999999999,-65519]",
            "[[65500.0,-65500.0]]",
        ),
        (bit_8, "[1,0,1,1,0,0,0,1]", "[[1,0,1,1,0,0,0,1]]"),
        (
            i8_2,
            r#"{"scale":0.5,"elements":[1,-128]}"#,
            r#"[{"scale":0.5,"elements":[1,-128]}]"#,
        ),
        (
            i8_2,
            r#"{"elements":[127,0],"scale":-0}"#,
            r#"[{"scale":0.0,"elements":[127,0]}]"#,
        ),
        (
            i8_2,
            r#"{"scale":-3,"elements":[0,0]}"#,
            r#"[{"scale":-3.0,"elements":[0,0]}]"#,
        ),
        (i8_2, "null", "[null]"),
    ];
    for (ty, arg, want) in valid {
        let got =
            rewritten_args(&[ty], &format!("[{arg}]")).unwrap_or_else(|e| panic!("{arg}: {e}"));
        assert_eq!(got, want, "{ty} {arg}");
    }
    let invalid = [
        (f32_2, r#"["NaN",1]"#),
        (f32_2, r#"[1,"Infinity"]"#),
        (f32_2, r#"["-Infinity",1]"#),
        (f32_2, "[1e39,1]"),
        (f32_2, "[1,2,3]"),
        (f32_2, "[1]"),
        (f32_2, "[true,1]"),
        (f32_2, r#"{"scale":1,"elements":[1,2]}"#),
        (f16_2, "[65520,1]"),
        (f16_2, r#"[1,"NaN"]"#),
        (bit_8, "[1,0,1,1,0,0,0,2]"),
        (bit_8, "[1,0,1,1,0,0,0,1.0]"),
        (bit_8, "[1,0,1]"),
        (i8_2, "[1,2]"),
        (i8_2, r#"{"scale":"NaN","elements":[1,2]}"#),
        (i8_2, r#"{"scale":1e39,"elements":[1,2]}"#),
        (i8_2, r#"{"scale":1,"elements":[128,2]}"#),
        (i8_2, r#"{"scale":1,"elements":[1]}"#),
        (i8_2, r#"{"scale":1}"#),
        (i8_2, r#"{"scale":1,"elements":[1,2],"x":0}"#),
    ];
    for (ty, arg) in invalid {
        let error = rewritten_args(&[f32_2, ty], &format!("[[1,2],{arg}]"))
            .err()
            .unwrap_or_else(|| panic!("{arg}"));
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{arg}: {error}");
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/args/1"),
            "{arg}"
        );
    }
}

/// AC-VQ8: a vector value given through [`krummi_query::Args`] is checked as a column's value (E17): another length,
/// or a NaN, fails with invalid value, and `-0` becomes `+0`.
#[test]
fn ac_vq8_args_check_a_vector_as_a_value_of_its_type() {
    let store = store(false);
    let read = store.read().unwrap();
    let ty = vector_columns()[0].1;
    let doc = query(
        &descriptor(&ty),
        &format!(
            r#"{{"op":"project","columns":[{{"col":"f",{},"as":"d"}}],"input":{{"op":"scan"}}}}"#,
            distance(VectorMetric::Dot, 0)
        ),
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut args = statement.args();
    for bad in [
        f32s(&[1.0, 2.0]),
        f32s(&[1.0, f32::NAN, 0.0, 0.0]),
        Value::I32(1),
    ] {
        let error = args.set(0, bad).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
    }
    args.set(0, f32s(&[-0.0, 1.0, 0.0, 0.0])).unwrap();
    match args.get(0) {
        Some(krummi::query::ArgRef::Scalar(Value::Vector(bytes))) => {
            assert_eq!(bytes[..4], [0, 0, 0, 0])
        }
        other => panic!("{other:?}"),
    }
}

/// AC-VQ9: the rows of the codes of 17.4 that are of the types and the values of vector parameters and distances, each
/// with its code, path, `expected` and `found`.
#[test]
fn ac_vq9_each_type_error_of_a_vector_or_a_distance() {
    let store = store(false);
    let read = store.read().unwrap();
    let f = descriptor(&vector_columns()[0].1);
    let scan = r#"{"op":"scan"}"#;
    let project = |item: &str| format!(r#"{{"op":"project","columns":[{item}],"input":{scan}}}"#);
    let filter = |predicate: &str| {
        format!(
            r#"{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{scan}}}}}"#
        )
    };
    let d = distance(VectorMetric::L2, 0);
    let vector_type = "un vector de f32, f16, i8 o bit, de 1 a 4096 dimensiones (múltiplo de 8 en bit), fuera de una lista";
    let json = |error: &krummi::Error| error.query().unwrap().found.clone();
    // Structure: an invalid descriptor, or a list of vectors, is `invalid_type` with the descriptor.
    for (descriptor, found) in [
        (
            r#"{"type":"vector","element":"f64","dim":4}"#,
            r#"{"type":"vector","element":"f64","dim":4}"#,
        ),
        (
            r#"{"type":"vector","element":"f32","dim":0}"#,
            r#"{"type":"vector","element":"f32","dim":0}"#,
        ),
        (
            r#"{"type":"vector","element":"f32","dim":4097}"#,
            r#"{"type":"vector","element":"f32","dim":4097}"#,
        ),
        (
            r#"{"type":"vector","element":"bit","dim":12}"#,
            r#"{"type":"vector","element":"bit","dim":12}"#,
        ),
        (
            r#"{"type":"list","element":{"type":"vector","element":"f32","dim":4}}"#,
            r#"{"type":"list","element":{"type":"vector","element":"f32","dim":4}}"#,
        ),
    ] {
        let doc = query(
            descriptor,
            &project(&format!(r#"{{"col":"f",{d},"as":"x"}}"#)),
        );
        let error = krummi_query::prepare(&read, &doc).err().unwrap();
        assert_eq!(error.query().unwrap().code, Some(C::InvalidType), "{error}");
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/params/0"),
            "{error}"
        );
        assert_eq!(
            error.query().unwrap().expected,
            Some(Detail::text(vector_type)),
            "{error}"
        );
        assert_eq!(json(&error), Some(Detail::Json(found.into())), "{error}");
    }
    // Structure: a metric that is not one of VQ3 is `invalid_option`; a distance without `col` is `missing_member`.
    let doc = query(
        &f,
        &project(r#"{"col":"f","distance":{"metric":"l1","to":{"param":0}},"as":"x"}"#),
    );
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_invalid(
        &error,
        C::InvalidOption,
        "/root/columns/0/distance/metric",
        "l2, dot, cosine o hamming",
        "l1",
    );
    let doc = query(
        "",
        &format!(
            r#"{{"op":"aggregate","aggregates":[{{"fn":"count",{d},"as":"x"}}],"input":{scan}}}"#
        ),
    );
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_invalid(
        &error,
        C::MissingMember,
        "/root/aggregates/0",
        "col",
        "no member col",
    );
    // Types: a distance on a column that is not a vector, or with `path` or `read`, at the operand.
    let operand = "una columna vector sin path, read ni elem";
    let doc = query(&f, &project(&format!(r#"{{"col":"n",{d},"as":"x"}}"#)));
    assert_invalid(
        &krummi_query::prepare(&read, &doc).err().unwrap(),
        C::TypeMismatch,
        "/root/columns/0",
        operand,
        "i32",
    );
    let doc = query(
        &f,
        &filter(&format!(
            r#"{{"op":"lt","col":"f",{d},"read":{{"type":"f64"}},"value":{{"param":1}}}}"#
        )),
    )
    .replace(r#""params":["#, r#""params":[{"type":"f64"},"#)
    .replace(r#""to":{"param":0}"#, r#""to":{"param":1}"#)
    .replace(r#""value":{"param":1}"#, r#""value":{"param":0}"#);
    assert_invalid(
        &krummi_query::prepare(&read, &doc).err().unwrap(),
        C::TypeMismatch,
        "/root/input/predicate",
        operand,
        "read",
    );
    // A `to` that is not a vector parameter of the column's element and dimension, at `to`, with the descriptors.
    let doc = query(
        r#"{"type":"vector","element":"f32","dim":3}"#,
        &project(&format!(r#"{{"col":"f",{d},"as":"x"}}"#)),
    );
    assert_invalid(
        &krummi_query::prepare(&read, &doc).err().unwrap(),
        C::TypeMismatch,
        "/root/columns/0/distance/to",
        r#"{"type":"vector","element":"f32","dim":4}"#,
        r#"{"type":"vector","element":"f32","dim":3}"#,
    );
    let doc = query(
        r#"{"type":"f32"}"#,
        &project(&format!(r#"{{"col":"f",{d},"as":"x"}}"#)),
    );
    assert_invalid(
        &krummi_query::prepare(&read, &doc).err().unwrap(),
        C::TypeMismatch,
        "/root/columns/0/distance/to",
        r#"{"type":"vector","element":"f32","dim":4}"#,
        r#"{"type":"f32"}"#,
    );
    // A vector parameter outside `to`, at the reference, with the vector's descriptor.
    let doc = query(&f, &filter(r#"{"op":"eq","col":"f","value":{"param":0}}"#));
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::TypeMismatch),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/input/predicate/value"),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text(f.as_str())),
        "{error}"
    );
    // An operation that an `f64` does not admit, or a parameter that is not `f32` or `f64`, at the expression.
    for (predicate, extra) in [
        (
            format!(r#"{{"op":"like","col":"f",{d},"value":{{"param":1}}}}"#),
            r#"{"type":"string"}"#,
        ),
        (
            format!(r#"{{"op":"lt","col":"f",{d},"value":{{"param":1}}}}"#),
            r#"{"type":"i32"}"#,
        ),
    ] {
        let doc = query(&format!("{f},{extra}"), &filter(&predicate));
        let error = krummi_query::prepare(&read, &doc).err().unwrap();
        assert_eq!(
            error.query().unwrap().code,
            Some(C::TypeMismatch),
            "{error}"
        );
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/root/input/predicate"),
            "{error}"
        );
    }
    // Two sort keys, or two aggregates of the same `fn`, with the same distance: `duplicate_name` at the second.
    let doc = query(
        &f,
        &format!(
            r#"{{"op":"sort","keys":[{{"col":"f",{d}}},{{"col":"f",{d},"desc":true}}],"input":{scan}}}"#
        ),
    );
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::DuplicateName),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/keys/1"),
        "{error}"
    );
    let doc = query(
        &f,
        &format!(
            r#"{{"op":"aggregate","aggregates":[{{"fn":"min","col":"f",{d},"as":"a"}},{{"fn":"max","col":"f",{d},"as":"b"}},{{"fn":"min","col":"f",{d},"as":"c"}}],"input":{scan}}}"#
        ),
    );
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::DuplicateName),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/aggregates/2"),
        "{error}"
    );
}

/// AC-VQ9 (VQ13): a zero query vector of a cosine distance fails at execution with invalid value, at the path of what
/// holds the distance, also over an empty table and when explaining with values; at the column `c` of `v`.
#[test]
fn ac_vq9_a_zero_query_vector_of_a_cosine_distance_fails_at_execution() {
    let store = store(false);
    let read = store.read().unwrap();
    let ty = vector_columns()[1].1;
    let d = distance(VectorMetric::Cosine, 0);
    let doc = query(
        &format!(r#"{},{{"type":"u64"}}"#, descriptor(&ty)),
        &format!(
            r#"{{"op":"project","columns":["id",{{"col":"c",{d},"as":"d"}}],"input":{{"op":"limit","count":{{"param":1}},"input":{{"op":"scan"}}}}}}"#
        ),
    );
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&[0.0, -0.0, 0.0, 0.0])).unwrap();
    args.set(1, Value::U64(5)).unwrap();
    let check = |error: krummi::Error| {
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
        let q = error.query().unwrap();
        assert_eq!(q.path.as_deref(), Some("/root/columns/1"), "{error}");
        assert_eq!(
            q.expected,
            Some(Detail::text("un vector no cero (N4)")),
            "{error}"
        );
        assert_eq!(
            q.found,
            Some(Detail::Json("[0.0,0.0,0.0,0.0]".into())),
            "{error}"
        );
    };
    check(
        statement
            .execute(&read, &args, &ExecuteOptions::default())
            .err()
            .unwrap(),
    );
    check(
        krummi_query::explain(&read, &statement, Explain::WithValues(&args))
            .err()
            .unwrap(),
    );
    // With a null `count` too, the distance, before it in the document, fails first: one sequence, in the document's
    // order.
    args.set(1, Value::Null).unwrap();
    check(
        statement
            .execute(&read, &args, &ExecuteOptions::default())
            .err()
            .unwrap(),
    );
    // A null query vector is no error: every distance is null.
    args.set(0, Value::Null).unwrap();
    args.set(1, Value::U64(5)).unwrap();
    let rows = support::run(&store, &statement, &args);
    assert!(rows.iter().all(|r| r[1] == Value::Null));
}

/// AC-VQ10 (VQ12): an operand with a distance goes after the same operand without one, then by metric and by the
/// parameter of `to`, whatever the order of the arguments; `not` of an order comparison of a distance is inverted;
/// and the members are written in their order.
#[test]
fn ac_vq10_distances_normalize_and_are_written_in_their_order() {
    let store = store(false);
    let read = store.read().unwrap();
    let f = descriptor(&vector_columns()[0].1);
    let leaves = [
        r#"{"op":"lt","col":"f","distance":{"to":{"param":1},"metric":"l2"},"value":{"param":2}}"#
            .to_owned(),
        format!(
            r#"{{"op":"lt","col":"f",{},"value":{{"param":2}}}}"#,
            distance(VectorMetric::Dot, 0)
        ),
        format!(
            r#"{{"op":"lt","col":"f",{},"value":{{"param":2}}}}"#,
            distance(VectorMetric::L2, 0)
        ),
        r#"{"op":"is_null","col":"f"}"#.to_owned(),
        format!(
            r#"{{"op":"not","arg":{{"op":"ge","col":"f",{},"value":{{"param":2}}}}}}"#,
            distance(VectorMetric::L2, 1)
        ),
    ];
    let doc = |order: &[usize]| {
        let args: Vec<&str> = order.iter().map(|&i| leaves[i].as_str()).collect();
        format!(
            r#"{{"krummi":"query/1.2","table":"v","params":[{f},{{"name":"w","dim":4,"element":"f32","type":"vector"}},{{"type":"f64"}}],"root":{{"op":"filter","predicate":{{"op":"and","args":[{}]}},"input":{{"op":"scan"}}}}}}"#,
            args.join(",")
        )
    };
    let first = krummi_query::validate(&read, doc(&[0, 1, 2, 3, 4])).unwrap();
    for order in [[4, 3, 2, 1, 0], [2, 0, 4, 1, 3]] {
        assert_eq!(krummi_query::validate(&read, doc(&order)).unwrap(), first);
    }
    let predicate =
        &first[first.find(r#""predicate":"#).unwrap()..first.find(r#","input""#).unwrap()];
    assert_eq!(
        predicate,
        concat!(
            r#""predicate":{"op":"and","args":[{"op":"is_null","col":"f"},"#,
            r#"{"op":"lt","col":"f","distance":{"metric":"l2","to":{"param":0}},"value":{"param":2}},"#,
            r#"{"op":"lt","col":"f","distance":{"metric":"l2","to":{"param":1}},"value":{"param":2}},"#,
            r#"{"op":"lt","col":"f","distance":{"metric":"dot","to":{"param":0}},"value":{"param":2}}]}"#
        ),
        "{first}"
    );
    assert!(
        first.contains(r#"{"type":"vector","element":"f32","dim":4,"name":"w"}"#),
        "{first}"
    );
    assert!(first.starts_with(r#"{"krummi":"query/1.2""#), "{first}");
}

/// AC-VQ10 and AC-CS2 (VQ1): the fluent API writes the document of its JSON, with a vector constant as a vector
/// parameter numbered in the order of the calls, the query vector before the value it is compared with, and its rows
/// are those of the JSON.
#[test]
fn ac_vq10_the_fluent_api_writes_the_document_of_its_json() {
    let store = store(false);
    let to = [0.5f32, -1.0, 0.25, 2.0];
    let built = table("v")
        .filter(
            col("f")
                .distance(VectorMetric::L2, &to)
                .lt(4.0f64)
                .and(col("n").ge(0i32)),
        )
        .sort([asc(col("f").distance(VectorMetric::Dot, &to))])
        .limit(5)
        .project([
            Projected::from("id"),
            col("f").distance(VectorMetric::L2, to.to_vec()).named("d"),
        ]);
    let json = concat!(
        r#"{"krummi":"query/1.2","table":"v","params":[{"type":"vector","element":"f32","dim":4},{"type":"f64"},"#,
        r#"{"type":"i32"},{"type":"vector","element":"f32","dim":4},{"type":"u64"},"#,
        r#"{"type":"vector","element":"f32","dim":4}],"root":{"op":"project","columns":["id","#,
        r#"{"col":"f","distance":{"metric":"l2","to":{"param":5}},"as":"d"}],"input":{"op":"limit","count":{"param":4},"#,
        r#""input":{"op":"sort","keys":[{"col":"f","distance":{"metric":"dot","to":{"param":3}},"desc":false,"#,
        r#""nulls":"first"}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"lt","col":"f","#,
        r#""distance":{"metric":"l2","to":{"param":0}},"value":{"param":1}},{"op":"ge","col":"n","value":{"param":2}}]},"#,
        r#""input":{"op":"scan"}}}}}}"#
    );
    assert_eq!(built.document(), json);
    assert_eq!(krummi_query::rewrite(json).unwrap(), json);
    let read = store.read().unwrap();
    let rows = support::rows(&mut built.run(&read, &ExecuteOptions::default()).unwrap());
    let vector = f32s(&to);
    let from_json = run(
        &store,
        json,
        &[
            vector.clone(),
            Value::F64(4.0),
            Value::I32(0),
            vector.clone(),
            Value::U64(5),
            vector,
        ],
    );
    assert_eq!(rows, from_json);
    assert_eq!(rows.len(), 5);
    // The default names of the aggregates of distances, and a null query vector: one query vector, number 0.
    let null = VectorConstant::null(VectorElement::F32, 4);
    let aggregated = table("v").aggregate([
        count(col("f").distance(VectorMetric::L2, null.clone())),
        min(col("f").distance(VectorMetric::L2, null.clone())),
        max(col("f").distance(VectorMetric::Dot, null)),
    ]);
    let doc = aggregated.document();
    for name in [
        r#""as":"count_f_l2_0""#,
        r#""as":"min_f_l2_0""#,
        r#""as":"max_f_dot_0""#,
    ] {
        assert!(doc.contains(name), "{doc}");
    }
    let rows = support::rows(&mut aggregated.run(&read, &ExecuteOptions::default()).unwrap());
    assert_eq!(rows, [[Value::U64(0), Value::Null, Value::Null]]);
    // Two aggregates of distances that differ only in their query vector are two operands (VQ4): their default names
    // differ, and the query is valid.
    let other = [1.0f32, 0.0, 0.0, 0.0];
    let two = table("v").aggregate([
        min(col("f").distance(VectorMetric::L2, &to)),
        min(col("f").distance(VectorMetric::L2, &other)),
    ]);
    let rows = support::rows(&mut two.run(&read, &ExecuteOptions::default()).unwrap());
    let from_json = run(&store, &two.document(), &[f32s(&to), f32s(&other)]);
    assert_eq!(rows, from_json);
    assert!(
        two.document().contains(r#""as":"min_f_l2_1""#),
        "{}",
        two.document()
    );
}

/// VQ1, VQ4: the default name of an aggregate of a distance numbers its query vector among the aggregates' query
/// vectors, so it does not depend on the order of the calls that built the query; two aggregates of one function over
/// the same distance have one name, as two over the same column do.
#[test]
fn vq1_the_default_name_of_an_aggregate_of_a_distance_does_not_depend_on_the_calls() {
    let store = store(false);
    let read = store.read().unwrap();
    let to = [0.5f32, -1.0, 0.25, 2.0];
    let other = [1.0f32, 0.0, 0.0, 0.0];
    let aggregates = || {
        [
            min(col("f").distance(VectorMetric::L2, &to)),
            min(col("f").distance(VectorMetric::L2, &other)),
            max(col("f").distance(VectorMetric::L2, &to)),
        ]
    };
    let filter_first = table("v").filter(col("n").ge(0i32)).aggregate(aggregates());
    let aggregate_first = table("v").aggregate(aggregates()).filter(col("n").ge(0i32));
    let names = |built: &krummi_query::fluent::QueryBuilder| {
        let mut cursor = built.run(&read, &ExecuteOptions::default()).unwrap();
        let names: Vec<String> = cursor.columns().iter().map(|c| c.name.clone()).collect();
        while cursor.next().unwrap().is_some() {}
        names
    };
    let expected = ["min_f_l2_0", "min_f_l2_1", "max_f_l2_0"];
    assert_eq!(names(&filter_first), expected);
    assert_eq!(names(&aggregate_first), expected);
    // The same function over the same distance twice: one name, as `min(n)` twice.
    let twice = table("v").aggregate([
        min(col("f").distance(VectorMetric::L2, &to)),
        min(col("f").distance(VectorMetric::L2, &to)),
    ]);
    // R3-duplicate-distance-aggregates-now-fail of the T3 review: two aggregates of one function over distances to equal
    // query vectors give the same value, as `min(n)` twice does, and get the same default name, as `min(n)` twice does;
    // `named` tells them apart.
    let plain_twice = table("v").aggregate([min(col("n")), min(col("n"))]);
    let named = table("v").aggregate([
        min(col("f").distance(VectorMetric::L2, &to)),
        min(col("f").distance(VectorMetric::L2, &to)).named("again"),
    ]);
    assert!(named.run(&read, &ExecuteOptions::default()).is_ok());
    for built in [twice, plain_twice] {
        let error = built.run(&read, &ExecuteOptions::default()).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{error}");
        assert_eq!(
            error.query().and_then(|q| q.code),
            Some(krummi::DocumentCode::DuplicateName),
            "{error}"
        );
    }
}

/// VQ1, VQ2: a vector constant of a value that is not a vector fails when it is built, with invalid value; one whose
/// length is past every dimension a vector may have fails when its query is prepared, with `invalid_type`.
#[test]
fn ac_vq10_a_vector_constant_of_another_value_or_dimension_fails() {
    let error = VectorConstant::new(VectorElement::F32, 4, Value::I32(1))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
    assert!(VectorConstant::new(VectorElement::F32, 4, Value::Null).is_ok());
    let store = store(false);
    let read = store.read().unwrap();
    for len in [4097usize, 70_000] {
        let long = vec![1.0f32; len];
        let built = table("v").project([col("f").distance(VectorMetric::L2, long).named("d")]);
        let error = built.run(&read, &ExecuteOptions::default()).err().unwrap();
        assert_eq!(error.query().unwrap().code, Some(C::InvalidType), "{error}");
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/params/0"),
            "{error}"
        );
    }
}

/// AC-VQ14: a construct of 17.4 in a document of an earlier version fails as that version's reader would: a `distance`
/// in a `query/1.1` with `unknown_member`, a vector parameter with `invalid_type`, and an `execution/1.2` whose
/// statement is a `query/1.2` with `unsupported_version` at `/statement/krummi`; and the documents of 17.4 pass their
/// JSON Schemas.
#[test]
fn ac_vq14_constructs_of_17_4_fail_in_earlier_versions() {
    let store = store(false);
    let read = store.read().unwrap();
    let d = distance(VectorMetric::L2, 0);
    let projected = format!(
        r#"{{"op":"project","columns":[{{"col":"f",{d},"as":"x"}}],"input":{{"op":"scan"}}}}"#
    );
    let doc = format!(
        r#"{{"krummi":"query/1.1","table":"v","params":[{{"type":"f64"}}],"root":{projected}}}"#
    );
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(C::UnknownMember),
        "{error}"
    );
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/columns/0/distance"),
        "{error}"
    );
    let doc = r#"{"krummi":"query/1.1","table":"v","params":[{"type":"vector","element":"f32","dim":4}],"root":{"op":"scan"}}"#;
    let error = krummi_query::prepare(&read, doc).err().unwrap();
    assert_invalid(
        &error,
        C::InvalidType,
        "/params/0",
        "a type of a parameter: those of the columns but vectors, or a list of them",
        "vector parameters do not exist",
    );
    let statement = query(r#"{"type":"vector","element":"f32","dim":4}"#, &projected);
    for version in ["execution/1", "execution/1.1", "execution/1.2"] {
        let doc = format!(r#"{{"krummi":"{version}","statement":{statement},"args":[null]}}"#);
        let error = krummi_query::execute(&read, &doc, &ExecuteOptions::default())
            .err()
            .unwrap();
        assert_eq!(
            error.query().unwrap().code,
            Some(C::UnsupportedVersion),
            "{version}: {error}"
        );
        assert_eq!(
            error.query().unwrap().path.as_deref(),
            Some("/statement/krummi"),
            "{version}: {error}"
        );
    }
    let execution =
        format!(r#"{{"krummi":"execution/1.3","statement":{statement},"args":[null]}}"#);
    krummi_query::execute(&read, &execution, &ExecuteOptions::default()).unwrap();
    // The writers write the lowest version: a query of 17.3 stays `query/1.1`, one with a distance is `query/1.2`.
    let plain = r#"{"krummi":"query/1.1","table":"v","params":[],"root":{"op":"scan"}}"#;
    assert_eq!(
        krummi_query::rewrite(plain).unwrap(),
        r#"{"krummi":"query/1","table":"v","params":[],"root":{"op":"scan"}}"#
    );
    assert_eq!(krummi_query::rewrite(&statement).unwrap(), statement);
    assert_eq!(krummi_query::rewrite(&execution).unwrap(), execution);
    // The JSON Schemas take them.
    let schema = |kind| serde_json::from_str::<serde_json::Value>(&json_schema(kind)).unwrap();
    let parse = |doc: &str| serde_json::from_str::<serde_json::Value>(doc).unwrap();
    assert!(valid(&schema(DocumentKind::Query), &parse(&statement)));
    assert!(valid(&schema(DocumentKind::Execution), &parse(&execution)));
    let old = format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":[null]}}"#);
    assert!(!valid(&schema(DocumentKind::Execution), &parse(&old)));
    let key = format!(r#"{{"op":"sort","keys":[{{"col":"f",{d}}}],"input":{{"op":"scan"}}}}"#);
    let aggregate = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"avg","col":"f",{d},"as":"a"}}],"input":{{"op":"filter","predicate":{{"op":"is_null","col":"f",{d}}},"input":{{"op":"scan"}}}}}}"#
    );
    for root in [key, aggregate] {
        let doc = query(
            r#"{"type":"vector","element":"f32","dim":4,"name":"q"}"#,
            &root,
        );
        assert!(valid(&schema(DocumentKind::Query), &parse(&doc)), "{doc}");
    }
}

/// The bounded execution of the query `statement` with the values `args`, a JSON list, at most 100 rows, checked
/// against the JSON Schema of `result`.
fn bounded(store: &Store, statement: &str, args: &str) -> String {
    let read = store.read().unwrap();
    let doc = format!(r#"{{"krummi":"execution/1.3","statement":{statement},"args":{args}}}"#);
    let result = krummi_query::execute_bounded(&read, &doc, 100, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{e}: {doc}"));
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Result)).unwrap();
    assert!(
        valid(&schema, &serde_json::from_str(&result).unwrap()),
        "{result}"
    );
    result
}

/// The texts of the items of the JSON array `text`, which holds no strings with brackets, braces or commas.
fn items(text: &str) -> Vec<&str> {
    let inner = &text[1..text.len() - 1];
    let (mut depth, mut from, mut out) = (0, 0, Vec::new());
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&inner[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    if !inner.is_empty() {
        out.push(&inner[from..]);
    }
    out
}

/// A `query/1` of `v` projecting `columns` of the rows from the `id` of parameter 0 on, by `id`.
fn from_id(columns: &str) -> String {
    format!(
        r#"{{"krummi":"query/1","table":"v","params":[{{"type":"i64"}}],"root":{{"op":"project","columns":{columns},"input":{{"op":"sort","keys":[{{"col":"id"}}],"input":{{"op":"filter","predicate":{{"op":"ge","col":"id","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}}}}}"#
    )
}

/// AC-VQ14 and AC-CS12 with the forms of VQ2 (VQ14): a result with an `i8` vector column is `result/1.1`, without
/// `exact`, and writes each of its values with its scale, `{"scale", "elements"}`, a `-0` scale as `+0`; each vector of
/// every element type it writes reads back as a value of a parameter of its type and is written again with the same
/// bytes. A result without an `i8` column stays `result/1`, its vectors the lists of their elements.
#[test]
fn ac_vq14_a_result_with_an_i8_column_writes_its_scale_in_result_1_1() {
    let store = store(false);
    {
        let mut write = store.write().unwrap();
        let t = write.open_table("v").unwrap();
        let row = [("id", Value::I64(ROWS)), ("q", i8s(&[1, -2, 3, -4], -0.0))];
        write.insert_row(&t, &row).unwrap();
        write.commit().unwrap();
    }
    let from = ROWS - 8;
    let result = bounded(
        &store,
        &from_id(r#"["id","q","f","h","b"]"#),
        &format!(r#"["{from}"]"#),
    );
    assert!(result.starts_with(r#"{"krummi":"result/1.1","#), "{result}");
    assert!(result.ends_with(r#""truncated":false}"#), "{result}");
    assert!(
        result.contains(r#",{"scale":0.0,"elements":[1,-2,3,-4]},null,null,null]"#),
        "{result}"
    );
    let json: serde_json::Value = serde_json::from_str(&result).unwrap();
    let rows = json["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    let types = vector_columns();
    for (row, id) in rows.iter().zip(from..) {
        let Value::Vector(bytes) = value("q", id) else {
            assert_eq!(row[1], serde_json::Value::Null, "{id}");
            continue;
        };
        if id == ROWS {
            continue;
        }
        let elements: Vec<i8> = bytes[..4].iter().map(|b| *b as i8).collect();
        let scale = f32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(
            row[1],
            serde_json::json!({"scale": scale, "elements": elements}),
            "{id}"
        );
    }
    // Each vector, as the value of a parameter of its type, is written again with the same bytes.
    let texts: Vec<Vec<&str>> = items(support::member(&result, "rows").unwrap())
        .into_iter()
        .map(items)
        .collect();
    for (at, name) in [(1, "q"), (2, "f"), (3, "h"), (4, "b")] {
        let (_, ty, _) = types.iter().find(|(n, _, _)| *n == name).unwrap();
        let descriptor = descriptor(ty);
        for row in &texts {
            let args = format!("[{}]", row[at]);
            assert_eq!(
                rewritten_args(&[&descriptor], &args).unwrap(),
                args,
                "{name}"
            );
        }
    }
    // Without an `i8` column, `result/1`.
    let result = bounded(
        &store,
        &from_id(r#"["id","f","h","b"]"#),
        &format!(r#"["{from}"]"#),
    );
    assert!(result.starts_with(r#"{"krummi":"result/1","#), "{result}");
}

/// AC-VQ13 (VQ4, PE16): a comparison ties two rows of an `l2` sort key only when the squares of their Euclidean
/// distances tie, as the sort does: two rows whose distances only round to the same `f64` keep their order, and a
/// candidate that swaps them is not admissible (Codex code review R2).
#[test]
fn ac_vq13_a_comparison_does_not_tie_l2_distances_that_only_round_to_the_same_value() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let ty = vector_columns()[0].1;
    let columns = vec![
        Column::new("id", ColumnType::I64).not_null(),
        Column::new("f", ColumnType::Vector(ty)),
    ];
    let t =
        (write.open_table_with("w", TableMode::CreateNew(&Schema::new(columns, &["id"])))).unwrap();
    // The square of row 0's distance to zero is 2^24 + 2^-28, row 1's 2^24: both distances round to 4096.
    for (id, v) in [
        (0, [4096.0, 2f32.powi(-14), 0.0, 0.0]),
        (1, [4096.0, 0.0, 0.0, 0.0]),
    ] {
        write
            .insert_row(&t, &[("id", Value::I64(id)), ("f", f32s(&v))])
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let doc = format!(
        r#"{{"krummi":"execution/1.3","statement":{{"krummi":"query/1.2","table":"w","params":[{}],"root":{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"f",{}}}],"input":{{"op":"scan"}}}}}}}},"args":[[0,0,0,0]]}}"#,
        descriptor(&ty),
        distance(VectorMetric::L2, 0)
    );
    let compare = || krummi_query::compare(&read, &doc, &doc, &ExecuteOptions::default()).unwrap();
    let same = compare();
    assert!(same.contains(r#""verdict":"admissible""#), "{same}");
    let swapped = krummi_query::with_altered_candidate(|rows| rows.swap(0, 1), compare);
    assert!(
        swapped
            .contains(r#""verdict":"not_admissible","difference":{"kind":"order","position":"0"}"#),
        "{swapped}"
    );
}

/// AC-VQ14 (VQ14): a comparison whose results have an `i8` vector column is `comparison/1.1`, and the row of a
/// difference writes its vectors with their scale; one whose results have none stays `comparison/1`. Both pass the
/// JSON Schema of `comparison`.
#[test]
fn ac_vq14_a_comparison_with_an_i8_column_is_comparison_1_1() {
    let store = store(false);
    let read = store.read().unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Comparison)).unwrap();
    let compare = |columns: &str| {
        let doc = format!(
            r#"{{"krummi":"execution/1","statement":{},"args":["990"]}}"#,
            from_id(columns)
        );
        let out = krummi_query::compare(&read, &doc, &doc, &ExecuteOptions::default()).unwrap();
        assert!(
            valid(&schema, &serde_json::from_str(&out).unwrap()),
            "{out}"
        );
        out
    };
    let same = compare(r#"["id","q"]"#);
    assert!(
        same.starts_with(r#"{"krummi":"comparison/1.1","verdict":"admissible","#),
        "{same}"
    );
    let changed = krummi_query::with_altered_candidate(
        |rows| rows[0][1] = i8s(&[9, 9, 9, 9], 2.0),
        || compare(r#"["id","q"]"#),
    );
    assert!(
        changed.starts_with(r#"{"krummi":"comparison/1.1","verdict":"not_admissible","difference":{"kind":"row","row":["990",{"scale":2.0,"elements":[9,9,9,9]}]}"#),
        "{changed}"
    );
    // Krummi does not read a `comparison/1.1` either (PE22).
    let execution = format!(
        r#"{{"krummi":"execution/1","statement":{},"args":["990"]}}"#,
        from_id(r#"["id"]"#)
    );
    support::not_read_anywhere(&store, &same, &execution);
    let plain = compare(r#"["id","f"]"#);
    assert!(
        plain.starts_with(r#"{"krummi":"comparison/1","verdict":"admissible","#),
        "{plain}"
    );
}

/// AC-VQ14 (VQ14, CU20): a store with a vector index is described as `store/1.2`, each vector index with its `metric`
/// after `col`; without one it keeps its version, `store/1`. The JSON Schema of `store` takes both, and refuses a
/// `metric` before `store/1.2` and a vector index without it from `store/1.2` on.
#[test]
fn ac_vq14_a_store_with_a_vector_index_is_store_1_2_with_its_metric() {
    let store = store(false);
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Store)).unwrap();
    let describe = || {
        let read = store.read().unwrap();
        let described = krummi_query::describe_store(&read).unwrap();
        assert!(
            valid(&schema, &serde_json::from_str(&described).unwrap()),
            "{described}"
        );
        described
    };
    let before = describe();
    assert!(before.starts_with(r#"{"krummi":"store/1","#), "{before}");
    assert!(before.ends_with(r#""vector_indexes":[]}]}"#), "{before}");
    {
        let mut write = store.write().unwrap();
        let t = write.open_table("v").unwrap();
        for (name, column, metric) in [
            ("v_f", "f", VectorMetric::Dot),
            ("v_c", "c", VectorMetric::Cosine),
        ] {
            let definition = krummi::VectorIndexDefinition::new(name, column, metric);
            write
                .create_vector_index(&t, &definition, IndexMode::CreateNew)
                .unwrap();
        }
        write.commit().unwrap();
    }
    store.wait_vector_idle();
    let after = describe();
    let read = store.read().unwrap();
    let t = read.describe_table("v").unwrap();
    let id = |name: &str| {
        let index = t.vector_indexes().iter().find(|i| i.name == name).unwrap();
        format!("{:016x}", index.id)
    };
    assert!(after.starts_with(r#"{"krummi":"store/1.2","#), "{after}");
    let indexes: Vec<String> = (t.vector_indexes().iter())
        .map(|i| match i.name.as_str() {
            "v_f" => format!(
                r#"{{"name":"v_f","id":"{}","col":"f","metric":"dot"}}"#,
                id("v_f")
            ),
            _ => format!(
                r#"{{"name":"v_c","id":"{}","col":"c","metric":"cosine"}}"#,
                id("v_c")
            ),
        })
        .collect();
    let want = format!(r#""vector_indexes":[{}]}}]}}"#, indexes.join(","));
    assert!(after.ends_with(&want), "{after}");
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    let earlier = after.replace(r#""krummi":"store/1.2""#, r#""krummi":"store/1.1""#);
    assert!(!valid(&schema, &value(&earlier)), "{earlier}");
    let without = after.replace(r#","metric":"dot""#, "");
    assert!(!valid(&schema, &value(&without)), "{without}");
    let unknown = after.replace(r#""metric":"dot""#, r#""metric":"far""#);
    assert!(!valid(&schema, &value(&unknown)), "{unknown}");
    let old = without
        .replace(r#","metric":"cosine""#, "")
        .replace(r#""krummi":"store/1.2""#, r#""krummi":"store/1""#);
    assert!(valid(&schema, &value(&old)), "{old}");
}

/// R3 of the vector query performance review (S3): an execution of an `l2` distance on an `f32` column prepares the
/// query vector's elements in `f64` once, eight bytes each, and counts them in its memory before it prepares them; a
/// `dot` distance on the same column prepares nothing more.
#[test]
fn a_prepared_f32_l2_query_counts_in_the_execution_memory() {
    let store = store(false);
    let read = store.read().unwrap();
    let ty = vector_columns()[0].1;
    let memory = |metric| {
        let d = distance(metric, 0);
        let doc = query(
            &descriptor(&ty),
            &format!(
                r#"{{"op":"project","columns":["id",{{"col":"f",{d},"as":"d"}}],"input":{{"op":"scan"}}}}"#
            ),
        );
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        args.set(0, query_vector("f")).unwrap();
        let options = ExecuteOptions::default();
        let doc =
            krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&doc).unwrap();
        let bytes = doc["diagnostics"]["execution"]["memory_bytes"].as_str();
        bytes
            .and_then(|b| b.parse::<u64>().ok())
            .unwrap_or_else(|| panic!("{doc}"))
    };
    assert_eq!(
        memory(VectorMetric::L2),
        memory(VectorMetric::Dot) + 8 * u64::from(ty.dimension)
    );
}
