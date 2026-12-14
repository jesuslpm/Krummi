//! The search of a query's or a plan's `nearest` (VQ5 to VQ7, VQ17 of the vectors in queries PRD): the rows of its input
//! with a distance, the `k` nearest by their exact distances, ties broken by the primary key. Without a vector index it
//! keeps them in a sort, a `top_k` by the distance's key and the primary key, which admits a row only when it can still
//! be among the `k` nearest. With one (`index`), the rows that pass decide, once (VQ6): at most the threshold of VI6, the
//! sort alone gives the result, exact; past it, the search through the index among them, approximate. It does so only
//! when the index has a generation ready in the execution's snapshot, and never with `k` 0 or a null query vector;
//! otherwise the sort gives the result. How the search tells the rows that pass depends on its input ([`Members`]): a
//! plan's input may give a row more than once (VQ8), so a plan keeps the encoded primary keys of the rows that pass, as
//! the table encodes them, in a distinct sort charged to the execution's memory budget that spills past it. A query's
//! input gives each row once, so a query counts its rows only up to the threshold, or takes the index's count when
//! every row of the table passes, and the search through the index asks the query's predicate of each row it reads.
//! Each execution records the path it took in its [`Control`].

use std::ops::Bound::Unbounded;
use std::rc::Rc;
use std::sync::Arc;

use crate::table::TableRow;
use crate::table::key::{KeyColumn, Span};
use crate::table::nearest::{Among, PassingRows, Step};
use crate::table::value::Value;
use crate::table::{Nearest, Neighbour};
use crate::{Error, ErrorKind, QueryError, Result};

use super::access::TableAccess;
use super::cursor::{SortedRows, SortedSource};
use super::exec::{Arg, Columns, Control, Held, OWNED, Predicate, RawRow, value_bytes};
use super::extract::Extraction;
use super::limits::ExecutionBudgets;
use super::sort::{SortedKeys, Sorter, SpillPlace, push_nearest};

/// The path an execution of a `nearest` took (VQ6, VQ10 of the vectors in queries PRD), which its explanation with
/// execution writes as its `path`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearestPath {
    /// Every other case: the exact distance of every row that passed, without `index`, without a ready generation,
    /// with at most the threshold of VI6 passing, with `k` 0, with a null query vector, or without searching at all.
    Exact,
    /// It probed lists of a generation of its vector index, even if it probed them all: the result may not be the `k`
    /// exact neighbours.
    Approximate,
}

impl NearestPath {
    /// Its name in an explanation: `"exact"` or `"approximate"`.
    pub fn name(self) -> &'static str {
        match self {
            NearestPath::Exact => "exact",
            NearestPath::Approximate => "approximate",
        }
    }
}

/// What a `nearest` with a vector index reads of its rows: the index; the position of the vector column; and the
/// primary key's columns, each by its position in the rows, its position among the table's `width` columns and its
/// key column.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ThroughIndex {
    pub index: Arc<str>,
    pub column: usize,
    pub primary: Vec<(usize, usize, KeyColumn)>,
    pub width: usize,
}

/// The query vector of the distance at `distance` among the rows' positions, past the table's `width` columns the
/// `extractions`, from the values `args`: null when it is not a distance.
pub(crate) fn query_vector<'a>(
    extractions: &[Extraction],
    width: usize,
    distance: usize,
    args: &'a [Arg],
) -> &'a Value<'static> {
    const NULL: &Value<'static> = &Value::Null;
    let param = (distance.checked_sub(width))
        .and_then(|number| extractions.get(number))
        .and_then(|x| x.distance)
        .map(|d| d.param);
    match param.and_then(|p| args.get(p)) {
        Some(Arg::Scalar(value)) => value,
        _ => NULL,
    }
}

/// How the search through an index of a `nearest` knows the rows that pass (VQ6, VQ7 of the vectors in queries PRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Members {
    /// By their encoded primary keys, kept in a distinct sort charged to the execution's memory budget that spills like
    /// `key_union`'s: a plan's input may give a primary key more than once (VQ8), and only its keys tell the rows it
    /// gave.
    Keys,
    /// By their rows, which the query's whole filter tells ([`QueryRows`]): a query's input gives each row once (a scan,
    /// an index scan of one entry per row, or a union that gives each row once), so the rows that pass are counted as
    /// they come, and past the threshold of VI6 the search needs no more of them. Without a filter (`filtered` false)
    /// every row with a vector passes, and the index counts them without reading the table, as the search of 7.6 does.
    Rows { filtered: bool },
}

