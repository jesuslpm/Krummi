//! Table schemas (E4, E5 and E6 of the tables with schema PRD; document 1 of the table design, *Schema evolution*;
//! document 11, §2.2 and P19): the schema an application gives, its validation, the four changes of E4, the
//! compatibility of a schema given to an opening, and the encodings the catalog and the schema history store.
//!
//! A table's catalog entry (D3 of the execution design) holds, after the catalog's fixed part, the root of its
//! schema history tree and its current schema, with its secondary indexes and the roots of their trees
//! ([`TableSchema::encode`], IX14 of the secondary indexes PRD). The history tree has one entry per version, keyed by
//! the big-endian `u16` version, whose value lists that version's columns for decoding its rows ([`encode_version`]);
//! it also holds every identity the table has used (its columns', its indexes', its schema states' and its index
//! states'), keyed by its 8 big-endian bytes with an empty value, so that a new identity equal to one of its history
//! is drawn again in one lookup (P12).

use std::collections::HashSet;
use std::fmt;

use krummi_pager::{SchemaDifference, SchemaRule};
use krummi_tree::catalog::MAX_EXTRA;

use super::collation::Collation;
use super::distance::VectorMetric;
use super::index::{
    ElementKey, MAX_INDEX_KEY, MAX_INDEX_NAME, MAX_INDEXES, SchemaElements, SchemaIndex,
    SchemaIndexColumn, SchemaIndexKey,
};
use super::json::{JsonRead, JsonStep, MAX_PATH_STEPS};
use super::key::{Direction, Nulls};
use super::row::{RowColumn, RowLayout};
use super::vector_index::{SchemaVectorIndex, VectorRoots};
#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;
use super::value::{
    ColumnType, UuidOrder, Value, VectorElement, VectorType, check_type, normalize,
};

/// The most live columns of a table (E4).
pub const MAX_COLUMNS: usize = 1024;
/// The longest column name, in bytes of UTF-8 (E4, E18); the shortest has 1.
pub const MAX_COLUMN_NAME: usize = 1024;

/// A column as the application declares it, to create a table or to add a column (E4). It allows nulls unless it
/// says otherwise (N3); a null default is no default. A `string` column may declare its collation, `binary` when it
/// declares none; a column of another type may declare none (IC1 of the collation PRD).
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    pub ty: ColumnType,
    pub nullable: bool,
    pub default: Option<Value<'static>>,
    pub collation: Option<Collation>,
}

impl Column {
    /// A column that allows nulls, without a default value.
    pub fn new(name: impl Into<String>, ty: ColumnType) -> Column {
        Column {
            name: name.into(),
            ty,
            nullable: true,
            default: None,
            collation: None,
        }
    }

    /// The column without nulls.
    pub fn not_null(self) -> Column {
        Column {
            nullable: false,
            ..self
        }
    }

    /// The column with the default value `value`, a constant of its type (E4).
    pub fn with_default(self, value: Value<'static>) -> Column {
        Column {
            default: Some(value),
            ..self
        }
    }

    /// The column with the collation `collation`, which only a `string` column may declare (IC1 of the collation
    /// PRD).
    pub fn with_collation(self, collation: Collation) -> Column {
        Column {
            collation: Some(collation),
            ..self
        }
    }
}

/// The collation a column of type `ty` has when it declares `declared`: a `string` column's, `binary` by default;
/// `None` for the other types (IC1 of the collation PRD).
fn effective_collation(ty: ColumnType, declared: Option<Collation>) -> Option<Collation> {
    (ty == ColumnType::String).then(|| declared.unwrap_or_default())
}

/// The rule of E5 that a collation `declared` on a column of type `ty` breaks: any collation on a column that is not
/// `string` (IC9 of the collation PRD).
fn check_collation(ty: ColumnType, declared: Option<Collation>) -> Result<(), SchemaRule> {
    match declared {
        Some(_) if ty != ColumnType::String => Err(SchemaRule::CollationOnNonText),
        _ => Ok(()),
    }
}

/// A schema as the application gives it to create or open a table (E1, E4): its columns in schema order and the
/// names of its primary key columns in key order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Schema {
    pub columns: Vec<Column>,
    pub primary_key: Vec<String>,
}

impl Schema {
    pub fn new(columns: Vec<Column>, primary_key: &[&str]) -> Schema {
        Schema {
            columns,
            primary_key: primary_key.iter().map(|name| (*name).to_owned()).collect(),
        }
    }
}

/// A live column of a table, as [`TableSchema`] gives it (E2).
#[derive(Debug, Clone, PartialEq)]
pub struct SchemaColumn {
    /// The column's identity: random, kept when it is renamed (P12, P19).
    pub id: u64,
    pub name: String,
    pub ty: ColumnType,
    pub nullable: bool,
    /// The default value, normalized for the column (E8).
    pub default: Option<Value<'static>>,
    /// The collation of a `string` column, `binary` when it declared none; `None` for the other types (IC1 of the
    /// collation PRD).
    pub collation: Option<Collation>,
}

/// The current schema of a table, as Describe returns it (E2): an owned copy. Its columns are the live ones in schema
/// order; the version starts at 1 and grows by one with each change that changes something (E4); the table's identity
/// and the schema state are random 64-bit values (P12), the state drawn again at each new version. Its secondary
/// indexes come in the order of their names (B5), and its index state is a random 64-bit value drawn when the table is
/// created and again each time one of its indexes is created or dropped (IX6 of the secondary indexes PRD); creating
/// or dropping an index changes neither the version nor the schema state.
#[derive(Debug, Clone, PartialEq)]
pub struct TableSchema {
    table_id: u64,
    columns: Vec<SchemaColumn>,
    /// The identities of the primary key columns, in key order.
    key: Vec<u64>,
    version: u16,
    schema_state: u64,
    /// The secondary indexes, by their names' bytes (B5).
    indexes: Vec<SchemaIndex>,
    index_state: u64,
    /// The vector indexes, by their names' bytes (B5; VI1 of the vector indexes PRD).
    vector_indexes: Vec<SchemaVectorIndex>,
}

/// A rule of E5 that a schema or a change breaks, with the column it names and, for a rule of an index (IX3, IX5 of
/// the secondary indexes PRD), the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invalid {
    pub rule: SchemaRule,
    pub column: Option<String>,
    pub index: Option<String>,
}

/// A difference of E6 between a given schema and a table's, or between a given index definition and the table's
/// index of its name (IX2 of the secondary indexes PRD), which `index` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Different {
    pub column: Option<String>,
    pub difference: SchemaDifference,
    /// What the given schema says.
    pub expected: String,
    /// What the table has.
    pub found: String,
    pub index: Option<String>,
}

/// A change of a table's schema (E4).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Change<'a> {
    Add(&'a Column),
    Drop(&'a str),
    Rename {
        from: &'a str,
        to: &'a str,
    },
    Modify {
        name: &'a str,
        ty: ColumnType,
        nullable: bool,
        /// The collation given; none expects `binary` on a `string` column (IC1 of the collation PRD).
        collation: Option<Collation>,
    },
}

impl Change<'_> {
    /// The column names the change gives, whose sizes are checked before anything else (E18).
    pub(crate) fn names(&self) -> Vec<&str> {
        match self {
            Change::Add(column) => vec![&column.name],
            Change::Drop(name) | Change::Modify { name, .. } => vec![name],
            Change::Rename { from, to } => vec![from, to],
        }
    }
}

/// A schema after a change, before its new identities are drawn: see [`Next::identify`].
pub(crate) struct Next {
    schema: TableSchema,
    /// Whether the last column is new and needs an identity.
    added: bool,
}

impl Next {
    /// Whether the change adds a column, which needs an identity besides the schema state.
    pub(crate) fn adds_column(&self) -> bool {
        self.added
    }

