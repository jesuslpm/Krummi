//! The cursor of an execution (CU15 of the single-table queries PRD; the one-row cursor PRD): the stages that a read
//! advances, and the row it lends.

use std::rc::Rc;
use std::sync::Arc;

use super::statement::PreparedColumn;
use crate::table::key::KeyColumn;
use crate::table::projection::{
    ByColumn, ColumnIndex, Positional, ReadAs, Typed, null, other_type, out_of_range, sealed,
};
use crate::table::value::Value;
use crate::table::{Direction, TableRow};
use crate::{Error, Result};

use super::access::TableAccess;
use super::bind::{Bound, BoundKey, BoundOutput, ResultColumn};
use super::compare::ColumnKind;
use super::exec::{Accumulator, Arg, Columns, Control, Patterns, Predicate, RawRow};
use super::extract::Queries;
use super::nearest::{Members, NearestSearch, QueryRows, Sorting, Start, query_vector};
use super::plan::{LookupKeys, Source};
use super::record::{Ended, Outcome, Recorder};
use super::sort::{Sorter, SpillPlace};

/// Rows out of a sort, in its order: the source's rows, the projected values of rows read back from its spill, or the
/// rows a `nearest`'s search through an index found, each read again by its key as it is given.
pub(crate) type SortedRows<'t> = Box<dyn SortedSource<'t> + 't>;

/// What gives the rows out of a sort, one at a time, each read with the execution's `control`: a `nearest`'s search
/// through an index examines each row it gives just before it reads it again (VQ17 of the vectors in queries PRD). The
/// rows a sort already holds are an iterator, which needs no control.
pub(crate) trait SortedSource<'t> {
    /// The next row, or none at the end.
    fn next_row(&mut self, control: &mut Control) -> Option<Result<RawRow<'t>>>;
}

impl<'t, I: Iterator<Item = Result<RawRow<'t>>>> SortedSource<'t> for I {
    #[inline]
    fn next_row(&mut self, _: &mut Control) -> Option<Result<RawRow<'t>>> {
        self.next()
    }
}

/// What a cursor does at its next read.
enum Stage<'t> {
    /// Rows from the source, filtered, skipped and counted as they come, in the source's order.
    Stream {
        source: Box<dyn Source<'t> + 't>,
        skip: u64,
        remaining: u64,
    },
    /// The rows of some primary keys, each looked up when it is read, from the key at `next` on (see
    /// [`KeyLookup`](super::plan::KeyLookup)).
    Keys {
        keys: LookupKeys,
        next: usize,
        skip: u64,
        remaining: u64,
    },
    /// The source, to be sorted at the first read.
    ToSort {
        source: Box<dyn Source<'t> + 't>,
        /// The sort, or a `nearest`'s search, which computes its distance once for each row (VQ5).
        sorter: Box<Sorting<'t>>,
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

/// What the stages of a cursor did, for an explained execution (PE11, PE13 of the plans and explain PRD): counted where
/// its stages change, never for each row of a stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Tally {
    /// Whether the cursor was asked for a row: its stages began (PE11).
    pub started: bool,
    /// The rows that passed the filter: those the stream skipped or gave, those the sort or the aggregates took, or the
    /// rows a lookup found.
    pub passed: u64,
    /// Whether the stages read their source, or their keys, to the end.
    pub ended: bool,
    /// The rows the sort gave, those its offset skipped among them, once it sorted.
    pub sorted: Option<u64>,
    /// The rows the cursor gave.
    pub returned: u64,
}

