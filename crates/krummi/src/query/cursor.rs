//! The cursor of an execution (CU15 of the single-table queries PRD): the stages that a read advances, and the
//! batches and rows it hands out.

use std::rc::Rc;
use std::sync::Arc;

use super::statement::PreparedColumn;
use crate::table::Direction;
use crate::table::key::KeyColumn;
use crate::table::projection::{
    ByColumn, ColumnIndex, Positional, ReadAs, Typed, null, other_type, out_of_range, sealed,
};
use crate::table::value::Value;
use crate::{Error, Result};

use super::access::TableAccess;
use super::bind::{Bound, BoundKey, BoundOutput, ResultColumn};
use super::compare::ColumnKind;
use super::exec::{Accumulator, Arg, Columns, Control, Predicate, RawRow};
use super::plan::{ExecSource, Source};
use super::sort::{Sorter, SpillPlace};

/// Rows out of a sort, in its order: the source's rows, or the projected values of rows read back from its spill.
pub(crate) type SortedRows<'t> = Box<dyn Iterator<Item = Result<RawRow<'t>>> + 't>;

/// The most rows a cursor makes room for at once after the first row of its first batch, beyond that row.
const FIRST_BATCH_RESERVE: u64 = 255;

/// What a cursor does at its next read.
enum Stage<'t> {
    /// Rows from the source, filtered, skipped and counted as they come, in the source's order.
    Stream {
        source: ExecSource<'t>,
        skip: u64,
        remaining: u64,
    },
    /// The source, to be sorted at the first read.
    ToSort {
        source: Box<dyn Source<'t> + 't>,
        sorter: Box<Sorter<'t>>,
        skip: u64,
        remaining: u64,
    },
    /// Rows out of the sort.
    Sorted {
        rows: SortedRows<'t>,
        skip: u64,
        remaining: u64,
    },
    /// The source, to be aggregated at the first read; or the table's row count for `count(*)` alone.
    ToAggregate {
        source: Box<dyn Source<'t> + 't>,
        row_count: Option<u64>,
    },
    /// The one row of the aggregates, until it is read.
    Aggregated(Option<Vec<Value<'static>>>),
    Done,
    Failed,
}

/// A cursor over the rows of an execution (CU15): it borrows its transaction and returns its rows in batches of up to
/// the size the execution asked for. A batch may have fewer rows without being the last; an empty batch is the end,
/// and every read after the end is empty again. A failed read returns no row of its batch, and every read after a
/// failure or a cancellation fails with misuse. Dropping the cursor ends the execution and removes what it spilled.
pub struct Cursor<'t> {
    result: Arc<[ResultColumn]>,
    batch_rows: usize,
    control: Control,
    stage: Stage<'t>,
    bound: Arc<Bound>,
    args: Vec<Arg>,
    lists: Vec<Option<Vec<Value<'static>>>>,
    kinds: Arc<[ColumnKind]>,
    /// How the source's rows hold the table's columns.
    columns: Columns,
    /// Whether the source's rows are filtered with the predicate.
    filter: bool,
    rows: Vec<RawRow<'t>>,
    /// The position of each result column in the rows of the current stage.
    map: Arc<[usize]>,
    /// The table, which the source's lookups use; dropped after the stages, which borrow it.
    _table: Rc<dyn TableAccess<'t> + 't>,
}

/// The execution of a bound query: what the statement gives the cursor.
pub(crate) struct Execution<'t> {
    pub bound: Arc<Bound>,
    pub args: Vec<Arg>,
    /// The list of each `in` of the predicate, normalized for its column (CU7); `None` for a null list.
    pub lists: Vec<Option<Vec<Value<'static>>>>,
    pub source: ExecSource<'t>,
    /// How the source's rows hold their columns.
    pub columns: Columns,
    /// Whether the source gives the rows in the order of the sort keys, so that no sort is needed.
    pub ordered: bool,
    /// Whether the rows are filtered with the predicate: not when the source's ranges hold exactly its rows.
    pub filter: bool,
    /// For aggregates that are all `count(*)` without a filter: the table's row count, examining no rows.
    pub row_count: Option<u64>,
    pub control: Control,
    pub batch_rows: usize,
    pub spill: Option<SpillPlace>,
}

/// The sort keys as key columns, with the positions of their columns.
fn sort_keys(keys: &[BoundKey], bound: &Bound) -> Vec<(usize, KeyColumn)> {
    keys.iter()
        .map(|key| {
            let column = &bound.columns[key.col];
            (
                key.col,
                KeyColumn {
                    ty: column.kind.ty,
                    direction: if key.desc {
                        Direction::Descending
                    } else {
                        Direction::Ascending
                    },
                    nulls: key.nulls,
                    nullable: true,
                    collation: column.kind.collation,
                },
            )
        })
        .collect()
}

