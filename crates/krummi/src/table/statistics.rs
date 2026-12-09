//! Building, saving and reading the statistics of a table's columns (ST1, ST7, ST8, ST16 of the statistics PRD).
//!
//! A build reads the rows of one snapshot and gives the statistics of the table's columns that are not vectors nor JSON,
//! and of its indexes' prefixes, those of a multi-entry index over its entries (TJ23 of the text and JSON conditions
//! PRD), with the snapshot's row count and modification counter. Saving keeps, per column, the statistics of the latest
//! snapshot: it drops a build of a column that no longer exists, of a table that is no longer the same or was emptied
//! after the build's snapshot, and one older than the statistics already saved (ST6, N8).

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use super::catalog::{ReadTable, WriteTable};
use super::estimate::Target;
use super::index::{EntryLayout, Kind};
use super::ivf::Rng;
use super::key::KeyColumn;
use super::rows::{StoredLen, TableRow, Versions};
use super::schema::{SchemaColumn, TableSchema, TableStats};
use super::stats::{
    self, ColumnStats, Gather, WHOLE, column_key, element_column, has_stats, prefix_key,
};
use super::value::{ColumnType, Value};
use crate::{
    Error, Folder, ReadTransaction, Result, SchemaDifference, SchemaRule, Store, WriteTransaction,
};
use krummi_tx::try_reserve;

#[cfg(test)]
#[path = "statistics_tests.rs"]
mod tests;

/// The statistics of a column as a transaction sees them (ST16), in a copy of the application's.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnStatistics {
    /// The table's rows in the snapshot the statistics were built from.
    pub origin_rows: u64,
    /// The rows read to build them: all of them, up to 30,000 (ST1).
    pub rows_read: u64,
    /// The table's modification counter in that snapshot (ST4).
    pub origin_counter: u64,
    /// Whether they are stale for the transaction (ST5).
    pub stale: bool,
    pub null_fraction: f64,
    /// The fraction of large values, `string` or `bytes` of more than 2,048 bytes; zero in other columns.
    pub large_fraction: f64,
    /// The estimated distinct values that are not null.
    pub distinct: f64,
    /// The most frequent values and their fractions, from the most frequent; equal fractions in the column's order.
    pub frequent: Vec<(Value<'static>, f64)>,
    /// The histogram of the other values that are not null, in the column's order.
    pub histogram: Vec<HistogramBucket>,
}

/// The statistics of a prefix of an index's key (ST16, ST17), in a copy of the application's.
#[derive(Debug, Clone, PartialEq)]
pub struct PrefixStatistics {
    /// The key columns of the prefix, from the first.
    pub columns: usize,
    pub origin_rows: u64,
    pub rows_read: u64,
    pub origin_counter: u64,
    pub stale: bool,
    /// The estimated distinct combinations of the prefix's values, a null counting as a value.
    pub distinct: f64,
    /// The most frequent combinations, in the order of the prefix's columns, and their fractions.
    pub frequent: Vec<(Vec<Value<'static>>, f64)>,
}

/// A bucket of a [`ColumnStatistics`] histogram.
#[derive(Debug, Clone, PartialEq)]
pub struct HistogramBucket {
    /// The greatest value of the bucket, or a prefix of it when `shortened`.
    pub upper: Value<'static>,
    pub fraction: f64,
    pub shortened: bool,
}

/// The statistics a build gave: of the table `table` and its columns, by identity.
#[derive(Clone)]
pub(crate) struct Built {
    pub table: u64,
    /// The table's name in the snapshot.
    pub name: String,
    pub columns: Vec<(u64, Arc<ColumnStats>)>,
    /// The index prefixes', by index identity and number of key columns (ST17).
    pub prefixes: Vec<((u64, u8), Arc<ColumnStats>)>,
    /// The id of the last commit its snapshot sees; an emptying or deletion of the table it does not see makes it
    /// invalid (ST8).
    pub epoch: u64,
    /// The pages of value runs it read, for the test hook of ST14.
    pub pages: u64,
    /// The rows whose value of each column it read, by column identity, for the test hook of TJ22 of the text and JSON
    /// conditions PRD.
    pub columns_read: Vec<(u64, u64)>,
}

impl Built {
    /// Records the id of the last commit its snapshot sees, in it and in each of its statistics.
    pub(crate) fn stamp(&mut self, txid: u64) {
        self.epoch = txid;
        for (_, stats) in &mut self.columns {
            Arc::make_mut(stats).snapshot = txid;
        }
        for (_, stats) in &mut self.prefixes {
            Arc::make_mut(stats).snapshot = txid;
        }
    }
}

/// The column `name` of `schema` that statistics are asked for: a column name of 1 to 1,024 bytes, of the table, not a
/// vector (ST12) nor JSON (JS10 of the JSON columns PRD).
pub(crate) fn stats_column<'c>(
    folder: Folder<'_>,
    table: &str,
    schema: &'c TableSchema,
    name: &str,
) -> Result<&'c SchemaColumn> {
    folder.check_column_name(name)?;
    let Some(column) = schema.columns().iter().find(|c| c.name == name) else {
        return Err(Error::DifferentSchema {
            folder: folder.owned(),
            table: table.to_owned(),
            column: Some(name.to_owned()),
            difference: SchemaDifference::MissingColumn,
            expected: "a column".into(),
            found: "no column".into(),
        });
    };
    if !has_stats(&column.ty) {
        return Err(Error::InvalidSchema {
            folder: folder.owned(),
            table: table.to_owned(),
            column: Some(name.to_owned()),
            rule: match column.ty {
                ColumnType::Json => SchemaRule::JsonColumn,
                _ => SchemaRule::VectorColumn,
            },
            index: None,
        });
    }
    Ok(column)
}

