//! The `nearest` through a vector index, T3 of the 17.4 run (VQ6, VQ7, VQ8, VQ9 and VQ17 of the vectors in queries
//! PRD): the planner gives a query's `nearest` with `"approximate": true` the vector index of its column with its metric,
//! and the search goes through it past the threshold of VI6 (AC-VQ4) whatever the filter (AC-VQ5) and the index's state
//! (AC-VQ6); a threshold never uses it (AC-VQ2); a plan's `nearest` names it in `index` (AC-VQ11); and the keys of the
//! rows that pass are charged to the memory budget and spill (VQ17).
//!
//! The path an execution took is what its cursor says (VQ11) and its explanation with execution writes (VQ10).

mod support;

use krummi::query::{ExecutionLimits, Explain, NearestPath};
use krummi::table::json::{Json, JsonRead, JsonStep};
use krummi::table::reranked;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ElementKey, ErrorKind, IndexDefinition,
    IndexElements, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
    VectorIndexDefinition, VectorIndexState, VectorMetric,
};
use krummi_query::{CancelToken, ExecuteOptions, Statement};
use support::documents::plan_refs_of;
use support::s;

const DIM: usize = 4;

/// The query vector of the tests.
const QUERY: [f32; DIM] = [50.0, 50.0, 50.0, 50.0];

/// The distance member, `l2` to the parameter 0.
const DISTANCE: &str = r#""distance":{"metric":"l2","to":{"param":0}}"#;

/// The declarations of the query vector and of `k`.
const PARAMS: &str = r#"{"type":"vector","element":"f32","dim":4},{"type":"u64"}"#;

/// A number from 0 to 99.99 that `id` and `salt` decide, spread over the range.
fn spread(id: i64, salt: u64) -> f32 {
    let mut x = (id as u64).wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x % 10_000) as f32 / 100.0
}

/// The vector of row `id`: null when `id % 50` is 7.
fn vector_of(id: i64) -> Option<[f32; DIM]> {
    (id % 50 != 7).then(|| std::array::from_fn(|d| spread(id, d as u64)))
}

fn f32s(v: &[f32]) -> Value<'static> {
    Value::Vector(
        v.iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>()
            .into(),
    )
}

/// The Euclidean distance from `v` to [`QUERY`], its squares summed in `f64`.
fn distance_of(v: [f32; DIM]) -> f64 {
    (0..DIM)
        .map(|i| {
            let d = f64::from(v[i]) - f64::from(QUERY[i]);
            d * d
        })
        .sum::<f64>()
        .sqrt()
}

/// The vector column `v`'s type.
fn vector_type() -> VectorType {
    VectorType {
        element: VectorElement::F32,
        dimension: DIM as u16,
        cosine: false,
    }
}

/// A temporary store with `p (id i64 key, v vector f32 4, w vector f32 4, g i32, name string, doc json)` holding
/// `rows` rows and the vector index `near` over `v` with `l2`, ready, unless `index` is false. `g` is `id % 100`, `w` is
/// `v`, `name` is `"name {id}"`, and `doc` is `{"n": id % 10, "tags": ["t{id % 4}", "all"]}`; it has the index `by_g`
/// over `g`. The threshold of VI6 is `threshold`, and a training counts at least the rows it needs.
fn store(rows: i64, threshold: u64, index: bool) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    fill(&store, rows, threshold, index);
    store
}

/// The table of [`store`] in `store`.
fn fill(store: &Store, rows: i64, threshold: u64, index: bool) {
    store.set_vector_search_threshold(Some(threshold));
    if rows < 10_000 {
        store.set_vector_training_rows(Some(10_000));
    }
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector_type())),
            Column::new("w", ColumnType::Vector(vector_type())),
            Column::new("g", ColumnType::I32),
            Column::new("name", ColumnType::String),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        insert(&mut write, &p, id, vector_of(id));
    }
    let by_g = IndexDefinition::new("by_g", vec![IndexKey::new("g")]);
    write.create_index(&p, &by_g, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    if index {
        create_index(store, "near", "v", VectorMetric::L2);
        wait_state(store, VectorIndexState::Ready);
    }
}

