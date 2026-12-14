//! The sort of an execution (CU10, CU16 and CU17 of the single-table queries PRD): rows kept in memory as the source
//! gave them, so that their values still borrow the transaction's pages (AC-CS10 of the queries PRD), with their sort
//! keys encoded as index keys are (so that the order of their bytes is the order of the keys, with their directions,
//! their nulls and the folded form of `ci` text), cut back to the rows a `count` keeps. A row's cost is measured and
//! admitted before anything is allocated for it (CS8). Past the execution's memory budget, a store on disk spills
//! sorted runs of the projected values to files of its own in `krummi.sort` and merges them at the end, counting them
//! against the spill budget; a temporary store, which cannot spill, fails with limit exceeded. Dropping the sort, or
//! the rows out of it, removes its files. Ordering the rows in memory is a unit of work of [`Control`] for each row it
//! moves, so that it notices the cancellation and the deadline as it goes (CU16).

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use krummi_pager::{SortFiles, SortReader, SortRun, SortWriter};

use crate::Result;
use crate::table::Collation;
use crate::table::key::KeyColumn;
use crate::table::nearest::{PassingKeys, Step};
use crate::table::value::Value;

use super::cursor::SortedRows;
use super::exec::{Columns, Control, Held, RawRow, StoredBytes, value_bytes};
use super::limits::{ExecutionBudgets, exceeded, names};
use super::spill::{decode_row, encode_row};

/// Where an execution may spill (CU17): the folder of a store that is not temporary.
#[derive(Debug, Clone)]
pub(crate) struct SpillPlace {
    pub folder: PathBuf,
}

/// The bytes a kept row costs beyond its key and values: its vectors' headers.
const ROW_OVERHEAD: usize = 64;
/// The bytes of a kept row's slot in the scratch buffer that ordering the rows takes ([`sort_kept`]): counted in the
/// row's cost, so that the buffer is admitted with the rows and the decisions to spill or fail account for it.
const SCRATCH_SLOT: usize = std::mem::size_of::<Kept<'static>>();
/// The most runs a merge reads at once; more are merged in passes.
const MERGE_WAYS: usize = 64;
/// The bytes of the buffer of each file a merge reads, for the ways that fit in the memory budget.
const FILE_BUFFER: u64 = 64 << 10;
/// The fewest runs a merge reads at once: below it a small budget would rewrite its rows in many passes. Their
/// buffers, like the files', stay out of the memory budget (what counts as an execution's memory is the
/// implementation's, CS8), so a merge may hold up to this many of them beyond a tiny budget.
const MIN_MERGE_WAYS: usize = 8;
const _: () = assert!(MIN_MERGE_WAYS <= MERGE_WAYS);
/// The fraction of the memory budget, and the most bytes, that a sort's own rows must reach before the memory of the
/// whole execution makes it spill: a run smaller than that would not be worth its file.
const RUN_FRACTION: u64 = 4;
const RUN_FLOOR_CAP: u64 = 1 << 20;
/// The rows that ordering the rows in memory sorts at once, in place, before it merges them one row at a time: no more
/// than the units of work between two checks of the cancellation and the deadline (CU16).
const SORT_RUN: usize = 1_024;

/// A row a sort keeps in memory: its encoded sort key, the row as the source gave it, and what it costs.
struct Kept<'t> {
    key: Vec<u8>,
    row: RawRow<'t>,
    cost: usize,
}

/// An empty row, which allocates nothing: what a slot of the scratch buffer holds before and after a merge moves a row
/// through it.
impl Default for Kept<'_> {
    fn default() -> Self {
        Kept {
            key: Vec::new(),
            row: RawRow::Owned(Vec::new(), Vec::new()),
            cost: 0,
        }
    }
}

/// The rows a sort kept in memory, in order, with the memory reserved for them when they own it: given back when they
/// are dropped.
struct HeldRows<'t> {
    rows: std::vec::IntoIter<Kept<'t>>,
    _held: Option<Held>,
}

impl<'t> Iterator for HeldRows<'t> {
    type Item = Result<RawRow<'t>>;

    fn next(&mut self) -> Option<Self::Item> {
        self.rows.next().map(|kept| Ok(kept.row))
    }
}