/// A uniform sample of at most `cap` of the items offered, with the count of all of them (reservoir sampling, Vitter's
/// algorithm R), from a deterministic generator.
struct Reservoir {
    cap: usize,
    kept: Vec<Vec<u8>>,
    seen: u64,
    rng: Rng,
}

impl Reservoir {
    fn new(cap: usize, seed: u64) -> Reservoir {
        Reservoir {
            cap,
            kept: Vec::new(),
            seen: 0,
            rng: Rng::new(seed),
        }
    }

    /// Counts an item of `len` bytes and keeps it, written by `write`, when the sample takes it; it fails with out of
    /// memory when the system does not give the memory of keeping it (P13).
    fn offer(&mut self, len: usize, write: impl FnOnce(&mut Vec<u8>)) -> Result<()> {
        self.seen += 1;
        let at = if self.kept.len() < self.cap {
            self.kept.len()
        } else {
            // The item replaces one kept with probability cap / seen.
            match usize::try_from(self.rng.below(self.seen)) {
                Ok(at) if at < self.cap => at,
                _ => return Ok(()),
            }
        };
        let mut item = Vec::new();
        try_reserve(&mut item, len)?;
        write(&mut item);
        if at == self.kept.len() {
            try_reserve(&mut self.kept, 1)?;
            self.kept.push(item);
        } else {
            self.kept[at] = item;
        }
        Ok(())
    }

    /// The items offered.
    fn seen(&self) -> u64 {
        self.seen
    }

    /// The items kept.
    fn into_kept(self) -> Vec<Vec<u8>> {
        self.kept
    }
}

/// What a build gathers for a multi-entry index (TJ23 of the text and JSON conditions PRD): the entries of the rows
/// read, computed as a write computes them, a uniform sample of at most [`stats::ENTRIES`] of them, and their count.
struct EntryGathers {
    index: u64,
    layout: EntryLayout,
    /// The places in schema order of the columns its entries are computed from: its ordinary key columns and its JSON
    /// column.
    places: Vec<usize>,
    entries: Reservoir,
}

/// The multi-entry indexes of `schema`, each with what a build gathers for it.
fn entry_gathers(schema: &TableSchema) -> Vec<EntryGathers> {
    let place = |id: u64| {
        schema
            .column_position(id)
            .expect("an index names live columns")
    };
    (schema.indexes().iter())
        .filter_map(|index| {
            let elements = index.elements.as_ref()?;
            let layout = EntryLayout::new(schema, index);
            let places = (index.key.iter().map(|k| place(k.id)))
                .chain(std::iter::once(place(elements.id)))
                .collect();
            Some(EntryGathers {
                index: index.id,
                layout,
                places,
                entries: Reservoir::new(stats::ENTRIES, index.id),
            })
        })
        .collect()
}

impl EntryGathers {
    /// Counts the entries of `row`, which a write gives it, unless reading it panics, which leaves the row out (ST1).
    fn add<S: krummi_tree::PageSource + ?Sized>(
        &mut self,
        tx: &S,
        row: &TableRow<'_>,
    ) -> Result<()> {
        let Kind::MultiEntry(multi) = self.layout.kind() else {
            unreachable!("a multi-entry index")
        };
        let parts = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // The primary key adds nothing to the entries' properties; a stored row's entries fit with it (IX10).
            let value = |i| row.value(i).unwrap_or(Value::Null);
            multi.key_parts(tx, &value, 0)
        }));
        let parts = match parts {
            Ok(parts) => parts?,
            Err(_) => return Ok(()),
        };
        // A stored row's entries are never over the maximum of a key: a write checked them.
        let Ok((prefix, parts)) = parts else {
            return Ok(());
        };
        for part in &parts {
            // Memory the system does not give fails a write as any of its operations (ST7, T11).
            self.entries
                .offer(prefix.len() + part.len(), |entry| {
                    entry.extend_from_slice(&prefix);
                    entry.extend_from_slice(part);
                })
                .map_err(|error| tx.fail(error))?;
        }
        Ok(())
    }

    /// The statistics of the index's prefixes of 1 key column up to all, in that order, from the entries kept, of
    /// `read` rows of a snapshot of `rows` rows and counter `counter`, or `None` once `cancel` says so. The prefixes
    /// are copied in `tx`'s fallible way (P13, T11).
    fn finish<S: krummi_tree::PageSource + ?Sized>(
        self,
        tx: &S,
        rows: u64,
        read: u64,
        counter: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<ColumnStats>>> {
        let Kind::MultiEntry(multi) = self.layout.kind() else {
            unreachable!("a multi-entry index")
        };
        let key = multi.key();
        // The first column's values as the statistics of a column keep them, folded by its collation (IC8).
        let element = KeyColumn {
            collation: key[0].collation,
            ..KeyColumn::primary(key[0].ty)
        };
        let mut first = Gather::of(element);
        let mut combinations: Vec<Gather> = (2..=key.len()).map(|_| Gather::of(element)).collect();
        let seen = self.entries.seen();
        let kept = self.entries.into_kept();
        let counts = (seen, kept.len() as u64);
        for entry in kept {
            let mut rest = &entry[..];
            for (at, column) in key.iter().enumerate() {
                let Some(value) = column.decode(&mut rest) else {
                    break;
                };
                if at == 0 {
                    first.add(&value);
                } else {
                    let len = entry.len() - rest.len();
                    combinations[at - 1].add_element(krummi_tree::copy(tx, &entry[..len])?);
                }
            }
        }
        Ok((std::iter::once(first).chain(combinations).enumerate())
            .map(|(at, gather)| gather.finish_entries(rows, read, counts, counter, at == 0, cancel))
            .collect())
    }
}