/// A cursor over the rows of an execution (CU15; CF1, CF2 of the one-row cursor PRD): it borrows its transaction and
/// lends its rows one at a time, each until its next read. A read without a row is the end, and every read after the
/// end is the end again. A failed read lends no row, and every read after a failure or a cancellation fails with
/// misuse. Dropping the cursor ends the execution and removes what it spilled. In a store with an execution sink, the
/// execution gives the sink its record on the thread that ends it: at its end, its failure, its cancellation, or when the
/// cursor is dropped before (PE20 of the plans and explain PRD).
pub struct Cursor<'t> {
    result: Arc<[ResultColumn]>,
    control: Control,
    /// Whether the cursor was read: its first read checks the cancellation and the deadline, the others only the
    /// cancellation (CF4).
    started: bool,
    stage: Stage<'t>,
    bound: Arc<Bound>,
    args: Vec<Arg>,
    lists: Vec<Option<Vec<Value<'static>>>>,
    /// The `like` patterns of the predicate, tokenized at the first read.
    patterns: Patterns,
    kinds: Arc<[ColumnKind]>,
    /// How the source's rows hold the table's columns.
    columns: Columns,
    /// The query vectors of the execution's distances, with the mark that one met a damaged stored norm.
    queries: Queries,
    /// Whether the source's rows are filtered with the predicate.
    filter: bool,
    /// The row the cursor lends, read in place of the previous one; vacant before the first.
    current: RawRow<'t>,
    /// The position of each result column in the rows of the current stage.
    map: Arc<[usize]>,
    /// The table, which the lookups use; dropped after the stages, which borrow it.
    table: Rc<dyn TableAccess<'t> + 't>,
    /// The skip and the count of the rows its stages give, as they started.
    window: (u64, u64),
    tally: Tally,
    /// What the execution keeps for its record until it ends, when the store has a sink (PE20).
    recorder: Option<Box<Recorder>>,
}

/// Where an execution's rows come from.
pub(crate) enum RowsFrom<'t> {
    /// Lookups by the primary key: a query of rows with nothing to filter or sort.
    Keys(LookupKeys),
    Source(Box<dyn Source<'t> + 't>),
}

impl<'t> RowsFrom<'t> {
    /// The source of an execution that aggregates or sorts its rows.
    fn source(self) -> Box<dyn Source<'t> + 't> {
        match self {
            RowsFrom::Source(source) => source,
            RowsFrom::Keys(_) => unreachable!("a lookup neither sorts nor aggregates"),
        }
    }
}

/// The execution of a bound query: what the statement gives the cursor.
pub(crate) struct Execution<'t> {
    pub bound: Arc<Bound>,
    pub args: Vec<Arg>,
    /// The list of each `in` of the predicate, normalized for its column (CU7); `None` for a null list.
    pub lists: Vec<Option<Vec<Value<'static>>>>,
    pub rows: RowsFrom<'t>,
    /// How the source's rows hold their columns.
    pub columns: Columns,
    /// The query vectors of the execution's distances, whatever the operators that compute them (NV6 of the vector
    /// kernels PRD).
    pub queries: Queries,
    /// Whether the source gives the rows in the order of the sort keys, so that no sort is needed.
    pub ordered: bool,
    /// Whether the rows are filtered with the predicate: not when the source's ranges hold exactly its rows.
    pub filter: bool,
    /// For aggregates that are all `count(*)` without a filter: the table's row count, examining no rows.
    pub row_count: Option<u64>,
    pub control: Control,
    pub spill: Option<SpillPlace>,
}

/// The sort keys as key columns, with the positions of their columns.
fn sort_keys(keys: &[BoundKey], bound: &Bound) -> Vec<(usize, KeyColumn)> {
    keys.iter()
        .map(|key| {
            let kind = &bound.kinds[key.col];
            (
                key.col,
                KeyColumn {
                    ty: kind.ty,
                    direction: if key.desc {
                        Direction::Descending
                    } else {
                        Direction::Ascending
                    },
                    nulls: key.nulls,
                    nullable: true,
                    collation: kind.collation,
                },
            )
        })
        .collect()
}