    /// The new schema with its new schema state and, when the change adds a column, that column's identity.
    ///
    /// # Panics
    ///
    /// Unless `column_id` is given exactly when [`adds_column`](Self::adds_column) says: an added column never keeps
    /// the placeholder identity of the plan.
    pub(crate) fn identify(mut self, schema_state: u64, column_id: Option<u64>) -> TableSchema {
        self.schema.schema_state = schema_state;
        match (self.added, column_id) {
            (true, Some(id)) => self.schema.columns.last_mut().expect("the added column").id = id,
            (true, None) => panic!("an added column needs its identity"),
            (false, Some(_)) => panic!("only an added column takes an identity"),
            (false, None) => {}
        }
        self.schema
    }
}

/// A column of a schema being checked: one the application declares or one the table has.
struct Draft<'a> {
    name: &'a str,
    ty: ColumnType,
    nullable: bool,
    /// Not null: a null default is no default (E4).
    default: Option<&'a Value<'static>>,
    /// The collation declared, or the table's (IC1 of the collation PRD).
    collation: Option<Collation>,
}

impl<'a> Draft<'a> {
    fn of_column(column: &'a Column) -> Draft<'a> {
        Draft {
            name: &column.name,
            ty: column.ty,
            nullable: column.nullable,
            default: column
                .default
                .as_ref()
                .filter(|v| !matches!(v, Value::Null)),
            collation: column.collation,
        }
    }

    fn of_schema_column(column: &'a SchemaColumn) -> Draft<'a> {
        Draft {
            name: &column.name,
            ty: column.ty,
            nullable: column.nullable,
            default: column.default.as_ref(),
            collation: column.collation,
        }
    }
}

fn invalid<T>(rule: SchemaRule, column: Option<&str>) -> Result<T, Invalid> {
    Err(Invalid {
        rule,
        column: column.map(str::to_owned),
        index: None,
    })
}

/// Checks the rules of E5 that any schema must keep, in E5's order and, within a rule, at the first column in schema
/// order (in key order for the primary key's references), and returns each column's default normalized for it.
fn check_general(
    columns: &[Draft<'_>],
    key: &[&str],
) -> Result<Vec<Option<Value<'static>>>, Invalid> {
    if key.is_empty() {
        return invalid(SchemaRule::NoPrimaryKey, None);
    }
    for column in columns {
        let bad_key = column.nullable || !column.ty.is_orderable() || column.default.is_some();
        if bad_key && key.contains(&column.name) {
            return invalid(SchemaRule::InvalidKeyColumn, Some(column.name));
        }
    }
    let mut seen = HashSet::new();
    for name in key {
        if !seen.insert(*name) || !columns.iter().any(|c| c.name == *name) {
            return invalid(SchemaRule::InvalidKeyReference, Some(name));
        }
    }
    let mut names = HashSet::new();
    for column in columns {
        if !names.insert(column.name) {
            return invalid(SchemaRule::DuplicateColumnName, Some(column.name));
        }
    }
    if columns.len() > MAX_COLUMNS {
        return invalid(SchemaRule::TooManyColumns, None);
    }
    let broken_type = columns
        .iter()
        .filter_map(|c| {
            let rule = check_type(&c.ty).and_then(|()| check_collation(c.ty, c.collation));
            rule.err().map(|rule| (rule, c.name))
        })
        .min_by_key(|(rule, _)| *rule);
    if let Some((rule, name)) = broken_type {
        return invalid(rule, Some(name));
    }
    let defaults = columns
        .iter()
        .map(|c| match c.default {
            None => Ok(None),
            Some(value) => normalize(&c.ty, c.nullable, value.clone())
                .map(|v| Some(v.into_owned()))
                .or_else(|_| invalid(SchemaRule::InvalidDefault, Some(c.name))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(defaults)
}

/// Fails with a schema too large unless a schema with `columns` (name, type and normalized default, in schema order)
/// and `key_len` primary key columns fits in a table's catalog entry, whose bytes after the fixed part are at most
/// [`MAX_EXTRA`]: a default may make a valid row of up to 256 MiB (E18) and still not fit with the rest of the schema.
/// The error is the last rule of E5 (decided by the user on 2026-11-11, R1 of the code review) and names the column
/// where the schema passes the maximum; a schema change names the column of the change instead (`plan`), and the
/// creation of an index the index. `indexes_len` is the bytes of the index definitions as they are stored (IX3 of the
/// secondary indexes PRD).
fn check_fits<'a>(
    columns: impl IntoIterator<
        Item = (
            &'a str,
            ColumnType,
            Option<Collation>,
            Option<&'a Value<'a>>,
        ),
    >,
    key_len: usize,
    indexes_len: usize,
) -> Result<(), Invalid> {
    let mut len = FIXED_LEN + 8 * key_len + indexes_len;
    for (name, ty, collation, default) in columns {
        len += encoded_column_len(name, ty, collation, default);
        if len > MAX_EXTRA {
            return invalid(SchemaRule::SchemaTooLarge, Some(name));
        }
    }
    Ok(())
}

/// Checks a schema given to create a table (E5) and returns each column's default normalized for it.
pub(crate) fn check_new(schema: &Schema) -> Result<Vec<Option<Value<'static>>>, Invalid> {
    let drafts: Vec<Draft<'_>> = schema.columns.iter().map(Draft::of_column).collect();
    let key: Vec<&str> = schema.primary_key.iter().map(String::as_str).collect();
    let defaults = check_general(&drafts, &key)?;
    let stored = drafts.iter().zip(&defaults);
    check_fits(
        stored.map(|(c, d)| {
            let collation = effective_collation(c.ty, c.collation);
            (c.name, c.ty, collation, d.as_ref())
        }),
        key.len(),
        0,
    )?;
    Ok(defaults)
}

/// The column names a schema gives, whose sizes are checked before anything else (E18): its columns in schema order,
/// then its primary key in key order.
pub(crate) fn schema_names(schema: &Schema) -> impl Iterator<Item = &str> {
    schema
        .columns
        .iter()
        .map(|c| c.name.as_str())
        .chain(schema.primary_key.iter().map(String::as_str))
}

impl TableSchema {
    /// The schema of a new table at version 1 from `schema`, which [`check_new`] accepted with `defaults`, with the
    /// identities drawn for the table, each column (in schema order), the schema state and the index state; it has no
    /// indexes (IX2 of the secondary indexes PRD).
    pub(crate) fn new(
        table_id: u64,
        schema: &Schema,
        defaults: Vec<Option<Value<'static>>>,
        column_ids: &[u64],
        schema_state: u64,
        index_state: u64,
    ) -> TableSchema {
        let columns: Vec<SchemaColumn> = schema
            .columns
            .iter()
            .zip(defaults)
            .zip(column_ids)
            .map(|((column, default), &id)| SchemaColumn {
                id,
                name: column.name.clone(),
                ty: column.ty,
                nullable: column.nullable,
                default,
                collation: effective_collation(column.ty, column.collation),
            })
            .collect();
        let key = schema
            .primary_key
            .iter()
            .map(|name| {
                columns
                    .iter()
                    .find(|c| &c.name == name)
                    .expect("checked")
                    .id
            })
            .collect();
        TableSchema {
            table_id,
            columns,
            key,
            version: 1,
            schema_state,
            indexes: Vec::new(),
            index_state,
            vector_indexes: Vec::new(),
        }
    }

    /// The table's identity (P12).
    pub fn table_id(&self) -> u64 {
        self.table_id
    }

    /// The live columns, in schema order.
    pub fn columns(&self) -> &[SchemaColumn] {
        &self.columns
    }

    /// The live column `name`.
    pub fn column(&self, name: &str) -> Option<&SchemaColumn> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// The names of the primary key columns, in key order.
    pub fn primary_key(&self) -> Vec<&str> {
        self.key
            .iter()
            .map(|id| self.by_id(*id).expect("a live key column").name.as_str())
            .collect()
    }

    /// The schema version: 1 when the table was created, one more at each change that changed something (E4).
    pub fn version(&self) -> u16 {
        self.version
    }

    /// The schema state, drawn again at each new version (P12).
    pub fn schema_state(&self) -> u64 {
        self.schema_state
    }

    /// The secondary indexes, in the order of their names (B5); empty when the table has none (IX6 of the secondary
    /// indexes PRD).
    pub fn indexes(&self) -> &[SchemaIndex] {
        &self.indexes
    }

    /// The secondary index `name`.
    pub fn index(&self, name: &str) -> Option<&SchemaIndex> {
        self.index_position(name).map(|at| &self.indexes[at])
    }

    /// The vector indexes, in the order of their names (B5); empty when the table has none (VI1 of the vector indexes
    /// PRD).
    pub fn vector_indexes(&self) -> &[SchemaVectorIndex] {
        &self.vector_indexes
    }

    /// The vector index `name`.
    pub fn vector_index(&self, name: &str) -> Option<&SchemaVectorIndex> {
        self.vector_index_position(name)
            .map(|at| &self.vector_indexes[at])
    }

    /// The place of the vector index `name` among the vector indexes.
    pub(crate) fn vector_index_position(&self, name: &str) -> Option<usize> {
        self.vector_indexes
            .binary_search_by(|index| index.name.as_bytes().cmp(name.as_bytes()))
            .ok()
    }

    /// Adds `index`, whose name the table does not have, in the order of the names, with the new index state, and
    /// returns its place among the vector indexes.
    pub(crate) fn add_vector_index(&mut self, index: SchemaVectorIndex, index_state: u64) -> usize {
        let at = self
            .vector_indexes
            .binary_search_by(|other| other.name.as_bytes().cmp(index.name.as_bytes()))
            .expect_err("a new index name");
        self.vector_indexes.insert(at, index);
        self.index_state = index_state;
        at
    }

    /// Removes the vector index at `at`, with the new index state.
    pub(crate) fn remove_vector_index(&mut self, at: usize, index_state: u64) {
        self.vector_indexes.remove(at);
        self.index_state = index_state;
    }

    /// The number of its indexes, secondary and vector ones, which at most [`MAX_INDEXES`] (VI1).
    pub(crate) fn index_count(&self) -> usize {
        self.indexes.len() + self.vector_indexes.len()
    }

    /// The index state: drawn when the table was created and again each time one of its indexes is created or
    /// dropped, and with nothing else (IX6 of the secondary indexes PRD, P12).
    pub fn index_state(&self) -> u64 {
        self.index_state
    }

    /// The place of the index `name` among the indexes.
    pub(crate) fn index_position(&self, name: &str) -> Option<usize> {
        self.indexes
            .binary_search_by(|index| index.name.as_bytes().cmp(name.as_bytes()))
            .ok()
    }

    /// Adds `index`, whose name the table does not have, in the order of the names, with the new index state, and
    /// returns its place among the indexes.
    pub(crate) fn add_index(&mut self, index: SchemaIndex, index_state: u64) -> usize {
        let at = self
            .indexes
            .binary_search_by(|other| other.name.as_bytes().cmp(index.name.as_bytes()))
            .expect_err("a new index name");
        self.indexes.insert(at, index);
        self.index_state = index_state;
        at
    }

    /// Removes the index at `at`, with the new index state.
    pub(crate) fn remove_index(&mut self, at: usize, index_state: u64) {
        self.indexes.remove(at);
        self.index_state = index_state;
    }

    /// The live column of identity `id`.
    pub(crate) fn column_by_id(&self, id: u64) -> Option<&SchemaColumn> {
        self.by_id(id)
    }

    /// The place in schema order of the live column of identity `id`.
    pub(crate) fn column_position(&self, id: u64) -> Option<usize> {
        self.columns.iter().position(|c| c.id == id)
    }

    /// The identities of the primary key columns, in key order.
    pub(crate) fn key_ids(&self) -> &[u64] {
        &self.key
    }

    /// A test hook, not part of the interface: the bytes of the schema in its table's catalog entry, after the
    /// catalog's fixed part, which [`MAX_EXTRA`] limits (E5's schema too large; IX3 of the secondary indexes PRD).
    #[doc(hidden)]
    pub fn stored_len(&self) -> usize {
        FIXED_LEN + 8 * self.key.len() + self.indexes_len() + self.columns_len()
    }

    /// The bytes of the index definitions as the catalog entry stores them, the vector indexes' included.
    fn indexes_len(&self) -> usize {
        self.indexes
            .iter()
            .map(SchemaIndex::stored_len)
            .sum::<usize>()
            + (self.vector_indexes.iter())
                .map(SchemaVectorIndex::stored_len)
                .sum::<usize>()
    }

    /// The bytes of the columns as the catalog entry stores them.
    fn columns_len(&self) -> usize {
        (self.columns.iter())
            .map(|c| encoded_column_len(&c.name, c.ty, c.collation, c.default.as_ref()))
            .sum()
    }

    /// The columns of the current version as the row layout needs them, in schema order, which is the version's.
    pub fn row_columns(&self) -> Vec<RowColumn> {
        self.columns
            .iter()
            .map(|c| RowColumn {
                id: c.id,
                ty: c.ty,
                nullable: c.nullable,
                key: self.key.contains(&c.id),
            })
            .collect()
    }

    /// Fails with a schema too large unless the schema, with its index definitions, fits in its table's catalog entry
    /// (see [`check_fits`]).
    pub(crate) fn check_fits(&self) -> Result<(), Invalid> {
        let columns = self.columns.iter();
        check_fits(
            columns.map(|c| (c.name.as_str(), c.ty, c.collation, c.default.as_ref())),
            self.key.len(),
            self.indexes_len(),
        )
    }

    /// The layout of the rows written with the current version.
    pub fn layout(&self) -> RowLayout {
        RowLayout::new(self.version, self.row_columns())
    }

    /// Every identity of this schema: its columns', its indexes', its state and its index state, which a new identity
    /// must differ from.
    pub(crate) fn identities(&self) -> impl Iterator<Item = u64> + '_ {
        (self.columns.iter().map(|c| c.id))
            .chain(self.indexes.iter().map(|index| index.id))
            .chain(self.vector_indexes.iter().map(|index| index.id))
            .chain([self.schema_state, self.index_state])
    }

    fn by_id(&self, id: u64) -> Option<&SchemaColumn> {
        self.columns.iter().find(|c| c.id == id)
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == name)
    }

    /// The schema after `change`, `None` when it changes nothing (E4), or the first rule of E5 it breaks: the rules
    /// of the schema that would result in E5's order, then the change's own (not null without default, unsupported
    /// change, column not found, dropping a key column) and last the exhaustion of the version (P19), all detected
    /// before anything changes.
    pub(crate) fn plan(&self, change: &Change<'_>) -> Result<Option<Next>, Invalid> {
        let mut next = self.clone();
        let mut added = false;
        let column = match *change {
            Change::Add(column) => {
                let mut drafts: Vec<Draft<'_>> =
                    self.columns.iter().map(Draft::of_schema_column).collect();
                drafts.push(Draft::of_column(column));
                let key: Vec<&str> = self.primary_key();
                let defaults = check_general(&drafts, &key)?;
                let draft = drafts.last().expect("the added column");
                if !draft.nullable && draft.default.is_none() {
                    return invalid(SchemaRule::NotNullWithoutDefault, Some(&column.name));
                }
                next.columns.push(SchemaColumn {
                    id: 0,
                    name: column.name.clone(),
                    ty: column.ty,
                    nullable: column.nullable,
                    default: defaults.into_iter().last().flatten(),
                    collation: effective_collation(column.ty, column.collation),
                });
                added = true;
                &column.name
            }
            Change::Drop(name) => {
                let Some(at) = self.position(name) else {
                    return invalid(SchemaRule::ColumnNotFound, Some(name));
                };
                let id = self.columns[at].id;
                if self.key.contains(&id) {
                    return invalid(SchemaRule::DropKeyColumn, Some(name));
                }
                // A column of an index, secondary or vector, named with the first index in the order of B5 that has it
                // (IX5, VI10).
                let secondary = (self.indexes.iter())
                    .filter(|index| index.uses(id))
                    .map(|index| index.name.as_str());
                let vector = (self.vector_indexes.iter())
                    .filter(|index| index.column.id == id)
                    .map(|index| index.name.as_str());
                if let Some(index) = secondary
                    .chain(vector)
                    .min_by(|a, b| a.as_bytes().cmp(b.as_bytes()))
                {
                    return Err(Invalid {
                        rule: SchemaRule::DropKeyColumn,
                        column: Some(name.to_owned()),
                        index: Some(index.to_owned()),
                    });
                }
                next.columns.remove(at);
                name
            }
            Change::Rename { from, to } => {
                let Some(at) = self.position(from) else {
                    return invalid(SchemaRule::ColumnNotFound, Some(from));
                };
                if from == to {
                    return Ok(None);
                }
                if self.position(to).is_some() {
                    return invalid(SchemaRule::DuplicateColumnName, Some(to));
                }
                next.columns[at].name = to.to_owned();
                // An index names its columns by their identities, so it shows the new name (IX5).
                let id = self.columns[at].id;
                for index in &mut next.indexes {
                    index.rename_column(id, to);
                }
                for index in next.vector_indexes.iter_mut().filter(|i| i.column.id == id) {
                    index.column.name = to.to_owned();
                }
                from
            }
            Change::Modify {
                name,
                ty,
                nullable,
                collation,
            } => {
                let at = self.position(name);
                let key = at.is_some_and(|at| self.key.contains(&self.columns[at].id));
                if key && (nullable || !ty.is_orderable()) {
                    return invalid(SchemaRule::InvalidKeyColumn, Some(name));
                }
                if let Err(rule) = check_type(&ty).and_then(|()| check_collation(ty, collation)) {
                    return invalid(rule, Some(name));
                }
                let Some(at) = at else {
                    return invalid(SchemaRule::ColumnNotFound, Some(name));
                };
                let current = &self.columns[at];
                let same_type =
                    current.ty == ty && current.collation == effective_collation(ty, collation);
                if same_type && current.nullable == nullable {
                    return Ok(None);
                }
                // Only allowing nulls in a column outside the key is supported (N3); a collation never changes (IC1
                // of the collation PRD).
                if !same_type || !nullable || key {
                    return invalid(SchemaRule::UnsupportedChange, Some(name));
                }
                next.columns[at].nullable = true;
                name
            }
        };
        let Some(version) = self.version.checked_add(1) else {
            return invalid(SchemaRule::VersionExhausted, Some(column));
        };
        next.version = version;
        // Adding a column or lengthening a name may make the schema pass the most bytes of its catalog entry: the
        // last rule of E5, which names the column of the change.
        if let Change::Add(_) | Change::Rename { .. } = change {
            let named = match *change {
                Change::Rename { to, .. } => to,
                _ => column,
            };
            next.check_fits()
                .or_else(|_| invalid(SchemaRule::SchemaTooLarge, Some(named)))?;
        }
        Ok(Some(Next {
            schema: next,
            added,
        }))
    }

    /// Whether `given`, a schema that [`check_new`] accepted with `defaults`, is compatible with this one (E6), or
    /// its first difference: each column of `given` in its order, by type, nullability and default; then the primary
    /// key. The table may have other columns.
    pub(crate) fn compare(
        &self,
        given: &Schema,
        defaults: &[Option<Value<'static>>],
    ) -> Result<(), Different> {
        for (column, default) in given.columns.iter().zip(defaults) {
            let different = |difference, expected: String, found: String| {
                Err(Different {
                    column: Some(column.name.clone()),
                    difference,
                    expected,
                    found,
                    index: None,
                })
            };
            let Some(found) = self.column(&column.name) else {
                return different(
                    SchemaDifference::MissingColumn,
                    column.ty.to_string(),
                    "no column".to_owned(),
                );
            };
            if found.ty != column.ty {
                return different(
                    SchemaDifference::Type,
                    column.ty.to_string(),
                    found.ty.to_string(),
                );
            }
            let given = effective_collation(column.ty, column.collation);
            if found.collation != given {
                let text = |c: Option<Collation>| c.map_or_else(String::new, |c| c.to_string());
                return different(
                    SchemaDifference::Collation,
                    text(given),
                    text(found.collation),
                );
            }
            if found.nullable != column.nullable {
                return different(
                    SchemaDifference::Nullability,
                    nullability(column.nullable).to_owned(),
                    nullability(found.nullable).to_owned(),
                );
            }
            if !same_default(default.as_ref(), found.default.as_ref()) {
                return different(
                    SchemaDifference::Default,
                    default_text(default.as_ref()),
                    default_text(found.default.as_ref()),
                );
            }
        }
        let table_key = self.primary_key();
        if given
            .primary_key
            .iter()
            .map(String::as_str)
            .ne(table_key.iter().copied())
        {
            return Err(Different {
                column: None,
                difference: SchemaDifference::PrimaryKey,
                expected: format!("({})", given.primary_key.join(", ")),
                found: format!("({})", table_key.join(", ")),
                index: None,
            });
        }
        Ok(())
    }
}

fn nullability(nullable: bool) -> &'static str {
    if nullable {
        "nulls allowed"
    } else {
        "not null"
    }
}

fn default_text(default: Option<&Value<'_>>) -> String {
    default.map_or_else(|| "no default".to_owned(), ToString::to_string)
}

/// Whether two normalized defaults are the same value (see [`Value::same`]).
fn same_default(a: Option<&Value<'_>>, b: Option<&Value<'_>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

impl fmt::Display for SchemaColumn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {}", self.name, self.ty)?;
        // A binary column shows as it did before the collation PRD.
        if let Some(collation @ (Collation::Ci | Collation::CiAi)) = self.collation {
            write!(f, " {collation}")?;
        }
        if !self.nullable {
            f.write_str(" not null")?;
        }
        match &self.default {
            Some(default) => write!(f, " default {default}"),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Encodings, all integers little-endian unless said otherwise.

/// Builds the bytes of an encoding.
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend(
            u32::try_from(bytes.len())
                .expect("under 4 GiB")
                .to_le_bytes(),
        );
        self.0.extend(bytes);
    }

    fn ty(&mut self, ty: &ColumnType) {
        let code = match ty {
            ColumnType::Bool => 0,
            ColumnType::I8 => 1,
            ColumnType::I16 => 2,
            ColumnType::I32 => 3,
            ColumnType::I64 => 4,
            ColumnType::U8 => 5,
            ColumnType::U16 => 6,
            ColumnType::U32 => 7,
            ColumnType::U64 => 8,
            ColumnType::F32 => 9,
            ColumnType::F64 => 10,
            ColumnType::Decimal { .. } => 11,
            ColumnType::String => 12,
            ColumnType::Bytes => 13,
            ColumnType::Date => 14,
            ColumnType::Time => 15,
            ColumnType::Timestamp => 16,
            ColumnType::Duration => 17,
            ColumnType::Uuid(_) => 18,
            ColumnType::Ulid => 19,
            ColumnType::Vector(_) => 20,
            ColumnType::Json => 21,
        };
        self.u8(code);
        match ty {
            ColumnType::Decimal { precision, scale } => {
                self.u8(*precision);
                self.u8(*scale);
            }
            ColumnType::Uuid(order) => self.u8(match order {
                UuidOrder::Rfc9562 => 0,
                UuidOrder::SqlServer => 1,
            }),
            ColumnType::Vector(vector) => {
                self.u8(match vector.element {
                    VectorElement::F32 => 0,
                    VectorElement::F16 => 1,
                    VectorElement::I8 => 2,
                    VectorElement::Bit => 3,
                });
                self.u16(vector.dimension);
                self.u8(u8::from(vector.cosine));
            }
            _ => {}
        }
    }
}

/// Reads the bytes of an encoding; every read is `None` past the end.
struct Reader<'b>(&'b [u8]);

