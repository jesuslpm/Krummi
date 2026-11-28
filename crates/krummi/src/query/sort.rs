//! The sort of an execution (CU10, CU16 and CU17 of the single-table queries PRD): rows kept in memory up to the
//! execution's memory budget, as their sort keys encoded as index keys are (so that a byte order is the order of the
//! keys, with their directions, their nulls and the folded form of `ci` text), and a top-k when the query has a
//! `count`; past the memory budget it spills to disk, or fails where it cannot spill.

use crate::Result;
use crate::table::key::KeyColumn;
use crate::table::value::Value;

use super::cursor::SortedRows;
use super::exec::{Columns, Control, RawRow, value_bytes};
use super::limits::ExecutionBudgets;

/// Where an execution may spill (CU17): the folder of a store that is not temporary.
#[derive(Debug, Clone)]
pub(crate) struct SpillPlace {
    #[allow(dead_code, reason = "the spill comes in T6")]
    pub folder: std::path::PathBuf,
}

/// The bytes a kept row costs beyond its key and values: its vectors' headers.
const ROW_OVERHEAD: usize = 64;

/// A sort of the rows of an execution.
pub(crate) struct Sorter {
    keys: Vec<(usize, KeyColumn)>,
    project: Vec<usize>,
    /// The rows that the query keeps from the front, `offset + count`, or `u64::MAX`.
    keep: u64,
    #[allow(dead_code, reason = "the spill budget comes with the spill (T6)")]
    budgets: ExecutionBudgets,
    #[allow(dead_code)]
    spill: Option<SpillPlace>,
    path: Box<str>,
    rows: Vec<(Vec<u8>, Vec<Value<'static>>)>,
    memory: usize,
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

    /// The rows in order, each its projected values.
    pub(crate) fn finish<'t>(mut self, control: &mut Control) -> Result<SortedRows<'t>> {
        control.check()?;
        let keep = usize::try_from(self.keep).unwrap_or(usize::MAX);
        self.cut(keep.min(self.rows.len()));
        Ok(Box::new(
            self.rows.into_iter().map(|(_, values)| Ok(values)),
        ))
    }
}

fn cost(key: &[u8], values: &[Value<'static>]) -> usize {
    ROW_OVERHEAD + key.len() + values.iter().map(value_bytes).sum::<usize>()
}
