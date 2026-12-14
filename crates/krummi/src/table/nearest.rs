//! The searches of the k nearest neighbours of a vector (VI5–VI8 and VI16 of the vector indexes PRD): the exact one,
//! which computes the distance of every row that passes its filter, and the one through a vector index.
//!
//! The rows that **pass** are those that meet the filter ([`FilterCondition`], joined with AND) and whose vector is not
//! null (VI6). A search returns up to k of them, each with the values of its primary key, decoded into copies of their
//! own, and its distance in the units of VI8, from the nearest; rows at the same compared distance (the square, for
//! L2) come in the order of their primary keys. The rows are read afterwards by their primary key.
//!
//! ```
//! use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
//! use krummi::{Column, FilterCondition, Nearest, Schema, Store, StoreOptions, TableMode, VectorMetric};
//!
//! let store = Store::open_temporary(&StoreOptions::default())?;
//! let mut write = store.write()?;
//! let ty = VectorType { element: VectorElement::F32, dimension: 2, cosine: false };
//! let schema = Schema::new(
//!     vec![
//!         Column::new("id", ColumnType::I64).not_null(),
//!         Column::new("color", ColumnType::String),
//!         Column::new("embedding", ColumnType::Vector(ty)),
//!     ],
//!     &["id"],
//! );
//! let table = write.open_table_with("items", TableMode::CreateNew(&schema))?;
//! let vector = |x: f32, y: f32| Value::Vector([x.to_le_bytes(), y.to_le_bytes()].concat().into());
//! for (id, color, x) in [(1, "red", 0.0), (2, "blue", 1.0), (3, "red", 3.0)] {
//!     let row = [("id", Value::I64(id)), ("color", Value::String(color.into())), ("embedding", vector(x, 0.0))];
//!     write.insert_row(&table, &row)?;
//! }
//! write.commit()?;
//!
//! let read = store.read()?;
//! let table = read.open_table("items")?;
//! let red = vec![FilterCondition::Equal { column: "color", value: Value::String("red".into()) }];
//! let query = Nearest::new(vector(2.0, 0.0), 2).with_filter(red);
//! let found = read.nearest_exact(&table, "embedding", VectorMetric::L2, &query)?;
//! assert!(found.exact);
//! let ids: Vec<(Value<'static>, f64)> = found.rows.iter().map(|n| (n.key[0].clone(), n.distance)).collect();
//! assert_eq!(ids, [(Value::I64(3), 1.0), (Value::I64(1), 2.0)]);
//! # Ok::<(), krummi::Error>(())
//! ```

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::mem::size_of;
use std::ops::Bound::Unbounded;
use std::sync::Arc;

use krummi_pager::{Error, Result, ValueRule};
use krummi_tree::{Interval, PageSource};

use super::catalog::{ReadTable, WriteTable};
use super::distance::{Exact, VectorMetric};
use super::filter::{Candidates, Filter, FilterCondition, index_keys};
use super::rows::{At, Reader, TableRow, Versions};
use super::schema::{SchemaColumn, TableSchema};
use super::value::{ColumnType, Value, VectorType, normalize};
use super::vector_index::VectorRoots;
use crate::{Folder, ReadTransaction, WriteTransaction};

/// The most neighbours a search returns (document 5, question 9).
pub(crate) const MAX_K: usize = 10_000;

/// A search of the k nearest neighbours of a vector (VI5, VI16): the query vector, a value of the searched column's
/// type; k, from 1 to 10,000; the filter, conditions joined with AND (none by default: every row with a vector
/// passes); and, for a search through an index, how many lists to probe first (by default, a number the index
/// chooses).
#[derive(Debug, Clone, PartialEq)]
pub struct Nearest<'a> {
    pub vector: Value<'a>,
    pub k: usize,
    pub filter: Vec<FilterCondition<'a>>,
    pub probes: Option<usize>,
}

impl<'a> Nearest<'a> {
    /// The `k` nearest neighbours of `vector`, without a filter.
    pub fn new(vector: Value<'a>, k: usize) -> Nearest<'a> {
        Nearest {
            vector,
            k,
            filter: Vec::new(),
            probes: None,
        }
    }

    /// The search with the filter `filter`.
    pub fn with_filter(self, filter: Vec<FilterCondition<'a>>) -> Nearest<'a> {
        Nearest { filter, ..self }
    }

    /// The search probing `probes` lists first, when it goes through an index (VI6).
    pub fn with_probes(self, probes: usize) -> Nearest<'a> {
        Nearest {
            probes: Some(probes),
            ..self
        }
    }
}

/// What a search finds (VI5, VI6, *Salida*): up to k rows, the nearest first, and whether the result is exact or
/// approximate. An exact search, and a search through an index while the index is not ready, are always exact.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbours {
    pub exact: bool,
    pub rows: Vec<Neighbour>,
}

/// A row a search found: the values of its primary key, in key order, and its distance in the units of VI8.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbour {
    pub key: Vec<Value<'static>>,
    pub distance: f64,
}

/// What a value takes in memory, roughly: its size and the bytes of its text, bytes, vector or JSON. The rule by which
/// a query's execution charges its memory budget (CS8), which a search through an index follows for the rows it keeps
/// (VQ17 of the vectors in queries PRD).
pub(crate) fn value_bytes(value: &Value<'_>) -> usize {
    size_of::<Value<'static>>()
        + match value {
            Value::String(s) => s.len(),
            Value::Bytes(b) | Value::Vector(b) => b.len(),
            Value::Json(j) => j.as_bytes().len(),
            _ => 0,
        }
}

/// A row kept by [`TopK`]: its compared key, its encoded primary key and the values of its primary key.
struct Kept {
    key: f64,
    primary: Vec<u8>,
    values: Vec<Value<'static>>,
}

impl Kept {
    fn order(&self, other: &Kept) -> Ordering {
        (self.key.total_cmp(&other.key)).then_with(|| self.primary.cmp(&other.primary))
    }

    /// What it takes in memory past its place in the heap: its encoded primary key and its values.
    fn bytes(&self) -> usize {
        self.primary.len() + self.values.iter().map(value_bytes).sum::<usize>()
    }
}

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        self.order(other) == Ordering::Equal
    }
}

impl Eq for Kept {}

impl PartialOrd for Kept {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Kept {
    fn cmp(&self, other: &Self) -> Ordering {
        self.order(other)
    }
}

/// The best k rows by (compared key, primary key): a max-heap whose top is the worst kept.
pub(crate) struct TopK {
    k: usize,
    heap: BinaryHeap<Kept>,
    /// What it takes in memory: the places its heap reserves and what its rows take past them.
    bytes: usize,
}

impl TopK {
    pub(crate) fn new(k: usize) -> TopK {
        TopK {
            k,
            heap: BinaryHeap::with_capacity(TopK::places(k)),
            bytes: TopK::reserved(k),
        }
    }

    /// The places the heap of a `TopK` of `k` reserves: one more than `k`, which it pops at once.
    fn places(k: usize) -> usize {
        k.min(MAX_K) + 1
    }

    /// What the heap of a `TopK` of `k` reserves, before it keeps a row.
    fn reserved(k: usize) -> usize {
        TopK::places(k) * size_of::<Kept>()
    }

    /// What it takes in memory now.
    fn bytes(&self) -> usize {
        self.bytes
    }

    /// Adds `kept`, then drops the worst while more than k are kept.
    fn add(&mut self, kept: Kept) {
        self.bytes += kept.bytes();
        self.heap.push(kept);
        if self.heap.len() > self.k
            && let Some(worst) = self.heap.pop()
        {
            self.bytes -= worst.bytes();
        }
    }

    /// Whether a row with `key` and `primary` would be kept.
    pub(crate) fn admits(&self, key: f64, primary: &[u8]) -> bool {
        if self.heap.len() < self.k {
            return true;
        }
        let worst = self.heap.peek().expect("k is at least 1");
        match key.total_cmp(&worst.key) {
            Ordering::Less => true,
            Ordering::Equal => primary < worst.primary.as_slice(),
            Ordering::Greater => false,
        }
    }