/// Builds the statistics of the columns of `schema` (only `only` when given) from `rows`, the rows of a snapshot of
/// `tx` that has `count` rows and the modification counter `counter`, and those of its indexes' prefixes when every
/// column is asked for: the entries of a multi-entry index are computed from its columns, read whole (TJ23 of the text
/// and JSON conditions PRD).
#[expect(
    clippy::too_many_arguments,
    reason = "what a build reads: the table, its schema, the snapshot's counts and the cancel check"
)]
pub(crate) fn build<'r, S: krummi_tree::PageSource + ?Sized>(
    tx: &S,
    table: u64,
    name: &str,
    schema: &TableSchema,
    only: Option<u64>,
    count: u64,
    counter: u64,
    rows: impl Iterator<Item = Result<TableRow<'r>>>,
    cancel: &dyn Fn() -> bool,
) -> Result<Built> {
    let wanted: Vec<(usize, &SchemaColumn)> = (schema.columns().iter().enumerate())
        .filter(|(_, c)| has_stats(&c.ty) && only.is_none_or(|id| id == c.id))
        .collect();
    let mut gathers: Vec<Gather> = wanted.iter().map(|(_, c)| Gather::new(c)).collect();
    // The prefixes of 2 or more key columns of every index, unless one column is asked for (ST17).
    let prefixes: Vec<(u64, Vec<(usize, KeyColumn)>)> = if only.is_some() {
        Vec::new()
    } else {
        // A multi-entry index's statistics are of its entries, not its rows (TJ23): [`EntryGathers`] builds them.
        (schema.indexes().iter())
            .filter(|index| index.key.len() >= 2 && !index.is_multi_entry())
            .map(|index| {
                let key = (index.key.iter())
                    .map(|k| {
                        let at = (schema.columns().iter())
                            .position(|c| c.id == k.id)
                            .expect("an index names live columns");
                        let column = &schema.columns()[at];
                        (
                            at,
                            KeyColumn {
                                ty: column.ty,
                                direction: k.direction,
                                nulls: k.nulls,
                                nullable: true,
                                collation: column.collation.unwrap_or_default(),
                            },
                        )
                    })
                    .collect();
                (index.id, key)
            })
            .collect()
    };
    let mut combinations: Vec<Vec<Gather>> = (prefixes.iter())
        .map(|(_, key)| {
            (2..=key.len())
                .map(|_| Gather::new(&schema.columns()[key[0].0]))
                .collect()
        })
        .collect();
    let mut entry_indexes = if only.is_some() {
        Vec::new()
    } else {
        entry_gathers(schema)
    };
    let mut read = 0;
    let mut pages_read = 0;
    let mut columns_read = vec![0u64; schema.columns().len()];
    let cancelled = || Built {
        table,
        name: name.to_owned(),
        columns: Vec::new(),
        prefixes: Vec::new(),
        epoch: 0,
        pages: 0,
        columns_read: Vec::new(),
    };
    for row in rows {
        if cancel() {
            // The caller drops a cancelled build: no gathering is finished.
            return Ok(cancelled());
        }
        let row = row?;
        read += 1;
        // The pages of a row stored in a run that this build reads: those before its values, and those of every column
        // read; and which columns it read.
        let mut pages: Vec<usize> = Vec::new();
        let mut seen = vec![false; columns_read.len()];
        let mut touch = |position: usize| {
            pages.extend(row.run_pages(position).into_iter().flatten());
            seen[position] = true;
        };
        // A row read by the pages it uses, without the run's checksum, may be malformed: each column is classified
        // before it is read, a large value or a malformed one counts as large and is not read, and a read that panics
        // leaves only that column or prefix out (ST1: a damaged run never ends in a panic). The guards need unwinding:
        // built with `panic = "abort"`, such a panic ends the process. The workspace's profiles set no `panic`, so it
        // unwinds.
        for ((position, column), gather) in wanted.iter().zip(&mut gathers) {
            let text = matches!(column.ty, ColumnType::String | ColumnType::Bytes);
            match row.stored_len(*position) {
                StoredLen::Invalid => gather.add_large(),
                StoredLen::Len(len) if text && len > stats::LARGE => gather.add_large(),
                _ => {
                    touch(*position);
                    let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        row.value(*position)
                    }));
                    match value.ok().flatten() {
                        // A default is borrowed from the catalog: `add` measures it before reading it (R20).
                        Some(value) => gather.add(&value),
                        None => gather.add_large(),
                    }
                }
            }
        }
        // A prefix reads its key columns up to the first one whose stored text or bytes are large (ST1), which is not
        // read: a `ci_ai` text over the maximum can fold into an index key (IC8 of the collation PRD). The prefixes
        // that hold that column count the row as large.
        let readable: Vec<usize> = (prefixes.iter())
            .map(|(_, key)| {
                let large = |(position, column): &(usize, KeyColumn)| {
                    let text = matches!(column.ty, ColumnType::String | ColumnType::Bytes);
                    match row.stored_len(*position) {
                        StoredLen::Invalid => true,
                        StoredLen::Len(len) => text && len > stats::LARGE,
                        // A column added after the row reads its default, borrowed from the catalog, measured as a
                        // stored value is, by its original length, before it is folded. A folded form over the
                        // maximum never reaches an index key (IC7), so the original length is the whole test.
                        StoredLen::NotStored => {
                            let value = row.value(*position).unwrap_or(Value::Null);
                            text && stats::text_len(&value) > stats::LARGE
                        }
                    }
                };
                key.iter().position(large).unwrap_or(key.len())
            })
            .collect();
        for ((_, key), &readable) in prefixes.iter().zip(&readable) {
            for (position, _) in &key[..readable] {
                touch(*position);
            }
        }
        // The columns a multi-entry index's entries are computed from, its JSON column whole: a sample that has such an
        // index reads a row in a run whole and checked (TJ23).
        for gathers in &entry_indexes {
            for &position in &gathers.places {
                touch(position);
            }
        }
        if !entry_indexes.is_empty() {
            pages.extend(row.run_all_pages().into_iter().flatten());
        }
        for (count, seen) in columns_read.iter_mut().zip(seen) {
            *count += u64::from(seen);
        }
        if let Some(metadata) = row.run_metadata_pages() {
            // What comes before the values is read for every row: the header, the fixed part and the offsets.
            pages.extend(metadata);
            pages.sort_unstable();
            pages.dedup();
            pages_read += pages.len() as u64;
        }
        for (((_, key), &readable), gathers) in
            (prefixes.iter().zip(&readable)).zip(&mut combinations)
        {
            // The combination of each prefix of two or more readable columns, in the index's encoding.
            let encoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut element = Vec::new();
                let mut combinations = Vec::with_capacity(key.len());
                for (at, (position, column)) in key[..readable].iter().enumerate() {
                    // A stored value always encodes in its column's key encoding.
                    let _ =
                        column.encode(&row.value(*position).unwrap_or(Value::Null), &mut element);
                    if at >= 1 {
                        combinations.push(element.clone());
                    }
                }
                combinations
            }));
            // A read that panics leaves this index's prefixes out for the row (ST1).
            let Ok(combinations) = encoded else {
                continue;
            };
            let read = combinations.len();
            for (combination, gather) in combinations.into_iter().zip(gathers.iter_mut()) {
                gather.add_element(combination);
            }
            // The longer prefixes hold the large column, which was not read: they count the row as large.
            if readable < key.len() {
                for gather in gathers.iter_mut().skip(read) {
                    gather.add_large();
                }
            }
        }
        for gathers in &mut entry_indexes {
            gathers.add(tx, &row)?;
        }
    }
    // Each gathering finishes only while the build is not cancelled (R12 of the code review).
    let mut columns = Vec::with_capacity(wanted.len());
    for ((_, column), gather) in wanted.iter().zip(gathers) {
        match gather.finish(count, read, counter, cancel) {
            Some(stats) => columns.push((column.id, Arc::new(stats))),
            None => return Ok(cancelled()),
        }
    }
    let mut finished = Vec::new();
    for ((index, _), gathers) in prefixes.iter().zip(combinations) {
        for (at, gather) in gathers.into_iter().enumerate() {
            let k = u8::try_from(at + 2).expect("at most 32 key columns");
            match gather.finish_combinations(count, read, counter, cancel) {
                Some(stats) => finished.push(((*index, k), Arc::new(stats))),
                None => return Ok(cancelled()),
            }
        }
    }
    // A multi-entry index's prefixes of 1 column up to all, of its entries (TJ23).
    for gathers in entry_indexes {
        let index = gathers.index;
        let Some(prefixes) = gathers.finish(tx, count, read, counter, cancel)? else {
            return Ok(cancelled());
        };
        for (at, stats) in prefixes.into_iter().enumerate() {
            let k = u8::try_from(at + 1).expect("at most 32 key columns");
            finished.push(((index, k), Arc::new(stats)));
        }
    }
    let columns_read = (schema.columns().iter().zip(columns_read))
        .filter(|(_, count)| *count > 0)
        .map(|(column, count)| (column.id, count))
        .collect();
    Ok(Built {
        table,
        name: name.to_owned(),
        columns,
        prefixes: finished,
        epoch: 0,
        pages: pages_read,
        columns_read,
    })
}