/// What starting the search through an index needs, before its input gives a row.
pub(crate) struct Start<'t> {
    pub table: Rc<dyn TableAccess<'t> + 't>,
    pub through: ThroughIndex,
    pub vector: Value<'static>,
    pub k: u64,
    pub budgets: ExecutionBudgets,
    pub spill: Option<SpillPlace>,
    pub members: Members,
    /// An exact search like the `nearest`'s, empty: the one it falls back to when the search through the index uses up
    /// the execution's memory ([`fall_back`]).
    pub fallback: Sorter<'t>,
}

impl<'t> Start<'t> {
    /// The search through the index for the `k` nearest to the query vector among the rows that pass, with its failures
    /// at `path`; none when it would find nothing (`k` 0, a null query vector), when the index has no generation ready
    /// in the execution's snapshot, when the search is exact whatever passes (VI5), and when a query without a filter
    /// has at most the threshold of VI6 rows with a vector, whose exact search decides.
    fn begin(
        self,
        path: &str,
        exact: &Sorter<'_>,
        control: &mut Control,
    ) -> Result<Option<Through<'t>>> {
        let k = usize::try_from(self.k).unwrap_or(usize::MAX);
        if k == 0
            || self.vector == Value::Null
            || !self.table.vector_generation(&self.through.index)?
        {
            return Ok(None);
        }
        let threshold = self.table.vector_threshold();
        let passing = match self.members {
            Members::Keys => {
                let keys = (self.through.primary.iter())
                    .map(|&(_, place, column)| (place, column))
                    .collect();
                let project = self.through.primary.iter().map(|&(_, place, _)| place);
                let keys = Sorter::new(
                    keys,
                    project.collect(),
                    u64::MAX,
                    self.budgets,
                    self.spill,
                    path.into(),
                );
                Passing::Keys {
                    keys: Box::new(keys.distinct().sharing_spill(exact)),
                    pushed: 0,
                    count_at: threshold.saturating_add(1),
                }
            }
            Members::Rows { filtered: true } => Passing::Rows { passed: 0 },
            Members::Rows { filtered: false } => {
                // The pending rows' keys the count holds, given back once it is done. When they use up the memory, the
                // exact search decides, which spills (VQ17).
                let mut held = control.held();
                let mut exhausted = false;
                let rows = (self.table).vector_rows(
                    &self.through.index,
                    &mut step(control, (&mut held, &mut exhausted), path),
                );
                held.release_all(control, path);
                let rows = match rows {
                    Err(_) if exhausted => return Ok(None),
                    rows => rows?,
                };
                match rows {
                    Some(rows) if past_threshold(rows, threshold) => Passing::Rows { passed: rows },
                    _ => return Ok(None),
                }
            }
        };
        Ok(Some(Through {
            threshold,
            table: self.table,
            through: self.through,
            vector: self.vector,
            k,
            passing,
            fallback: self.fallback,
        }))
    }
}

/// What a search through an index counts or keeps of the rows that pass, as [`Members`] says.
enum Passing<'t> {
    Keys {
        keys: Box<Sorter<'t>>,
        /// The rows with a vector its input gave, each time it gave them: as many as the distinct keys, or more when the
        /// input repeats a key (VQ8).
        pushed: u64,
        /// The rows pushed at which the distinct keys are counted next, while the exact search is kept.
        count_at: u64,
    },
    /// The rows with a vector that passed, each once, up to one past the threshold.
    Rows { passed: u64 },
}

/// The search through a vector index of an execution, with what it knows of the rows that passed.
struct Through<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    through: ThroughIndex,
    vector: Value<'static>,
    k: usize,
    passing: Passing<'t>,
    threshold: u64,
    fallback: Sorter<'t>,
}

/// Whether `distinct` primary keys of rows that pass are past `threshold`, that of VI6, when the search goes through the
/// index: the one decision of the threshold of a `nearest` (VQ6); at most so many, the exact search decides.
fn past_threshold(distinct: u64, threshold: u64) -> bool {
    distinct > threshold
}

