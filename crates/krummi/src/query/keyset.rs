//! The key sets of unions and intersections (PE3, PE4 of the plans and explain PRD; CU16, CU17 of the single-table
//! queries PRD): rows grouped by their primary keys in a [`Sorter`], so that past the execution's memory budget they
//! spill to disk like a sort does. A union gives the first row of each key; an intersection, the row of its last input
//! of each key that every input gives. They come out in the order of their keys, as a plan's `key_union` and
//! `key_intersect` give them, or in the order their rows went in, as a query's union and intersection give them in
//! memory: those keep their own sets in memory and hand over to a key set only past the budget, so that their rows and
//! the order of their rows do not depend on whether they spilled.

use std::sync::Arc;

use crate::Result;
use crate::table::key::KeyColumn;
use crate::table::value::{ColumnType, Value};

use super::cursor::SortedRows;
use super::exec::{Columns, Control, OWNED, RawRow, kept_bytes};
use super::limits::ExecutionBudgets;
use super::plan::Source;
use super::sort::{Sorter, SpillPlace};

/// What a key set keeps of the rows of a table: the primary key's columns, the positions of the table's columns its
/// rows give (the primary key's among them), and how many columns the table has.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeptColumns {
    pub primary: Vec<(usize, KeyColumn)>,
    pub positions: Arc<[usize]>,
    pub width: usize,
}

impl KeptColumns {
    /// Keeps the primary key alone.
    pub(crate) fn keys(primary: Vec<(usize, KeyColumn)>, width: usize) -> KeptColumns {
        let positions = primary.iter().map(|(at, _)| *at).collect();
        KeptColumns {
            primary,
            positions,
            width,
        }
    }

    /// The encoded primary key of `row`, whose columns `columns` reads, into `out`.
    pub(crate) fn encode(&self, columns: &Columns, row: &RawRow<'_>, out: &mut Vec<u8>) {
        out.clear();
        for (at, column) in &self.primary {
            column
                .encode(&columns.value(row, *at), out)
                .expect("a value of its column");
        }
    }
}

/// The input of the keys that a union gave before it handed over to a key set ([`KeySet::push_key`]).
pub(crate) const GIVEN: u64 = u64::MAX;

/// How a key set combines its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Combine {
    /// Each key any input gives, with its first row.
    Union,
    /// Each key that all `inputs` give, with the row of the last one.
    Intersect { inputs: usize },
}

/// The order in which a key set gives its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyOrder {
    /// In the ascending order of their primary keys, as a plan's `key_union` and `key_intersect` give them (PE3).
    Keys,
    /// In the order they came, as a query's union and intersection give them in memory.
    Arrival,
}

/// The key column of the numbers a key set gives its rows, in the order they came.
fn sequence() -> KeyColumn {
    KeyColumn::primary(ColumnType::U64)
}

/// The rows of a union or an intersection, grouped by their keys in a sort that spills past the memory budget. Each row
/// holds the kept columns at their positions, its input after them and its number in the order the rows came after
/// that.
pub(crate) struct KeySet<'t> {
    combine: Combine,
    order: KeyOrder,
    kept: KeptColumns,
    /// The positions a spilled row holds: the kept columns, its input and its number.
    project: Arc<[usize]>,
    sorter: Sorter<'t>,
    next: u64,
    budgets: ExecutionBudgets,
    spill: Option<SpillPlace>,
    path: Box<str>,
}