/// The statistics of the column `column` in the statistics tree of `stats`, as `tx` sees it, or `None`; damage of the
/// tree's root page when they do not decode.
pub(crate) fn stored<S: krummi_tree::PageSource + ?Sized>(
    tx: &S,
    stats: TableStats,
    column: u64,
) -> Result<Option<ColumnStats>> {
    stored_at(tx, stats, &column_key(column))
}

/// The statistics of the prefix of `columns` key columns of the index `index`, as [`stored`] (ST17).
pub(crate) fn stored_prefix<S: krummi_tree::PageSource + ?Sized>(
    tx: &S,
    stats: TableStats,
    index: u64,
    columns: u8,
) -> Result<Option<ColumnStats>> {
    stored_at(tx, stats, &prefix_key(index, columns))
}

fn stored_at<S: krummi_tree::PageSource + ?Sized>(
    tx: &S,
    stats: TableStats,
    key: &[u8],
) -> Result<Option<ColumnStats>> {
    if stats.root == 0 {
        return Ok(None);
    }
    let Some(bytes) = krummi_tree::get(tx, stats.root, key)? else {
        return Ok(None);
    };
    let found = ColumnStats::decode(bytes).ok_or_else(|| tx.damaged(stats.root))?;
    Ok((found.counter >= stats.emptied).then_some(found))
}

