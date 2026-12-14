//! The stored norm of a cosine column (NV6 and AC-NV4 of the vector kernels PRD): the exact search, the distances of
//! the queries and the vector index use the norm each row stores, so none is computed again for a row read; a stored
//! norm that is zero, a NaN or an infinity is damage where its distance is computed, and nothing where a filter
//! discards its row first; the index worker's batch that reads it fails, leaving the index as it was and the row
//! pending (VI13).
//!
//! The count of norms computed again is every thread's, so the tests of this file run one at a time.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use krummi::table::testing::{row_norms, store_norm};
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, ErrorKind, FilterCondition, IndexMode, Nearest, Schema, Store, StoreOptions, TableMode,
    VectorIndexDefinition, VectorIndexState, VectorMetric,
};
use krummi_query::ExecuteOptions;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const DIM: u16 = 8;
/// Enough rows for the index to train (MIN_TRAINING_ROWS).
const ROWS: i64 = 12_000;
/// The row whose stored norm a test damages, in `cat` 1; every other row is in `cat` 0.
const DAMAGED: i64 = ROWS;

fn vector(values: &[f32]) -> Value<'static> {
    Value::Vector(
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
            .into(),
    )
}

/// The vector of row `id`: one of 16 clusters, with a small spread, never zero.
fn point(id: i64) -> Value<'static> {
    let cluster = (id % 16) as f32;
    let spread = ((id * 7919) % 101) as f32 / 101.0;
    let values: Vec<f32> = (0..DIM)
        .map(|d| cluster + 1.0 + if d % 2 == 0 { spread } else { -spread } * 0.5 + d as f32 * 0.1)
        .collect();
    vector(&values)
}

fn query_vector() -> Value<'static> {
    vector(&[3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0])
}

/// The table `t` with `ROWS` rows, `cat` 0, and the cosine column `v`.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let ty = VectorType {
        element: VectorElement::F32,
        dimension: DIM,
        cosine: true,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("cat", ColumnType::I64),
            Column::new("v", ColumnType::Vector(ty)),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("cat", Value::I64(0)),
            ("v", point(id)),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// Inserts the row `DAMAGED`, in `cat` 1, storing `norm` with its vector instead of the vector's norm.
fn insert_damaged(store: &Store, norm: f64) {
    let mut write = store.write().unwrap();
    let t = write.open_table("t").unwrap();
    store_norm(Some(norm));
    let row = [
        ("id", Value::I64(DAMAGED)),
        ("cat", Value::I64(1)),
        ("v", point(DAMAGED)),
    ];
    let inserted = write.insert_row(&t, &row);
    store_norm(None);
    inserted.unwrap();
    write.commit().unwrap();
}