impl<'t> KeySet<'t> {
    /// A key set that gives its rows in `order`, whose memory and spill failures are at `path`.
    pub(crate) fn new(
        combine: Combine,
        order: KeyOrder,
        kept: KeptColumns,
        budgets: ExecutionBudgets,
        spill: Option<SpillPlace>,
        path: Box<str>,
    ) -> KeySet<'t> {
        let width = kept.width;
        let mut keys = kept.primary.clone();
        keys.push((width + 1, sequence()));
        let project: Arc<[usize]> = (kept.positions.iter().copied())
            .chain([width, width + 1])
            .collect();
        let sorter = Sorter::new(
            keys,
            Arc::clone(&project),
            u64::MAX,
            budgets,
            spill.clone(),
            path.clone(),
        );
        KeySet {
            combine,
            order,
            kept,
            project,
            sorter,
            next: 0,
            budgets,
            spill,
            path,
        }
    }

    /// Adds a row of `input`, whose columns `columns` reads: an intersection keeps only the key of the rows of all but
    /// its last input, which it never gives.
    pub(crate) fn push(
        &mut self,
        input: usize,
        columns: &Columns,
        row: &RawRow<'_>,
        control: &mut Control,
    ) -> Result<()> {
        let width = self.kept.width;
        let mut values = vec![Value::Null; width + 2];
        let mut stored = Vec::new();
        let keys_only = matches!(self.combine, Combine::Intersect { inputs } if input + 1 < inputs);
        if keys_only {
            for (at, _) in &self.kept.primary {
                values[*at] = owned(columns, row, *at);
            }
        } else {
            for &at in self.kept.positions.iter() {
                values[at] = owned(columns, row, at);
                // A cosine vector keeps its stored norm (NV6 of the vector kernels PRD).
                if let Some(bytes) = kept_bytes(&values[at], columns.stored_bytes(row, at)) {
                    stored.push((at, bytes.into()));
                }
            }
        }
        self.next += 1;
        values[width] = Value::U64(input as u64);
        values[width + 1] = Value::U64(self.next);
        self.sorter
            .push(&OWNED, RawRow::Owned(values, stored), control)
    }

    /// Adds the encoded primary `key` as a row of `input` that comes before every row pushed: a key that a union
    /// already gave ([`GIVEN`]), or one of an intersection's first input.
    pub(crate) fn push_key(&mut self, input: u64, key: &[u8], control: &mut Control) -> Result<()> {
        let width = self.kept.width;
        let mut values = vec![Value::Null; width + 2];
        let mut rest = key;
        for (at, column) in &self.kept.primary {
            values[*at] = column
                .decode(&mut rest)
                .expect("a key this execution encoded");
        }
        values[width] = Value::U64(input);
        values[width + 1] = Value::U64(0);
        self.sorter
            .push(&OWNED, RawRow::Owned(values, Vec::new()), control)
    }

    /// The rows it gives, read as [`OWNED`] values; for those in the order they came, sorted again by that order.
    pub(crate) fn finish(self, control: &mut Control) -> Result<KeyRows<'t>> {
        let width = self.kept.width;
        let rows = match self.order {
            // The rows keep their memory until they are dropped.
            KeyOrder::Keys => self.sorter.finish(&OWNED, control)?,
            // The rows kept in memory move to the second sort, which counts them as it takes them: given back first,
            // so that both never count at once and the second sort can spill as soon as it passes the budget.
            KeyOrder::Arrival => {
                let (rows, held) = self.sorter.finish_held(&OWNED, control)?;
                control.release_at(held, &self.path);
                rows
            }
        };
        let mut selected = KeyRows {
            rows,
            select: Some(Select {
                combine: self.combine,
                kept: self.kept,
                key: Vec::new(),
                group: None,
                inputs: Vec::new(),
            }),
            width,
        };
        if self.order == KeyOrder::Keys {
            return Ok(selected);
        }
        // The second sort orders the rows by the arrival each holds past the table's columns.
        selected.width = usize::MAX;
        let mut by_input = Sorter::new(
            vec![(width + 1, sequence())],
            self.project,
            u64::MAX,
            self.budgets,
            self.spill,
            self.path,
        );
        while let Some(row) = selected.next(control)? {
            by_input.push(&OWNED, row, control)?;
        }
        drop(selected);
        Ok(KeyRows {
            rows: by_input.finish(&OWNED, control)?,
            select: None,
            width,
        })
    }
}

