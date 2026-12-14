//! The execution of a bound query and its cursor (CU8–CU12, CU14–CU16 of the single-table queries PRD).
//!
//! An execution pulls rows from its access path (`plan.rs`), keeps those its whole predicate makes true under the
//! three-valued logic (CS7), and then either aggregates them into one row, or sorts them (in memory, or spilling to
//! disk), skips its offset, keeps its count and projects them. The cursor lends them one at a time; values read from
//! rows borrow the transaction's pages, the rest are copies.

use std::cell::{Cell, OnceCell};
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use krummi_pager::{Detail, ErrorKind, QueryError};

use crate::table::json::JsonValue;
use crate::table::projection::{ReadAs, RowColumns, from_value};
use crate::table::value::{ColumnType, Decimal, Value};
use crate::table::{Collation, IndexEntry, TableRow};
use crate::{Error, Result};

use super::bind::{BoundAggregate, Pred, ResultColumn, TextTest};
use super::compare::{ColumnKind, compare, float, integer};
use super::exact::{DecimalSum, ExactSum};
use super::extract::{Extraction, Queries, exists};
use super::limits::{CancelToken, ExecutionBudgets, exceeded, names};
use super::metrics::Meter;
use super::model::{AggregateFn, CmpOp, Quantifier};
use super::text;

/// The value of a parameter in an execution: a scalar, or the list of an `in` (`None` when the list is null), sorted
/// and without repeated values (CU7).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Arg {
    Scalar(Value<'static>),
    List(Option<Vec<Value<'static>>>),
}

/// How often an execution checks its cancellation and its deadline as it works: every this many rows examined or moved
/// by its sort (CU16; CF4 of the one-row cursor PRD, which also checks the cancellation at every read).
const CHECK_EVERY: u32 = 1_024;

/// What an execution checks as it goes: its cancellation, its deadline and its rows examined (CU16).
pub(crate) struct Control {
    cancel: Option<CancelToken>,
    deadline: Option<Instant>,
    rows_limit: Option<u64>,
    pub(crate) examined: u64,
    since_check: u32,
    /// The path of the scan, which the budget of rows examined and a failure of reading the store name.
    pub(crate) scan_path: Arc<str>,
    pub(crate) budgets: ExecutionBudgets,
    /// The memory the execution keeps for its sort, union or intersection (CU16), shared with the operators that give
    /// theirs back when they are dropped ([`Held`]).
    memory: Memory,
    /// The measures of an explained execution, by operator (PE11 of the plans and explain PRD); `None` in an ordinary
    /// one, which measures nothing.
    pub(crate) meter: Option<Box<Meter>>,
    /// The logical pages this thread had read when the execution opened, and again when a query's planning ended,
    /// from which a comparison counts its pages as its explanation does (PE16): the execution's reads, without its
    /// planning's.
    pub(crate) pages_from: u64,
    /// The path each of its `nearest`s took, by the `nearest`'s path, as each finished its search (VQ6 of the vectors in
    /// queries PRD).
    pub(crate) nearest_paths: Vec<(Arc<str>, super::nearest::NearestPath)>,
    /// The rows its sort moved, for the test hooks.
    #[cfg(feature = "test-hooks")]
    sorted: u64,
}

impl Control {
    /// The control of an execution with `budgets`, which ends at `deadline`, the one [`ExecutionBudgets::deadline`]
    /// gave when the execution started.
    pub(crate) fn new(
        deadline: Option<Instant>,
        budgets: ExecutionBudgets,
        cancel: Option<CancelToken>,
        scan_path: Arc<str>,
    ) -> Control {
        Control {
            cancel,
            deadline,
            rows_limit: budgets.rows_examined,
            examined: 0,
            since_check: 0,
            scan_path,
            budgets,
            memory: Memory::default(),
            meter: None,
            pages_from: krummi_tx::thread_pages_read(),
            nearest_paths: Vec::new(),
            #[cfg(feature = "test-hooks")]
            sorted: testing::started(),
        }
    }

    /// Keeps `bytes` more memory, at the scan's path: past the budget fails.
    pub(crate) fn reserve(&mut self, bytes: u64) -> Result<()> {
        let path = Arc::clone(&self.scan_path);
        self.reserve_at(bytes, &path)
    }

    /// Keeps `bytes` more memory for the work of the node at `path`: past the budget fails with limit exceeded.
    pub(crate) fn reserve_at(&mut self, bytes: u64, path: &str) -> Result<()> {
        let memory = self.memory.cell().get().saturating_add(bytes);
        self.memory.cell().set(memory);
        if let Some(meter) = &mut self.meter {
            meter.reserved(bytes, path, memory);
        }
        if memory > self.budgets.memory_bytes {
            self.check()?;
            return Err(exceeded(
                names::MEMORY_BYTES,
                self.budgets.memory_bytes,
                Some(path),
            ));
        }
        Ok(())
    }

    /// The memory the execution keeps now, of every operator.
    pub(crate) fn memory(&self) -> u64 {
        self.memory.cell().get()
    }

    /// Gives back `bytes` of the memory kept at the scan's path, as [`reserve`](Self::reserve) kept it.
    pub(crate) fn release(&mut self, bytes: u64) {
        let path = Arc::clone(&self.scan_path);
        self.release_at(bytes, &path);
    }

    /// Gives back `bytes` of the memory kept for the work of the node at `path`.
    pub(crate) fn release_at(&mut self, bytes: u64, path: &str) {
        let memory = self.memory.cell();
        memory.set(memory.get().saturating_sub(bytes));
        if let Some(meter) = &mut self.meter {
            meter.released(bytes, path);
        }
    }

    /// `bytes` written to disk for the work of the node at `path`, which only an explained execution counts here: the
    /// spill budget is its operator's.
    pub(crate) fn spilled(&mut self, bytes: u64, path: &str) {
        if let Some(meter) = &mut self.meter {
            meter.spilled(bytes, path);
        }
    }

    /// An empty account of memory for an operator, which gives back what it holds when it is dropped.
    pub(crate) fn held(&self) -> Held {
        Held {
            memory: self.memory.share(),
            bytes: 0,
        }
    }

    /// An account of `bytes` already kept for an operator, which gives them back when it is dropped.
    pub(crate) fn holding(&self, bytes: u64) -> Held {
        Held {
            memory: self.memory.share(),
            bytes,
        }
    }

    /// The cancellation alone.
    pub(crate) fn check_cancel(&self) -> Result<()> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(cancelled());
        }
        Ok(())
    }

    /// The cancellation, then the deadline (CU16).
    pub(crate) fn check(&self) -> Result<()> {
        #[cfg(feature = "test-hooks")]
        testing::checked();
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(cancelled());
        }
        #[cfg(feature = "test-hooks")]
        let passed = testing::deadline_passed(self.examined);
        #[cfg(not(feature = "test-hooks"))]
        let passed = false;
        if passed || self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(timed_out(self.budgets.deadline_ms.unwrap_or_default()));
        }
        Ok(())
    }

    /// One row or entry examined: past the budget fails, after the cancellation and the deadline.
    #[inline]
    pub(crate) fn examine(&mut self) -> Result<()> {
        self.examined += 1;
        #[cfg(feature = "test-hooks")]
        {
            testing::examined(self.examined);
            if testing::store_fails(self.examined) {
                return Err(self.store_error(Error::Io {
                    folder: std::path::PathBuf::new(),
                    source: std::io::Error::other("an error of the store injected by a test"),
                }));
            }
        }
        if self.rows_limit.is_some_and(|limit| self.examined > limit) {
            self.check()?;
            return Err(exceeded(
                names::ROWS_EXAMINED,
                self.rows_limit.unwrap_or_default(),
                Some(&self.scan_path),
            ));
        }
        self.tick()
    }

    /// `rows` rows, at most [`CHECK_EVERY`], moved by the sort: as many units of work (CU16).
    #[inline]
    pub(crate) fn sorted(&mut self, rows: u32) -> Result<()> {
        #[cfg(feature = "test-hooks")]
        {
            let from = self.sorted;
            self.sorted += u64::from(rows);
            testing::sorted(from, self.sorted);
        }
        self.work(rows)
    }

    /// Before `units` units of work, at most [`CHECK_EVERY`], that are counted only once they are done, such as
    /// sorting a run of rows in place: the cancellation and the deadline now when they would pass the next periodic
    /// check, so that no more than [`CHECK_EVERY`] units go between two checks.
    pub(crate) fn ahead(&mut self, units: u32) -> Result<()> {
        if self.since_check + units > CHECK_EVERY {
            self.since_check = 0;
            self.check()?;
        }
        Ok(())
    }

    /// One unit of work: every [`CHECK_EVERY`], the cancellation and the deadline.
    #[inline]
    pub(crate) fn tick(&mut self) -> Result<()> {
        self.work(1)
    }

    /// `units` units of work, at most [`CHECK_EVERY`]: past every [`CHECK_EVERY`], the cancellation and the deadline.
    #[inline]
    fn work(&mut self, units: u32) -> Result<()> {
        self.since_check += units;
        if self.since_check >= CHECK_EVERY {
            self.since_check = 0;
            self.check()?;
        }
        Ok(())
    }

    /// An error of the store while reading it, at the scan's path.
    pub(crate) fn store_error(&self, error: Error) -> Error {
        match error {
            Error::Query(_) => error,
            error => QueryError::engine(error, Some(self.scan_path.as_ref().into())).into(),
        }
    }
}

