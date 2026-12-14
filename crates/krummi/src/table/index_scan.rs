//! Scans of the secondary indexes of a table (IX8, IX9, IX10 and IX12 of the secondary indexes PRD; document 3 of the
//! table design, *Index structure*): an interval of an index, forward in the index's order or backward in its exact
//! reverse, giving the table's rows or only the index's entries.
//!
//! An interval gives values for the first k key columns of the index (the prefix, from none to all; a null asks for
//! the entries whose column is null) and, when k is less than the number of key columns, an optional lower and upper
//! bound on the next one, as any [`RangeBounds`] of [`Value`]s. The bounds are values in the order of N5 of the
//! column's type, whatever the column's direction in the index: the lower is the smaller value. With a bound, the
//! entries whose column is null are outside the interval; without bounds, inside. The values are normalized and
//! rounded as those of a row, so `-0` finds `+0` and any NaN the stored NaN. An empty or inverted interval gives
//! nothing and no error. Looking up the rows of a value is scanning the interval with that value in every key column.
//!
//! Forward, the entries come in the order of the index's key (N5, with each column's direction and null order), and
//! entries with the same key, nulls included, in the ascending order of their primary key; backward, in the exact
//! reverse.
//!
//! The rows ([`ReadTransaction::index_rows`]) are the table's [`TableRow`](super::TableRow)s, read as a scan of the primary key reads
//! them and bound to a [`Projection`](super::Projection) as they are. The entries
//! ([`ReadTransaction::index_entries`]) are read without reading the rows: each [`IndexEntry`] has the index's key
//! columns, its included columns and the primary key columns that are not in its key, in that order.
//!
//! ```
//! use krummi::table::value::{ColumnType, Value};
//! use krummi::{Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};
//!
//! let store = Store::open_temporary(&StoreOptions::default())?;
//! let mut write = store.write()?;
//! let schema = Schema::new(
//!     vec![
//!         Column::new("id", ColumnType::I64).not_null(),
//!         Column::new("city", ColumnType::String),
//!         Column::new("age", ColumnType::I32),
//!     ],
//!     &["id"],
//! );
//! let table = write.open_table_with("people", TableMode::CreateNew(&schema))?;
//! for (id, city, age) in [(1, "Oslo", 30), (2, "Lima", 41), (3, "Oslo", 25), (4, "Oslo", 52)] {
//!     let row = [("id", Value::I64(id)), ("city", Value::String(city.into())), ("age", Value::I32(age))];
//!     write.insert_row(&table, &row)?;
//! }
//! let by_city = IndexDefinition::new("by_city", vec![IndexKey::new("city"), IndexKey::new("age").descending()]);
//! write.create_index(&table, &by_city, IndexMode::CreateNew)?;
//! write.commit()?;
//!
//! let read = store.read()?;
//! let table = read.open_table("people")?;
//! // The people of Oslo aged 30 or more, the oldest first: the rows.
//! let ids: Vec<Value<'static>> = read
//!     .index_rows(&table, "by_city", &[Value::String("Oslo".into())], Value::I32(30)..)?
//!     .map(|row| row.map(|row| row.get("id").unwrap().into_owned()))
//!     .collect::<krummi::Result<_>>()?;
//! assert_eq!(ids, [Value::I64(4), Value::I64(1)]);
//! // The same through the entries, without reading the rows: city, age, then id.
//! let entry = read.index_entries(&table, "by_city", &[Value::String("Oslo".into())], ..)?.next().unwrap()?;
//! assert_eq!(entry.name(1), Some("age"));
//! assert_eq!(entry.value(1), Some(Value::I32(52)));
//! assert_eq!(entry.get("id"), Some(Value::I64(4)));
//! # Ok::<(), krummi::Error>(())
//! ```
//!
//! Scanning is not a change and ends no references (IX13), but the rows and the entries it lends stop being valid at
//! the next operation that may modify the transaction:
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I64)], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! # write.create_index(&table, &IndexDefinition::new("ix", vec![IndexKey::new("n")]), IndexMode::CreateNew).unwrap();
//! let rows = write.index_rows(&table, "ix", &[], ..).unwrap();
//! write.insert_row(&table, &[("id", Value::I64(1))]).unwrap();
//! drop(rows);
//! ```
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I64)], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! # write.create_index(&table, &IndexDefinition::new("ix", vec![IndexKey::new("n")]), IndexMode::CreateNew).unwrap();
//! let entry = write.index_entries(&table, "ix", &[], ..).unwrap().next();
//! write.delete_row(&table, &[Value::I64(1)]).unwrap();
//! drop(entry);
//! ```
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I64)], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let definition = IndexDefinition::new("ix", vec![IndexKey::new("n")]);
//! # write.create_index(&table, &definition, IndexMode::CreateNew).unwrap();
//! let entries = write.index_entries(&table, "ix", &[], ..).unwrap();
//! write.drop_index(&table, "ix").unwrap();
//! drop(entries);
//! ```

