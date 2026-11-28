//! The sort of an execution (CU10, CU16 and CU17 of the single-table queries PRD): rows kept in memory, as their sort
//! keys encoded as index keys are (so that the order of their bytes is the order of the keys, with their directions,
//! their nulls and the folded form of `ci` text), cut back to the rows a `count` keeps. Past the execution's memory
//! budget, a store on disk spills sorted runs to files of its own in `krummi.sort` and merges them at the end, counting
//! them against the spill budget; a temporary store, which cannot spill, fails with limit exceeded. Dropping the sort,
//! or the rows out of it, removes its files.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::PathBuf;

use krummi_pager::{SortFiles, SortReader, SortRun};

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
        // A sort that can spill does so before its memory runs out (CS8).
        if self.spill.is_some()
            && !self.rows.is_empty()
            && control.memory().saturating_add(bytes as u64) > self.budgets.memory_bytes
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

    /// A failure of the spill's files, at the sort's path (CU19): the class of the failure, its execution's only.
    fn at(&self, error: crate::Error) -> crate::Error {
        match error {
            crate::Error::Query(_) => error,
            error => krummi_pager::QueryError::engine(error, Some(self.path.clone())).into(),
        }
    }

    /// Writes the rows in memory, sorted, as a run, and gives their memory back.
    fn spill_run(&mut self, control: &mut Control) -> Result<()> {
        self.write_run(control).map_err(|e| self.at(e))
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
        let mut record = Vec::new();
        let rows = std::mem::take(&mut self.rows);
        for (key, values) in &rows {
            record.clear();
            record.extend_from_slice(&(key.len() as u32).to_le_bytes());
            record.extend_from_slice(key);
            encode_row(values, &mut record);
            writer.write(&(record.len() as u32).to_le_bytes())?;
            writer.write(&record)?;
            self.count_spilled(4 + record.len() as u64, control)?;
        }
        self.runs.push(writer.finish()?);
        control.release(self.memory as u64);
        self.memory = 0;
        Ok(())
    }

    /// The rows in order, each its projected values.
    pub(crate) fn finish<'t>(self, control: &mut Control) -> Result<SortedRows<'t>> {
        let path = self.path.clone();
        let at = |error: crate::Error| match error {
            crate::Error::Query(_) => error,
            error => krummi_pager::QueryError::engine(error, Some(path.clone())).into(),
        };
        self.merge(control).map_err(at)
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
        let mut files = self.files.take().expect("files of the runs");
        let mut runs = std::mem::take(&mut self.runs);
        // Merges of at most MERGE_WAYS runs until one merge reads them all.
        while runs.len() > MERGE_WAYS {
            let group: Vec<SortRun> = runs.drain(..MERGE_WAYS).collect();
            let mut merged = Merge::new(&files, &group)?;
            let mut writer = files.create()?;
            let mut n = 0u64;
            while n < self.keep {
                let Some((key, payload)) = merged.next_record()? else {
                    break;
                };
                n += 1;
                let len = 4 + key.len() + payload.len();
                writer.write(&(len as u32).to_le_bytes())?;
                writer.write(&(key.len() as u32).to_le_bytes())?;
                writer.write(&key)?;
                writer.write(&payload)?;
                self.count_spilled(4 + len as u64, control)?;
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

fn cost(key: &[u8], values: &[Value<'static>]) -> usize {
    ROW_OVERHEAD + key.len() + values.iter().map(value_bytes).sum::<usize>()
}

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
        let reader = &mut self.readers[at];
        let mut len = [0u8; 4];
        if !reader.read(&mut len)? {
            return Ok(());
        }
        let len = u64::from(u32::from_le_bytes(len));
        if len < 4 || len > reader.left() {
            return Err(reader.malformed());
        }
        let mut record = vec![0u8; len as usize];
        reader.read_rest(&mut record)?;
        let key_len = u32::from_le_bytes(record[..4].try_into().expect("4 bytes")) as usize;
        if 4 + key_len > record.len() {
            return Err(reader.malformed());
        }
        let payload = record.split_off(4 + key_len);
        let key = record.split_off(4);
        self.heads.push(Reverse((key, at, payload)));
        Ok(())
    }

    /// The next record in key order: its key and its payload.
    fn next_record(&mut self) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        let Some(Reverse((key, at, payload))) = self.heads.pop() else {
            return Ok(None);
        };
        self.advance(at)?;
        Ok(Some((key, payload)))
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
        match self.merge.next_record() {
            Ok(Some((_, payload))) => Some(decode_row(&payload).ok_or_else(|| {
                let error = self
                    .merge
                    .readers
                    .first()
                    .map(SortReader::malformed)
                    .expect("a run");
                krummi_pager::QueryError::engine(error, Some(self.path.clone())).into()
            })),
            Ok(None) => {
                self.left = 0;
                None
            }
            Err(error) => {
                self.left = 0;
                Some(Err(krummi_pager::QueryError::engine(
                    error,
                    Some(self.path.clone()),
                )
                .into()))
            }
        }
    }
}
