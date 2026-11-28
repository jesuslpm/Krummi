//! The sort of an execution (CU10, CU16 and CU17 of the single-table queries PRD): rows kept in memory, as their sort
//! keys encoded as index keys are (so that the order of their bytes is the order of the keys, with their directions,
//! their nulls and the folded form of `ci` text), cut back to the rows a `count` keeps. Past the execution's memory
//! budget, a store on disk spills sorted runs to files of its own in `krummi.sort` and merges them at the end, counting
//! them against the spill budget; a temporary store, which cannot spill, fails with limit exceeded. Dropping the sort,
//! or the rows out of it, removes its files.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::PathBuf;

use krummi_pager::{SortFiles, SortReader, SortRun, SortWriter};

use crate::Result;
use crate::table::key::KeyColumn;
use crate::table::value::Value;

use super::cursor::SortedRows;
use super::exec::{Columns, Control, RawRow, value_bytes};
use super::limits::{ExecutionBudgets, exceeded, names};
use super::spill::{decode_row, encode_row};

/// Where an execution may spill (CU17): the folder of a store that is not temporary.
#[derive(Debug, Clone)]
pub(crate) struct SpillPlace {
    pub folder: PathBuf,
}

/// The bytes a kept row costs beyond its key and values: its vectors' headers.
const ROW_OVERHEAD: usize = 64;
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

/// A sort of the rows of an execution.
pub(crate) struct Sorter {
    keys: Vec<(usize, KeyColumn)>,
    project: Vec<usize>,
    /// The rows that the query keeps from the front, `offset + count`, or `u64::MAX`.
    keep: u64,
    budgets: ExecutionBudgets,
    spill: Option<SpillPlace>,
    path: Box<str>,
    rows: Vec<(Vec<u8>, Vec<Value<'static>>)>,
    memory: usize,
    files: Option<SortFiles<'static>>,
    runs: Vec<SortRun>,
    spilled: u64,
}

impl Sorter {
    pub(crate) fn new(
        keys: Vec<(usize, KeyColumn)>,
        project: Vec<usize>,
        keep: u64,
        budgets: ExecutionBudgets,
        spill: Option<SpillPlace>,
        path: Box<str>,
    ) -> Sorter {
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
            spilled: 0,
        }
    }

    /// Adds a row that passed the filter.
    pub(crate) fn push(
        &mut self,
        columns: &Columns,
        row: &RawRow<'_>,
        control: &mut Control,
    ) -> Result<()> {
        control.tick()?;
        if self.keep == 0 {
            return Ok(());
        }
        let mut key = Vec::new();
        for (at, column) in &self.keys {
            column
                .encode(&columns.value(row, *at), &mut key)
                .expect("a value of its column");
        }
        let values: Vec<Value<'static>> = self
            .project
            .iter()
            .map(|&at| columns.value(row, at).into_owned())
            .collect();
        let bytes = cost(&key, &values);
        // A sort that can spill does so before its memory, or the execution's, passes the budget (CS8); for the
        // execution's, only once its own rows make a run worth a file, so that other operators' memory does not turn
        // every row into a run.
        let budget = self.budgets.memory_bytes;
        let own = (self.memory + bytes) as u64;
        let total = control.memory().saturating_add(bytes as u64);
        if self.spill.is_some()
            && !self.rows.is_empty()
            && (own > budget
                || (total > budget
                    && self.memory as u64 >= (budget / RUN_FRACTION).min(RUN_FLOOR_CAP)))
        {
            self.spill_run(control)?;
        }
        self.memory += bytes;
        self.rows.push((key, values));
        control.reserve_at(bytes as u64, &self.path)?;
        // A top-k keeps at most twice its rows before cutting them back.
        if let Ok(keep) = usize::try_from(self.keep)
            && keep <= self.rows.len() / 2
        {
            let before = self.memory;
            self.cut(keep);
            control.release((before - self.memory) as u64);
        }
        Ok(())
    }