use std::fmt;
use std::ops::RangeBounds;
use std::sync::Arc;

use krummi_pager::{Error, Result, SchemaDifference, SchemaRule, SizeSubject};
use krummi_tree::PageSource;

use super::catalog::{ReadTable, WriteTable};
use super::index::{EntryLayout, SchemaIndex};
use super::index_key::{decode_entry_value, index_span, split_entry};
use super::key::{KeyColumn, KeyError, KeyRange, MAX_KEY, Span};
use super::projection::{ReadAs, from_value};
use super::ranges::{Ahead, ReadIndexRows, Scan, Through, WriteIndexRows, interval};
use super::row::Row;
use super::rows::write_key;
use super::schema::{Invalid, TableSchema};
use super::usage::{Counted, Counters, Tree};
use super::value::Value;
use crate::{Folder, ReadTransaction, WriteTransaction};

/// The message of a value read from a malformed entry (IX12, L2).
const MALFORMED: &str = "a malformed index entry: a value that does not decode";

/// An entry of an index, read without reading its row (IX8): the values of the index's key columns, in key order, of
/// its included columns, in their order, and of the primary key columns that are not in its key, in key order; each
/// column once, by its position in that order or by its name. A primary key column given among the included columns
/// is not one of them: it comes, once, among the primary key columns.
///
/// The values have the normalization of a row's (N4, E7: a `uuid` in the byte order of RFC 9562 also in a column of
/// SQL Server's order). The included columns are read as a row's: text, bytes, vectors and JSON borrow the
/// transaction's pages without copying them (D11). The values of the key columns and of the primary key are decoded
/// from the entry's key when they are read, each into a copy of its own, text and bytes included, since the key
/// escapes them (IX8's exception to D11). An entry binds to no projection, and it lives until the next operation that
/// may modify its transaction.
///
/// A scan does not check an entry's content (IX12): a malformed entry, in a page whose integrity holds, comes without
/// error, and reading one of its values gives a value that is not the written one or panics, as a malformed row does
/// (L2 of the row reads PRD).
///
/// An entry of a multi-entry index, which only the queries read (TJ14 of the text and JSON conditions PRD), also holds
/// the values of the properties of its element past its columns, in key order: the value at `len() + j` is the
/// property `j`'s, decoded from the key, a `ci` or `ci_ai` text in its folded form.
pub struct IndexEntry<'t> {
    columns: Arc<EntryColumns>,
    /// The entry's key: the elements of the index's key columns, then the row's primary key.
    key: &'t [u8],
    /// The entry's value: its included columns in the row format of document 1.
    included: &'t [u8],
}

/// The columns of the entries of a scan, shared by them.
struct EntryColumns {
    layout: EntryLayout,
    /// The elements of an entry's key: the index's key columns, then the primary key columns.
    elements: Vec<KeyColumn>,
    /// The name of each column of an entry, in its order, and where its value is; past the named columns, where the
    /// properties of a multi-entry index's element are.
    names: Vec<String>,
    places: Vec<Place>,
}

/// Where a column of an entry is: its position among the key columns, the included columns or the primary key.
#[derive(Clone, Copy)]
enum Place {
    Key(usize),
    Included(usize),
    Primary(usize),
}