/// What a search through an index tells of its work, counted by the execution's `control` (VQ17): each row it reads by
/// its primary key is examined; each key of the caller's it reads, and each entry of a list, is a unit of work; and the
/// memory it holds is kept in `held` for the `nearest` at `path`, which fails past the memory budget and then sets
/// `exhausted`.
fn step<'c>(
    control: &'c mut Control,
    (held, exhausted): (&'c mut Held, &'c mut bool),
    path: &'c str,
) -> impl FnMut(Step) -> Result<()> + 'c {
    move |step| match step {
        Step::Row => control.examine(),
        Step::Key | Step::Entry => control.tick(),
        Step::Memory(bytes) => reserve(control, held, exhausted, bytes, path),
        Step::EntryHeld(bytes) => {
            control.tick()?;
            reserve(control, held, exhausted, bytes, path)
        }
    }
}

/// `bytes` more kept in `held` for the `nearest` at `path`, which sets `exhausted` when they pass the memory budget.
fn reserve(
    control: &mut Control,
    held: &mut Held,
    exhausted: &mut bool,
    bytes: u64,
    path: &str,
) -> Result<()> {
    let kept = held.reserve(control, bytes, path);
    // A reservation fails with limit exceeded only past the memory budget; the cancellation and the deadline, which it
    // checks first, fail with their own kinds.
    *exhausted = matches!(&kept, Err(e) if e.kind() == ErrorKind::LimitExceeded);
    kept
}

/// The rows that pass a query's whole filter (VQ7 of the vectors in queries PRD), told to the search through an index by
/// evaluating the query's predicate on each row it considers, as the query's cursor evaluates it on the rows of its
/// input: every row without a predicate. The search considers only those with a vector, whose distance is not null.
pub(crate) struct QueryRows<'a> {
    pub predicate: Option<&'a Predicate<'a>>,
    pub columns: &'a Columns,
}

impl PassingRows for QueryRows<'_> {
    fn meets<'r>(&self, row: TableRow<'r>) -> (TableRow<'r>, bool) {
        let Some(predicate) = self.predicate else {
            return (row, true);
        };
        let row = RawRow::Table(row);
        let passes = predicate.passes(self.columns, &row);
        match row {
            RawRow::Table(row) => (row, passes),
            _ => unreachable!("the table row just wrapped"),
        }
    }
}

/// The search of a `nearest`, fed the rows that pass one at a time.
pub(crate) struct NearestSearch<'t> {
    /// The exact search: dropped once more distinct keys than the threshold passed, when the search through the index
    /// decides.
    exact: Option<Sorter<'t>>,
    /// The position of the distance in the rows.
    distance: usize,
    /// The `nearest`'s path, where its failures are and its search is recorded.
    path: Arc<str>,
    start: Option<Box<Start<'t>>>,
    through: Option<Through<'t>>,
}