/// A sort of the rows of an execution.
pub(crate) struct Sorter<'t> {
    keys: Vec<(usize, KeyColumn)>,
    /// The schema positions of the projected columns: the values a spilled row holds, and where they are read back.
    project: Arc<[usize]>,
    /// The rows that the query keeps from the front, `offset + count`, or `u64::MAX`.
    keep: u64,
    budgets: ExecutionBudgets,
    spill: Option<SpillPlace>,
    path: Box<str>,
    rows: Vec<Kept<'t>>,
    memory: usize,
    files: Option<SortFiles<'static>>,
    runs: Vec<SortRun>,
    /// The bytes written to disk against its spill budget: its own, or those of every sort of its operator when they
    /// share it ([`sharing_spill`](Self::sharing_spill)).
    spilled: Rc<Cell<u64>>,
    /// Whether it gives one row of each key, as a `nearest` does with the rows of a primary key that its input gives
    /// more than once (VQ8): their keys end with the primary key, so the rows with the same key are the same row.
    distinct: bool,
    /// The rows of the largest run it wrote, which a distinct sort wrote without equal keys.
    largest_run: u64,
    /// The greatest key a row may have to be among the first `keep`, once `keep` rows were kept with keys no greater
    /// (cut back in memory or written to a run): a row with a greater key, or an equal one in a distinct sort, is left
    /// out before it is measured or admitted, so that a top-k admits and charges only the rows that may stay (RR14).
    bound: Option<Vec<u8>>,
    /// The key of the row being pushed, encoded in place of the previous one's.
    scratch: Vec<u8>,
}

