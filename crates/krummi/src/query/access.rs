//! What an execution reads of a table, the same for a read and a write transaction: the table's schema, its rows by
//! key, its ranges, its indexes' rows and entries, its row count and its estimates.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use crate::table::key::Span;
use crate::table::nearest::{Among, Step};
use crate::table::value::Value;
use crate::table::{
    Condition, EntryCondition, Estimate, IndexEntry, Look, Nearest, Neighbours, ReadTable,
    RefillRows, TableRow, TableSchema, WriteTable,
};
use crate::{ReadTransaction, Result, WriteTransaction};

/// Rows of a scan, in its direction. Not part of the interface.
#[doc(hidden)]
pub trait TableRows<'t> {
    /// The next row; after a failure, nothing more.
    fn next(&mut self) -> Option<Result<TableRow<'t>>>;
    /// The next row into `row`, a row the scan gave before, whose place it takes without building another when it
    /// can: `false` at the end and after a failure, with `row` unchanged; a failure is returned once.
    fn refill(&mut self, row: &mut TableRow<'t>) -> Result<bool>;
}

/// Rows of a scan.
pub type Rows<'t> = Box<dyn TableRows<'t> + 't>;

/// A scan of rows from its front, or from its back with `back`.
struct Directed<I> {
    scan: I,
    back: bool,
}

impl<'t, I: RefillRows<'t>> TableRows<'t> for Directed<I> {
    #[inline]
    fn next(&mut self) -> Option<Result<TableRow<'t>>> {
        if self.back {
            self.scan.next_back()
        } else {
            self.scan.next()
        }
    }

    #[inline]
    fn refill(&mut self, row: &mut TableRow<'t>) -> Result<bool> {
        self.scan.refill(self.back, row)
    }
}
/// Entries of an index scan.
pub type Entries<'t> = Box<dyn Iterator<Item = Result<IndexEntry<'t>>> + 't>;

/// A transaction a query runs in. Not part of the interface: implemented by [`ReadTransaction`] and
/// [`WriteTransaction`] only.
#[doc(hidden)]
pub trait QueryTx {
    /// The identity of the store, for the misuse of a statement in another store's transaction (CU13).
    fn store_id(&self) -> u64;
    /// The store's query state.
    fn queries(&self) -> &super::QueryShared;
    /// How many samples of statistics the store read so far, by any transaction: one read while an execution plans may
    /// have been a wait of that execution (CU14).
    fn samples(&self) -> u64;
    /// The table `name`, with the failures of opening it.
    fn table<'t>(&'t self, name: &str) -> Result<Rc<dyn TableAccess<'t> + 't>>;
    /// The folder of the store, `None` for a temporary one: whether an execution can spill (CU17).
    fn folder(&self) -> Option<&std::path::Path>;
    /// The names of the tables the transaction sees, for the description of the store (CU20).
    fn table_names(&self) -> Result<Vec<String>>;
    /// The schema of the table `name`, with the failures of opening it.
    fn table_schema(&self, name: &str) -> Result<TableSchema>;
    /// The transaction's identity (PE21 of the plans and explain PRD): [`ReadTransaction::id`] or
    /// [`WriteTransaction::id`].
    fn transaction_id(&self) -> u64;
    /// The number of a new execution among the transaction's executions with a record, from 1 (PE21).
    fn next_execution(&self) -> u64;
}

