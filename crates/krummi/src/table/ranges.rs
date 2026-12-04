//! Ranges of the primary key of a table (E12 of the tables with schema PRD; document 3 of the table design,
//! *Composite keys and prefix scans*; document 2, *Scans* and *Range delete*): scans forward and backward, and range
//! removal. The scans of the rows through a secondary index (`index_scan`) share their machinery: each entry of the
//! index leads to the row its key ends with, and each kind of scan is compiled on its own.
//!
//! A range gives equal values for the first k columns of the primary key (the prefix, from none to all) and, when k
//! is less than the number of key columns, an optional lower and upper bound on the next column, each included or
//! excluded, as any [`RangeBounds`] of [`Value`]s. Its rows come out in the order of N5 from the front of the scan and
//! in reverse from its back; an empty or inverted range gives no rows and no error. The values follow the rules of
//! their columns (a null breaks them, NaN does not); a prefix with more values than the key, or a bound when the
//! prefix gives every column, is a malformed range; and a prefix or bound that does not fit in the 2,048 bytes of a
//! key fails with its size, also when the range is empty. A scan resolves the layout of each older row version once
//! (document 1, *Cost of mixed versions*).
//!
//! ```
//! use krummi::table::value::{ColumnType, Value};
//! use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//!
//! let store = Store::open_temporary(&StoreOptions::default())?;
//! let mut write = store.write()?;
//! let schema = Schema::new(
//!     vec![
//!         Column::new("tenant", ColumnType::I32).not_null(),
//!         Column::new("at", ColumnType::I64).not_null(),
//!     ],
//!     &["tenant", "at"],
//! );
//! let table = write.open_table_with("t", TableMode::CreateNew(&schema))?;
//! for (tenant, at) in [(1, 10), (1, 20), (1, 30), (2, 10)] {
//!     write.insert_row(&table, &[("tenant", Value::I32(tenant)), ("at", Value::I64(at))])?;
//! }
//! // The rows of tenant 1 from 20 on, backward.
//! let at: Vec<Value<'static>> = write
//!     .range_rows(&table, &[Value::I32(1)], Value::I64(20)..)?
//!     .rev()
//!     .map(|row| row.map(|row| row.get("at").unwrap().into_owned()))
//!     .collect::<krummi::Result<_>>()?;
//! assert_eq!(at, [Value::I64(30), Value::I64(20)]);
//! assert_eq!(write.delete_range(&table, &[Value::I32(1)], ..)?, 3);
//! assert_eq!(write.row_count(&table)?, 1);
//! write.commit()?;
//! # Ok::<(), krummi::Error>(())
//! ```
//!
//! A range delete takes `&mut self`, so it ends the references read before (E16):
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let rows = write.range_rows(&table, &[], ..).unwrap();
//! write.delete_range(&table, &[], ..).unwrap();
//! drop(rows);
//! ```

use std::borrow::Cow;
use std::ops::RangeBounds;
use std::sync::Arc;

use krummi_pager::Result;
use krummi_tree::{Interval, PageSource};

use super::catalog::{ReadTable, WriteTable};
use super::index_key::split_entry;
use super::key::{KeyColumn, KeyRange};
use super::rows::{At, Reader, RowCount, TableRow, Versions, write_key};
use super::value::Value;
use crate::{ReadTransaction, WriteTransaction};

/// A scan of the rows of a range of a table's primary key, or of an interval of one of its indexes: `L` leads from
/// each entry of the scanned tree to its row. Each scan is compiled for its own `L`, so the scans of the primary key
/// pay nothing for those through an index.
pub(super) struct Scan<'t, S: PageSource + ?Sized, L: Locate> {
    tx: &'t S,
    /// The entries of the rows tree in the range, or those of the index's tree in the interval.
    entries: krummi_tree::Range<'t, S>,
    reader: &'t Arc<Reader>,
    /// The name of the table's catalog entry and the roots of its trees.
    name: String,
    rows_root: u64,
    history: u64,
    /// What the scan resolves once for all its rows.
    versions: Versions<'t>,
    failed: bool,
    /// How the scan reaches the row of each entry.
    locator: L,
    /// The leaf of the rows tree where `locator` read the last row.
    near: krummi_tree::Near<'t>,
}