impl EntryColumns {
    /// The columns of the entries of `index`, an index of `schema`.
    fn new(schema: &TableSchema, index: &SchemaIndex) -> EntryColumns {
        let name = |id: u64| {
            let column = schema.column_by_id(id).expect("a live column of the index");
            column.name.clone()
        };
        let mut names = Vec::new();
        let mut places = Vec::new();
        for (i, key) in index.key.iter().enumerate() {
            names.push(name(key.id));
            places.push(Place::Key(i));
        }
        for (i, column) in index.included.iter().enumerate() {
            names.push(name(column.id));
            places.push(Place::Included(i));
        }
        for (i, id) in schema.key_ids().iter().enumerate() {
            if !index.key.iter().any(|key| key.id == *id) {
                names.push(name(*id));
                places.push(Place::Primary(i));
            }
        }
        // The properties of a multi-entry index's element follow its ordinary columns in its key (TJ14).
        let properties = index.elements.as_ref().map_or(0, |e| e.keys.len());
        places.extend((0..properties).map(|j| Place::Key(index.key.len() + j)));
        let layout = EntryLayout::new(schema, index);
        let primary = layout.primary.iter().map(|ty| KeyColumn::primary(*ty));
        EntryColumns {
            elements: layout.key.iter().copied().chain(primary).collect(),
            layout,
            names,
            places,
        }
    }
}

impl<'t> IndexEntry<'t> {
    /// The number of its columns.
    pub fn len(&self) -> usize {
        self.columns.names.len()
    }

    /// Whether it has no columns, which an entry never has: an index has at least one key column.
    pub fn is_empty(&self) -> bool {
        self.columns.names.is_empty()
    }

    /// The name of its column at `position`.
    pub fn name(&self, position: usize) -> Option<&str> {
        self.columns.names.get(position).map(String::as_str)
    }

    /// The value of its column at `position`: a key or primary key column's decoded into a copy of its own, also text
    /// and bytes; an included column's read as a row's, text, bytes, vectors and JSON borrowing the page.
    ///
    /// # Panics
    ///
    /// For a value of a malformed entry that does not decode (IX12, L2).
    pub fn value(&self, position: usize) -> Option<Value<'t>> {
        Some(match self.held(position)? {
            (true, value) => value.into_owned(),
            (false, value) => value,
        })
    }

    /// The value of its column at `position` as `T`, a type that column accepts, or `None` for a null: the value
    /// [`value`](Self::value) gives, except that an included column is read from its stored bytes, so that a text read
    /// as its bytes is not decoded (L2; LT6, LT7 of the typed reads PRD).
    ///
    /// # Panics
    ///
    /// As [`value`](Self::value), for a malformed entry (IX12, L2).
    pub(crate) fn read<T: ReadAs>(&self, position: usize) -> Option<Option<T::Output<'t>>> {
        Some(match *self.columns.places.get(position)? {
            Place::Included(i) => self.included_row().read_as::<T>(i),
            _ => from_value::<T>(self.value(position)?),
        })
    }

    /// The value of its column at `position` as [`value`](Self::value) gives it, except that a `ci` or `ci_ai` key
    /// text is the one the entry's value holds, borrowing the page instead of copied: what a query measures before it
    /// admits the copy (CS8 of the queries PRD). The other key columns' values are decoded copies, which the key's size
    /// bounds.
    pub(crate) fn value_held(&self, position: usize) -> Option<Value<'t>> {
        self.held(position).map(|(_, value)| value)
    }

    /// The value of its column at `position`, and whether [`value`](Self::value) copies it: a `ci` or `ci_ai` key text,
    /// which the entry's value holds.
    fn held(&self, position: usize) -> Option<(bool, Value<'t>)> {
        Some(match *self.columns.places.get(position)? {
            Place::Key(i) => self.element(i),
            Place::Primary(i) => self.element(self.columns.layout.key.len() + i),
            Place::Included(i) => (false, self.included_row().read(i)),
        })
    }

    /// The bytes its included column at `position` takes in the entry's value, as a stored row holds them: for a cosine
    /// vector column, the vector followed by the norm the write stored (NV6 of the vector kernels PRD). `None` for a key
    /// or primary key column, a null, or a position past its columns.
    pub(crate) fn stored_bytes(&self, position: usize) -> Option<&'t [u8]> {
        match *self.columns.places.get(position)? {
            Place::Included(i) => self.included_row().column_bytes(i).ok().flatten(),
            _ => None,
        }
    }

    /// Its included columns, as a row.
    fn included_row(&self) -> Row<'_, 't> {
        (self.columns.layout.included.as_ref())
            .expect("an index with included columns")
            .row(self.included)
            .unwrap_or_else(|_| panic!("{MALFORMED}"))
    }

    /// The value of the element at `at` of its key, decoded into a copy, or, for a `ci` or `ci_ai` text, the text as
    /// the row holds it, borrowed from the entry's value, never its folded form (IC5 of the collation PRD, IX8); and
    /// whether [`value`](Self::value) copies it.
    fn element(&self, at: usize) -> (bool, Value<'t>) {
        match self.columns.layout.original(at, self.included) {
            Some(Some(original)) => (true, original),
            Some(None) => panic!("{MALFORMED}"),
            None => (
                false,
                decode_entry_value(&self.columns.elements, self.key, at)
                    .unwrap_or_else(|| panic!("{MALFORMED}")),
            ),
        }
    }

    /// The value of its column `name`, with the panics of [`IndexEntry::value`].
    pub fn get(&self, name: &str) -> Option<Value<'t>> {
        let position = self.columns.names.iter().position(|n| n == name)?;
        self.value(position)
    }

    /// The values of its columns, in its order.
    pub fn values(&self) -> impl ExactSizeIterator<Item = Value<'t>> + '_ {
        (0..self.len()).map(|i| self.value(i).expect("a column of the entry"))
    }

    /// Its columns' names with their values, in its order.
    pub fn columns(&self) -> impl ExactSizeIterator<Item = (&str, Value<'t>)> + '_ {
        (self.columns.names.iter().map(String::as_str)).zip(self.values())
    }
}