impl<'t> NearestSearch<'t> {
    /// The search with the exact search `exact` of the distance at `distance`, and with `start` the search through an
    /// index, which begins before the first row.
    pub(crate) fn new(
        exact: Sorter<'t>,
        distance: usize,
        path: Arc<str>,
        start: Option<Start<'t>>,
    ) -> NearestSearch<'t> {
        // Its sorts share one spill budget, the operator's (VQ17, CS8).
        let start = start.map(|start| {
            let fallback = start.fallback.sharing_spill(&exact);
            Box::new(Start { fallback, ..start })
        });
        NearestSearch {
            exact: Some(exact),
            distance,
            path,
            start,
            through: None,
        }
    }

    /// Begins the search, before its input gives a row: whether it needs its input's rows, which a query without a
    /// filter whose rows with a vector are past the threshold of VI6 does not, since the index counted them.
    pub(crate) fn begin(&mut self, control: &mut Control) -> Result<bool> {
        if let Some(start) = self.start.take() {
            let exact = self
                .exact
                .as_ref()
                .expect("the exact search before the first row");
            self.through = start.begin(&self.path, exact, control)?;
            if let Some(Through {
                passing: Passing::Rows { passed },
                threshold,
                ..
            }) = &self.through
                && past_threshold(*passed, *threshold)
                && let Some(exact) = self.exact.take()
            {
                exact.discard(control);
            }
        }
        Ok(self.wants_rows())
    }

    /// Whether it needs more of its input's rows: not once it searches through the index among rows its query's
    /// predicate tells.
    fn wants_rows(&self) -> bool {
        self.exact.is_some()
            || matches!(&self.through, Some(t) if matches!(t.passing, Passing::Keys { .. }))
    }

    /// Adds the row in `slot`, which passed, whose columns `columns` reads, taking it out of the slot only when it
    /// keeps it: whether it needs more rows.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        slot: &mut RawRow<'t>,
        control: &mut Control,
    ) -> Result<bool> {
        if let Some(through) = &mut self.through {
            let index = &through.through;
            // A row without a vector is never a neighbour.
            if columns.value(slot, index.column) == Value::Null {
                return Ok(true);
            }
            match &mut through.passing {
                Passing::Keys {
                    keys,
                    pushed,
                    count_at,
                } => {
                    let mut key = Vec::new();
                    krummi_tx::try_reserve(&mut key, index.width)?;
                    key.resize(index.width, Value::Null);
                    for &(at, place, _) in &index.primary {
                        key[place] = columns.value(slot, at).into_owned();
                    }
                    // Its two sorts make room for each other, where only the other can give memory back (CS8).
                    let beside = self.exact.as_mut().map(|exact| (exact, columns));
                    keys.push_beside(&OWNED, RawRow::Owned(key, Vec::new()), beside, control)?;
                    *pushed += 1;
                    // Past the threshold of pushes, the distinct keys are counted, at least: a repeated key counts once.
                    // While they are not past it, the next count waits until the pushes double, so the counts take time
                    // in proportion to the pushes (RR14).
                    if self.exact.is_some() && *pushed >= *count_at {
                        let distinct = keys.distinct_at_least(control)?;
                        if past_threshold(distinct, through.threshold)
                            && let Some(exact) = self.exact.take()
                        {
                            exact.discard(control);
                        }
                        *count_at = pushed.saturating_mul(2);
                    }
                }
                // Each row once: past the threshold, the index decides, among the rows the predicate tells.
                Passing::Rows { passed } => {
                    *passed += 1;
                    if past_threshold(*passed, through.threshold) {
                        if let Some(exact) = self.exact.take() {
                            exact.discard(control);
                        }
                        return Ok(false);
                    }
                }
            }
        }
        if let Some(exact) = &mut self.exact {
            let beside = match &mut self.through {
                Some(Through {
                    passing: Passing::Keys { keys, .. },
                    ..
                }) => Some((&mut **keys, &OWNED)),
                _ => None,
            };
            push_nearest(exact, columns, slot, self.distance, beside, control)?;
        }
        Ok(self.wants_rows())
    }

    /// The rows it found, the nearest first, recording its path in `control`: the exact one once its exact search
    /// gave them, the approximate one when it begins to search through the index, so that a failure while it searches
    /// there still took that path (VQ10). A failure before either records none: it did not get to search. `rows` tells
    /// the rows that pass when it searches among them by their rows ([`Members::Rows`]).
    pub(crate) fn finish(
        self,
        columns: &Columns,
        rows: Option<&dyn PassingRows>,
        control: &mut Control,
    ) -> Result<SortedRows<'t>> {
        let exact = match (self.exact, self.through) {
            (Some(exact), None) => exact,
            (None, None) => {
                unreachable!("the exact search is dropped only for a search through the index")
            }
            // The distinct keys decide (VQ6): at most the threshold, the exact search, which is kept while they are;
            // past it, the index.
            (exact, Some(through)) => {
                let (keys, past) = match through.passing {
                    Passing::Keys { keys, .. } => {
                        let keys = (*keys).finish_keys(&OWNED, control)?;
                        let past = past_threshold(keys.count(), through.threshold);
                        (Some(keys), past)
                    }
                    Passing::Rows { passed } => (None, past_threshold(passed, through.threshold)),
                };
                match exact {
                    Some(exact) if !past => {
                        drop(keys);
                        exact
                    }
                    exact => {
                        if let Some(exact) = exact {
                            exact.discard(control);
                        }
                        let recorded = control.nearest_paths.len();
                        (control.nearest_paths)
                            .push((Arc::clone(&self.path), NearestPath::Approximate));
                        let table = Rc::clone(&through.table);
                        let found = (table, &through.through, through.vector, through.k);
                        if let Some((rows, taken)) =
                            through_index(found, among(keys.as_ref(), rows), &self.path, control)?
                        {
                            control.nearest_paths[recorded].1 = taken;
                            return Ok(rows);
                        }
                        // The search used up the execution's memory: the exact search gives the rows.
                        control.nearest_paths[recorded].1 = NearestPath::Exact;
                        // The keys held in memory give it back to the exact search, which may need all of it (CS8).
                        let mut keys = keys;
                        if let Some(keys) = &mut keys {
                            keys.spill(control)?;
                        }
                        let again = (&through.table, &through.through, among(keys.as_ref(), rows));
                        let exact = through.fallback;
                        return fall_back(
                            exact,
                            again,
                            (columns, self.distance),
                            &self.path,
                            control,
                        );
                    }
                }
            }
        };
        let rows = exact.finish(columns, control)?;
        control.nearest_paths.push((self.path, NearestPath::Exact));
        Ok(rows)
    }
}