/// How a scan of rows reaches the row of each entry of the tree it scans.
pub(super) trait Locate {
    /// The root of the tree the scan steps through, given that of the table's rows.
    fn root(&self, rows_root: u64) -> u64;

    /// The primary key and the stored row of `entry`, an entry of the scanned tree, read from the rows tree at
    /// `rows_root` when the entry is not the row itself.
    fn locate<'t, S: PageSource + ?Sized>(
        &self,
        tx: &'t S,
        rows_root: u64,
        entry: (&'t [u8], &'t [u8]),
        near: &mut krummi_tree::Near<'t>,
    ) -> Result<(&'t [u8], &'t [u8])>;
}

/// The scan of a range of the primary key: each entry of the rows tree is its row.
pub(super) struct PrimaryKey;

impl Locate for PrimaryKey {
    #[inline(always)]
    fn root(&self, rows_root: u64) -> u64 {
        rows_root
    }

    #[inline(always)]
    fn locate<'t, S: PageSource + ?Sized>(
        &self,
        _: &'t S,
        _: u64,
        entry: (&'t [u8], &'t [u8]),
        _: &mut krummi_tree::Near<'t>,
    ) -> Result<(&'t [u8], &'t [u8])> {
        Ok(entry)
    }
}

/// The index a scan of rows goes through (IX8 of the secondary indexes PRD): the root of its tree and its key columns,
/// whose entries end with the primary key of their rows.
pub(super) struct Through {
    pub(super) root: u64,
    pub(super) key: Vec<KeyColumn>,
}

impl Locate for Through {
    #[inline]
    fn root(&self, _: u64) -> u64 {
        self.root
    }

    /// The row the key of `entry` ends with. An entry whose row is not there, or whose key does not split into the
    /// index's elements and a primary key, is damage of the index page that holds it (IX12).
    #[inline]
    fn locate<'t, S: PageSource + ?Sized>(
        &self,
        tx: &'t S,
        rows_root: u64,
        entry: (&'t [u8], &'t [u8]),
        near: &mut krummi_tree::Near<'t>,
    ) -> Result<(&'t [u8], &'t [u8])> {
        if let Some((_, primary)) = split_entry(&self.key, entry.0)
            && let Some(row) = krummi_tree::get_near(tx, rows_root, primary, near)?
        {
            return Ok((primary, row));
        }
        Err(match krummi_tree::leaf_of(tx, self.root, entry.0) {
            Ok(page) => tx.damaged(page),
            Err(error) => error,
        })
    }
}

impl<'t, S: PageSource + ?Sized, L: Locate> Scan<'t, S, L> {
    /// A scan of the rows of `table` in `range`, of the tree that `locator` scans.
    pub(super) fn new(
        tx: &'t S,
        reader: &'t Arc<Reader>,
        table: At<'_>,
        range: &KeyRange,
        locator: L,
    ) -> Result<Self> {
        Ok(Scan {
            tx,
            entries: krummi_tree::Range::new(tx, locator.root(table.rows_root), interval(range))?,
            reader,
            name: krummi_tree::copy_str(tx, table.name)?,
            rows_root: table.rows_root,
            history: table.history,
            versions: Versions::default(),
            failed: false,
            locator,
            near: krummi_tree::Near::default(),
        })
    }

