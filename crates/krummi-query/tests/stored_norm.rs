//! The stored norm of a cosine column (NV6 and AC-NV4 of the vector kernels PRD): the exact search, the distances of
//! the queries and the vector index use the norm each row stores, so none is computed again for a row read; a stored
//! norm that is zero, a NaN or an infinity is damage where its distance is computed, and nothing where a filter
//! discards its row first; the index worker's batch that reads it fails, leaving the index as it was and the row
//! pending (VI13).
//!
//! The count of norms computed again is every thread's, so the tests of this file run one at a time.

mod support;

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use krummi::query::ExecutionLimits;
use krummi::table::testing::{row_norms, store_norm};
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, ErrorKind, FilterCondition, IndexDefinition, IndexKey, IndexMode, Nearest, Schema,
    Store, StoreOptions, TableMode, VectorIndexDefinition, VectorIndexState, VectorMetric,
};
use krummi_query::ExecuteOptions;
use support::documents::plan_refs_of;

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

/// The rows of the table `s`: enough that a sort of them spills past [`SMALL`].
const SMALL_ROWS: i64 = 2_000;
/// The memory limit under which a sort of `s` spills.
const SMALL: u64 = 64 << 10;
/// The memory limit under which the union of `nv6_a_union_past_its_memory_keeps_the_stored_norm` spills.
const SPILLED_UNION: u64 = 4 << 10;

/// The table `s` with `SMALL_ROWS` rows, `cat` the `id` modulo 100, `tag` the `id`, the cosine column `v`, and the
/// indexes `ix` on `cat` and `iy` on `tag` that include `v`; in a store on disk at `folder`, or a temporary one. With `damaged`, the row 0 stores the norm 0 with its vector,
/// in the row and in its entry of `ix`.
fn small_store(folder: Option<&Path>, damaged: bool) -> Store {
    let store = match folder {
        Some(folder) => Store::open(folder, &StoreOptions::default()).unwrap(),
        None => Store::open_temporary(&StoreOptions::default()).unwrap(),
    };
    let ty = VectorType {
        element: VectorElement::F32,
        dimension: DIM,
        cosine: true,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("cat", ColumnType::I64),
            Column::new("tag", ColumnType::I64),
            Column::new("v", ColumnType::Vector(ty)),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let s = write
        .open_table_with("s", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new("ix", vec![IndexKey::new("cat")]).with_included(&["tag", "v"]);
    write.create_index(&s, &ix, IndexMode::CreateNew).unwrap();
    let iy = IndexDefinition::new("iy", vec![IndexKey::new("tag")]).with_included(&["cat", "v"]);
    write.create_index(&s, &iy, IndexMode::CreateNew).unwrap();
    for id in 0..SMALL_ROWS {
        let row = [
            ("id", Value::I64(id)),
            ("cat", Value::I64(id % 100)),
            ("tag", Value::I64(id)),
            ("v", point(id)),
        ];
        store_norm((damaged && id == 0).then_some(0.0));
        let inserted = write.insert_row(&s, &row);
        store_norm(None);
        inserted.unwrap();
    }
    write.commit().unwrap();
    store
}

/// A `plan/1.2` over `s` that reads `id` and `v`, through `indexes`, with the query vector at the parameter 0 and
/// `root`.
fn small_plan(store: &Store, indexes: &[&str], root: &str) -> String {
    let columns: &[&str] = match indexes {
        [] => &["id", "v"],
        _ => &["cat", "id", "v"],
    };
    format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{VECTOR}],"root":{root}}}"#,
        plan_refs_of(store, "s", columns, indexes)
    )
}

/// The projection of `id` and of the cosine distance of `v` as `d`, over `input`.
fn project_distance(input: &str) -> String {
    format!(
        r#"{{"op":"project","columns":["id",{{"col":"v","distance":{DISTANCE},"as":"d"}}],"input":{input}}}"#
    )
}

const TABLE_SCAN: &str =
    r#"{"op":"table_scan","table":"s","ranges":[{}],"dir":"forward","cols":["id","v"]}"#;