impl<'t> Cursor<'t> {
    pub(crate) fn new(exec: Execution<'t>, table: Rc<dyn TableAccess<'t> + 't>) -> Cursor<'t> {
        let bound = exec.bound;
        let kinds = Arc::clone(&bound.kinds);
        let (stage, map) = match &bound.output {
            BoundOutput::Aggregate(aggregates) => (
                Stage::ToAggregate {
                    source: exec.source.into_dyn(),
                    row_count: exec.row_count,
                },
                (0..aggregates.len()).collect(),
            ),
            BoundOutput::Rows {
                sort,
                count,
                offset,
                project,
            } => {
                let value = |param: &Option<usize>| match param.map(|p| &exec.args[p]) {
                    Some(Arg::Scalar(Value::U64(v))) => Some(*v),
                    _ => None,
                };
                let skip = value(offset).unwrap_or(0);
                let remaining = value(count).unwrap_or(u64::MAX);
                // The projection maps the rows of both stages: a sort's rows are the source's, or rows read back from
                // its spill, which hold their values at the same positions.
                if sort.is_empty() || exec.ordered {
                    (
                        Stage::Stream {
                            source: exec.source,
                            skip,
                            remaining,
                        },
                        Arc::clone(project),
                    )
                } else {
                    let sorter = Sorter::new(
                        sort_keys(sort, &bound),
                        Arc::clone(project),
                        skip.saturating_add(remaining),
                        exec.control.budgets,
                        exec.spill,
                        bound.paths.sort.clone().unwrap_or_default().into(),
                    );
                    (
                        Stage::ToSort {
                            source: exec.source.into_dyn(),
                            sorter: Box::new(sorter),
                            skip,
                            remaining,
                        },
                        Arc::clone(project),
                    )
                }
            }
        };
        Cursor {
            result: Arc::clone(&bound.result),
            batch_rows: exec.batch_rows,
            control: exec.control,
            stage,
            bound,
            args: exec.args,
            lists: exec.lists,
            kinds,
            columns: exec.columns,
            filter: exec.filter,
            rows: Vec::new(),
            map,
            _table: table,
        }
    }

    /// The columns of the result (CU9): their names, types and whether they may be null.
    pub fn columns(&self) -> &[ResultColumn] {
        &self.result
    }

    /// The rows examined so far (CU16): the rows and index entries the execution decoded from the store.
    pub fn rows_examined(&self) -> u64 {
        self.control.examined
    }

    /// The next batch of rows; an empty one at the end.
    pub fn next_batch(&mut self) -> Result<Batch<'_, 't>> {
        // A stream reads its batch into the rows of the previous one (`fill`).
        if !matches!(self.stage, Stage::Stream { .. }) {
            self.rows.clear();
        }
        match self.stage {
            Stage::Failed => {
                return Err(Error::Misuse {
                    folder: None,
                    reason: "the cursor failed or was cancelled",
                });
            }
            Stage::Done => return Ok(self.batch()),
            _ => {}
        }
        if let Err(error) = self.fill() {
            self.rows.clear();
            self.stage = Stage::Failed;
            return Err(error);
        }
        Ok(self.batch())
    }

    fn batch(&self) -> Batch<'_, 't> {
        Batch {
            result: &self.result,
            rows: &self.rows,
            map: &self.map,
            columns: &self.columns,
        }
    }

    /// Fills `rows` with the next batch.
    fn fill(&mut self) -> Result<()> {
        self.control.check()?;
        let predicate = (self.bound.predicate.as_ref())
            .filter(|_| self.filter)
            .map(|pred| Predicate {
                pred,
                kinds: &self.kinds,
                args: &self.args,
                lists: &self.lists,
            });
        let passes = |columns: &Columns, row: &RawRow<'_>| {
            predicate.as_ref().is_none_or(|p| p.passes(columns, row))
        };
        loop {
            match &mut self.stage {
                Stage::Stream {
                    source,
                    skip,
                    remaining,
                } => {
                    // The source's type is matched once per batch, so that a keyed scan's batch reads it without a
                    // virtual call per row.
                    let columns = &self.columns;
                    let keep = |row: &RawRow<'t>| passes(columns, row);
                    let (control, rows, batch_rows) =
                        (&mut self.control, &mut self.rows, self.batch_rows);
                    let more = match source {
                        ExecSource::Keyed(source) => fill_stream(
                            &mut **source,
                            control,
                            rows,
                            batch_rows,
                            skip,
                            remaining,
                            keep,
                        )?,
                        ExecSource::Other(source) => fill_stream(
                            &mut **source,
                            control,
                            rows,
                            batch_rows,
                            skip,
                            remaining,
                            keep,
                        )?,
                    };
                    if !more {
                        self.stage = Stage::Done;
                    }
                    return Ok(());
                }
                Stage::ToSort { .. } => {
                    let Stage::ToSort {
                        mut source,
                        mut sorter,
                        skip,
                        remaining,
                    } = std::mem::replace(&mut self.stage, Stage::Failed)
                    else {
                        unreachable!("the stage just matched")
                    };
                    while let Some(row) = source.next(&mut self.control)? {
                        if passes(&self.columns, &row) {
                            sorter.push(&self.columns, row, &mut self.control)?;
                        }
                    }
                    drop(source);
                    let rows = sorter.finish(&self.columns, &mut self.control)?;
                    self.stage = Stage::Sorted {
                        rows,
                        skip,
                        remaining,
                    };
                }
                Stage::Sorted {
                    rows,
                    skip,
                    remaining,
                } => {
                    while self.rows.len() < self.batch_rows {
                        if *remaining == 0 {
                            self.stage = Stage::Done;
                            return Ok(());
                        }
                        let Some(row) = rows.next().transpose()? else {
                            self.stage = Stage::Done;
                            return Ok(());
                        };
                        self.control.tick()?;
                        if *skip > 0 {
                            *skip -= 1;
                            continue;
                        }
                        *remaining -= 1;
                        self.rows.push(row);
                    }
                    return Ok(());
                }
                Stage::ToAggregate { .. } => {
                    let Stage::ToAggregate {
                        mut source,
                        row_count,
                    } = std::mem::replace(&mut self.stage, Stage::Failed)
                    else {
                        unreachable!("the stage just matched")
                    };
                    let BoundOutput::Aggregate(aggregates) = &self.bound.output else {
                        unreachable!("an aggregate stage has aggregates")
                    };
                    let row = match row_count {
                        Some(rows) => aggregates.iter().map(|_| Value::U64(rows)).collect(),
                        None => {
                            let mut accumulators: Vec<Accumulator> = aggregates
                                .iter()
                                .map(|a| Accumulator::new(a, &self.kinds))
                                .collect();
                            while let Some(row) = source.next(&mut self.control)? {
                                if !passes(&self.columns, &row) {
                                    continue;
                                }
                                for (acc, a) in accumulators.iter_mut().zip(aggregates) {
                                    let value = a.col.map(|at| self.columns.value(&row, at));
                                    acc.add(a, a.col.map(|at| &self.kinds[at]), value);
                                }
                            }
                            accumulators
                                .into_iter()
                                .zip(aggregates)
                                .zip(self.result.iter())
                                .map(|((acc, a), result)| acc.finish(a, result))
                                .collect::<Result<Vec<_>>>()?
                        }
                    };
                    self.stage = Stage::Aggregated(Some(row));
                }
                Stage::Aggregated(row) => {
                    match row.take() {
                        Some(row) => self.rows.push(RawRow::Aggregate(row)),
                        None => self.stage = Stage::Done,
                    }
                    return Ok(());
                }
                Stage::Done | Stage::Failed => return Ok(()),
            }
        }
    }
}

