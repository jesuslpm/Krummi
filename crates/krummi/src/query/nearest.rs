//! The search of a query's or a plan's `nearest` (VQ5 to VQ7, VQ17 of the vectors in queries PRD): the rows of its input
//! with a distance, the `k` nearest by their exact distances, ties broken by the primary key. Without a vector index it
//! keeps them in a sort, a `top_k` by the distance's key and the primary key. With one (`index`), it also keeps the
//! encoded primary keys of the rows that pass, as the table encodes them, in a distinct sort charged to the execution's
//! memory budget that spills past it. The distinct keys decide, once (VQ6): at most the threshold of VI6, the sort alone
//! gives the result, exact; past it, the search through the index among those keys, approximate. It does so only when
//! the index has a generation ready in the execution's snapshot, and never with `k` 0 or a null query vector; otherwise
//! the sort gives the result. Each execution records the path it took in its [`Control`].

use std::rc::Rc;
use std::sync::Arc;

use crate::table::key::KeyColumn;
use crate::table::nearest::Step;
use crate::table::value::Value;
use crate::table::{Nearest, Neighbour};
use crate::{Error, QueryError, Result};

use super::access::TableAccess;
use super::cursor::SortedRows;
use super::exec::{Arg, Columns, Control, OWNED, RawRow};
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

/// What starting the search through an index needs, at the first row that passes.
pub(crate) struct Start<'t> {
    pub table: Rc<dyn TableAccess<'t> + 't>,
    pub through: ThroughIndex,
    pub vector: Value<'static>,
    pub k: u64,
    pub budgets: ExecutionBudgets,
    pub spill: Option<SpillPlace>,
}

impl<'t> Start<'t> {
    /// The search through the index for the `k` nearest to the query vector among the rows that pass, whose primary
    /// keys it keeps with its failures at `path`; none when it would find nothing (`k` 0, a null query vector) or the
    /// index has no generation ready in the execution's snapshot, when the search is exact whatever passes (VI5).
    fn begin(self, path: &str) -> Result<Option<Through<'t>>> {
        let k = usize::try_from(self.k).unwrap_or(usize::MAX);
        if k == 0
            || self.vector == Value::Null
            || !self.table.vector_generation(&self.through.index)?
        {
            return Ok(None);
        }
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
        let threshold = self.table.vector_threshold();
        Ok(Some(Through {
            threshold,
            table: self.table,
            through: self.through,
            vector: self.vector,
            k,
            keys: keys.distinct(),
            pushed: 0,
            count_at: threshold.saturating_add(1),
        }))
    }
}

/// The search through a vector index of an execution, with the primary keys of the rows that passed.
struct Through<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    through: ThroughIndex,
    vector: Value<'static>,
    k: usize,
    keys: Sorter<'t>,
    /// The rows with a vector its input gave, each time it gave them: as many as the distinct keys, or more when the
    /// input repeats a key (VQ8).
    pushed: u64,
    /// The rows pushed at which the distinct keys are counted next, while the exact search is kept.
    count_at: u64,
    threshold: u64,
}

/// Whether `distinct` primary keys of rows that pass are past `threshold`, that of VI6, when the search goes through the
/// index: the one decision of the threshold of a `nearest` (VQ6); at most so many, the exact search decides.
fn past_threshold(distinct: u64, threshold: u64) -> bool {
    distinct > threshold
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
    /// index, which begins at the first row.
    pub(crate) fn new(
        exact: Sorter<'t>,
        distance: usize,
        path: Arc<str>,
        start: Option<Start<'t>>,
    ) -> NearestSearch<'t> {
        NearestSearch {
            exact: Some(exact),
            distance,
            path,
            start: start.map(Box::new),
            through: None,
        }
    }

    /// Adds `row`, which passed, whose columns `columns` reads.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        row: RawRow<'t>,
        control: &mut Control,
    ) -> Result<()> {
        if let Some(start) = self.start.take() {
            self.through = start.begin(&self.path)?;
        }
        if let Some(through) = &mut self.through {
            let index = &through.through;
            // A row without a vector is never a neighbour.
            if columns.value(&row, index.column) == Value::Null {
                return Ok(());
            }
            let mut key = Vec::new();
            krummi_tx::try_reserve(&mut key, index.width)?;
            key.resize(index.width, Value::Null);
            for &(at, place, _) in &index.primary {
                key[place] = columns.value(&row, at).into_owned();
            }
            through.keys.push(&OWNED, RawRow::Owned(key), control)?;
            through.pushed += 1;
            // Past the threshold of pushes, the distinct keys are counted, at least: a repeated key counts once. While
            // they are not past it, the next count waits until the pushes double, so the counts take time in
            // proportion to the pushes (RR14).
            if self.exact.is_some() && through.pushed >= through.count_at {
                let distinct = through.keys.distinct_at_least(control)?;
                if past_threshold(distinct, through.threshold)
                    && let Some(exact) = self.exact.take()
                {
                    exact.discard(control);
                }
                through.count_at = through.pushed.saturating_mul(2);
            }
        }
        match &mut self.exact {
            Some(exact) => push_nearest(exact, columns, row, self.distance, control),
            None => Ok(()),
        }
    }

    /// The rows it found, the nearest first, recording its path in `control`: the exact one once its exact search
    /// gave them, the approximate one when it begins to search through the index, so that a failure while it searches
    /// there still took that path (VQ10). A failure before either records none: it did not get to search.
    pub(crate) fn finish(self, columns: &Columns, control: &mut Control) -> Result<SortedRows<'t>> {
        let exact = match (self.exact, self.through) {
            (Some(exact), None) => exact,
            (None, None) => {
                unreachable!("the exact search is dropped only for a search through the index")
            }
            // The distinct keys decide (VQ6): at most the threshold, the exact search, which is kept while they are;
            // past it, the index.
            (exact, Some(through)) => {
                let keys = through.keys.finish_keys(&OWNED, control)?;
                match exact {
                    Some(exact) if !past_threshold(keys.count(), through.threshold) => {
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
                        let found = (through.table, &through.through, through.vector, through.k);
                        let (rows, taken) = through_index(found, &keys, &self.path, control)?;
                        control.nearest_paths[recorded].1 = taken;
                        return Ok(rows);
                    }
                }
            }
        };
        let rows = exact.finish(columns, control)?;
        control.nearest_paths.push((self.path, NearestPath::Exact));
        Ok(rows)
    }
}