/// The count of the memory an execution keeps: in the execution alone until an operator holds some of it ([`Held`]),
/// then in a cell it shares with those operators, so that an execution without such operators allocates nothing for it.
#[derive(Default)]
struct Memory {
    /// The count while nothing shares it.
    own: Cell<u64>,
    /// The count once an operator shares it, which starts at [`own`](Self::own) then.
    shared: OnceCell<Rc<Cell<u64>>>,
}

impl Memory {
    /// The cell that holds the count now.
    #[inline]
    fn cell(&self) -> &Cell<u64> {
        self.shared.get().map_or(&self.own, |shared| shared)
    }

    /// The count shared, for an operator that gives back what it holds when it is dropped.
    fn share(&self) -> Rc<Cell<u64>> {
        Rc::clone(
            self.shared
                .get_or_init(|| Rc::new(Cell::new(self.own.get()))),
        )
    }
}

/// The memory an operator keeps of its execution's (CS8), given back when the operator is dropped: also when a parent
/// stops reading it early or the execution fails, so that no reservation outlives its owner.
pub(crate) struct Held {
    memory: Rc<Cell<u64>>,
    bytes: u64,
}

impl Held {
    /// Keeps `bytes` more for the work of the node at `path`: past the budget fails with limit exceeded, and the bytes
    /// are held either way, since the execution counted them.
    pub(crate) fn reserve(&mut self, control: &mut Control, bytes: u64, path: &str) -> Result<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        control.reserve_at(bytes, path)
    }

    /// Gives back `bytes` of those it holds for the work of the node at `path`.
    pub(crate) fn release(&mut self, control: &mut Control, bytes: u64, path: &str) {
        let bytes = bytes.min(self.bytes);
        self.bytes -= bytes;
        control.release_at(bytes, path);
    }

    /// Gives back all it holds for the work of the node at `path`.
    pub(crate) fn release_all(&mut self, control: &mut Control, path: &str) {
        self.release(control, self.bytes, path);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.memory
            .set(self.memory.get().saturating_sub(self.bytes));
    }
}