/// The rows a search through an index found, read by their primary keys as they are given; each is examined just before
/// it is read again, so a cursor that stops early is not charged for the rows it never read (VQ17). They are kept in the
/// execution's memory until they are dropped.
struct Found<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    rows: std::vec::IntoIter<Neighbour>,
    path: Arc<str>,
    _held: Held,
}

impl<'t> SortedSource<'t> for Found<'t> {
    fn next_row(&mut self, control: &mut Control) -> Option<Result<RawRow<'t>>> {
        let neighbour = self.rows.next()?;
        if let Err(error) = control.examine() {
            return Some(Err(error));
        }
        Some(match self.table.get(&neighbour.key) {
            Ok(Some(row)) => Ok(RawRow::Table(row)),
            // The search read the row in this snapshot, which the execution's transaction holds: one missing is damage.
            Ok(None) => Err(damaged(&self.path)),
            Err(error) => Err(error),
        })
    }
}

/// The search of `table` through the index `through` among the rows `among` that passed, of the `k` nearest to
/// `vector` (VI6): its failures, and those of the keys, are the execution's. Each row it reads by its primary key is
/// examined, each key it reads to know whether a candidate passes and each entry of a list is a unit of work, and each
/// row it gives is examined when the cursor reads it again ([`Found`]) (VQ17).
fn through_index<'t>(
    (table, through, vector, k): (
        Rc<dyn TableAccess<'t> + 't>,
        &ThroughIndex,
        Value<'static>,
        usize,
    ),
    among: Among<'_>,
    path: &Arc<str>,
    control: &mut Control,
) -> Result<Option<(SortedRows<'t>, NearestPath)>> {
    // VQ17: a `nearest` keeps its candidates in the execution's memory and, past the budget, spills them as `top_k`
    // does. The search through an index keeps its candidates, the postings it reads and the keys it checks in memory
    // while it searches, where nothing can spill. Past the budget, it gives back what it kept and finds nothing (none),
    // so that its caller falls back to the exact search, which spills ([`fall_back`]). Otherwise that memory is given
    // back when the search returns, and the at most `k` rows it found are kept in the budget until the cursor drops
    // them.
    let query = Nearest::new(vector, k);
    let mut search = control.held();
    let mut exhausted = false;
    let found = table.nearest_among(
        &through.index,
        &query,
        among,
        &mut step(control, (&mut search, &mut exhausted), path),
    );
    search.release_all(control, path);
    let found = match found {
        Err(_) if exhausted => return Ok(None),
        found => found?,
    };
    let mut held = control.held();
    let bytes = found.rows.capacity() * std::mem::size_of::<Neighbour>()
        + (found.rows.iter())
            .flat_map(|row| &row.key)
            .map(value_bytes)
            .sum::<usize>();
    match held.reserve(control, bytes as u64, path) {
        Err(error) if error.kind() == ErrorKind::LimitExceeded => {
            held.release_all(control, path);
            return Ok(None);
        }
        kept => kept?,
    }
    let taken = match found.exact {
        true => NearestPath::Exact,
        false => NearestPath::Approximate,
    };
    let rows = Found {
        table,
        rows: found.rows.into_iter(),
        path: Arc::clone(path),
        _held: held,
    };
    Ok(Some((Box::new(rows), taken)))
}