    /// The row of the entry that `step` takes from an end of the scan, decoded in `slot` ([`Slot`]): `false` at the end
    /// and after a failure, with `slot` unchanged; a failure is returned once.
    #[inline]
    fn refill(
        &mut self,
        step: impl FnOnce(&mut krummi_tree::Range<'t, S>) -> Option<Result<(&'t [u8], &'t [u8])>>,
        slot: &mut impl Slot<'t>,
    ) -> Result<bool> {
        if self.failed {
            return Ok(false);
        }
        // Each step matched on its own, without a `Result` that joins them: moving one through memory costs a scan of
        // the primary key a measurable part of each row.
        let entry = match step(&mut self.entries) {
            None => return Ok(false),
            Some(Ok(entry)) => entry,
            Some(Err(error)) => {
                self.failed = true;
                return Err(error);
            }
        };
        let entry = match self
            .locator
            .locate(self.tx, self.rows_root, entry, &mut self.near)
        {
            Ok(entry) => entry,
            Err(error) => {
                self.failed = true;
                return Err(error);
            }
        };
        let table = At {
            name: &self.name,
            rows_root: self.rows_root,
            history: self.history,
        };
        if let Err(error) = slot.decode(self.reader, self.tx, table, &mut self.versions, entry) {
            self.failed = true;
            return Err(error);
        }
        Ok(true)
    }

    /// The row of the entry that `step` takes from an end of the scan; after a failure, nothing more from either
    /// end.
    #[inline]
    fn row(
        &mut self,
        step: impl FnOnce(&mut krummi_tree::Range<'t, S>) -> Option<Result<(&'t [u8], &'t [u8])>>,
    ) -> Option<Result<TableRow<'t>>> {
        if self.failed {
            return None;
        }
        // As in `lend`, the step's entry is matched before it is located, so no joined `Result` holds it.
        let row = match step(&mut self.entries)? {
            Ok(entry) => self
                .locator
                .locate(self.tx, self.rows_root, entry, &mut self.near),
            Err(error) => Err(error),
        }
        .and_then(|(key, bytes)| {
            let table = At {
                name: &self.name,
                rows_root: self.rows_root,
                history: self.history,
            };
            self.reader.decode(
                self.tx,
                table,
                &mut self.versions,
                Cow::Borrowed(key),
                bytes,
                false,
            )
        });
        self.failed = row.is_err();
        Some(row)
    }
}

/// Where a scan decodes the row of an entry, without moving it: a row read before, whose place it takes without
/// building another row when it can ([`Reader::decode_into`]), or the place of a scan's first lent row.
trait Slot<'t> {
    fn decode<S: PageSource + ?Sized>(
        &mut self,
        reader: &'t Arc<Reader>,
        tx: &'t S,
        table: At<'_>,
        versions: &mut Versions<'t>,
        entry: (&'t [u8], &'t [u8]),
    ) -> Result<()>;
}

impl<'t> Slot<'t> for TableRow<'t> {
    #[inline(always)]
    fn decode<S: PageSource + ?Sized>(
        &mut self,
        reader: &'t Arc<Reader>,
        tx: &'t S,
        table: At<'_>,
        versions: &mut Versions<'t>,
        entry: (&'t [u8], &'t [u8]),
    ) -> Result<()> {
        reader.decode_into(tx, table, versions, entry, self)
    }
}

impl<'t> Slot<'t> for Option<TableRow<'t>> {
    #[inline(always)]
    fn decode<S: PageSource + ?Sized>(
        &mut self,
        reader: &'t Arc<Reader>,
        tx: &'t S,
        table: At<'_>,
        versions: &mut Versions<'t>,
        (key, bytes): (&'t [u8], &'t [u8]),
    ) -> Result<()> {
        match self {
            Some(row) => reader.decode_into(tx, table, versions, (key, bytes), row),
            None => {
                *self =
                    Some(reader.decode(tx, table, versions, Cow::Borrowed(key), bytes, false)?);
                Ok(())
            }
        }
    }
}

/// The tree's interval of the byte bounds of `range`, which fold the prefix in.
pub(super) fn interval(range: &KeyRange) -> Interval<'_> {
    let (lower, upper) = range.bounds();
    Interval {
        prefix: &[],
        lower,
        upper,
    }
}

/// A scan of a range of a table's primary key in a read transaction, from [`ReadTransaction::range_rows`]: a
/// double-ended iterator of rows in the order of N5 (E12). It can be sent to another thread, like its transaction.
/// After a failure it returns nothing more from either end.
pub struct ReadRows<'t>(
    Scan<'t, krummi_tx::ReadTransaction<'t>, PrimaryKey>,
    Option<TableRow<'t>>,
);

