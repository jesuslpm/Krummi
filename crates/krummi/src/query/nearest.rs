//! The search of a query's or a plan's `nearest` (VQ5 to VQ7, VQ17 of the vectors in queries PRD): the rows of its input
//! with a distance, the `k` nearest by their exact distances, ties broken by the primary key. Without a vector index it
//! keeps them in a sort, a `top_k` by the distance's key and the primary key. With one (`index`), it also keeps the
//! encoded primary keys of the rows that pass, in a distinct sort charged to the execution's memory budget that spills
//! past it; while at most the threshold of VI6 pass, the sort alone gives the result, exact, and past it the search
//! through the index among those keys gives it (VI6): approximate once the index has a generation ready in the
//! execution's snapshot, exact while it has none. With `k` 0 or a null query vector, it never searches through the
//! index. Each execution records the path it took in its [`Control`].

use std::rc::Rc;
use std::sync::Arc;

use crate::Result;
use crate::table::key::KeyColumn;
use crate::table::value::Value;
use crate::table::{Nearest, Neighbour};

use super::access::TableAccess;
use super::cursor::SortedRows;
use super::exec::{Arg, Columns, Control, OWNED, RawRow};
use super::extract::Extraction;
use super::limits::ExecutionBudgets;
use super::sort::{Sorter, SpillPlace, push_nearest};

/// The path an execution of a `nearest` took (VQ6): the exact distance of every row that passed, or the search through
/// its vector index. Not part of the interface: the explain reads it.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearestPath {
    Exact,
    Approximate,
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
        Ok(Some(Through {
            threshold: self.table.vector_threshold(),
            table: self.table,
            through: self.through,
            vector: self.vector,
            k,
            keys: keys.distinct(),
            passed: 0,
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
    /// The rows that passed with a vector, each time its input gave them.
    passed: u64,
    threshold: u64,
}

/// The search of a `nearest`, fed the rows that pass one at a time.
pub(crate) struct NearestSearch<'t> {
    /// The exact search: dropped once more rows passed than the threshold, when the search through the index decides.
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
            through.passed += 1;
            if through.passed > through.threshold
                && let Some(exact) = self.exact.take()
            {
                exact.discard(control);
            }
        }
        match &mut self.exact {
            Some(exact) => push_nearest(exact, columns, row, self.distance, control),
            None => Ok(()),
        }
    }

    /// The rows it found, the nearest first, after recording its path in `control`.
    pub(crate) fn finish(self, columns: &Columns, control: &mut Control) -> Result<SortedRows<'t>> {
        let (rows, taken) = match (self.exact, self.through) {
            // At most the threshold passed, or there is no search through the index: the exact distances decide.
            (Some(exact), through) => {
                if let Some(through) = through {
                    through.keys.discard(control);
                }
                (exact.finish(columns, control)?, NearestPath::Exact)
            }
            (None, Some(through)) => through_index(through, control)?,
            (None, None) => {
                unreachable!("the exact search is dropped only for a search through the index")
            }
        };
        control.nearest_paths.push((self.path, taken));
        Ok(rows)
    }
}

/// The rows a search through an index found, read by their primary keys as they are given.
struct Found<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    rows: std::vec::IntoIter<Neighbour>,
}

impl<'t> Iterator for Found<'t> {
    type Item = Result<RawRow<'t>>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let neighbour = self.rows.next()?;
            // A row of the snapshot that the search found, which is never missing.
            match self.table.get(&neighbour.key) {
                Ok(Some(row)) => return Some(Ok(RawRow::Table(row))),
                Ok(None) => continue,
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

/// The search through the index among the keys of the rows that passed (VI6): its failures, and those of the keys, are
/// the execution's.
fn through_index<'t>(
    through: Through<'t>,
    control: &mut Control,
) -> Result<(SortedRows<'t>, NearestPath)> {
    let keys = through.keys.finish_keys(&OWNED, control)?;
    let query = Nearest::new(through.vector, through.k);
    let found =
        (through.table).nearest_among(&through.through.index, &query, &keys, &mut || {
            control.examine()
        })?;
    drop(keys);
    let path = match found.exact {
        true => NearestPath::Exact,
        false => NearestPath::Approximate,
    };
    let rows = Found {
        table: through.table,
        rows: found.rows.into_iter(),
    };
    Ok((Box::new(rows), path))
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
