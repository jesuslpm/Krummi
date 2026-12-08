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
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::ops::RangeBounds;
use std::sync::Arc;
use std::time::{Duration, Instant};

use krummi_pager::{Error, Result, ValueRule};
use krummi_tree::{Interval, PageSource};

use super::catalog::{ReadTable, WriteTable};
use super::index_key::split_entry;
use super::key::{KeyColumn, KeyRange, Span, starts_bounds};
use super::rows::{At, Reader, RowCount, TableRow, Versions, write_key};
use super::schema::TableSchema;
use super::stats::element_column;
use super::usage::{Counted, Rows};
use super::value::Value;
use crate::{Folder, ReadTransaction, WriteTransaction};

/// A scan of the rows of a range of a table's primary key, or of an interval of one of its indexes: `L` leads from
/// each entry of the scanned tree to its row. Each scan is compiled for its own `L`, so the scans of the primary key
/// pay nothing for those through an index.
pub(super) struct Scan<'t, S: PageSource + ?Sized, L: Locate<'t>> {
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
    /// What it counts in the usage counters (PE18 of the plans and explain PRD).
    counted: Counted,
}

/// How a scan of rows reaches the row of each entry of the tree it scans.
pub(super) trait Locate<'t> {
    /// The root of the tree the scan steps through, given that of the table's rows.
    fn root(&self, rows_root: u64) -> u64;

    /// The primary key and the stored row of `entry`, an entry of the scanned tree taken from its end (`back`) or its
    /// start, read from the rows tree at `rows_root` when the entry is not the row itself.
    fn locate<S: PageSource + ?Sized>(
        &mut self,
        tx: &'t S,
        rows_root: u64,
        entry: (&'t [u8], &'t [u8]),
        back: bool,
    ) -> Result<(&'t [u8], &'t [u8])>;
}

/// The scan of a range of the primary key: each entry of the rows tree is its row.
pub(super) struct PrimaryKey;

impl<'t> Locate<'t> for PrimaryKey {
    #[inline(always)]
    fn root(&self, rows_root: u64) -> u64 {
        rows_root
    }

    #[inline(always)]
    fn locate<S: PageSource + ?Sized>(
        &mut self,
        _: &'t S,
        _: u64,
        entry: (&'t [u8], &'t [u8]),
        _: bool,
    ) -> Result<(&'t [u8], &'t [u8])> {
        Ok(entry)
    }
}

/// The index a scan of rows goes through (IX8 of the secondary indexes PRD): the root of its tree and its key columns,
/// whose entries end with the primary key of their rows.
pub(super) struct Through<'t> {
    pub(super) root: u64,
    pub(super) key: Vec<KeyColumn>,
    /// The leaf of the rows tree where the scan read the last row.
    pub(super) near: krummi_tree::Near<'t>,
    /// The interval of the index the scan reads, and what it asks the system for ahead.
    pub(super) range: KeyRange,
    pub(super) ahead: Ahead,
}

/// What a scan through an index asks the system for ahead (S4 of queries-planner-io): when its rows come as slowly as
/// from a disk, the leaves of the rows tree that its next entries lead to, which the system then reads together instead
/// of one after another. It times its rows in batches, starts asking after a slow batch and stops after a quick one, so
/// that a scan whose pages are in memory only pays a clock reading each batch. A scan that takes rows from both ends, a
/// source that cannot ask, or a failure while looking ahead, which the scan itself then meets, end the asking. The
/// entries it looks at ahead are neither examined nor lent, and damage among them is the scan's only if it reaches it
/// (annotation of 2026-12-05 to CF3 of the row-cursor PRD).
#[derive(Debug, Default)]
pub(super) struct Ahead {
    /// When the batch being timed started, and its rows still to come: the end and the time of a batch are read once
    /// for all its rows, so that a scan whose pages are in memory pays one decrement a row. A scan that takes rows from
    /// both ends within a batch asks for the wrong ones until the batch ends, which harms nothing but the time.
    started: Option<Instant>,
    countdown: u32,
    /// The time the batch spent asking the system, which is not the rows': counted, the cost of asking for pages already
    /// in memory would keep the scan asking. Looking ahead is counted: it reads the entries and branches that the rows
    /// read anyway.
    spent: Duration,
    /// The end the scan takes its entries from, once it took one.
    back: Option<bool>,
    /// Whether it is asking, and the last entry it looked ahead at: those after it are not asked for yet.
    asking: bool,
    from: Vec<u8>,
    /// The entries asked for that the scan has not read yet.
    asked: usize,
    /// Whether it looked ahead up to the end of the interval.
    ended: bool,
    off: bool,
}

