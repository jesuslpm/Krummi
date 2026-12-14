//! Rows of a table (E10, E11, E16, E17 and E18 of the tables with schema PRD; document 2 of the table design,
//! *Decided design*): insert, update, insert or update, read and delete by the primary key.
//!
//! A row is given as pairs of column name and [`Value`], with every primary key column; a read row
//! ([`TableRow`]) has every live column in schema order. The rows tree of a table is keyed by the encoded primary key
//! (document 3) and holds each row in the format of document 1, written with the schema version current at that
//! moment; a row of an older version is read through the table's schema history, with null or the default in the
//! columns added after it and without the dropped ones.
//!
//! Every write of a row runs in two phases (document 2): a check phase that changes nothing and finds the failures
//! of public validation in the order of E17 (the sizes of the column names; a handle of a deleted table; a column the
//! table does not have; an invalid value, in E17's three steps; the size of the primary key, then of the row), and
//! then the write, where the page failures and the duplicate key come up. A public validation error leaves the table
//! as it was and the transaction usable (B7); any other failure is the transaction's (T11). Two checks need the
//! existing row and come after reading it: the size of the row that an update, or an insert or update of an existing
//! row, would give (E17's exception); and, for an insert or update of a missing row, a column without nulls nor a
//! default that the row does not give, which is only a failure when it inserts.
//!
//! The writes take `&mut self`, so they end the references read before, also when they fail or change nothing
//! (E16, A10); reading a row and the row count do not:
//!
//! ```
//! use krummi::table::value::{ColumnType, Value};
//! use krummi::{Column, Schema, Store, StoreOptions, TableMode, Upserted};
//!
//! let store = Store::open_temporary(&StoreOptions::default())?;
//! let mut write = store.write()?;
//! let schema = Schema::new(
//!     vec![
//!         Column::new("id", ColumnType::I64).not_null(),
//!         Column::new("n", ColumnType::I32).not_null().with_default(Value::I32(7)),
//!     ],
//!     &["id"],
//! );
//! let table = write.open_table_with("t", TableMode::CreateNew(&schema))?;
//! write.insert_row(&table, &[("id", Value::I64(1))])?;
//! let row = write.get_row(&table, &[Value::I64(1)])?.expect("inserted");
//! assert_eq!(row.get("n"), Some(Value::I32(7)));
//! assert_eq!(write.row_count(&table)?, 1);
//! drop(row);
//! assert!(write.update_row(&table, &[("id", Value::I64(1)), ("n", Value::I32(8))])?);
//! assert_eq!(write.upsert_row(&table, &[("id", Value::I64(2))])?, Upserted::Inserted);
//! assert!(write.delete_row(&table, &[Value::I64(2)])?);
//! write.commit()?;
//! # Ok::<(), krummi::Error>(())
//! ```
//!
//! A row read before an insert cannot be used after it:
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.insert_row(&table, &[("id", Value::I64(2))]).unwrap();
//! drop(row);
//! ```
//!
//! nor after an update,
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.update_row(&table, &[("id", Value::I64(2))]).unwrap();
//! drop(row);
//! ```
//!
//! an insert or update,
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.upsert_row(&table, &[("id", Value::I64(2))]).unwrap();
//! drop(row);
//! ```
//!
//! or a delete:
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.delete_row(&table, &[Value::I64(2)]).unwrap();
//! drop(row);
//! ```
//!
//! The same holds for the catalog operations and the schema changes, which take `&mut self` too:
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.add_column(&table, &Column::new("x", ColumnType::Bool)).unwrap();
//! drop(row);
//! ```
//!
//! ```compile_fail
//! # use krummi::table::value::{ColumnType, Value};
//! # use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! # let store = Store::open_temporary(&StoreOptions::default()).unwrap();
//! # let mut write = store.write().unwrap();
//! # let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
//! # let table = write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap();
//! let row = write.get_row(&table, &[Value::I64(1)]).unwrap();
//! write.open_table_with("u", TableMode::OpenOrCreate(&schema)).unwrap();
//! drop(row);
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::ops::Deref;
use std::ops::{Bound, RangeInclusive};
use std::sync::{Arc, OnceLock};

use krummi_pager::format::{PAGE_HEADER_SIZE, PAGE_SIZE};
use krummi_pager::{Error, JsonFault, Result, SchemaDifference, SizeSubject, ValueRule};
use krummi_tree::PageSource;

use super::catalog::{ReadTable, WriteTable};
use super::collation::Collation;
use super::json::{self, Json};
use super::key::{
    KeyError, KeyRange, MAX_KEY, encode_key, folded, is_key, key_range, key_starts, key_value,
};
use super::projection::{
    Bytes, Date, Duration, JsonDocument, ReadAs, Text, TextBytes, Time, Timestamp,
};
use super::row::{MAX_ROW, Row, RowDamaged, RowLayout, Slot, row_version};
use super::schema::{Different, TableSchema, decode_defaults, decode_version, version_key};
use super::usage::{Rows, Tree};
use super::value::{ColumnType, Value, key_text, normalize};
use crate::ids::{Ulid, Uuid};
use crate::{Folder, ReadTransaction, WriteTransaction};

/// A live column of a table, as its rows need it.
pub(super) struct LiveColumn {
    id: u64,
    pub(super) name: String,
    pub(super) ty: ColumnType,
    nullable: bool,
    /// Its default value, [`Value::Null`] when it has none: what a row that does not give it stores, and what a
    /// row written before it was added reads (N3).
    pub(super) default: Value<'static>,
    /// Its place in the primary key when it is a fixed-width key column, which the rows do not store: it is read
    /// from the key (document 1).
    pub(super) in_key: Option<usize>,
}

impl LiveColumn {
    /// The value of the column when a row to insert does not give it: its default, or null; a column without nulls
    /// and without a default fails (E10).
    fn missing(&self) -> std::result::Result<Value<'static>, Fault> {
        match &self.default {
            Value::Null if !self.nullable => Err(self.fault(ValueRule::NullNotAllowed)),
            default => Ok(default.clone()),
        }
    }

    fn fault(&self, rule: ValueRule) -> Fault {
        Fault::Value(Some(self.name.clone()), rule)
    }

    /// The fault of `value`, given for this column, that breaks `rule`: for a JSON document that is not valid, with the
    /// fault of JS8 of the JSON columns PRD, which the reader finds again on this path of errors only.
    fn value_fault(&self, rule: ValueRule, value: &Value<'_>) -> Fault {
        match (rule, value) {
            (ValueRule::InvalidJson, Value::Json(document)) => Fault::Json(
                self.name.clone(),
                Box::new(json::normalize(document.as_bytes()).expect_err("an invalid document")),
            ),
            _ => self.fault(rule),
        }
    }
}

/// The most live columns whose names [`TableRow::get`] compares one by one instead of looking the name up in a map.
const NAMES_COMPARED: usize = 8;

/// What reading and writing the rows of a table's current schema needs, built once per schema version and shared by
/// the handles of the table and the rows they read.
pub(crate) struct Reader {
    /// The schema it reads, which a projection's rows must have (PY3 of the projection PRD).
    pub(crate) schema: SchemaId,
    /// The live columns, in schema order.
    pub(super) columns: Vec<LiveColumn>,
    /// The position in `columns` of each column name.
    pub(super) names: HashMap<String, usize>,
    /// The positions in `columns` of the primary key columns, in key order.
    key_columns: Vec<usize>,
    /// The types of the primary key columns, in key order.
    key_types: Vec<ColumnType>,
    /// The collations of the primary key columns, in key order, whose folded forms the keys hold (IC3).
    key_collations: Vec<Collation>,
    /// The layout of the rows of the current version, whose columns are `columns`, in the same order.
    pub(super) layout: RowLayout,
    /// Each live column as the typed reads need it in rows of the current version.
    pub(super) fast: Vec<FastColumn>,
    /// The live columns that checking a row of the current version reads, those it can reject, with their types: the
    /// check of the row that an update replaces (L3 of the row reads PRD).
    checks: Vec<(Slot, ColumnType)>,
}

/// The schema of a table in an open store, which identifies it among every schema of every table of every open store
/// (PY1 of the projection PRD): the store's serial, unique in the process, the table's identity and its schema state
/// (P12), random and drawn again at each new version. While open, the store never draws again the identity of a table
/// it created or deleted, nor a state its schema changes drew for the same table, also in abandoned writes
/// (`Projections::retire_table`, `retire_schema`), so an abandoned write's schema, or a deleted table's, never equals
/// another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SchemaId {
    pub(crate) store: u64,
    table: u64,
    state: u64,
}