impl<'t> Sorter<'t> {
    pub(crate) fn new(
        keys: Vec<(usize, KeyColumn)>,
        project: Arc<[usize]>,
        keep: u64,
        budgets: ExecutionBudgets,
        spill: Option<SpillPlace>,
        path: Box<str>,
    ) -> Sorter<'t> {
        Sorter {
            keys,
            project,
            keep,
            budgets,
            spill,
            path,
            rows: Vec::new(),
            memory: 0,
            files: None,
            runs: Vec::new(),
            spilled: Rc::default(),
            distinct: false,
            largest_run: 0,
            bound: None,
            scratch: Vec::new(),
        }
    }

    /// The sort, giving one row of each key.
    pub(crate) fn distinct(mut self) -> Sorter<'t> {
        self.distinct = true;
        self
    }

    /// Adds a row that passed the filter.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        row: RawRow<'t>,
        control: &mut Control,
    ) -> Result<()> {
        self.push_from(columns, &mut { row }, control)
    }

    /// Adds the row in `slot`, which passed the filter, taking it out of the slot only when the sort keeps it: a row
    /// left out stays there, so that the source reads the next row into its place without building another.
    pub(crate) fn push_from(
        &mut self,
        columns: &Columns,
        slot: &mut RawRow<'t>,
        control: &mut Control,
    ) -> Result<()> {
        self.push_with(columns, slot, None, None, control)
    }

    /// Adds `row` as [`push`](Self::push) does, beside `other`, another sort of the same operator, which spills to make
    /// room for it when it would not fit otherwise (see [`Beside`]).
    pub(crate) fn push_beside(
        &mut self,
        columns: &Columns,
        row: RawRow<'t>,
        other: Beside<'_, '_>,
        control: &mut Control,
    ) -> Result<()> {
        self.push_with(columns, &mut { row }, None, other, control)
    }

    /// Adds the row in `slot` as [`push_from`](Self::push_from) does, whose first key has the value `lead`, which the
    /// caller already computed, as a `nearest` does with its distance: its key reads it in place of computing it again.
    /// It is pushed beside `other` when given (see [`Beside`]).
    pub(crate) fn push_lead(
        &mut self,
        columns: &Columns,
        slot: &mut RawRow<'t>,
        lead: &Value<'_>,
        other: Beside<'_, '_>,
        control: &mut Control,
    ) -> Result<()> {
        self.push_with(columns, slot, Some(lead), other, control)
    }

    /// Whether the row in `slot`, whose first key is `lead` when given, is known to fall past the first `keep` rows by its
    /// first key alone, which is encoded into the scratch buffer when it is of a type of a few bytes: greater than the
    /// first key of [`bound`](Self::bound). The keys of index keys are encoded each with a form no other value's form
    /// starts with, so the bound's bytes up to the length of that encoding decide it; an equal first key does not.
    fn past_bound(
        &mut self,
        columns: &Columns,
        slot: &RawRow<'t>,
        lead: Option<&Value<'_>>,
    ) -> bool {
        let (Some(bound), Some((at, column))) = (&self.bound, self.keys.first()) else {
            return false;
        };
        let value = match lead {
            Some(lead) => lead.reborrow(),
            None => columns.held(slot, *at),
        };
        // Only values of a few bytes, which encode without folding and without allocating in proportion to the row.
        if matches!(
            value,
            Value::String(_) | Value::Bytes(_) | Value::Json(_) | Value::Vector(_)
        ) {
            return false;
        }
        self.scratch.clear();
        column
            .encode(&value, &mut self.scratch)
            .expect("a value of its column");
        let prefix = &bound[..self.scratch.len().min(bound.len())];
        self.scratch.as_slice() > prefix
    }

    fn push_with(
        &mut self,
        columns: &Columns,
        slot: &mut RawRow<'t>,
        lead: Option<&Value<'_>>,
        other: Beside<'_, '_>,
        control: &mut Control,
    ) -> Result<()> {
        control.tick()?;
        if self.keep == 0 || self.past_bound(columns, slot, lead) {
            return Ok(());
        }
        let row = std::mem::replace(slot, RawRow::Vacant);
        let (key_len, bytes) = self.measure(columns, &row, lead, control)?;
        // A sort that can spill does so before its memory, or the execution's, passes the budget (CS8); for the
        // execution's, only once its own rows make a run worth a file, so that other operators' memory does not turn
        // every row into a run.
        let budget = self.budgets.memory_bytes;
        let own = (self.memory + bytes) as u64;
        let total = control.memory().saturating_add(bytes as u64);
        if self.spill.is_some()
            && !self.rows.is_empty()
            && (own > budget || (total > budget && self.memory as u64 >= self.run_floor()))
        {
            self.spill_run(columns, control)?;
        }
        // The other sort of its operator gives back the memory the row does not fit beside, however little it holds.
        if let Some((other, other_columns)) = other
            && other.spill.is_some()
            && !other.rows.is_empty()
            && control.memory().saturating_add(bytes as u64) > budget
        {
            other.spill_run(other_columns, control)?;
        }
        // Admitted before its key is encoded: a row past the budget fails without allocating in proportion to it.
        control.reserve_at(bytes as u64, &self.path)?;
        let mut key = Vec::with_capacity(key_len);
        for (i, (at, column)) in self.keys.iter().enumerate() {
            let value = match lead.filter(|_| i == 0) {
                Some(lead) => lead.reborrow(),
                None => columns.value(&row, *at),
            };
            column
                .encode(&value, &mut key)
                .expect("a value of its column");
        }
        debug_assert_eq!(key.len(), key_len, "the key's measured length");
        self.memory += bytes;
        self.rows.push(Kept {
            key,
            row,
            cost: bytes,
        });
        // A top-k keeps at most twice its rows before cutting them back.
        if let Ok(keep) = usize::try_from(self.keep)
            && keep <= self.rows.len() / 2
        {
            self.cut(keep, control)?;
        }
        Ok(())
    }

    /// The length of `row`'s sort key, and what the row costs kept: [`ROW_OVERHEAD`], [`SCRATCH_SLOT`], its key, its
    /// projected values as if they were copies, and the stored bytes a copied row keeps ([`StoredBytes`]); measured
    /// without allocating for them. Only a `ci` or `ci_ai` text
    /// key is folded to measure it, and one longer than the memory budget fails first, since its folded copy would
    /// take more.
    fn measure(
        &self,
        columns: &Columns,
        row: &RawRow<'_>,
        lead: Option<&Value<'_>>,
        control: &Control,
    ) -> Result<(usize, usize)> {
        let mut key_len = 0;
        for (i, (at, column)) in self.keys.iter().enumerate() {
            let value = match lead.filter(|_| i == 0) {
                Some(lead) => lead.reborrow(),
                None => columns.held(row, *at),
            };
            if let Value::String(text) = &value
                && column.collation != Collation::Binary
                && text.len() as u64 > self.budgets.memory_bytes
            {
                control.check()?;
                return Err(exceeded(
                    names::MEMORY_BYTES,
                    self.budgets.memory_bytes,
                    Some(&self.path),
                ));
            }
            key_len += column.element_len(&value);
        }
        let values: usize = self
            .project
            .iter()
            .map(|&at| value_bytes(&columns.held(row, at)))
            .sum();
        let stored: usize = match row {
            RawRow::Owned(_, stored) => (stored.iter())
                .map(|(_, bytes)| std::mem::size_of::<(usize, Box<[u8]>)>() + bytes.len())
                .sum(),
            _ => 0,
        };
        Ok((
            key_len,
            ROW_OVERHEAD + SCRATCH_SLOT + key_len + values + stored,
        ))
    }

    /// Sorts the rows and keeps the first `keep`, one of each key when it is distinct, giving back the memory of those it
    /// drops: every cut, also the last one before the rows are given, so that no dropped row stays counted.
    fn cut(&mut self, keep: usize, control: &mut Control) -> Result<()> {
        sort_kept(&mut self.rows, control)?;
        if self.distinct {
            self.rows.dedup_by(|a, b| a.key == b.key);
        }
        self.rows.truncate(keep);
        // The first `keep` rows of the sort have keys no greater than the last of these, when they are that many.
        if let Some(last) = self.rows.last()
            && self.rows.len() as u64 == self.keep
            && self.bound.as_ref().is_none_or(|bound| last.key < *bound)
        {
            let mut bound = self.bound.take().unwrap_or_default();
            bound.clear();
            krummi_tx::try_reserve(&mut bound, last.key.len())?;
            bound.extend_from_slice(&last.key);
            self.bound = Some(bound);
        }
        let before = self.memory;
        self.memory = self.rows.iter().map(|kept| kept.cost).sum();
        control.release_at((before - self.memory) as u64, &self.path);
        Ok(())
    }

    /// Counts `bytes` more written to disk: past the spill budget fails.
    fn count_spilled(&mut self, bytes: u64, control: &mut Control) -> Result<()> {
        count_spilled(
            &self.spilled,
            self.budgets.spill_bytes,
            bytes,
            &self.path,
            control,
        )
    }

    /// Writes the rows in memory, sorted, as a run, and gives their memory back.
    fn spill_run(&mut self, columns: &Columns, control: &mut Control) -> Result<()> {
        let path = self.path.clone();
        self.write_run(columns, control).map_err(|e| at(&path, e))
    }

    fn write_run(&mut self, columns: &Columns, control: &mut Control) -> Result<()> {
        let keep = usize::try_from(self.keep).unwrap_or(usize::MAX);
        self.cut(keep.min(self.rows.len()), control)?;
        let folder = self
            .spill
            .as_ref()
            .expect("a place to spill")
            .folder
            .clone();
        let files = self
            .files
            .get_or_insert_with(|| SortFiles::for_query(&folder));
        let mut writer = files.create()?;
        let mut payload = Vec::new();
        let rows = std::mem::take(&mut self.rows);
        self.largest_run = self.largest_run.max(rows.len() as u64);
        for kept in &rows {
            // The projected values, copied only into the run's file.
            let values: Vec<Value<'_>> = self
                .project
                .iter()
                .map(|&at| columns.value(&kept.row, at))
                .collect();
            payload.clear();
            let stored = |i: usize| columns.stored_bytes(&kept.row, self.project[i]);
            encode_row(&values, stored, &mut payload);
            let written = write_record(&mut writer, &kept.key, &payload)?;
            self.count_spilled(written, control)?;
        }
        self.runs.push(writer.finish()?);
        control.release_at(self.memory as u64, &self.path);
        self.memory = 0;
        Ok(())
    }

    /// The rows in order: those kept in memory as the source gave them, or, after a spill, each with its projected
    /// values at their columns' positions. The memory reserved for the rows kept in memory is theirs: dropping them
    /// gives it back, so that an operator that drops a finished input does not keep counting it.
    pub(crate) fn finish(self, columns: &Columns, control: &mut Control) -> Result<SortedRows<'t>> {
        let path = self.path.clone();
        (self.merge(columns, control, true))
            .map(|(rows, _)| rows)
            .map_err(|e| at(&path, e))
    }

    /// The rows as [`finish`](Self::finish) gives them, without the memory still reserved for them, which the caller
    /// gives back: that of the rows kept in memory, none after a spill.
    pub(crate) fn finish_held(
        self,
        columns: &Columns,
        control: &mut Control,
    ) -> Result<(SortedRows<'t>, u64)> {
        let path = self.path.clone();
        self.merge(columns, control, false)
            .map_err(|e| at(&path, e))
    }

    /// The rows in order and the memory still reserved for the rows kept in memory: none when the rows `own` it.
    fn merge(
        mut self,
        columns: &Columns,
        control: &mut Control,
        own: bool,
    ) -> Result<(SortedRows<'t>, u64)> {
        control.check()?;
        let keep = usize::try_from(self.keep).unwrap_or(usize::MAX);
        if self.runs.is_empty() {
            self.cut(keep.min(self.rows.len()), control)?;
            let held = self.memory as u64;
            let (owned, held) = match own {
                true => (Some(control.holding(held)), 0),
                false => (None, held),
            };
            let rows = HeldRows {
                rows: self.rows.into_iter(),
                _held: owned,
            };
            return Ok((Box::new(rows), held));
        }
        let (files, runs) = self.spilled_runs(columns, control)?;
        let merge = Merge::new(&files, &runs, self.distinct)?;
        let width = self.project.iter().max().map_or(0, |&at| at + 1);
        let rows = MergedRows {
            merge,
            _files: files,
            left: self.keep,
            path: self.path.clone(),
            project: Arc::clone(&self.project),
            width,
        };
        Ok((
            Box::new(rows.map(|row| row.map(|(values, kept)| RawRow::Owned(values, kept)))),
            0,
        ))
    }
}