/// The application's copy of `found`, statistics of a column of `column`'s type, for a transaction that sees the
/// counter `seen`.
pub(crate) fn statistics(
    column: &SchemaColumn,
    found: &ColumnStats,
    seen: u64,
) -> ColumnStatistics {
    let key = element_column(column);
    let value = |element: &[u8]| key.decode(&mut &element[..]).unwrap_or(Value::Null);
    ColumnStatistics {
        origin_rows: found.rows,
        rows_read: found.read,
        origin_counter: found.counter,
        stale: stats::is_stale(found.rows, found.counter, seen),
        null_fraction: found.nulls,
        large_fraction: found.large,
        distinct: found.distinct,
        frequent: (found.frequent.iter())
            .map(|(element, fraction)| (value(element), *fraction))
            .collect(),
        histogram: (found.histogram.iter())
            .map(|bucket| HistogramBucket {
                upper: value(&bucket.upper),
                fraction: bucket.fraction,
                shortened: bucket.shortened,
            })
            .collect(),
    }
}

/// What a transaction sees of a table for reading its statistics.
pub(crate) struct Seen<'a> {
    pub name: &'a str,
    pub schema: &'a TableSchema,
    pub stats: TableStats,
}

/// The statistics of the prefixes of the index `index` of the table `seen` that `lookup` gives a transaction, by index
/// identity and number of key columns (see [`ReadTransaction::index_statistics`]).
fn index_statistics(
    folder: Folder<'_>,
    seen: &Seen<'_>,
    index: &str,
    lookup: &dyn Fn(u64, u8) -> Result<Option<Arc<ColumnStats>>>,
) -> Result<Option<Vec<PrefixStatistics>>> {
    let (table_name, table_schema, table_stats) = (seen.name, seen.schema, seen.stats);
    folder.check_index_name(index)?;
    let Some(found) = table_schema.indexes().iter().find(|i| i.name == index) else {
        return Err(Error::DifferentIndex {
            folder: folder.owned(),
            table: table_name.to_owned(),
            index: index.to_owned(),
            difference: SchemaDifference::MissingIndex,
            expected: "an index".into(),
            found: "no index".into(),
        });
    };
    // The statistics of a multi-entry index are of its entries, which this read does not give (TJ23 of the text and
    // JSON conditions PRD).
    if found.is_multi_entry() {
        return Ok(None);
    }
    let mut prefixes = Vec::new();
    for k in 2..=found.key.len() {
        let columns = u8::try_from(k).expect("at most 32 key columns");
        let newest = lookup(found.id, columns)?;
        if let Some(stats) = newest {
            let keys: Vec<KeyColumn> = (found.key[..k].iter())
                .map(|key| {
                    let column = (table_schema.columns().iter())
                        .find(|c| c.id == key.id)
                        .expect("an index names live columns");
                    KeyColumn {
                        ty: column.ty,
                        direction: key.direction,
                        nulls: key.nulls,
                        nullable: true,
                        collation: column.collation.unwrap_or_default(),
                    }
                })
                .collect();
            prefixes.push(PrefixStatistics {
                columns: k,
                origin_rows: stats.rows,
                rows_read: stats.read,
                origin_counter: stats.counter,
                stale: stats::is_stale(stats.rows, stats.counter, table_stats.counter),
                distinct: stats.distinct,
                frequent: (stats.frequent.iter())
                    .map(|(element, fraction)| {
                        let mut rest = &element[..];
                        let values = (keys.iter())
                            .map(|key| key.decode(&mut rest).unwrap_or(Value::Null))
                            .collect();
                        (values, *fraction)
                    })
                    .collect(),
            });
        }
    }
    Ok((!prefixes.is_empty()).then_some(prefixes))
}