    /// Keeps the row unless k better ones are kept; `values` gives its primary key's values when it is kept.
    pub(crate) fn push(
        &mut self,
        key: f64,
        primary: &[u8],
        values: impl FnOnce() -> Vec<Value<'static>>,
    ) {
        if !self.admits(key, primary) {
            return;
        }
        self.add(Kept {
            key,
            primary: primary.to_vec(),
            values: values(),
        });
    }

    /// Keeps the best of `other`'s rows too.
    pub(crate) fn merge(&mut self, other: TopK) {
        for kept in other.heap {
            if self.admits(kept.key, &kept.primary) {
                self.add(kept);
            }
        }
    }

    /// The rows kept, the nearest first, with their distances in `metric`'s units.
    pub(crate) fn into_neighbours(self, metric: VectorMetric) -> Vec<Neighbour> {
        (self.heap.into_sorted_vec().into_iter())
            .map(|kept| Neighbour {
                key: kept.values,
                distance: metric.distance(kept.key),
            })
            .collect()
    }
}

/// A table as a search reads it, in a read or a write transaction.
pub(crate) struct Searched<'a> {
    pub(crate) folder: Folder<'a>,
    pub(crate) name: &'a str,
    pub(crate) rows_root: u64,
    pub(crate) history: u64,
    pub(crate) reader: &'a Arc<Reader>,
    pub(crate) schema: &'a TableSchema,
    pub(crate) index_roots: &'a [u64],
    pub(crate) vector_roots: &'a [VectorRoots],
}

impl Searched<'_> {
    fn at(&self) -> At<'_> {
        At {
            name: self.name,
            rows_root: self.rows_root,
            history: self.history,
        }
    }

    fn invalid(&self, column: Option<&str>, rule: ValueRule) -> Error {
        Error::InvalidValue {
            json: None,
            folder: self.folder.owned(),
            table: Some(self.name.to_owned()),
            column: column.map(str::to_owned),
            sequence: None,
            rule,
        }
    }

    /// The vector column `name` and its type, with the failures of the exact search: a column the table does not have
    /// (a different schema); one that is not a vector, a metric it does not admit (VI16), invalid values.
    pub(crate) fn vector_column(&self, name: &str) -> Result<(&SchemaColumn, VectorType)> {
        self.folder.check_column_name(name)?;
        let Some(column) = self.schema.column(name) else {
            return Err(Error::DifferentSchema {
                folder: self.folder.owned(),
                table: self.name.to_owned(),
                column: Some(name.to_owned()),
                difference: krummi_pager::SchemaDifference::MissingColumn,
                expected: "a column".into(),
                found: "no column".into(),
            });
        };
        match column.ty {
            ColumnType::Vector(vector) => Ok((column, vector)),
            _ => Err(self.invalid(Some(name), ValueRule::WrongType)),
        }
    }

    /// The query vector of `query` for `column` of type `vector`, normalized (N4), and the checks of k and of the
    /// probes (*Validaciones*).
    pub(crate) fn check_query<'q>(
        &self,
        column: &SchemaColumn,
        vector: VectorType,
        query: &'q Nearest<'_>,
    ) -> Result<Cow<'q, [u8]>> {
        let bytes = match &query.vector {
            Value::Null => return Err(self.invalid(Some(&column.name), ValueRule::NullNotAllowed)),
            value => match normalize(&column.ty, false, value.reborrow()) {
                Ok(Value::Vector(bytes)) => bytes,
                Ok(_) => unreachable!("a vector column normalizes to a vector"),
                Err(rule) => return Err(self.invalid(Some(&column.name), rule)),
            },
        };
        debug_assert_eq!(bytes.len(), vector.value_len());
        if !(1..=MAX_K).contains(&query.k) || query.probes == Some(0) {
            return Err(self.invalid(None, ValueRule::InvalidRange));
        }
        Ok(bytes)
    }

    /// Calls `visit` with the encoded primary key, the row and the vector of each row that passes `filter` (VI6), in
    /// the order its candidates come; stops when `visit` returns false.
    pub(crate) fn passing<'t, S: PageSource + ?Sized>(
        &'t self,
        tx: &'t S,
        column: usize,
        filter: &Filter,
        mut visit: impl FnMut(&[u8], &TableRow<'t>, &[u8]) -> Result<bool>,
    ) -> Result<()> {
        let mut versions = Versions::default();
        let mut scratch = Vec::new();
        let mut one = |key: &'t [u8],
                       bytes: &'t [u8],
                       versions: &mut Versions<'t>|
         -> Result<bool> {
            let row =
                self.reader
                    .decode(tx, self.at(), versions, Cow::Borrowed(key), bytes, false)?;
            let Some(Value::Vector(vector)) = row.value(column) else {
                return Ok(true);
            };
            if !filter.meets(|i| row.value(i).expect("a live column"), &mut scratch) {
                return Ok(true);
            }
            visit(key, &row, &vector)
        };
        match filter.candidates(self.schema) {
            Candidates::None => Ok(()),
            Candidates::Table => {
                let every_row = Interval {
                    prefix: &[],
                    lower: Unbounded,
                    upper: Unbounded,
                };
                for entry in krummi_tree::Range::new(tx, self.rows_root, every_row)? {
                    let (key, bytes) = entry?;
                    if !one(key, bytes, &mut versions)? {
                        break;
                    }
                }
                Ok(())
            }
            Candidates::Index { at, key, ranges } => {
                let root = self.index_roots[at];
                index_keys(tx, root, &key, &ranges, |primary| {
                    let Some(bytes) = krummi_tree::get(tx, self.rows_root, primary)? else {
                        // An entry whose row is not in the table is damage of the index (IX12).
                        return Err(match krummi_tree::leaf_of(tx, root, primary) {
                            Ok(page) => tx.damaged(page),
                            Err(error) => error,
                        });
                    };
                    one(primary, bytes, &mut versions)
                })
            }
        }
    }

    /// The compared key of `exact` to `value`, the vector at `place` of `row`, the row of `primary`: with the norm the
    /// row stores after it on a cosine column (NV6 of the vector kernels PRD); the damage of the row's page when that
    /// norm is not finite and positive, without a distance.
    fn row_key<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        exact: &Exact<'_>,
        (row, place, value): (&TableRow<'_>, usize, &[u8]),
        primary: &[u8],
    ) -> Result<f64> {
        (exact.row_key(value, row.stored_bytes(place)))
            .ok_or_else(|| super::rows::row_damage(tx, self.rows_root, primary))
    }

    /// The values of the primary key of `row`, in key order, in copies of their own.
    pub(crate) fn key_values(&self, row: &TableRow<'_>) -> Vec<Value<'static>> {
        (self.schema.key_ids().iter())
            .map(|id| {
                let place = self.schema.column_position(*id).expect("a key column");
                row.value(place).expect("a live column").into_owned()
            })
            .collect()
    }

    /// The exact search (VI16) of the column `column` with `metric`.
    pub(crate) fn exact<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        column: &str,
        metric: VectorMetric,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        let (schema_column, vector) = self.vector_column(column)?;
        if !metric.fits(&vector) {
            return Err(self.invalid(Some(column), ValueRule::WrongType));
        }
        let bytes = self.check_query(schema_column, vector, query)?;
        let filter = Filter::check(self.folder, self.name, self.schema, &query.filter)?;
        let place = self
            .schema
            .column_position(schema_column.id)
            .expect("a live column");
        let exact = Exact::new(vector, metric, &bytes);
        let mut top = TopK::new(query.k);
        self.passing(tx, place, &filter, |primary, row, value| {
            let key = self.row_key(tx, &exact, (row, place, value), primary)?;
            top.push(key, primary, || self.key_values(row));
            Ok(true)
        })?;
        Ok(Neighbours {
            exact: true,
            rows: top.into_neighbours(metric),
        })
    }
}