impl<'b> Reader<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'b [u8]> {
        let len = u32::from_le_bytes(self.take(4)?.try_into().ok()?);
        self.take(usize::try_from(len).ok()?)
    }

    /// A type that passes [`check_type`].
    fn ty(&mut self) -> Option<ColumnType> {
        let ty = match self.u8()? {
            0 => ColumnType::Bool,
            1 => ColumnType::I8,
            2 => ColumnType::I16,
            3 => ColumnType::I32,
            4 => ColumnType::I64,
            5 => ColumnType::U8,
            6 => ColumnType::U16,
            7 => ColumnType::U32,
            8 => ColumnType::U64,
            9 => ColumnType::F32,
            10 => ColumnType::F64,
            11 => ColumnType::Decimal {
                precision: self.u8()?,
                scale: self.u8()?,
            },
            12 => ColumnType::String,
            13 => ColumnType::Bytes,
            14 => ColumnType::Date,
            15 => ColumnType::Time,
            16 => ColumnType::Timestamp,
            17 => ColumnType::Duration,
            18 => ColumnType::Uuid(match self.u8()? {
                0 => UuidOrder::Rfc9562,
                1 => UuidOrder::SqlServer,
                _ => return None,
            }),
            19 => ColumnType::Ulid,
            20 => {
                let element = match self.u8()? {
                    0 => VectorElement::F32,
                    1 => VectorElement::F16,
                    2 => VectorElement::I8,
                    3 => VectorElement::Bit,
                    _ => return None,
                };
                let dimension = self.u16()?;
                let cosine = match self.u8()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                ColumnType::Vector(VectorType {
                    element,
                    dimension,
                    cosine,
                })
            }
            21 => ColumnType::Json,
            _ => return None,
        };
        check_type(&ty).ok().map(|()| ty)
    }

    /// The start of a schema in the catalog (see [`TableSchema::encode`]): the root of its history tree, its version,
    /// its schema state and its number of live columns, 1 to [`MAX_COLUMNS`].
    fn header(&mut self) -> Option<(u64, u16, u64, usize)> {
        let history = self.u64()?;
        let version = self.u16()?;
        let schema_state = self.u64()?;
        let count = usize::from(self.u16()?);
        (1..=MAX_COLUMNS)
            .contains(&count)
            .then_some((history, version, schema_state, count))
    }

    /// The bytes of a live column of a schema in the catalog (see [`TableSchema::encode`]), with its type and flags
    /// checked but not its name or its default, which it does not decode.
    fn raw_column(&mut self) -> Option<RawColumn<'b>> {
        let id = self.u64()?;
        let name = self.bytes()?;
        let ty = self.ty()?;
        let flags = self.u8()?;
        if flags & !(NULLABLE | DEFAULT | COLLATION) != 0 {
            return None;
        }
        // The collation of a `string` column that is not `binary` (IC10 of the collation PRD).
        let collation = if flags & COLLATION != 0 {
            match self.u8()? {
                1 if ty == ColumnType::String => Some(Collation::Ci),
                2 if ty == ColumnType::String => Some(Collation::CiAi),
                _ => return None,
            }
        } else {
            None
        };
        let default = if flags & DEFAULT != 0 {
            Some(self.bytes()?)
        } else {
            None
        };
        Some(RawColumn {
            id,
            name,
            ty,
            flags,
            default,
            collation: effective_collation(ty, collation),
        })
    }

    /// A live column of a schema in the catalog (see [`TableSchema::encode`]), its name and default borrowing the
    /// bytes.
    fn column(&mut self) -> Option<StoredColumn<'b>> {
        let raw = self.raw_column()?;
        let name = std::str::from_utf8(raw.name).ok()?;
        if !(1..=MAX_COLUMN_NAME).contains(&name.len()) {
            return None;
        }
        let default = match raw.default {
            Some(stored) => Some(default_layout(raw.ty).row(stored).ok()?.value(0).ok()??),
            None => None,
        };
        Some(StoredColumn {
            id: raw.id,
            name,
            ty: raw.ty,
            nullable: raw.flags & NULLABLE != 0,
            default,
            collation: raw.collation,
        })
    }

    /// The bytes of an index of a schema in the catalog (see [`TableSchema::encode`]), split into its parts, which it
    /// does not check.
    fn raw_index(&mut self) -> Option<RawIndex<'b>> {
        let id = self.u64()?;
        let name = self.bytes()?;
        let root = self.u64()?;
        let flags = self.u8()?;
        let key_count = usize::from(self.u8()?);
        let key = self.take(key_count * 9)?;
        let included_count = usize::from(self.u16()?);
        let included = self.take(included_count * 8)?;
        let condition = self.bytes()?;
        let elements = if flags & ELEMENTS != 0 {
            Some(self.bytes()?)
        } else {
            None
        };
        Some(RawIndex {
            id,
            name,
            root,
            flags,
            key: (key_count, key),
            included: (included_count, included),
            condition,
            elements,
        })
    }

    /// An index of a schema in the catalog (see [`TableSchema::encode`]) and the root of its tree, for a table with the
    /// live `columns` and the primary key `key`: a name of 1 to 1,024 bytes; 1 to 32 key columns and the included
    /// ones, all live and distinct, no key column a vector and no included column a primary key column (the rules of
    /// IX1 and IX3 that Krummi never writes broken); no condition; and, for a multi-entry index, which is not unique,
    /// elements in a live JSON column with paths of at most 128 steps and 1 to 32 properties, 32 key columns in all,
    /// each read of a type of TJ6 within its limits (TJ16).
    fn index(&mut self, columns: &[SchemaColumn], key: &[u64]) -> Option<(SchemaIndex, u64)> {
        let RawIndex {
            id,
            name,
            root,
            flags,
            key: (key_count, key_bytes),
            included: (included_count, included_bytes),
            condition,
            elements,
        } = self.raw_index()?;
        let name = std::str::from_utf8(name).ok()?;
        if !(1..=MAX_INDEX_NAME).contains(&name.len()) {
            return None;
        }
        if flags & !(UNIQUE | ELEMENTS) != 0 || flags == UNIQUE | ELEMENTS {
            return None;
        }
        let elements = match elements {
            Some(bytes) => Some(Reader(bytes).elements(columns)?),
            None => None,
        };
        let properties = elements.as_ref().map_or(0, |e| e.keys.len());
        let least = usize::from(elements.is_none());
        if !(least..=MAX_INDEX_KEY).contains(&key_count) || key_count + properties > MAX_INDEX_KEY {
            return None;
        }
        let mut r = Reader(key_bytes);
        let mut used = Vec::with_capacity(key_count);
        let mut index_key = Vec::with_capacity(key_count);
        for _ in 0..key_count {
            let id = r.u64()?;
            let flags = r.u8()?;
            let column = columns.iter().find(|c| c.id == id)?;
            let unordered = !column.ty.is_orderable();
            if flags & !(DESCENDING | NULLS_LAST) != 0 || unordered || used.contains(&id) {
                return None;
            }
            used.push(id);
            index_key.push(SchemaIndexKey {
                id,
                name: column.name.clone(),
                direction: if flags & DESCENDING != 0 {
                    Direction::Descending
                } else {
                    Direction::Ascending
                },
                nulls: if flags & NULLS_LAST != 0 {
                    Nulls::Last
                } else {
                    Nulls::First
                },
            });
        }
        if included_count > columns.len() {
            return None;
        }
        let mut r = Reader(included_bytes);
        let mut included = Vec::with_capacity(included_count);
        for _ in 0..included_count {
            let id = r.u64()?;
            let column = columns.iter().find(|c| c.id == id)?;
            if used.contains(&id) || key.contains(&id) {
                return None;
            }
            used.push(id);
            included.push(SchemaIndexColumn {
                id,
                name: column.name.clone(),
            });
        }
        if !condition.is_empty() {
            return None;
        }
        let index = SchemaIndex {
            id,
            name: name.to_owned(),
            unique: flags & UNIQUE != 0,
            key: index_key,
            included,
            elements,
        };
        Some((index, root))
    }

    /// The elements of a multi-entry index (see [`SchemaIndex::encode_elements`]), for a table with the live `columns`:
    /// a live JSON column, paths of at most 128 steps, and 1 to 32 properties, each read of a type of TJ6 within its
    /// limits, with no bytes after them.
    fn elements(mut self, columns: &[SchemaColumn]) -> Option<SchemaElements> {
        let id = self.u64()?;
        let column = columns.iter().find(|c| c.id == id)?;
        if column.ty != ColumnType::Json {
            return None;
        }
        let path = self.path()?;
        let count = usize::from(self.u8()?);
        if !(1..=MAX_INDEX_KEY).contains(&count) {
            return None;
        }
        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            let elem = self.path()?;
            let ty = self.ty()?;
            let collation = match self.u8()? {
                0 => Collation::Binary,
                1 => Collation::Ci,
                2 => Collation::CiAi,
                _ => return None,
            };
            let read = JsonRead::of(ty, collation)?;
            if ty != ColumnType::String && collation != Collation::Binary {
                return None;
            }
            let flags = self.u8()?;
            if flags & !(DESCENDING | NULLS_LAST) != 0 {
                return None;
            }
            keys.push(ElementKey {
                elem,
                read,
                direction: if flags & DESCENDING != 0 {
                    Direction::Descending
                } else {
                    Direction::Ascending
                },
                nulls: if flags & NULLS_LAST != 0 {
                    Nulls::Last
                } else {
                    Nulls::First
                },
            });
        }
        if !self.is_empty() {
            return None;
        }
        Some(SchemaElements {
            id,
            name: column.name.clone(),
            path,
            keys,
        })
    }

    /// A path of at most 128 steps, each a tag (0 for a name, 1 for a position) and its name or its position.
    fn path(&mut self) -> Option<Vec<JsonStep>> {
        let count = usize::from(self.u8()?);
        if count > MAX_PATH_STEPS {
            return None;
        }
        let mut path = Vec::with_capacity(count);
        for _ in 0..count {
            path.push(match self.u8()? {
                0 => JsonStep::Name(std::str::from_utf8(self.bytes()?).ok()?.to_owned()),
                1 => JsonStep::Position(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
                _ => return None,
            });
        }
        Some(path)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// A vector index of a schema in the catalog (see [`TableSchema::encode`]) and its roots, for a table with the live
    /// `columns`: a name of 1 to 1,024 bytes and a live vector column, not of `bit`, that admits its metric (the rules
    /// of VI1 and VI2 that Krummi never writes broken).
    fn vector_index(
        &mut self,
        columns: &[SchemaColumn],
    ) -> Option<(SchemaVectorIndex, VectorRoots)> {
        let id = self.u64()?;
        let name = std::str::from_utf8(self.bytes()?).ok()?;
        let column_id = self.u64()?;
        let metric = VectorMetric::of_code(self.u8()?)?;
        let roots = VectorRoots {
            instance: self.u64()?,
            pending: self.u64()?,
            pending_count: self.u64()?,
            data: self.u64()?,
        };
        if !(1..=MAX_INDEX_NAME).contains(&name.len()) {
            return None;
        }
        let column = columns.iter().find(|c| c.id == column_id)?;
        let ColumnType::Vector(vector) = column.ty else {
            return None;
        };
        if metric == VectorMetric::Hamming || !metric.fits(&vector) {
            return None;
        }
        let index = SchemaVectorIndex {
            id,
            name: name.to_owned(),
            column: SchemaIndexColumn {
                id: column_id,
                name: column.name.clone(),
            },
            metric,
        };
        Some((index, roots))
    }
}

/// The bytes of a live column in a table's catalog entry, with its type and flags (see [`Reader::raw_column`]).
struct RawColumn<'b> {
    id: u64,
    name: &'b [u8],
    ty: ColumnType,
    flags: u8,
    default: Option<&'b [u8]>,
    /// The collation, as [`SchemaColumn::collation`] gives it.
    collation: Option<Collation>,
}

