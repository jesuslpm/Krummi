//! The nearest neighbour loads W38 and W39, which only Krummi runs (VQ16 of queries-vectors.prd.md), their cosine twins
//! W40 and W41 (NV7 of tables-vector-kernels.prd.md), and their direct operation, which their process measures beside
//! them.
//!
//! W38's process builds, before its first repetition and outside every measured time, the table [`TABLE`] of
//! [`crate::vector_data`] (a `u64` key `id`, a `u8` column `cat` with the 7.2 index [`IX_CAT`] on it, and a column
//! `v` of type `vector(f32, 128)`), in writes of 1,000 rows; then it creates the `l2` vector index [`IX_V`] and waits
//! until it is ready, with no row pending. In each repetition, with the statements prepared once when the store is
//! ready ([`exact_statement`] and [`approximate_statement`]), and each measure in a read of its own, every search with
//! its own query vector and `k` of 10:
//!
//! 1. W38: the statement with an exact `nearest` and the filter `cat = v`, `v` being search `i`'s category
//!    `i mod 10`, projecting the key and the distance, reading every row of each cursor; then its direct operation:
//!    the exact search of 7.6 with the same filter ([`direct`]).
//! 2. W39: the statement with an approximate `nearest` and no filter, so every row passes; then its direct operation:
//!    the 7.6 search through [`IX_V`]. With 100,000 rows, more than VI6's threshold, both take the approximate path;
//!    in the reduced run, with 10,000, both take the exact path.
//!
//! W40's process does the same for W40 and W41 on [`vector_data::COSINE`]: the column `v` is `vector(f32, 768)` with
//! the cosine metric, its vector index and every distance of the statements and the direct operations are cosine, and
//! its vectors are normalized ([`Data`]).
//!
//! Each measure counts its searches as its operations. The statement and the direct operation must give the
//! [`Checksum`] the direct operation gave before the first repetition: the rows, the sum of their keys, the sum of the
//! bits of their distances, and whether every search was exact.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use krummi::table::EXACT_THRESHOLD;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, FilterCondition, IndexDefinition, IndexKey, IndexMode, Nearest, Neighbours, Schema,
    TableMode, VectorIndexDefinition, VectorIndexState,
};
use krummi_query::{PreparedColumn, Statement};

use super::{Context, Measured, check_count, check_sum, timed};
use crate::engines::{self, Result, Tree, cause};
use crate::vector_data::{self, Data, K};
use crate::workload::{BATCH, Load, Scale, Side, params};

type Krummi = engines::krummi::Store;

/// The table of the nearest neighbour loads.
pub const TABLE: &str = "vectors";
/// The 7.2 index on `cat`.
pub const IX_CAT: &str = "ix_cat";
/// The vector index on `v`: `l2` in W38's table, cosine in W40's.
pub const IX_V: &str = "ix_v";