/// The rows a `nearest` finds with `exact`, its exact search, when its search through an index used up the execution's
/// memory (VQ17 of the vectors in queries PRD): the exact search keeps its candidates in the same memory and, past it,
/// spills them as `top_k` does, or fails with limit exceeded at the `nearest`'s `path` where it cannot spill (a
/// temporary store). An exact result is admissible wherever an approximate one is (VQ6), and the path recorded is the
/// exact one. The work and the rows examined of the search that failed stay counted: they were done.
///
/// The input already gave its rows, or the search stopped reading it, so the rows that pass are read again from
/// `table` as `among` tells them: those of the caller's keys by their keys, or every row of the table that the query's
/// whole filter tells, which are the rows its input gives (VQ7). Each row read is examined. `columns` reads them, as it
/// reads the rows the search through the index gives, and `distance` is the position of the distance among them.
fn fall_back<'t>(
    mut exact: Sorter<'t>,
    (table, through, among): (&Rc<dyn TableAccess<'t> + 't>, &ThroughIndex, Among<'_>),
    (columns, distance): (&Columns, usize),
    path: &Arc<str>,
    control: &mut Control,
) -> Result<SortedRows<'t>> {
    let mut push = |row: TableRow<'t>, control: &mut Control| {
        push_nearest(
            &mut exact,
            columns,
            &mut RawRow::Table(row),
            distance,
            None,
            control,
        )
    };
    match among {
        Among::Keys(keys) => keys.each(&mut |key| {
            // The keys are encoded as the table encodes them, which decode to the values of the same key.
            let mut rest = key;
            let values = (through.primary.iter())
                .map(|(_, _, column)| column.decode(&mut rest))
                .collect::<Option<Vec<_>>>()
                .filter(|_| rest.is_empty())
                .ok_or_else(|| damaged(path))?;
            control.examine()?;
            match table.get(&values)? {
                Some(row) => push(row, control),
                // A key of a row its input gave in this snapshot, which the execution's transaction holds.
                None => Err(damaged(path)),
            }
        })?,
        Among::Rows(passing) => {
            let every = Span::Bounds(Unbounded, Unbounded);
            let mut rows = table.range(&[], every, false)?;
            while let Some(row) = rows.next() {
                control.examine()?;
                let (row, meets) = passing.meets(row?);
                if meets {
                    push(row, control)?;
                }
            }
        }
    }
    exact.finish(columns, control)
}

/// The rows a search through an index searches among: the caller's `keys`, or the `rows` that pass its query's predicate.
fn among<'p>(keys: Option<&'p SortedKeys>, rows: Option<&'p dyn PassingRows>) -> Among<'p> {
    match (keys, rows) {
        (Some(keys), _) => Among::Keys(keys),
        (None, Some(rows)) => Among::Rows(rows),
        (None, None) => unreachable!("a search by rows is told its rows"),
    }
}

/// Damage found by a `nearest` at `path`: a row or a key of this snapshot that is not as the search read it.
fn damaged(path: &Arc<str>) -> Error {
    let damaged = Error::Damaged {
        folder: None,
        page: None,
    };
    QueryError::engine(damaged, Some(path.as_ref().into())).into()
}