/// A failure of public validation of a row or a key, before it knows the table's name and the store's folder.
pub(super) enum Fault {
    /// A column that the table does not have (E6).
    Unknown(String),
    /// A value that breaks `rule`, in the column when there is one (E17).
    Value(Option<String>, ValueRule),
    /// A text in the column that is not a JSON document, with its fault (JS8 of the JSON columns PRD).
    Json(String, Box<JsonFault>),
    /// A primary key or a row with this stored size, over its maximum (E18).
    Size(SizeSubject, usize),
}

impl Fault {
    pub(super) fn error(self, folder: Folder<'_>, table: &str) -> Error {
        match self {
            Fault::Unknown(column) => folder.different_schema(
                table,
                Different {
                    column: Some(column),
                    difference: SchemaDifference::MissingColumn,
                    expected: "a column".to_owned(),
                    found: "no column".to_owned(),
                    index: None,
                },
            ),
            Fault::Value(column, rule) => Error::InvalidValue {
                json: None,
                folder: folder.owned(),
                table: Some(table.to_owned()),
                column,
                sequence: None,
                rule,
            },
            Fault::Json(column, fault) => Error::InvalidValue {
                json: Some(fault),
                folder: folder.owned(),
                table: Some(table.to_owned()),
                column: Some(column),
                sequence: None,
                rule: ValueRule::InvalidJson,
            },
            Fault::Size(what, received) => {
                let (min, max) = match what {
                    SizeSubject::PrimaryKey => (1, MAX_KEY),
                    _ => (0, MAX_ROW),
                };
                folder
                    .check_size(what, received, min, max)
                    .expect_err("over its maximum")
            }
        }
    }
}

impl From<KeyError> for Fault {
    fn from(error: KeyError) -> Fault {
        match error {
            KeyError::Size { received } => Fault::Size(SizeSubject::PrimaryKey, received),
            // The values were normalized for their columns before: a value of another type cannot reach the key.
            KeyError::Value { rule, .. } => Fault::Value(None, rule),
        }
    }
}

/// A row given to a write after its check phase (E17): one normalized value per live column, in schema order, `None`
/// for a column it does not give when nothing fills it, and its encoded primary key.
struct Checked<'v> {
    values: Vec<Option<Value<'v>>>,
    key: Vec<u8>,
}

impl Reader {
    /// The reader of `schema` in the store whose serial is `store`.
    pub(crate) fn new(schema: &TableSchema, store: u64) -> Reader {
        let key = schema.primary_key();
        let columns: Vec<LiveColumn> = schema
            .columns()
            .iter()
            .map(|c| LiveColumn {
                id: c.id,
                name: c.name.clone(),
                ty: c.ty,
                nullable: c.nullable,
                default: c.default.clone().unwrap_or(Value::Null),
                in_key: key
                    .iter()
                    .position(|name| *name == c.name)
                    .filter(|_| c.ty.fixed_width().is_some()),
            })
            .collect();
        let names = columns
            .iter()
            .enumerate()
            .map(|(i, c)| (c.name.clone(), i))
            .collect();
        let key_columns: Vec<usize> = key
            .iter()
            .map(|name| {
                columns
                    .iter()
                    .position(|c| c.name == *name)
                    .expect("a live key column")
            })
            .collect();
        let key_types = key_columns.iter().map(|&i| columns[i].ty).collect();
        let key_collations = (key_columns.iter())
            .map(|&i| schema.columns()[i].collation.unwrap_or_default())
            .collect();
        let layout = schema.layout();
        let slots: Vec<Slot> = (0..columns.len())
            .map(|i| layout.slot(i).expect("a column of the current version"))
            .collect();
        let checks = (0..columns.len())
            .filter(|&i| layout.needs_check(i))
            .map(|i| (slots[i], columns[i].ty))
            .collect();
        let mut is_primary_key = vec![false; columns.len()];
        for &i in &key_columns {
            is_primary_key[i] = true;
        }
        let fast = columns
            .iter()
            .zip(&slots)
            .zip(is_primary_key)
            .map(|((column, &slot), primary_key)| FastColumn {
                slot,
                ty: column.ty,
                in_key: column.in_key.is_some(),
                primary_key,
            })
            .collect();
        Reader {
            schema: SchemaId {
                store,
                table: schema.table_id(),
                state: schema.schema_state(),
            },
            columns,
            names,
            key_columns,
            key_types,
            key_collations,
            layout,
            fast,
            checks,
        }
    }