impl ReadTransaction<'_> {
    /// The k nearest neighbours of `query`'s vector among the rows of `table` that pass its filter, by the exact
    /// distance `metric` on the vector column `column` (VI16): it computes the distance of every row that passes and
    /// never uses a vector index. The result is always exact. Fails with
    /// [`ErrorKind::Misuse`](crate::ErrorKind::Misuse) for a table opened in another transaction; with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for a column name without 1 to 1,024 bytes; with
    /// [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema) for a column the table does not have; with
    /// [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) for a column that is not a vector, a metric it does
    /// not admit (Hamming on `bit`, the cosine on a cosine column, L2 and the dot product on the others), a missing
    /// query vector or one that breaks the column's rules (N4), k outside 1 to 10,000 or zero lists to probe; then
    /// with the failures of the filter (see [`FilterCondition`]); and with damage of a page it reads.
    pub fn nearest_exact(
        &self,
        table: &ReadTable<'_>,
        column: &str,
        metric: VectorMetric,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        self.folder.check_column_name(column)?;
        self.check_table(table)?;
        table
            .searched(self.folder)
            .exact(&self.inner, column, metric, query)
    }
}

impl ReadTable<'_> {
    pub(crate) fn searched<'a>(&'a self, folder: Folder<'a>) -> Searched<'a> {
        Searched {
            folder,
            name: &self.name,
            rows_root: self.rows_root,
            history: self.history,
            reader: &self.reader,
            schema: &self.schema,
            index_roots: &self.index_roots,
            vector_roots: &self.vector_roots,
        }
    }
}

/// What a search in a write transaction reads of a table: an owned copy of its state, so that the search borrows no
/// state of the transaction while it reads.
pub(crate) struct OwnedSearched {
    pub(crate) name: String,
    pub(crate) rows_root: u64,
    pub(crate) history: u64,
    pub(crate) reader: Arc<Reader>,
    pub(crate) schema: TableSchema,
    pub(crate) index_roots: Vec<u64>,
    pub(crate) vector_roots: Vec<VectorRoots>,
}

impl OwnedSearched {
    pub(crate) fn searched<'a>(&'a self, folder: Folder<'a>) -> Searched<'a> {
        Searched {
            folder,
            name: &self.name,
            rows_root: self.rows_root,
            history: self.history,
            reader: &self.reader,
            schema: &self.schema,
            index_roots: &self.index_roots,
            vector_roots: &self.vector_roots,
        }
    }
}

impl WriteTransaction<'_> {
    /// The table of `table` as this write sees it, for a search.
    pub(crate) fn owned_searched(&self, table: &WriteTable<'_>) -> Result<OwnedSearched> {
        let state = self.live_table(table)?;
        Ok(OwnedSearched {
            name: state.name.clone(),
            rows_root: state.rows_root,
            history: state.history,
            reader: Arc::clone(&state.reader),
            schema: state.schema.clone(),
            index_roots: state.index_roots.clone(),
            vector_roots: state.vector_roots.clone(),
        })
    }

    /// [`ReadTransaction::nearest_exact`] over the rows this write sees, with its failures, and with
    /// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound) for a handle of a table the write deleted. It is not a
    /// change for T10 and ends no reference.
    pub fn nearest_exact(
        &self,
        table: &WriteTable<'_>,
        column: &str,
        metric: VectorMetric,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        self.folder.check_column_name(column)?;
        let owned = self.owned_searched(table)?;
        owned
            .searched(self.folder)
            .exact(&self.inner, column, metric, query)
    }
}

/// The rows that pass at most which a search through an index computes every exact distance instead (VI6), measured
/// (*Dejado a la implementación*). Public for the benchmark, which checks the path its loads take; not part of the
/// interface.
#[doc(hidden)]
pub const EXACT_THRESHOLD: u64 = 20_000;
/// The share of the lists a search probes first when it does not say (VI6).
#[doc(hidden)]
pub const DEFAULT_PROBE_SHARE: f64 = 0.04;
/// The candidates a search reranks per neighbour, and at least (VI6, *Dejado a la implementación*).
const RERANK_PER_NEIGHBOUR: usize = 2;
const RERANK_AT_LEAST: usize = 20;

/// The candidates that pass which a search through an index for `k` neighbours reads by their primary keys and reranks
/// with their exact distances (VI6): [`RERANK_PER_NEIGHBOUR`] for each, and at least [`RERANK_AT_LEAST`]. Not part of the
/// interface: the tests of the rows a query's search examines derive them from it.
#[doc(hidden)]
pub fn reranked(k: usize) -> usize {
    k.saturating_mul(RERANK_PER_NEIGHBOUR).max(RERANK_AT_LEAST)
}

/// The threshold of rows that pass of VI6 in the store of `shared`: the measured one, or the one a test set.
pub(crate) fn exact_threshold(shared: &crate::Shared) -> u64 {
    (shared.vectors.search_hooks().threshold).unwrap_or(EXACT_THRESHOLD)
}