/// The bytes of an index in a table's catalog entry (see [`Reader::raw_index`]): its key columns and its included
/// columns, each with their number.
struct RawIndex<'b> {
    id: u64,
    name: &'b [u8],
    root: u64,
    flags: u8,
    key: (usize, &'b [u8]),
    included: (usize, &'b [u8]),
    condition: &'b [u8],
    /// The elements of a multi-entry index (see [`SchemaIndex::encode_elements`]).
    elements: Option<&'b [u8]>,
}

/// A live column as a table's catalog entry stores it, borrowing the entry's bytes.
struct StoredColumn<'b> {
    id: u64,
    name: &'b str,
    ty: ColumnType,
    nullable: bool,
    default: Option<Value<'b>>,
    collation: Option<Collation>,
}

/// The identity and the default of each live column, in schema order, of a schema in a table's catalog entry
/// (`bytes`, what [`TableSchema::encode`] writes), the defaults borrowing the entry's bytes (D11); `None` when the bytes
/// are not such a schema: the caller reports damage of the catalog page (G6). A row written before a column with a
/// default was added reads it from here, without a copy made for that read (AC20).
pub(crate) fn decode_defaults(bytes: &[u8]) -> Option<Vec<(u64, Option<Value<'_>>)>> {
    let mut r = Reader(bytes);
    let (_, _, _, count) = r.header()?;
    let mut defaults = Vec::with_capacity(count);
    for _ in 0..count {
        let column = r.column()?;
        defaults.push((column.id, column.default));
    }
    Some(defaults)
}