    /// The check phase of a write of `row` (E17), which changes nothing: a column the table does not have, the first
    /// in the order given (E6); then the three steps of E17: a repeated column, the first that repeats in the order
    /// given; a missing primary key column, the first in key order; and the first column in schema order that breaks
    /// another rule, with its first rule in E17's order; then the size of the primary key. With `fill`, a column that
    /// the row does not give takes its default or null in that schema order (an insert).
    fn check<'r>(
        &self,
        row: &'r [(&str, Value<'_>)],
        fill: bool,
    ) -> std::result::Result<Checked<'r>, Fault> {
        // A row that gives every column once, in schema order, can break none of the name rules (E6, a repeated or
        // a missing key column): its values are checked in the same order the general path checks them.
        let in_order = row.len() == self.columns.len()
            && row
                .iter()
                .zip(&self.columns)
                .all(|((name, _), column)| *name == column.name);
        if in_order {
            let values = row
                .iter()
                .zip(&self.columns)
                .map(|((_, value), column)| {
                    normalize(&column.ty, column.nullable, value.reborrow())
                        .map(Some)
                        .map_err(|rule| column.value_fault(rule, value))
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let key = self.encode_key_of(&values)?;
            return Ok(Checked { values, key });
        }
        let mut at = Vec::with_capacity(row.len());
        for (name, _) in row {
            match self.names.get(*name) {
                Some(&i) => at.push(i),
                None => return Err(Fault::Unknown((*name).to_owned())),
            }
        }
        let mut given: Vec<Option<&'r Value<'_>>> = vec![None; self.columns.len()];
        for (&i, (name, value)) in at.iter().zip(row) {
            if given[i].replace(value).is_some() {
                return Err(Fault::Value(
                    Some((*name).to_owned()),
                    ValueRule::RepeatedColumn,
                ));
            }
        }
        if let Some(&i) = self.key_columns.iter().find(|&&i| given[i].is_none()) {
            return Err(self.columns[i].fault(ValueRule::MissingKeyColumn));
        }
        let mut values = Vec::with_capacity(self.columns.len());
        for (column, value) in self.columns.iter().zip(given) {
            values.push(match value {
                Some(value) => Some(
                    normalize(&column.ty, column.nullable, value.reborrow())
                        .map_err(|rule| column.value_fault(rule, value))?,
                ),
                None if fill => Some(column.missing()?),
                None => None,
            });
        }
        let key = self.encode_key_of(&values)?;
        Ok(Checked { values, key })
    }

    /// The encoded primary key of `values`, which give every key column.
    fn encode_key_of(&self, values: &[Option<Value<'_>>]) -> std::result::Result<Vec<u8>, Fault> {
        // A key of one column, the usual one, is encoded without collecting its values.
        if let [i] = self.key_columns[..] {
            let value = self.fold_key(0, values[i].as_ref().expect("a key column").reborrow());
            return Ok(encode_key(&self.key_types, std::slice::from_ref(&value))?);
        }
        let key: Vec<Value<'_>> = (self.key_columns.iter().enumerate())
            .map(|(k, &i)| self.fold_key(k, values[i].as_ref().expect("a key column").reborrow()))
            .collect();
        Ok(encode_key(&self.key_types, &key)?)
    }

    /// `value` of the primary key column `k` as the key holds it: folded for a `ci` or `ci_ai` text (IC3).
    fn fold_key<'v>(&self, k: usize, value: Value<'v>) -> Value<'v> {
        let collation = self.key_collations.get(k).copied().unwrap_or_default();
        folded(collation, &value).unwrap_or(value)
    }

    /// The text of the primary key of `values`, one per live column, for the data of a duplicate key (E17).
    pub(super) fn key_text(&self, values: &[Value<'_>]) -> String {
        let key: Vec<Value<'_>> = self
            .key_columns
            .iter()
            .map(|&i| values[i].reborrow())
            .collect();
        key_text(&key)
    }

    /// `values` with a column the row does not give filled with its default or null, the rules of an insert (E10).
    fn fill<'v>(
        &self,
        values: Vec<Option<Value<'v>>>,
    ) -> std::result::Result<Vec<Value<'v>>, Fault> {
        values
            .into_iter()
            .zip(&self.columns)
            .map(|(value, column)| match value {
                Some(value) => Ok(value),
                None => column.missing(),
            })
            .collect()
    }

    /// The row of `values`, one per live column, in the current version, after checking its size (E18). Its
    /// navigation indexes (D1) are built in `tx`'s fallible way (P13, T11).
    fn encode<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        values: &[Value<'_>],
    ) -> Result<std::result::Result<Vec<u8>, Fault>> {
        let encoding = self.layout.try_prepare(tx, values)?;
        if encoding.len() > MAX_ROW {
            return Ok(Err(Fault::Size(SizeSubject::Row, encoding.len())));
        }
        let mut row = Vec::new();
        self.layout.encode_prepared(values, &encoding, &mut row);
        Ok(Ok(row))
    }

    /// The encoded primary key of `key`, its values in key order, to read or delete a row: a key with fewer values
    /// than the primary key fails with its first missing column, one with more with a malformed range (E12), and
    /// each value is checked for its column, then the key's size.
    fn lookup_key(&self, key: &[Value<'_>]) -> std::result::Result<Vec<u8>, Fault> {
        if key.len() > self.key_columns.len() {
            return Err(Fault::Value(None, ValueRule::InvalidRange));
        }
        if let Some(&i) = self.key_columns.get(key.len()) {
            return Err(self.columns[i].fault(ValueRule::MissingKeyColumn));
        }
        let values = (key.iter().zip(&self.key_columns).enumerate())
            .map(|(k, (value, &i))| {
                let column = &self.columns[i];
                let value = normalize(&column.ty, false, value.reborrow());
                Ok::<_, Fault>(self.fold_key(k, value.map_err(|rule| column.fault(rule))?))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(encode_key(&self.key_types, &values)?)
    }

    /// The byte bounds of the range of `prefix` and the bounds `lower` and `upper` on the next key column (E12), as
    /// [`key_range`] gives them, with the failures of public validation named for `table` in `folder`: a value that
    /// breaks its column's rules, with the column; a malformed range; a prefix or bound over the maximum of a key.
    pub(super) fn key_range<'v>(
        &self,
        folder: Folder<'_>,
        table: &str,
        prefix: &[Value<'v>],
        lower: Bound<&Value<'v>>,
        upper: Bound<&Value<'v>>,
    ) -> Result<KeyRange> {
        // The values fold before they are checked and measured, so ranges and sizes follow the keys (IC3, IC7).
        let prefix: Vec<Value<'v>> = (prefix.iter().enumerate())
            .map(|(k, value)| self.fold_key(k, value.clone()))
            .collect();
        let bound =
            |bound: Bound<&Value<'v>>| bound.map(|v| self.fold_key(prefix.len(), v.clone()));
        let (lower, upper) = (bound(lower), bound(upper));
        key_range(&self.key_types, &prefix, lower.as_ref(), upper.as_ref()).map_err(|error| {
            let fault = match error {
                KeyError::Value {
                    column: Some(k),
                    rule,
                } => self.columns[self.key_columns[k]].fault(rule),
                error => Fault::from(error),
            };
            fault.error(folder, table)
        })
    }

    /// As [`Reader::decode`] of the entry `key`, `bytes` without `check`, into `row`, a row read before: a row of the
    /// current version with a key of one column, when `row` holds such a row of this reader, only takes the place of
    /// its key and bytes, without building another row. Always inlined: out of line, the scan hands its entry through
    /// a temporary copy on every row, about 8 % of W27's time on Windows.
    #[inline(always)]
    pub(super) fn decode_into<'t, S: PageSource + ?Sized>(
        self: &'t Arc<Self>,
        tx: &'t S,
        table: At<'_>,
        versions: &mut Versions<'t>,
        (key, bytes): (&'t [u8], &'t [u8]),
        row: &mut TableRow<'t>,
    ) -> Result<()> {
        if let TableRow {
            reader,
            stored:
                Stored::Row {
                    key: Cow::Borrowed(row_key),
                    starts: None,
                    bytes: row_bytes,
                    old: None,
                    defaults: None,
                },
        } = row
            && std::ptr::eq::<Reader>(&**reader, &**self)
            && self.key_types.len() == 1
            && self.layout.row(bytes).is_ok()
        {
            *row_key = key;
            *row_bytes = bytes;
            return Ok(());
        }
        *row = self.decode(tx, table, versions, Cow::Borrowed(key), bytes, false)?;
        Ok(())
    }

    /// The position of the live column `name`. Comparing the names of a table of a few columns costs less than hashing
    /// `name` for the map: on a scan of W23's table that read a column by name, the hash took 16 % of the time.
    #[inline]
    fn position(&self, name: &str) -> Option<usize> {
        if self.columns.len() <= NAMES_COMPARED {
            self.columns.iter().position(|column| column.name == name)
        } else {
            self.names.get(name).copied()
        }
    }

    /// The row that an update of `old` with `values` (one per live column, `None` for one it does not give) writes,
    /// when the update gives, besides the primary key, only fixed-width columns of a row of the current version: the
    /// stored bytes with those columns rewritten, which are the bytes [`Reader::encode`] gives for the merged row, or
    /// [`Patch::Identical`] when each of them already holds its value. `None` for any other update, which merges and
    /// encodes the whole row. `values` come from [`Reader::check`], normalized for their columns: a null in a column
    /// without nulls or a value of another type failed there, before the row was read.
    fn patch(&self, old: &TableRow<'_>, values: &[Option<Value<'_>>]) -> Option<Patch> {
        let Stored::Row {
            bytes, old: None, ..
        } = &old.stored
        else {
            return None;
        };
        // A row over the maximum size fails in the encoding (E18), as before.
        if bytes.len() > MAX_ROW {
            return None;
        }
        // The key's columns give the key the row is under, so they hold their values already.
        let given = || {
            values
                .iter()
                .enumerate()
                .filter_map(|(i, value)| Some((i, value.as_ref()?)))
                .filter(|(i, _)| !self.fast[*i].primary_key)
        };
        let mut identical = true;
        for (i, value) in given() {
            if !self.fast[i].slot.is_fixed() {
                return None;
            }
            identical &= value.same(&old.value(i).expect("a live column"));
        }
        if identical {
            return Some(Patch::Identical);
        }
        let mut row = bytes.to_vec();
        for (i, value) in given() {
            self.fast[i].slot.write(&mut row, value);
        }
        Some(Patch::Row(row))
    }

    /// The row stored under `key` as `bytes` in the rows tree of `table`, with every live column (E11): a column of
    /// the row's version by its place in that version, which the history tree gives for an older one, resolved once
    /// into `versions` (document 1, *Cost of mixed versions*); a fixed-width key column from the key; a column added
    /// after the row was written, null or its default, a text, bytes or vector default borrowed from the table's
    /// catalog entry (D11). Its values are decoded when they are read.
    ///
    /// Reading by key and scanning do not check the row's content (L1 of the row reads PRD): a version the table never
    /// had, a header that Krummi does not write and a row short of its fixed part are damage of the page that holds
    /// the row, and a version missing from the history damage of the history's page (G6); a column of a row whose
    /// content is malformed reads a value that is not the written one, or panics (L2). With `check`, for the row that
    /// an update replaces (L3), its key and each column it stores are checked too, and their failure is damage of the
    /// row's page.
    pub(super) fn decode<'t, S: PageSource + ?Sized>(
        self: &'t Arc<Self>,
        tx: &'t S,
        table: At<'_>,
        versions: &mut Versions<'t>,
        key: Cow<'t, [u8]>,
        bytes: &'t [u8],
        check: bool,
    ) -> Result<TableRow<'t>> {
        let damaged = || row_damage(tx, table.rows_root, &key);
        let version = row_version(bytes).map_err(|_| damaged())?;
        let current = self.layout.version();
        let old =
            if version == current {
                None
            } else if (1..current).contains(&version) {
                Some(match versions.old.entry(version) {
                    Entry::Occupied(entry) => Arc::clone(entry.get()),
                    Entry::Vacant(entry) => Arc::clone(
                        entry.insert(Arc::new(self.version_layout(tx, table.history, version)?)),
                    ),
                })
            } else {
                return Err(damaged());
            };
        let layout = old.as_ref().map_or(&self.layout, |old| &old.layout);
        let row = layout.row(bytes).map_err(|_| damaged())?;
        if check && !self.content_passes(&key, row, old.as_deref()) {
            return Err(damaged());
        }
        // A key of one column starts at 0; a longer one keeps where each column starts, so that reading every column
        // walks it once.
        let starts = (self.key_types.len() > 1).then(|| key_starts(&self.key_types, &key));
        let added_stored = |old: &OldVersion| {
            self.columns
                .iter()
                .zip(&old.places)
                .any(|(column, place)| place.is_none() && needs_stored(&column.default))
        };
        let defaults = match &old {
            Some(old) if added_stored(old) => Some(match &versions.defaults {
                Some(stored) => Arc::clone(stored),
                None => Arc::clone(
                    versions
                        .defaults
                        .insert(Arc::new(self.stored_defaults(tx, table.name)?)),
                ),
            }),
            _ => None,
        };
        Ok(self.stored_row(key, starts, bytes, old, defaults))
    }

    /// Whether `key` and `row`, of the current version or of `old`, hold what Krummi writes: a key of the primary key
    /// columns, and each live column the row stores decodes (the checks of the row an update replaces, L3).
    fn content_passes(&self, key: &[u8], row: Row<'_, '_>, old: Option<&OldVersion>) -> bool {
        is_key(&self.key_types, key)
            && match old {
                // Only the columns the check can reject, every live column being in the rows of the current version.
                None => self
                    .checks
                    .iter()
                    .all(|(slot, ty)| row.check_slot(*slot, ty).is_ok()),
                Some(old) => self.columns.iter().zip(&old.places).all(|(column, place)| {
                    column.in_key.is_some() || place.is_none_or(|place| row.check(place).is_ok())
                }),
            }
    }

    /// A row that [`Reader::decode`] read, borrowing this reader.
    fn stored_row<'t>(
        self: &'t Arc<Self>,
        key: Cow<'t, [u8]>,
        starts: Option<Vec<u16>>,
        bytes: &'t [u8],
        old: Option<Arc<OldVersion>>,
        defaults: Option<Arc<Vec<Value<'t>>>>,
    ) -> TableRow<'t> {
        TableRow {
            reader: RowReader::Kept(self, self),
            stored: Stored::Row {
                key,
                starts,
                bytes,
                old,
                defaults,
            },
        }
    }

    /// The value of the live column `i` of the row `key`, `bytes`, which [`Reader::decode`] read: one that is not the
    /// written value, or a panic, for a malformed row (L2 of the row reads PRD).
    #[inline]
    fn stored_value<'t>(
        &self,
        key: &[u8],
        starts: Option<&[u16]>,
        bytes: &'t [u8],
        old: Option<&OldVersion>,
        defaults: Option<&[Value<'t>]>,
        i: usize,
    ) -> Value<'t> {
        let column = &self.columns[i];
        if let Some(k) = column.in_key {
            let start = starts.map_or(0, |starts| usize::from(starts[k]));
            return key_value(&self.key_types[k], &key[start..]);
        }
        let (layout, place) = match old {
            None => (&self.layout, Some(i)),
            Some(old) => (&old.layout, old.places[i]),
        };
        match place {
            Some(place) => layout
                .row(bytes)
                .expect("a row that its layout read")
                .read(place),
            None if needs_stored(&column.default) => {
                defaults.expect("the stored defaults of an older row")[i].clone()
            }
            None => column.default.clone(),
        }
    }

    /// The bytes the column `i` of a stored row takes, when they are in the row, without reading them (ST1 of the
    /// statistics PRD: a large value is counted without being read).
    fn stored_len(&self, bytes: &[u8], old: Option<&OldVersion>, i: usize) -> StoredLen {
        match self.stored_slice(bytes, old, i) {
            Ok(Some(slice)) => StoredLen::Len(slice.len()),
            Ok(None) => StoredLen::NotStored,
            Err(_) => StoredLen::Invalid,
        }
    }

    /// How many bytes come before the variable section of a stored row: its header, null bitmap, fixed section and end
    /// offsets; only the header for a row whose layout does not hold it.
    fn metadata_len(&self, bytes: &[u8], old: Option<&OldVersion>) -> usize {
        let layout = old.map_or(&self.layout, |old| &old.layout);
        layout
            .row(bytes)
            .map_or(1, |row| row.variable_start().max(1))
    }

    /// The bytes of the column `i` in a stored row, without reading them: `Ok(None)` for a column not stored there, and
    /// an error for a layout that does not hold it.
    fn stored_slice<'b>(
        &self,
        bytes: &'b [u8],
        old: Option<&OldVersion>,
        i: usize,
    ) -> std::result::Result<Option<&'b [u8]>, RowDamaged> {
        let column = &self.columns[i];
        if column.in_key.is_some() {
            return Ok(None);
        }
        let (layout, place) = match old {
            None => (&self.layout, Some(i)),
            Some(old) => (&old.layout, old.places[i]),
        };
        let Some(place) = place else {
            return Ok(None);
        };
        layout.row(bytes).and_then(|row| row.column_bytes(place))
    }

    /// The default of each live column, [`Value::Null`] for one without, borrowed from the catalog entry `name` of
    /// the table, whose schema is this reader's (D11, AC20). An entry that is not there or does not hold this schema is
    /// damage of the catalog page that should hold it (G6).
    fn stored_defaults<'t, S: PageSource + ?Sized>(
        &self,
        tx: &'t S,
        name: &str,
    ) -> Result<Vec<Value<'t>>> {
        let Some(located) = krummi_tree::catalog::lookup_with_extra(tx, name)? else {
            let leaf = tx
                .slot(krummi_tree::catalog::ROOT_SLOT)
                .and_then(|root| krummi_tree::leaf_of(tx, root, name.as_bytes()));
            return Err(match leaf {
                Ok(page) => tx.damaged(page),
                Err(error) => error,
            });
        };
        let stored = decode_defaults(located.extra)
            .filter(|stored| {
                stored.len() == self.columns.len()
                    && stored.iter().zip(&self.columns).all(|((id, default), c)| {
                        *id == c.id && default.is_some() != matches!(c.default, Value::Null)
                    })
            })
            .ok_or_else(|| tx.damaged(located.page))?;
        Ok(stored
            .into_iter()
            .map(|(_, default)| default.unwrap_or(Value::Null))
            .collect())
    }

    /// The layout of the rows of `version`, an older one, from the history tree at `history`, and the place in it of
    /// each live column (`None` for a column added after it). A version that is not there, or does not decode, is
    /// damage of the history's page (G6).
    fn version_layout<S: PageSource + ?Sized>(
        &self,
        tx: &S,
        history: u64,
        version: u16,
    ) -> Result<OldVersion> {
        let key = version_key(version);
        let damaged = || match krummi_tree::leaf_of(tx, history, &key) {
            Ok(page) => tx.damaged(page),
            Err(error) => error,
        };
        let bytes = krummi_tree::get(tx, history, &key)?.ok_or_else(damaged)?;
        let (_, columns) = decode_version(bytes).ok_or_else(damaged)?;
        let layout = RowLayout::new(version, columns);
        let at: HashMap<u64, usize> = layout
            .columns()
            .iter()
            .enumerate()
            .map(|(place, c)| (c.id, place))
            .collect();
        let places = self
            .columns
            .iter()
            .map(|c| at.get(&c.id).copied())
            .collect();
        Ok(OldVersion { layout, places })
    }
}