fn insert(
    write: &mut krummi::WriteTransaction<'_>,
    p: &krummi::WriteTable<'_>,
    id: i64,
    vector: Option<[f32; DIM]>,
) {
    let vector = vector.map_or(Value::Null, |v| f32s(&v));
    let doc = format!(r#"{{"n":{},"tags":["t{}","all"]}}"#, id % 10, id % 4);
    let row = [
        ("id", Value::I64(id)),
        ("v", vector.clone()),
        ("w", vector),
        ("g", Value::I32((id % 100) as i32)),
        ("name", s(&format!("name {id}"))),
        ("doc", Value::Json(Json::new(&doc))),
    ];
    write.insert_row(p, &row).unwrap();
}

fn create_index(store: &Store, name: &str, column: &str, metric: VectorMetric) {
    let mut write = store.write().unwrap();
    let p = write.open_table("p").unwrap();
    let definition = VectorIndexDefinition::new(name, column, metric);
    write
        .create_vector_index(&p, &definition, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
}

fn drop_index(store: &Store, name: &str) {
    let mut write = store.write().unwrap();
    let p = write.open_table("p").unwrap();
    write.drop_index(&p, name).unwrap();
    write.commit().unwrap();
}

fn info(store: &Store) -> krummi::VectorIndexInfo {
    let read = store.read().unwrap();
    let p = read.open_table("p").unwrap();
    read.vector_index_info(&p, "near").unwrap()
}

/// Waits until the worker is idle with the index `near` in `state` and, for a ready index, without pending rows.
fn wait_state(store: &Store, state: VectorIndexState) {
    let start = std::time::Instant::now();
    loop {
        store.wait_vector_idle();
        let info = info(store);
        if info.state == state && (state != VectorIndexState::Ready || info.pending == 0) {
            return;
        }
        assert!(start.elapsed().as_secs() < 300, "{info:?}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A `query/1.2` of `p` giving `id`, `g` and the distance `d` of the `k` (parameter 1) rows nearest to the query vector
/// (parameter 0) among those that meet `predicate` (all without one), with `"approximate": approximate`; `params` are
/// the declarations past the first two.
fn query(predicate: Option<&str>, params: &str, approximate: bool) -> String {
    let input = match predicate {
        Some(p) => format!(r#"{{"op":"filter","predicate":{p},"input":{{"op":"scan"}}}}"#),
        None => r#"{"op":"scan"}"#.to_owned(),
    };
    format!(
        r#"{{"krummi":"query/1.2","table":"p","params":[{PARAMS}{params}],"root":{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"approximate":{approximate},"input":{input}}}}}}}"#
    )
}

fn prepare(store: &Store, doc: &str) -> Statement {
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"))
}

/// The rows of `statement` with the query vector, `k` and `more` values, and the path of each `nearest`, in a new read.
fn execute(
    store: &Store,
    statement: &Statement,
    k: u64,
    more: &[Value<'static>],
) -> (Vec<Vec<Value<'static>>>, Vec<NearestPath>) {
    execute_with(store, statement, k, more, &ExecuteOptions::default()).unwrap()
}

fn execute_with(
    store: &Store,
    statement: &Statement,
    k: u64,
    more: &[Value<'static>],
    options: &ExecuteOptions,
) -> krummi::Result<(Vec<Vec<Value<'static>>>, Vec<NearestPath>)> {
    let read = store.read().unwrap();
    let mut args = statement.args();
    let values = [f32s(&QUERY), Value::U64(k)]
        .into_iter()
        .chain(more.iter().cloned());
    for (at, v) in values.enumerate() {
        args.set(at, v).unwrap();
    }
    let mut cursor = statement.execute(&read, &args, options)?;
    try_read_all(&mut cursor)
}

/// The rows of `cursor`, read to its end, and the path its one `nearest` took as the cursor says it (VQ11): unknown
/// before the first read, known from it, whether it gave a row or the end, and the same at the end.
/// A failed read fails it, and the cursor no longer knows.
fn try_read_all(
    cursor: &mut krummi_query::Cursor<'_>,
) -> krummi::Result<(Vec<Vec<Value<'static>>>, Vec<NearestPath>)> {
    assert_eq!(cursor.exact(), None, "before the first read");
    let mut rows = Vec::new();
    let mut first = None;
    loop {
        let row = match cursor.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => {
                assert_eq!(cursor.exact(), None, "after a failure");
                return Err(error);
            }
        };
        rows.push(row.values().into_iter().map(Value::into_owned).collect());
        first = first.or(Some(cursor.exact()));
    }
    let exact = cursor.exact();
    assert!(exact.is_some(), "known at the end");
    assert_eq!(first.unwrap_or(exact), exact, "from the first read");
    let path = match exact {
        Some(true) => NearestPath::Exact,
        _ => NearestPath::Approximate,
    };
    Ok((rows, vec![path]))
}

/// [`try_read_all`], which does not fail.
fn read_all(cursor: &mut krummi_query::Cursor<'_>) -> (Vec<Vec<Value<'static>>>, Vec<NearestPath>) {
    try_read_all(cursor).unwrap()
}

fn id_of(row: &[Value<'_>]) -> i64 {
    match row[0] {
        Value::I64(id) => id,
        ref other => panic!("an id: {other:?}"),
    }
}

fn distance(row: &[Value<'_>]) -> f64 {
    match row[2] {
        Value::F64(d) => d,
        ref other => panic!("a distance: {other:?}"),
    }
}

/// The ids of the rows of `0..rows` that `passes`, nearest first, ties by the id, the first `k`.
fn nearest_ids(rows: i64, passes: impl Fn(i64) -> bool, k: usize) -> Vec<i64> {
    let mut found: Vec<(f64, i64)> = (0..rows)
        .filter(|&id| passes(id))
        .filter_map(|id| Some((distance_of(vector_of(id)?), id)))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().take(k).map(|(_, id)| id).collect()
}

/// The result of VQ6 with the permission: `min(k, passing)` rows, each of them passing, once, with its exact distance,
/// nearest first (ties by the primary key); `vector` gives each row's vector.
fn assert_vq6(
    rows: &[Vec<Value<'static>>],
    k: usize,
    passing: usize,
    passes: impl Fn(i64) -> bool,
    vector: impl Fn(i64) -> [f32; DIM],
) {
    assert_eq!(rows.len(), k.min(passing), "{rows:?}");
    let mut ids: Vec<i64> = rows.iter().map(|r| id_of(r)).collect();
    for row in rows {
        let id = id_of(row);
        assert!(passes(id), "row {id} does not pass");
        let want = distance_of(vector(id));
        let got = distance(row);
        assert!(
            (got - want).abs() <= 1e-9 * want.max(1.0),
            "row {id}: {got} != {want}"
        );
    }
    for pair in rows.windows(2) {
        let (a, b) = (distance(&pair[0]), distance(&pair[1]));
        assert!(
            a < b || (a == b && id_of(&pair[0]) < id_of(&pair[1])),
            "{pair:?}"
        );
    }
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), rows.len(), "a row appears twice");
}

fn explained(store: &Store, statement: &Statement) -> String {
    let read = store.read().unwrap();
    krummi_query::explain(&read, statement, Explain::WithoutValues).unwrap()
}

/// The values of `statement`: the query vector, `k` and `more`.
fn args_of(statement: &Statement, k: u64, more: &[Value<'static>]) -> krummi::query::Args {
    let mut args = statement.args();
    let values = [f32s(&QUERY), Value::U64(k)]
        .into_iter()
        .chain(more.iter().cloned());
    for (at, v) in values.enumerate() {
        args.set(at, v).unwrap();
    }
    args
}

/// The explanation with execution of `statement` with the query vector, `k` and `more` values, in a new read.
fn explained_executed(
    store: &Store,
    statement: &Statement,
    k: u64,
    more: &[Value<'static>],
) -> String {
    let read = store.read().unwrap();
    let args = args_of(statement, k, more);
    let options = ExecuteOptions::default();
    krummi_query::explain(&read, statement, Explain::Executed(&args, &options)).unwrap()
}

/// The operators of the plan of the explanation `doc`, in preorder, each its `op` with the text of its entry of `nodes`,
/// which the entries list in the same order. The entries nest no object nor array, so each is the text between two
/// braces.
fn operator_entries(doc: &str) -> Vec<(String, String)> {
    fn walk(op: &serde_json::Value, out: &mut Vec<String>) {
        out.push(op["op"].as_str().unwrap().to_owned());
        if let Some(input) = op.get("input") {
            walk(input, out);
        }
        for input in op
            .get("inputs")
            .and_then(|i| i.as_array())
            .into_iter()
            .flatten()
        {
            walk(input, out);
        }
    }
    let json: serde_json::Value =
        serde_json::from_str(doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut ops = Vec::new();
    walk(&json["plan"]["root"], &mut ops);
    let from = doc.find(r#""nodes":["#).expect("nodes") + r#""nodes":["#.len();
    let to = from + doc[from..].find(']').expect("the end of nodes");
    let entries: Vec<String> = (doc[from + 1..to - 1].split("},{"))
        .map(|e| format!("{{{e}}}"))
        .collect();
    assert_eq!(ops.len(), entries.len(), "{doc}");
    ops.into_iter().zip(entries).collect()
}

/// The `path` of the one `nearest` of the explanation with execution `doc`, written as the last member of its entry of
/// `nodes`, which the entries of the other operators do not have (VQ10).
fn nearest_path(doc: &str) -> String {
    let mut paths = Vec::new();
    for (op, entry) in operator_entries(doc) {
        let json: serde_json::Value = serde_json::from_str(&entry).unwrap();
        if op != "nearest" {
            assert!(json.get("path").is_none(), "{op}: {entry}");
            continue;
        }
        let path = json["path"].as_str().unwrap_or_else(|| panic!("{entry}"));
        let last = format!(r#","path":"{path}"}}"#);
        assert!(entry.ends_with(&last), "{entry}");
        assert!(entry.contains(r#""spill_bytes":"#), "{entry}");
        paths.push(path.to_owned());
    }
    assert_eq!(paths.len(), 1, "{doc}");
    paths.remove(0)
}

/// AC-VQ4: over 50,000 rows with a ready index, a `nearest` without the permission has no `index` and is exact; with it,
/// its plan has `index`; with the threshold of VI6 at 1,000, a filter that 10,000 rows pass takes the approximate path
/// with the result of VQ6, and one that 500 pass the exact path with the exact result.
#[test]
fn ac_vq4_the_permission_and_the_threshold_decide_the_path() {
    const ROWS: i64 = 50_000;
    let store = store(ROWS, 1_000, true);
    let params = r#",{"type":"i32"}"#;
    let predicate = r#"{"op":"lt","col":"g","value":{"param":2}}"#;
    let exact = prepare(&store, &query(Some(predicate), params, false));
    let permitted = prepare(&store, &query(Some(predicate), params, true));
    assert!(!explained(&store, &exact).contains(r#""index""#));
    assert!(explained(&store, &permitted).contains(r#""index":"near""#));
    for (g, passing, path) in [
        (20, 10_000, NearestPath::Approximate),
        (1, 500, NearestPath::Exact),
    ] {
        let passes = |id: i64| id % 100 < g && vector_of(id).is_some();
        assert_eq!((0..ROWS).filter(|&id| id % 100 < g).count(), passing);
        let (rows, paths) = execute(&store, &permitted, 10, &[Value::I32(g as i32)]);
        assert_eq!(paths, [path], "g < {g}");
        let doc = explained_executed(&store, &permitted, 10, &[Value::I32(g as i32)]);
        let word = match path {
            NearestPath::Approximate => "approximate",
            NearestPath::Exact => "exact",
        };
        assert_eq!(nearest_path(&doc), word, "g < {g}");
        let passing = (0..ROWS).filter(|&id| passes(id)).count();
        assert_vq6(&rows, 10, passing, passes, |id| vector_of(id).unwrap());
        let (exact_rows, exact_paths) = execute(&store, &exact, 10, &[Value::I32(g as i32)]);
        assert_eq!(exact_paths, [NearestPath::Exact]);
        let ids: Vec<i64> = exact_rows.iter().map(|r| id_of(r)).collect();
        assert_eq!(ids, nearest_ids(ROWS, |id| id % 100 < g, 10));
        if path == NearestPath::Exact {
            assert_eq!(rows, exact_rows, "the exact path gives the exact result");
        }
    }
}

/// AC-VQ5: a filter with `or`, `like`, a JSON path, an `any` and a distance threshold, which only rows far from the
/// query vector pass, with `k` 10 and the threshold of VI6 lowered: the approximate path gives 10 rows, all of them
/// meeting the filter.
#[test]
fn ac_vq5_the_whole_filter_applies_before_the_search() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    // (name like "name 1%" or doc.n == 3) and any(doc.tags, elem == "t1") and distance > 60.
    let predicate = r#"{"op":"and","args":[{"op":"or","args":[{"op":"like","col":"name","value":{"param":2}},{"op":"eq","col":"doc","path":["n"],"read":{"type":"i64"},"value":{"param":3}}]},{"op":"any","col":"doc","path":["tags"],"where":{"op":"eq","elem":[],"read":{"type":"string"},"value":{"param":4}}},{"op":"gt","col":"v",DIST,"value":{"param":5}}]}"#
        .replace("DIST", DISTANCE);
    let params = r#",{"type":"string"},{"type":"i64"},{"type":"string"},{"type":"f64"}"#;
    let statement = prepare(&store, &query(Some(&predicate), params, true));
    let more = [s("name 1%"), Value::I64(3), s("t1"), Value::F64(60.0)];
    let (rows, paths) = execute(&store, &statement, 10, &more);
    assert_eq!(paths, [NearestPath::Approximate]);
    let doc = explained_executed(&store, &statement, 10, &more);
    assert_eq!(nearest_path(&doc), "approximate");
    let meets = |id: i64| {
        (format!("name {id}").starts_with("name 1") || id % 10 == 3)
            && id % 4 == 1
            && vector_of(id).is_some_and(|v| distance_of(v) > 60.0)
    };
    let passing = (0..ROWS).filter(|&id| meets(id)).count();
    assert!(passing > 10, "{passing} rows pass");
    assert_vq6(&rows, 10, passing, meets, |id| vector_of(id).unwrap());
}

/// AC-VQ6: the same statement with the permission, with its index stopped training, building and rebuilding, and ready
/// with pending rows: its plan has `index` and it is not planned again; it is exact while no generation is ready, meets
/// VQ6 after, and the pending rows come with their exact distances. Creating or dropping a vector index plans it again,
/// and a plan that uses the dropped index fails with different schema (VQ9).
#[test]
fn ac_vq6_every_state_of_the_index_and_the_changes_of_the_catalog() {
    // A rebuild needs the rows with a vector that a training needs (VI9): 10,000, and one in 50 is null.
    const ROWS: i64 = 10_300;
    let store = store(ROWS, 100, false);
    let queries = || {
        let read = store.read().unwrap();
        krummi::query::QueryTx::queries(&read).cached_plans()
    };
    let doc = query(None, "", true);
    let without = prepare(&store, &doc);
    assert!(!explained(&store, &without).contains(r#""index""#));
    let all = |_: i64| true;
    // Training, then building: exact, through the index's plan.
    let training = store.stop_vector_work_in(VectorIndexState::Training);
    create_index(&store, "near", "v", VectorMetric::L2);
    let statement = prepare(&store, &doc);
    let exact = prepare(&store, &query(None, "", false));
    let exact_rows = |store: &Store| execute(store, &exact, 10, &[]).0;
    assert!(explained(&store, &statement).contains(r#""index":"near""#));
    let plans = queries();
    wait_state(&store, VectorIndexState::Training);
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(paths, [NearestPath::Exact], "training");
    assert_eq!(rows, exact_rows(&store));
    let building = store.stop_vector_work_in(VectorIndexState::Building);
    drop(training);
    wait_state(&store, VectorIndexState::Building);
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(paths, [NearestPath::Exact], "building");
    assert_eq!(rows, exact_rows(&store));
    drop(building);
    wait_state(&store, VectorIndexState::Ready);
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(paths, [NearestPath::Approximate], "ready");
    let passing = ROWS as usize - ROWS as usize / 50;
    assert_vq6(&rows, 10, passing, all, |id| vector_of(id).unwrap());
    // Rebuilding: the published generation serves the search.
    let rebuilding = store.stop_vector_work_in(VectorIndexState::ReadyRebuilding);
    {
        let mut write = store.write().unwrap();
        let p = write.open_table("p").unwrap();
        write.rebuild_vector_index(&p, "near").unwrap();
        write.commit().unwrap();
    }
    wait_state(&store, VectorIndexState::ReadyRebuilding);
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(paths, [NearestPath::Approximate], "rebuilding");
    assert_vq6(&rows, 10, passing, all, |id| vector_of(id).unwrap());
    drop(rebuilding);
    wait_state(&store, VectorIndexState::Ready);
    // Ready with pending rows: rows near the query vector that the index does not reflect yet.
    store.pause_vector_work(true);
    {
        let mut write = store.write().unwrap();
        let p = write.open_table("p").unwrap();
        for id in ROWS..ROWS + 3 {
            insert(&mut write, &p, id, Some(near_query(id - ROWS)));
        }
        write.commit().unwrap();
    }
    assert_eq!(info(&store).pending, 3);
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(paths, [NearestPath::Approximate], "pending");
    let first: Vec<i64> = rows.iter().take(3).map(|r| id_of(r)).collect();
    assert_eq!(first, [ROWS, ROWS + 1, ROWS + 2]);
    let pending = |id: i64| match id >= ROWS {
        true => near_query(id - ROWS),
        false => vector_of(id).unwrap(),
    };
    assert_vq6(&rows, 10, passing + 3, all, pending);
    store.pause_vector_work(false);
    // None of those states planned it again.
    assert_eq!(queries(), plans);
    // The plan of the statement, which pins `near`; creating another vector index plans the query again, with `index`.
    let plan = explained(&store, &statement);
    let plan = &plan[plan.find(r#""plan":"#).unwrap() + 7..];
    let plan = prepare_plan(&store, plan);
    let plans = queries();
    create_index(&store, "far", "w", VectorMetric::L2);
    let (_, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(queries(), plans + 1);
    assert!(explained(&store, &statement).contains(r#""index":"near""#));
    assert_eq!(paths.len(), 1);
    // Dropping `near`: the query is planned again without `index` and is exact; the plan fails with different schema.
    drop_index(&store, "near");
    let (rows, paths) = execute(&store, &statement, 10, &[]);
    assert_eq!(queries(), plans + 2);
    assert!(!explained(&store, &statement).contains(r#""index""#));
    assert_eq!(paths, [NearestPath::Exact]);
    assert_eq!(rows, exact_rows(&store));
    let e = execute_with(&store, &plan, 10, &[], &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(e.kind(), ErrorKind::DifferentSchema, "{e}");
}

/// The vector of the `n`th row added near the query vector, at a distance of `n / 2`.
fn near_query(n: i64) -> [f32; DIM] {
    QUERY.map(|x| x + n as f32 / 4.0)
}

/// The `plan/1.2` that starts at `plan`, a plan member of an explanation, prepared: the member ends where its braces do.
fn prepare_plan(store: &Store, plan: &str) -> Statement {
    let mut depth = 0;
    let mut end = 0;
    for (at, c) in plan.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = at + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    prepare(store, &plan[..end])
}

/// AC-VQ2, its last part: with a ready vector index, a distance threshold gives the same rows with the plan the planner
/// chooses, which never searches through the index.
#[test]
fn ac_vq2_a_threshold_never_uses_the_vector_index() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 100, true);
    let doc = format!(
        r#"{{"krummi":"query/1.2","table":"p","params":[{{"type":"vector","element":"f32","dim":4}},{{"type":"f64"}}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{{"op":"lt","col":"v",{DISTANCE},"value":{{"param":1}}}},"input":{{"op":"scan"}}}}}}}}"#
    );
    let statement = prepare(&store, &doc);
    assert!(!explained(&store, &statement).contains("near"));
    let read = store.read().unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&QUERY)).unwrap();
    args.set(1, Value::F64(30.0)).unwrap();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let mut ids: Vec<i64> = support::rows(&mut cursor)
        .iter()
        .map(|r| id_of(r))
        .collect();
    ids.sort_unstable();
    let want: Vec<i64> = (0..ROWS)
        .filter(|&id| vector_of(id).is_some_and(|v| distance_of(v) < 30.0))
        .collect();
    assert!(!want.is_empty());
    assert_eq!(ids, want);
}

/// AC-VQ11 with `index`: plans with a `nearest` through `near` over a `table_scan`, an `index_scan` with `key_lookup`, a
/// `filter` and an `index_scan` of `by_g` give 5 distinct rows, the same as the equivalent query; an `index` over
/// another column, or with another metric, fails with `type_mismatch` at `index`.
#[test]
fn ac_vq11_a_plan_nearest_through_an_index() {
    const ROWS: i64 = 1_000;
    let store = store(ROWS, 100, true);
    create_index(&store, "far", "w", VectorMetric::L2);
    create_index(&store, "near_dot", "v", VectorMetric::Dot);
    store.wait_vector_idle();
    let table_scan = |cols: &str| {
        format!(
            r#"{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":{cols}}}"#
        )
    };
    let by_g = r#"{"op":"index_scan","index":"by_g","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let lookup = format!(r#"{{"op":"key_lookup","table":"p","cols":["id","v"],"input":{by_g}}}"#);
    let filter = format!(
        r#"{{"op":"filter","predicate":{{"op":"lt","col":"g","value":{{"param":2}}}},"input":{}}}"#,
        table_scan(r#"["id","v","g"]"#)
    );
    let nearest = |index: &str, input: &str| {
        format!(
            r#"{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"key_lookup","table":"p","cols":["id","g","v"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"{index}","input":{input}}}}}}}"#
        )
    };
    let plan = |columns: &[&str], indexes: &[&str], params: &str, root: &str| {
        format!(
            r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS}{params}],"root":{root}}}"#,
            plan_refs_of(&store, "p", columns, indexes)
        )
    };
    let inputs: [(String, &[&str], &[&str], bool); 3] = [
        (
            table_scan(r#"["v","id"]"#),
            &["g", "id", "v"],
            &["near"],
            false,
        ),
        (lookup, &["g", "id", "v"], &["by_g", "near"], false),
        (filter, &["g", "id", "v"], &["near"], true),
    ];
    for (input, columns, indexes, filtered) in inputs {
        let params = if filtered { r#",{"type":"i32"}"# } else { "" };
        let doc = plan(columns, indexes, params, &nearest("near", &input));
        let statement = prepare(&store, &doc);
        let more: Vec<Value<'static>> = match filtered {
            true => vec![Value::I32(40)],
            false => Vec::new(),
        };
        let (rows, paths) = execute(&store, &statement, 5, &more);
        assert_eq!(paths.len(), 1, "{doc}");
        let g = if filtered { 40 } else { 100 };
        let (want, _) = execute(
            &store,
            &prepare(
                &store,
                &query(
                    Some(r#"{"op":"lt","col":"g","value":{"param":2}}"#),
                    r#",{"type":"i32"}"#,
                    true,
                ),
            ),
            5,
            &[Value::I32(g)],
        );
        assert_eq!(rows, want, "{doc}");
        assert_vq6(
            &rows,
            5,
            ROWS as usize,
            |id| id % 100 < i64::from(g),
            |id| vector_of(id).unwrap(),
        );
    }
    // An index over another column, or with another metric.
    for (index, found) in [("far", "w con l2"), ("near_dot", "v con dot")] {
        let doc = plan(
            &["id", "v"],
            &[index],
            "",
            &format!(
                r#"{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"{index}","input":{}}}"#,
                table_scan(r#"["id","v"]"#)
            ),
        );
        let read = store.read().unwrap();
        let e = krummi_query::prepare(&read, &doc).err().unwrap();
        assert_eq!(e.kind(), ErrorKind::InvalidDocument, "{e}");
        let q = e.query().unwrap();
        assert_eq!(q.code, Some(C::TypeMismatch), "{e}");
        assert_eq!(q.path.as_deref(), Some("/root/index"), "{e}");
        assert_eq!(
            q.expected,
            Some(Detail::text(
                "un índice vectorial sobre la columna con la métrica"
            ))
        );
        assert_eq!(q.found, Some(Detail::text(found)), "{e}");
    }
    // An `index_scan` of a vector index fails as an index the table does not have (PE7): different schema at its
    // identity in `refs`, with nothing found, even though a `nearest` could pin it.
    let doc = format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[],"root":{{"op":"index_scan","index":"near","ranges":[{{}}],"dir":"forward","cols":["id"]}}}}"#,
        plan_refs_of(&store, "p", &["id"], &["near"])
    );
    let read = store.read().unwrap();
    let e = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(e.kind(), ErrorKind::DifferentSchema, "{e}");
    let q = e.query().unwrap();
    assert_eq!(q.path.as_deref(), Some("/refs/0/indexes/near"), "{e}");
    assert_eq!(q.found, Some(Detail::Null), "{e}");
}

/// A `plan/1.2` of the search of [`query`] without a filter through the vector index `near`: its `nearest` reads the rows
/// of a `table_scan`, and keeps their primary keys to know the rows that pass, as a plan's input may repeat them (VQ8).
fn plan_through_index(store: &Store) -> String {
    let root = format!(
        r#"{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"key_lookup","table":"p","cols":["id","g","v"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"near","input":{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":["v","id"]}}}}}}}}"#
    );
    format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS}],"root":{root}}}"#,
        plan_refs_of(store, "p", &["id", "g", "v"], &["near"])
    )
}

/// VQ17: the keys of the rows that pass a plan's `nearest` through an index are charged to the memory budget: past it, a
/// temporary store fails with limit exceeded at the `nearest`'s path, and a store on disk spills them and gives the same
/// rows. A query's `nearest`, whose input gives each row once, keeps no keys: it gives those rows within the same budget
/// in a temporary store too.
#[test]
fn vq17_the_keys_of_the_rows_that_pass_spill() {
    const ROWS: i64 = 3_000;
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(64 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let temporary = store(ROWS, 100, true);
    let plan = prepare(&temporary, &plan_through_index(&temporary));
    let e = execute_with(&temporary, &plan, 10, &[], &options)
        .err()
        .unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert_eq!(
        e.query().unwrap().path.as_deref(),
        Some("/root/input/input"),
        "{e}"
    );
    let statement = prepare(&temporary, &query(None, "", true));
    let (_, paths) = execute_with(&temporary, &statement, 10, &[], &options).unwrap();
    assert_eq!(paths, [NearestPath::Approximate]);
    drop(temporary);
    let folder = tempfile::tempdir().unwrap();
    let on_disk = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&on_disk, ROWS, 100, true);
    let plan = prepare(&on_disk, &plan_through_index(&on_disk));
    let (want, _) = execute(&on_disk, &plan, 10, &[]);
    let (rows, paths) = execute_with(&on_disk, &plan, 10, &[], &options).unwrap();
    assert_eq!(paths, [NearestPath::Approximate]);
    assert_eq!(rows, want);
    // The query asks the same of the same index (each store trains its own), so it finds the same rows.
    let statement = prepare(&on_disk, &query(None, "", true));
    let (query_rows, _) = execute_with(&on_disk, &statement, 10, &[], &options).unwrap();
    assert_eq!(rows, query_rows, "the same data and the same search");
    let passing = ROWS as usize - ROWS as usize / 50;
    assert_vq6(&rows, 10, passing, |_| true, |id| vector_of(id).unwrap());
}

/// A primary key of a table `p` of [`keyed`]: its columns, their names in the key, and their values for row `id`.
struct KeyShape {
    name: &'static str,
    columns: Vec<Column>,
    key: &'static [&'static str],
    values: fn(i64) -> Vec<(&'static str, Value<'static>)>,
}

/// The primary keys whose text a collation folds: a `ci` key, a `ci_ai` key with accents and a composite key with a
/// `ci` text part.
fn folded_keys() -> Vec<KeyShape> {
    let text = |name: &'static str, collation: Collation| {
        Column::new(name, ColumnType::String)
            .not_null()
            .with_collation(collation)
    };
    vec![
        KeyShape {
            name: "ci",
            columns: vec![text("a", Collation::Ci)],
            key: &["a"],
            values: |id| vec![("a", s(&format!("Ab{id}")))],
        },
        KeyShape {
            name: "ci_ai",
            columns: vec![text("a", Collation::CiAi)],
            key: &["a"],
            values: |id| vec![("a", s(&format!("Ñandú{id}é")))],
        },
        KeyShape {
            name: "ci and i32",
            columns: vec![
                text("a", Collation::Ci),
                Column::new("b", ColumnType::I32).not_null(),
            ],
            key: &["a", "b"],
            values: |id| {
                vec![
                    ("a", s(&format!("Ab{}", id % 37))),
                    ("b", Value::I32((id / 37) as i32)),
                ]
            },
        },
    ]
}

/// A temporary store with `p (<shape's key>, id i64, v vector f32 4, g i32)` keyed by `shape`, holding `rows` rows whose
/// `v` is [`vector_of`] their `id` and whose `g` is `id % 10`, and the vector index `near` over `v` with `l2`, ready. The
/// threshold of VI6 is 10.
fn keyed(shape: &KeyShape, rows: i64) -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    fill_keyed(&store, shape, rows);
    store
}

/// The table of [`keyed`] in `store`.
fn fill_keyed(store: &Store, shape: &KeyShape, rows: i64) {
    store.set_vector_search_threshold(Some(10));
    store.set_vector_training_rows(Some(10_000));
    let mut columns = shape.columns.clone();
    columns.extend([
        Column::new("id", ColumnType::I64).not_null(),
        Column::new("v", ColumnType::Vector(vector_type())),
        Column::new("g", ColumnType::I32),
    ]);
    let schema = Schema::new(columns, shape.key);
    let mut write = store.write().unwrap();
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        let mut row = (shape.values)(id);
        row.extend([
            ("id", Value::I64(id)),
            ("v", vector_of(id).map_or(Value::Null, |v| f32s(&v))),
            ("g", Value::I32((id % 10) as i32)),
        ]);
        write.insert_row(&p, &row).unwrap();
    }
    write.commit().unwrap();
    create_index(store, "near", "v", VectorMetric::L2);
    wait_state(store, VectorIndexState::Ready);
}

/// VQ6 with a primary key whose text its collation folds: the keys of the rows that pass are encoded as the table
/// encodes its primary key, so the approximate path of a query, and of a plan with `index`, gives `min(k, passing)`
/// rows that pass, as with an `i64` key.
#[test]
fn vq6_the_keys_of_the_rows_that_pass_are_folded_as_the_table_folds_them() {
    const ROWS: i64 = 3_000;
    let passes = |id: i64| id % 10 < 3 && vector_of(id).is_some();
    let passing = (0..ROWS).filter(|&id| passes(id)).count();
    let predicate = r#"{"op":"lt","col":"g","value":{"param":2}}"#;
    for shape in folded_keys() {
        let store = keyed(&shape, ROWS);
        let statement = prepare(&store, &query(Some(predicate), r#",{"type":"i32"}"#, true));
        let (rows, paths) = execute(&store, &statement, 40, &[Value::I32(3)]);
        assert_eq!(paths, [NearestPath::Approximate], "{}", shape.name);
        assert_vq6(&rows, 40, passing, passes, |id| vector_of(id).unwrap());
        // The plan of the same search, with `index`.
        let key = shape
            .key
            .iter()
            .map(|c| format!(r#","{c}""#))
            .collect::<String>();
        let root = format!(
            r#"{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"key_lookup","table":"p","cols":["id","g","v"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"near","input":{{"op":"filter","predicate":{predicate},"input":{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":["v","g"{key}]}}}}}}}}}}"#
        );
        let mut columns = vec!["id", "g", "v"];
        columns.extend(shape.key);
        let doc = format!(
            r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS},{{"type":"i32"}}],"root":{root}}}"#,
            plan_refs_of(&store, "p", &columns, &["near"])
        );
        let plan = prepare(&store, &doc);
        let (plan_rows, paths) = execute(&store, &plan, 40, &[Value::I32(3)]);
        assert_eq!(paths, [NearestPath::Approximate], "{}: {doc}", shape.name);
        assert_eq!(plan_rows, rows, "{}", shape.name);
    }
}

/// R1 of the code review of 2026-12-11, its follow-up (VQ17): a plan's search through an index that uses up the memory
/// budget falls back to the exact search among the keys of the rows that pass, read again by those keys, which the table
/// encodes folded under their collation. In a store on disk, with keys whose text differs from its folded form, it gives
/// the rows of the exact query with ample memory, with their keys' original text, by the exact path.
#[test]
fn vq17_a_plan_past_the_memory_reads_the_rows_of_folded_keys_again() {
    const ROWS: i64 = 3_000;
    const K: u64 = 1_000;
    for shape in folded_keys() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
        fill_keyed(&store, &shape, ROWS);
        let key = (shape.key.iter())
            .map(|c| format!(r#","{c}""#))
            .collect::<String>();
        let project = format!(r#"["id"{key},{{"col":"v",{DISTANCE},"as":"d"}}]"#);
        let exact = format!(
            r#"{{"krummi":"query/1.2","table":"p","params":[{PARAMS}],"root":{{"op":"project","columns":{project},"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"approximate":false,"input":{{"op":"scan"}}}}}}}}"#
        );
        let (want, paths) = execute(&store, &prepare(&store, &exact), K, &[]);
        assert_eq!(paths, [NearestPath::Exact], "{}", shape.name);
        assert_eq!(want.len() as u64, K, "{}", shape.name);
        let root = format!(
            r#"{{"op":"project","columns":{project},"input":{{"op":"key_lookup","table":"p","cols":["id","v"{key}],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"near","input":{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":["v"{key}]}}}}}}}}"#
        );
        let mut columns = vec!["id", "v"];
        columns.extend(shape.key);
        let doc = format!(
            r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS}],"root":{root}}}"#,
            plan_refs_of(&store, "p", &columns, &["near"])
        );
        let plan = prepare(&store, &doc);
        let (rows, paths) = execute_with(&store, &plan, K, &[], &with_memory(64 << 10))
            .unwrap_or_else(|e| panic!("{}: {e}", shape.name));
        assert_eq!(paths, [NearestPath::Exact], "{}", shape.name);
        assert_eq!(rows, want, "{}", shape.name);
        // The keys' text is the rows', not its folded form.
        let id = id_of(&rows[0]);
        let original = (shape.values)(id);
        assert_eq!(rows[0][1], original[0].1, "{}", shape.name);
        let (_, paths) = execute(&store, &plan, K, &[]);
        assert_eq!(
            paths,
            [NearestPath::Approximate],
            "{}: with room",
            shape.name
        );
    }
}

/// VQ17: the rows examined of a query through a vector index count every row the execution decodes: those the search
/// reads by their keys to rerank its candidates ([`reranked`]`(k)` of them, as all pass) and the `k` it gives, which are
/// read again. Without a filter, the index counts the rows that pass (every row with a vector, past the threshold of
/// VI6), so the scan reads none (W39 of VQ16); the exact path examines only those of the scan.
#[test]
fn vq17_the_rows_a_search_through_an_index_reads_are_examined() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let permitted = prepare(&store, &query(None, "", true));
    let exact = prepare(&store, &query(None, "", false));
    let examined = |statement: &Statement, k: u64| {
        let read = store.read().unwrap();
        let mut args = statement.args();
        args.set(0, f32s(&QUERY)).unwrap();
        args.set(1, Value::U64(k)).unwrap();
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        let (rows, paths) = read_all(&mut cursor);
        (rows.len() as u64, cursor.rows_examined(), paths)
    };
    for k in [3u64, 10, 40] {
        let reread = reranked(k as usize) as u64 + k;
        assert_eq!(
            examined(&permitted, k),
            (k, reread, vec![NearestPath::Approximate]),
            "k {k}"
        );
        assert_eq!(
            examined(&exact, k),
            (k, ROWS as u64, vec![NearestPath::Exact]),
            "k {k}"
        );
    }
}

/// VQ7 and VQ17: with a filter, a query's input gives each row once, so the rows that pass are counted as the scan gives
/// them; once one more than the threshold of VI6 passed, the search goes through the index, telling each candidate by
/// the query's predicate, and the scan reads no more rows. Its result is that of VQ6 over every row that passes.
#[test]
fn vq17_a_filtered_search_reads_its_input_only_past_the_threshold() {
    const ROWS: i64 = 3_000;
    const THRESHOLD: u64 = 10;
    let store = store(ROWS, THRESHOLD, true);
    let statement = prepare(
        &store,
        &query(
            Some(r#"{"op":"lt","col":"g","value":{"param":2}}"#),
            r#",{"type":"i32"}"#,
            true,
        ),
    );
    let passes = |id: i64| id % 100 < 30 && vector_of(id).is_some();
    let passing = (0..ROWS).filter(|&id| passes(id)).count();
    for k in [3u64, 40] {
        let (rows, paths, examined) = examined_with(&store, &statement, k, &[Value::I32(30)]);
        assert_eq!(paths, [NearestPath::Approximate], "k {k}");
        assert_vq6(&rows, k as usize, passing, passes, |id| {
            vector_of(id).unwrap()
        });
        // The input gives at least one more row than the threshold, the search reads at least the candidates it
        // reranks, and the rows it gives are read again; far fewer than the table.
        let least = THRESHOLD + 1 + reranked(k as usize) as u64 + k;
        assert!(
            (least..ROWS as u64).contains(&examined),
            "k {k}: {examined} rows examined, at least {least}"
        );
    }
}

/// The options of an execution whose memory budget is `bytes`.
fn with_memory(bytes: u64) -> ExecuteOptions {
    ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(bytes),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    }
}

/// R1 of the code review of 2026-12-11 (VQ17): a search through an index keeps its candidates, and the rows it found
/// until they are given, in the execution's memory. Past the budget it falls back to the exact search, which in a
/// temporary store cannot spill: it fails with limit exceeded at the `nearest`'s path, as the exact query of the same
/// `k` does. Within the budget it gives the same rows. (The unit tests of `query::nearest` show that the memory is
/// given back.)
#[test]
fn vq17_a_search_through_an_index_keeps_its_rows_in_the_memory_budget() {
    const ROWS: i64 = 3_000;
    const K: u64 = 1_000;
    let store = store(ROWS, 100, true);
    for approximate in [false, true] {
        let statement = prepare(&store, &query(None, "", approximate));
        let e = execute_with(&store, &statement, K, &[], &with_memory(64 << 10))
            .err()
            .unwrap_or_else(|| panic!("approximate {approximate}: no failure"));
        assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
        assert!(e.to_string().contains("memory_bytes"), "{e}");
        assert_eq!(
            e.query().unwrap().path.as_deref(),
            Some("/root/input"),
            "{e}"
        );
    }
    let statement = prepare(&store, &query(None, "", true));
    let (want, paths) = execute(&store, &statement, K, &[]);
    assert_eq!(paths, [NearestPath::Approximate]);
    assert_eq!(want.len() as u64, K);
    let (rows, _) = execute_with(&store, &statement, K, &[], &with_memory(16 << 20)).unwrap();
    assert_eq!(rows, want, "the same rows within the budget");
}

/// The measure `name` of the `nearest` of the explanation with execution `doc`.
fn nearest_measure(doc: &str, name: &str) -> u64 {
    let (_, entry) = (operator_entries(doc).into_iter())
        .find(|(op, _)| op == "nearest")
        .unwrap_or_else(|| panic!("{doc}"));
    let json: serde_json::Value = serde_json::from_str(&entry).unwrap();
    let measure = json[name].as_str().unwrap_or_else(|| panic!("{entry}"));
    measure.parse().unwrap_or_else(|_| panic!("{entry}"))
}

/// R1 of the code review of 2026-12-11 and its follow-up (VQ17, AC-CS6): in a store on disk, a search through an index
/// that uses up the memory budget falls back to the exact search, whose `top_k` spills. A query and a plan give the
/// exact query's rows, their path is the exact one, and the explanation with execution counts the `nearest`'s spill.
/// With room, the path stays the approximate one.
#[test]
fn vq17_a_search_through_an_index_past_the_memory_spills_as_the_exact_search() {
    const ROWS: i64 = 3_000;
    const K: u64 = 1_000;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&store, ROWS, 100, true);
    let tight = with_memory(64 << 10);
    let exact = prepare(&store, &query(None, "", false));
    let (want, paths) = execute_with(&store, &exact, K, &[], &tight).unwrap();
    assert_eq!(paths, [NearestPath::Exact]);
    assert_eq!(want.len() as u64, K);
    let approximate = prepare(&store, &query(None, "", true));
    let plan = prepare(&store, &plan_through_index(&store));
    for statement in [&approximate, &plan] {
        let (rows, paths) = execute_with(&store, statement, K, &[], &tight).unwrap();
        assert_eq!(paths, [NearestPath::Exact]);
        assert_eq!(rows, want);
        let read = store.read().unwrap();
        let args = args_of(statement, K, &[]);
        let doc =
            krummi_query::explain(&read, statement, Explain::Executed(&args, &tight)).unwrap();
        assert_eq!(nearest_path(&doc), "exact", "{doc}");
        assert!(nearest_measure(&doc, "spill_bytes") > 0, "{doc}");
        let (_, paths) = execute(&store, statement, K, &[]);
        assert_eq!(paths, [NearestPath::Approximate], "with room");
    }
}

/// R1 of the third round of the code review of 2026-12-11 (VQ17, CS8): a plan whose keys of the rows that pass stay in
/// memory, under a memory budget around what they take, never fails for memory in a store on disk: the keys keep only
/// the memory they take, so a search through the index that uses up the rest falls back to the exact search with room
/// to spill, and gives the rows of the exact query. The smaller budgets fall back, and the larger ones, where the round
/// found the failure (73,728 to 94,208 bytes), now search through the index.
#[test]
fn vq17_a_plan_falls_back_with_room_beside_its_keys() {
    const ROWS: i64 = 300;
    const K: u64 = 100;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&store, ROWS, 10, true);
    let exact = prepare(&store, &query(None, "", false));
    let (want, _) = execute(&store, &exact, K, &[]);
    assert_eq!(want.len() as u64, K);
    let plan = prepare(&store, &plan_through_index(&store));
    let mut fell_back = 0;
    for budget in (8..=96).step_by(4).map(|kib| kib << 10) {
        let (rows, paths) = execute_with(&store, &plan, K, &[], &with_memory(budget))
            .unwrap_or_else(|e| panic!("{budget}: {e}"));
        assert_eq!(rows.len() as u64, K, "{budget}");
        if paths == [NearestPath::Exact] {
            fell_back += 1;
            assert_eq!(rows, want, "{budget}");
        }
    }
    assert!(fell_back > 0, "no budget fell back");
}

/// The dimension of the rows of [`wide_store`], whose vector takes most of a small memory budget.
const WIDE: usize = 4_096;

/// What an execution holds of its query vector of [`wide_store`] prepared for `l2`, its elements in `f64` (S3 of the
/// vector query performance run), counted in its memory before any candidate.
const PREPARED: u64 = 8 * WIDE as u64;

/// A store on disk with `p (id i64 key, v vector f32 4096)` holding 32 rows, row `id` with every element `id`, and the
/// vector index `near` over `v` with `l2`, ready; and its folder.
fn wide_store() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    store.set_vector_training_rows(Some(10_000));
    let mut write = store.write().unwrap();
    let wide = VectorType {
        element: VectorElement::F32,
        dimension: WIDE as u16,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(wide)),
        ],
        &["id"],
    );
    let p = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..32 {
        let row = [("id", Value::I64(id)), ("v", f32s(&[id as f32; WIDE]))];
        write.insert_row(&p, &row).unwrap();
    }
    write.commit().unwrap();
    create_index(&store, "near", "v", VectorMetric::L2);
    wait_state(&store, VectorIndexState::Ready);
    (folder, store)
}

/// The plan of [`wide_store`] giving the `id` of the `k` rows nearest to the query vector, through the index `near`
/// when `index`.
fn wide_plan(store: &Store, index: bool) -> Statement {
    let through = if index { r#","index":"near""# } else { "" };
    let indexes: &[&str] = if index { &["near"] } else { &[] };
    let root = format!(
        r#"{{"op":"project","columns":["id"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}}{through},"input":{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":["v","id"]}}}}}}"#
    );
    let plan = format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{{"type":"vector","element":"f32","dim":{WIDE}}},{{"type":"u64"}}],"root":{root}}}"#,
        plan_refs_of(store, "p", &["id", "v"], indexes)
    );
    prepare(store, &plan)
}

/// The rows of `statement` of [`wide_plan`] with the zero query vector and `k` 1, under `memory` bytes.
fn wide_rows(
    store: &Store,
    statement: &Statement,
    memory: u64,
) -> krummi::Result<Vec<Vec<Value<'static>>>> {
    let read = store.read().unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&[0.0; WIDE])).unwrap();
    args.set(1, Value::U64(1)).unwrap();
    let mut cursor = statement.execute(&read, &args, &with_memory(memory))?;
    let (rows, _) = try_read_all(&mut cursor)?;
    Ok(rows)
}