/// The encoded primary keys of the rows that pass a search through an index when its caller found them, as a query
/// does with its whole filter (VQ7 of the vectors in queries PRD): each row once, all with a vector, more than the
/// threshold of VI6, since at most so many the caller computes every exact distance itself. Not part of the interface.
#[doc(hidden)]
pub trait PassingKeys {
    /// Calls `visit` with each of them, in no particular order.
    fn each(&self, visit: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;
    /// Whether each of `keys`, ascending and distinct, is one of them, in `out`, one for each; `on_step` is told of each
    /// of its own keys it reads to know it ([`Step::Key`]) and may stop it with its error.
    fn contains(
        &self,
        keys: &[&[u8]],
        out: &mut Vec<bool>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()>;
}

/// The rows that pass a search through an index when its caller tells them by their rows, as a query does with its whole
/// filter (VQ7 of the vectors in queries PRD): more than the threshold of VI6, since at most so many the caller computes
/// every exact distance itself. The search considers only the rows with a vector among those it tells. Not part of the
/// interface.
#[doc(hidden)]
pub trait PassingRows {
    /// Whether `row` passes; the row is given back, as the caller may need to hold it to tell.
    fn meets<'r>(&self, row: TableRow<'r>) -> (TableRow<'r>, bool);
}

/// The rows a search through an index searches among, in place of those that meet a filter of VI7: those whose primary
/// keys its caller holds, or those its caller tells by their rows. Not part of the interface.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum Among<'p> {
    Keys(&'p dyn PassingKeys),
    Rows(&'p dyn PassingRows),
}

/// A step of the work of a search through an index among the keys of its caller, which the caller counts and may stop
/// with its error (VQ17 of the vectors in queries PRD). Not part of the interface.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A row read by its primary key, which the query examines (CU16) and the usage counters count as a read of the
    /// primary key (PE18).
    Row,
    /// One of the caller's keys read to know whether a candidate passes: a unit of work.
    Key,
    /// An entry of a list of the index read: a unit of work, neither a row examined nor a read of the primary key, since
    /// the codes of a vector index are not rows (VQ17).
    Entry,
    /// So many more bytes held by the search until it returns, past the most it held before ([`Footprint`]): the caller
    /// charges them to its memory budget, which may stop the search with its error, and gives them all back when the
    /// search returns (VQ17).
    Memory(u64),
    /// An [`Entry`](Step::Entry), then so many more bytes held, as [`Memory`](Step::Memory) tells them: both in one call,
    /// in that order, for an entry whose posting the search holds and which passes the most it held before.
    EntryHeld(u64),
}

/// What a search through an index holds for each posting it reads from its lists, until it returns (VQ17 of the vectors
/// in queries PRD): its place in a round of the lists read, in the pool of candidates, and in the check of the rows
/// known to pass by their keys.
const POSTING_BYTES: usize = size_of::<((usize, f32), &[u8])>()
    + size_of::<(f32, &[u8])>()
    + size_of::<&[u8]>()
    + size_of::<bool>();

/// The vectors of the query's dimension a search through an index holds while it searches: the query vector in work
/// form, and the two the index's codes need (its shift and its step for L2, its weights and its products for the dot
/// product).
const QUERY_VECTORS: usize = 3;

/// What it holds for each candidate it reads by its primary key: its entry in the map of the candidates checked, with
/// the map's control byte.
const CHECKED_BYTES: usize = size_of::<(&[u8], bool)>() + 1;

/// What it holds for each pending row past its key's bytes: the key's copy in the set of the pending rows, with the
/// set's control byte, and its places in the list of those it reads and in the check of their keys.
const PENDING_BYTES: usize =
    size_of::<Vec<u8>>() + 1 + size_of::<((), &[u8])>() + size_of::<&[u8]>() + size_of::<bool>();

/// The memory a search through an index holds (VQ17 of the vectors in queries PRD), roughly: the postings it read, the
/// candidates it checked, the pending rows and the best rows it keeps. It tells its caller ([`Step::Memory`]) each time
/// what it holds passes the most it held before, so that the caller charges the peak to its memory budget; what the
/// search drops is held again before the peak grows. The generation of the index is the store's cache, not the search's.
#[derive(Default)]
struct Footprint {
    /// What it holds now.
    now: usize,
    /// The most it held, which its caller was told of.
    told: usize,
}

impl Footprint {
    /// `bytes` more held, told to `on_step` when they pass the most held before.
    fn add(&mut self, bytes: usize, on_step: &mut dyn FnMut(Step) -> Result<()>) -> Result<()> {
        match self.grow(bytes) {
            0 => Ok(()),
            more => on_step(Step::Memory(more)),
        }
    }

    /// `bytes` more held: how many pass the most held before, which the caller must be told of.
    fn grow(&mut self, bytes: usize) -> u64 {
        self.now = self.now.saturating_add(bytes);
        let more = self.now.saturating_sub(self.told);
        self.told = self.told.max(self.now);
        more as u64
    }

    /// `bytes` no longer held.
    fn sub(&mut self, bytes: usize) {
        self.now = self.now.saturating_sub(bytes);
    }

    /// A [`TopK`] of `k`, its heap held before it is reserved.
    fn top(&mut self, k: usize, on_step: &mut dyn FnMut(Step) -> Result<()>) -> Result<TopK> {
        self.add(TopK::reserved(k), on_step)?;
        Ok(TopK::new(k))
    }

    /// [`TopK::push`] into `top`, what `top` takes more held: at most one row's key and values, which the row read
    /// holds already.
    fn push(
        &mut self,
        top: &mut TopK,
        (key, primary): (f64, &[u8]),
        values: impl FnOnce() -> Vec<Value<'static>>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()> {
        let before = top.bytes();
        top.push(key, primary, values);
        self.change(before, top.bytes(), on_step)
    }

    /// [`TopK::merge`] of `other` into `top`, as `other`'s rows move into `top`.
    fn merge(
        &mut self,
        top: &mut TopK,
        other: TopK,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()> {
        let before = top.bytes();
        self.sub(other.bytes());
        top.merge(other);
        self.change(before, top.bytes(), on_step)
    }

    /// A structure that took `before` bytes and takes `after`.
    fn change(
        &mut self,
        before: usize,
        after: usize,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()> {
        match after.checked_sub(before) {
            Some(more) => self.add(more, on_step),
            None => {
                self.sub(before - after);
                Ok(())
            }
        }
    }
}

/// The rows that pass a search through an index (VI6): those that meet a filter of VI7, which the search finds; those
/// whose primary keys its caller found; or those its caller tells by their rows.
#[derive(Clone, Copy)]
pub(crate) enum Passing<'p> {
    Filter(&'p Filter),
    Keys(&'p dyn PassingKeys),
    Rows(&'p dyn PassingRows),
}

impl<'p> From<Among<'p>> for Passing<'p> {
    fn from(among: Among<'p>) -> Passing<'p> {
        match among {
            Among::Keys(keys) => Passing::Keys(keys),
            Among::Rows(rows) => Passing::Rows(rows),
        }
    }
}

impl Passing<'_> {
    /// Keeps of `rows` those that pass, when that is known by their keys alone: a filter needs their rows, which the
    /// search reads later. `on_step` is told of the work of the caller's keys.
    fn keep_known<T>(
        &self,
        rows: &mut Vec<(T, &[u8])>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()> {
        let Passing::Keys(keys) = self else {
            return Ok(());
        };
        if rows.is_empty() {
            return Ok(());
        }
        rows.sort_unstable_by(|a, b| a.1.cmp(b.1));
        let mut sorted: Vec<&[u8]> = Vec::new();
        krummi_tx::try_reserve(&mut sorted, rows.len())?;
        sorted.extend(rows.iter().map(|(_, key)| *key));
        let mut passes = Vec::new();
        keys.contains(&sorted, &mut passes, on_step)?;
        let mut flags = passes.into_iter();
        rows.retain(|_| flags.next().unwrap_or(false));
        Ok(())
    }

    /// The lists, in the order they are probed, to read when the search needs those before `reach` and has read those
    /// before `read`: those it needs for a filter, whose rows tell whether they pass; and at least as many as it read
    /// before for the caller's keys, so that each pass over them, which reads them all, covers as many lists as all the
    /// passes before it, and a search makes at most one more pass than the doublings of its first probes up to every
    /// list (RR14).
    fn lists_to_read(&self, read: usize, reach: usize) -> usize {
        match self {
            Passing::Filter(_) | Passing::Rows(_) => reach,
            Passing::Keys(_) => reach.max(read.saturating_mul(2)),
        }
    }

    /// Whether `row`, which passed [`keep_known`](Self::keep_known), passes; the row is given back.
    fn meets<'r>(&self, row: TableRow<'r>, scratch: &mut Vec<u8>) -> (TableRow<'r>, bool) {
        match self {
            Passing::Filter(filter) => {
                let meets = filter.meets(|i| row.value(i).expect("a live column"), scratch);
                (row, meets)
            }
            Passing::Keys(_) => (row, true),
            Passing::Rows(rows) => rows.meets(row),
        }
    }
}

impl Searched<'_> {
    /// The vector index `index`'s place among the vector indexes, its column, the column's type and its metric.
    fn indexed(&self, index: &str) -> Result<(usize, &SchemaColumn, VectorType, VectorMetric)> {
        let at = (self.schema.vector_index_position(index))
            .ok_or_else(|| self.folder.missing_vector_index(self.name, index))?;
        let definition = &self.schema.vector_indexes()[at];
        let (_, vector) = super::vector_index::vector_of(self.schema, at);
        let column = self
            .schema
            .column_by_id(definition.column.id)
            .expect("a live column of the index");
        Ok((at, column, vector, definition.metric))
    }

    /// The search of VI5 and VI6 through the vector index `index` (filter first, then distance).
    pub(crate) fn approximate<S: PageSource + ?Sized>(
        &self,
        shared: &crate::Shared,
        tx: &S,
        index: &str,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        let (at, column, vector, _) = self.indexed(index)?;
        let bytes = self.check_query(column, vector, query)?;
        let filter = Filter::check(self.folder, self.name, self.schema, &query.filter)?;
        self.search(
            shared,
            tx,
            at,
            &bytes,
            query,
            Passing::Filter(&filter),
            &mut |_| Ok(()),
        )
    }

    /// The search of [`approximate`](Self::approximate) among the rows of `among`, those whose primary keys its caller
    /// holds or those it tells by their rows, in place of those that meet `query`'s filter, which it does not read (VQ6,
    /// VQ7 of the vectors in queries PRD), and which are more than the threshold of VI6: the caller decided that
    /// ([`PassingKeys`], [`PassingRows`]). `on_step` is told of each row it reads by its primary key and of the work of
    /// the keys and of the lists ([`Step`]), and may stop it with its error.
    pub(crate) fn approximate_among<S: PageSource + ?Sized>(
        &self,
        shared: &crate::Shared,
        tx: &S,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        let (at, column, vector, _) = self.indexed(index)?;
        let bytes = self.check_query(column, vector, query)?;
        self.search(shared, tx, at, &bytes, query, among.into(), on_step)
    }

    /// Whether the vector index `index` has a generation ready (VI5).
    pub(crate) fn has_generation<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        index: &str,
    ) -> Result<bool> {
        let (at, ..) = self.indexed(index)?;
        let state = super::vector_index::read_state(tx, &self.vector_roots[at])?;
        Ok(state.active != 0)
    }

    /// The row of the primary key `primary`, read by it after `on_step` is told ([`Step::Row`]); none when the table does
    /// not have it.
    fn read_by_key<'t, S: PageSource + ?Sized>(
        &'t self,
        tx: &'t S,
        primary: Cow<'t, [u8]>,
        versions: &mut Versions<'t>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<TableRow<'t>>> {
        on_step(Step::Row)?;
        let Some(stored) = krummi_tree::get(tx, self.rows_root, &primary)? else {
            return Ok(None);
        };
        (self.reader)
            .decode(tx, self.at(), versions, primary, stored, false)
            .map(Some)
    }

    /// The search through the vector index at `at` of the query vector `bytes`, normalized, among the rows that pass
    /// (VI5, VI6).
    #[allow(clippy::too_many_arguments)]
    fn search<S: PageSource + ?Sized>(
        &self,
        shared: &crate::Shared,
        tx: &S,
        at: usize,
        bytes: &[u8],
        query: &Nearest<'_>,
        passing: Passing<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        let definition = &self.schema.vector_indexes()[at];
        let (id, vector) = super::vector_index::vector_of(self.schema, at);
        let metric = definition.metric;
        let place = self
            .schema
            .column_position(definition.column.id)
            .expect("a live column");
        let roots = self.vector_roots[at];
        let state = super::vector_index::read_state(tx, &roots)?;
        // The memory the search holds, told to `on_step` (VQ17): first the query vector it prepares.
        let mut footprint = Footprint::default();
        footprint.add(Exact::prepared_bytes(&vector, metric), on_step)?;
        let exact = Exact::new(vector, metric, bytes);
        let hooks = shared.vectors.search_hooks();
        let threshold = exact_threshold(shared);
        // The exact distance of every row that passes (VI5, VI6).
        let exact_all =
            |top: &mut TopK,
             footprint: &mut Footprint,
             on_step: &mut dyn FnMut(Step) -> Result<()>| match passing {
                Passing::Filter(filter) => {
                    self.passing(tx, place, filter, |primary, row, value| {
                        let key = (
                            self.row_key(tx, &exact, (row, place, value), primary)?,
                            primary,
                        );
                        footprint.push(top, key, || self.key_values(row), on_step)?;
                        Ok(true)
                    })
                }
                // The caller searches among its rows only past the threshold, so only without a generation ready, when it
                // computes every exact distance itself: never here.
                Passing::Rows(_) => unreachable!("rows told by the caller with a generation ready"),
                Passing::Keys(keys) => {
                    let mut versions = Versions::default();
                    keys.each(&mut |primary| {
                        // A key of the caller's, which lives only for this call: the row holds a copy.
                        let row = self.read_by_key(
                            tx,
                            Cow::Owned(primary.to_vec()),
                            &mut versions,
                            on_step,
                        )?;
                        if let Some(row) = row
                            && let Some(Value::Vector(value)) = row.value(place)
                        {
                            let key = self.row_key(tx, &exact, (&row, place, &value), primary)?;
                            footprint.push(
                                top,
                                (key, primary),
                                || self.key_values(&row),
                                on_step,
                            )?;
                        }
                        Ok(())
                    })
                }
            };
        let exact_result = |top: TopK| Neighbours {
            exact: true,
            rows: top.into_neighbours(metric),
        };
        // No generation ready (VI5).
        if state.active == 0 {
            let mut top = footprint.top(query.k, on_step)?;
            exact_all(&mut top, &mut footprint, on_step)?;
            return Ok(exact_result(top));
        }
        // The rows the index does not reflect yet (VI5): evaluated exactly, those that pass with their distances.
        let pending = pending_keys(tx, &roots, &mut footprint, on_step)?;
        // The pending rows that pass, read once, with their exact distances.
        let found = (query.k, &exact, &pending, passing);
        let (mut top, pending_passed) =
            self.pending_top(tx, place, found, &mut footprint, on_step)?;
        match passing {
            Passing::Filter(filter) if filter.has_conditions() => {
                // Filter first (VI6): the rows that pass, with their exact distances, as long as they stay under the
                // threshold; past it, the count is all that decides, so the scan stops.
                let mut top = footprint.top(query.k, on_step)?;
                let mut count = 0u64;
                self.passing(tx, place, filter, |primary, row, value| {
                    count += 1;
                    let key = (
                        self.row_key(tx, &exact, (row, place, value), primary)?,
                        primary,
                    );
                    footprint.push(&mut top, key, || self.key_values(row), on_step)?;
                    Ok(count <= threshold)
                })?;
                if count <= threshold {
                    return Ok(exact_result(top));
                }
            }
            Passing::Filter(_) => {
                // Without a filter every row with a vector passes: those the generation holds outside the pending
                // rows, and the pending rows that have one.
                let held = held_outside(tx, &roots, state.active, &pending)?;
                if held + pending_passed as u64 <= threshold {
                    let mut top = footprint.top(query.k, on_step)?;
                    exact_all(&mut top, &mut footprint, on_step)?;
                    return Ok(exact_result(top));
                }
            }
            // More than the threshold pass: the caller counted them, and computes every exact distance itself under it.
            Passing::Keys(_) | Passing::Rows(_) => {}
        }
        let generation =
            super::vector_worker::load_generation(shared, tx, id, &roots, &vector, state.active)?;
        // The query vector in work form and as the index's codes need it, held before they are built.
        let dimension = usize::from(vector.dimension);
        footprint.add(QUERY_VECTORS * dimension * size_of::<f32>(), on_step)?;
        let mut work = Vec::new();
        // The query vector's norm, which no row stores.
        let norm = if vector.cosine {
            super::value::vector_norm(&vector, bytes)
        } else {
            0.0
        };
        super::distance::work_vector(&vector, bytes, norm, &mut work);
        let space = match metric {
            VectorMetric::L2 => super::ivf::Space::L2,
            _ => super::ivf::Space::Dot,
        };
        let prepared = generation.prepare(space, &work);
        let order = generation.probe_order(&work);
        // The order of the lists, which held each list with its distance while it was sorted.
        footprint.add(
            order.len() * (size_of::<(f32, u32)>() + size_of::<u32>()),
            on_step,
        )?;
        let probes = query.probes.unwrap_or_else(|| {
            ((f64::from(generation.lists) * DEFAULT_PROBE_SHARE).ceil() as usize).max(1)
        });
        let wanted = if hooks.rerank_all {
            usize::MAX
        } else {
            reranked(query.k)
        };
        // The postings of the probed lists by their SQ8 distance; in that order, each is checked against the rows that
        // pass and, when it passes, gets its exact distance, until `wanted` passed. That is the best `wanted` of the
        // rows that pass in those lists, as if the rows that pass were found first and only those considered (VI6).
        // While fewer than k pass in the probed lists, the next lists in order join them. Rows known to pass by their
        // keys alone join the postings only when they pass; those of a filter are checked on their rows.
        let mut pool: Vec<(f32, &[u8])> = Vec::new();
        let mut checked: HashMap<&[u8], bool> = HashMap::new();
        let mut versions = Versions::default();
        let mut scratch = Vec::new();
        let order_of =
            |a: &(f32, &[u8]), b: &(f32, &[u8])| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1));
        // The postings of the lists read before the search needed them, of the rows that pass, each with the place of
        // its list in `order`, the farthest first ([`Passing::lists_to_read`]).
        let mut ahead: Vec<((usize, f32), &[u8])> = Vec::new();
        let (mut probed, mut lists_read) = (0, 0);
        loop {
            let reach = (if probed == 0 { probes } else { probed + 1 }).min(order.len());
            if reach > lists_read {
                let to = passing.lists_to_read(lists_read, reach).min(order.len());
                let mut round: Vec<((usize, f32), &[u8])> = Vec::new();
                for (at, list) in order.iter().enumerate().take(to).skip(lists_read) {
                    // The postings that hold the primary key, then those of the long primary keys, which hold its
                    // number.
                    for posting in [
                        super::vector_index::tag::POSTING,
                        super::vector_index::tag::LONG_POSTING,
                    ] {
                        let prefix = super::vector_worker::list_key(posting, state.active, *list);
                        let list_entries = Interval {
                            prefix: &prefix,
                            lower: Unbounded,
                            upper: Unbounded,
                        };
                        let long = posting == super::vector_index::tag::LONG_POSTING;
                        for entry in krummi_tree::Range::new(tx, roots.data, list_entries)? {
                            let (key, code) = entry?;
                            let mut primary = &key[prefix.len()..];
                            // The lists read may hold every row of the index: each entry is work the caller may stop.
                            // The posting of a long primary key reads its key first, which may fail after the entry.
                            if long {
                                on_step(Step::Entry)?;
                                primary =
                                    super::vector_worker::long_primary(tx, roots.data, primary)?;
                            }
                            let held = pending.is_empty() || !pending.contains(primary);
                            // As many as the entries of the lists read: held before, and a failure to hold them is an
                            // error (RR8). The entry and the memory it holds are told in one call.
                            match (long, held) {
                                (true, true) => footprint.add(POSTING_BYTES, on_step)?,
                                (true, false) => {}
                                (false, true) => match footprint.grow(POSTING_BYTES) {
                                    0 => on_step(Step::Entry)?,
                                    more => on_step(Step::EntryHeld(more))?,
                                },
                                (false, false) => on_step(Step::Entry)?,
                            }
                            if held {
                                krummi_tx::try_reserve(&mut round, 1)?;
                                round.push(((at, prepared.distance(code)), primary));
                            }
                        }
                    }
                }
                passing.keep_known(&mut round, on_step)?;
                // The lists read before are nearer in `order` than these, so they stay last.
                round.sort_unstable_by_key(|&((list, _), _)| std::cmp::Reverse(list));
                krummi_tx::try_reserve(&mut round, ahead.len())?;
                round.append(&mut ahead);
                ahead = round;
                lists_read = to;
            }
            while let Some(&((list, distance), primary)) = ahead.last()
                && list < reach
            {
                ahead.pop();
                krummi_tx::try_reserve(&mut pool, 1)?;
                pool.push((distance, primary));
            }
            probed = reach;
            // In order of distance, a window at a time: only the postings the scan reaches are sorted.
            let mut kept = footprint.top(query.k, on_step)?;
            let mut passed = 0usize;
            let (mut start, mut window) = (0, wanted.clamp(64, 1 << 20));
            'scan: while start < pool.len() && passed < wanted {
                let end = start.saturating_add(window).min(pool.len());
                if end < pool.len() {
                    pool[start..].select_nth_unstable_by(end - start - 1, order_of);
                }
                pool[start..end].sort_unstable_by(order_of);
                for &(_, primary) in &pool[start..end] {
                    if passed >= wanted {
                        break 'scan;
                    }
                    let known = checked.get(primary).copied();
                    if known == Some(false) {
                        continue;
                    }
                    let read =
                        self.read_by_key(tx, Cow::Borrowed(primary), &mut versions, on_step)?;
                    let Some(row) = read else {
                        // A posting of a row that is not pending names a row of the snapshot (I-ready).
                        return Err(match krummi_tree::leaf_of(tx, roots.data, primary) {
                            Ok(page) => tx.damaged(page),
                            Err(error) => error,
                        });
                    };
                    let (row, meets) = passing.meets(row, &mut scratch);
                    if known.is_none() {
                        footprint.add(CHECKED_BYTES, on_step)?;
                    }
                    checked.insert(primary, meets);
                    if !meets {
                        continue;
                    }
                    if let Some(Value::Vector(value)) = row.value(place) {
                        passed += 1;
                        let key = (
                            self.row_key(tx, &exact, (&row, place, &value), primary)?,
                            primary,
                        );
                        footprint.push(&mut kept, key, || self.key_values(&row), on_step)?;
                    }
                }
                start = end;
                window = window.saturating_mul(2);
            }
            if passed + pending_passed >= query.k || probed >= order.len() {
                footprint.merge(&mut top, kept, on_step)?;
                break;
            }
            // Dropped: the next pass keeps its rows again.
            footprint.sub(kept.bytes());
        }
        Ok(Neighbours {
            exact: false,
            rows: top.into_neighbours(metric),
        })
    }