/// What a read of rows resolves once for all its rows (document 1, *Cost of mixed versions*): the layouts of the older
/// row versions it has met, each read from the history tree once, and the defaults of the live columns borrowed from
/// the table's catalog entry, read when the first older row needs a text, bytes or vector default. A scan keeps one
/// for all its rows.
#[derive(Default)]
pub(super) struct Versions<'t> {
    old: HashMap<u16, Arc<OldVersion>>,
    defaults: Option<Arc<Vec<Value<'t>>>>,
}

/// A live column as the typed reads and the update patch need it, together so that they touch one small record.
#[derive(Clone, Copy)]
pub(super) struct FastColumn {
    /// Where it is in rows of the current version.
    pub(super) slot: Slot,
    ty: ColumnType,
    /// Whether the key holds it instead of the row: a fixed-width primary key column.
    in_key: bool,
    /// Whether it is a primary key column, of any width.
    primary_key: bool,
}

/// Whether a default is borrowed from the table's catalog entry (D11) rather than kept by the reader: a text, bytes,
/// vector or JSON one.
pub(super) fn needs_stored(default: &Value<'_>) -> bool {
    matches!(
        default,
        Value::String(_) | Value::Bytes(_) | Value::Vector(_) | Value::Json(_)
    )
}

/// The readers of the tables whose rows a transaction reads, kept until it ends, so that its rows borrow their reader
/// instead of counting a reference to it, which costs two atomic operations per row. Each reader is kept under a key: a
/// read transaction keeps one per table, by the root of its history tree, since its snapshot does not change; a write
/// transaction keeps one per schema a table had in it, by its reader's address. An append-only hash trie: each kept
/// reader has [`FANOUT`] children, and a key goes down by the successive 4-bit digits of its hash, so finding a reader
/// among `n` takes about log16 `n` steps, whatever the order of the tables. A kept reader never moves, so a reference
/// to it lives as long as the transaction.
#[derive(Default)]
pub(crate) struct Readers {
    root: OnceLock<Box<Kept>>,
}

/// The children of each kept reader in [`Readers`], one per digit of a key's hash, of [`DIGIT`] bits.
const FANOUT: usize = 16;
/// The bits of a digit of a key's hash: between 1 and 63, so that a hash has several digits.
const DIGIT: u32 = FANOUT.trailing_zeros();
const _: () = assert!(FANOUT.is_power_of_two() && DIGIT > 0 && DIGIT < u64::BITS);