/// A scan of a range of a table's primary key in a write transaction, from [`WriteTransaction::range_rows`], like
/// [`ReadRows`]. It stays on its transaction's thread and ends at the transaction's next operation that may modify
/// it.
pub struct WriteRows<'t>(
    Scan<'t, krummi_tx::WriteTransaction<'t>, PrimaryKey>,
    Option<TableRow<'t>>,
);

/// A scan of the rows of an interval of one of a table's indexes in a read transaction, from
/// [`ReadTransaction::index_rows`]: a double-ended iterator of rows in the index's order (IX8), as [`ReadRows`] in
/// everything else.
pub struct ReadIndexRows<'t>(
    pub(super) Scan<'t, krummi_tx::ReadTransaction<'t>, Through>,
    pub(super) Option<TableRow<'t>>,
);

/// A scan of the rows of an interval of one of a table's indexes in a write transaction, from
/// [`WriteTransaction::index_rows`], as [`WriteRows`] in everything else.
pub struct WriteIndexRows<'t>(
    pub(super) Scan<'t, krummi_tx::WriteTransaction<'t>, Through>,
    pub(super) Option<TableRow<'t>>,
);

/// A scan of rows that can give its next row into a row it gave before (a query's batch keeps one for each of its
/// rows), as [`Iterator::next`] gives it from the front, or as [`DoubleEndedIterator::next_back`] from the back
/// with `back`, but taking the place of that row without building another when it can: `false` at the end and after a
/// failure, with `row` unchanged; a failure is returned once.
pub(crate) trait RefillRows<'t>: DoubleEndedIterator<Item = Result<TableRow<'t>>> {
    fn refill(&mut self, back: bool, row: &mut TableRow<'t>) -> Result<bool>;
}

macro_rules! rows_iterator {
    ($scan:ident) => {
        impl<'t> Iterator for $scan<'t> {
            type Item = Result<TableRow<'t>>;

            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                self.0.row(|entries| entries.next())
            }
        }

        impl DoubleEndedIterator for $scan<'_> {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                self.0.row(|entries| entries.next_back())
            }
        }

        impl std::iter::FusedIterator for $scan<'_> {}

        impl<'t> $scan<'t> {
            /// The next row from the front, as [`Iterator::next`] gives it, lent until the next call instead of moved
            /// out: a scan that only reads the rows' columns costs less this way, as Voron's table scans, which lend
            /// one holder for every row. `Ok(None)` at the end and after a failure; a failure is returned once.
            #[inline]
            pub fn next_row(&mut self) -> Result<Option<&TableRow<'t>>> {
                Ok(if self.0.refill(|entries| entries.next(), &mut self.1)? {
                    self.1.as_ref()
                } else {
                    None
                })
            }
        }

        impl<'t> RefillRows<'t> for $scan<'t> {
            #[inline]
            fn refill(&mut self, back: bool, row: &mut TableRow<'t>) -> Result<bool> {
                if back {
                    self.0.refill(|entries| entries.next_back(), row)
                } else {
                    self.0.refill(|entries| entries.next(), row)
                }
            }
        }
    };
}

rows_iterator!(ReadRows);
rows_iterator!(WriteRows);
rows_iterator!(ReadIndexRows);
rows_iterator!(WriteIndexRows);

impl ReadTransaction<'_> {
    /// A scan of the rows of `table` whose primary key starts with the values `prefix` and whose next key column is
    /// within `bounds`, in key order, as the snapshot has them (E12; see the module's documentation). Fails, in this
    /// order, with [`ErrorKind::Misuse`](crate::ErrorKind::Misuse) for a table opened in another transaction; with
    /// [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) for a value that breaks its column's rules, with
    /// the column, and then for a malformed range ([`ValueRule::InvalidRange`](crate::ValueRule::InvalidRange)); with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for a prefix or bound of more than 2,048 bytes in its
    /// stored form, even when the range is empty; and, while scanning, with damage of a page it needs (E19). The rows'
    /// content is not checked (see [`TableRow`]).
    pub fn range_rows<'v>(
        &self,
        table: &ReadTable<'_>,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<ReadRows<'_>> {
        self.check_table(table)?;
        let range = table.reader.key_range(
            self.folder,
            &table.name,
            prefix,
            bounds.start_bound(),
            bounds.end_bound(),
        )?;
        Ok(ReadRows(
            Scan::new(
                &self.inner,
                &self
                    .readers
                    .keep(table.history, || Arc::clone(&table.reader))
                    .reader,
                table.at(),
                &range,
                PrimaryKey,
            )?,
            None,
        ))
    }
}