/// The rows of a sample of the rows tree `at` of more than 30,000 rows: whole leaves reached at random from `seed`,
/// about 30,000 rows, decoded by `reader`, until `cancel` says so (ST1, ST10). With `checked`, a row in a value run is
/// read whole, checking the run (G6), as the entries of a multi-entry index need it (TJ23 of the text and JSON
/// conditions PRD): damage of the run is the row's failure.
pub(crate) fn sampled_rows<'t, S: krummi_tree::PageSource + ?Sized>(
    tx: &'t S,
    reader: &'t Arc<super::rows::Reader>,
    at: super::rows::At<'_>,
    seed: u64,
    (whole, checked): (bool, bool),
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Result<TableRow<'t>>>> {
    let mut versions = Versions::default();
    let mut rows = Vec::new();
    let mut visit = |key: &'t [u8], bytes: &'t [u8]| {
        let bytes = if checked && bytes.len() > krummi_tree::max_inline_value(key.len()) {
            match krummi_tree::get(tx, at.rows_root, key) {
                Ok(found) => found.unwrap_or(bytes),
                Err(error) => {
                    rows.push(Err(error));
                    return Ok(!cancel());
                }
            }
        } else {
            bytes
        };
        rows.push(reader.decode(
            tx,
            super::rows::At { ..at },
            &mut versions,
            Cow::Borrowed(key),
            bytes,
            false,
        ));
        Ok(!cancel())
    };
    if whole {
        krummi_tree::for_each_unchecked(tx, at.rows_root, &mut visit)?;
    } else {
        krummi_tree::sample_leaves(tx, at.rows_root, WHOLE, seed, &mut visit)?;
    }
    Ok(rows)
}

/// Whether a build of the statistics of `schema`, of its column `only` when given, computes the entries of a
/// multi-entry index, so that it reads rows in runs whole and checked (TJ23).
fn reads_entries(schema: &TableSchema, only: Option<u64>) -> bool {
    only.is_none() && schema.indexes().iter().any(|index| index.is_multi_entry())
}

/// The number of key columns of the index `index` among `indexes`, or 0.
fn indexes_len(indexes: &[(u64, usize)], index: u64) -> usize {
    (indexes.iter())
        .find(|(id, _)| *id == index)
        .map_or(0, |(_, len)| *len)
}