/// A table opened for a query. Not part of the interface.
#[doc(hidden)]
pub trait TableAccess<'t> {
    fn schema(&self) -> Result<Cow<'_, TableSchema>>;
    fn row_count(&self) -> Result<u64>;
    fn get(&self, key: &[Value<'_>]) -> Result<Option<TableRow<'t>>>;
    fn range(&self, prefix: &[Value<'_>], span: Span<'_, '_>, reverse: bool) -> Result<Rows<'t>>;
    /// The rows of an interval of an index; of a multi-entry index too, which only the queries read (TJ14 of the text
    /// and JSON conditions PRD), a row for each of its entries in the interval.
    fn index_rows(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Rows<'t>>;
    /// The entries of an interval of an index, of a multi-entry index too, with its properties past its columns.
    fn index_entries(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Entries<'t>>;
    fn estimate(&self, condition: &Condition<'_>) -> Result<Estimate>;
    /// The estimate of the rows whose `column` starts with `start` (TJ15 of the text and JSON conditions PRD).
    fn estimate_prefix(&self, column: &str, start: &Value<'_>) -> Result<Estimate>;
    /// The rows an equality on `column` with an unknown value meets on average (PE12 of the plans and explain PRD).
    fn average_rows(&self, column: &str) -> Result<f64>;
    /// The estimate of the entries of the multi-entry index `index` that meet `condition` (TJ23 of the text and JSON
    /// conditions PRD).
    fn estimate_entries(&self, index: &str, condition: &EntryCondition<'_>) -> Result<Estimate>;
    /// Goes on with `look` at an interval of an index.
    fn look_at_index(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()>;
    /// The threshold of rows that pass of VI6: at most so many, a search through a vector index is exact.
    fn vector_threshold(&self) -> u64;
    /// Whether the vector index `index` has a generation ready (VI5).
    fn vector_generation(&self, index: &str) -> Result<bool>;
    /// The search through the vector index `index` among the rows of `among`, whose encoded primary keys the caller
    /// holds or which it tells by their rows (VQ6, VQ7 of the vectors in queries PRD), which are more than the threshold
    /// of VI6; `on_step` is told before each row it reads and of the work of the keys and of the lists.
    fn nearest_among(
        &self,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours>;
    /// How many rows have a vector, when the vector index `index` has a generation ready: the rows that pass its search
    /// without a filter (VI6); `None` without a generation ready. `on_step` is told before each row it reads.
    fn vector_rows(
        &self,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>>;
}

fn rows<'t, I: RefillRows<'t> + 't>(scan: I, reverse: bool) -> Rows<'t> {
    Box::new(Directed {
        scan,
        back: reverse,
    })
}

fn entries<'t, I>(scan: I, reverse: bool) -> Entries<'t>
where
    I: DoubleEndedIterator<Item = Result<IndexEntry<'t>>> + 't,
{
    if reverse {
        Box::new(scan.rev())
    } else {
        Box::new(scan)
    }
}

struct ReadAccess<'t, 's> {
    tx: &'t ReadTransaction<'s>,
    table: Arc<ReadTable<'s>>,
}

impl<'t> TableAccess<'t> for ReadAccess<'t, '_> {
    fn schema(&self) -> Result<Cow<'_, TableSchema>> {
        Ok(Cow::Borrowed(self.table.schema_ref()))
    }
    fn row_count(&self) -> Result<u64> {
        self.tx.row_count(&self.table)
    }
    fn get(&self, key: &[Value<'_>]) -> Result<Option<TableRow<'t>>> {
        self.tx.get_row(&self.table, key)
    }
    fn range(&self, prefix: &[Value<'_>], span: Span<'_, '_>, reverse: bool) -> Result<Rows<'t>> {
        let scan = self.tx.range_rows_in(&self.table, prefix, span)?;
        Ok(rows(scan, reverse))
    }
    fn index_rows(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Rows<'t>> {
        let scan = (self.tx).index_rows_in(&self.table, index, prefix, span, true)?;
        Ok(rows(scan, reverse))
    }
    fn index_entries(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Entries<'t>> {
        let scan = self
            .tx
            .scan_index_entries(&self.table, index, prefix, span, true)?;
        Ok(entries(scan, reverse))
    }
    fn estimate(&self, condition: &Condition<'_>) -> Result<Estimate> {
        self.tx.estimate(&self.table, condition)
    }
    fn estimate_prefix(&self, column: &str, start: &Value<'_>) -> Result<Estimate> {
        self.tx.estimate_prefix(&self.table, column, start)
    }
    fn average_rows(&self, column: &str) -> Result<f64> {
        self.tx.average_rows(&self.table, column)
    }
    fn estimate_entries(&self, index: &str, condition: &EntryCondition<'_>) -> Result<Estimate> {
        self.tx.estimate_entries(&self.table, index, condition)
    }
    fn look_at_index(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        (self.tx).look_at_index_in(&self.table, index, prefix, span, reverse, look)
    }
    fn vector_threshold(&self) -> u64 {
        self.tx.vector_threshold()
    }
    fn vector_generation(&self, index: &str) -> Result<bool> {
        self.tx.vector_generation(&self.table, index)
    }
    fn nearest_among(
        &self,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        (self.tx).nearest_among(&self.table, index, query, among, on_step)
    }
    fn vector_rows(
        &self,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>> {
        (self.tx).vector_rows(&self.table, index, on_step)
    }
}

impl QueryTx for ReadTransaction<'_> {
    fn store_id(&self) -> u64 {
        self.store.queries.id
    }
    fn transaction_id(&self) -> u64 {
        self.id()
    }
    fn next_execution(&self) -> u64 {
        self.executions
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }
    fn queries(&self) -> &super::QueryShared {
        &self.store.queries
    }
    fn samples(&self) -> u64 {
        self.store.statistics.samples()
    }
    fn table<'t>(&'t self, name: &str) -> Result<Rc<dyn TableAccess<'t> + 't>> {
        let table = {
            let mut tables = self.query_tables.lock().expect("not poisoned");
            match tables.iter().find(|(n, _)| n == name) {
                Some((_, table)) => Arc::clone(table),
                None => {
                    let table = Arc::new(self.open_table(name)?);
                    tables.push((name.to_owned(), Arc::clone(&table)));
                    table
                }
            }
        };
        Ok(Rc::new(ReadAccess { tx: self, table }))
    }
    fn folder(&self) -> Option<&std::path::Path> {
        self.folder.0
    }
    fn table_names(&self) -> Result<Vec<String>> {
        Ok(tables(self.list_trees()?))
    }
    fn table_schema(&self, name: &str) -> Result<TableSchema> {
        self.describe_table(name)
    }
}

struct WriteAccess<'t, 's> {
    tx: &'t WriteTransaction<'s>,
    table: WriteTable<'s>,
}

impl<'t> TableAccess<'t> for WriteAccess<'t, '_> {
    fn schema(&self) -> Result<Cow<'_, TableSchema>> {
        self.tx
            .with_table_schema(&self.table, |schema| Cow::Owned(schema.clone()))
    }
    fn row_count(&self) -> Result<u64> {
        self.tx.row_count(&self.table)
    }
    fn get(&self, key: &[Value<'_>]) -> Result<Option<TableRow<'t>>> {
        self.tx.get_row(&self.table, key)
    }
    fn range(&self, prefix: &[Value<'_>], span: Span<'_, '_>, reverse: bool) -> Result<Rows<'t>> {
        let scan = self.tx.range_rows_in(&self.table, prefix, span)?;
        Ok(rows(scan, reverse))
    }
    fn index_rows(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Rows<'t>> {
        let scan = (self.tx).index_rows_in(&self.table, index, prefix, span, true)?;
        Ok(rows(scan, reverse))
    }
    fn index_entries(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
    ) -> Result<Entries<'t>> {
        let scan = self
            .tx
            .scan_index_entries(&self.table, index, prefix, span, true)?;
        Ok(entries(scan, reverse))
    }
    fn estimate(&self, condition: &Condition<'_>) -> Result<Estimate> {
        self.tx.estimate(&self.table, condition)
    }
    fn estimate_prefix(&self, column: &str, start: &Value<'_>) -> Result<Estimate> {
        self.tx.estimate_prefix(&self.table, column, start)
    }
    fn average_rows(&self, column: &str) -> Result<f64> {
        self.tx.average_rows(&self.table, column)
    }
    fn estimate_entries(&self, index: &str, condition: &EntryCondition<'_>) -> Result<Estimate> {
        self.tx.estimate_entries(&self.table, index, condition)
    }
    fn look_at_index(
        &self,
        index: &str,
        prefix: &[Value<'_>],
        span: Span<'_, '_>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        (self.tx).look_at_index_in(&self.table, index, prefix, span, reverse, look)
    }
    fn vector_threshold(&self) -> u64 {
        self.tx.vector_threshold()
    }
    fn vector_generation(&self, index: &str) -> Result<bool> {
        self.tx.vector_generation(&self.table, index)
    }
    fn nearest_among(
        &self,
        index: &str,
        query: &Nearest<'_>,
        among: Among<'_>,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Neighbours> {
        (self.tx).nearest_among(&self.table, index, query, among, on_step)
    }
    fn vector_rows(
        &self,
        index: &str,
        on_step: &mut dyn FnMut(Step) -> Result<()>,
    ) -> Result<Option<u64>> {
        (self.tx).vector_rows(&self.table, index, on_step)
    }
}

impl QueryTx for WriteTransaction<'_> {
    fn store_id(&self) -> u64 {
        self.store.queries.id
    }
    fn transaction_id(&self) -> u64 {
        self.id()
    }
    fn next_execution(&self) -> u64 {
        let next = self.executions.get() + 1;
        self.executions.set(next);
        next
    }
    fn queries(&self) -> &super::QueryShared {
        &self.store.queries
    }
    fn samples(&self) -> u64 {
        self.store.statistics.samples()
    }
    fn table<'t>(&'t self, name: &str) -> Result<Rc<dyn TableAccess<'t> + 't>> {
        let table = self.open_table(name)?;
        Ok(Rc::new(WriteAccess { tx: self, table }))
    }
    fn folder(&self) -> Option<&std::path::Path> {
        self.folder.0
    }
    fn table_names(&self) -> Result<Vec<String>> {
        Ok(tables(self.list_trees()?))
    }
    fn table_schema(&self, name: &str) -> Result<TableSchema> {
        self.describe_table(name)
    }
}

/// The names of the tables among the objects of a catalog.
fn tables(objects: Vec<(String, crate::TreeKind)>) -> Vec<String> {
    objects
        .into_iter()
        .filter(|(_, kind)| *kind == crate::TreeKind::Table)
        .map(|(name, _)| name)
        .collect()
}