impl<'t> Sorter<'t> {
    /// Writes the rows still in memory as a run, then merges the runs of a sort that spilled until one merge can read
    /// them all: the files of the runs and the runs left.
    fn spilled_runs(
        &mut self,
        columns: &Columns,
        control: &mut Control,
    ) -> Result<(SortFiles<'static>, Vec<SortRun>)> {
        if !self.rows.is_empty() {
            self.spill_run(columns, control)?;
        }
        // The files a merge reads at once: as many buffers as fit in the memory budget, at least MIN_MERGE_WAYS.
        let ways = usize::try_from(self.budgets.memory_bytes / (2 * FILE_BUFFER))
            .unwrap_or(MERGE_WAYS)
            .clamp(MIN_MERGE_WAYS, MERGE_WAYS);
        let mut files = self.files.take().expect("files of the runs");
        let mut runs = std::mem::take(&mut self.runs);
        // Merges of at most `ways` runs until one merge reads them all.
        while runs.len() > ways {
            let group: Vec<SortRun> = runs.drain(..ways).collect();
            let mut merged = Merge::new(&files, &group, self.distinct)?;
            let mut writer = files.create()?;
            let mut n = 0u64;
            while n < self.keep {
                let Some((key, payload, _)) = merged.next_record()? else {
                    break;
                };
                n += 1;
                let written = write_record(&mut writer, &key, &payload)?;
                self.count_spilled(written, control)?;
            }
            drop(merged);
            for run in group {
                files.remove(run);
            }
            runs.push(writer.finish()?);
        }
        Ok((files, runs))
    }