pub(crate) fn cancelled() -> Error {
    QueryError::new(ErrorKind::Cancelled, "the execution was cancelled").into()
}

pub(crate) fn timed_out(ms: u64) -> Error {
    QueryError::new(
        ErrorKind::Timeout,
        format!("the execution reached its deadline of {ms} ms"),
    )
    .into()
}

/// A row as the execution has it: a table row, an index entry, owned values at the table's positions, or the row of
/// the aggregates.
#[allow(
    dead_code,
    reason = "index entries come with the index paths of the planner (T7)"
)]
pub(crate) enum RawRow<'t> {
    Table(TableRow<'t>),
    Entry(IndexEntry<'t>),
    /// Owned values at the schema positions of the table's columns, null at those the row does not hold: a union's
    /// row of an index entry, or a row read back from a sort's spill; with the stored bytes it kept of the row it
    /// copies.
    Owned(Vec<Value<'static>>, StoredBytes),
    /// The one row of the aggregates, in the order of the result's columns.
    Aggregate(Vec<Value<'static>>),
    /// A slot that holds no row yet: what a source reads a row into. It is never read.
    Vacant,
}

/// The stored bytes a copied row ([`RawRow::Owned`]) keeps of the row or entry it copies, by the schema position of
/// their column: those of a cosine vector column, which hold its stored norm after the vector, so that its distance
/// uses that norm and checks it (NV6 of the vector kernels PRD). Empty, allocating nothing, for any other copy.
pub(crate) type StoredBytes = Vec<(usize, Box<[u8]>)>;

/// `stored`, the stored bytes of the column whose value is `value`, when a copy of the value keeps them
/// ([`StoredBytes`]): those of a vector followed by more, a cosine column's stored norm.
pub(crate) fn kept_bytes<'s>(value: &Value<'_>, stored: Option<&'s [u8]>) -> Option<&'s [u8]> {
    match value {
        Value::Vector(b) => stored.filter(|s| s.len() > b.len() && s.starts_with(b)),
        _ => None,
    }
}

/// How the execution finds the value of a column of the table, by its position in the schema, in a raw row; in the
/// row of the aggregates, the position is the result's.
#[derive(Debug, Clone)]
#[allow(
    dead_code,
    reason = "index entries come with the index paths of the planner (T7)"
)]
pub(crate) enum Columns {
    /// Table rows: the schema position is the row's, read with the compiled statement's [`RowColumns`].
    Table(Arc<RowColumns>),
    /// Index entries: the entry's position of each schema position, `usize::MAX` for one the entry lacks.
    Entry(Vec<usize>),
    /// Rows read as `base` reads them, whose positions past the table's columns are the statement's extractions
    /// ([`extract`](super::extract)).
    Extended(Arc<Extended>),
}

/// How rows with extractions hold them: at the positions from `width` on, computed from their JSON columns, or from
/// their vector columns and the execution's `queries` for the distances.
#[derive(Debug)]
pub(crate) struct Extended {
    pub base: Columns,
    pub width: usize,
    pub extractions: Arc<[Extraction]>,
    pub queries: Queries,
}

impl Extended {
    #[inline]
    fn value<'r, 't>(&self, row: &'r RawRow<'t>, at: usize) -> Value<'r> {
        // The row of the aggregates is read by the positions of the result, whatever their number.
        if at < self.width || matches!(row, RawRow::Aggregate(_)) {
            return self.base.value(row, at);
        }
        // A sort that spilled kept the extractions its projection reads; it kept null where it had none to keep, and
        // a null extraction is null computed again.
        if let RawRow::Owned(values, _) = row
            && let Some(value) = values.get(at).filter(|v| **v != Value::Null)
        {
            return value.reborrow();
        }
        let number = at - self.width;
        let x = &self.extractions[number];
        match (x.col, &x.distance) {
            (Some(col), Some(distance)) => {
                // The column's stored bytes, whose norm a cosine distance uses (NV6 of the vector kernels PRD).
                let stored = match distance.vector.cosine {
                    true => self.base.stored_bytes(row, col),
                    false => None,
                };
                (self.queries).distance(number, distance, self.value(row, col), stored)
            }
            (Some(col), None) if x.copy.is_some() => self.value(row, col).into_owned(),
            (Some(col), None) => x.apply(self.value(row, col)),
            // The property of a multi-entry index is in the entry the row is (TJ14).
            (None, _) => self.base.value(row, at),
        }
    }
}