impl Ahead {
    /// Rows of a timed batch.
    const BATCH: u32 = 64;
    /// Nanoseconds per row from which a batch is slow. Read from memory, a row through an index takes from half a
    /// microsecond to a microsecond and a half; read from a disk, tens of microseconds. A process that maps pages which
    /// the system keeps in its cache, but that it did not read yet, takes more, and asking for those pages costs more
    /// than it saves (measured): on Windows up to 6 µs a row of 75 bytes, so slow there is from 20 µs; on Linux, rows
    /// of 3,500 bytes asked from 5 µs a row lost 20 %, and from 15 µs nothing, keeping what asking gains on the disk.
    #[cfg(not(windows))]
    const SLOW: u128 = 15_000;
    #[cfg(windows)]
    const SLOW: u128 = 20_000;
    /// Nanoseconds per row under which a batch is quick.
    const QUICK: u128 = 2_000;
    /// Entries asked for ahead of the scan, and how few left make it ask for more.
    const LEAD: usize = 64;
    const REFILL: usize = Self::LEAD / 2;
    /// Pages of the window asked for around the leaf of a row that goes one way: 64 KiB.
    const WINDOW: u64 = 8;

    /// Counts the entry `entry`, taken from its end `back` by the scan of the index tree at `index` whose rows are in the
    /// tree at `rows_root`, and asks ahead when it should.
    #[allow(clippy::too_many_arguments)]
    fn step<S: PageSource + ?Sized>(
        &mut self,
        tx: &S,
        index: u64,
        rows_root: u64,
        range: &KeyRange,
        key: &[KeyColumn],
        entry: &[u8],
        back: bool,
    ) {
        if self.off {
            return;
        }
        if self.countdown > 0 {
            self.countdown -= 1;
            if !self.asking {
                return;
            }
        } else {
            // A batch ends: its end and its time, read once for all its rows.
            let now = Instant::now();
            match self.back {
                None => self.back = Some(back),
                Some(end) if end != back => {
                    self.off = true;
                    return;
                }
                Some(_) => {}
            }
            if let Some(started) = self.started {
                let rows = now.duration_since(started).saturating_sub(self.spent);
                let per_row = rows.as_nanos() / u128::from(Self::BATCH);
                let forced = ahead_hooks::forced();
                if !self.asking && forced.unwrap_or(per_row > Self::SLOW) {
                    (self.asking, self.asked, self.ended) = (true, 0, false);
                    self.from.clear();
                    self.from.extend_from_slice(entry);
                } else if self.asking && forced.map_or(per_row < Self::QUICK, |slow| !slow) {
                    self.asking = false;
                }
            }
            (self.started, self.countdown, self.spent) =
                (Some(now), Self::BATCH - 1, Duration::ZERO);
            if !self.asking {
                return;
            }
        }
        self.asked = self.asked.saturating_sub(1);
        if !self.ended && self.asked < Self::REFILL {
            let asked = self.ask(tx, index, rows_root, range, key, back);
            self.off = !matches!(asked, Ok(true));
        }
    }