/// R1 of the fourth round of the code review of 2026-12-11 (VQ17, CS8): a candidate that takes most of a small memory
/// budget is admitted beside the keys of the rows that pass, which spill to make room for it however few they are,
/// before the search decides its path. The plan through the index gives the row the plan without it gives.
#[test]
fn vq17_a_wide_candidate_makes_the_keys_of_a_plan_spill() {
    let (_folder, store) = wide_store();
    let want = vec![vec![Value::I64(0)]];
    assert_eq!(
        wide_rows(&store, &wide_plan(&store, false), PREPARED + 16_768).unwrap(),
        want
    );
    assert_eq!(
        wide_rows(&store, &wide_plan(&store, true), PREPARED + 16_768).unwrap(),
        want
    );
}

/// R1 of the fourth round of the code review of 2026-12-11 (VQ17, CS8): past the threshold, the search through the
/// index uses up the memory and falls back to the exact search, whose first candidate takes most of the budget: the
/// keys of the rows that pass, finished in memory, spill to make room for it. The plan through the index gives the row
/// the plan without it gives.
#[test]
fn vq17_a_fall_back_makes_the_keys_of_a_plan_spill() {
    let (_folder, store) = wide_store();
    store.set_vector_search_threshold(Some(1));
    let want = vec![vec![Value::I64(0)]];
    assert_eq!(
        wide_rows(&store, &wide_plan(&store, false), PREPARED + 17_408).unwrap(),
        want
    );
    assert_eq!(
        wide_rows(&store, &wide_plan(&store, true), PREPARED + 17_408).unwrap(),
        want
    );
}