/// A batch of rows of a cursor: up to the batch size the execution asked for; empty at the end.
pub struct Batch<'c, 't> {
    result: &'c [ResultColumn],
    rows: &'c [RawRow<'t>],
    map: &'c [usize],
    columns: &'c Columns,
}

impl<'c, 't> Batch<'c, 't> {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row at `at`.
    pub fn row(&self, at: usize) -> Option<Row<'c, 't>> {
        self.rows.get(at).map(|raw| Row {
            result: self.result,
            raw,
            map: self.map,
            columns: self.columns,
        })
    }

    /// Its rows, in order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Row<'c, 't>> + '_ {
        (0..self.rows.len()).map(|at| self.row(at).expect("in the batch"))
    }
}

/// A row of a batch: its values in the order of the result's columns.
pub struct Row<'c, 't> {
    result: &'c [ResultColumn],
    raw: &'c RawRow<'t>,
    map: &'c [usize],
    columns: &'c Columns,
}

impl<'c> Row<'c, '_> {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The value of the result column at `at`. A text, bytes, vector or JSON value read from a table row borrows the
    /// transaction's page, also after a sort that kept its rows in memory; one from an index entry's key, an aggregate
    /// or a sort that spilled to disk is a copy that the cursor owns.
    pub fn value(&self, at: usize) -> Option<Value<'c>> {
        let at = *self.map.get(at)?;
        Some(self.columns.value(self.raw, at))
    }

    /// The column of the row at the position `at` of the result's columns, read as a type (LT1 of the typed reads
    /// PRD): `get::<T>(at)` gives its value and fails with a null; `get::<Option<T>>(at)` also gives `None` for a null
    /// (LT3). A position past the columns, a type other than the column's ([`ResultColumn::ty`]; a `string` is also
    /// read as [`TextBytes`](crate::table::projection::TextBytes)) and a null read as `T` fail, in that order, with
    /// [`Error::ColumnRead`], of the class misuse, without effect on the row, the cursor or the transaction (LT4). The
    /// value is the one [`value`](Self::value) gives, borrowed or copied as it is (LT6).
    #[inline]
    pub fn get<W: Typed>(&self, index: impl ColumnIndex<'c, Self, W>) -> W::Output<'c> {
        index.read(self)
    }

    /// The column at the position `at` of the result's columns as `W`, by position (LT3, LT4).
    #[inline]
    fn by_position<W: Positional>(&self, at: usize) -> W::Output<'c> {
        let Some(&position) = self.map.get(at) else {
            return W::fail(out_of_range(at, self.map.len()));
        };
        let column = &self.result[at];
        let name = <W::Read as ReadAs>::NAME;
        if !<W::Read as ReadAs>::accepts(&column.ty) {
            return W::fail(other_type(&column.name, name, &column.ty));
        }
        let raw: &'c RawRow<'c> = self.raw;
        W::finish(self.columns.read::<W::Read>(raw, position), || {
            null(&column.name, name)
        })
    }

    /// Every value, in the order of the result's columns.
    pub fn values(&self) -> Vec<Value<'c>> {
        (0..self.len())
            .map(|at| self.value(at).expect("a column"))
            .collect()
    }
}