/// The value of the column at `at` of `row` as an owned value: null for a column an index entry does not hold.
fn owned(columns: &Columns, row: &RawRow<'_>, at: usize) -> Value<'static> {
    match (columns.unextended(), row) {
        (Columns::Entry(map), RawRow::Entry(_)) if map[at] == usize::MAX => Value::Null,
        _ => columns.value(row, at).into_owned(),
    }
}

/// The group of rows of one key being read.
struct Group<'t> {
    key: Vec<u8>,
    /// The row it gives, if any.
    row: Option<RawRow<'t>>,
    /// Whether a union already gave its key.
    given: bool,
    /// How many of an intersection's inputs gave it.
    inputs: usize,
}

/// How the rows of a key set, sorted by their keys, are chosen.
struct Select<'t> {
    combine: Combine,
    kept: KeptColumns,
    /// The key of the row read last.
    key: Vec<u8>,
    group: Option<Group<'t>>,
    /// Which of an intersection's inputs gave the group's key.
    inputs: Vec<bool>,
}

impl<'t> Select<'t> {
    /// Takes `row`, the next one in the order of the keys: the row of the group it closes, if that gives one.
    fn add(&mut self, row: RawRow<'t>) -> Option<RawRow<'t>> {
        self.kept.encode(&OWNED, &row, &mut self.key);
        let input = match OWNED.value(&row, self.kept.width) {
            Value::U64(input) => input,
            _ => unreachable!("the input of a row of a key set"),
        };
        let done = match &self.group {
            Some(group) if group.key == self.key => None,
            _ => {
                let group = Group {
                    key: std::mem::take(&mut self.key),
                    row: None,
                    given: false,
                    inputs: 0,
                };
                self.inputs.clear();
                self.group.replace(group)
            }
        };
        let done = done.and_then(|g| self.close(g));
        let group = self.group.as_mut().expect("the group of the row");
        match self.combine {
            // The rows of a key come in their order: a key given before comes first.
            Combine::Union => {
                if group.row.is_none() && !group.given {
                    if input == GIVEN {
                        group.given = true;
                    } else {
                        group.row = Some(row);
                    }
                }
            }
            Combine::Intersect { inputs } => {
                if self.inputs.is_empty() {
                    self.inputs.resize(inputs, false);
                }
                let input = input as usize;
                if !std::mem::replace(&mut self.inputs[input], true) {
                    group.inputs += 1;
                }
                if input + 1 == inputs && group.row.is_none() {
                    group.row = Some(row);
                }
            }
        }
        done
    }

    /// The row `group` gives.
    fn close(&self, group: Group<'t>) -> Option<RawRow<'t>> {
        match self.combine {
            Combine::Union => group.row.filter(|_| !group.given),
            Combine::Intersect { inputs } => group.row.filter(|_| group.inputs == inputs),
        }
    }
}

/// The rows a key set gives.
pub(crate) struct KeyRows<'t> {
    rows: SortedRows<'t>,
    /// How they are chosen, for rows still in the order of their keys.
    select: Option<Select<'t>>,
    /// The table's columns, which the rows it gives hold: the input and the arrival each holds past them are its own,
    /// and those positions are the statement's extractions.
    width: usize,
}

impl<'t> Source<'t> for KeyRows<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let row = loop {
            let next = self.rows.next_row(control).transpose()?;
            if next.is_some() {
                control.tick()?;
            }
            let Some(select) = &mut self.select else {
                break next;
            };
            match next {
                Some(row) => {
                    if let Some(row) = select.add(row) {
                        break Some(row);
                    }
                }
                None => {
                    let last = select.group.take();
                    break last.and_then(|g| select.close(g));
                }
            }
        };
        Ok(row.map(|row| match row {
            RawRow::Owned(mut values, stored) => {
                values.truncate(self.width);
                RawRow::Owned(values, stored)
            }
            row => row,
        }))
    }
}