/// The root of the history tree of a schema in a table's catalog entry (`bytes`, what [`TableSchema::encode`]
/// writes), after calling `visit` with each identity that [`TableSchema::identities`] gives of it; `None` when the bytes
/// are not a schema's layout. It reads the identities in place, without decoding or copying a name or a default, so
/// that checking a drawn identity against the store allocates nothing (IX6, P13).
pub(crate) fn stored_identities(bytes: &[u8], mut visit: impl FnMut(u64)) -> Option<u64> {
    let mut r = Reader(bytes);
    let (history, _, schema_state, count) = r.header()?;
    visit(schema_state);
    for _ in 0..count {
        visit(r.raw_column()?.id);
    }
    let key_count = usize::from(r.u16()?);
    r.take(key_count * 8)?;
    visit(r.u64()?);
    let index_count = usize::from(r.u16()?);
    for _ in 0..index_count {
        visit(r.raw_index()?.id);
    }
    // The statistics part (ST13 of the statistics PRD) names no identity.
    r.take(TableStats::LEN)?;
    let vector_count = usize::from(r.u16()?);
    for _ in 0..vector_count {
        visit(r.u64()?);
        r.bytes()?;
        r.take(8 + 1 + 4 * 8)?;
    }
    r.is_empty().then_some(history)
}