const INDEX_SCAN: &str =
    r#"{"op":"index_scan","index":"ix","ranges":[{}],"dir":"forward","cols":["id","v"]}"#;
/// [`TABLE_SCAN`] sorted by `id`, the greatest first.
const SORTED: &str = r#"{"op":"sort","keys":[{"col":"id","desc":true}],"input":{"op":"table_scan","table":"s","ranges":[{}],"dir":"forward","cols":["id","v"]}}"#;

/// The rows the plan or query `doc` gives with the query vector `query` under `options`, by `id`; or its error.
fn small_rows(
    store: &Store,
    doc: &str,
    query: Value<'static>,
    options: &ExecuteOptions,
) -> krummi::Result<Vec<Vec<Value<'static>>>> {
    small_rows_with(store, doc, &[query], options)
}

/// The rows the plan or query `doc` gives with the values `values` under `options`, by `id`; or its error.
fn small_rows_with(
    store: &Store,
    doc: &str,
    values: &[Value<'static>],
    options: &ExecuteOptions,
) -> krummi::Result<Vec<Vec<Value<'static>>>> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut args = statement.args();
    for (at, value) in values.iter().enumerate() {
        args.set(at, value.clone()).unwrap();
    }
    let mut cursor = statement.execute(&read, &args, options)?;
    let mut rows = Vec::new();
    while let Some(row) = cursor.next()? {
        rows.push(row.values().into_iter().map(Value::into_owned).collect());
    }
    rows.sort_by_key(|r: &Vec<Value<'static>>| match r.first() {
        Some(Value::I64(id)) => *id,
        _ => i64::MIN,
    });
    Ok(rows)
}

fn spilling() -> ExecuteOptions {
    spilling_at(SMALL)
}

/// The options of an execution whose memory limit is `bytes`.
fn spilling_at(bytes: u64) -> ExecuteOptions {
    ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(bytes),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    }
}

/// NV6: an aggregate of a plan over a cosine distance fails with the class of damage on a row whose stored norm is
/// damaged, as the same aggregate of a query does, instead of aggregating a null in its place.
#[test]
fn nv6_an_aggregate_of_a_plan_fails_on_a_damaged_stored_norm() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let store = small_store(None, true);
    let aggregate = format!(
        r#"{{"op":"aggregate","aggregates":[{{"fn":"sum","col":"v","distance":{DISTANCE},"as":"s"}}],"input":{TABLE_SCAN}}}"#
    );
    let plan = small_plan(&store, &[], &aggregate);
    let query = format!(
        r#"{{"krummi":"query/1.2","table":"s","params":[{VECTOR}],"root":{{"op":"aggregate","aggregates":[{{"fn":"sum","col":"v","distance":{DISTANCE},"as":"s"}}],"input":{{"op":"scan"}}}}}}"#
    );
    for doc in [plan, query] {
        let error = small_rows(&store, &doc, query_vector(), &ExecuteOptions::default());
        assert_eq!(
            error.map_err(|e| e.kind()).unwrap_err(),
            ErrorKind::Damaged,
            "{doc}"
        );
    }
}

/// NV6: a plan that reads the cosine column from an index that includes it, or from a sort that spilled it, uses the
/// norm the column stores, computing none again and giving the distances a table scan gives; and fails with the class
/// of damage on a row whose stored norm is damaged.
#[test]
fn nv6_an_index_entry_and_a_spilled_sort_keep_the_stored_norm() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // The sort needs more memory than the limit: without a folder to spill to, it fails.
    let temporary = small_store(None, false);
    let doc = small_plan(&temporary, &[], &project_distance(SORTED));
    let error = small_rows(&temporary, &doc, query_vector(), &spilling()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    for damaged in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let store = small_store(Some(tmp.path()), damaged);
        let scanned = small_rows(
            &store,
            &small_plan(&store, &[], &project_distance(TABLE_SCAN)),
            query_vector(),
            &ExecuteOptions::default(),
        );
        for (indexes, input, options) in [
            (&["ix"][..], INDEX_SCAN, ExecuteOptions::default()),
            (&[][..], SORTED, spilling()),
        ] {
            let doc = small_plan(&store, indexes, &project_distance(input));
            let before = row_norms();
            let rows = small_rows(&store, &doc, query_vector(), &options);
            match damaged {
                false => {
                    let rows = rows.unwrap_or_else(|e| panic!("{e}: {doc}"));
                    assert_eq!(rows.len(), SMALL_ROWS as usize, "{doc}");
                    assert_eq!(&rows, scanned.as_ref().unwrap(), "{doc}");
                    assert_eq!(row_norms(), before, "a norm computed again: {doc}");
                }
                true => {
                    let error = rows.map_err(|e| e.kind()).unwrap_err();
                    assert_eq!(error, ErrorKind::Damaged, "{doc}");
                }
            }
        }
        if damaged {
            assert_eq!(
                scanned.map_err(|e| e.kind()).unwrap_err(),
                ErrorKind::Damaged
            );
        }
    }
}