    /// How many rows with a vector the table has, when the vector index `index` has a generation ready: the rows that
    /// pass its search without a filter (VI6), counted as that search counts them, those its generation holds outside
    /// its pending rows by its counters, and the pending rows with a vector, each read by its primary key after
    /// `on_step` is told ([`Step::Row`]). `None` without a generation ready.
    pub(crate) fn rows_with_vector<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>> {
        let (at, column, ..) = self.indexed(index)?;
        let roots = self.vector_roots[at];
        let state = super::vector_index::read_state(tx, &roots)?;
        if state.active == 0 {
            return Ok(None);
        }
        let place = (self.schema.column_position(column.id)).expect("a live column");
        let pending = pending_keys(tx, &roots, &mut Footprint::default(), on_step)?;
        let mut count = held_outside(tx, &roots, state.active, &pending)?;
        let mut versions = Versions::default();
        for key in &pending {
            let row = self.read_by_key(tx, Cow::Borrowed(key), &mut versions, on_step)?;
            if let Some(row) = row
                && let Some(Value::Vector(_)) = row.value(place)
            {
                count += 1;
            }
        }
        Ok(Some(count))
    }

    /// The best `k` of the `pending` rows that exist with a vector and pass, by their exact distances, and how many of
    /// them there are; the memory it holds counted in `footprint`.
    fn pending_top<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        place: usize,
        (k, exact, pending, passing): (usize, &Exact<'_>, &HashSet<Vec<u8>>, Passing<'_>),
        footprint: &mut Footprint,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<(TopK, usize)> {
        let mut top = footprint.top(k, on_step)?;
        let mut count = 0;
        let mut versions = Versions::default();
        let mut scratch = Vec::new();
        let mut keys: Vec<((), &[u8])> = pending.iter().map(|key| ((), key.as_slice())).collect();
        passing.keep_known(&mut keys, on_step)?;
        for (_, key) in keys {
            let Some(row) = self.read_by_key(tx, Cow::Borrowed(key), &mut versions, on_step)?
            else {
                continue;
            };
            let (row, meets) = passing.meets(row, &mut scratch);
            if !meets {
                continue;
            }
            if let Some(Value::Vector(value)) = row.value(place) {
                count += 1;
                let compared = (self.row_key(tx, exact, (&row, place, &value), key)?, key);
                footprint.push(&mut top, compared, || self.key_values(&row), on_step)?;
            }
        }
        Ok((top, count))
    }
}