/// The flag of a column that allows nulls.
const NULLABLE: u8 = 1;
/// The flag of a primary key column, in a version of the history.
const KEY: u8 = 2;
/// The flag of a column with a default value, in the catalog.
const DEFAULT: u8 = 4;
/// The flag of a `string` column whose collation is not `binary`, in the catalog: a byte follows the flags, 1 for
/// `ci` and 2 for `ci_ai` (IC10 of the collation PRD).
const COLLATION: u8 = 8;

/// The bytes of a schema in its catalog entry ([`TableSchema::encode`]) besides its columns, its primary key
/// columns' identities and its indexes: the history tree's root, the version, the schema state, the two counts, the
/// index state, the number of indexes, the statistics part ([`TableStats`]) and the number of vector indexes.
const FIXED_LEN: usize = 8 + 2 + 8 + 2 + 2 + 8 + 2 + TableStats::LEN + 2;

/// What a table's catalog entry keeps for its statistics (ST4, ST13 of the statistics PRD), after its indexes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableStats {
    /// The modification counter: the rows its committed writes inserted, changed or removed since it was created.
    pub counter: u64,
    /// The root of its statistics tree, or 0 while it has none.
    pub root: u64,
    /// The counter right after the table was last emptied, or 0: statistics of an older snapshot are dropped (ST6).
    pub emptied: u64,
}