/// R6 of the third round of the code review of 2026-12-11 (VQ17, CS8): the spill budget is the execution's, so the
/// exact search a `nearest` falls back to counts what the exact search it dropped had spilled. A filtered query that
/// spilled before it passed the threshold of VI6, then fell back, finishes within the budget or fails with limit
/// exceeded on `spill_bytes`, and never finishes having spilled more.
#[test]
fn vq17_a_fall_back_spills_within_the_execution_s_spill_budget() {
    use std::sync::{Arc, Mutex};
    const ROWS: i64 = 3_000;
    const K: u64 = 1_000;
    let spilled: Arc<Mutex<Vec<u64>>> = Arc::default();
    let sink = {
        let spilled = Arc::clone(&spilled);
        krummi_query::ExecutionSink::new(move |record| {
            spilled.lock().unwrap().push(record.spill_bytes)
        })
    };
    let folder = tempfile::tempdir().unwrap();
    let options = StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    };
    let store = Store::open(folder.path(), &options).unwrap();
    fill(&store, ROWS, 100, true);
    let statement = prepare(
        &store,
        &query(
            Some(r#"{"op":"ge","col":"id","value":{"param":2}}"#),
            r#",{"type":"i64"}"#,
            true,
        ),
    );
    let last = || *spilled.lock().unwrap().last().expect("a record");
    let with = |spill_bytes| ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(32 << 10),
            spill_bytes: Some(spill_bytes),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let (rows, paths) =
        execute_with(&store, &statement, K, &[Value::I64(0)], &with(1 << 30)).unwrap();
    assert_eq!(paths, [NearestPath::Exact], "it fell back");
    assert_eq!(rows.len() as u64, K);
    let all = last();
    assert!(all > 0);
    let allowed = all - 1_000;
    match execute_with(&store, &statement, K, &[Value::I64(0)], &with(allowed)) {
        Ok(_) => assert!(last() <= allowed, "{} spilled, {allowed} allowed", last()),
        Err(e) => {
            assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
            assert_eq!(
                e.query().unwrap().found,
                Some(Detail::text("spill_bytes")),
                "{e}"
            );
        }
    }
}