    /// Sorts the rows and keeps the first `keep`.
    fn cut(&mut self, keep: usize) {
        self.rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        self.rows.truncate(keep);
        self.memory = self.rows.iter().map(|(k, v)| cost(k, v)).sum();
    }

    /// Counts `bytes` more written to disk: past the spill budget fails.
    fn count_spilled(&mut self, bytes: u64, control: &mut Control) -> Result<()> {
        self.spilled += bytes;
        if self.spilled > self.budgets.spill_bytes {
            control.check()?;
            return Err(exceeded(
                names::SPILL_BYTES,
                self.budgets.spill_bytes,
                Some(&self.path),
            ));
        }
        control.tick()
    }

    /// Writes the rows in memory, sorted, as a run, and gives their memory back.
    fn spill_run(&mut self, control: &mut Control) -> Result<()> {
        let path = self.path.clone();
        self.write_run(control).map_err(|e| at(&path, e))
    }

    fn write_run(&mut self, control: &mut Control) -> Result<()> {
        let keep = usize::try_from(self.keep).unwrap_or(usize::MAX);
        let before = self.memory;
        self.cut(keep.min(self.rows.len()));
        control.release((before - self.memory) as u64);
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
        for (key, values) in &rows {
            payload.clear();
            encode_row(values, &mut payload);
            let written = write_record(&mut writer, key, &payload)?;
            self.count_spilled(written, control)?;
        }
        self.runs.push(writer.finish()?);
        control.release(self.memory as u64);
        self.memory = 0;
        Ok(())
    }

    /// The rows in order, each its projected values.
    pub(crate) fn finish<'t>(self, control: &mut Control) -> Result<SortedRows<'t>> {
        let path = self.path.clone();
        self.merge(control).map_err(|e| at(&path, e))
    }

    fn merge<'t>(mut self, control: &mut Control) -> Result<SortedRows<'t>> {
        control.check()?;
        let keep = usize::try_from(self.keep).unwrap_or(usize::MAX);
        if self.runs.is_empty() {
            self.cut(keep.min(self.rows.len()));
            return Ok(Box::new(
                self.rows.into_iter().map(|(_, values)| Ok(values)),
            ));
        }
        if !self.rows.is_empty() {
            self.spill_run(control)?;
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
            let mut merged = Merge::new(&files, &group)?;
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
        let merge = Merge::new(&files, &runs)?;
        Ok(Box::new(MergedRows {
            merge,
            _files: files,
            left: self.keep,
            path: self.path.clone(),
        }))
    }
}

/// A failure of a sort's files, at the sort's path (CU19): of its class, and its execution's only. A query error
/// already has its place.
fn at(path: &str, error: crate::Error) -> crate::Error {
    match error {
        crate::Error::Query(_) => error,
        error => krummi_pager::QueryError::engine(error, Some(path.into())).into(),
    }
}

fn cost(key: &[u8], values: &[Value<'static>]) -> usize {
    ROW_OVERHEAD + key.len() + values.iter().map(value_bytes).sum::<usize>()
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

/// A merge of sorted runs: the next record is the smallest head.
struct Merge {
    readers: Vec<SortReader>,
    heads: BinaryHeap<Head>,
}

impl Merge {
    fn new(files: &SortFiles<'_>, runs: &[SortRun]) -> Result<Merge> {
        let mut merge = Merge {
            readers: Vec::with_capacity(runs.len()),
            heads: BinaryHeap::new(),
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
        let Some(Reverse((key, at, payload))) = self.heads.pop() else {
            return Ok(None);
        };
        self.advance(at)?;
        Ok(Some((key, payload, at)))
    }
}

/// The rows out of a merge, decoded, up to the rows the query keeps; it owns the sort's files until it is dropped.
struct MergedRows {
    merge: Merge,
    _files: SortFiles<'static>,
    left: u64,
    path: Box<str>,
}

impl Iterator for MergedRows {
    type Item = Result<Vec<Value<'static>>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        let row = match self.merge.next_record() {
            Ok(Some((_, payload, run))) => {
                decode_row(&payload).ok_or_else(|| self.merge.readers[run].malformed())
            }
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