/// VQ3, NV6: a cosine distance to a null query vector is null on every row, also on one whose stored norm is damaged,
/// since no distance is computed: neither a query nor a plan fails.
#[test]
fn nv6_a_null_query_vector_computes_no_distance_and_checks_no_norm() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let store = small_store(None, true);
    let query = format!(
        r#"{{"krummi":"query/1.2","table":"s","params":[{VECTOR}],"root":{}}}"#,
        project_distance(r#"{"op":"scan"}"#)
    );
    let plan = small_plan(&store, &[], &project_distance(TABLE_SCAN));
    for doc in [query, plan] {
        let rows = small_rows(&store, &doc, Value::Null, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}: {doc}"));
        assert_eq!(rows.len(), SMALL_ROWS as usize, "{doc}");
        assert!(rows.iter().all(|r| r[1] == Value::Null), "{doc}");
    }
}

/// NV6: a query whose predicate is a union of two indexes gives its rows with the distances a table scan gives,
/// computing no norm again, also past its memory, where it keeps its rows in a key set, which holds each cosine
/// vector with the norm the column stores; and fails with the class of damage on a row whose stored norm is damaged.
/// The key set gives its rows without the values it keeps for itself, which are not the query's distances.
#[test]
fn nv6_a_union_past_its_memory_keeps_the_stored_norm() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let union = format!(
        r#"{{"krummi":"query/1.2","table":"s","params":[{VECTOR},{{"type":"i64"}},{{"type":"i64"}}],"root":{}}}"#,
        project_distance(
            r#"{"op":"filter","predicate":{"op":"or","args":[{"op":"eq","col":"cat","value":{"param":1}},{"op":"ge","col":"tag","value":{"param":2}}]},"input":{"op":"scan"}}"#
        )
    );
    let values = [query_vector(), Value::I64(0), Value::I64(1_900)];
    // Past the limit the union keeps its rows in a key set that spills: without a folder to spill to, it fails.
    let temporary = small_store(None, false);
    let error =
        small_rows_with(&temporary, &union, &values, &spilling_at(SPILLED_UNION)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    for damaged in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let store = small_store(Some(tmp.path()), damaged);
        let scanned = small_rows(
            &store,
            &small_plan(&store, &[], &project_distance(TABLE_SCAN)),
            query_vector(),
            &ExecuteOptions::default(),
        );
        for options in [ExecuteOptions::default(), spilling_at(SPILLED_UNION)] {
            let before = row_norms();
            let rows = small_rows_with(&store, &union, &values, &options);
            match damaged {
                false => {
                    let rows = rows.unwrap_or_else(|e| panic!("{e}"));
                    let want: Vec<_> = (scanned.as_ref().unwrap().iter())
                        .filter(|r| matches!(r[0], Value::I64(id) if id % 100 == 0 || id >= 1_900))
                        .cloned()
                        .collect();
                    assert_eq!(rows.len(), 119);
                    assert_eq!(rows, want);
                    assert_eq!(row_norms(), before, "a norm computed again");
                }
                true => {
                    let error = rows.map_err(|e| e.kind()).unwrap_err();
                    assert_eq!(error, ErrorKind::Damaged);
                }
            }
        }
    }
}