    /// Looks at the entries after `from` towards the scan's end until [`LEAD`](Self::LEAD) are asked for, and asks the
    /// system for the leaves of their rows: whether the source could ask.
    fn ask<S: PageSource + ?Sized>(
        &mut self,
        tx: &S,
        index: u64,
        rows_root: u64,
        range: &KeyRange,
        key: &[KeyColumn],
        back: bool,
    ) -> Result<bool> {
        // A source that cannot ask, as a write, looks at nothing ahead: what it read for nothing could fail it.
        if !tx.will_need(&[]) {
            return Ok(false);
        }
        let (lower, upper) = range.bounds();
        let from = Excluded(self.from.as_slice());
        let (lower, upper) = if back { (lower, from) } else { (from, upper) };
        let interval = Interval {
            prefix: &[],
            lower,
            upper,
        };
        let mut entries = krummi_tree::Range::new(tx, index, interval)?;
        let mut pages = Vec::with_capacity(Self::LEAD);
        let mut last = None;
        // Whether the rows go up or down the primary key, from one entry to the next, and the entries looked at.
        let (mut previous, mut up, mut down): (Option<&[u8]>, usize, usize) = (None, 0, 0);
        let mut looked = 0;
        while self.asked < Self::LEAD {
            let entry = if back {
                entries.next_back()
            } else {
                entries.next()
            };
            let Some(entry) = entry else {
                self.ended = true;
                break;
            };
            let entry = entry?.0;
            last = Some(entry);
            (self.asked, looked) = (self.asked + 1, looked + 1);
            if let Some((_, primary)) = split_entry(key, entry) {
                let page = krummi_tree::leaf_page(tx, rows_root, primary)?;
                if pages.last() != Some(&page) {
                    pages.push(page);
                }
                match previous.replace(primary) {
                    Some(before) if primary > before => up += 1,
                    Some(_) => down += 1,
                    None => {}
                }
            }
        }
        // Rows that go one way through the table, each far from the one before, as those of a group spread through it:
        // the system, which reads the pages around one a process misses, would have read with each leaf those that the
        // next passes need, and asking for the leaf alone keeps it from that. They are asked with the window of pages
        // around them instead.
        // Only when most rows are on leaves of their own: rows together in a leaf, or living off it, are read with the
        // pages the system reads around a leaf anyway, and a window would read leaves for nothing.
        let apart = pages.len() >= Self::LEAD / 2;
        if apart && up.max(down) >= 5 * up.min(down) && up.max(down) >= Self::LEAD / 4 {
            let mut windows = Vec::with_capacity(pages.len() * Self::WINDOW as usize);
            let mut window = None;
            for page in pages {
                let start = page / Self::WINDOW * Self::WINDOW;
                if window.replace(start) != Some(start) {
                    windows.extend(start..start + Self::WINDOW);
                }
            }
            pages = windows;
        }
        if let Some(entry) = last {
            self.from.clear();
            self.from.extend_from_slice(entry);
        }
        // Rows that share their leaves, eight or more each, are slow for what they read off them, which nothing asks
        // for here: asking for their few leaves only costs, so the scan stops asking.
        if looked >= 8 && pages.len() * 8 <= looked {
            return Ok(false);
        }
        let start = Instant::now();
        let asked = tx.will_need(&pages);
        self.spent += start.elapsed();
        if asked {
            ahead_hooks::count(pages.len());
        }
        Ok(asked)
    }
}

/// What the tests of [`Ahead`] see: in them every batch of a thread can be made slow, or quick, whatever its time, and
/// the pages asked for in a thread are counted; elsewhere nothing.
pub(super) mod ahead_hooks {
    #[cfg(test)]
    thread_local! {
        static SLOW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
        static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Whether every batch of this thread is slow, or quick; `None` when its time tells.
    #[inline(always)]
    pub(in crate::table) fn forced() -> Option<bool> {
        #[cfg(test)]
        return SLOW.with(std::cell::Cell::get);
        #[cfg(not(test))]
        None
    }

    #[inline(always)]
    pub(in crate::table) fn count(pages: usize) {
        #[cfg(test)]
        ASKED.with(|asked| asked.set(asked.get() + pages));
        #[cfg(not(test))]
        let _ = pages;
    }

    /// Makes every batch of this thread slow, or quick, or timed (`None`).
    #[cfg(test)]
    pub(in crate::table) fn force(slow: Option<bool>) {
        SLOW.with(|s| s.set(slow));
    }

    /// The pages this thread asked for so far.
    #[cfg(test)]
    pub(in crate::table) fn asked() -> usize {
        ASKED.with(std::cell::Cell::get)
    }
}

impl<'t> Locate<'t> for Through<'t> {
    #[inline]
    fn root(&self, _: u64) -> u64 {
        self.root
    }