/// The spill bytes of the explanation with execution of `statement` with `k` and `options` in `store`, and its failure.
fn explained_spill(
    store: &Store,
    statement: &Statement,
    k: u64,
    options: &ExecuteOptions,
) -> (u64, Option<String>) {
    let read = store.read().unwrap();
    let args = args_of(statement, k, &[]);
    let doc = krummi_query::explain(&read, statement, Explain::Executed(&args, options)).unwrap();
    let json: serde_json::Value = serde_json::from_str(&doc).unwrap();
    let execution = &json["diagnostics"]["execution"];
    let spilled = (execution["spill_bytes"].as_str())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{doc}"));
    let error = (execution.get("error"))
        .filter(|e| !e.is_null())
        .map(|e| e.to_string());
    (spilled, error)
}

/// R6 of the third round of the code review of 2026-12-11 (VQ17, CS8): the sorts of one `nearest` are one operator. A
/// plan's `nearest` with `index` keeps the keys of the rows that pass and its exact search at once, in a store on disk:
/// under every memory budget here it never fails for memory, as each makes room for the other; and they share one
/// spill budget, so with one byte less than they spilled together the explanation with execution fails with limit
/// exceeded on `spill_bytes`, though each spilled less than that.
#[test]
fn vq17_the_sorts_of_a_plan_nearest_share_one_spill_budget() {
    const ROWS: i64 = 3_000;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&store, ROWS, 1_000, true);
    let plan = prepare(&store, &plan_through_index(&store));
    for kib in [64, 128, 256, 384, 512] {
        let (_, error) = explained_spill(&store, &plan, 1_000, &with_memory(kib << 10));
        assert_eq!(error, None, "{kib} KiB");
    }
    let (spilled, error) = explained_spill(&store, &plan, 300, &with_memory(128 << 10));
    assert_eq!(error, None);
    assert!(spilled > 0);
    let less = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(128 << 10),
            spill_bytes: Some(spilled - 1),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let (_, error) = explained_spill(&store, &plan, 300, &less);
    let error = error.expect("past the spill budget");
    assert!(error.contains(r#""found":"spill_bytes""#), "{error}");
}

/// R6 of the third round of the code review of 2026-12-11 (VQ17, CS8), the supplementary case it reported: the
/// explanation with execution of a filtered query, which runs its physical plan, spilled 418,234 bytes against 300,000.
/// Now it fails with limit exceeded on `spill_bytes` or finishes within it.
#[test]
fn vq17_the_explained_plan_of_a_filtered_query_spills_within_its_budget() {
    const SPILL: u64 = 300_000;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&store, 3_000, 100, true);
    let statement = prepare(
        &store,
        &query(
            Some(r#"{"op":"ge","col":"id","value":{"param":2}}"#),
            r#",{"type":"i64"}"#,
            true,
        ),
    );
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(32 << 10),
            spill_bytes: Some(SPILL),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let read = store.read().unwrap();
    let args = args_of(&statement, 1_000, &[Value::I64(0)]);
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let json: serde_json::Value = serde_json::from_str(&doc).unwrap();
    let execution = &json["diagnostics"]["execution"];
    let spilled: u64 = (execution["spill_bytes"].as_str())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{doc}"));
    match execution.get("error").filter(|e| !e.is_null()) {
        Some(error) => assert!(
            error.to_string().contains(r#""found":"spill_bytes""#),
            "{doc}"
        ),
        None => assert!(
            spilled <= SPILL,
            "{spilled} spilled, {SPILL} allowed: {doc}"
        ),
    }
}

/// R3 of the code review of 2026-12-11 (VQ17): the rows a search through an index gives are examined as each is read
/// again by its key, when the cursor asks for it: after the first row, the rows examined do not count the others yet,
/// and a budget of rows examined that holds the search's work and one row gives that row, then fails at the next one.
#[test]
fn vq17_the_rows_a_search_gives_are_examined_as_they_are_read() {
    const ROWS: i64 = 3_000;
    const K: u64 = 1_000;
    let store = store(ROWS, 100, true);
    let statement = prepare(&store, &query(None, "", true));
    let read = store.read().unwrap();
    let args = args_of(&statement, K, &[]);
    let mut cursor = (statement.execute(&read, &args, &ExecuteOptions::default())).unwrap();
    assert!(cursor.next().unwrap().is_some());
    let first = cursor.rows_examined();
    let mut given = 1;
    while cursor.next().unwrap().is_some() {
        given += 1;
    }
    assert_eq!(given, K);
    assert_eq!(cursor.exact(), Some(false));
    assert_eq!(
        cursor.rows_examined() - first,
        K - 1,
        "each row past the first is examined when it is read"
    );
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(first),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = (statement.execute(&read, &args, &options)).unwrap();
    assert!(
        cursor.next().unwrap().is_some(),
        "the first row within the budget"
    );
    assert_eq!(cursor.rows_examined(), first);
    let e = cursor.next().err().unwrap();
    assert_eq!(e.kind(), ErrorKind::LimitExceeded, "{e}");
    assert!(e.to_string().contains("rows_examined"), "{e}");
}

/// VQ7: a search through the index among the rows of a filter that the source's ranges hold exactly, of the primary key
/// or of `by_g`, gives only rows that pass the filter: it asks the whole predicate of the rows it reads through the
/// index, not only what is left of it past the ranges.
#[test]
fn vq7_a_search_through_the_index_keeps_the_filter_its_source_ranges_hold() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    // The predicate, its parameter's type and value, and which rows it lets pass.
    type Case = (&'static str, &'static str, Value<'static>, fn(i64) -> bool);
    let cases: [Case; 2] = [
        (
            r#"{"op":"ge","col":"id","value":{"param":2}}"#,
            r#",{"type":"i64"}"#,
            Value::I64(2_000),
            |id| id >= 2_000,
        ),
        (
            r#"{"op":"eq","col":"g","value":{"param":2}}"#,
            r#",{"type":"i32"}"#,
            Value::I32(8),
            |id| id % 100 == 8,
        ),
    ];
    for (predicate, param, value, filter) in cases {
        let statement = prepare(&store, &query(Some(predicate), param, true));
        let passes = |id: i64| filter(id) && vector_of(id).is_some();
        let passing = (0..ROWS).filter(|&id| passes(id)).count();
        let (rows, paths) = execute(&store, &statement, 5, &[value]);
        assert_eq!(paths, [NearestPath::Approximate], "{predicate}");
        assert_vq6(&rows, 5, passing, passes, |id| vector_of(id).unwrap());
    }
}

/// VQ17 (PE18): the usage counters of a query's `nearest` count the reads of the primary key, on the approximate path
/// also the seek and the entry of each row the search reads by its key (to rerank its candidates and to give its `k`
/// rows), and nothing of the vector index, which has no counters; the 7.2 index `by_g`, which no path reads, counts
/// nothing either.
#[test]
fn vq17_the_usage_counters_of_a_nearest_count_the_primary_key_and_not_the_vector_index() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let permitted = prepare(&store, &query(None, "", true));
    let exact = prepare(&store, &query(None, "", false));
    let used = |statement: &Statement, k: u64| {
        let before = store.usage().unwrap().table("p").unwrap().clone();
        let (rows, paths) = execute(&store, statement, k, &[]);
        assert_eq!(rows.len() as u64, k);
        let after = store.usage().unwrap().table("p").unwrap().clone();
        assert_eq!(after.index("by_g"), before.index("by_g"));
        let names: Vec<&str> = after.indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["by_g"], "the vector index has no counters");
        let (a, b) = (after.primary_key, before.primary_key);
        let delta = [
            a.seeks - b.seeks,
            a.scans - b.scans,
            a.entries_read - b.entries_read,
        ];
        (delta, paths)
    };
    for k in [3u64, 40] {
        // The search reads by their keys the candidates it reranks, all of which pass, then the `k` rows it gives, each a
        // seek and an entry; the scan, which reads no row without a filter, opens no scan.
        let reread = reranked(k as usize) as u64 + k;
        assert_eq!(
            used(&permitted, k),
            ([reread, 0, reread], vec![NearestPath::Approximate]),
            "k {k}"
        );
        assert_eq!(
            used(&exact, k),
            ([0, 1, ROWS as u64], vec![NearestPath::Exact]),
            "k {k}"
        );
    }
}