    /// The distinct sort keys of the rows of a distinct sort, ascending, held where its rows were: in memory, or in its
    /// files after it spilled (see [`SortedKeys`]). Its failures are at its path.
    pub(crate) fn finish_keys(
        self,
        columns: &Columns,
        control: &mut Control,
    ) -> Result<SortedKeys> {
        debug_assert!(self.distinct, "the keys of a distinct sort");
        let path = self.path.clone();
        self.keys(columns, control).map_err(|e| at(&path, e))
    }

    fn keys(mut self, columns: &Columns, control: &mut Control) -> Result<SortedKeys> {
        control.check()?;
        if self.runs.is_empty() {
            self.cut(self.rows.len(), control)?;
            let mut keys: Vec<Vec<u8>> = Vec::new();
            krummi_tx::try_reserve(&mut keys, self.rows.len())?;
            keys.extend(self.rows.drain(..).map(|kept| kept.key));
            // The keys keep only the memory they take, less than their rows had: the rest is given back, so that what
            // reads them, such as the exact search a `nearest` falls back to, has room to spill (VQ17, CS8).
            let taken = keys.capacity() * std::mem::size_of::<Vec<u8>>()
                + keys.iter().map(Vec::capacity).sum::<usize>();
            let taken = taken.min(self.memory);
            control.release_at((self.memory - taken) as u64, &self.path);
            let held = control.holding(taken as u64);
            return Ok(SortedKeys {
                count: keys.len() as u64,
                held: Keys::Memory { keys, _held: held },
                path: self.path,
                spill: self.spill,
                spilled: self.spilled,
                spill_bytes: self.budgets.spill_bytes,
            });
        }
        let (files, runs) = self.spilled_runs(columns, control)?;
        let mut merge = Merge::new(&files, &runs, true)?;
        let mut count = 0u64;
        while merge.next_record()?.is_some() {
            count += 1;
            control.tick()?;
        }
        Ok(SortedKeys {
            count,
            held: Keys::Files { files, runs },
            path: self.path,
            spill: self.spill,
            spilled: self.spilled,
            spill_bytes: self.budgets.spill_bytes,
        })
    }

    /// At least how many distinct keys a distinct sort holds (RR14): its rows in memory, sorted and without equal keys
    /// now, which gives back the memory of those it drops; or the rows of the largest run it spilled, if more. Its
    /// failures are at its path.
    pub(crate) fn distinct_at_least(&mut self, control: &mut Control) -> Result<u64> {
        debug_assert!(self.distinct, "the keys of a distinct sort");
        let path = self.path.clone();
        (self.cut(self.rows.len(), control)).map_err(|e| at(&path, e))?;
        Ok((self.rows.len() as u64).max(self.largest_run))
    }

    /// Drops the sort, giving back the memory of its rows; dropping it removes its files. What it wrote stays counted
    /// against the spill budget it shares, if it shares one.
    pub(crate) fn discard(self, control: &mut Control) {
        control.release_at(self.memory as u64, &self.path);
    }