fn create_index(store: &Store) {
    let mut write = store.write().unwrap();
    let t = write.open_table("t").unwrap();
    let definition = VectorIndexDefinition::new("near", "v", VectorMetric::Cosine);
    write
        .create_vector_index(&t, &definition, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
}

fn info(store: &Store) -> krummi::VectorIndexInfo {
    let read = store.read().unwrap();
    let t = read.open_table("t").unwrap();
    read.vector_index_info(&t, "near").unwrap()
}

/// Waits until the index is ready with no pending row; searches through it past 100 rows that pass.
fn ready(store: &Store) {
    store.set_vector_search_threshold(Some(100));
    let start = Instant::now();
    loop {
        store.wait_vector_idle();
        let info = info(store);
        if info.state == VectorIndexState::Ready && info.pending == 0 {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "{info:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The exact search, or the search through the index `near` when `approximate`, of the 10 rows nearest to the query
/// vector, with `filter`.
fn search(
    store: &Store,
    approximate: bool,
    filter: Vec<FilterCondition<'static>>,
) -> krummi::Result<krummi::Neighbours> {
    let read = store.read().unwrap();
    let t = read.open_table("t").unwrap();
    let query = Nearest::new(query_vector(), 10).with_filter(filter);
    if approximate {
        read.nearest(&t, "near", &query)
    } else {
        read.nearest_exact(&t, "v", VectorMetric::Cosine, &query)
    }
}

fn cat_zero() -> Vec<FilterCondition<'static>> {
    vec![FilterCondition::Equal {
        column: "cat",
        value: Value::I64(0),
    }]
}

const DISTANCE: &str = r#"{"metric":"cosine","to":{"param":0}}"#;
const VECTOR: &str = r#"{"type":"vector","element":"f32","dim":8}"#;
/// The condition on `cat`, at the parameter 1.
const CAT: &str = r#"{"op":"eq","col":"cat","value":{"param":1}}"#;

/// The queries of `t` with a cosine distance, each with its declarations and its values: a projection, a threshold, a
/// sort key, an exact `nearest` and one that may go through the index. With `cat`, each first keeps the rows of that
/// `cat`.
fn queries(cat: Option<i64>) -> Vec<(String, Vec<Value<'static>>)> {
    let (input, cat_param, cat_value) = match cat {
        Some(cat) => (
            format!(r#"{{"op":"filter","predicate":{CAT},"input":{{"op":"scan"}}}}"#),
            r#",{"type":"i64"}"#.to_owned(),
            vec![Value::I64(cat)],
        ),
        None => (r#"{"op":"scan"}"#.to_owned(), String::new(), vec![]),
    };
    let doc = |params: &str, root: String| {
        format!(
            r#"{{"krummi":"query/1.2","table":"t","params":[{VECTOR}{cat_param}{params}],"root":{root}}}"#
        )
    };
    let next = 1 + cat_value.len();
    let args = |more: Vec<Value<'static>>| {
        let mut args = vec![query_vector()];
        args.extend(cat_value.iter().cloned());
        args.extend(more);
        args
    };
    let project = |input: &str| {
        format!(
            r#"{{"op":"project","columns":["id",{{"col":"v","distance":{DISTANCE},"as":"d"}}],"input":{input}}}"#
        )
    };
    // One filter: the condition on `cat` first, then the threshold.
    let lt = format!(r#"{{"op":"lt","col":"v","distance":{DISTANCE},"value":{{"param":{next}}}}}"#);
    let predicate = match cat {
        Some(_) => format!(r#"{{"op":"and","args":[{CAT},{lt}]}}"#),
        None => lt,
    };
    let threshold = format!(r#"{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}"#);
    let sorted = format!(
        r#"{{"op":"project","columns":["id"],"input":{{"op":"sort","keys":[{{"col":"v","distance":{DISTANCE}}}],"input":{input}}}}}"#
    );
    let nearest = |approximate: bool| {
        project(&format!(
            r#"{{"op":"nearest","col":"v","distance":{DISTANCE},"k":{{"param":{next}}},"approximate":{approximate},"input":{input}}}"#
        ))
    };
    vec![
        (doc("", project(&input)), args(vec![])),
        (
            doc(r#",{"type":"f64"}"#, project(&threshold)),
            args(vec![Value::F64(0.5)]),
        ),
        (doc("", sorted), args(vec![])),
        (
            doc(r#",{"type":"u64"}"#, nearest(false)),
            args(vec![Value::U64(10)]),
        ),
        (
            doc(r#",{"type":"u64"}"#, nearest(true)),
            args(vec![Value::U64(10)]),
        ),
    ]
}

/// The rows the query `doc` gives with `values`, every column of each read; or its error.
fn run(store: &Store, doc: &str, values: &[Value<'static>]) -> krummi::Result<usize> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut args = statement.args();
    for (at, value) in values.iter().enumerate() {
        args.set(at, value.clone()).unwrap();
    }
    let mut cursor = statement.execute(&read, &args, &ExecuteOptions::default())?;
    let mut rows = 0;
    while let Some(row) = cursor.next()? {
        for at in 0..row.len() {
            assert_ne!(row.value(at), None);
        }
        rows += 1;
    }
    Ok(rows)
}

/// AC-NV4: searching, querying with a cosine distance, training the index and searching through it compute no norm of
/// a row read: every one comes from the row.
#[test]
fn ac_nv4_no_norm_of_a_row_read_is_computed_again() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let store = store();
    let before = row_norms();
    let exact = search(&store, false, vec![]).unwrap();
    assert_eq!(exact.rows.len(), 10);
    for (doc, values) in queries(None).iter().chain(&queries(Some(0))) {
        assert!(run(&store, doc, values).unwrap() > 0, "{doc}");
    }
    create_index(&store);
    ready(&store);
    let through = search(&store, true, vec![]).unwrap();
    assert!(!through.exact);
    assert_eq!(through.rows.len(), 10);
    for (doc, values) in queries(None).iter().chain(&queries(Some(0))) {
        assert!(run(&store, doc, values).unwrap() > 0, "{doc}");
    }
    assert_eq!(row_norms(), before);
}

/// AC-NV4: a row whose stored norm is zero, a NaN or an infinity fails the exact search, every query that computes its
/// distance and the search through the index that evaluates it, with the class of damage; a filter that discards it
/// first fails none; the worker's batch that reads it fails, so the index stays as it was and the row stays pending.
#[test]
fn ac_nv4_a_damaged_stored_norm_is_damage_where_its_distance_is_computed() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    for norm in [0.0, f64::NAN, f64::INFINITY] {
        let store = store();
        create_index(&store);
        ready(&store);
        let before = info(&store);
        insert_damaged(&store, norm);

        // The worker reads the row and its batch fails, again at each retry: the row stays pending, where a batch that
        // skipped it would leave none.
        let failed = store.vector_failures();
        let start = Instant::now();
        while store.vector_failures() < failed + 2 {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "the batch never failed twice: {norm}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let after = info(&store);
        assert_eq!(after.state, VectorIndexState::Ready, "{norm}");
        assert_eq!(after.pending, 1, "{norm}");
        assert_eq!(after.lists, before.lists, "{norm}");
        assert_eq!(
            after.rows_against_trained, before.rows_against_trained,
            "{norm}"
        );

        for approximate in [false, true] {
            let error = search(&store, approximate, vec![]).unwrap_err();
            assert_eq!(
                error.kind(),
                ErrorKind::Damaged,
                "{norm} {approximate}: {error}"
            );
            let kept = search(&store, approximate, cat_zero()).unwrap();
            assert_eq!(kept.rows.len(), 10, "{norm} {approximate}");
        }
        for (doc, values) in queries(None) {
            let error = run(&store, &doc, &values).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Damaged, "{norm}: {doc}: {error}");
        }
        for (doc, values) in queries(Some(0)) {
            assert!(run(&store, &doc, &values).unwrap() > 0, "{norm}: {doc}");
        }
    }
}