impl TableStats {
    /// Its bytes in the catalog entry.
    const LEN: usize = 3 * 8;

    /// Adds `rows` modifications to the counter, which never decreases (ST4).
    pub fn add(&mut self, rows: u64) {
        self.counter = self.counter.saturating_add(rows);
    }
}

/// The flag of a unique index, in the catalog.
const UNIQUE: u8 = 1;
/// The flag of a multi-entry index, whose elements follow its condition (TJ16 of the text and JSON conditions PRD).
const ELEMENTS: u8 = 2;
/// The flags of an index key column: descending, and with its nulls last.
const DESCENDING: u8 = 1;
const NULLS_LAST: u8 = 2;

impl SchemaIndex {
    /// The bytes that [`TableSchema::encode`] writes for the index: its identity, name, root, flags, key columns,
    /// included columns and the reserved condition of a partial index (IX3: the definition as it is stored).
    pub(crate) fn stored_len(&self) -> usize {
        let elements = self.encode_elements().map_or(0, |bytes| 4 + bytes.len());
        8 + 4
            + self.name.len()
            + 8
            + 1
            + 1
            + 9 * self.key.len()
            + 2
            + 8 * self.included.len()
            + 4
            + elements
    }

    /// The bytes of the elements of a multi-entry index (TJ16), `None` for an ordinary index: the identity of its
    /// column, the path to the array, the number of properties and, for each, its path, the type of its read, the
    /// collation byte (0 `binary`, 1 `ci`, 2 `ci_ai`) and its flags (descending, nulls last). A path is its number of
    /// steps, then each step's tag (0 for a name, 1 for a position) and its name, or its position in 4 bytes.
    fn encode_elements(&self) -> Option<Vec<u8>> {
        let elements = self.elements.as_ref()?;
        let path = |w: &mut Writer, path: &[JsonStep]| {
            w.u8(u8::try_from(path.len()).expect("at most 128 steps"));
            for step in path {
                match step {
                    JsonStep::Name(name) => {
                        w.u8(0);
                        w.bytes(name.as_bytes());
                    }
                    JsonStep::Position(position) => {
                        w.u8(1);
                        w.0.extend(position.to_le_bytes());
                    }
                }
            }
        };
        let mut w = Writer(Vec::new());
        w.u64(elements.id);
        path(&mut w, &elements.path);
        w.u8(u8::try_from(elements.keys.len()).expect("at most 32 properties"));
        for key in &elements.keys {
            path(&mut w, &key.elem);
            w.ty(&key.read.ty());
            w.u8(match key.read.collation() {
                Collation::Binary => 0,
                Collation::Ci => 1,
                Collation::CiAi => 2,
            });
            w.u8(if key.direction == Direction::Descending {
                DESCENDING
            } else {
                0
            } | if key.nulls == Nulls::Last {
                NULLS_LAST
            } else {
                0
            });
        }
        Some(w.0)
    }
}

/// The bytes that [`TableSchema::encode`] writes for a column named `name` of type `ty` with `collation` and
/// `default`.
fn encoded_column_len(
    name: &str,
    ty: ColumnType,
    collation: Option<Collation>,
    default: Option<&Value<'_>>,
) -> usize {
    let mut w = Writer(Vec::new());
    w.ty(&ty);
    let default = default.map_or(0, |default| {
        4 + default_layout(ty).encoded_len(std::slice::from_ref(default))
    });
    let collation = usize::from(collation_byte(collation).is_some());
    8 + 4 + name.len() + w.0.len() + 1 + collation + default
}

/// The byte that follows the flags of a column with `collation`; `None` for `binary` and the other types.
fn collation_byte(collation: Option<Collation>) -> Option<u8> {
    match collation {
        Some(Collation::Ci) => Some(1),
        Some(Collation::CiAi) => Some(2),
        Some(Collation::Binary) | None => None,
    }
}

/// The single-column layout that stores a default value of type `ty`: the row format of document 1, so that a
/// default is stored as a row stores its value.
fn default_layout(ty: ColumnType) -> RowLayout {
    RowLayout::new(
        0,
        vec![RowColumn {
            id: 0,
            ty,
            nullable: false,
            key: false,
        }],
    )
}

impl TableSchema {
    /// The bytes after the catalog's fixed part of the table's entry: the root of its history tree `history`, then
    /// the version, the schema state, the live columns in schema order (identity, name, type, flags, default), the
    /// identities of the primary key columns in key order, the index state and the indexes in the order of their
    /// names, each with its identity, name, the root of its tree (`index_roots`, in the same order), flags (unique),
    /// key columns (identity, direction and null order), included columns (identity), the condition of a partial
    /// index, reserved and always empty (IX1, IX14 of the secondary indexes PRD), and, for a multi-entry index (flag
    /// 2), its elements (TJ16 of the text and JSON conditions PRD), then the statistics part (`stats`,
    /// ST13 of the statistics PRD), and last the vector indexes in the order of their names, each with its identity,
    /// name, column, metric and its roots (`vector_roots`, in the same order; VI1 of the vector indexes PRD).
    ///
    /// # Panics
    ///
    /// Unless there is one root per index.
    pub fn encode(
        &self,
        history: u64,
        index_roots: &[u64],
        vector_roots: &[VectorRoots],
        stats: TableStats,
    ) -> Vec<u8> {
        assert_eq!(index_roots.len(), self.indexes.len(), "one root per index");
        assert_eq!(
            vector_roots.len(),
            self.vector_indexes.len(),
            "roots per vector index"
        );
        let mut w = Writer(Vec::new());
        w.u64(history);
        w.u16(self.version);
        w.u64(self.schema_state);
        w.u16(u16::try_from(self.columns.len()).expect("at most 1,024 columns"));
        for column in &self.columns {
            w.u64(column.id);
            w.bytes(column.name.as_bytes());
            w.ty(&column.ty);
            let collation = collation_byte(column.collation);
            let flags = if column.nullable { NULLABLE } else { 0 }
                | if column.default.is_some() { DEFAULT } else { 0 }
                | if collation.is_some() { COLLATION } else { 0 };
            w.u8(flags);
            if let Some(byte) = collation {
                w.u8(byte);
            }
            if let Some(default) = &column.default {
                w.bytes(&default_layout(column.ty).encode(std::slice::from_ref(default)));
            }
        }
        w.u16(u16::try_from(self.key.len()).expect("at most 1,024 key columns"));
        for id in &self.key {
            w.u64(*id);
        }
        w.u64(self.index_state);
        w.u16(u16::try_from(self.indexes.len()).expect("at most 64 indexes"));
        for (index, root) in self.indexes.iter().zip(index_roots) {
            w.u64(index.id);
            w.bytes(index.name.as_bytes());
            w.u64(*root);
            w.u8(if index.unique { UNIQUE } else { 0 }
                | if index.elements.is_some() {
                    ELEMENTS
                } else {
                    0
                });
            w.u8(u8::try_from(index.key.len()).expect("at most 32 key columns"));
            for column in &index.key {
                w.u64(column.id);
                let descending = column.direction == Direction::Descending;
                w.u8(if descending { DESCENDING } else { 0 }
                    | if column.nulls == Nulls::Last {
                        NULLS_LAST
                    } else {
                        0
                    });
            }
            w.u16(u16::try_from(index.included.len()).expect("at most 1,024 columns"));
            for column in &index.included {
                w.u64(column.id);
            }
            // The condition of a partial index (N7), which no index has yet.
            w.bytes(&[]);
            if let Some(elements) = index.encode_elements() {
                w.bytes(&elements);
            }
        }
        w.u64(stats.counter);
        w.u64(stats.root);
        w.u64(stats.emptied);
        w.u16(u16::try_from(self.vector_indexes.len()).expect("at most 64 indexes"));
        for (index, roots) in self.vector_indexes.iter().zip(vector_roots) {
            w.u64(index.id);
            w.bytes(index.name.as_bytes());
            w.u64(index.column.id);
            w.u8(index.metric.code());
            w.u64(roots.instance);
            w.u64(roots.pending);
            w.u64(roots.pending_count);
            w.u64(roots.data);
        }
        debug_assert_eq!(
            w.0.len(),
            self.stored_len(),
            "check_fits counts what encode writes"
        );
        w.0
    }