/// What a sort stage or operator does with the rows that pass: sort them, or search the `nearest` among them.
#[allow(
    clippy::large_enum_variant,
    reason = "one for each sort stage or operator, which the cursor boxes"
)]
pub(crate) enum Sorting<'t> {
    Rows(Sorter<'t>),
    Nearest(NearestSearch<'t>),
}

impl<'t> Sorting<'t> {
    /// Begins, before the input gives a row: whether it needs the input's rows.
    pub(crate) fn begin(&mut self, control: &mut Control) -> Result<bool> {
        match self {
            Sorting::Rows(_) => Ok(true),
            Sorting::Nearest(search) => search.begin(control),
        }
    }

    /// Adds the row in `slot`, which passed, whose columns `columns` reads, taking it out of the slot only when it
    /// keeps it: whether it needs more rows.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        slot: &mut RawRow<'t>,
        control: &mut Control,
    ) -> Result<bool> {
        match self {
            Sorting::Rows(sorter) => sorter.push_from(columns, slot, control).map(|()| true),
            Sorting::Nearest(search) => search.push(columns, slot, control),
        }
    }

    /// The rows in order; `rows` tells a `nearest`'s search the rows that pass when it searches among them by their
    /// rows.
    pub(crate) fn finish(
        self,
        columns: &Columns,
        rows: Option<&dyn PassingRows>,
        control: &mut Control,
    ) -> Result<SortedRows<'t>> {
        match self {
            Sorting::Rows(sorter) => sorter.finish(columns, control),
            Sorting::Nearest(search) => search.finish(columns, rows, control),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::rc::Rc;
    use std::sync::Arc;

    use super::{Found, ThroughIndex, through_index};
    use crate::query::access::{Entries, Rows, TableAccess};
    use crate::query::cursor::SortedSource;
    use crate::query::exec::{Control, value_bytes};
    use crate::query::limits::{CancelToken, ExecutionBudgets};
    use crate::table::key::Span;
    use crate::table::nearest::{Among, PassingRows, Step};
    use crate::table::value::Value;
    use crate::table::{
        Condition, EntryCondition, Estimate, Look, Nearest, Neighbour, Neighbours, TableRow,
        TableSchema,
    };
    use crate::{ErrorKind, Result};

    /// A table that has lost every row: what a search through an index would read again if the store were damaged
    /// between the search and the read, which no store can do in one snapshot. Its search through an index holds
    /// `memory` bytes, then finds the rows of the keys 1 to 3 ([`found`]).
    struct Lost {
        memory: u64,
    }

    /// The rows the search of [`Lost`] finds.
    fn found() -> Vec<Neighbour> {
        (1..=3)
            .map(|id| Neighbour {
                key: vec![Value::I64(id)],
                distance: id as f64,
            })
            .collect()
    }

    impl<'t> TableAccess<'t> for Lost {
        fn schema(&self) -> Result<Cow<'_, TableSchema>> {
            unreachable!("only rows are read")
        }
        fn row_count(&self) -> Result<u64> {
            unreachable!("only rows are read")
        }
        fn get(&self, _: &[Value<'_>]) -> Result<Option<TableRow<'t>>> {
            Ok(None)
        }
        fn range(&self, _: &[Value<'_>], _: Span<'_, '_>, _: bool) -> Result<Rows<'t>> {
            unreachable!("only rows are read")
        }
        fn index_rows(
            &self,
            _: &str,
            _: &[Value<'_>],
            _: Span<'_, '_>,
            _: bool,
        ) -> Result<Rows<'t>> {
            unreachable!("only rows are read")
        }
        fn index_entries(
            &self,
            _: &str,
            _: &[Value<'_>],
            _: Span<'_, '_>,
            _: bool,
        ) -> Result<Entries<'t>> {
            unreachable!("only rows are read")
        }
        fn estimate(&self, _: &Condition<'_>) -> Result<Estimate> {
            unreachable!("only rows are read")
        }
        fn estimate_prefix(&self, _: &str, _: &Value<'_>) -> Result<Estimate> {
            unreachable!("only rows are read")
        }
        fn average_rows(&self, _: &str) -> Result<f64> {
            unreachable!("only rows are read")
        }
        fn estimate_entries(&self, _: &str, _: &EntryCondition<'_>) -> Result<Estimate> {
            unreachable!("only rows are read")
        }
        fn look_at_index(
            &self,
            _: &str,
            _: &[Value<'_>],
            _: Span<'_, '_>,
            _: bool,
            _: &mut Look,
        ) -> Result<()> {
            unreachable!("only rows are read")
        }
        fn vector_threshold(&self) -> u64 {
            unreachable!("only rows are read")
        }
        fn vector_generation(&self, _: &str) -> Result<bool> {
            unreachable!("only rows are read")
        }
        fn nearest_among(
            &self,
            _: &str,
            _: &Nearest<'_>,
            _: Among<'_>,
            on_step: &mut dyn FnMut(Step) -> Result<()>,
        ) -> Result<Neighbours> {
            on_step(Step::Memory(self.memory))?;
            Ok(Neighbours {
                exact: false,
                rows: found(),
            })
        }
        fn vector_rows(
            &self,
            _: &str,
            _: &mut dyn FnMut(Step) -> Result<()>,
        ) -> Result<Option<u64>> {
            unreachable!("only rows are read")
        }
    }

    /// R3-found-missing-row-damage-untested of the T3b review (RR12): a row the search through an index gave that is
    /// missing when it is read again by its key is damage at the `nearest`'s path, not a row left out.
    #[test]
    fn a_row_the_search_gave_that_is_missing_is_damage() {
        let neighbour = Neighbour {
            key: vec![Value::I64(7)],
            distance: 1.0,
        };
        let mut control = control(u64::MAX);
        let mut found = Found {
            table: Rc::new(Lost { memory: 0 }),
            rows: vec![neighbour].into_iter(),
            path: Arc::from("/root/input"),
            _held: control.held(),
        };
        let error = match found.next_row(&mut control) {
            Some(Err(error)) => error,
            Some(Ok(_)) => panic!("a row"),
            None => panic!("no row and no error"),
        };
        assert_eq!(error.kind(), ErrorKind::Damaged, "{error}");
        let query = error.query().expect("a query error");
        assert_eq!(query.path.as_deref(), Some("/root/input"));
        assert_eq!(control.examined, 1, "examined before it is read");
        assert!(found.next_row(&mut control).is_none());
        assert_eq!(control.examined, 1);
    }

    /// Every row passes.
    struct All;

    impl PassingRows for All {
        fn meets<'r>(&self, row: TableRow<'r>) -> (TableRow<'r>, bool) {
            (row, true)
        }
    }

    /// The control of an execution whose memory budget is `memory_bytes`.
    fn control(memory_bytes: u64) -> Control {
        cancellable(memory_bytes, None)
    }

    /// [`control`] with the cancellation `cancel`.
    fn cancellable(memory_bytes: u64, cancel: Option<CancelToken>) -> Control {
        let budgets = ExecutionBudgets {
            memory_bytes,
            spill_bytes: 0,
            rows_examined: None,
            deadline_ms: None,
            max_lookup_points: 10,
        };
        Control::new(None, budgets, cancel, Arc::from("/root/input/input"))
    }

    /// The search of [`Lost`] through an index for 3 rows, whose search holds `memory` bytes, with `control`: none when
    /// it used up the memory budget.
    fn search(memory: u64, control: &mut Control) -> Result<Option<super::SortedRows<'static>>> {
        let through = ThroughIndex {
            index: Arc::from("near"),
            column: 1,
            primary: Vec::new(),
            width: 2,
        };
        let table = Rc::new(Lost { memory });
        let path = Arc::from("/root/input");
        let found = (
            table as Rc<dyn TableAccess<'static>>,
            &through,
            Value::Null,
            3,
        );
        through_index(found, Among::Rows(&All), &path, control)
            .map(|found| found.map(|(rows, _)| rows))
    }

    /// R1 of the code review of 2026-12-11 (VQ17, RR10): the memory a search through an index holds is charged to the
    /// execution's budget while it searches and given back when it returns; the rows it found are charged until the
    /// cursor drops them. Past the budget, the search finds nothing, so that the `nearest` falls back to its exact search,
    /// and holds nothing after; other failures stay failures.
    #[test]
    fn a_search_through_an_index_holds_its_memory_in_the_budget() {
        let neighbours = found();
        let kept = (neighbours.capacity() * std::mem::size_of::<Neighbour>()
            + neighbours
                .iter()
                .flat_map(|n| &n.key)
                .map(value_bytes)
                .sum::<usize>()) as u64;
        let mut ample = control(u64::MAX);
        let rows = search(1 << 20, &mut ample).unwrap().expect("rows");
        assert_eq!(
            ample.memory(),
            kept,
            "only the rows found, once the search returned"
        );
        drop(rows);
        assert_eq!(ample.memory(), 0, "given back with the rows");
        let mut tight = control(1 << 10);
        assert!(
            search(1 << 20, &mut tight).unwrap().is_none(),
            "past the budget"
        );
        assert_eq!(tight.memory(), 0, "nothing held after it");
        // Room for the search, not for the rows it found.
        let mut rows_only = control(kept - 1);
        assert!(
            search(0, &mut rows_only).unwrap().is_none(),
            "past the budget"
        );
        assert_eq!(rows_only.memory(), 0, "nothing held after it");
        // A cancellation noticed as the memory passes the budget is a failure, not a fall back.
        let token = CancelToken::new();
        token.cancel();
        let mut cancelled = cancellable(1 << 10, Some(token));
        let error = search(1 << 20, &mut cancelled).err().expect("a failure");
        assert_eq!(error.kind(), ErrorKind::Cancelled, "{error}");
        assert_eq!(cancelled.memory(), 0, "nothing held after it");
    }
}