impl fmt::Debug for IndexEntry<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.columns()).finish()
    }
}

/// A scan of the entries of an interval of an index.
struct EntryScan<'t, S: PageSource + ?Sized> {
    entries: krummi_tree::Range<'t, S>,
    columns: Arc<EntryColumns>,
    failed: bool,
    /// What it counts in the index's usage counters (PE18 of the plans and explain PRD).
    counted: Counted,
}

impl<'t, S: PageSource + ?Sized> EntryScan<'t, S> {
    fn new(
        tx: &'t S,
        root: u64,
        range: &KeyRange,
        columns: EntryColumns,
        counters: Arc<Counters<Tree>>,
    ) -> Result<Self> {
        Ok(EntryScan {
            entries: krummi_tree::Range::new(tx, root, interval(range))?,
            columns: Arc::new(columns),
            failed: false,
            counted: Counted::new(counters, None, range.bounds()),
        })
    }

    /// The entry that `step` takes from an end of the scan, without checking it: its values are decoded when they are
    /// read. After a failure, nothing more from either end.
    #[inline]
    fn entry(
        &mut self,
        back: bool,
        step: impl FnOnce(&mut krummi_tree::Range<'t, S>) -> Option<Result<(&'t [u8], &'t [u8])>>,
    ) -> Option<Result<IndexEntry<'t>>> {
        if self.failed {
            return None;
        }
        self.counted.step(back);
        let entry = step(&mut self.entries)?.map(|(key, included)| IndexEntry {
            columns: Arc::clone(&self.columns),
            key,
            included,
        });
        self.failed = entry.is_err();
        if !self.failed {
            self.counted.entry();
        }
        Some(entry)
    }
}

/// A scan of the entries of an interval of an index in a read transaction, from [`ReadTransaction::index_entries`]: a
/// double-ended iterator of [`IndexEntry`]s in the index's order (IX8). It can be sent to another thread, like its
/// transaction. After a failure it returns nothing more from either end.
pub struct ReadIndexEntries<'t>(EntryScan<'t, krummi_tx::ReadTransaction<'t>>);

/// A scan of the entries of an interval of an index in a write transaction, from [`WriteTransaction::index_entries`],
/// like [`ReadIndexEntries`]. It stays on its transaction's thread and ends at the transaction's next operation that
/// may modify it.
pub struct WriteIndexEntries<'t>(EntryScan<'t, krummi_tx::WriteTransaction<'t>>);

macro_rules! entries_iterator {
    ($scan:ident) => {
        impl<'t> Iterator for $scan<'t> {
            type Item = Result<IndexEntry<'t>>;

            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                self.0.entry(false, |entries| entries.next())
            }
        }

        impl DoubleEndedIterator for $scan<'_> {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                self.0.entry(true, |entries| entries.next_back())
            }
        }

        impl std::iter::FusedIterator for $scan<'_> {}
    };
}

entries_iterator!(ReadIndexEntries);
entries_iterator!(WriteIndexEntries);

/// An index of a table as a scan finds it, after the checks of IX10 that read only the catalog: its place among the
/// table's indexes, its key columns and the byte bounds of the interval.
struct Found {
    at: usize,
    key: Vec<KeyColumn>,
    range: KeyRange,
}