    /// The schema of the table `table_id`, the root of its history tree and the roots of its indexes' trees, in the
    /// order of the indexes, from `bytes`, or `None` when they are not what [`encode`](Self::encode) writes: the
    /// caller reports damage of the catalog page (G6).
    #[allow(clippy::type_complexity)]
    pub fn decode(
        table_id: u64,
        bytes: &[u8],
    ) -> Option<(TableSchema, u64, Vec<u64>, Vec<VectorRoots>, TableStats)> {
        let mut r = Reader(bytes);
        let (history, version, schema_state, count) = r.header()?;
        let mut columns = Vec::with_capacity(count);
        for _ in 0..count {
            let column = r.column()?;
            columns.push(SchemaColumn {
                id: column.id,
                name: column.name.to_owned(),
                ty: column.ty,
                nullable: column.nullable,
                default: column.default.map(Value::into_owned),
                collation: column.collation,
            });
        }
        let key_count = usize::from(r.u16()?);
        if key_count == 0 || key_count > count {
            return None;
        }
        let mut key = Vec::with_capacity(key_count);
        for _ in 0..key_count {
            let id = r.u64()?;
            let column = columns.iter().find(|c| c.id == id)?;
            // A primary key column without nulls, not a vector or JSON, without a default (E4).
            let bad_key = column.nullable || !column.ty.is_orderable() || column.default.is_some();
            if key.contains(&id) || bad_key {
                return None;
            }
            key.push(id);
        }
        // The other invariants of E5 that Krummi never writes broken: distinct identities and names, a version.
        let mut ids = HashSet::with_capacity(count);
        let mut names = HashSet::with_capacity(count);
        let distinct = columns
            .iter()
            .all(|c| ids.insert(c.id) && names.insert(c.name.as_str()));
        if version == 0 || !distinct {
            return None;
        }
        let index_state = r.u64()?;
        let index_count = usize::from(r.u16()?);
        if index_count > MAX_INDEXES {
            return None;
        }
        let mut indexes: Vec<SchemaIndex> = Vec::with_capacity(index_count);
        let mut roots = Vec::with_capacity(index_count);
        for _ in 0..index_count {
            let (index, root) = r.index(&columns, &key)?;
            // In the order of their names, each once, with distinct identities (B5, IX1, IX6).
            let in_order = indexes
                .last()
                .is_none_or(|last| last.name.as_bytes() < index.name.as_bytes());
            if !in_order || indexes.iter().any(|other| other.id == index.id) {
                return None;
            }
            indexes.push(index);
            roots.push(root);
        }
        let stats = TableStats {
            counter: r.u64()?,
            root: r.u64()?,
            emptied: r.u64()?,
        };
        let vector_count = usize::from(r.u16()?);
        if index_count + vector_count > MAX_INDEXES {
            return None;
        }
        let mut vector_indexes: Vec<SchemaVectorIndex> = Vec::with_capacity(vector_count);
        let mut vector_roots = Vec::with_capacity(vector_count);
        for _ in 0..vector_count {
            let (index, index_roots) = r.vector_index(&columns)?;
            // In the order of their names, each once, with identities and names that no other index has (VI1).
            let in_order = vector_indexes
                .last()
                .is_none_or(|last| last.name.as_bytes() < index.name.as_bytes());
            let taken =
                |other_id: u64, other_name: &str| other_id == index.id || other_name == index.name;
            let repeated = (indexes.iter().any(|other| taken(other.id, &other.name)))
                || (vector_indexes.iter()).any(|other| {
                    taken(other.id, &other.name)
                        || (other.column.id, other.metric) == (index.column.id, index.metric)
                });
            if !in_order || repeated {
                return None;
            }
            vector_indexes.push(index);
            vector_roots.push(index_roots);
        }
        r.is_empty().then_some((
            TableSchema {
                table_id,
                columns,
                key,
                version,
                schema_state,
                indexes,
                index_state,
                vector_indexes,
            },
            history,
            roots,
            vector_roots,
            stats,
        ))
    }

    /// The value of this version in the history tree (see [`encode_version`]).
    pub fn encode_version(&self) -> Vec<u8> {
        encode_version(self.schema_state, &self.row_columns())
    }
}

/// The key of `version` in the history tree: its big-endian bytes (D3).
pub fn version_key(version: u16) -> [u8; 2] {
    version.to_be_bytes()
}

/// The key of an identity the table has used in its history tree: its big-endian bytes.
pub fn identity_key(id: u64) -> [u8; 8] {
    id.to_be_bytes()
}

/// The value of a version in the history tree: its schema state and its columns in version order, each with its
/// identity, type and flags (nullable, primary key), which is what decoding the rows of that version needs.
pub fn encode_version(schema_state: u64, columns: &[RowColumn]) -> Vec<u8> {
    let mut w = Writer(Vec::new());
    w.u64(schema_state);
    w.u16(u16::try_from(columns.len()).expect("at most 1,024 columns"));
    for column in columns {
        w.u64(column.id);
        w.ty(&column.ty);
        w.u8(if column.nullable { NULLABLE } else { 0 } | if column.key { KEY } else { 0 });
    }
    w.0
}

/// The schema state and the columns of a version from its value in the history tree, or `None` when it is not what
/// [`encode_version`] writes (damage).
pub fn decode_version(bytes: &[u8]) -> Option<(u64, Vec<RowColumn>)> {
    let mut r = Reader(bytes);
    let schema_state = r.u64()?;
    let count = usize::from(r.u16()?);
    let mut columns = Vec::with_capacity(count.min(MAX_COLUMNS));
    for _ in 0..count {
        let id = r.u64()?;
        let ty = r.ty()?;
        let flags = r.u8()?;
        if flags & !(NULLABLE | KEY) != 0 {
            return None;
        }
        columns.push(RowColumn {
            id,
            ty,
            nullable: flags & NULLABLE != 0,
            key: flags & KEY != 0,
        });
    }
    r.is_empty().then_some((schema_state, columns))
}