/// The rows a search through an index found, read by their primary keys as they are given; each was counted as
/// examined when the search gave it (VQ17).
struct Found<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    rows: std::vec::IntoIter<Neighbour>,
    path: Arc<str>,
}

impl<'t> Iterator for Found<'t> {
    type Item = Result<RawRow<'t>>;

    fn next(&mut self) -> Option<Self::Item> {
        let neighbour = self.rows.next()?;
        Some(match self.table.get(&neighbour.key) {
            Ok(Some(row)) => Ok(RawRow::Table(row)),
            // The search read the row in this snapshot, which the execution's transaction holds: one missing is damage.
            Ok(None) => {
                let damaged = Error::Damaged {
                    folder: None,
                    page: None,
                };
                Err(QueryError::engine(damaged, Some(self.path.as_ref().into())).into())
            }
            Err(error) => Err(error),
        })
    }
}

/// The search of `table` through the index `through` among the keys `keys` of the rows that passed, of the `k` nearest
/// to `vector` (VI6): its failures, and those of the keys, are the execution's. Each row it reads by its primary key is examined,
/// each key it reads to know whether a candidate passes is a unit of work, and each row it gives, which is read again,
/// is examined when it is given (VQ17).
fn through_index<'t>(
    (table, through, vector, k): (
        Rc<dyn TableAccess<'t> + 't>,
        &ThroughIndex,
        Value<'static>,
        usize,
    ),
    keys: &SortedKeys,
    path: &Arc<str>,
    control: &mut Control,
) -> Result<(SortedRows<'t>, NearestPath)> {
    let query = Nearest::new(vector, k);
    let found = table.nearest_among(&through.index, &query, keys, &mut |step| match step {
        Step::Row => control.examine(),
        Step::Key | Step::Entry => control.tick(),
    })?;
    for _ in &found.rows {
        control.examine()?;
    }
    let taken = match found.exact {
        true => NearestPath::Exact,
        false => NearestPath::Approximate,
    };
    let rows = Found {
        table,
        rows: found.rows.into_iter(),
        path: Arc::clone(path),
    };
    Ok((Box::new(rows), taken))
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
    /// Adds `row`, which passed, whose columns `columns` reads.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        row: RawRow<'t>,
        control: &mut Control,
    ) -> Result<()> {
        match self {
            Sorting::Rows(sorter) => sorter.push(columns, row, control),
            Sorting::Nearest(search) => search.push(columns, row, control),
        }
    }

    /// The rows in order.
    pub(crate) fn finish(self, columns: &Columns, control: &mut Control) -> Result<SortedRows<'t>> {
        match self {
            Sorting::Rows(sorter) => sorter.finish(columns, control),
            Sorting::Nearest(search) => search.finish(columns, control),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::rc::Rc;
    use std::sync::Arc;

    use super::Found;
    use crate::query::access::{Entries, Rows, TableAccess};
    use crate::table::key::Span;
    use crate::table::nearest::{PassingKeys, Step};
    use crate::table::value::Value;
    use crate::table::{
        Condition, EntryCondition, Estimate, Look, Nearest, Neighbour, Neighbours, TableRow,
        TableSchema,
    };
    use crate::{ErrorKind, Result};

    /// A table that has lost every row: what a search through an index would read again if the store were damaged
    /// between the search and the read, which no store can do in one snapshot.
    struct Lost;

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
            _: &dyn PassingKeys,
            _: &mut dyn FnMut(Step) -> Result<()>,
        ) -> Result<Neighbours> {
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
        let mut found = Found {
            table: Rc::new(Lost),
            rows: vec![neighbour].into_iter(),
            path: Arc::from("/root/input"),
        };
        let error = match found.next() {
            Some(Err(error)) => error,
            Some(Ok(_)) => panic!("a row"),
            None => panic!("no row and no error"),
        };
        assert_eq!(error.kind(), ErrorKind::Damaged, "{error}");
        let query = error.query().expect("a query error");
        assert_eq!(query.path.as_deref(), Some("/root/input"));
        assert!(found.next().is_none());
    }
}
