//! The access paths of an execution and their sources of rows (CU21 of the single-table queries PRD).

use std::ops::Bound;
use std::rc::Rc;

use crate::Result;

use super::access::{Rows, TableAccess};
use super::exec::{Control, RawRow};

/// Where an execution's rows come from: a superset of the rows its predicate makes true, which the execution filters
/// with the whole predicate.
pub(crate) trait Source<'t> {
    /// The next row, counting what it decodes from the store as examined.
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>>;
}

/// The access path a plan reads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Access {
    /// The whole table, in primary key order.
    FullScan,
}

/// A table's rows, opened when the first is asked for.
pub(crate) struct Scan<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    rows: Option<Rows<'t>>,
}

impl<'t> Scan<'t> {
    pub(crate) fn full(table: Rc<dyn TableAccess<'t> + 't>) -> Scan<'t> {
        Scan { table, rows: None }
    }
}

impl<'t> Source<'t> for Scan<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let rows = match &mut self.rows {
            Some(rows) => rows,
            None => {
                let rows = self
                    .table
                    .range(&[], Bound::Unbounded, Bound::Unbounded, false)
                    .map_err(|e| control.store_error(e))?;
                self.rows.insert(rows)
            }
        };
        match rows.next() {
            Some(Ok(row)) => {
                control.examine()?;
                Ok(Some(RawRow::Table(row)))
            }
            Some(Err(error)) => Err(control.store_error(error)),
            None => Ok(None),
        }
    }
}

/// The source of `access` over `table`.
pub(crate) fn source<'t>(
    access: &Access,
    table: Rc<dyn TableAccess<'t> + 't>,
) -> Box<dyn Source<'t> + 't> {
    match access {
        Access::FullScan => Box::new(Scan::full(table)),
    }
}