    /// The row the key of `entry` ends with. An entry whose row is not there, or whose key does not split into the
    /// index's elements and a primary key, is damage of the index page that holds it (IX12).
    #[inline]
    fn locate<S: PageSource + ?Sized>(
        &mut self,
        tx: &'t S,
        rows_root: u64,
        entry: (&'t [u8], &'t [u8]),
        back: bool,
    ) -> Result<(&'t [u8], &'t [u8])> {
        let (root, range, key) = (self.root, &self.range, &self.key);
        (self.ahead).step(tx, root, rows_root, range, key, entry.0, back);
        if let Some((_, primary)) = split_entry(&self.key, entry.0)
            && let Some(row) = krummi_tree::get_near(tx, rows_root, primary, &mut self.near)?
        {
            return Ok((primary, row));
        }
        Err(match krummi_tree::leaf_of(tx, self.root, entry.0) {
            Ok(page) => tx.damaged(page),
            Err(error) => error,
        })
    }
}

impl<'t, S: PageSource + ?Sized, L: Locate<'t>> Scan<'t, S, L> {
    /// A scan of the rows of `table` in `range`, of the tree that `locator` scans.
    pub(super) fn new(
        tx: &'t S,
        reader: &'t Arc<Reader>,
        table: At<'_>,
        range: &KeyRange,
        locator: L,
        counted: Counted,
    ) -> Result<Self> {
        Ok(Scan {
            counted,
            tx,
            entries: krummi_tree::Range::new(tx, locator.root(table.rows_root), interval(range))?,
            reader,
            name: krummi_tree::copy_str(tx, table.name)?,
            rows_root: table.rows_root,
            history: table.history,
            versions: Versions::default(),
            failed: false,
            locator,
        })
    }

    /// The row of the entry that `step` takes from an end of the scan, decoded in `slot` ([`Slot`]): `false` at the end
    /// and after a failure, with `slot` unchanged; a failure is returned once.
    #[inline]
    fn refill(
        &mut self,
        back: bool,
        step: impl FnOnce(&mut krummi_tree::Range<'t, S>) -> Option<Result<(&'t [u8], &'t [u8])>>,
        slot: &mut impl Slot<'t>,
    ) -> Result<bool> {
        if self.failed {
            return Ok(false);
        }
        self.counted.step(back);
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
        let entry = match self.locator.locate(self.tx, self.rows_root, entry, back) {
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
        self.counted.entry();
        Ok(true)
    }

    /// The row of the entry that `step` takes from an end of the scan; after a failure, nothing more from either
    /// end.
    #[inline]
    fn row(
        &mut self,
        back: bool,
        step: impl FnOnce(&mut krummi_tree::Range<'t, S>) -> Option<Result<(&'t [u8], &'t [u8])>>,
    ) -> Option<Result<TableRow<'t>>> {
        if self.failed {
            return None;
        }
        self.counted.step(back);
        // As in `lend`, the step's entry is matched before it is located, so no joined `Result` holds it.
        let row = match step(&mut self.entries)? {
            Ok(entry) => self.locator.locate(self.tx, self.rows_root, entry, back),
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
        if !self.failed {
            self.counted.entry();
        }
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
    pub(super) Scan<'t, krummi_tx::ReadTransaction<'t>, Through<'t>>,
    pub(super) Option<TableRow<'t>>,
);

/// A scan of the rows of an interval of one of a table's indexes in a write transaction, from
/// [`WriteTransaction::index_rows`], as [`WriteRows`] in everything else.
pub struct WriteIndexRows<'t>(
    pub(super) Scan<'t, krummi_tx::WriteTransaction<'t>, Through<'t>>,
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
                self.0.row(false, |entries| entries.next())
            }
        }

        impl DoubleEndedIterator for $scan<'_> {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                self.0.row(true, |entries| entries.next_back())
            }
        }

        impl std::iter::FusedIterator for $scan<'_> {}

        impl<'t> $scan<'t> {
            /// The next row from the front, as [`Iterator::next`] gives it, lent until the next call instead of moved
            /// out: a scan that only reads the rows' columns costs less this way, as Voron's table scans, which lend
            /// one holder for every row. `Ok(None)` at the end and after a failure; a failure is returned once.
            #[inline]
            pub fn next_row(&mut self) -> Result<Option<&TableRow<'t>>> {
                Ok(
                    if self
                        .0
                        .refill(false, |entries| entries.next(), &mut self.1)?
                    {
                        self.1.as_ref()
                    } else {
                        None
                    },
                )
            }
        }

        impl<'t> RefillRows<'t> for $scan<'t> {
            #[inline]
            fn refill(&mut self, back: bool, row: &mut TableRow<'t>) -> Result<bool> {
                if back {
                    self.0.refill(true, |entries| entries.next_back(), row)
                } else {
                    self.0.refill(false, |entries| entries.next(), row)
                }
            }
        }
    };
}