/// A reader of [`Readers`], with its key and its children.
pub(crate) struct Kept {
    key: u64,
    pub(super) reader: Arc<Reader>,
    children: [OnceLock<Box<Kept>>; FANOUT],
}

impl Readers {
    /// The reader kept under `key`, or `make()` kept under it.
    pub(crate) fn keep(&self, key: u64, make: impl FnOnce() -> Arc<Reader>) -> &Kept {
        let mut make = Some(make);
        let mut made = None;
        // A product by an odd constant is a bijection: distinct keys have distinct hashes, so their paths part within
        // the digits of a hash.
        let mut hash = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut slot = &self.root;
        loop {
            match slot.get() {
                Some(kept) if kept.key == key => return kept,
                Some(kept) => {
                    slot = &kept.children[(hash >> (u64::BITS - DIGIT)) as usize];
                    hash <<= DIGIT;
                }
                None => {
                    let reader = made
                        .take()
                        .unwrap_or_else(|| make.take().expect("made once")());
                    // Another thread of a shared read transaction may have kept one first: the loop then reads it,
                    // and keeps this one further down if it is under another key.
                    if let Err(not_kept) = slot.set(Box::new(Kept {
                        key,
                        reader,
                        children: Default::default(),
                    })) {
                        made = Some(not_kept.reader);
                    }
                }
            }
        }
    }
}

/// The key of the reader of a table of a write transaction in its [`Readers`]: the reader's address, which no other
/// reader has while it is kept.
pub(crate) fn write_key(reader: &Arc<Reader>) -> u64 {
    Arc::as_ptr(reader) as usize as u64
}

/// Where the rows of a table are: the name of its catalog entry, which holds its current schema, and the roots of its
/// rows tree and its history tree.
#[derive(Clone, Copy)]
pub(super) struct At<'a> {
    pub(super) name: &'a str,
    pub(super) rows_root: u64,
    pub(super) history: u64,
}

/// The layout of an older row version, and the place in it of each live column (`None` for one added after it).
pub(super) struct OldVersion {
    pub(super) layout: RowLayout,
    pub(super) places: Vec<Option<usize>>,
}

/// The damage error of the page that holds the row of `key` in the rows tree at `rows_root`: the first page of its value
/// run, or its leaf.
pub(super) fn row_damage<S: PageSource + ?Sized>(tx: &S, rows_root: u64, key: &[u8]) -> Error {
    let page = krummi_tree::run_of(tx, rows_root, key).and_then(|run| match run {
        Some((first, _)) => Ok(first),
        None => krummi_tree::leaf_of(tx, rows_root, key),
    });
    match page {
        Ok(page) => tx.damaged(page),
        Err(error) => error,
    }
}

/// A row read from a table (E11): every live column in schema order, each by its name or by its position among the
/// live columns, with null or its default in a column added after the row was written; a dropped column never
/// appears. Each value is decoded when it is asked for; reading and scanning do not check a row's content, so a
/// column of a malformed row, in a page whose integrity holds, reads a value that is not the written one or panics
/// (L2 of the row reads PRD). Text, bytes,
/// vectors and JSON documents borrow the transaction's pages without copying them (D11), so the row and its values
/// live until the next operation that may modify the transaction.
pub struct TableRow<'t> {
    pub(super) reader: RowReader<'t>,
    pub(super) stored: Stored<'t>,
}

/// The reader of a [`TableRow`]: the one its transaction keeps, or its own once the row is owned.
pub(super) enum RowReader<'t> {
    /// The reader, and the `Arc` that holds it, for [`TableRow::into_owned`].
    Kept(&'t Reader, &'t Arc<Reader>),
    Owned(Arc<Reader>),
}

impl Deref for RowReader<'_> {
    type Target = Reader;

    #[inline]
    fn deref(&self) -> &Reader {
        match self {
            RowReader::Kept(reader, _) => reader,
            RowReader::Owned(reader) => reader,
        }
    }
}

/// What a [`TableRow`] holds.
pub(super) enum Stored<'t> {
    /// The stored row: its encoded primary key and its bytes, the layout of its version when it is an older one, and
    /// the defaults borrowed from the catalog when it needs them.
    Row {
        key: Cow<'t, [u8]>,
        /// Where each column of a key of several columns starts ([`key_starts`]); `None` for one column.
        starts: Option<Vec<u16>>,
        bytes: &'t [u8],
        old: Option<Arc<OldVersion>>,
        defaults: Option<Arc<Vec<Value<'t>>>>,
    },
    /// Its values, owned ([`TableRow::into_owned`]).
    Owned(Vec<Value<'static>>),
}

impl<'t> TableRow<'t> {
    /// The number of live columns.
    pub fn len(&self) -> usize {
        self.reader.columns.len()
    }

    /// Whether the row has no columns, which a row never has: a table has at least one column (E4).
    pub fn is_empty(&self) -> bool {
        self.reader.columns.is_empty()
    }

    /// The value of the live column at `position`, in schema order. A row read decodes it from the stored bytes, so a
    /// text, bytes, vector or JSON value borrows the page; a row made by [`into_owned`](Self::into_owned) gives a copy
    /// of the value it owns.
    #[inline]
    pub fn value(&self, position: usize) -> Option<Value<'t>> {
        if position >= self.len() {
            return None;
        }
        Some(match &self.stored {
            Stored::Row {
                key,
                starts,
                bytes,
                old,
                defaults,
            } => self.reader.stored_value(
                key,
                starts.as_deref(),
                bytes,
                old.as_deref(),
                defaults.as_ref().map(|d| d.as_slice()),
                position,
            ),
            Stored::Owned(values) => values[position].clone(),
        })
    }

    /// The bytes of the live column at `position` in the stored row, a vector with the norm a cosine column stores
    /// after it (NV6 of the vector kernels PRD): `None` for a null, a column the row does not store (a key column, or
    /// one added after it, which reads its default) and a row made by [`into_owned`](Self::into_owned).
    pub(crate) fn stored_bytes(&self, position: usize) -> Option<&'t [u8]> {
        match &self.stored {
            Stored::Row { bytes, old, .. } if position < self.len() => (self
                .reader
                .stored_slice(bytes, old.as_deref(), position)
                .ok())
            .flatten(),
            _ => None,
        }
    }

    /// The bytes the live column at `position` takes in the stored row, without reading them, when it is stored there
    /// (ST1 of the statistics PRD).
    pub(crate) fn stored_len(&self, position: usize) -> StoredLen {
        match &self.stored {
            Stored::Row { bytes, old, .. } if position < self.len() => {
                self.reader.stored_len(bytes, old.as_deref(), position)
            }
            _ => StoredLen::NotStored,
        }
    }

    /// Whether the row lives in a value run, off its leaf (D2 of the trees PRD).
    pub(crate) fn in_run(&self) -> bool {
        matches!(&self.stored, Stored::Row { key, bytes, .. }
            if bytes.len() > krummi_tree::max_inline_value(key.len()))
    }

    /// The pages of the row's value run that hold its live column at `position`, counted from the run's first page,
    /// without reading them: `None` when the row is not in a run or the column is not stored in it (ST14 of the
    /// statistics PRD counts them).
    pub(crate) fn run_pages(&self, position: usize) -> Option<RangeInclusive<usize>> {
        match &self.stored {
            Stored::Row { bytes, old, .. } if self.in_run() && position < self.len() => {
                let column = (self.reader)
                    .stored_slice(bytes, old.as_deref(), position)
                    .ok()
                    .flatten()?;
                let start = PAGE_HEADER_SIZE + (column.as_ptr() as usize - bytes.as_ptr() as usize);
                Some(start / PAGE_SIZE..=(start + column.len().max(1) - 1) / PAGE_SIZE)
            }
            _ => None,
        }
    }

    /// The pages of the row's value run that hold what comes before its values (header, null bitmap, fixed section and
    /// end offsets), counted from the run's first page: `None` when the row is not in a run (ST14 of the statistics PRD
    /// counts them for every row a sample reads).
    pub(crate) fn run_metadata_pages(&self) -> Option<RangeInclusive<usize>> {
        match &self.stored {
            Stored::Row { bytes, old, .. } if self.in_run() => {
                let len = self.reader.metadata_len(bytes, old.as_deref());
                Some(0..=(PAGE_HEADER_SIZE + len - 1) / PAGE_SIZE)
            }
            _ => None,
        }
    }

    /// Every page of the row's value run, counted from the run's first page: `None` when the row is not in a run (a
    /// sample that reads the run whole and checked counts them, TJ23 of the text and JSON conditions PRD).
    pub(crate) fn run_all_pages(&self) -> Option<RangeInclusive<usize>> {
        match &self.stored {
            Stored::Row { bytes, .. } if self.in_run() => {
                Some(0..=(PAGE_HEADER_SIZE + bytes.len() - 1) / PAGE_SIZE)
            }
            _ => None,
        }
    }

    /// The value of the live column `name`.
    pub fn get(&self, name: &str) -> Option<Value<'t>> {
        self.reader.position(name).and_then(|i| self.value(i))
    }

    /// The name of the live column at `position`.
    pub fn name(&self, position: usize) -> Option<&str> {
        self.reader.columns.get(position).map(|c| c.name.as_str())
    }

    /// The values of the live columns, in schema order.
    pub fn values(&self) -> impl ExactSizeIterator<Item = Value<'t>> + '_ {
        (0..self.len()).map(|i| self.value(i).expect("a live column"))
    }

    /// The live columns' names with their values, in schema order.
    pub fn columns(&self) -> impl ExactSizeIterator<Item = (&str, Value<'t>)> + '_ {
        self.reader
            .columns
            .iter()
            .map(|c| c.name.as_str())
            .zip(self.values())
    }

    /// The row with its borrowed values copied, so that it outlives its transaction's next change.
    pub fn into_owned(self) -> TableRow<'static> {
        let values = match self.stored {
            Stored::Owned(values) => values,
            Stored::Row { .. } => self.values().map(Value::into_owned).collect(),
        };
        TableRow {
            reader: RowReader::Owned(Arc::clone(self.reader.shared())),
            stored: Stored::Owned(values),
        }
    }
}