impl Folder<'_> {
    /// The error of a scan of the index `index` that `table` does not have (IX9): a different schema.
    fn missing_index(self, table: &str, index: &str) -> Error {
        Error::DifferentIndex {
            folder: self.owned(),
            table: table.to_owned(),
            index: index.to_owned(),
            difference: SchemaDifference::MissingIndex,
            expected: "an index".into(),
            found: "no index".into(),
        }
    }

    /// The index `name` of `table`, whose schema is `schema`, and the interval of `prefix` and `span` on it (IX9,
    /// TJ14), with the failures of IX10 after the name's size and the handle: a different schema for an index the
    /// table does not have; an invalid schema, with the rule [`SchemaRule::MultiEntryIndex`], for a multi-entry index
    /// unless `multi_entry` (IX8, TJ16: the tables API does not read one); then an invalid value, with the table and the
    /// column when a value breaks it, or the size of a prefix, with the table and the index (B8). The interval of a
    /// multi-entry index bounds its ordinary columns, then the properties of its elements.
    #[allow(clippy::too_many_arguments)]
    fn find_index<'v>(
        self,
        table: &str,
        schema: &TableSchema,
        name: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        multi_entry: bool,
    ) -> Result<Found> {
        let at = (schema.index_position(name)).ok_or_else(|| self.missing_index(table, name))?;
        let index = &schema.indexes()[at];
        if index.is_multi_entry() && !multi_entry {
            return Err(self.invalid_schema(
                table,
                Invalid {
                    rule: SchemaRule::MultiEntryIndex,
                    column: None,
                    index: Some(name.to_owned()),
                },
            ));
        }
        let key = EntryLayout::key_columns(schema, index);
        let range = index_span(&key, prefix, span).map_err(|error| match error {
            KeyError::Value { column, rule } => Error::InvalidValue {
                json: None,
                folder: self.owned(),
                table: Some(table.to_owned()),
                // A property of the elements of a multi-entry index is no column of the table: the JSON column's.
                column: column.map(|k| match index.key.get(k) {
                    Some(key) => key.name.clone(),
                    None => index.elements.as_ref().expect("a property").name.clone(),
                }),
                sequence: None,
                rule,
            },
            KeyError::Size { received } => Error::InvalidSize {
                folder: self.owned(),
                what: SizeSubject::Prefix,
                received: received as u64,
                min: 1,
                max: MAX_KEY as u64,
                table: Some(table.into()),
                index: Some(name.into()),
                element: None,
            },
        })?;
        Ok(Found { at, key, range })
    }
}

/// What a look at the entries of one end of the intervals of an index found: how many steps from one entry to the next
/// lead to a row that is together with the one before in the table, how many to one far from it, and, of these, how many
/// go up and how many down the primary key; the leaves of the table it reached, as how many entries they hold and how
/// many rows it reached live off them; and how many of those leaves were in memory before it read them, where the system
/// tells (S2 of queries-planner-io). Not part of the interface.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Look {
    near: usize,
    far: usize,
    up: usize,
    down: usize,
    places: usize,
    entries: usize,
    off_leaf: usize,
    in_memory: usize,
    on_disk: usize,
}

/// How the rows of an index follow one another in its table, as a [`Look`] tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// Each row is together with the one before.
    Together,
    /// Each row is far from the one before, but they go one way through the table, as those of a group spread through it
    /// in the order of the primary key (S1 of queries-planner-io).
    Forward,
    /// The rows jump through the table.
    Apart,
}

impl Look {
    /// The steps of a whole look.
    pub(crate) const STEPS: usize = 16;
    /// How many more steps far than near end a look before, once the far ones went both ways: each reads a page of the
    /// table that a query which then reads the whole table does not want, while those of an index in its order, or going
    /// one way, are the first ones the query reads.
    const FAR: usize = 4;
    /// Far steps that must go one way, five times as many as the other, for the rows to go [`Order::Forward`].
    const FORWARD: usize = 8;
    /// Rows between two in neighbour leaves of the table that still are together.
    const BETWEEN: usize = 2;

    /// Whether it took every step it needs.
    pub(crate) fn is_over(&self) -> bool {
        let both_ways = self.up > 0 && self.down > 0;
        self.near + self.far >= Self::STEPS || (both_ways && self.far >= self.near + Self::FAR)
    }