impl WriteTransaction<'_> {
    /// A scan of a range of `table` with this transaction's changes, with the failures of
    /// [`ReadTransaction::range_rows`]; a handle of a deleted table fails with
    /// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound). It and its rows live until the next operation
    /// that may modify the transaction. A failure while scanning is the transaction's (T11).
    pub fn range_rows<'v>(
        &self,
        table: &WriteTable<'_>,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<WriteRows<'_>> {
        let state = self.live_table(table)?;
        let range = state.reader.key_range(
            self.folder,
            &state.name,
            prefix,
            bounds.start_bound(),
            bounds.end_bound(),
        )?;
        Ok(WriteRows(
            Scan::new(
                &self.inner,
                &self
                    .readers
                    .keep(write_key(&state.reader), || Arc::clone(&state.reader))
                    .reader,
                state.at(),
                &range,
                PrimaryKey,
            )?,
            None,
        ))
    }

    /// Deletes the rows of a range of `table`, given as for [`range_rows`](Self::range_rows) and with its failures,
    /// and returns how many it deleted (E12). A range without rows changes nothing (E16); the pages that the deleted
    /// rows no longer use are freed. In a table with indexes it reads the rows, without checking their content, to
    /// remove their entries (IX7, IX12): it fails with the damage that the reads keep, and with damage of an index page
    /// where an entry it must remove is not, also after removing part of the range (T11); and a panic while it reads a
    /// malformed row, once it removed part of the range, leaves the write unable to commit.
    pub fn delete_range<'v>(
        &mut self,
        table: &WriteTable<'_>,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<u64> {
        let (rows_root, reader) = self.live_rows(table)?;
        let range = reader.key_range(
            self.folder,
            &self.table_name(table),
            prefix,
            bounds.start_bound(),
            bounds.end_bound(),
        )?;
        if let Some(indexes) = self.maintained(table) {
            return self.delete_indexed_range(table, &reader, &indexes, &range);
        }
        let update = krummi_tree::remove_range(&mut self.inner, rows_root, interval(&range))?;
        self.apply_rows(table, update.root, RowCount::Removed(update.removed))?;
        Ok(update.removed)
    }
}

#[cfg(test)]
mod tests {
    use crate::table::value::{ColumnType, Value};
    use crate::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};

    /// A temporary store with the table `t` (`id i64`, its primary key) of the rows 0 to 2, committed.
    fn store() -> Store {
        let store = Store::open_temporary(&StoreOptions::default()).unwrap();
        let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
        let mut write = store.write().unwrap();
        let table = write
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        for id in 0..3 {
            write.insert_row(&table, &[("id", Value::I64(id))]).unwrap();
        }
        write.commit().unwrap();
        store
    }

    /// A row count in the catalog lower than the rows the table has (a damaged count) makes a delete fail with
    /// damage and the transaction's failure, instead of wrapping the count.
    #[test]
    fn deleting_a_row_under_a_damaged_row_count_is_damage() {
        let store = store();
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write.tables.get_mut().get_mut(table.id).unwrap().count = 0;
        let error = write.delete_row(&table, &[Value::I64(0)]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Damaged);
        assert!(write.inner.has_failed());
    }

    #[test]
    fn deleting_a_range_under_a_damaged_row_count_is_damage() {
        let store = store();
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write.tables.get_mut().get_mut(table.id).unwrap().count = 2;
        let error = write.delete_range(&table, &[], ..).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Damaged);
        assert!(write.inner.has_failed());
    }
}