/// `columns`, reading also the `extractions` past the table's `width` columns, the distances to the query vectors of
/// `queries`; as they are without extractions.
pub(crate) fn extended(
    columns: Columns,
    width: usize,
    extractions: &Arc<[Extraction]>,
    queries: &Queries,
) -> Columns {
    if extractions.is_empty() || matches!(columns, Columns::Extended(_)) {
        return columns;
    }
    Columns::Extended(Arc::new(Extended {
        base: columns,
        width,
        extractions: Arc::clone(extractions),
        queries: queries.clone(),
    }))
}

/// How rows of owned values ([`RawRow::Owned`], [`RawRow::Aggregate`]) are read: [`Columns::value`] reads them by their
/// positions whatever the variant, so an empty map stands for "owned values at the table's positions", the rows that a
/// key set and a sort's spill give back.
pub(crate) const OWNED: Columns = Columns::Entry(Vec::new());

impl Columns {
    /// Whether one of the cosine distances at the positions `read` of `row`, which the caller reads after it and which
    /// a row computes only then, would meet a damaged stored norm (NV6 of the vector kernels PRD): the execution fails.
    /// A distance to a null query vector computes nothing, so it checks nothing (VQ3 of the vectors in queries PRD).
    pub(crate) fn damaged(&self, row: &RawRow<'_>, read: &[usize]) -> bool {
        let Columns::Extended(extended) = self else {
            return false;
        };
        if matches!(row, RawRow::Aggregate(_)) {
            return false;
        }
        (read.iter()).any(|&at| {
            let Some(number) = at.checked_sub(extended.width) else {
                return false;
            };
            let x = extended.extractions.get(number);
            match x.and_then(|x| Some((x.col?, x.distance.as_ref()?))) {
                Some((col, distance)) if distance.vector.cosine => {
                    // A spilled row that kept the distance computed it before the spill.
                    let kept = matches!(row, RawRow::Owned(values, _)
                        if values.get(at).is_some_and(|v| *v != Value::Null));
                    !kept
                        && extended.queries.computes(number)
                        && (extended.base.stored_bytes(row, col))
                            .is_some_and(|stored| distance.damaged_norm(stored))
                }
                _ => false,
            }
        })
    }

    /// The bytes the column at `at` of `row` takes where the row is stored, when the row has them: a table row's, an
    /// index entry's included column's, and those a copied row kept ([`StoredBytes`]).
    pub(crate) fn stored_bytes<'r>(&self, row: &'r RawRow<'_>, at: usize) -> Option<&'r [u8]> {
        match (self.unextended(), row) {
            (_, RawRow::Table(row)) => row.stored_bytes(at),
            (Columns::Entry(map), RawRow::Entry(entry)) => {
                entry.stored_bytes(*map.get(at).filter(|&&p| p != usize::MAX)?)
            }
            (_, RawRow::Owned(_, kept)) => {
                (kept.iter()).find_map(|(position, bytes)| (*position == at).then_some(&**bytes))
            }
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn value<'r, 't>(&self, row: &'r RawRow<'t>, at: usize) -> Value<'r> {
        match (self, row) {
            (Columns::Extended(extended), _) => extended.value(row, at),
            (Columns::Table(columns), RawRow::Table(row)) => columns.value(row, at),
            (Columns::Entry(_), RawRow::Table(row)) => row.value(at).expect("a live column"),
            (Columns::Entry(map), RawRow::Entry(entry)) => {
                entry.value(map[at]).expect("a column of the entry")
            }
            (_, RawRow::Owned(values, _) | RawRow::Aggregate(values)) => values[at].reborrow(),
            (Columns::Table(_), RawRow::Entry(_)) => unreachable!("entries come with their map"),
            (_, RawRow::Vacant) => unreachable!("a vacant slot holds no row"),
        }
    }

    /// The value of the column at `at` as `T`, a type that column accepts, or `None` for a null: the value
    /// [`value`](Self::value) gives (LT6 of the typed reads PRD), read without it for a table row and an index entry,
    /// whose stored text read as its bytes is not decoded (L2, LT7).
    #[inline]
    pub(crate) fn read<'r, T: ReadAs>(
        &self,
        row: &'r RawRow<'r>,
        at: usize,
    ) -> Option<T::Output<'r>> {
        match (self, row) {
            (Columns::Extended(extended), _) if at < extended.width => {
                extended.base.read::<T>(row, at)
            }
            (Columns::Table(columns), RawRow::Table(row)) => columns.read::<T>(row, at),
            (Columns::Entry(map), RawRow::Entry(entry)) => {
                entry.read::<T>(map[at]).expect("a column of the entry")
            }
            _ => from_value::<T>(self.value(row, at)),
        }
    }

    /// The value of the column at `at` as [`value`](Self::value) gives it, without the copy an index entry makes of a
    /// `ci` or `ci_ai` key text: for measuring a row before admitting it (CS8).
    #[inline]
    pub(crate) fn held<'r, 't>(&self, row: &'r RawRow<'t>, at: usize) -> Value<'r> {
        match (self, row) {
            (Columns::Extended(extended), _) if at < extended.width => extended.base.held(row, at),
            (Columns::Entry(map), RawRow::Entry(entry)) => {
                entry.value_held(map[at]).expect("a column of the entry")
            }
            _ => self.value(row, at),
        }
    }

    /// The value at `at` in the `where` of a quantifier whose element is `element`: an element operand's from the
    /// element (TJ11), without a copy; any other as [`value`](Self::value) gives it.
    #[inline]
    pub(crate) fn value_in<'r>(
        &self,
        row: &'r RawRow<'_>,
        at: usize,
        element: Option<JsonValue<'r>>,
    ) -> Value<'r> {
        if let Columns::Extended(extended) = self
            && !matches!(row, RawRow::Aggregate(_))
            && let Some(x) =
                (at.checked_sub(extended.width)).and_then(|i| extended.extractions.get(i))
            && x.elem
        {
            return x.of_element(element);
        }
        self.value(row, at)
    }

    /// How these columns read the table's columns, without the extractions.
    pub(crate) fn unextended(&self) -> &Columns {
        match self {
            Columns::Extended(extended) => &extended.base,
            other => other,
        }
    }
}