impl ReadTransaction<'_> {
    /// The statistics of the column `column` of `table` that the transaction sees, or `None` (ST16): those the store
    /// shares, or its own where it could not share what it sampled (EC1, EC3 of the shared statistics PRD). It samples
    /// nothing and asks for no work, reads no page of the rows or the indexes, and fails with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for a column name of other than 1 to 1,024 bytes,
    /// [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema) for a column the table does not have and
    /// [`ErrorKind::InvalidSchema`](crate::ErrorKind::InvalidSchema) for a vector column (ST12), and then with the
    /// class of a failure to read the saved statistics from the store (EC5).
    pub fn column_statistics(
        &self,
        table: &ReadTable<'_>,
        column: &str,
    ) -> Result<Option<ColumnStatistics>> {
        self.check_table(table)?;
        let column = stats_column(self.folder, &table.name, &table.schema, column)?;
        let found = self
            .used_statistics(table, Target::Column(column.id), false)?
            .0;
        Ok(found.map(|found| statistics(column, &found, table.stats.counter)))
    }

    /// The statistics of the prefixes of 2 key columns up to all of the index `index` of `table` that the transaction
    /// sees, in that order, or `None` when it sees none of them or the index has one key column (ST16). Fails with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for an index name of other than 1 to 1,024 bytes and
    /// with [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema) for an index the table does not have,
    /// and then as [`column_statistics`](Self::column_statistics) when reading the saved statistics fails.
    pub fn index_statistics(
        &self,
        table: &ReadTable<'_>,
        index: &str,
    ) -> Result<Option<Vec<PrefixStatistics>>> {
        self.check_table(table)?;
        let seen = Seen {
            name: &table.name,
            schema: &table.schema,
            stats: table.stats,
        };
        let lookup = |index, k| {
            Ok(self
                .used_statistics(table, Target::Prefix(index, k), false)?
                .0)
        };
        index_statistics(self.folder, &seen, index, &lookup)
    }

    /// Builds the statistics of `table`, or of its column `column`, from the transaction's snapshot.
    pub(crate) fn build_statistics(
        &self,
        table: &ReadTable<'_>,
        column: Option<&str>,
    ) -> Result<Built> {
        self.build_statistics_until(table, column, &|| false)
    }

    /// [`build_statistics`](Self::build_statistics), reading no more rows once `cancel` says so (ST10): the build is
    /// then of part of the sample, and the caller drops it.
    pub(crate) fn build_statistics_until(
        &self,
        table: &ReadTable<'_>,
        column: Option<&str>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Built> {
        let only = column
            .map(|name| stats_column(self.folder, &table.name, &table.schema, name).map(|c| c.id))
            .transpose()?;
        let count = self.row_count(table)?;
        self.store.statistics.sampled();
        let mut built = self.build_rows(table, only, count, cancel)?;
        built.stamp(self.inner.snapshot_txid());
        self.store.statistics.read_pages(built.pages);
        self.store.statistics.read_columns(&built);
        Ok(built)
    }

    /// The rows part of [`build_statistics_until`](Self::build_statistics_until).
    fn build_rows(
        &self,
        table: &ReadTable<'_>,
        only: Option<u64>,
        count: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Built> {
        // Read whole up to 30,000 rows, by whole leaves reached at random above, with runs read by the pages used (ST1).
        let reader = &self
            .readers
            .keep(table.history, || Arc::clone(&table.reader))
            .reader;
        let rows = sampled_rows(
            &self.inner,
            reader,
            table.at(),
            self.store.statistics.seed(),
            (count <= WHOLE, reads_entries(&table.schema, only)),
            cancel,
        )?;
        build(
            &self.inner,
            table.id,
            &table.name,
            &table.schema,
            only,
            count,
            table.stats.counter,
            rows.into_iter(),
            cancel,
        )
    }
}

impl WriteTransaction<'_> {
    /// The statistics of the column `column` of `table` that the transaction sees, with the failures of
    /// [`ReadTransaction::column_statistics`]; a handle of a deleted table fails with
    /// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound).
    pub fn column_statistics(
        &self,
        table: &WriteTable<'_>,
        column: &str,
    ) -> Result<Option<ColumnStatistics>> {
        self.check_write_table(table)?;
        self.folder.check_column_name(column)?;
        let state = self.live_table(table)?;
        let column = stats_column(self.folder, &state.name, &state.schema, column)?.clone();
        let counter = state.stats.counter;
        drop(state);
        let found = self
            .used_statistics(table, Target::Column(column.id), false)?
            .0;
        Ok(found.map(|found| statistics(&column, &found, counter)))
    }

    /// The statistics of the prefixes of the index `index` of `table` that the transaction sees, with the failures
    /// of [`ReadTransaction::index_statistics`] (ST16).
    pub fn index_statistics(
        &self,
        table: &WriteTable<'_>,
        index: &str,
    ) -> Result<Option<Vec<PrefixStatistics>>> {
        self.check_write_table(table)?;
        self.folder.check_index_name(index)?;
        let state = self.live_table(table)?;
        let seen = Seen {
            name: &state.name,
            schema: &state.schema,
            stats: state.stats,
        };
        let lookup = |index, k| {
            Ok(self
                .used_statistics(table, Target::Prefix(index, k), false)?
                .0)
        };
        index_statistics(self.folder, &seen, index, &lookup)
    }

    /// Analyzes `table`, or its column `column`, in this write (ST7): builds the statistics from what the write sees,
    /// its changes included, with the counter of its view, and saves them in it, without asking for another turn. An
    /// abort leaves them as they were. It is a change for T10 when it saves, and ends the earlier references even when
    /// it fails (E16). Its failures are those of [`column_statistics`](Self::column_statistics), then those of
    /// reading the rows and writing the pages, the write's (T11).
    pub fn analyze(&mut self, table: &WriteTable<'_>, column: Option<&str>) -> Result<()> {
        self.check_write_table(table)?;
        if let Some(column) = column {
            self.folder.check_column_name(column)?;
        }
        let built = {
            let state = self.live_table(table)?;
            let only = column
                .map(|name| {
                    stats_column(self.folder, &state.name, &state.schema, name).map(|c| c.id)
                })
                .transpose()?;
            let (schema, count, counter) = (state.schema.clone(), state.count, state.stats.counter);
            let name = state.name.clone();
            drop(state);
            self.store.statistics.sampled();
            self.build_own(table, &name, &schema, only, count, counter)?
        };
        self.save_statistics(table, built)
    }

    /// Builds the statistics of `table`, named `name` with `schema`, from what this write sees: whole up to 30,000
    /// rows, by a sample above (ST1, ST7).
    pub(crate) fn build_own(
        &self,
        table: &WriteTable<'_>,
        name: &str,
        schema: &TableSchema,
        only: Option<u64>,
        count: u64,
        counter: u64,
    ) -> Result<Built> {
        // The commit this write started from: every retirement before it, under the turn, is in its view.
        let epoch = self.inner.snapshot_txid();
        let (rows_root, reader) = self.live_rows(table)?;
        let history = self.live_table(table)?.at().history;
        let at = super::rows::At {
            name,
            rows_root,
            history,
        };
        let rows = sampled_rows(
            &self.inner,
            &reader,
            at,
            self.store.statistics.seed(),
            (count <= WHOLE, reads_entries(schema, only)),
            &|| false,
        )?;
        let mut built = build(
            &self.inner,
            table.id,
            name,
            schema,
            only,
            count,
            counter,
            rows.into_iter(),
            &|| false,
        )?;
        built.stamp(epoch);
        self.store.statistics.read_pages(built.pages);
        self.store.statistics.read_columns(&built);
        Ok(built)
    }

    /// Saves the columns of `built` in the statistics tree of `table`, each unless its column no longer exists, the
    /// table was emptied after the build's snapshot, or the tree has statistics of the column of a later snapshot
    /// (ST6). A build of another table, or of a deleted one, saves nothing.
    pub(crate) fn save_statistics(&mut self, table: &WriteTable<'_>, built: Built) -> Result<()> {
        if !self.store.statistics.valid(built.table, built.epoch) {
            // Sampled before a committed change retired the table's statistics (ST8).
            return Ok(());
        }
        let (stats, columns, indexes) = {
            let state = self.live_table(table)?;
            if state.id() != built.table {
                return Ok(());
            }
            let columns: Vec<u64> = state.schema.columns().iter().map(|c| c.id).collect();
            // A multi-entry index's key goes on with its properties (TJ23).
            let indexes: Vec<(u64, usize)> = (state.schema.indexes().iter())
                .map(|index| {
                    let properties = index.elements.as_ref().map_or(0, |e| e.keys.len());
                    (index.id, index.key.len() + properties)
                })
                .collect();
            (state.stats, columns, indexes)
        };
        let entries = (built.columns.into_iter())
            .filter(|(column, _)| columns.contains(column))
            .map(|(column, found)| (Target::Column(column), column_key(column).to_vec(), found))
            .chain(
                (built.prefixes.into_iter())
                    .filter(|((index, k), _)| {
                        indexes.contains(&(*index, indexes_len(&indexes, *index)))
                            && indexes_len(&indexes, *index) >= usize::from(*k)
                    })
                    .map(|((index, k), found)| {
                        (
                            Target::Prefix(index, k),
                            prefix_key(index, k).to_vec(),
                            found,
                        )
                    }),
            );
        let mut root = stats.root;
        let mut saved = Vec::new();
        for (target, key, found) in entries {
            if found.counter < stats.emptied {
                continue;
            }
            let current = TableStats { root, ..stats };
            if stored_at(&self.inner, current, &key)?
                .is_some_and(|saved| saved.counter > found.counter)
            {
                continue;
            }
            if root == 0 {
                root = krummi_tree::create(&mut self.inner)?;
            }
            root = krummi_tree::set(&mut self.inner, root, &key, &found.encode())?.root;
            saved.push((target, found));
        }
        if root != stats.root {
            self.set_stats_root(table, root);
        }
        // What it saved is what this write uses (EC1), and its commit shares it (EC2).
        let private = self.private_statistics.get_mut();
        let state = (self.tables.get_mut().get_mut(built.table)).expect("a live table");
        for (target, found) in saved {
            private.insert((built.table, target), found);
            if !state.saved.contains(&target) {
                state.saved.push(target);
            }
        }
        Ok(())
    }
}