    /// How the rows follow one another; `None` without a step to tell it.
    pub(crate) fn order(&self) -> Option<Order> {
        if self.near + self.far == 0 {
            return None;
        }
        let one_way = self.up.max(self.down) >= 5 * self.up.min(self.down);
        Some(if self.near > self.far {
            Order::Together
        } else if self.far >= Self::FORWARD && one_way {
            Order::Forward
        } else {
            Order::Apart
        })
    }

    /// Whether most rows it reached live off their leaves, in value runs.
    pub(crate) fn off_leaf(&self) -> bool {
        2 * self.off_leaf > self.places
    }

    /// The rows each leaf of the table holds, as the leaves it reached tell (S3 of queries-planner-io); a row off its leaf
    /// counts as a few in it, since a scan of the table reads its run as well. `None` without a leaf.
    pub(crate) fn rows_per_leaf(&self) -> Option<f64> {
        /// What a leaf of rows that live off it counts as: measured, an index in another order than the table pays up to
        /// about 10 % of rows of 6,000 bytes, as up to 15 % of rows of which two fit in a leaf, and 7 % of five.
        const OFF_LEAF: f64 = 4.0;
        match self.places {
            0 => None,
            n if 2 * self.off_leaf > n => Some(OFF_LEAF),
            n => Some(self.entries as f64 / n as f64),
        }
    }

    /// Whether the leaves it reached were mostly on the disk before it read them: `None` where the system does not tell,
    /// as on Windows, or without a leaf.
    pub(crate) fn on_disk(&self) -> Option<bool> {
        let known = self.in_memory + self.on_disk;
        (known > 0).then_some(2 * self.on_disk > known)
    }

    /// Goes on with the first entries of the interval `found` of the index tree at `root`, from its end if `reverse`,
    /// and where their rows are in the tree at `rows_root`, without reading the rows. An entry that does not split as one
    /// ends the interval: the scan that reads it tells its damage.
    fn take<S: PageSource + ?Sized>(
        &mut self,
        tx: &S,
        root: u64,
        rows_root: u64,
        found: &Found,
        reverse: bool,
    ) -> Result<()> {
        let mut range = krummi_tree::Range::new(tx, root, interval(&found.range))?;
        let mut last: Option<(krummi_tree::Place, Vec<u8>)> = None;
        while !self.is_over() {
            let entry = if reverse {
                range.next_back()
            } else {
                range.next()
            };
            let Some(entry) = entry else { break };
            let Some((_, primary)) = split_entry(&found.key, entry?.0) else {
                break;
            };
            // Whether the leaf is in memory, asked before reading it, which would bring it there.
            let leaf = krummi_tree::leaf_page(tx, rows_root, primary)?;
            match tx.in_memory(&[leaf]).as_deref() {
                Some([true]) => self.in_memory += 1,
                Some([false]) => self.on_disk += 1,
                _ => {}
            }
            let place = krummi_tree::place_of(tx, rows_root, primary)?;
            (self.places, self.entries) = (self.places + 1, self.entries + place.entries());
            self.off_leaf += usize::from(place.off_leaf());
            match &last {
                Some((before, _)) if place.is_near(*before, Self::BETWEEN) => self.near += 1,
                Some((_, key)) => {
                    self.far += 1;
                    if primary > key.as_slice() {
                        self.up += 1;
                    } else {
                        self.down += 1;
                    }
                }
                None => {}
            }
            last = Some((place, primary.to_vec()));
        }
        Ok(())
    }
}