impl<'t> Cursor<'t> {
    pub(crate) fn new(exec: Execution<'t>, table: Rc<dyn TableAccess<'t> + 't>) -> Cursor<'t> {
        let bound = exec.bound;
        let kinds = Arc::clone(&bound.kinds);
        let mut window = (0, u64::MAX);
        let (stage, map) = match &bound.output {
            BoundOutput::Aggregate(aggregates) => (
                Stage::ToAggregate {
                    source: exec.rows.source(),
                    row_count: exec.row_count,
                },
                (0..aggregates.len()).collect(),
            ),
            BoundOutput::Rows {
                sort,
                count,
                offset,
                project,
                nearest,
                through,
            } => {
                let value = |param: &Option<usize>| match param.map(|p| &exec.args[p]) {
                    Some(Arg::Scalar(Value::U64(v))) => Some(*v),
                    _ => None,
                };
                let skip = value(offset).unwrap_or(0);
                let remaining = value(count).unwrap_or(u64::MAX);
                window = (skip, remaining);
                // The projection maps the rows of both stages: a sort's rows are the source's, or rows read back from
                // its spill, which hold their values at the same positions.
                if sort.is_empty() || exec.ordered {
                    let stage = match exec.rows {
                        RowsFrom::Keys(keys) => Stage::Keys {
                            keys,
                            next: 0,
                            skip,
                            remaining,
                        },
                        RowsFrom::Source(source) => Stage::Stream {
                            source,
                            skip,
                            remaining,
                        },
                    };
                    (stage, Arc::clone(project))
                } else {
                    // A `nearest`'s memory and spill failures carry its path (VQ17).
                    let path = match nearest {
                        Some(_) => &bound.paths.nearest,
                        None => &bound.paths.sort,
                    };
                    let path: Arc<str> = path.as_deref().unwrap_or_default().into();
                    let sorter = Sorter::new(
                        sort_keys(sort, &bound),
                        Arc::clone(project),
                        skip.saturating_add(remaining),
                        exec.control.budgets,
                        exec.spill.clone(),
                        path.as_ref().into(),
                    );
                    let sorter = match nearest {
                        None => Sorting::Rows(sorter),
                        Some(distance) => {
                            // A `nearest` with a vector index searches through it among the rows that pass (VQ6).
                            let start = through.as_ref().map(|through| Start {
                                table: Rc::clone(&table),
                                through: through.clone(),
                                vector: (query_vector(
                                    &bound.extractions,
                                    bound.columns.len(),
                                    *distance,
                                    &exec.args,
                                ))
                                .clone(),
                                k: remaining,
                                budgets: exec.control.budgets,
                                spill: exec.spill.clone(),
                                // A query's input gives each row once, and its predicate is its whole filter (VQ7).
                                members: Members::Rows {
                                    filtered: bound.predicate.is_some(),
                                },
                                fallback: Sorter::new(
                                    sort_keys(sort, &bound),
                                    Arc::clone(project),
                                    skip.saturating_add(remaining),
                                    exec.control.budgets,
                                    exec.spill,
                                    path.as_ref().into(),
                                ),
                            });
                            Sorting::Nearest(NearestSearch::new(sorter, *distance, path, start))
                        }
                    };
                    (
                        Stage::ToSort {
                            source: exec.rows.source(),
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
            control: exec.control,
            started: false,
            stage,
            bound,
            args: exec.args,
            lists: exec.lists,
            patterns: Patterns::default(),
            kinds,
            columns: exec.columns,
            queries: exec.queries,
            filter: exec.filter,
            current: RawRow::Vacant,
            map,
            table,
            window,
            tally: Tally::default(),
            recorder: None,
        }
    }

    /// Makes the execution give `recorder`'s record to the store's sink when it ends.
    pub(crate) fn attach(&mut self, recorder: Box<Recorder>) {
        self.recorder = Some(recorder);
    }

    /// Ends the record of the execution, if it keeps one, with `outcome`: the sink receives it now, once.
    #[cold]
    fn record(&mut self, outcome: Outcome<'_>) {
        if let Some(recorder) = self.recorder.take() {
            let ended = Ended {
                tally: self.tally(),
                examined: self.control.examined,
                meter: self.control.meter.take(),
                table: &self.table,
            };
            recorder.finish(outcome, ended);
        }
    }

    /// Whether the result is exact (VQ11 of the vectors in queries PRD): `Some(true)` when no `nearest` of the execution
    /// took the approximate path, `Some(false)` when one did. A `nearest` finishes its search before it gives its first
    /// row, so the cursor knows it from its first read, whether that read gives a row or the end, and keeps it after the
    /// end; `None` before the first read and after a failure or a cancellation. An execution without `nearest` is
    /// always exact once read.
    pub fn exact(&self) -> Option<bool> {
        if !self.started || matches!(self.stage, Stage::Failed) {
            return None;
        }
        let approximate = (self.control.nearest_paths.iter())
            .any(|&(_, path)| path == super::NearestPath::Approximate);
        Some(!approximate)
    }

    /// Not part of the interface: ends a bounded execution that stopped at its maximum of rows (PE15), whose record
    /// says finished (PE21); every read after it is the end.
    #[doc(hidden)]
    pub fn end_bounded(&mut self) {
        self.settle();
        self.current = RawRow::Vacant;
        self.stage = Stage::Done;
        self.record(Outcome::Finished);
    }

    /// What its stages did so far (PE11, PE13).
    pub(crate) fn tally(&mut self) -> Tally {
        self.settle();
        self.tally.started = self.started;
        self.tally.clone()
    }

    /// The execution's control: its rows examined and, when explained, its meter.
    pub(crate) fn control_mut(&mut self) -> &mut Control {
        &mut self.control
    }

    /// Counts in the tally what the current stage did, from its window: the rows its stream, its lookups or its sort
    /// gave and skipped.
    fn settle(&mut self) {
        let (skip0, count0) = self.window;
        let gave =
            |skip: u64, remaining: u64| ((skip0 - skip) + (count0 - remaining), count0 - remaining);
        match &self.stage {
            Stage::Stream {
                skip, remaining, ..
            }
            | Stage::Keys {
                skip, remaining, ..
            } => (self.tally.passed, self.tally.returned) = gave(*skip, *remaining),
            Stage::Sorted {
                skip, remaining, ..
            } => {
                let (sorted, returned) = gave(*skip, *remaining);
                self.tally.sorted = Some(sorted);
                self.tally.returned = returned;
            }
            _ => {}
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

    /// Not part of the interface: the logical pages this thread read since the execution opened, after a query's
    /// planning, as its explanation counts them (PE11), for the work of a comparison (PE16). The cursor is read on the
    /// thread that opened it.
    #[doc(hidden)]
    pub fn pages_read(&self) -> u64 {
        krummi_tx::thread_pages_read().wrapping_sub(self.control.pages_from)
    }

    /// The next row, which the cursor lends until its next read; `None` at the end (CF1, CF2 of the one-row cursor
    /// PRD). While the row is lent, the cursor is not used.
    #[allow(
        clippy::should_implement_trait,
        reason = "a lending read: the row borrows the cursor, which `Iterator::next` cannot express"
    )]
    pub fn next(&mut self) -> Result<Option<Row<'_, 't>>> {
        match self.stage {
            Stage::Failed => {
                return Err(Error::Misuse {
                    folder: None,
                    reason: "the cursor failed or was cancelled",
                });
            }
            Stage::Done => return Ok(None),
            _ => {}
        }
        match self.advance().and_then(|more| self.undamaged(more)) {
            Ok(true) => Ok(Some(Row {
                result: &self.result,
                raw: &self.current,
                map: &self.map,
                columns: &self.columns,
            })),
            Ok(false) => {
                if self.recorder.is_some() {
                    self.record(Outcome::Finished);
                }
                Ok(None)
            }
            Err(error) => {
                self.settle();
                self.current = RawRow::Vacant;
                self.stage = Stage::Failed;
                if self.recorder.is_some() {
                    self.record(Outcome::of(&error));
                }
                Err(error)
            }
        }
    }

    /// `more`, what [`advance`](Self::advance) gave, unless a distance of the execution met a damaged stored norm, or
    /// one of the result's distances, which the row computes when it is read, would: then the damage error at the
    /// scan's path, before the row is lent (NV6 of the vector kernels PRD).
    fn undamaged(&self, more: bool) -> Result<bool> {
        let read: &[usize] = if more { &self.map } else { &[] };
        if self.queries.damaged() || self.columns.damaged(&self.current, read) {
            let damaged = Error::Damaged {
                folder: None,
                page: None,
            };
            return Err(self.control.store_error(damaged));
        }
        Ok(more)
    }

    /// Reads the next row into `current`: `false` at the end, with the stage done.
    fn advance(&mut self) -> Result<bool> {
        // The cancellation at every read; the deadline at the first, and then with the work (CF4).
        if self.started {
            self.control.check_cancel()?;
        } else {
            self.started = true;
            self.control.check()?;
            // A `nearest` asks its whole predicate of the rows it reads through its index, also when the source's
            // ranges hold exactly the rows that pass.
            let whole = matches!(&self.stage, Stage::ToSort { sorter, .. } if matches!(**sorter, Sorting::Nearest(_)));
            if let Some(pred) = (self.bound.predicate.as_ref()).filter(|_| self.filter || whole) {
                let paths = &self.bound.paths;
                let path = paths.filter.as_deref().unwrap_or(&paths.scan);
                self.patterns =
                    Patterns::new(pred, &self.kinds, &self.args, &mut self.control, path)?;
            }
        }
        // The stages apart: what the others need must not weigh on the stream, whose reads are the most frequent.
        match self.stage {
            Stage::Stream { .. } => self.advance_stream(),
            Stage::Keys { .. } => self.advance_keys(),
            _ => self.advance_other(),
        }
    }

    /// [`advance`](Self::advance) in the stage [`Stage::Stream`].
    fn advance_stream(&mut self) -> Result<bool> {
        let Stage::Stream {
            source,
            skip,
            remaining,
        } = &mut self.stage
        else {
            unreachable!("the stage just matched")
        };
        let predicate = (self.bound.predicate.as_ref())
            .filter(|_| self.filter)
            .map(|pred| Predicate {
                pred,
                kinds: &self.kinds,
                args: &self.args,
                lists: &self.lists,
                patterns: &self.patterns,
            });
        // Each row is read in the place of the previous one (`Source::next_into`), which a table row takes without
        // building another; the execution examines only the rows it needs (CF3).
        while *remaining > 0 && source.next_into(&mut self.control, &mut self.current)? {
            if !(predicate.as_ref()).is_none_or(|p| p.passes(&self.columns, &self.current)) {
                continue;
            }
            if *skip > 0 {
                *skip -= 1;
                continue;
            }
            *remaining -= 1;
            return Ok(true);
        }
        self.tally.ended = *remaining > 0;
        self.settle();
        self.stage = Stage::Done;
        Ok(false)
    }

    /// [`advance`](Self::advance) in the stage [`Stage::Keys`].
    #[inline(never)]
    fn advance_keys(&mut self) -> Result<bool> {
        let Stage::Keys {
            keys,
            next,
            skip,
            remaining,
        } = &mut self.stage
        else {
            unreachable!("the stage just matched")
        };
        let value = |p: &usize| match &self.args[*p] {
            Arg::Scalar(value) => value.reborrow(),
            Arg::List(_) => unreachable!("a scalar"),
        };
        let mut get = |key: &[Value<'_>]| look_up(&*self.table, key, &mut self.control);
        while *remaining > 0 {
            // A key of one column, the usual one, needs no list in memory.
            let row = match keys {
                LookupKeys::Params(_) if *next > 0 => break,
                LookupKeys::Params(params) => match &params[..] {
                    [p] => get(&[value(p)])?,
                    _ => get(&params.iter().map(value).collect::<Vec<_>>())?,
                },
                LookupKeys::List(slot) => {
                    let list = self.lists[*slot].as_deref().unwrap_or_default();
                    match list.get(*next) {
                        Some(key) => get(&[key.reborrow()])?,
                        None => break,
                    }
                }
            };
            *next += 1;
            let Some(row) = row else { continue };
            if *skip > 0 {
                *skip -= 1;
                continue;
            }
            *remaining -= 1;
            self.current = RawRow::Table(row);
            return Ok(true);
        }
        self.tally.ended = *remaining > 0;
        self.settle();
        self.stage = Stage::Done;
        Ok(false)
    }

    /// [`advance`](Self::advance) in the stages of a sort and of aggregates.
    #[inline(never)]
    fn advance_other(&mut self) -> Result<bool> {
        let predicate = (self.bound.predicate.as_ref())
            .filter(|_| self.filter)
            .map(|pred| Predicate {
                pred,
                kinds: &self.kinds,
                args: &self.args,
                lists: &self.lists,
                patterns: &self.patterns,
            });
        let passes = |columns: &Columns, row: &RawRow<'_>| {
            predicate.as_ref().is_none_or(|p| p.passes(columns, row))
        };
        loop {
            match &mut self.stage {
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
                    // Each row is read in the place of the previous one, which the sort did not keep (RR14); a
                    // `nearest` that searches through its index among the rows its predicate tells needs no more of them.
                    let mut more = sorter.begin(&mut self.control)?;
                    let mut slot = RawRow::Vacant;
                    while more && source.next_into(&mut self.control, &mut slot)? {
                        if passes(&self.columns, &slot) {
                            self.tally.passed += 1;
                            more = sorter.push(&self.columns, &mut slot, &mut self.control)?;
                        }
                    }
                    self.tally.ended = more;
                    drop(slot);
                    drop(source);
                    // The rows the search through the index may give are those of the whole predicate, not only of
                    // what is left of it past the source's ranges (VQ7).
                    let whole = self.bound.predicate.as_ref().map(|pred| Predicate {
                        pred,
                        kinds: &self.kinds,
                        args: &self.args,
                        lists: &self.lists,
                        patterns: &self.patterns,
                    });
                    let rows = QueryRows {
                        predicate: whole.as_ref(),
                        columns: &self.columns,
                    };
                    let rows = sorter.finish(&self.columns, Some(&rows), &mut self.control)?;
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
                } => loop {
                    if *remaining == 0 {
                        self.settle();
                        self.stage = Stage::Done;
                        return Ok(false);
                    }
                    let Some(row) = rows.next_row(&mut self.control).transpose()? else {
                        self.settle();
                        self.stage = Stage::Done;
                        return Ok(false);
                    };
                    self.control.tick()?;
                    if *skip > 0 {
                        *skip -= 1;
                        continue;
                    }
                    *remaining -= 1;
                    self.current = row;
                    return Ok(true);
                },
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
                                self.tally.passed += 1;
                                for (acc, a) in accumulators.iter_mut().zip(aggregates) {
                                    let value = a.col.map(|at| self.columns.value(&row, at));
                                    acc.add(a, a.col.map(|at| &self.kinds[at]), value);
                                }
                            }
                            self.tally.ended = true;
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
                    return Ok(match row.take() {
                        Some(row) => {
                            self.tally.returned = 1;
                            self.current = RawRow::Aggregate(row);
                            true
                        }
                        None => {
                            self.stage = Stage::Done;
                            false
                        }
                    });
                }
                Stage::Stream { .. } | Stage::Keys { .. } => {
                    unreachable!("each has its own function")
                }
                Stage::Done | Stage::Failed => return Ok(false),
            }
        }
    }
}

/// A cursor dropped before its execution ended gives its record as dropped (PE20), also while its thread unwinds from a
/// panic the application may recover from. Nothing panics out of the drop: a panic while settling the tally, building
/// the record or in the sink is caught here and loses the record, so a drop during unwinding never aborts the process.
impl Drop for Cursor<'_> {
    fn drop(&mut self) {
        if self.recorder.is_some() {
            let _lost = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.record(Outcome::Dropped)
            }));
        }
    }
}