/// The predicate of an execution, with its parameters' values, the list of each `in` (CU8) and its `like` patterns.
pub(crate) struct Predicate<'a> {
    pub pred: &'a Pred,
    pub kinds: &'a [ColumnKind],
    pub args: &'a [Arg],
    pub lists: &'a [Option<Vec<Value<'static>>>],
    pub patterns: &'a Patterns,
}

/// The `like` patterns of a predicate, each tokenized once for the collation of its operand by the operator that
/// evaluates it, at its first read: kept in the execution's memory budget (CS8) until that operator is dropped, when
/// the cursor ends or is dropped.
#[derive(Default)]
pub(crate) struct Patterns {
    /// The parameter and collation of each pattern, and its tokens.
    patterns: Vec<(usize, Collation, text::Pattern)>,
    held: Option<Held>,
}

impl Patterns {
    /// The patterns of the `like` of `pred` whose parameter in `args` is not null, kept for the work of the node at
    /// `path`: passing the memory budget fails here (CF4 of the one-row cursor PRD).
    pub(crate) fn new(
        pred: &Pred,
        kinds: &[ColumnKind],
        args: &[Arg],
        control: &mut Control,
        path: &str,
    ) -> Result<Patterns> {
        let mut patterns = Patterns::default();
        patterns.add(pred, kinds, args, control, path)?;
        Ok(patterns)
    }

    /// Room in `list` for one more pattern: when it is full, the room it grows by, as many places as it has and at
    /// least four, is kept in `held` before it is reserved, so the budget follows what the list holds (CF4).
    fn room<T>(
        list: &mut Vec<T>,
        held: &mut Held,
        control: &mut Control,
        path: &str,
    ) -> Result<()> {
        if list.len() < list.capacity() {
            return Ok(());
        }
        let more = list.capacity().max(4);
        held.reserve(control, (more * std::mem::size_of::<T>()) as u64, path)?;
        krummi_tx::try_reserve(list, more)
    }

    fn add(
        &mut self,
        pred: &Pred,
        kinds: &[ColumnKind],
        args: &[Arg],
        control: &mut Control,
        path: &str,
    ) -> Result<()> {
        match pred {
            Pred::Text {
                op: TextTest::Like,
                col,
                param,
            } => {
                let collation = kinds[*col].collation;
                if let Arg::Scalar(Value::String(pattern)) = &args[*param]
                    && self.get(*param, collation).is_none()
                {
                    let held = self.held.get_or_insert_with(|| control.held());
                    // Its place in the list, kept like its tokens and before them: an empty pattern holds one too.
                    Self::room(&mut self.patterns, held, control, path)?;
                    let tokens = text::Pattern::new(collation, pattern, held, control, path)?;
                    self.patterns.push((*param, collation, tokens));
                }
            }
            Pred::Quantified { condition, .. } | Pred::Not(condition) => {
                self.add(condition, kinds, args, control, path)?;
            }
            Pred::And(preds) | Pred::Or(preds) => {
                for pred in preds {
                    self.add(pred, kinds, args, control, path)?;
                }
            }
            Pred::Cmp { .. }
            | Pred::In { .. }
            | Pred::Text { .. }
            | Pred::IsNull { .. }
            | Pred::Exists { .. } => {}
        }
        Ok(())
    }

    /// The pattern of the parameter `param` tokenized for `collation`.
    #[inline]
    fn get(&self, param: usize, collation: Collation) -> Option<&text::Pattern> {
        (self.patterns.iter())
            .find(|(p, c, _)| *p == param && *c == collation)
            .map(|(_, _, pattern)| pattern)
    }
}