/// The primary keys of the rows a vector index with the roots `roots` does not reflect yet: its pending rows (VI5),
/// each held in `footprint` before it is copied.
fn pending_keys<S: PageSource + ?Sized>(
    tx: &S,
    roots: &VectorRoots,
    footprint: &mut Footprint,
    on_step: &mut dyn FnMut(Step) -> Result<()>,
) -> Result<HashSet<Vec<u8>>> {
    let mut pending = HashSet::new();
    let all = Interval {
        prefix: &[],
        lower: Unbounded,
        upper: Unbounded,
    };
    for entry in krummi_tree::Range::new(tx, roots.pending, all)? {
        let key = entry?.0;
        footprint.add(PENDING_BYTES + key.len(), on_step)?;
        pending.insert(key.to_vec());
    }
    Ok(pending)
}

/// The rows the generation `active` of a vector index with the roots `roots` holds outside its `pending` rows, by its
/// counters: each of them has a vector, as it was when the generation took it, and has not changed since.
fn held_outside<S: PageSource + ?Sized>(
    tx: &S,
    roots: &VectorRoots,
    active: u32,
    pending: &HashSet<Vec<u8>>,
) -> Result<u64> {
    let (entries, _) = super::vector_worker::read_counters(tx, roots.data, active)?;
    let mut held = 0u64;
    for key in pending {
        if let Some(reference) = super::vector_worker::row_ref(tx, roots.data, key)? {
            let locator = reference.locator(active);
            held += u64::from(krummi_tree::get(tx, roots.data, &locator)?.is_some());
        }
    }
    Ok(entries - held.min(entries))
}