/// The query vector parameter of a statement on `data`'s column.
fn vector_param(data: Data) -> String {
    format!(r#"{{"type":"vector","element":"f32","dim":{}}}"#, data.dim)
}

/// The distance of `data`'s metric to the query vector, parameter 0.
fn distance(data: Data) -> String {
    format!(r#"{{"metric":"{}","to":{{"param":0}}}}"#, data.metric())
}

/// W38's statement on [`vector_data::L2`], W40's on [`vector_data::COSINE`]: the `id` and the distance `dist` of the
/// `k` (parameter 1) rows nearest to the query vector (parameter 0) among those whose `cat` is the parameter 2,
/// exactly.
pub fn exact_statement(data: Data) -> String {
    let (vector, distance) = (vector_param(data), distance(data));
    format!(
        r#"{{"krummi":"query/1.2","table":"vectors","params":[{vector},{{"type":"u64"}},{{"type":"u8"}}],"root":{{"op":"project","columns":["id",{{"col":"v","distance":{distance},"as":"dist"}}],"input":{{"op":"nearest","col":"v","distance":{distance},"k":{{"param":1}},"approximate":false,"input":{{"op":"filter","predicate":{{"op":"eq","col":"cat","value":{{"param":2}}}},"input":{{"op":"scan"}}}}}}}}}}"#
    )
}

/// W39's statement on [`vector_data::L2`], W41's on [`vector_data::COSINE`]: as [`exact_statement`] without the
/// filter and with the approximate path allowed.
pub fn approximate_statement(data: Data) -> String {
    let (vector, distance) = (vector_param(data), distance(data));
    format!(
        r#"{{"krummi":"query/1.2","table":"vectors","params":[{vector},{{"type":"u64"}}],"root":{{"op":"project","columns":["id",{{"col":"v","distance":{distance},"as":"dist"}}],"input":{{"op":"nearest","col":"v","distance":{distance},"k":{{"param":1}},"approximate":true,"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// The distance threshold of the pgvector comparison (VQ16 and NV8, no load of the benchmark), on `data`: the `id` and
/// the distance `dist` of the rows whose distance to the query vector (parameter 0) is below the parameter 1.
pub fn within_statement(data: Data) -> String {
    let (vector, distance) = (vector_param(data), distance(data));
    format!(
        r#"{{"krummi":"query/1.2","table":"vectors","params":[{vector},{{"type":"f64"}}],"root":{{"op":"project","columns":["id",{{"col":"v","distance":{distance},"as":"dist"}}],"input":{{"op":"filter","predicate":{{"op":"lt","col":"v","distance":{distance},"value":{{"param":1}}}},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// The longest wait for the vector index to be ready: far more than training and building 100,000 rows take.
const READY_LIMIT: Duration = Duration::from_secs(1_800);
/// How long to wait before asking again whether the vector index is ready.
const READY_POLL: Duration = Duration::from_millis(100);

/// Whether `load` is an exact nearest neighbour load with the filter `cat = v` (W38 and W40) and not one that allows
/// the approximate path without a filter (W39 and W41).
fn filtered(load: Load) -> bool {
    match load {
        Load::W38 | Load::W40 => true,
        Load::W39 | Load::W41 => false,
        _ => panic!("{load:?} is not a nearest neighbour load"),
    }
}

/// The statement of a nearest neighbour load.
pub fn statement_of(load: Load) -> String {
    let data = Data::of(load);
    if filtered(load) {
        exact_statement(data)
    } else {
        approximate_statement(data)
    }
}

/// What the searches gave: the rows, the wrapping sum of their keys, the wrapping sum of the bits of their distances,
/// and whether every search was exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checksum {
    pub rows: u64,
    pub keys: u64,
    pub distances: u64,
    pub exact: bool,
}

impl Default for Checksum {
    /// Nothing found yet, exact.
    fn default() -> Checksum {
        Checksum {
            rows: 0,
            keys: 0,
            distances: 0,
            exact: true,
        }
    }
}

impl Checksum {
    /// Nothing found yet, exact.
    pub fn new() -> Checksum {
        Checksum::default()
    }

    fn add(&mut self, key: u64, distance: f64) {
        self.rows += 1;
        self.keys = self.keys.wrapping_add(key);
        self.distances = self.distances.wrapping_add(distance.to_bits());
    }

    fn add_neighbours(&mut self, found: &Neighbours) -> Result<()> {
        for neighbour in &found.rows {
            match neighbour.key[..] {
                [Value::U64(key)] => self.add(key, neighbour.distance),
                _ => return Err(format!("una clave no válida: {:?}", neighbour.key)),
            }
        }
        self.exact &= found.exact;
        Ok(())
    }

    /// Checks `self` against `expected`, the direct operation's before the first repetition.
    pub fn check(&self, expected: &Checksum) -> Result<()> {
        check_count(expected.rows, self.rows)?;
        check_sum(expected.keys, self.keys)?;
        check_sum(expected.distances, self.distances)?;
        if self.exact != expected.exact {
            let path = |exact| if exact { "exacto" } else { "aproximado" };
            return Err(format!(
                "la búsqueda tomó el camino {} y se esperaba el {}",
                path(self.exact),
                path(expected.exact)
            ));
        }
        Ok(())
    }
}

/// The searches of a repetition: the data they search, the bytes of each query vector and the category W38 and W40
/// filter by.
pub struct Searches {
    data: Data,
    vectors: Vec<Vec<u8>>,
}

impl Searches {
    /// The first `count` searches of `data`.
    pub fn new(data: Data, count: u64) -> Searches {
        let vectors = data
            .queries(count)
            .map(|v| vector_data::vector_bytes(&v))
            .collect();
        Searches { data, vectors }
    }

    /// The data they search.
    pub fn data(&self) -> Data {
        self.data
    }

    pub fn len(&self) -> usize {
        self.vectors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vectors.is_empty()
    }

    /// The query vector of search `i`, borrowed.
    pub fn vector(&self, i: usize) -> Value<'_> {
        Value::Vector(Cow::Borrowed(&self.vectors[i]))
    }

    /// The category search `i` of W38 and W40 filters by.
    pub fn category(&self, i: usize) -> u8 {
        vector_data::search_category(i as u64)
    }
}

/// A statement whose result is the `u64` key `id` and the distance `dist`, with those columns prepared.
#[derive(Debug)]
pub struct NeighbourStatement {
    pub statement: Statement,
    id: PreparedColumn<u64>,
    dist: PreparedColumn<f64>,
}

/// `document` prepared in a read of its own; its result must be the columns `id` and `dist`.
pub fn prepare(store: &krummi::Store, document: &str) -> Result<NeighbourStatement> {
    let tx = store.read().map_err(cause)?;
    let statement = krummi_query::prepare(&tx, document).map_err(cause)?;
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    if names != ["id", "dist"] {
        return Err(format!(
            "la consulta da las columnas {names:?} y se esperaba [\"id\", \"dist\"]"
        ));
    }
    Ok(NeighbourStatement {
        id: statement.column(0).map_err(cause)?,
        dist: statement.column(1).map_err(cause)?,
        statement,
    })
}

/// Executes `statement` in `tx` with `args`, `vector` set as its parameter 0 (the caller sets the others), and reads
/// every row of its cursor into `checksum`, which stays exact only if the cursor says the result was, and the keys of
/// the rows into `keys`, when given.
pub fn execute(
    tx: &krummi::ReadTransaction<'_>,
    statement: &NeighbourStatement,
    args: &mut krummi_query::Args,
    vector: Value<'_>,
    checksum: &mut Checksum,
    mut keys: Option<&mut Vec<u64>>,
) -> Result<()> {
    args.set(0, vector).map_err(cause)?;
    let mut cursor = (statement.statement)
        .execute(tx, args, &krummi_query::ExecuteOptions::default())
        .map_err(cause)?;
    while let Some(row) = cursor.next().map_err(cause)? {
        let id = row.get(&statement.id).ok_or("una fila sin id")?;
        let dist = row.get(&statement.dist).ok_or("una fila sin distancia")?;
        checksum.add(id, dist);
        if let Some(keys) = keys.as_deref_mut() {
            keys.push(id);
        }
    }
    checksum.exact &= cursor.exact() == Some(true);
    Ok(())
}

/// Runs every search of `searches` with `statement`, in a read of its own: `k` is its parameter 1, and the search's
/// category its parameter 2 when it has one, as [`exact_statement`].
pub fn query(
    store: &krummi::Store,
    statement: &NeighbourStatement,
    searches: &Searches,
) -> Result<Checksum> {
    let tx = store.read().map_err(cause)?;
    let mut args = statement.statement.args();
    args.set(1, Value::U64(K)).map_err(cause)?;
    let filtered = args.len() > 2;
    let mut checksum = Checksum::new();
    for i in 0..searches.len() {
        if filtered {
            args.set(2, Value::U8(searches.category(i)))
                .map_err(cause)?;
        }
        execute(
            &tx,
            statement,
            &mut args,
            searches.vector(i),
            &mut checksum,
            None,
        )?;
    }
    Ok(checksum)
}

/// The direct operation of `load`, in a read of its own: for each search, the exact search of 7.6 with the filter
/// `cat = v` and the metric of `searches`' data in W38 and W40, and the 7.6 search through [`IX_V`] without a filter in
/// W39 and W41.
pub fn direct(store: &krummi::Store, load: Load, searches: &Searches) -> Result<Checksum> {
    let tx = store.read().map_err(cause)?;
    let table = tx.open_table(TABLE).map_err(cause)?;
    let metric = searches.data().metric();
    let filtered = filtered(load);
    let mut checksum = Checksum::new();
    for i in 0..searches.len() {
        let query = Nearest::new(searches.vector(i), K as usize);
        let found = if filtered {
            let filter = vec![FilterCondition::Equal {
                column: "cat",
                value: Value::U8(searches.category(i)),
            }];
            tx.nearest_exact(&table, "v", metric, &query.with_filter(filter))
        } else {
            tx.nearest(&table, IX_V, &query)
        }
        .map_err(cause)?;
        checksum.add_neighbours(&found)?;
    }
    Ok(checksum)
}

/// The keys of the exact [`K`] nearest neighbours of every search without a filter, nearest first (the order of
/// [`Neighbours`]): the truth the recall of the approximate path is measured against (the pgvector comparison).
pub fn exact_truth(store: &krummi::Store, searches: &Searches) -> Result<Vec<Vec<u64>>> {
    let tx = store.read().map_err(cause)?;
    let table = tx.open_table(TABLE).map_err(cause)?;
    (0..searches.len())
        .map(|i| {
            let query = Nearest::new(searches.vector(i), K as usize);
            let found = tx
                .nearest_exact(&table, "v", searches.data().metric(), &query)
                .map_err(cause)?;
            found
                .rows
                .iter()
                .map(|n| match n.key[..] {
                    [Value::U64(key)] => Ok(key),
                    _ => Err(format!("una clave no válida: {:?}", n.key)),
                })
                .collect()
        })
        .collect()
}

/// The schema of [`TABLE`] for `data`: the key `id`, the category `cat` and the vector `v`, none nullable; `v` declares
/// the cosine metric in W40's table.
fn schema(data: Data) -> Schema {
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: data.dim as u16,
        cosine: data.cosine,
    };
    Schema::new(
        vec![
            Column::new("id", ColumnType::U64).not_null(),
            Column::new("cat", ColumnType::U8).not_null(),
            Column::new("v", ColumnType::Vector(vector)).not_null(),
        ],
        &["id"],
    )
}

/// Fills an empty `store` with the `rows` rows of `data` in [`TABLE`], with its index on `cat`, in writes of 1,000
/// rows; then creates the vector index [`IX_V`] with `data`'s metric and waits until it is ready ([`wait_ready`]).
/// Returns the lists of the index's generation.
pub fn load(store: &krummi::Store, data: Data, rows: u64) -> Result<u64> {
    create(store, data, rows)?;
    wait_ready(store)
}

/// What [`load`] does before it waits: the rows, the index on `cat` and the vector index [`IX_V`].
fn create(store: &krummi::Store, data: Data, rows: u64) -> Result<()> {
    let mut tx = store.write().map_err(cause)?;
    let table = tx
        .open_table_with(TABLE, TableMode::CreateNew(&schema(data)))
        .map_err(cause)?;
    let index = IndexDefinition::new(IX_CAT, vec![IndexKey::new("cat")]);
    tx.create_index(&table, &index, IndexMode::CreateNew)
        .map_err(cause)?;
    tx.commit().map_err(cause)?;
    let mut vectors = data.rows(rows).peekable();
    let mut next = 0u64;
    while vectors.peek().is_some() {
        let mut tx = store.write().map_err(cause)?;
        let table = tx.open_table(TABLE).map_err(cause)?;
        for vector in vectors.by_ref().take(BATCH as usize) {
            let row = [
                ("id", Value::U64(next)),
                ("cat", Value::U8(vector_data::category(next))),
                (
                    "v",
                    Value::Vector(Cow::Owned(vector_data::vector_bytes(&vector))),
                ),
            ];
            tx.insert_row(&table, &row).map_err(cause)?;
            next += 1;
        }
        tx.commit().map_err(cause)?;
    }
    let mut tx = store.write().map_err(cause)?;
    let table = tx.open_table(TABLE).map_err(cause)?;
    let definition = VectorIndexDefinition::new(IX_V, "v", data.metric());
    tx.create_vector_index(&table, &definition, IndexMode::CreateNew)
        .map_err(cause)?;
    tx.commit().map_err(cause)
}

/// Waits until [`IX_V`] is ready with no row pending, so every search sees the same generation (as the 7.6 tests and
/// `krummi-ann-lab` wait); fails after [`READY_LIMIT`], or at once when the index's worker has ended without leaving it
/// ready (as when the store refuses writes), since nothing would build it then. Returns the lists of its generation.
pub fn wait_ready(store: &krummi::Store) -> Result<u64> {
    wait_ready_within(store, READY_LIMIT)
}

/// As [`wait_ready`], failing after `limit`: it waits for the index's worker only until then, since one that retries a
/// failure (a full disk, say) stays busy without end.
fn wait_ready_within(store: &krummi::Store, limit: Duration) -> Result<u64> {
    let started = Instant::now();
    loop {
        store.wait_vector_idle_for(limit.saturating_sub(started.elapsed()));
        let tx = store.read().map_err(cause)?;
        let table = tx.open_table(TABLE).map_err(cause)?;
        let info = tx.vector_index_info(&table, IX_V).map_err(cause)?;
        if info.state == VectorIndexState::Ready && info.pending == 0 {
            return info
                .lists
                .ok_or_else(|| "el índice listo no tiene listas".to_string());
        }
        if !store.vector_work_alive() {
            return Err(format!(
                "el trabajador del índice vectorial terminó sin dejarlo listo: {:?} con {} filas pendientes",
                info.state, info.pending
            ));
        }
        if started.elapsed() > limit {
            return Err(format!(
                "el índice vectorial no quedó listo en {} s: {:?} con {} filas pendientes",
                limit.as_secs(),
                info.state,
                info.pending
            ));
        }
        drop(tx);
        std::thread::sleep(READY_POLL);
    }
}

/// Whether `load`'s statement and direct operation take the approximate path at `scale` (VQ16, NV7): W38 and W40 are
/// always exact, and W39 and W41 take it only when more rows pass than VI6's threshold, as in the full run.
pub fn approximate(load: Load, scale: Scale) -> bool {
    !filtered(load) && params(load, scale).entries > EXACT_THRESHOLD
}

/// What W38's or W40's process prepares when its store opens: the statement of each load and the checksum its direct
/// operation gave, which every later measure must give.
struct Prepared {
    statements: Vec<NeighbourStatement>,
    expected: Vec<Checksum>,
}

/// Runs W38's process, W38 and W39, or W40's, W40 and W41, each with its direct operation.
pub(super) fn run(cx: &Context) -> Result<()> {
    let p = params(cx.load, cx.scale);
    let data = Data::of(cx.load);
    let loads = cx.load.printed();
    for &load in loads {
        cx.data(load, data.digest(load.number(), p.entries, p.searches))?;
    }
    let searches = Searches::new(data, p.searches);
    let mut repetition = 0;
    cx.read_only_prepared::<Krummi, _>(
        Tree::Normal,
        |store| {
            let store = store.inner();
            load(store, data, p.entries)?;
            let mut prepared = Prepared {
                statements: Vec::new(),
                expected: Vec::new(),
            };
            for &load in loads {
                prepared
                    .statements
                    .push(prepare(store, &statement_of(load))?);
                let expected = direct(store, load, &searches)?;
                check_count(p.searches * K, expected.rows)?;
                if expected.exact == approximate(load, cx.scale) {
                    return Err(format!(
                        "la operación directa de la carga {} no tomó el camino esperado",
                        load.name()
                    ));
                }
                prepared.expected.push(expected);
            }
            Ok(prepared)
        },
        |store, prepared| {
            let store = store.inner();
            let mut measured: Measured = Vec::new();
            for (i, &load) in loads.iter().enumerate() {
                let (statement, expected) = (&prepared.statements[i], &prepared.expected[i]);
                let statement_side = || -> Result<Duration> {
                    let (checksum, time) = timed(|| query(store, statement, &searches))?;
                    checksum.check(expected)?;
                    Ok(time)
                };
                let direct_side = || -> Result<Duration> {
                    let (checksum, time) = timed(|| direct(store, load, &searches))?;
                    checksum.check(expected)?;
                    Ok(time)
                };
                // As in W36: which side goes first alternates with the repetition, so that a warmer cache does not
                // favor the same side of the threshold every time.
                let (query_time, direct_time) = if repetition % 2 == 0 {
                    let query_time = statement_side()?;
                    (query_time, direct_side()?)
                } else {
                    let direct_time = direct_side()?;
                    (statement_side()?, direct_time)
                };
                measured.push((load, p.searches, query_time));
                cx.side(repetition, load, Side::Direct, p.searches, direct_time)?;
            }
            repetition += 1;
            Ok(measured)
        },
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};

    use krummi::{StoreOptions, VectorPoint};

    use super::*;

    // W38's and W39's statements and the L2 threshold keep their text byte for byte (taken before the cosine loads W40
    // and W41 were added); W40's and W41's, and the cosine threshold, differ only in the dimension and the metric (NV7,
    // NV8).
    #[test]
    fn the_statements_keep_the_l2_text_and_change_only_dimension_and_metric() {
        let l2 = [
            r#"{"krummi":"query/1.2","table":"vectors","params":[{"type":"vector","element":"f32","dim":128},{"type":"u64"},{"type":"u8"}],"root":{"op":"project","columns":["id",{"col":"v","distance":{"metric":"l2","to":{"param":0}},"as":"dist"}],"input":{"op":"nearest","col":"v","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"approximate":false,"input":{"op":"filter","predicate":{"op":"eq","col":"cat","value":{"param":2}},"input":{"op":"scan"}}}}}"#,
            r#"{"krummi":"query/1.2","table":"vectors","params":[{"type":"vector","element":"f32","dim":128},{"type":"u64"}],"root":{"op":"project","columns":["id",{"col":"v","distance":{"metric":"l2","to":{"param":0}},"as":"dist"}],"input":{"op":"nearest","col":"v","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"approximate":true,"input":{"op":"scan"}}}}"#,
            r#"{"krummi":"query/1.2","table":"vectors","params":[{"type":"vector","element":"f32","dim":128},{"type":"f64"}],"root":{"op":"project","columns":["id",{"col":"v","distance":{"metric":"l2","to":{"param":0}},"as":"dist"}],"input":{"op":"filter","predicate":{"op":"lt","col":"v","distance":{"metric":"l2","to":{"param":0}},"value":{"param":1}},"input":{"op":"scan"}}}}"#,
        ];
        let built = |data| {
            [
                exact_statement(data),
                approximate_statement(data),
                within_statement(data),
            ]
        };
        assert_eq!(built(vector_data::L2), l2);
        let cosine = l2.map(|s| {
            s.replace(r#""dim":128"#, r#""dim":768"#)
                .replace(r#""metric":"l2""#, r#""metric":"cosine""#)
        });
        assert_eq!(built(vector_data::COSINE), cosine);
        assert_eq!(statement_of(Load::W38), l2[0]);
        assert_eq!(statement_of(Load::W39), l2[1]);
        assert_eq!(statement_of(Load::W40), cosine[0]);
        assert_eq!(statement_of(Load::W41), cosine[1]);
    }

    /// Codex code review R5: the wait for the vector index fails at its limit also while the index's worker stays
    /// busy, as one that retries a full disk does, instead of waiting for it without end.
    #[test]
    fn wait_ready_fails_at_its_limit_while_the_worker_stays_busy() {
        let store = Arc::new(krummi::Store::open_temporary(&StoreOptions::default()).unwrap());
        store.set_vector_training_rows(Some(10_000));
        store.hold_vector_work(VectorPoint::Sampled, true);
        create(&store, vector_data::L2, 2_000).unwrap();
        assert!(store.wait_vector_held(VectorPoint::Sampled));
        let (send, receive) = mpsc::channel();
        let waiting = Arc::clone(&store);
        std::thread::spawn(move || {
            let _ = send.send(wait_ready_within(&waiting, Duration::from_millis(500)));
        });
        let waited = receive.recv_timeout(Duration::from_secs(60));
        store.hold_vector_work(VectorPoint::Sampled, false);
        let error = waited.expect("the wait ends at its limit").unwrap_err();
        assert!(error.contains("no quedó listo"), "{error}");
    }
}