/// The scans of an index of a read transaction (IX8, IX9). Each fails, in this order (IX10), with
/// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for an index name that does not have 1 to 1,024 bytes;
/// with [`ErrorKind::Misuse`](crate::ErrorKind::Misuse) for a table opened in another transaction; with
/// [`Error::DifferentIndex`] ([`SchemaDifference::MissingIndex`], of the class
/// [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema)) for an index the table does not have; with
/// [`ErrorKind::InvalidSchema`](crate::ErrorKind::InvalidSchema) and the rule
/// [`SchemaRule::MultiEntryIndex`](crate::SchemaRule::MultiEntryIndex) for a multi-entry index, which the queries read
/// (TJ16 of the text and JSON conditions PRD); with
/// [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) for a malformed interval (a prefix longer than the key
/// or a bound when the prefix gives every column, with [`ValueRule::InvalidRange`](crate::ValueRule::InvalidRange) and
/// no column; then the first value that fails, the prefix in key order, the lower and the upper bound: a value of
/// another type or out of its domain, a null in the prefix of a column without nulls, and a null bound, with
/// `InvalidRange`, each with its column); with [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize)
/// ([`SizeSubject::Prefix`], with the table and the index) for a prefix, or a prefix with a bound, of more than 2,048
/// bytes encoded as in an entry, even when the interval is empty; and, while scanning, with damage of a page it needs
/// (IX12). Scanning checks neither the entries nor the rows.
impl ReadTransaction<'_> {
    /// A scan of the rows of `table` whose entries in its index `index` are in the interval of `prefix` and `bounds`
    /// (see the module's documentation), as the snapshot has them: a double-ended iterator of
    /// [`TableRow`](super::TableRow)s in the index's order, read as [`range_rows`](Self::range_rows) reads them and bound to a
    /// projection as they are. An entry whose row is not in the table fails with damage of the index page that holds
    /// the entry (IX12).
    pub fn index_rows<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<ReadIndexRows<'_>> {
        self.index_rows_in(table, index, prefix, Span::of(&bounds), false)
    }

    /// The rows of an interval of an index whose next column has `span` (TJ14), as [`index_rows`](Self::index_rows)
    /// gives them; also of a multi-entry index when `multi_entry`, for the queries, a row once for each of its entries
    /// in the interval.
    pub(crate) fn index_rows_in<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        multi_entry: bool,
    ) -> Result<ReadIndexRows<'_>> {
        self.folder.check_index_name(index)?;
        self.check_table(table)?;
        let found =
            self.folder
                .find_index(&table.name, &table.schema, index, prefix, span, multi_entry)?;
        let reader = &self
            .readers
            .keep(table.history, || Arc::clone(&table.reader))
            .reader;
        let through = Through {
            root: table.index_roots[found.at],
            key: found.key,
            near: krummi_tree::Near::default(),
            range: found.range.clone(),
            ahead: Ahead::default(),
        };
        let counted = Counted::new(
            Arc::clone(&table.index_counters[found.at]),
            Some(Arc::clone(&table.counters.primary)),
            found.range.bounds(),
        );
        Ok(ReadIndexRows(
            Scan::new(
                &self.inner,
                reader,
                table.at(),
                &found.range,
                through,
                counted,
            )?,
            None,
        ))
    }

    /// Goes on with `look` at an interval of an index, from its end if `reverse`, for the planner of queries. Fails as
    /// [`index_rows`](Self::index_rows). The tests' form of [`look_at_index_in`](Self::look_at_index_in).
    #[cfg(test)]
    pub(crate) fn look_at_index<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        self.look_at_index_in(table, index, prefix, Span::of(&bounds), reverse, look)
    }

    /// Goes on with `look` at an interval of an index whose next column has `span` (TJ14), from its end if `reverse`,
    /// for the planner of queries. Fails as [`index_rows`](Self::index_rows).
    pub(crate) fn look_at_index_in<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        self.folder.check_index_name(index)?;
        self.check_table(table)?;
        let found =
            self.folder
                .find_index(&table.name, &table.schema, index, prefix, span, false)?;
        let root = table.index_roots[found.at];
        look.take(&self.inner, root, table.rows_root, &found, reverse)
    }

    /// A scan of the entries of the index `index` of `table` in the interval of `prefix` and `bounds` (see the module's
    /// documentation), as the snapshot has them, without reading the rows: a double-ended iterator of
    /// [`IndexEntry`]s in the index's order.
    pub fn index_entries<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<ReadIndexEntries<'_>> {
        self.scan_index_entries(table, index, prefix, Span::of(&bounds), false)
    }

    /// The entries of an interval of an index, as [`index_entries`](Self::index_entries) gives them, also of a
    /// multi-entry index when `multi_entry`, for the queries (TJ14): its interval bounds its ordinary columns, then the
    /// properties of its elements, and each entry has its ordinary columns, its included columns and the primary key
    /// columns, then, past them, the properties ([`IndexEntry`]).
    pub(crate) fn scan_index_entries<'v>(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        multi_entry: bool,
    ) -> Result<ReadIndexEntries<'_>> {
        self.folder.check_index_name(index)?;
        self.check_table(table)?;
        let found =
            self.folder
                .find_index(&table.name, &table.schema, index, prefix, span, multi_entry)?;
        let columns = EntryColumns::new(&table.schema, &table.schema.indexes()[found.at]);
        Ok(ReadIndexEntries(EntryScan::new(
            &self.inner,
            table.index_roots[found.at],
            &found.range,
            columns,
            Arc::clone(&table.index_counters[found.at]),
        )?))
    }
}