impl RowReader<'_> {
    /// The `Arc` that holds the reader.
    pub(super) fn shared(&self) -> &Arc<Reader> {
        match self {
            RowReader::Kept(_, reader) => reader,
            RowReader::Owned(reader) => reader,
        }
    }
}

impl<'t> TableRow<'t> {
    /// The live column at `position` read as `T` without building a [`Value`]: the column's stored bytes for a column
    /// of the row outside the key; otherwise its value. `None` for a null or a position past the live columns. Panics
    /// when `T` is not read from the column's type.
    #[inline]
    fn typed<T: ReadAs>(&self, position: usize) -> Option<T::Output<'t>> {
        let reader = &*self.reader;
        let column = reader.fast.get(position)?;
        if !T::accepts(&column.ty) {
            let column = &reader.columns[position];
            panic!(
                "the column {} is a {}, not a {}",
                column.name,
                column.ty,
                T::NAME
            );
        }
        if let Stored::Row { bytes, old, .. } = &self.stored
            && !column.in_key
        {
            match old {
                None => {
                    return reader
                        .layout
                        .slot_bytes(bytes, column.slot)
                        .map(|b| T::stored(&column.ty, b));
                }
                // An older row reads the column's bytes with its version's layout, without decoding them, as a row
                // of the current version does; a column added after it reads its default as a value.
                Some(old) => {
                    if let Some(place) = old.places[position] {
                        return old
                            .layout
                            .row(bytes)
                            .expect("a row that its layout read")
                            .column_bytes(place)
                            .unwrap_or_else(|RowDamaged| {
                                panic!("a malformed row: a column outside it")
                            })
                            .map(|b| T::stored(&column.ty, b));
                    }
                }
            }
        }
        match self.value(position)? {
            Value::Null => None,
            other => Some(T::value(other)),
        }
    }
}

impl<'t> TableRow<'t> {
    /// The value of the `ulid` column at `position` (see the typed reads); a key column is read from its element in
    /// the key, a type code and the 16 bytes.
    #[inline]
    pub fn ulid(&self, position: usize) -> Option<Ulid> {
        let reader = &*self.reader;
        if let Some(column) = reader.fast.get(position)
            && column.in_key
            && matches!(column.ty, ColumnType::Ulid)
            && let Stored::Row { key, starts, .. } = &self.stored
        {
            let start = starts.as_ref().map_or(0, |starts| {
                usize::from(starts[reader.columns[position].in_key.expect("a key column")])
            });
            return Some(<Ulid as ReadAs>::key(&column.ty, &key[start..]));
        }
        self.typed::<Ulid>(position)
    }

    /// The stored bytes of the `string` column at `position`, the UTF-8 of its text (see the typed reads): as
    /// [`text`](Self::text) without checking them, so a malformed text is returned as it is stored.
    #[inline]
    pub fn text_bytes(&self, position: usize) -> Option<Cow<'t, [u8]>> {
        self.typed::<TextBytes>(position)
    }
}

/// Typed accessors of [`TableRow`]: `$method` reads a column as `$read`, the [`ReadAs`] type of the projections.
macro_rules! typed_accessors {
    ($($method:ident, $name:literal, $read:ty, $out:ty;)*) => {
        /// Typed reads of a column: each returns the column's value as its Rust type, without building a [`Value`],
        /// which costs less in a scan that reads every column; `None` for a null or a position past the live
        /// columns. Each panics on a column of another type; [`TableRow::value`] reads any column.
        impl<'t> TableRow<'t> {
            $(
                #[doc = concat!("The value of the `", $name, "` column at `position` (see the typed reads).")]
                #[inline]
                pub fn $method(&self, position: usize) -> Option<$out> {
                    self.typed::<$read>(position)
                }
            )*
        }
    };
}

typed_accessors! {
    bool, "bool", bool, bool;
    i8, "i8", i8, i8;
    i16, "i16", i16, i16;
    i32, "i32", i32, i32;
    i64, "i64", i64, i64;
    u8, "u8", u8, u8;
    u16, "u16", u16, u16;
    u32, "u32", u32, u32;
    u64, "u64", u64, u64;
    f32, "f32", f32, f32;
    f64, "f64", f64, f64;
    date, "date", Date, i32;
    time, "time", Time, i64;
    timestamp, "timestamp", Timestamp, i64;
    duration, "duration", Duration, i64;
    uuid, "uuid", Uuid, Uuid;
    text, "string", Text, Cow<'t, str>;
    bytes, "bytes", Bytes, Cow<'t, [u8]>;
    json, "json", JsonDocument, Json<'t>;
}

impl fmt::Debug for TableRow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.columns()).finish()
    }
}

/// What [`Reader::patch`] gives for an update.
enum Patch {
    /// Every column the update gives already holds its value: nothing to write (E10).
    Identical,
    /// The row to write.
    Row(Vec<u8>),
}

/// What [`WriteTransaction::upsert_row`] did (E10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Upserted {
    /// The row did not exist: it was inserted.
    Inserted,
    /// The row existed: the columns given were updated, or nothing changed for an identical update.
    Updated,
}

/// A write of a row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Insert,
    Update,
    Upsert,
}

/// How a write changed the row count of a table.
#[derive(Clone, Copy)]
pub(super) enum RowCount {
    Kept,
    Added,
    Removed(u64),
}

/// The bytes a column takes in a stored row (ST1 of the statistics PRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoredLen {
    /// Its value takes this many bytes in the row.
    Len(usize),
    /// It is not in the row: a key column, a null, or a column added after the row (its default).
    NotStored,
    /// The row's layout does not hold it: the row is malformed.
    Invalid,
}

/// What a write of a row did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Written {
    Inserted,
    Updated,
    /// Updated with what it already had: nothing written.
    Unchanged,
    NotFound,
}

impl ReadTransaction<'_> {
    /// The row of `table` whose primary key is `key`, its values in key order, as the snapshot has it, or `None`
    /// (E11). Fails, in this order, with [`ErrorKind::Misuse`](crate::ErrorKind::Misuse) for a table opened in
    /// another transaction; with [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) for a key that misses
    /// a column, has more values than the key, or a value that breaks its column's rules (a null among them); with
    /// [`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) for a key of more than 2,048 bytes in its stored
    /// form; and with damage of a page it needs (E19). The row's content is not checked (see [`TableRow`]).
    pub fn get_row(
        &self,
        table: &ReadTable<'_>,
        key: &[Value<'_>],
    ) -> Result<Option<TableRow<'_>>> {
        self.check_table(table)?;
        let key = table
            .reader
            .lookup_key(key)
            .map_err(|fault| fault.error(self.folder, &table.name))?;
        let reader = &self
            .readers
            .keep(table.history, || Arc::clone(&table.reader))
            .reader;
        table.counters.primary.add(Tree::Seeks, 1);
        match krummi_tree::get(&self.inner, table.rows_root, &key)? {
            Some(bytes) => {
                let row = reader.decode(
                    &self.inner,
                    table.at(),
                    &mut Versions::default(),
                    Cow::Owned(key),
                    bytes,
                    false,
                )?;
                table.counters.primary.add(Tree::Read, 1);
                Ok(Some(row))
            }
            None => Ok(None),
        }
    }
}