rows_iterator!(ReadRows);
rows_iterator!(WriteRows);
rows_iterator!(ReadIndexRows);
rows_iterator!(WriteIndexRows);

/// The byte bounds of the rows of the table `table` of `folder`, read by `reader` with the schema `schema`, whose primary
/// key starts with `prefix` and whose next key column has `span`: bounds, as [`Reader::key_range`] takes them with its
/// failures, or the values that start with a value (TJ14 of the text and JSON conditions PRD), folded with the column's
/// collation, with the failures of the prefix alone and then, with the column, of a null or a value of another type.
fn key_span<'v>(
    reader: &Reader,
    schema: &TableSchema,
    folder: Folder<'_>,
    table: &str,
    prefix: &[Value<'v>],
    span: Span<'_, 'v>,
) -> Result<KeyRange> {
    let start = match span {
        Span::Bounds(lower, upper) => return reader.key_range(folder, table, prefix, lower, upper),
        Span::StartsWith(start) => start,
    };
    let whole = reader.key_range(folder, table, prefix, Unbounded, Unbounded)?;
    let invalid = |column: Option<&str>, rule| Error::InvalidValue {
        json: None,
        folder: folder.owned(),
        table: Some(table.to_owned()),
        column: column.map(str::to_owned),
        sequence: None,
        rule,
    };
    let key = schema.key_ids().get(prefix.len());
    let Some(column) = key.and_then(|&id| schema.column_by_id(id)) else {
        return Err(invalid(None, ValueRule::InvalidRange));
    };
    let p = match whole.lower {
        Included(p) => p,
        _ => Vec::new(),
    };
    starts_bounds(p, &element_column(column), start)
        .map_err(|rule| invalid(Some(&column.name), rule))
}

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
        self.range_rows_in(table, prefix, Span::of(&bounds))
    }

    /// The rows of a range of `table` whose next key column has `span` (TJ14), as
    /// [`range_rows`](Self::range_rows) gives them.
    pub(crate) fn range_rows_in<'v>(
        &self,
        table: &ReadTable<'_>,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
    ) -> Result<ReadRows<'_>> {
        self.check_table(table)?;
        let range = key_span(
            &table.reader,
            &table.schema,
            self.folder,
            &table.name,
            prefix,
            span,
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
                Counted::new(Arc::clone(&table.counters.primary), None, range.bounds()),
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
        self.range_rows_in(table, prefix, Span::of(&bounds))
    }

    /// The rows of a range of `table` whose next key column has `span` (TJ14), as
    /// [`range_rows`](Self::range_rows) gives them.
    pub(crate) fn range_rows_in<'v>(
        &self,
        table: &WriteTable<'_>,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
    ) -> Result<WriteRows<'_>> {
        let state = self.live_table(table)?;
        let range = key_span(
            &state.reader,
            &state.schema,
            self.folder,
            &state.name,
            prefix,
            span,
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
                Counted::new(Arc::clone(&state.counters.primary), None, range.bounds()),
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
        let removed = match self.maintained(table) {
            Some(indexes) => self.delete_indexed_range(table, &reader, &indexes, &range)?,
            None => {
                let update =
                    krummi_tree::remove_range(&mut self.inner, rows_root, interval(&range))?;
                self.apply_rows(table, update.root, RowCount::Removed(update.removed))?;
                update.removed
            }
        };
        self.count_rows(table, Rows::Deleted, removed);
        Ok(removed)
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