/// The rows of `statement` with the query vector, `k` and `more` values in a new read, its paths and its rows examined.
fn examined_with(
    store: &Store,
    statement: &Statement,
    k: u64,
    more: &[Value<'static>],
) -> (Vec<Vec<Value<'static>>>, Vec<NearestPath>, u64) {
    let read = store.read().unwrap();
    let mut args = statement.args();
    let values = [f32s(&QUERY), Value::U64(k)]
        .into_iter()
        .chain(more.iter().cloned());
    for (at, v) in values.enumerate() {
        args.set(at, v).unwrap();
    }
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let (rows, paths) = read_all(&mut cursor);
    (rows, paths, cursor.rows_examined())
}

/// R2-threshold-decided-twice-with-different-counts of the T3 review (VQ6, VQ8): a plan whose `nearest` reads each row
/// twice, through a multi-entry index, with fewer distinct rows than the threshold of VI6 and more pushes, takes the
/// exact path with the exact search it kept: the same rows and the same rows examined as without `index`.
#[test]
fn vq6_the_threshold_counts_each_primary_key_once() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 4_000, true);
    {
        let mut write = store.write().unwrap();
        let p = write.open_table("p").unwrap();
        let tags = IndexDefinition::new("by_tag", Vec::new()).with_elements(IndexElements::new(
            "doc",
            vec![JsonStep::Name("tags".to_owned())],
            vec![ElementKey::new(
                Vec::new(),
                JsonRead::String(Collation::Binary),
            )],
        ));
        write.create_index(&p, &tags, IndexMode::CreateNew).unwrap();
        write.commit().unwrap();
    }
    // Each row has two tags: the index scan gives it twice.
    let by_tag =
        r#"{"op":"index_scan","index":"by_tag","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let input = format!(r#"{{"op":"key_lookup","table":"p","cols":["id","v"],"input":{by_tag}}}"#);
    let doc = |index: &str| {
        let root = format!(
            r#"{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"key_lookup","table":"p","cols":["id","g","v"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}}{index},"input":{input}}}}}}}"#
        );
        let indexes: &[&str] = if index.is_empty() {
            &["by_tag"]
        } else {
            &["by_tag", "near"]
        };
        format!(
            r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS}],"root":{root}}}"#,
            plan_refs_of(&store, "p", &["doc", "g", "id", "v"], indexes)
        )
    };
    let through = prepare(&store, &doc(r#","index":"near""#));
    let exact = prepare(&store, &doc(""));
    let (rows, paths, examined) = examined_with(&store, &through, 10, &[]);
    let (want, exact_paths, exact_examined) = examined_with(&store, &exact, 10, &[]);
    assert_eq!(paths, [NearestPath::Exact]);
    assert_eq!(exact_paths, [NearestPath::Exact]);
    assert_eq!(rows, want);
    assert_eq!(examined, exact_examined);
    let passing = ROWS as usize - ROWS as usize / 50;
    assert_vq6(&rows, 10, passing, |_| true, |id| vector_of(id).unwrap());
}

/// R1-001, R3-spilled-key-membership-rescans-without-control and R4 of the T3 review (VQ17, RR10): a plan's search
/// through the index (a query keeps no keys) reads the keys that spilled to know which candidates pass, and the execution's cancellation stops it while
/// it does: cancelled when it examines the last pending row, before the candidates, the execution fails with
/// cancellation without examining another row.
#[test]
fn vq17_a_cancellation_stops_the_reading_of_the_keys_that_spilled() {
    const ROWS: i64 = 3_000;
    const PENDING: i64 = 3;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), &StoreOptions::default()).unwrap();
    fill(&store, ROWS, 100, true);
    store.pause_vector_work(true);
    {
        let mut write = store.write().unwrap();
        let p = write.open_table("p").unwrap();
        for id in ROWS..ROWS + PENDING {
            insert(&mut write, &p, id, Some(near_query(id - ROWS)));
        }
        write.commit().unwrap();
    }
    assert_eq!(info(&store).pending, PENDING as u64);
    // A plan's `nearest`, which keeps the keys of the rows that pass (VQ8).
    let statement = prepare(&store, &plan_through_index(&store));
    let limits = ExecutionLimits {
        memory_bytes: Some(64 << 10),
        ..ExecutionLimits::default()
    };
    // Without a cancellation, the keys spill and the search goes through the index.
    let options = ExecuteOptions {
        limits,
        ..ExecuteOptions::default()
    };
    let (rows, paths) = execute_with(&store, &statement, 10, &[], &options).unwrap();
    assert_eq!(paths, [NearestPath::Approximate]);
    let first: Vec<i64> = rows.iter().take(3).map(|r| id_of(r)).collect();
    assert_eq!(first, [ROWS, ROWS + 1, ROWS + 2]);
    let cancel = CancelToken::new();
    let options = ExecuteOptions {
        limits,
        cancel: Some(cancel.clone()),
    };
    let read = store.read().unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&QUERY)).unwrap();
    args.set(1, Value::U64(10)).unwrap();
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    // The scan examines every row, then the search reads the pending rows by their keys.
    let last_pending = (ROWS + PENDING + PENDING) as u64;
    let error = krummi::query::testing::with_cancel_at(last_pending, cancel, || {
        cursor.next().err().unwrap()
    });
    assert_eq!(error.kind(), ErrorKind::Cancelled, "{error}");
    assert_eq!(cursor.exact(), None, "after a cancellation (VQ11)");
    assert_eq!(cursor.rows_examined(), last_pending);
    store.pause_vector_work(false);
}

/// R3-write-transaction-nearest-among-untested of the T3 review (VQ6): in a write transaction, the search through the
/// index sees the rows the write inserted, near the query vector, and not those it deleted.
#[test]
fn vq6_a_search_through_an_index_in_a_write_transaction() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let doc = query(None, "", true);
    let mut write = store.write().unwrap();
    let p = write.open_table("p").unwrap();
    for id in ROWS..ROWS + 3 {
        insert(&mut write, &p, id, Some(near_query(id - ROWS)));
    }
    let exact = {
        let statement = krummi_query::prepare(&write, query(None, "", false)).unwrap();
        let mut args = statement.args();
        args.set(0, f32s(&QUERY)).unwrap();
        args.set(1, Value::U64(10)).unwrap();
        let mut cursor = statement
            .execute(&write, &args, &ExecuteOptions::default())
            .unwrap();
        support::rows(&mut cursor)
    };
    // The rows nearest to the query vector after the inserted ones, deleted.
    let deleted: Vec<i64> = exact.iter().skip(3).take(3).map(|r| id_of(r)).collect();
    for &id in &deleted {
        write.delete_row(&p, &[Value::I64(id)]).unwrap();
    }
    let statement = krummi_query::prepare(&write, &doc).unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&QUERY)).unwrap();
    args.set(1, Value::U64(10)).unwrap();
    let mut cursor = statement
        .execute(&write, &args, &ExecuteOptions::default())
        .unwrap();
    let (rows, paths) = read_all(&mut cursor);
    assert_eq!(paths, [NearestPath::Approximate]);
    let first: Vec<i64> = rows.iter().take(3).map(|r| id_of(r)).collect();
    assert_eq!(first, [ROWS, ROWS + 1, ROWS + 2]);
    let passes = |id: i64| !deleted.contains(&id) && (id >= ROWS || vector_of(id).is_some());
    let vector = |id: i64| match id >= ROWS {
        true => near_query(id - ROWS),
        false => vector_of(id).unwrap(),
    };
    let passing = ROWS as usize - ROWS as usize / 50 + 3 - deleted.len();
    assert_vq6(&rows, 10, passing, passes, vector);
}

/// AC-CS10 (*Salida* of the vectors in queries PRD) on the approximate path: the vector column of the `nearest`, whose
/// rows the search reads again by their key, is an owned copy; the other vector column and the text of those rows
/// borrow the store's pages (most of them, not all, as in the sorts' AC-CS10).
#[test]
fn ac_cs10_the_vector_column_of_a_nearest_through_an_index_is_a_copy() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let doc = format!(
        r#"{{"krummi":"query/1.2","table":"p","params":[{PARAMS}],"root":{{"op":"project","columns":["id","v","w","name"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"approximate":true,"input":{{"op":"scan"}}}}}}}}"#
    );
    let statement = prepare(&store, &doc);
    let read = store.read().unwrap();
    let table = read.open_table("p").unwrap();
    let mut args = statement.args();
    args.set(0, f32s(&QUERY)).unwrap();
    args.set(1, Value::U64(20)).unwrap();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    let ptr = |value: &Value<'_>| match value {
        Value::Vector(b) => Some(b.as_ptr()),
        Value::String(t) => Some(t.as_ptr()),
        _ => None,
    };
    let (mut same, mut n) = ([0; 4], 0);
    while let Some(row) = cursor.next().unwrap() {
        let id = id_of(&[row.value(0).unwrap()]);
        let stored = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
        for (at, name) in ["id", "v", "w", "name"].into_iter().enumerate() {
            let (value, direct) = (row.value(at).unwrap(), stored.get(name).unwrap());
            assert_eq!(value, direct);
            same[at] += usize::from(ptr(&value).is_some() && ptr(&value) == ptr(&direct));
        }
        n += 1;
    }
    assert_eq!(n, 20);
    assert_eq!(cursor.exact(), Some(false), "the approximate path");
    assert_eq!(same[1], 0, "the vector column of the nearest: {same:?}");
    assert!(same[2] > 10 && same[3] > 10, "{same:?}");
}