impl Predicate<'_> {
    /// Whether the predicate is true for `row`; unknown is not true.
    #[inline]
    pub(crate) fn passes(&self, columns: &Columns, row: &RawRow<'_>) -> bool {
        self.eval(self.pred, columns, row, None) == Some(true)
    }

    /// The value of `pred` for `row`, inside the quantifier whose element is `element`, if any.
    fn eval<'r>(
        &self,
        pred: &Pred,
        columns: &Columns,
        row: &'r RawRow<'_>,
        element: Option<JsonValue<'r>>,
    ) -> Option<bool> {
        match pred {
            Pred::Cmp { op, col, param } => {
                let Arg::Scalar(p) = &self.args[*param] else {
                    unreachable!("a scalar parameter")
                };
                let v = columns.value_in(row, *col, element);
                let ord = compare(&self.kinds[*col], &v, p)?;
                Some(match op {
                    CmpOp::Eq => ord == Ordering::Equal,
                    CmpOp::Lt => ord == Ordering::Less,
                    CmpOp::Le => ord != Ordering::Greater,
                    CmpOp::Gt => ord == Ordering::Greater,
                    CmpOp::Ge => ord != Ordering::Less,
                })
            }
            Pred::In { col, list, .. } => {
                let list = &self.lists[*list];
                // A null list is unknown for every row; an empty one false, also for a null (CU8).
                let list = list.as_ref()?;
                if list.is_empty() {
                    return Some(false);
                }
                let v = columns.value_in(row, *col, element);
                if v == Value::Null {
                    return None;
                }
                let kind = &self.kinds[*col];
                Some(
                    list.binary_search_by(|e| compare(kind, e, &v).expect("not null"))
                        .is_ok(),
                )
            }
            Pred::Text { op, col, param } => {
                let Arg::Scalar(p) = &self.args[*param] else {
                    unreachable!("a scalar parameter")
                };
                let v = columns.value_in(row, *col, element);
                let collation = self.kinds[*col].collation;
                match op {
                    TextTest::Prefix => text::prefix(collation, &v, p),
                    TextTest::Like => match p {
                        Value::Null => None,
                        _ => text::like(
                            collation,
                            &v,
                            (self.patterns.get(*param, collation))
                                .expect("tokenized at the first read of its operator"),
                        ),
                    },
                    TextTest::LikePrefix => text::like_prefix(collation, &v, p),
                }
            }
            Pred::IsNull { col } => Some(columns.value_in(row, *col, element) == Value::Null),
            Pred::Exists { col, path } => Some(exists(columns.value_in(row, *col, element), path)),
            Pred::Quantified {
                quantifier,
                array,
                condition,
            } => {
                // No array is unknown: a null column, a path that is not there or a value of another class (TJ11).
                let value = columns.value_in(row, *array, element);
                let Value::Json(json) = &value else {
                    return None;
                };
                let elements = json.document()?.elements()?;
                // `any` is true at the first element that makes `where` true, `all` false at the first that makes it
                // false; an unknown one only makes `all` unknown.
                let decisive = *quantifier == Quantifier::Any;
                let mut unknown = false;
                for e in elements {
                    match self.eval(condition, columns, row, Some(e)) {
                        Some(b) if b == decisive => return Some(decisive),
                        Some(_) => {}
                        None => unknown = true,
                    }
                }
                match quantifier {
                    Quantifier::Any => Some(false),
                    Quantifier::All => (!unknown).then_some(true),
                }
            }
            Pred::Not(arg) => self.eval(arg, columns, row, element).map(|b| !b),
            Pred::And(args) => {
                let mut unknown = false;
                for arg in args {
                    match self.eval(arg, columns, row, element) {
                        Some(false) => return Some(false),
                        None => unknown = true,
                        Some(true) => {}
                    }
                }
                (!unknown).then_some(true)
            }
            Pred::Or(args) => {
                let mut unknown = false;
                for arg in args {
                    match self.eval(arg, columns, row, element) {
                        Some(true) => return Some(true),
                        None => unknown = true,
                        Some(false) => {}
                    }
                }
                (!unknown).then_some(false)
            }
        }
    }
}

/// An in-list as an execution uses it (CU7): `-0` as `+0` and NaN as the one NaN, sorted in the column's order and
/// without repeated values, text of a `ci` or `ci_ai` column by its folded form.
pub(crate) fn normalize_list(
    kind: &ColumnKind,
    mut list: Vec<Value<'static>>,
) -> Vec<Value<'static>> {
    list.sort_by(|a, b| compare(kind, a, b).expect("no nulls in a list"));
    list.dedup_by(|a, b| compare(kind, a, b) == Some(Ordering::Equal));
    list
}

/// The state of one aggregate (CU12).
pub(crate) enum Accumulator {
    Count(u64),
    /// The best value so far, a copy.
    Best(Option<Value<'static>>),
    Sum {
        exact: ExactSum,
        count: u64,
    },
    Decimal {
        sum: DecimalSum,
        count: u64,
        scale: u8,
    },
}

impl Accumulator {
    pub(crate) fn new(aggregate: &BoundAggregate, columns: &[ColumnKind]) -> Accumulator {
        match aggregate.func {
            AggregateFn::Count => Accumulator::Count(0),
            AggregateFn::Min | AggregateFn::Max => Accumulator::Best(None),
            AggregateFn::Sum | AggregateFn::Avg => {
                match columns[aggregate.col.expect("a column")].ty {
                    ColumnType::Decimal { scale, .. } => Accumulator::Decimal {
                        sum: DecimalSum::default(),
                        count: 0,
                        scale,
                    },
                    _ => Accumulator::Sum {
                        exact: ExactSum::default(),
                        count: 0,
                    },
                }
            }
        }
    }

    pub(crate) fn add(
        &mut self,
        aggregate: &BoundAggregate,
        kind: Option<&ColumnKind>,
        v: Option<Value<'_>>,
    ) {
        match (self, v) {
            (Accumulator::Count(n), None) => *n += 1,
            (_, Some(Value::Null)) => {}
            (Accumulator::Count(n), Some(_)) => *n += 1,
            (Accumulator::Best(best), Some(v)) => {
                let kind = kind.expect("a column");
                let better = match best {
                    None => true,
                    Some(b) => {
                        let ord = compare(kind, &v, b).expect("not null");
                        match aggregate.func {
                            AggregateFn::Min => ord == Ordering::Less,
                            _ => ord == Ordering::Greater,
                        }
                    }
                };
                if better {
                    *best = Some(v.into_owned());
                }
            }
            (Accumulator::Sum { exact, count }, Some(v)) => {
                *count += 1;
                match integer(&v) {
                    Some(i) => exact.add_int(i),
                    None => exact.add_float(float(&v).expect("a number")),
                }
            }
            (Accumulator::Decimal { sum, count, .. }, Some(Value::Decimal(d))) => {
                *count += 1;
                sum.add(d.mantissa);
            }
            (Accumulator::Decimal { .. }, Some(_)) => unreachable!("a decimal column"),
            (_, None) => unreachable!("only count(*) has no column"),
        }
    }