/// The row of `table` with the primary key `key`, counting it as examined; none for a null, which no row's key holds.
fn look_up<'t>(
    table: &dyn TableAccess<'t>,
    key: &[Value<'_>],
    control: &mut Control,
) -> Result<Option<TableRow<'t>>> {
    if key.iter().any(|v| matches!(v, Value::Null)) {
        return Ok(None);
    }
    control.tick()?;
    let row = table.get(key).map_err(|e| control.store_error(e))?;
    if row.is_some() {
        control.examine()?;
    }
    Ok(row)
}

/// The row a cursor lends: its values in the order of the result's columns, until the cursor's next read (CF1).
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

    /// Not part of the interface: the bytes of the value of the result column at `at`, a text, bytes, a vector or a
    /// JSON document (0 for a value of another type or a null), measured without copying it, also a `ci` or `ci_ai`
    /// text of an index entry, which [`value`](Self::value) copies; so that a caller admits a value before it copies it
    /// (CS8).
    #[doc(hidden)]
    pub fn value_len(&self, at: usize) -> Option<usize> {
        let at = *self.map.get(at)?;
        Some(match self.columns.held(self.raw, at) {
            Value::String(s) => s.len(),
            Value::Bytes(b) | Value::Vector(b) => b.len(),
            Value::Json(j) => j.as_bytes().len(),
            _ => 0,
        })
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

impl std::fmt::Debug for Row<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.values()).finish()
    }
}