impl ReadTransaction<'_> {
    /// The k nearest neighbours of `query`'s vector among the rows of `table` that pass its filter, through the vector
    /// index `index`, which decides the column and the metric (VI5, VI6). The filter is evaluated first: when at most a
    /// threshold of rows pass, it computes the exact distance of each of them and the result is exact; otherwise it
    /// probes the lists of the index nearest to the query, considering only the rows that passed, goes on to the next
    /// lists while fewer than k of them were found, and reranks the candidates with their exact distances, so it returns
    /// k rows whenever at least k pass; the result is then approximate. The rows the index does not reflect yet (its
    /// pending rows) are evaluated exactly, so the worker's lag hides none; while no generation is ready, the search is
    /// exact. Fails as [`nearest_exact`](Self::nearest_exact), with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for an index name without 1 to 1,024 bytes and
    /// [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema) for a vector index the table does not have (a
    /// secondary index's name included), instead of the failures of the column and the metric.
    pub fn nearest(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        self.folder.check_index_name(index)?;
        self.check_table(table)?;
        table
            .searched(self.folder)
            .approximate(self.store, &self.inner, index, query)
    }
}

impl WriteTransaction<'_> {
    /// [`ReadTransaction::nearest`] over the rows this write sees, with its failures, and with
    /// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound) for a handle of a table the write deleted. It is not a
    /// change for T10 and ends no reference.
    pub fn nearest(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        query: &Nearest<'_>,
    ) -> Result<Neighbours> {
        self.folder.check_index_name(index)?;
        let owned = self.owned_searched(table)?;
        owned
            .searched(self.folder)
            .approximate(self.store, &self.inner, index, query)
    }

    /// [`ReadTransaction::nearest_among`] over the rows this write sees.
    pub(crate) fn nearest_among(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        let counters = Arc::clone(&self.live_table(table)?.counters);
        let owned = self.owned_searched(table)?;
        let mut counted = counted(&counters, on_step);
        owned.searched(self.folder).approximate_among(
            self.store,
            &self.inner,
            index,
            query,
            among,
            &mut counted,
        )
    }

    /// [`ReadTransaction::vector_rows`] over the rows this write sees.
    pub(crate) fn vector_rows(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>> {
        let counters = Arc::clone(&self.live_table(table)?.counters);
        let owned = self.owned_searched(table)?;
        let mut counted = counted(&counters, on_step);
        (owned.searched(self.folder)).rows_with_vector(&self.inner, index, &mut counted)
    }

    /// The threshold of rows that pass of VI6 in this write's store.
    pub(crate) fn vector_threshold(&self) -> u64 {
        exact_threshold(self.store)
    }

    /// [`ReadTransaction::vector_generation`] in the snapshot of this write.
    pub(crate) fn vector_generation(&self, table: &WriteTable<'_>, index: &str) -> Result<bool> {
        let owned = self.owned_searched(table)?;
        owned
            .searched(self.folder)
            .has_generation(&self.inner, index)
    }
}

impl ReadTransaction<'_> {
    /// The search of [`nearest`](Self::nearest) among the rows of `table` of `among`, whose encoded primary keys its
    /// caller holds or which it tells by their rows, in place of those that meet `query`'s filter, which it does not
    /// read: a query's `nearest` through a vector index (VQ6, VQ7 of the vectors in queries PRD), which are more than the
    /// threshold of VI6. `on_step` is told before each row it reads by its primary key, which the usage counters count
    /// as a read of the primary key (PE18 of the plans and explain PRD), and of the work of the keys and of the lists
    /// ([`Step`]); its error stops the search.
    pub(crate) fn nearest_among(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        self.check_table(table)?;
        let mut counted = counted(&table.counters, on_step);
        table.searched(self.folder).approximate_among(
            self.store,
            &self.inner,
            index,
            query,
            among,
            &mut counted,
        )
    }

    /// How many rows of `table` have a vector, when the vector index `index` has a generation ready: the rows that pass
    /// the search through it of a query without a filter, as [`nearest`](Self::nearest) counts them (VI6), to decide
    /// whether it goes through the index (VQ6 of the vectors in queries PRD); `None` without a generation ready.
    /// `on_step` is told before each pending row it reads by its primary key, which the usage counters count as a read of
    /// the primary key; its error stops it.
    pub(crate) fn vector_rows(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>> {
        self.check_table(table)?;
        let mut counted = counted(&table.counters, on_step);
        (table.searched(self.folder)).rows_with_vector(&self.inner, index, &mut counted)
    }

    /// The threshold of rows that pass of VI6 in this transaction's store: at most so many, a search through a vector
    /// index computes every exact distance.
    pub(crate) fn vector_threshold(&self) -> u64 {
        exact_threshold(self.store)
    }

    /// Whether the vector index `index` of `table` has a generation ready in this snapshot (VI5).
    pub(crate) fn vector_generation(&self, table: &ReadTable<'_>, index: &str) -> Result<bool> {
        self.check_table(table)?;
        table
            .searched(self.folder)
            .has_generation(&self.inner, index)
    }
}