    pub(crate) fn finish(
        self,
        aggregate: &BoundAggregate,
        result: &ResultColumn,
    ) -> Result<Value<'static>> {
        let overflow = || -> Error {
            QueryError::new(
                ErrorKind::InvalidValue,
                format!(
                    "the sum {} does not fit its type {}",
                    aggregate.name, result.ty
                ),
            )
            .at(aggregate.path.clone())
            .found(Detail::text(aggregate.name.as_str()))
            .into()
        };
        Ok(match self {
            Accumulator::Count(n) => Value::U64(n),
            Accumulator::Best(best) => best.unwrap_or(Value::Null),
            Accumulator::Sum { count: 0, .. } | Accumulator::Decimal { count: 0, .. } => {
                Value::Null
            }
            Accumulator::Sum { exact, count } => match (aggregate.func, result.ty) {
                // `-0` as `+0` and NaN as the one NaN, as every float a query gives (N4).
                (AggregateFn::Avg, _) => Value::F64(canonical(exact.float_average(count))),
                (_, ColumnType::F64) => Value::F64(canonical(exact.float_total())),
                (_, ColumnType::I64) => {
                    let total = exact.int_total().ok_or_else(overflow)?;
                    Value::I64(i64::try_from(total).map_err(|_| overflow())?)
                }
                (_, ColumnType::U64) => {
                    let total = exact.int_total().ok_or_else(overflow)?;
                    Value::U64(u64::try_from(total).map_err(|_| overflow())?)
                }
                _ => unreachable!("the type of a sum"),
            },
            Accumulator::Decimal { sum, count, scale } => {
                let mantissa = match aggregate.func {
                    AggregateFn::Avg => sum.average(count),
                    _ => sum.total().ok_or_else(overflow)?,
                };
                Value::Decimal(Decimal { mantissa, scale })
            }
        })
    }
}

/// `-0` as `+0` and every NaN as the one NaN (N4).
fn canonical(v: f64) -> f64 {
    if v.is_nan() { f64::NAN } else { v + 0.0 }
}

/// What a value takes in memory, roughly (for the memory budget): one rule with the search through a vector index, which
/// keeps its rows in the same budget (VQ17 of the vectors in queries PRD).
pub(crate) use crate::table::nearest::value_bytes;