    /// The sort, sharing `other`'s spill budget: the sorts of one operator, such as those of a `nearest` (the keys of
    /// the rows that pass, its exact search and the one it falls back to), never write more than the spill budget
    /// together, even while they spill at the same time (VQ17, CS8).
    pub(crate) fn sharing_spill(mut self, other: &Sorter<'_>) -> Sorter<'t> {
        self.spilled = Rc::clone(&other.spilled);
        self
    }

    /// The rows its memory must hold before the execution's memory, and not its own, makes it spill them: a run worth a
    /// file.
    fn run_floor(&self) -> u64 {
        (self.budgets.memory_bytes / RUN_FRACTION).min(RUN_FLOOR_CAP)
    }
}

/// Another sort of the same operator as the one a row is pushed to, with what reads its rows: when the row would not fit
/// in the memory beside the other sort's rows, and its own sort could not spill to make room, the other sort spills them,
/// however few they are, before the row fails for memory (CS8). A `nearest` with an index keeps two such sorts at once,
/// the keys of the rows that pass and its exact search (VQ17).
pub(crate) type Beside<'a, 't> = Option<(&'a mut Sorter<'t>, &'a Columns)>;

/// Counts `bytes` written to disk at `path` against the spill budget `limit` of the count `spilled`: past it, the
/// execution fails with limit exceeded on `spill_bytes`.
fn count_spilled(
    spilled: &Cell<u64>,
    limit: u64,
    bytes: u64,
    path: &str,
    control: &mut Control,
) -> Result<()> {
    let total = spilled.get().saturating_add(bytes);
    spilled.set(total);
    control.spilled(bytes, path);
    if total > limit {
        control.check()?;
        return Err(exceeded(names::SPILL_BYTES, limit, Some(path)));
    }
    control.tick()
}

/// The distinct keys of a distinct sort, ascending (see [`Sorter::finish_keys`]): the set of encoded primary keys that a
/// `nearest` through a vector index searches among (VQ6, VQ17 of the vectors in queries PRD). Their memory, or their
/// files, are theirs until they are dropped. A scan of the files reads them all again; their failures are at the
/// sort's path.
pub(crate) struct SortedKeys {
    count: u64,
    held: Keys,
    path: Box<str>,
    /// Where its sort could spill, and the spill budget it counted against: where the keys held in memory are written
    /// when they must give their memory back ([`spill`](Self::spill)).
    spill: Option<SpillPlace>,
    spilled: Rc<Cell<u64>>,
    spill_bytes: u64,
}

enum Keys {
    Memory {
        keys: Vec<Vec<u8>>,
        _held: Held,
    },
    Files {
        files: SortFiles<'static>,
        runs: Vec<SortRun>,
    },
}

impl SortedKeys {
    /// A merge of the files of the keys from the first.
    fn merge(&self, files: &SortFiles<'static>, runs: &[SortRun]) -> Result<Merge> {
        Merge::new(files, runs, true).map_err(|e| at(&self.path, e))
    }

    /// The next key of `merge`.
    fn next(&self, merge: &mut Merge) -> Result<Option<Vec<u8>>> {
        (merge.next_record())
            .map(|record| record.map(|(key, ..)| key))
            .map_err(|e| at(&self.path, e))
    }
}

impl SortedKeys {
    /// How many there are.
    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// Writes the keys held in memory to a file, where their sort could spill, giving their memory back: what reads
    /// them, such as the exact search a `nearest` falls back to, then has the memory they held (VQ17, CS8). What it
    /// writes counts against their sort's spill budget.
    pub(crate) fn spill(&mut self, control: &mut Control) -> Result<()> {
        let path = self.path.clone();
        self.write(control).map_err(|e| at(&path, e))
    }

    fn write(&mut self, control: &mut Control) -> Result<()> {
        let (Keys::Memory { keys, .. }, Some(spill)) = (&self.held, &self.spill) else {
            return Ok(());
        };
        let mut files = SortFiles::for_query(&spill.folder);
        let mut writer = files.create()?;
        let mut payload = Vec::new();
        encode_row(&[], |_| None, &mut payload);
        for key in keys {
            let written = write_record(&mut writer, key, &payload)?;
            count_spilled(
                &self.spilled,
                self.spill_bytes,
                written,
                &self.path,
                control,
            )?;
        }
        let runs = vec![writer.finish()?];
        // The keys in memory are dropped, and their memory with them.
        self.held = Keys::Files { files, runs };
        Ok(())
    }
}

impl PassingKeys for SortedKeys {
    fn each(&self, visit: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        match &self.held {
            Keys::Memory { keys, .. } => keys.iter().try_for_each(|key| visit(key)),
            Keys::Files { files, runs } => {
                let mut merge = self.merge(files, runs)?;
                while let Some(key) = self.next(&mut merge)? {
                    visit(&key)?;
                }
                Ok(())
            }
        }
    }

    fn contains(
        &self,
        keys: &[&[u8]],
        out: &mut Vec<bool>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<()> {
        out.clear();
        krummi_tx::try_reserve(out, keys.len())?;
        match &self.held {
            Keys::Memory { keys: held, .. } => out.extend(
                (keys.iter()).map(|key| held.binary_search_by(|k| k.as_slice().cmp(key)).is_ok()),
            ),
            // One pass over the files, both ascending, up to the last of `keys`: each key read is a unit of work, which
            // the execution checks (RR10).
            Keys::Files { files, runs } => {
                let mut merge = self.merge(files, runs)?;
                let mut head = self.next(&mut merge)?;
                for key in keys {
                    while head.as_deref().is_some_and(|h| h < *key) {
                        on_step(Step::Key)?;
                        head = self.next(&mut merge)?;
                    }
                    out.push(head.as_deref() == Some(*key));
                }
            }
        }
        Ok(())
    }
}

/// Adds the row in `slot` to the search of a `nearest` (VQ5, VQ8 of the vectors in queries PRD), as
/// [`Sorter::push_from`] does, whose first key is the distance at the position `distance`: computed once, and the row
/// left out when it is null, since a row without a distance is never a neighbour. It is pushed beside `other` when given
/// (see [`Beside`]).
pub(crate) fn push_nearest<'t>(
    sorter: &mut Sorter<'t>,
    columns: &Columns,
    slot: &mut RawRow<'t>,
    distance: usize,
    other: Beside<'_, '_>,
    control: &mut Control,
) -> Result<()> {
    let value = columns.value(slot, distance).into_owned();
    #[cfg(feature = "test-hooks")]
    super::exec::testing::nearest_distance();
    match value {
        Value::Null => Ok(()),
        value => sorter.push_lead(columns, slot, &value, other, control),
    }
}

/// Sorts `rows` by their keys in place: runs of [`SORT_RUN`] rows sorted where they are, then merged bottom-up back and
/// forth between the rows and one scratch buffer of their length, whose slots the rows' costs already hold
/// ([`SCRATCH_SLOT`]). Each row a step moves is a unit of work, so that ordering them notices the cancellation and the
/// deadline as it goes, within [`SORT_RUN`] rows (CU16): a run's rows count once it is sorted, with a check before it
/// when they would pass the next periodic one.
fn sort_kept(rows: &mut Vec<Kept<'_>>, control: &mut Control) -> Result<()> {
    for run in rows.chunks_mut(SORT_RUN) {
        let moved = run.len() as u32;
        control.ahead(moved)?;
        run.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        control.sorted(moved)?;
    }
    let len = rows.len();
    if len <= SORT_RUN {
        return Ok(());
    }
    let mut scratch = Vec::with_capacity(len);
    scratch.resize_with(len, Kept::default);
    let mut in_rows = true;
    let mut width = SORT_RUN;
    while width < len {
        let (from, to) = if in_rows {
            (&mut rows[..], &mut scratch[..])
        } else {
            (&mut scratch[..], &mut rows[..])
        };
        for start in (0..len).step_by(2 * width) {
            let mid = (start + width).min(len);
            let end = (start + 2 * width).min(len);
            merge_kept(
                &mut from[start..end],
                mid - start,
                &mut to[start..end],
                control,
            )?;
        }
        in_rows = !in_rows;
        width *= 2;
    }
    if !in_rows {
        std::mem::swap(rows, &mut scratch);
    }
    Ok(())
}

/// Moves the sorted runs `from[..mid]` and `from[mid..]` into `to`, merged, leaving empty rows behind.
fn merge_kept<'t>(
    from: &mut [Kept<'t>],
    mid: usize,
    to: &mut [Kept<'t>],
    control: &mut Control,
) -> Result<()> {
    let (left, right) = from.split_at_mut(mid);
    let (mut i, mut j) = (0, 0);
    for slot in to.iter_mut() {
        control.sorted(1)?;
        let next = if j < right.len() && (i == left.len() || right[j].key < left[i].key) {
            j += 1;
            &mut right[j - 1]
        } else {
            i += 1;
            &mut left[i - 1]
        };
        *slot = std::mem::take(next);
    }
    Ok(())
}

/// A failure of a sort's files, at the sort's path (CU19): of its class, and its execution's only. A query error
/// already has its place.
fn at(path: &str, error: crate::Error) -> crate::Error {
    match error {
        crate::Error::Query(_) => error,
        error => krummi_pager::QueryError::engine(error, Some(path.into())).into(),
    }
}

/// The bytes of the length of a record and of the length of its key.
const LENGTH: usize = 4;

/// Writes one record of a run: its length, then its key's length, its key and its payload. Returns the bytes written.
fn write_record(writer: &mut SortWriter<'_>, key: &[u8], payload: &[u8]) -> Result<u64> {
    let len = LENGTH + key.len() + payload.len();
    writer.write(&(len as u32).to_le_bytes())?;
    writer.write(&(key.len() as u32).to_le_bytes())?;
    writer.write(key)?;
    writer.write(payload)?;
    Ok((LENGTH + len) as u64)
}

/// Reads the next record of a run, as [`write_record`] wrote it: its key and its payload, or `None` at the run's end.
fn read_record(reader: &mut SortReader) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut len = [0u8; LENGTH];
    if !reader.read(&mut len)? {
        return Ok(None);
    }
    let len = u64::from(u32::from_le_bytes(len));
    if len < LENGTH as u64 || len > reader.left() {
        return Err(reader.malformed());
    }
    let mut record = vec![0u8; len as usize];
    reader.read_rest(&mut record)?;
    let key_len = u32::from_le_bytes(record[..LENGTH].try_into().expect("4 bytes")) as usize;
    if LENGTH + key_len > record.len() {
        return Err(reader.malformed());
    }
    let payload = record.split_off(LENGTH + key_len);
    let key = record.split_off(LENGTH);
    Ok(Some((key, payload)))
}

/// A record out of a merge: its key, its payload and its run.
type Record = (Vec<u8>, Vec<u8>, usize);

/// A record at the head of a run: its key, the run, and its payload.
type Head = Reverse<(Vec<u8>, usize, Vec<u8>)>;

/// A merge of sorted runs: the next record is the smallest head; when `distinct`, the first of the records with its
/// key, those after it skipped.
struct Merge {
    readers: Vec<SortReader>,
    heads: BinaryHeap<Head>,
    distinct: bool,
    /// The key of the last record given, when `distinct`.
    last: Option<Vec<u8>>,
}

impl Merge {
    fn new(files: &SortFiles<'_>, runs: &[SortRun], distinct: bool) -> Result<Merge> {
        let mut merge = Merge {
            readers: Vec::with_capacity(runs.len()),
            heads: BinaryHeap::new(),
            distinct,
            last: None,
        };
        for run in runs {
            merge.readers.push(files.open(run)?);
            let at = merge.readers.len() - 1;
            merge.advance(at)?;
        }
        Ok(merge)
    }

    /// Reads the next record of run `at` into the heads.
    fn advance(&mut self, at: usize) -> Result<()> {
        if let Some((key, payload)) = read_record(&mut self.readers[at])? {
            self.heads.push(Reverse((key, at, payload)));
        }
        Ok(())
    }

    /// The next record in key order: its key, its payload and its run.
    fn next_record(&mut self) -> Result<Option<Record>> {
        loop {
            let Some(Reverse((key, at, payload))) = self.heads.pop() else {
                return Ok(None);
            };
            self.advance(at)?;
            if self.distinct {
                if self.last.as_ref() == Some(&key) {
                    continue;
                }
                self.last = Some(key.clone());
            }
            return Ok(Some((key, payload, at)));
        }
    }
}

/// The rows out of a merge, decoded, up to the rows the query keeps, each projected value at its column's position
/// and null at the others; it owns the sort's files until it is dropped.
struct MergedRows {
    merge: Merge,
    _files: SortFiles<'static>,
    left: u64,
    path: Box<str>,
    /// The schema positions of the values of a record.
    project: Arc<[usize]>,
    /// The positions of a row: one past the last projected.
    width: usize,
}

impl Iterator for MergedRows {
    type Item = Result<(Vec<Value<'static>>, StoredBytes)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        let row = match self.merge.next_record() {
            Ok(Some((_, payload, run))) => decode_row(&payload)
                .filter(|(values, _)| values.len() == self.project.len())
                .map(|(values, mut kept)| {
                    let mut row = vec![Value::Null; self.width];
                    for (&at, value) in self.project.iter().zip(values) {
                        row[at] = value;
                    }
                    for (at, _) in &mut kept {
                        *at = self.project[*at];
                    }
                    (row, kept)
                })
                .ok_or_else(|| self.merge.readers[run].malformed()),
            Ok(None) => {
                self.left = 0;
                return None;
            }
            Err(error) => Err(error),
        };
        if row.is_err() {
            self.left = 0;
        }
        Some(row.map_err(|e| at(&self.path, e)))
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::query::exec::OWNED;

    /// Codex `2026-12-14-code` R2 and its RDD review: a copied row that keeps the stored bytes of a cosine vector, with
    /// its stored norm, costs them in the sort's memory, besides its values.
    #[test]
    fn a_copied_row_costs_the_stored_bytes_it_keeps() {
        let budgets = ExecutionBudgets {
            memory_bytes: u64::MAX,
            spill_bytes: 0,
            rows_examined: None,
            deadline_ms: None,
            max_lookup_points: u64::MAX,
        };
        let control = Control::new(None, budgets, None, Arc::from("/root"));
        let sorter = Sorter::new(
            Vec::new(),
            Arc::from([0]),
            u64::MAX,
            budgets,
            None,
            "/root".into(),
        );
        let vector = Value::Vector(Cow::Owned(vec![1; 8]));
        let bare = RawRow::Owned(vec![vector.clone()], Vec::new());
        let kept = RawRow::Owned(vec![vector], vec![(0, vec![1; 16].into_boxed_slice())]);
        let (_, bare) = sorter.measure(&OWNED, &bare, None, &control).unwrap();
        let (_, kept) = sorter.measure(&OWNED, &kept, None, &control).unwrap();
        assert_eq!(kept - bare, std::mem::size_of::<(usize, Box<[u8]>)>() + 16);
    }
}