impl<T: ReadAs> sealed::Index for &PreparedColumn<T> {}

impl<'c, 't, T: ReadAs> ColumnIndex<'c, Row<'c, 't>, ByColumn<T>> for &PreparedColumn<T> {
    /// The column's value, or `None` for a null (LT5); a row of a statement with another result panics.
    #[inline]
    fn read(self, row: &Row<'c, 't>) -> Option<T::Output<'c>> {
        if !self.serves(row.result) {
            panic!("the prepared column is of a statement with another result");
        }
        let raw: &'c RawRow<'c> = row.raw;
        row.columns.read::<T>(raw, row.map[self.at()])
    }
}

impl<'c, 't, W: Positional> ColumnIndex<'c, Row<'c, 't>, W> for usize {
    #[inline]
    fn read(self, row: &Row<'c, 't>) -> W::Output<'c> {
        row.by_position::<W>(self)
    }
}

impl std::fmt::Debug for Batch<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl std::fmt::Debug for Row<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.values()).finish()
    }
}

/// Reads the next batch of a stream from `source` into `rows`: its rows that `keep` accepts, skipped and counted with
/// `skip` and `remaining`. Generic over the source, so that a keyed scan is read without a virtual call per row.
/// `false` when the stream ended.
#[inline]
fn fill_stream<'t, S: Source<'t> + ?Sized>(
    source: &mut S,
    control: &mut Control,
    rows: &mut Vec<RawRow<'t>>,
    batch_rows: usize,
    skip: &mut u64,
    remaining: &mut u64,
    keep: impl Fn(&RawRow<'t>) -> bool,
) -> Result<bool> {
    // Each row is read in its place in the batch (`Source::next_into`): into the row of the previous
    // batch there, whose place a table row takes without building another, or into a vacant place,
    // so that no row moves. A vacant place never stays in the batch: the batch ends at the last row
    // filled.
    let mut filled = 0;
    let mut more = true;
    while filled < batch_rows {
        if *remaining == 0 {
            more = false;
            break;
        }
        if filled == rows.len() {
            rows.push(RawRow::Vacant);
        }
        if !source.next_into(control, &mut rows[filled])? {
            more = false;
            break;
        }
        if !keep(&rows[filled]) {
            continue;
        }
        if *skip > 0 {
            *skip -= 1;
            continue;
        }
        *remaining -= 1;
        filled += 1;
        if filled == 1 && rows.len() == 1 {
            // The first row of the cursor: room for the rest of its first batch at once, so that the
            // batch does not grow by steps; bounded, so that a large limit or a sparse result does
            // not allocate in proportion.
            let rest = (*remaining).min((batch_rows - 1) as u64);
            rows.reserve(rest.min(FIRST_BATCH_RESERVE) as usize);
        }
    }
    rows.truncate(filled);
    Ok(more)
}