/// AC-VQ12 (VQ10): explained without and with values, a distance threshold counts the rows of its input, as an upper
/// bound, and a `nearest` estimates the rows of its input without values and the fewer of `k` and them with values,
/// always as an upper bound; with execution, the entry of each `nearest` ends with its `path`, which no other operator
/// has, `"approximate"` when it searched through the index and `"exact"` otherwise (without the permission, with `k`
/// 0, with a null query vector, with few rows that pass); and its text writes the `nearest` with its column, its
/// metric, `k`, its index and its path.
#[test]
fn ac_vq12_the_estimates_and_the_path_of_a_distance_threshold_and_a_nearest() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let threshold = format!(r#"{{"op":"lt","col":"v",{DISTANCE},"value":{{"param":2}}}}"#);
    let params = r#",{"type":"f64"}"#;
    // Every row with a vector is nearer than 1,000.
    let far = [Value::F64(1_000.0)];
    for approximate in [false, true] {
        let statement = prepare(&store, &query(Some(&threshold), params, approximate));
        let read = store.read().unwrap();
        for (k, with_values) in [(10u64, false), (10, true), (5_000, true)] {
            let args = args_of(&statement, k, &far);
            let how = match with_values {
                true => Explain::WithValues(&args),
                false => Explain::WithoutValues,
            };
            let doc = krummi_query::explain(&read, &statement, how).unwrap();
            assert!(doc.starts_with(r#"{"krummi":"explain/1.2","#), "{doc}");
            let mut seen = Vec::new();
            for (op, entry) in operator_entries(&doc) {
                let json: serde_json::Value = serde_json::from_str(&entry).unwrap();
                let estimate = (
                    json["est_rows"].as_f64().unwrap(),
                    json["confidence"].clone(),
                );
                let upper = serde_json::json!("upper_bound");
                match op.as_str() {
                    "filter" => assert_eq!(estimate, (ROWS as f64, upper), "{doc}"),
                    "nearest" => {
                        let rows = match with_values {
                            true => (k as f64).min(ROWS as f64),
                            false => ROWS as f64,
                        };
                        assert_eq!(estimate, (rows, upper), "{doc}");
                    }
                    _ => {}
                }
                seen.push(op);
            }
            assert!(seen.contains(&"filter".to_owned()) && seen.contains(&"nearest".to_owned()));
        }
        drop(read);
        // With execution: approximate only with the permission and more rows passing than the threshold of VI6.
        let doc = explained_executed(&store, &statement, 10, &far);
        let want = if approximate { "approximate" } else { "exact" };
        assert_eq!(nearest_path(&doc), want, "{doc}");
        let text = krummi_query::explain_text(&doc).unwrap();
        let line = (text.lines())
            .find(|l| l.trim_start().starts_with("nearest"))
            .unwrap_or_else(|| panic!("{text}"));
        assert!(line.contains(r#"nearest v l2 k="10""#), "{line}");
        assert_eq!(line.contains("index near"), approximate, "{line}");
        assert!(line.contains(&format!("path {want}")), "{line}");
        // `k` 0, and few rows passing, take the exact path with the permission too.
        let doc = explained_executed(&store, &statement, 0, &far);
        assert_eq!(nearest_path(&doc), "exact", "{doc}");
        let doc = explained_executed(&store, &statement, 10, &[Value::F64(3.0)]);
        assert_eq!(nearest_path(&doc), "exact", "{doc}");
    }
    // Without a filter, over a scan whose rows are exact, the `nearest` is still an upper bound: some vectors are null.
    let statement = prepare(&store, &query(None, "", true));
    let read = store.read().unwrap();
    let args = args_of(&statement, 10, &[]);
    let doc = krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
    let (_, entry) = (operator_entries(&doc).into_iter())
        .find(|(op, _)| op == "nearest")
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&entry).unwrap();
    assert_eq!(json["est_rows"].as_f64(), Some(10.0), "{entry}");
    assert_eq!(json["confidence"], "upper_bound", "{entry}");
    // A null query vector never searches.
    let mut args = args_of(&statement, 10, &[]);
    args.set(0, Value::Null).unwrap();
    let options = ExecuteOptions::default();
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    assert_eq!(nearest_path(&doc), "exact", "{doc}");
}

/// VQ10, PE22: an explanation with execution is read back and written again with the same bytes, the `path` of its
/// `nearest` included, and passes the JSON Schema of `explain`; the entry of a `nearest` without its `path` lacks a member, one of another operator with a `path`
/// has an unknown member, and a `path` other than `approximate` or `exact` is an invalid option.
#[test]
fn vq10_the_path_of_a_nearest_is_read_back() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let statement = prepare(&store, &query(None, "", true));
    let doc = explained_executed(&store, &statement, 10, &[]);
    assert_eq!(krummi_query::rewrite(&doc).unwrap(), doc);
    let schema = krummi_query::json_schema(krummi_query::DocumentKind::Explain);
    let schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
    assert!(
        support::schema::valid(&schema, &serde_json::from_str(&doc).unwrap()),
        "{doc}"
    );
    let path = r#","path":"approximate""#;
    assert_eq!(doc.matches(path).count(), 1, "{doc}");
    let code = |text: &str| {
        let error = krummi_query::rewrite(text).err().unwrap();
        let q = error.query().unwrap();
        (q.code, q.path.as_deref().map(str::to_owned))
    };
    let entries = operator_entries(&doc);
    let at = entries.iter().position(|(op, _)| op == "nearest").unwrap();
    assert_eq!(
        code(&doc.replace(path, "")),
        (
            Some(C::MissingMember),
            Some(format!("/diagnostics/nodes/{at}"))
        )
    );
    let (op, entry) = &entries[0];
    assert_ne!(op, "nearest");
    let with_path = entry.replace('}', &format!("{path}}}"));
    assert_eq!(
        code(&doc.replacen(entry.as_str(), &with_path, 1)),
        (
            Some(C::UnknownMember),
            Some("/diagnostics/nodes/0/path".to_owned())
        )
    );
    assert_eq!(
        code(&doc.replace(path, r#","path":"fast""#)),
        (
            Some(C::InvalidOption),
            Some(format!("/diagnostics/nodes/{at}/path"))
        )
    );
}

/// R3-path-lost-on-failed-explained-execution and R4-failed-explain-reports-exact-path of the T4 review (VQ10): an
/// explained execution that fails while its `nearest` searches through the index, past its budget of rows examined,
/// still took the approximate path; one that fails in the scan, before the `nearest` searched, took the exact one (it
/// did not get to search). Both explanations read back with the same bytes.
#[test]
fn vq10_a_failed_execution_keeps_the_path_its_nearest_took() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let statement = prepare(&store, &query(None, "", true));
    let read = store.read().unwrap();
    let args = args_of(&statement, 10, &[]);
    // The scan examines every row; the search through the index examines the rows it reranks, past the first five.
    for (examined, path) in [(ROWS as u64 + 5, "approximate"), (5, "exact")] {
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                rows_examined: Some(examined),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let doc =
            krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
        assert!(doc.contains(r#""outcome":"failed""#), "{doc}");
        assert!(doc.contains(r#""class":"limit_exceeded""#), "{doc}");
        assert_eq!(nearest_path(&doc), path, "{doc}");
        assert_eq!(krummi_query::rewrite(&doc).unwrap(), doc);
    }
}

/// R4-reader-requires-path-on-existing-explain-1-2 of the T4 review (VQ10, PE22): every `explain/1.2` the writer gives
/// of a `nearest` reads back with the same bytes and passes the JSON Schema of `explain`: of a query and of a plan with
/// `index`, without values, with values, and with an execution that took either path or failed. Without execution no
/// entry has `path`; with one, the `nearest`'s entry always has it.
#[test]
fn vq10_every_explanation_of_a_nearest_is_read_back() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let query_statement = prepare(&store, &query(None, "", true));
    let plan = format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{PARAMS}],"root":{{"op":"project","columns":["id","g",{{"col":"v",{DISTANCE},"as":"d"}}],"input":{{"op":"key_lookup","table":"p","cols":["id","g","v"],"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"index":"near","input":{{"op":"table_scan","table":"p","ranges":[{{}}],"dir":"forward","cols":["v","id"]}}}}}}}}}}"#,
        plan_refs_of(&store, "p", &["g", "id", "v"], &["near"])
    );
    let plan_statement = prepare(&store, &plan);
    let schema = krummi_query::json_schema(krummi_query::DocumentKind::Explain);
    let schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
    let read = store.read().unwrap();
    let failing = ExecuteOptions {
        limits: ExecutionLimits {
            rows_examined: Some(5),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let plain = ExecuteOptions::default();
    for statement in [&query_statement, &plan_statement] {
        for (k, options) in [
            (10, None),
            (10, Some(&plain)),
            (0, Some(&plain)),
            (10, Some(&failing)),
        ] {
            let args = args_of(statement, k, &[]);
            let mut docs = vec![(
                krummi_query::explain(&read, statement, Explain::WithValues(&args)).unwrap(),
                false,
            )];
            if k == 10 && options.is_none() {
                let without = krummi_query::explain(&read, statement, Explain::WithoutValues);
                docs.push((without.unwrap(), false));
            }
            if let Some(options) = options {
                let how = Explain::Executed(&args, options);
                docs.push((krummi_query::explain(&read, statement, how).unwrap(), true));
            }
            for (doc, executed) in docs {
                assert!(doc.starts_with(r#"{"krummi":"explain/1.2","#), "{doc}");
                assert_eq!(krummi_query::rewrite(&doc).unwrap(), doc);
                assert!(
                    support::schema::valid(&schema, &serde_json::from_str(&doc).unwrap()),
                    "{doc}"
                );
                match executed {
                    true => {
                        assert!(["exact", "approximate"].contains(&nearest_path(&doc).as_str()))
                    }
                    false => assert!(!doc.contains(r#""path":""#), "{doc}"),
                }
            }
        }
    }
}

/// VQ11: the cursor does not know whether the result is exact before its first read, nor after a failure; it knows it
/// from the first read, also when that read is the end; and an execution without `nearest` is exact.
#[test]
fn vq11_the_cursor_says_whether_the_result_was_exact() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let read = store.read().unwrap();
    let statement = prepare(&store, &query(None, "", true));
    // `k` 0: the first read is the end, and the path the exact one.
    let mut cursor = (statement.execute(
        &read,
        &args_of(&statement, 0, &[]),
        &ExecuteOptions::default(),
    ))
    .unwrap();
    assert_eq!(cursor.exact(), None);
    assert!(cursor.next().unwrap().is_none());
    assert_eq!(cursor.exact(), Some(true));
    // A failure of the store while the scan reads its rows.
    let mut cursor = (statement.execute(
        &read,
        &args_of(&statement, 10, &[]),
        &ExecuteOptions::default(),
    ))
    .unwrap();
    let error = krummi::query::testing::with_store_error_at(5, || cursor.next().err().unwrap());
    assert_eq!(error.kind(), ErrorKind::Io, "{error}");
    assert_eq!(cursor.exact(), None, "after a failure");
    // A failure after the first read: what the cursor knew it no longer says.
    let plain = prepare(
        &store,
        r#"{"krummi":"query/1","table":"p","params":[],"root":{"op":"project","columns":["id"],"input":{"op":"scan"}}}"#,
    );
    let mut cursor = plain
        .execute(&read, &plain.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(cursor.exact(), None, "before the first read");
    assert!(cursor.next().unwrap().is_some());
    assert_eq!(cursor.exact(), Some(true), "without nearest");
    let error = krummi::query::testing::with_store_error_at(5, || {
        loop {
            if let Err(error) = cursor.next() {
                break error;
            }
        }
    });
    assert_eq!(error.kind(), ErrorKind::Io, "{error}");
    assert_eq!(cursor.exact(), None, "after a failure");
}

/// VQ11, VQ14 (AC-VQ14): the bounded execution of a statement with a `nearest` writes `result/1.1` with `exact` after
/// `truncated`, also when it is cut, and with the JSON Schema of `result`; without the permission it is exact. One without
/// `nearest` still writes `result/1`, without `exact`; and Krummi reads neither.
#[test]
fn vq11_a_bounded_result_with_a_nearest_says_whether_it_was_exact() {
    use krummi_query::{DocumentKind, json_schema};
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let read = store.read().unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Result)).unwrap();
    let bounded = |statement: &str, args: &str, max: u64| {
        let doc = format!(r#"{{"krummi":"execution/1.3","statement":{statement},"args":{args}}}"#);
        let result = krummi_query::execute_bounded(&read, &doc, max, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}: {doc}"));
        let json: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(support::schema::valid(&schema, &json), "{result}");
        result
    };
    let args = r#"[[50,50,50,50],"10"]"#;
    for (approximate, exact) in [(true, false), (false, true)] {
        let statement = query(None, "", approximate);
        for (max, truncated) in [(3, true), (10, false)] {
            let result = bounded(&statement, args, max);
            assert!(result.starts_with(r#"{"krummi":"result/1.1","#), "{result}");
            let tail = format!(r#"],"truncated":{truncated},"exact":{exact}}}"#);
            assert!(result.ends_with(&tail), "{result}");
        }
    }
    let approximate = bounded(&query(None, "", true), args, 3);
    let plain = r#"{"krummi":"query/1","table":"p","params":[],"root":{"op":"project","columns":["id"],"input":{"op":"limit","count":{"param":0},"input":{"op":"scan"}}}}"#;
    let plain = plain.replace(r#""params":[]"#, r#""params":[{"type":"u64"}]"#);
    let result = bounded(&plain, r#"["2"]"#, 10);
    assert!(
        result.starts_with(r#"{"krummi":"result/1","columns":[{"name":"id","type":{"type":"i64"},"nullable":false}],"rows":[["#),
        "{result}"
    );
    assert!(result.ends_with(r#"]],"truncated":false}"#), "{result}");
    // Krummi does not read a `result/1.1` either (PE22).
    let execution = format!(r#"{{"krummi":"execution/1","statement":{plain},"args":["2"]}}"#);
    support::not_read_anywhere(&store, &approximate, &execution);
    // A `result/1` with `exact`, or a `result/1.1` without it, is not a result.
    let wrong = |text: &str| !support::schema::valid(&schema, &serde_json::from_str(text).unwrap());
    assert!(wrong(
        r#"{"krummi":"result/1","columns":[],"rows":[],"truncated":false,"exact":true}"#
    ));
    assert!(wrong(
        r#"{"krummi":"result/1.1","columns":[],"rows":[],"truncated":false,"exact":"yes"}"#
    ));
    assert!(!wrong(
        r#"{"krummi":"result/1.1","columns":[],"rows":[],"truncated":false,"exact":true}"#
    ));
    // R3-result-1-1-exact-not-required of the T4 review (VQ14): a `result/1.1` without `exact` is one with an `i8`
    // vector column, not one of another column.
    let column = |element: &str| {
        format!(
            r#"{{"krummi":"result/1.1","columns":[{{"name":"v","type":{{"type":"vector","element":"{element}","dim":2,"cosine":false}},"nullable":true}}],"rows":[],"truncated":false}}"#
        )
    };
    assert!(wrong(&column("f32")));
    assert!(!wrong(&column("i8")));
    assert!(wrong(
        r#"{"krummi":"result/1.1","columns":[],"rows":[],"truncated":false}"#
    ));
}

/// What the test hook of the comparison does to the candidate's rows.
type Alter = fn(&mut Vec<Vec<Value<'static>>>);

/// The `plan` member of the explanation `doc`, which ends where its braces do.
fn plan_of(doc: &str) -> &str {
    let from = doc.find(r#""plan":"#).expect("a plan") + r#""plan":"#.len();
    let mut depth = 0;
    for (at, c) in doc[from..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &doc[from..=from + at];
                }
            }
            _ => {}
        }
    }
    panic!("the plan does not end: {doc}")
}

/// The comparison of the candidate `candidate`, an execution document, with the reference query `query` executed
/// with `args`, in a new read, as its verdict and its difference; after `alter` changed C's rows when there is one.
fn compared(
    store: &Store,
    query: &str,
    candidate: &str,
    args: &str,
    alter: Option<Alter>,
) -> (String, Option<String>) {
    let read = store.read().unwrap();
    let reference = format!(r#"{{"krummi":"execution/1.3","statement":{query},"args":{args}}}"#);
    let run = || {
        krummi_query::compare(&read, candidate, &reference, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let doc = match alter {
        Some(alter) => krummi_query::with_altered_candidate(alter, run),
        None => run(),
    };
    let json: serde_json::Value = serde_json::from_str(&doc).unwrap();
    let schema = krummi_query::json_schema(krummi_query::DocumentKind::Comparison);
    let schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
    assert!(support::schema::valid(&schema, &json), "{doc}");
    assert!(doc.starts_with(r#"{"krummi":"comparison/1","#), "{doc}");
    let verdict = json["verdict"].as_str().unwrap().to_owned();
    (verdict, json.get("difference").map(|d| d.to_string()))
}

/// The candidate of AC-VQ13: the plan of the explanation of the query `query`, executed with `args`.
fn plan_candidate(store: &Store, query: &str, args: &str) -> String {
    let statement = prepare(store, query);
    let doc = explained(store, &statement);
    format!(
        r#"{{"krummi":"execution/1.3","statement":{},"args":{args}}}"#,
        plan_of(&doc)
    )
}

/// A query of `p` projecting `columns` of the `k` (parameter 1) rows nearest to the query vector (parameter 0), with
/// `"approximate": approximate`.
fn projecting(columns: &str, approximate: bool) -> String {
    format!(
        r#"{{"krummi":"query/1.2","table":"p","params":[{PARAMS}],"root":{{"op":"project","columns":{columns},"input":{{"op":"nearest","col":"v",{DISTANCE},"k":{{"param":1}},"approximate":{approximate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// AC-VQ13 (VQ15): a reference with a `nearest` with the permission, projecting the primary key and the distance, over
/// 3,000 rows with the threshold of VI6 at 10, so that Q and the plan of its explanation take the approximate path: the
/// candidate is admissible; altered by the test hook, removing a row and adding one that does not pass give `count`,
/// changing a row's distance `row`, repeating a row and swapping two `order`. Projecting only `g`, where many rows that
/// pass have the same value, a candidate repeating a row of an equal one, or swapping two rows, is admissible.
#[test]
fn ac_vq13_a_reference_with_a_nearest_with_the_permission_is_judged_by_visible_values() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let args = r#"[[50,50,50,50],"10"]"#;
    let query = projecting(
        &format!(r#"["id",{{"col":"v",{DISTANCE},"as":"d"}}]"#),
        true,
    );
    let candidate = plan_candidate(&store, &query, args);
    assert!(candidate.contains(r#""index":"near""#), "{candidate}");
    let (_, paths) = execute(&store, &prepare(&store, &query), 10, &[]);
    assert_eq!(paths, [NearestPath::Approximate]);
    let judged = |alter| compared(&store, &query, &candidate, args, alter);
    assert_eq!(judged(None), ("admissible".to_owned(), None));
    let difference = |text: &str| ("not_admissible".to_owned(), Some(text.to_owned()));
    // Row 7 has a null vector: it does not pass.
    let alterations: [(Alter, &str); 5] = [
        (
            |rows| drop(rows.pop()),
            r#"{"expected":"10","found":"9","kind":"count"}"#,
        ),
        (
            |rows| rows.push(vec![Value::I64(7), Value::Null]),
            r#"{"expected":"10","found":"11","kind":"count"}"#,
        ),
        (
            |rows| {
                let Value::F64(d) = rows[3][1] else { panic!() };
                rows[3][1] = Value::F64(d + 0.5);
            },
            "",
        ),
        (
            |rows| rows[5] = rows[4].clone(),
            r#"{"kind":"order","position":"5"}"#,
        ),
        (|rows| rows.swap(2, 3), r#"{"kind":"order","position":"3"}"#),
    ];
    for (alter, want) in alterations {
        let got = judged(Some(alter));
        if want.is_empty() {
            assert_eq!(got.0, "not_admissible");
            let row = got.1.unwrap();
            assert!(row.starts_with(r#"{"kind":"row","row":["#), "{row}");
        } else {
            assert_eq!(got, difference(want));
        }
    }
    // Only `g`: a row repeated where an equal one passes later, and two rows swapped, are admissible.
    let only_g = projecting(r#"["g"]"#, true);
    let candidate = plan_candidate(&store, &only_g, args);
    let judged = |alter| compared(&store, &only_g, &candidate, args, alter);
    assert_eq!(judged(None), ("admissible".to_owned(), None));
    assert_eq!(
        judged(Some(|rows| rows[1] = rows[0].clone())).0,
        "admissible"
    );
    assert_eq!(judged(Some(|rows| rows.swap(0, 1))).0, "admissible");
    // A value no row that passes has is a row.
    let (verdict, row) = judged(Some(|rows| rows[0] = vec![Value::I32(1_000)]));
    assert_eq!(verdict, "not_admissible");
    assert_eq!(row.as_deref(), Some(r#"{"kind":"row","row":[1000]}"#));
}

/// VQ15 without the permission: Q and C are judged by CS7, where `nearest` is a sort without ties, so its exact result
/// is one sequence: the plan of the explanation is admissible, a repeated `g` that another row has is `order` (with the
/// permission it would be admissible), and a `k` past the rows that pass, a `k` of 0 and a null query vector compare
/// their counts.
#[test]
fn vq15_without_the_permission_a_nearest_is_a_sort_without_ties() {
    const ROWS: i64 = 3_000;
    let store = store(ROWS, 10, true);
    let args = r#"[[50,50,50,50],"10"]"#;
    let only_g = projecting(r#"["g"]"#, false);
    let candidate = plan_candidate(&store, &only_g, args);
    assert!(!candidate.contains(r#""index""#), "{candidate}");
    let judged = |alter| compared(&store, &only_g, &candidate, args, alter);
    assert_eq!(judged(None), ("admissible".to_owned(), None));
    // The first two rows have other values of `g`.
    let (verdict, difference) = judged(Some(|rows| rows[1] = rows[0].clone()));
    assert_eq!(verdict, "not_admissible");
    assert_eq!(
        difference.as_deref(),
        Some(r#"{"kind":"order","position":"1"}"#)
    );
    let ordered = projecting(r#"["g"]"#, true);
    let permitted = plan_candidate(&store, &ordered, args);
    let (verdict, _) = compared(
        &store,
        &ordered,
        &permitted,
        args,
        Some(|rows| rows[1] = rows[0].clone()),
    );
    assert_eq!(verdict, "admissible");
    // Every row that passes, none, and none with a null query vector.
    let passing = ROWS - ROWS / 50;
    for args in [
        format!(r#"[[50,50,50,50],"{}"]"#, passing + 5),
        r#"[[50,50,50,50],"0"]"#.to_owned(),
        r#"[null,"10"]"#.to_owned(),
    ] {
        for (query, approximate) in [(&only_g, false), (&ordered, true)] {
            let c = plan_candidate(&store, query, &args);
            assert_eq!(
                compared(&store, query, &c, &args, None),
                ("admissible".to_owned(), None),
                "{args} {approximate}"
            );
        }
    }
}

/// VQ13 and VQ15: a reference `nearest` whose `k` is null or past 10,000, with the permission or without it, fails the
/// comparison with the invalid value of its `k` at the reference's `nearest`, as its execution does; its window, the
/// first `k` rows of R, is never taken as the whole of R.
#[test]
fn vq15_a_reference_nearest_with_a_k_out_of_range_fails_the_comparison() {
    let store = store(200, 10, false);
    let read = store.read().unwrap();
    for approximate in [false, true] {
        let query = projecting(r#"["id"]"#, approximate);
        let candidate = plan_candidate(&store, &query, r#"[[50,50,50,50],"10"]"#);
        for (k, found) in [
            ("null", Detail::Null),
            (r#""10001""#, Detail::Json("10001".into())),
        ] {
            let reference = format!(
                r#"{{"krummi":"execution/1.3","statement":{query},"args":[[50,50,50,50],{k}]}}"#
            );
            let error =
                krummi_query::compare(&read, &candidate, &reference, &ExecuteOptions::default())
                    .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
            let q = error.query().unwrap();
            assert_eq!(
                q.path.as_deref(),
                Some("/reference/statement/root/input"),
                "{error}"
            );
            assert_eq!(q.expected, Some(Detail::text("de 0 a 10000")), "{error}");
            assert_eq!(q.found, Some(found), "{error}");
        }
    }
}