impl Store {
    /// Analyzes the table `table`, or its column `column`, outside any transaction (ST7): builds the statistics from a
    /// new snapshot, then saves them with a short write of its own that waits for its turn like any write (T4), and
    /// returns when they are saved or dropped (ST6). Fails at once with [`ErrorKind::Misuse`](crate::ErrorKind::Misuse)
    /// on a thread that has a write open on this store (T5), then with the failures of
    /// [`ReadTransaction::column_statistics`], [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound) and
    /// [`ErrorKind::DifferentTreeType`](crate::ErrorKind::DifferentTreeType) for the table, those of reading the
    /// rows, and those of the write and its commit.
    pub fn analyze(&self, table: &str, column: Option<&str>) -> Result<()> {
        self.analyze_within(table, column, None)
    }

    /// Like [`Store::analyze`], but waits for the write turn at most `limit`, counted from the end of the sampling,
    /// with the rules of [`Store::write_with_timeout`].
    pub fn analyze_with_timeout(
        &self,
        table: &str,
        column: Option<&str>,
        limit: Duration,
    ) -> Result<()> {
        self.analyze_within(table, column, Some(limit))
    }

    fn analyze_within(
        &self,
        table: &str,
        column: Option<&str>,
        limit: Option<Duration>,
    ) -> Result<()> {
        let shared = self.shared();
        if shared.engine.holds_write() {
            // The misuse of T5, before sampling.
            return self.write().map(drop);
        }
        let built = {
            let read = self.read()?;
            // The names' sizes before the catalog (ST12).
            if let Some(column) = column {
                read.folder.check_column_name(column)?;
            }
            let handle = read.open_table(table)?;
            read.build_statistics(&handle, column)?
        };
        shared.work.pass(super::StatisticsPoint::WorkSampled);
        // Published first: a failure to save leaves them in memory (ST7).
        shared.statistics.publish(&built);
        // The sampled table by identity, also renamed; one deleted or replaced while sampling drops the build (ST6).
        // Its name now is looked up outside the turn; a deleted table is never found again.
        let name = super::worker::current_name(&self.read()?, built.table, &built.name)?;
        let mut write = match limit {
            Some(limit) => self.write_with_timeout(limit)?,
            None => self.write()?,
        };
        let found = match &name {
            Some(name) => super::worker::find_write_table(&write, built.table, name)?,
            None => None,
        };
        if let Some(handle) = found {
            write.save_statistics(&handle, built)?;
            shared.work.pass(super::StatisticsPoint::SaveTurn);
        }
        write.commit()
    }
}