/// The scans of an index of a write transaction, with this transaction's changes and the failures of the read
/// transaction's; a handle of a deleted table fails with [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound)
/// after the index name's size and before the index. They take `&self`, so they are not a change and end no
/// references (IX13); they and what they lend live until the next operation that may modify the transaction. A failure
/// while scanning is the transaction's (T11).
impl WriteTransaction<'_> {
    /// The rows of an interval of an index, as [`ReadTransaction::index_rows`] gives them.
    pub fn index_rows<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<WriteIndexRows<'_>> {
        self.index_rows_in(table, index, prefix, Span::of(&bounds), false)
    }

    /// The rows of an interval of an index whose next column has `span` (TJ14), as [`index_rows`](Self::index_rows)
    /// gives them; also of a multi-entry index when `multi_entry`, as [`ReadTransaction::index_rows_in`].
    pub(crate) fn index_rows_in<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        multi_entry: bool,
    ) -> Result<WriteIndexRows<'_>> {
        self.folder.check_index_name(index)?;
        let state = self.live_table(table)?;
        let found =
            self.folder
                .find_index(&state.name, &state.schema, index, prefix, span, multi_entry)?;
        let reader = &self
            .readers
            .keep(write_key(&state.reader), || Arc::clone(&state.reader))
            .reader;
        let through = Through {
            root: state.index_roots[found.at],
            key: found.key,
            near: krummi_tree::Near::default(),
            range: found.range.clone(),
            ahead: Ahead::default(),
        };
        let counted = Counted::new(
            state.counters.index(state.schema.indexes()[found.at].id),
            Some(Arc::clone(&state.counters.primary)),
            found.range.bounds(),
        );
        Ok(WriteIndexRows(
            Scan::new(
                &self.inner,
                reader,
                state.at(),
                &found.range,
                through,
                counted,
            )?,
            None,
        ))
    }

    /// Goes on with `look` at an interval of an index, as [`ReadTransaction::look_at_index`].
    #[cfg(test)]
    pub(crate) fn look_at_index<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        self.look_at_index_in(table, index, prefix, Span::of(&bounds), reverse, look)
    }

    /// Goes on with `look` at an interval of an index whose next column has `span` (TJ14), from its end if `reverse`,
    /// for the planner of queries. Fails as [`index_rows`](Self::index_rows).
    pub(crate) fn look_at_index_in<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        reverse: bool,
        look: &mut Look,
    ) -> Result<()> {
        self.folder.check_index_name(index)?;
        let state = self.live_table(table)?;
        let found =
            self.folder
                .find_index(&state.name, &state.schema, index, prefix, span, false)?;
        let root = state.index_roots[found.at];
        look.take(&self.inner, root, state.rows_root, &found, reverse)
    }

    /// The entries of an interval of an index, as [`ReadTransaction::index_entries`] gives them.
    pub fn index_entries<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        bounds: impl RangeBounds<Value<'v>>,
    ) -> Result<WriteIndexEntries<'_>> {
        self.scan_index_entries(table, index, prefix, Span::of(&bounds), false)
    }

    /// The entries of an interval of an index, as [`ReadTransaction::scan_index_entries`] gives them.
    pub(crate) fn scan_index_entries<'v>(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        prefix: &[Value<'v>],
        span: Span<'_, 'v>,
        multi_entry: bool,
    ) -> Result<WriteIndexEntries<'_>> {
        self.folder.check_index_name(index)?;
        let state = self.live_table(table)?;
        let found =
            self.folder
                .find_index(&state.name, &state.schema, index, prefix, span, multi_entry)?;
        let columns = EntryColumns::new(&state.schema, &state.schema.indexes()[found.at]);
        let counters = state.counters.index(state.schema.indexes()[found.at].id);
        Ok(WriteIndexEntries(EntryScan::new(
            &self.inner,
            state.index_roots[found.at],
            &found.range,
            columns,
            counters,
        )?))
    }
}