/// A test hook, not part of the interface (AC-CU12): cancels a token when this thread's execution has examined a number
/// of rows, or its sort has moved them, so that a test sees where the execution notices it; and tells the rows the sort
/// of this thread's last execution moved, and the most it moved between two checks.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub mod testing {
    use std::cell::{Cell, RefCell};

    use super::CancelToken;

    type At = RefCell<Option<(u64, CancelToken)>>;

    thread_local! {
        static AT: At = const { RefCell::new(None) };
        static SORTED_AT: At = const { RefCell::new(None) };
        /// The row whose examination fails with an error of the store, and the row from which the deadline has passed;
        /// 0 for none.
        static FAIL_AT: Cell<u64> = const { Cell::new(0) };
        static EXPIRE_AT: Cell<u64> = const { Cell::new(0) };
        /// The rows the sort of the last execution moved, those since its last check, and the most between two.
        static SORTED: Cell<u64> = const { Cell::new(0) };
        static UNCHECKED: Cell<u64> = const { Cell::new(0) };
        static LONGEST: Cell<u64> = const { Cell::new(0) };
        /// The steps of the last comparison of a value with a `like` pattern.
        static LIKE_STEPS: Cell<u64> = const { Cell::new(0) };
        /// The distances the searches of the `nearest`s of the last execution computed.
        static NEAREST_DISTANCES: Cell<u64> = const { Cell::new(0) };
    }

    /// The distances that the searches of the `nearest`s of this thread's last execution computed (VQ17 and AC-VQ7 of
    /// the vectors in queries PRD): one for each row that passed its filter, without those of the projections, the
    /// filters and the sort keys.
    pub fn nearest_distances() -> u64 {
        NEAREST_DISTANCES.get()
    }

    /// A `nearest`'s search computed one more distance.
    pub(crate) fn nearest_distance() {
        NEAREST_DISTANCES.set(NEAREST_DISTANCES.get() + 1);
    }

    /// The steps of this thread's last comparison of a value with a `like` pattern (TJ22 and AC-TJ2 of the text and
    /// JSON conditions PRD): each character of the value compared or skipped, and each `%` read.
    pub fn like_steps() -> u64 {
        LIKE_STEPS.get()
    }

    pub(crate) fn note_like_steps(steps: u64) {
        LIKE_STEPS.set(steps);
    }

    /// The rows the sort of this thread's last execution moved.
    pub fn rows_sorted() -> u64 {
        SORTED.get()
    }

    /// The most rows the sort of this thread's last execution moved between two checks of its cancellation and its
    /// deadline (CU16).
    pub fn longest_unchecked_sort() -> u64 {
        LONGEST.get()
    }

    /// Runs `f`, cancelling `token` when an execution of this thread examines its row number `rows`.
    pub fn with_cancel_at<R>(rows: u64, token: CancelToken, f: impl FnOnce() -> R) -> R {
        with(&AT, rows, token, f)
    }

    /// Runs `f`, cancelling `token` when the sort of an execution of this thread moves its row number `rows`.
    pub fn with_cancel_at_sorted<R>(rows: u64, token: CancelToken, f: impl FnOnce() -> R) -> R {
        with(&SORTED_AT, rows, token, f)
    }

    /// Runs `f`, failing an execution of this thread with an input/output error of the store when it examines its row
    /// number `rows` (AC-CF3 of the one-row cursor PRD).
    pub fn with_store_error_at<R>(rows: u64, f: impl FnOnce() -> R) -> R {
        with_cell(&FAIL_AT, rows, f)
    }

    /// Runs `f`, with the deadline of an execution of this thread passed once it has examined its row number `rows`,
    /// whenever the execution checks it next (AC-CF3 of the one-row cursor PRD).
    pub fn with_deadline_at<R>(rows: u64, f: impl FnOnce() -> R) -> R {
        with_cell(&EXPIRE_AT, rows, f)
    }

    fn with_cell<R>(
        hook: &'static std::thread::LocalKey<Cell<u64>>,
        rows: u64,
        f: impl FnOnce() -> R,
    ) -> R {
        hook.set(rows);
        let result = f();
        hook.set(0);
        result
    }

    pub(super) fn store_fails(n: u64) -> bool {
        FAIL_AT.get() == n
    }

    pub(super) fn deadline_passed(n: u64) -> bool {
        let at = EXPIRE_AT.get();
        at != 0 && n >= at
    }

    fn with<R>(
        hook: &'static std::thread::LocalKey<At>,
        rows: u64,
        token: CancelToken,
        f: impl FnOnce() -> R,
    ) -> R {
        hook.with(|at| *at.borrow_mut() = Some((rows, token)));
        let result = f();
        hook.with(|at| *at.borrow_mut() = None);
        result
    }

    fn reached(hook: &'static std::thread::LocalKey<At>, n: u64) {
        hook.with(|at| {
            if let Some((rows, token)) = &*at.borrow()
                && *rows == n
            {
                token.cancel();
            }
        });
    }

    pub(super) fn examined(n: u64) {
        reached(&AT, n);
    }

    /// A new execution: no rows sorted yet.
    pub(super) fn started() -> u64 {
        NEAREST_DISTANCES.set(0);
        SORTED.set(0);
        UNCHECKED.set(0);
        LONGEST.set(0);
        0
    }

    pub(super) fn checked() {
        UNCHECKED.set(0);
    }

    /// The sort moved its rows after `from` up to `to`.
    pub(super) fn sorted(from: u64, to: u64) {
        SORTED.set(to);
        UNCHECKED.set(UNCHECKED.get() + (to - from));
        LONGEST.set(LONGEST.get().max(UNCHECKED.get()));
        SORTED_AT.with(|at| {
            if let Some((rows, token)) = &*at.borrow()
                && (from + 1..=to).contains(rows)
            {
                token.cancel();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Control, ExecutionBudgets, Memory, Patterns};
    use crate::ErrorKind;

    fn with_memory(memory_bytes: u64) -> Control {
        let budgets = ExecutionBudgets {
            memory_bytes,
            spill_bytes: 0,
            rows_examined: None,
            deadline_ms: None,
            max_lookup_points: u64::MAX,
        };
        Control::new(None, budgets, None, Arc::from("/root"))
    }

    /// Codex `code-07#R1` and its review: the list of an execution's `like` patterns is kept in its memory budget by
    /// the room it grows by, before reserving it, and a place in that room costs nothing more.
    #[test]
    fn the_patterns_list_keeps_the_room_it_grows_by_before_reserving_it() {
        let entry = std::mem::size_of::<[u64; 4]>() as u64;
        let mut control = with_memory(u64::MAX);
        let mut held = control.held();
        let mut list: Vec<[u64; 4]> = Vec::new();
        for n in 0..9u64 {
            Patterns::room(&mut list, &mut held, &mut control, "/root").unwrap();
            list.push([n; 4]);
            let room = if n < 4 {
                4
            } else if n < 8 {
                8
            } else {
                16
            };
            assert_eq!(list.capacity() as u64, room, "{n}");
            assert_eq!(control.memory(), room * entry, "{n}");
        }
        // A budget one byte short of the first room fails before reserving anything.
        let mut control = with_memory(4 * entry - 1);
        let mut held = control.held();
        let mut list: Vec<[u64; 4]> = Vec::new();
        let error = Patterns::room(&mut list, &mut held, &mut control, "/root").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
        assert_eq!(list.capacity(), 0);
    }

    /// The count kept before an operator shares it carries over to the shared cell, and what the operator gives back
    /// through it is what the execution then reads.
    #[test]
    fn a_count_kept_before_it_is_shared_carries_over_to_the_shared_cell() {
        let memory = Memory::default();
        memory.cell().set(40);
        let shared = memory.share();
        assert_eq!(shared.get(), 40);
        shared.set(shared.get() + 2);
        assert_eq!(memory.cell().get(), 42);
        memory.cell().set(memory.cell().get() - 42);
        assert_eq!(memory.share().get(), 0);
        assert_eq!(
            memory.own.get(),
            40,
            "the own count is no longer used once shared"
        );
    }
}