/// The operations on rows of a write transaction (E10, E11, E16, E17). The failures of public validation
/// ([`ErrorKind::InvalidSize`](crate::ErrorKind::InvalidSize) of a column name, a primary key or a row;
/// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound) for a handle of a deleted table;
/// [`ErrorKind::DifferentSchema`](crate::ErrorKind::DifferentSchema),
/// [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) and
/// [`ErrorKind::DuplicateKey`](crate::ErrorKind::DuplicateKey); and the misuse of a handle of another transaction)
/// have no effect and do not prevent the commit; any other failure does (T11).
impl WriteTransaction<'_> {
    /// Inserts `row` into `table` (E10): a column the row does not give takes its default or, without one, null.
    /// Fails, after the checks of E17 (see the module's documentation), with
    /// [`ErrorKind::DuplicateKey`](crate::ErrorKind::DuplicateKey), naming the table and the key's values, if the
    /// primary key exists, even when the row is identical.
    pub fn insert_row(&mut self, table: &WriteTable<'_>, row: &[(&str, Value<'_>)]) -> Result<()> {
        self.write_row(table, row, Op::Insert)?;
        let which = if self.bulk {
            Rows::BulkLoaded
        } else {
            Rows::Inserted
        };
        self.count_rows(table, which, 1);
        Ok(())
    }

    /// Updates the row of `table` with the primary key of `row`, changing only the columns `row` gives (E10), and
    /// returns whether the row was there: a missing row changes nothing. An update that leaves the row as it reads
    /// is identical and writes nothing. The row is written in the current schema version. The size of the row it
    /// would give is checked after reading the row (E17).
    pub fn update_row(
        &mut self,
        table: &WriteTable<'_>,
        row: &[(&str, Value<'_>)],
    ) -> Result<bool> {
        let written = self.write_row(table, row, Op::Update)?;
        self.count_written(table, written);
        Ok(written != Written::NotFound)
    }

    /// Updates the row of `table` with the primary key of `row` as [`update_row`](Self::update_row) does if it is
    /// there, and otherwise inserts it as [`insert_row`](Self::insert_row) does, and says which (E10).
    pub fn upsert_row(
        &mut self,
        table: &WriteTable<'_>,
        row: &[(&str, Value<'_>)],
    ) -> Result<Upserted> {
        let written = self.write_row(table, row, Op::Upsert)?;
        self.count_written(table, written);
        Ok(match written {
            Written::Inserted => Upserted::Inserted,
            _ => Upserted::Updated,
        })
    }

    /// Counts the row `written` in the usage counters of `table` (PE18 of the plans and explain PRD).
    fn count_written(&mut self, table: &WriteTable<'_>, written: Written) {
        match written {
            Written::Inserted => self.count_rows(table, Rows::Inserted, 1),
            Written::Updated => self.count_rows(table, Rows::Updated, 1),
            Written::Unchanged => self.count_rows_unwritten(table, Rows::Updated, 1),
            Written::NotFound => {}
        }
    }

    /// Counts `rows` rows of the counter `which` (inserted, updated, deleted or loaded in bulk) in the usage counters
    /// of `table`, each with its entry written in the primary key, once the transaction commits (PE18 of the plans and
    /// explain PRD).
    pub(super) fn count_rows(&mut self, table: &WriteTable<'_>, which: Rows, rows: u64) {
        let pending = &mut self.live_table_mut(table).pending;
        pending.rows(which, rows);
        pending.primary += rows;
    }

    /// Counts `rows` rows of the counter `which` that wrote nothing.
    fn count_rows_unwritten(&mut self, table: &WriteTable<'_>, which: Rows, rows: u64) {
        self.live_table_mut(table).pending.rows(which, rows);
    }

    /// The row of `table` whose primary key is `key`, with this transaction's changes, or `None`, with the failures
    /// of [`ReadTransaction::get_row`] (E11); a handle of a deleted table fails with
    /// [`ErrorKind::TreeNotFound`](crate::ErrorKind::TreeNotFound). It lives until the next operation that may
    /// modify the transaction.
    pub fn get_row(
        &self,
        table: &WriteTable<'_>,
        key: &[Value<'_>],
    ) -> Result<Option<TableRow<'_>>> {
        let state = self.live_table(table)?;
        let key = state
            .reader
            .lookup_key(key)
            .map_err(|fault| fault.error(self.folder, &state.name))?;
        let reader = &self
            .readers
            .keep(write_key(&state.reader), || Arc::clone(&state.reader))
            .reader;
        state.counters.primary.add(Tree::Seeks, 1);
        match krummi_tree::get(&self.inner, state.rows_root, &key)? {
            Some(bytes) => {
                let row = reader.decode(
                    &self.inner,
                    state.at(),
                    &mut Versions::default(),
                    Cow::Owned(key),
                    bytes,
                    false,
                )?;
                state.counters.primary.add(Tree::Read, 1);
                Ok(Some(row))
            }
            None => Ok(None),
        }
    }

    /// Deletes the row of `table` whose primary key is `key`, and returns whether it was there (E11), with the
    /// failures of the key of [`get_row`](Self::get_row). In a table with indexes it reads the row, without checking
    /// its content, to remove its entries (IX7, IX12): it fails with the damage that the reads keep, and with damage
    /// of an index page where an entry it must remove is not.
    pub fn delete_row(&mut self, table: &WriteTable<'_>, key: &[Value<'_>]) -> Result<bool> {
        let (rows_root, reader) = self.live_rows(table)?;
        let key = reader
            .lookup_key(key)
            .map_err(|fault| fault.error(self.folder, &self.table_name(table)))?;
        let indexes_of_delete = self.maintained(table);
        let steps = match &indexes_of_delete {
            None => Vec::new(),
            Some(indexes) => match krummi_tree::get(&self.inner, rows_root, &key)? {
                None => return Ok(false),
                Some(bytes) => {
                    let mut versions = Versions::default();
                    self.delete_steps(table, indexes, &reader, &mut versions, &key, bytes)?
                }
            },
        };
        let update = krummi_tree::remove(&mut self.inner, rows_root, &key)?;
        let removed = u64::from(update.count_changed);
        self.apply_rows(table, update.root, RowCount::Removed(removed))?;
        self.apply_steps(table, steps)?;
        if let Some(indexes) = &indexes_of_delete {
            self.mark_pending(table, indexes, &key, |_| update.count_changed)?;
        }
        if update.count_changed {
            self.count_rows(table, Rows::Deleted, 1);
        }
        Ok(update.count_changed)
    }

    /// A test hook, not part of the interface (PE23 of the plans and explain PRD): removes the row of `table` whose
    /// primary key is `key` and leaves its index entries, so that a lookup by an entry's key finds no row, as damage
    /// would; returns whether the row was there.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn remove_row_keeping_entries(
        &mut self,
        table: &WriteTable<'_>,
        key: &[Value<'_>],
    ) -> Result<bool> {
        let (rows_root, reader) = self.live_rows(table)?;
        let key = reader
            .lookup_key(key)
            .map_err(|fault| fault.error(self.folder, &self.table_name(table)))?;
        let update = krummi_tree::remove(&mut self.inner, rows_root, &key)?;
        let removed = u64::from(update.count_changed);
        self.apply_rows(table, update.root, RowCount::Removed(removed))?;
        Ok(update.count_changed)
    }

    /// The two phases of a write of `row` (document 2): the check phase, which changes nothing, then the write. An
    /// insert, and an insert or update of a missing row, add the row with the columns it does not give filled (for an
    /// insert, the check phase filled them already); an update, and an insert or update of a row that is there, merge
    /// it with the stored row. In a table with indexes, the checks of its entries and of its unique indexes come
    /// last in the check phase (IX7, IX10), and the write then writes the row and its entries.
    fn write_row(
        &mut self,
        table: &WriteTable<'_>,
        row: &[(&str, Value<'_>)],
        op: Op,
    ) -> Result<Written> {
        for (name, _) in row {
            self.folder.check_column_name(name)?;
        }
        let (rows_root, reader) = self.live_rows(table)?;
        let indexes = self.maintained(table);
        let fail = |tx: &Self, fault: Fault| fault.error(tx.folder, &tx.table_name(table));
        let Checked { mut values, key } = reader
            .check(row, op == Op::Insert)
            .map_err(|fault| fail(self, fault))?;
        let stored = match op {
            // The insert learns whether the key is there from the tree's own addition.
            Op::Insert => None,
            Op::Update | Op::Upsert => krummi_tree::get_located(&self.inner, rows_root, &key)?,
        };
        let Some((bytes, at)) = stored else {
            if op == Op::Update {
                return Ok(Written::NotFound);
            }
            let values = reader.fill(values).map_err(|fault| fail(self, fault))?;
            let encoded = reader
                .encode(&self.inner, &values)?
                .map_err(|fault| fail(self, fault))?;
            let steps = match &indexes {
                None => Vec::new(),
                // An insert or update knows that the key is not there.
                Some(indexes) => self.insert_steps(
                    table,
                    indexes,
                    &reader,
                    rows_root,
                    &values,
                    &key,
                    op == Op::Insert,
                )?,
            };
            if !(op == Op::Insert && self.append_row(table, &key, &encoded)?) {
                let (update, last) =
                    krummi_tree::try_add_at_last(&mut self.inner, rows_root, &key, &encoded)?;
                if !update.count_changed {
                    return Err(Error::DuplicateKey {
                        folder: self.folder.owned(),
                        table: self.table_name(table),
                        key: reader.key_text(&values),
                        index: None,
                        index_key: None,
                    });
                }
                self.apply_rows(table, update.root, RowCount::Added)?;
                self.follow_last(table, update.root, &key, last);
            }
            self.apply_steps(table, steps)?;
            if let Some(indexes) = &indexes {
                self.mark_pending(table, indexes, &key, |_| true)?;
            }
            return Ok(Written::Inserted);
        };
        // The row it replaces is checked (L3 of the row reads PRD).
        let old = reader.decode(
            &self.inner,
            self.live_table(table)?.at(),
            &mut Versions::default(),
            Cow::Borrowed(&key),
            bytes,
            true,
        )?;
        // The key of a row never changes (E10): an equivalent key the update gives keeps the stored one (IC4).
        for &i in &reader.key_columns {
            values[i] = None;
        }
        let old_value = |i: usize| old.value(i).expect("a live column");
        let (encoded, steps, vectors) = match reader.patch(&old, &values) {
            Some(Patch::Identical) => return Ok(Written::Unchanged),
            Some(Patch::Row(row)) => {
                let (steps, vectors) = match &indexes {
                    None => (Vec::new(), Vec::new()),
                    Some(indexes) => {
                        let new = |i: usize| match &values[i] {
                            Some(value) => value.reborrow(),
                            None => old_value(i),
                        };
                        let vectors = (0..indexes.vectors())
                            .map(|at| indexes.vector_changed(at, &old_value, &new))
                            .collect();
                        (
                            self.update_steps(table, indexes, old_value, new, &key)?,
                            vectors,
                        )
                    }
                };
                (row, steps, vectors)
            }
            None => {
                // Decoded once: the merge and the comparison both read every old value.
                let old: Vec<Value<'_>> = old.values().collect();
                let merged: Vec<Value<'_>> = values
                    .into_iter()
                    .zip(&old)
                    .map(|(new, old)| new.unwrap_or_else(|| old.reborrow()))
                    .collect();
                if merged.iter().zip(&old).all(|(new, old)| new.same(old)) {
                    return Ok(Written::Unchanged);
                }
                let encoded = reader
                    .encode(&self.inner, &merged)?
                    .map_err(|fault| fail(self, fault))?;
                let (steps, vectors) = match &indexes {
                    None => (Vec::new(), Vec::new()),
                    Some(indexes) => {
                        let (old, new) = (
                            |i: usize| old[i].reborrow(),
                            |i: usize| merged[i].reborrow(),
                        );
                        let vectors = (0..indexes.vectors())
                            .map(|at| indexes.vector_changed(at, &old, &new))
                            .collect();
                        (self.update_steps(table, indexes, old, new, &key)?, vectors)
                    }
                };
                (encoded, steps, vectors)
            }
        };
        // A row of the same length goes where the read found it, without walking the tree again; the tree's root
        // and its number of entries stay, so `apply_rows` would change nothing: it only records those two.
        let overwritten = match at {
            Some(at) => krummi_tree::overwrite(&mut self.inner, at, &key, &encoded)?,
            None => false,
        };
        if overwritten {
            self.count_modified(table);
        } else {
            let update = krummi_tree::set(&mut self.inner, rows_root, &key, &encoded)?;
            self.apply_rows(table, update.root, RowCount::Kept)?;
        }
        self.apply_steps(table, steps)?;
        if let Some(indexes) = &indexes {
            self.mark_pending(table, indexes, &key, |at| vectors[at])?;
        }
        Ok(Written::Updated)
    }

    /// The rows tree and the reader of the table of `table`, with the failures of a handle (misuse for one of another
    /// transaction, not found once the table was deleted), without reading anything. Every write of rows (insert,
    /// update, insert or update, delete, range delete, and the bulk load through insert) starts here; those of a
    /// table with indexes then keep them in step with the rows (`maintain`).
    pub(super) fn live_rows(&self, table: &WriteTable<'_>) -> Result<(u64, Arc<Reader>)> {
        let state = self.live_table(table)?;
        Ok((state.rows_root, Arc::clone(&state.reader)))
    }

    /// The name of the table of `table`, for the data of an error.
    pub(super) fn table_name(&self, table: &WriteTable<'_>) -> String {
        self.tables
            .borrow()
            .get(table.id)
            .expect("a live handle")
            .name
            .clone()
    }

    /// Records what a write did to the rows tree of `table`: its new `root` and the change of its row count. A
    /// removal of more rows than the count says is damage of the catalog page that holds the table's entry, whose
    /// count it read (G6), and the transaction's failure (T11).
    pub(super) fn apply_rows(
        &mut self,
        table: &WriteTable<'_>,
        root: u64,
        change: RowCount,
    ) -> Result<()> {
        let state = self
            .tables
            .get_mut()
            .get_mut(table.id)
            .expect("a live handle");
        let count = match change {
            RowCount::Kept => Some(state.count),
            RowCount::Added => state.count.checked_add(1),
            RowCount::Removed(n) => state.count.checked_sub(n),
        };
        let Some(count) = count else {
            return Err(self.count_damage(table));
        };
        if count != state.count || root != state.rows_root {
            state.count = count;
            state.rows_root = root;
            state.dirty = true;
        }
        // Each row inserted, changed or removed is a modification (ST4 of the statistics PRD).
        let modified = match change {
            RowCount::Kept | RowCount::Added => 1,
            RowCount::Removed(n) => n,
        };
        if modified > 0 {
            state.stats.add(modified);
            state.dirty = true;
        }
        // The change may have split or merged the last leaf, and a removal may have taken the greatest key.
        state.last = None;
        if matches!(change, RowCount::Removed(n) if n > 0) {
            state.greatest = None;
        }
        Ok(())
    }

    /// Counts one changed row of `table` in its modification counter, for a change that keeps the tree's root and
    /// count (ST4 of the statistics PRD).
    fn count_modified(&mut self, table: &WriteTable<'_>) {
        let state = self
            .tables
            .get_mut()
            .get_mut(table.id)
            .expect("a live handle");
        state.stats.add(1);
        state.dirty = true;
    }

    /// Inserts the row `row` of `key` at the end of the rows tree's last leaf when `key` is greater than every key
    /// of the table and the tree would change only there (`krummi_tree::append_last`); returns whether it did. An
    /// ordered run of inserts, as a bulk load of increasing keys, then walks the tree once per leaf.
    fn append_row(&mut self, table: &WriteTable<'_>, key: &[u8], row: &[u8]) -> Result<bool> {
        let state = self
            .tables
            .get_mut()
            .get_mut(table.id)
            .expect("a live handle");
        let (Some((root, last)), Some(greatest), Some(count)) = (
            state.last,
            state.greatest.as_deref(),
            state.count.checked_add(1),
        ) else {
            return Ok(false);
        };
        if root != state.rows_root
            || key <= greatest
            || !krummi_tree::append_last(&mut self.inner, &last, key, row)?
        {
            return Ok(false);
        }
        state.count = count;
        state.stats.add(1);
        state.dirty = true;
        #[cfg(test)]
        {
            state.appended += 1;
        }
        let greatest = state.greatest.get_or_insert_default();
        greatest.clear();
        greatest.extend_from_slice(key);
        Ok(true)
    }

    /// After an insert of `key` that walked the rows tree, now at `root`: `last` is the tree's last leaf when the
    /// insert added at its end (then `key` is the greatest key), and a key beyond the greatest known is the greatest
    /// too. It reads nothing, so that an insert reads only the pages it needs (E19).
    fn follow_last(
        &mut self,
        table: &WriteTable<'_>,
        root: u64,
        key: &[u8],
        last: Option<krummi_tree::LastLeaf>,
    ) {
        let state = self
            .tables
            .get_mut()
            .get_mut(table.id)
            .expect("a live handle");
        let beyond = state
            .greatest
            .as_deref()
            .is_some_and(|greatest| key > greatest);
        if last.is_some() || beyond {
            let greatest = state.greatest.get_or_insert_default();
            greatest.clear();
            greatest.extend_from_slice(key);
        }
        state.last = last.map(|last| (root, last));
    }

    /// The damage of the catalog page that holds the entry of the table of `table`, as the transaction's failure.
    fn count_damage(&self, table: &WriteTable<'_>) -> Error {
        match krummi_tree::catalog::lookup_with_extra(&self.inner, &self.table_name(table)) {
            Ok(Some(located)) => self.inner.damaged(located.page),
            Ok(None) => self.inner.fail(Error::Damaged {
                folder: self.folder.owned(),
                page: None,
            }),
            Err(error) => error,
        }
    }
}