/// `on_step`, with each row read by its primary key counted in `counters`.
fn counted<'c>(
    counters: &'c super::usage::TableCounters,
    on_step: &'c mut dyn FnMut(Step) -> Result<()>,
) -> impl FnMut(Step) -> Result<()> + 'c {
    move |step| {
        if step == Step::Row {
            counters.primary.add(super::usage::Tree::Seeks, 1);
            counters.primary.add(super::usage::Tree::Read, 1);
        }
        on_step(step)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::Bound;

    use super::{Among, Nearest, PassingKeys, Step};
    use crate::table::key::KeyColumn;
    use crate::table::value::{ColumnType, Value, VectorElement, VectorType};
    use crate::{
        Column, ErrorKind, FilterCondition, IndexMode, Result, Schema, Store, StoreOptions,
        TableMode, VectorIndexDefinition, VectorIndexState, VectorMetric,
    };

    /// Encoded primary keys, ascending: what a query gives a search through an index. Each membership check reads them
    /// all, as a merge of keys that spilled does, and counts its passes.
    struct Keys {
        keys: Vec<Vec<u8>>,
        passes: Cell<u64>,
    }

    impl Keys {
        /// The keys of the rows `ids` of the table of [`table`].
        fn of(ids: impl Iterator<Item = i64>) -> Keys {
            let mut keys: Vec<Vec<u8>> = ids
                .map(|id| {
                    let mut key = Vec::new();
                    KeyColumn::primary(ColumnType::I64)
                        .encode(&Value::I64(id), &mut key)
                        .unwrap();
                    key
                })
                .collect();
            keys.sort();
            Keys {
                keys,
                passes: Cell::new(0),
            }
        }
    }

    impl PassingKeys for Keys {
        fn each(&self, visit: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
            self.keys.iter().try_for_each(|key| visit(key))
        }

        fn contains(
            &self,
            keys: &[&[u8]],
            out: &mut Vec<bool>,
            on_step: &mut dyn FnMut(Step) -> Result<()>,
        ) -> Result<()> {
            self.passes.set(self.passes.get() + 1);
            out.clear();
            let mut held = self.keys.iter().peekable();
            for key in keys {
                while held.next_if(|h| h.as_slice() < *key).is_some() {
                    on_step(Step::Key)?;
                }
                out.push(held.peek().is_some_and(|h| h.as_slice() == *key));
            }
            Ok(())
        }
    }

    fn vector(id: i64) -> Value<'static> {
        let values: Vec<u8> = (0..4)
            .flat_map(|d| (((id * 37 + d * 101) % 997) as f32 / 10.0).to_le_bytes())
            .collect();
        Value::Vector(values.into())
    }

    /// A temporary store with `t (id i64 key, v vector f32 4, g i32)`, 2,000 rows whose `g` is `id % 100` and whose `v`
    /// is [`vector`] of `id` (null when `id % 25` is 3), and the vector index `near` over `v` with `l2`.
    fn table() -> Store {
        let store = Store::open_temporary(&StoreOptions::default()).unwrap();
        store.set_vector_training_rows(Some(10_000));
        let ty = VectorType {
            element: VectorElement::F32,
            dimension: 4,
            cosine: false,
        };
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("v", ColumnType::Vector(ty)),
                Column::new("g", ColumnType::I32),
            ],
            &["id"],
        );
        let mut write = store.write().unwrap();
        let table = write
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        for id in 0..2_000 {
            let v = if id % 25 == 3 {
                Value::Null
            } else {
                vector(id)
            };
            let row = [
                ("id", Value::I64(id)),
                ("v", v),
                ("g", Value::I32((id % 100) as i32)),
            ];
            write.insert_row(&table, &row).unwrap();
        }
        let definition = VectorIndexDefinition::new("near", "v", VectorMetric::L2);
        write
            .create_vector_index(&table, &definition, IndexMode::CreateNew)
            .unwrap();
        write.commit().unwrap();
        store
    }

    /// The search of `store`'s table among the rows whose `g` is under `g`, through their filter and through their keys,
    /// with the rows the second read by key and its passes over the keys.
    fn search(store: &Store, g: i32) -> (super::Neighbours, super::Neighbours, u64, u64) {
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        let filter = vec![FilterCondition::Range {
            column: "g",
            lower: Bound::Included(Value::I32(0)),
            upper: Bound::Excluded(Value::I32(g)),
        }];
        let query = Nearest::new(vector(5), 10);
        let with_filter = read
            .nearest(&table, "near", &query.clone().with_filter(filter))
            .unwrap();
        // Every row that passes the filter, the null vectors too, which the search leaves out.
        let keys = Keys::of((0..2_000).filter(|id| id % 100 < i64::from(g)));
        let mut read_rows = 0;
        let among = read
            .nearest_among(&table, "near", &query, Among::Keys(&keys), &mut |step| {
                read_rows += u64::from(step == Step::Row);
                Ok(())
            })
            .unwrap();
        (among, with_filter, read_rows, keys.passes.get())
    }

    /// A search among the keys of the rows that pass is the search with the filter that they pass, whether it computes
    /// every exact distance (no generation is ready) or goes through the index (more than the threshold pass, which is
    /// the caller's to decide); the query's encoding of the primary key (`KeyColumn::primary`) is the table's.
    #[test]
    fn a_search_among_keys_is_the_search_with_their_filter() {
        let store = table();
        store.set_vector_search_threshold(Some(10));
        let (among, with_filter, read_rows, _) = search(&store, 30);
        assert_eq!(among, with_filter, "no generation");
        assert!(among.exact);
        assert!(read_rows > 0);
        store.wait_vector_idle();
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        assert_eq!(
            read.vector_index_info(&t, "near").unwrap().state,
            VectorIndexState::Ready
        );
        drop(read);
        let (among, with_filter, read_rows, _) = search(&store, 30);
        assert_eq!(among, with_filter, "ready");
        assert!(!among.exact);
        assert!(read_rows > 0);
    }

    /// S3 of the vector query performance run: a search tells first of the memory of the query vector it prepares, its
    /// four `f32` elements in `f64` for `l2`, before any other step, with a generation ready or without.
    #[test]
    fn a_search_tells_first_of_its_prepared_query() {
        let store = table();
        store.set_vector_search_threshold(Some(10));
        let first = |store: &Store| {
            let read = store.read().unwrap();
            let t = read.open_table("t").unwrap();
            let keys = Keys::of(0..2_000);
            let mut steps = Vec::new();
            read.nearest_among(
                &t,
                "near",
                &Nearest::new(vector(5), 10),
                Among::Keys(&keys),
                &mut |step| {
                    steps.push(step);
                    Ok(())
                },
            )
            .unwrap();
            steps[0]
        };
        assert_eq!(first(&store), Step::Memory(32), "no generation");
        store.wait_vector_idle();
        assert_eq!(first(&store), Step::Memory(32), "ready");
    }

    /// R1-001, R3 and R4 of the T3 review (RR14): when few rows pass, the search goes on to list after list, and the
    /// lists it reads ahead of them double, so that it reads the caller's keys, a pass over them all for each read, at
    /// most once more than the doublings of its first probes up to every list. The result is the one of the filter's
    /// search, which reads the lists one at a time. A step's error stops the search.
    #[test]
    fn a_search_among_few_keys_reads_them_a_logarithmic_number_of_times() {
        let store = table();
        store.set_vector_search_threshold(Some(10));
        store.wait_vector_idle();
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        let lists = read.vector_index_info(&t, "near").unwrap().lists.unwrap();
        // The 15 rows farthest from the query vector, which pass in the lists probed last.
        let query = Nearest::new(vector(5), 10);
        let squares = |id: i64| match (vector(id), vector(5)) {
            (Value::Vector(a), Value::Vector(b)) => (a.chunks(4).zip(b.chunks(4)))
                .map(|(x, y)| {
                    let d = f32::from_le_bytes(x.try_into().unwrap())
                        - f32::from_le_bytes(y.try_into().unwrap());
                    f64::from(d * d)
                })
                .sum::<f64>(),
            _ => unreachable!("vectors"),
        };
        let mut far: Vec<i64> = (0..2_000).filter(|id| id % 25 != 3).collect();
        far.sort_by(|a, b| squares(*b).total_cmp(&squares(*a)));
        far.truncate(15);
        let keys = Keys::of(far.iter().copied());
        let among = read
            .nearest_among(&t, "near", &query, Among::Keys(&keys), &mut |_| Ok(()))
            .unwrap();
        assert!(!among.exact);
        assert_eq!(among.rows.len(), 10);
        let most = 2 + u64::from(lists.next_power_of_two().trailing_zeros());
        let passes = keys.passes.get();
        assert!(
            passes <= most,
            "{passes} passes over the keys, {lists} lists"
        );
        drop(read);
        let (among, with_filter, _, _) = search(&store, 2);
        assert_eq!(among, with_filter);
        assert!(!among.exact);
        // The error of a step of the keys stops the search with it.
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        let stop = read.nearest_among(
            &t,
            "near",
            &query,
            Among::Keys(&keys),
            &mut |step| match step {
                Step::Key => Err(crate::QueryError::new(ErrorKind::Cancelled, "stopped").into()),
                Step::Row | Step::Entry | Step::Memory(_) | Step::EntryHeld(_) => Ok(()),
            },
        );
        assert_eq!(stop.err().map(|e| e.kind()), Some(ErrorKind::Cancelled));
    }

    /// Keys held in memory and looked up by binary search, as a query holds those that did not spill: knowing whether a
    /// candidate passes reads none of them, so it tells of no step.
    struct HeldKeys(Keys);

    impl PassingKeys for HeldKeys {
        fn each(&self, visit: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
            self.0.each(visit)
        }

        fn contains(
            &self,
            keys: &[&[u8]],
            out: &mut Vec<bool>,
            _: &mut dyn FnMut(Step) -> Result<()>,
        ) -> Result<()> {
            out.clear();
            let held = &self.0.keys;
            out.extend(
                keys.iter()
                    .map(|key| held.binary_search_by(|k| k.as_slice().cmp(key)).is_ok()),
            );
            Ok(())
        }
    }

    /// R4-001 and R1-001 of the T3b review (RR10): each entry of the lists the search reads is a unit of work its caller
    /// is told of, so a cancellation stops the reading of the lists, which may hold every row of the index, even when the
    /// caller's keys are in memory and tell of no step. Stopped at its first entry, the search reads no row.
    #[test]
    fn a_step_error_stops_the_reading_of_the_lists() {
        let store = table();
        store.set_vector_search_threshold(Some(10));
        store.wait_vector_idle();
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        let keys = HeldKeys(Keys::of((0..2_000).filter(|id| id % 100 < 30)));
        let query = Nearest::new(vector(5), 10);
        let mut rows = 0;
        let found = read.nearest_among(&t, "near", &query, Among::Keys(&keys), &mut |_| Ok(()));
        assert!(!found.unwrap().exact);
        let stop = read.nearest_among(
            &t,
            "near",
            &query,
            Among::Keys(&keys),
            &mut |step| match step {
                Step::Row => {
                    rows += 1;
                    Ok(())
                }
                Step::Memory(_) => Ok(()),
                _ => Err(crate::QueryError::new(ErrorKind::Cancelled, "stopped").into()),
            },
        );
        assert_eq!(stop.err().map(|e| e.kind()), Some(ErrorKind::Cancelled));
        assert_eq!(rows, 0, "rows read before the lists");
    }
}
