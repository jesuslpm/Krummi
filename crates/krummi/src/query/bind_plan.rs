//! The binding, type and invariant phases of a plan (PE5, PE7 and the table of plan codes in the plans and explain
//! PRD): the identities of its `refs` checked against the catalog a transaction sees, its intervals against the
//! keys they read, the types of its parameters, keys and aggregates, and the columns each operator uses against those
//! its input gives, with the primary key that a lookup by key needs coming from the table.
//!
//! The phases follow CU19: an earlier phase wins and, within one, the value read first. The identities of `refs` are
//! checked before anything else, as a query's `bind` is: a plan whose catalog changed fails with different schema
//! (the [invalidation table](../../../../docs/prd/krummi/queries/queries.prd.md)), not with what the other catalog
//! would make of it. A plan that passes is bound into a [`BoundPlan`], the tree its executions and its explanations read.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use krummi_pager::{Detail, DocumentCode, ErrorKind, QueryError};

use crate::table::value::ColumnType;
use crate::table::{Direction, Nulls, TableSchema};
use crate::{Error, Result};

use super::access::{QueryTx, TableAccess};
use super::bind::{
    BoundAggregate, BoundColumn, BoundKey, First, Pred, ResultColumn, admits, aggregate_type,
    bound_columns, compile, computed_kind, distance_of, identity, invalid, leaf_mismatch, leaves,
    operand_kind, repeated_distance, result_column, text_types,
};
use super::compare::{ColumnKind, matches};
use super::extract::{Extraction, kind_of, number, number_copy, number_distance};
use super::model::{AggregateFn, ColumnRef, Operand, Param, ParamRef, ParamType, Place, SortKey};
use super::normalize::normalize;
use super::operators::{
    EqValue, NameRef, Op, Operator, Plan, Range, RangeBound, Scan, ScanDir, TableRef,
};
use super::plan::TextBound;
use crate::table::json::path_text;

/// A plan bound to the catalog a transaction sees: what its executions and its explanations read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoundPlan {
    pub table: String,
    pub table_id: u64,
    pub schema_state: u64,
    /// The table's index state when it was bound: a later index does not change the plan, but a plan bound again
    /// for a new state checks its `refs` again.
    pub index_state: u64,
    /// The table's columns, in schema order.
    pub columns: Vec<BoundColumn>,
    /// The positions in `columns` of the primary key's columns, in key order.
    pub key: Vec<usize>,
    pub params: Vec<ParamType>,
    /// How many `in` expressions its filters have: each has its slot of lists, numbered across the whole plan.
    pub lists: usize,
    pub root: BoundOp,
    /// The columns of its result: those of its root.
    pub result: Arc<[ResultColumn]>,
    /// Its extractions (TJ6), each of a JSON column by its position in the rows. An operator reads extraction `i` at
    /// the position `n + i` of its input's columns, where `n` is how many its input gives, and its rows hold it at the
    /// position `columns.len() + i`, past the table's columns ([`extract`](super::extract)). The properties of the
    /// elements of a multi-entry index that a scan reads are among them ([`Extraction::property`]).
    pub extractions: Arc<[Extraction]>,
    /// Whether it reads a multi-entry index (TJ14 of the text and JSON conditions PRD).
    pub multi_entry: bool,
}

impl BoundPlan {
    /// The kind of the column at `col` of the input `input` of an operator: one of its columns, or past them an
    /// extraction.
    pub(crate) fn kind(&self, input: &BoundOp, col: usize) -> ColumnKind {
        match input.output.get(col) {
            Some(c) => c.kind,
            None => self.extractions[col - input.output.len()].kind(),
        }
    }
}

/// A bound operator: what it does, the columns it gives, and its JSON Pointer in the document as sent (with the prefix
/// of an execution document), which its execution's errors and its explanation name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoundOp {
    pub path: Box<str>,
    pub node: BoundNode,
    pub output: Vec<OutColumn>,
}

/// A column an operator gives (PE5).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutColumn {
    pub name: String,
    pub kind: ColumnKind,
    pub nullable: bool,
    /// The table column it is, by its position in the table's schema, when it comes from the table through operators
    /// that pass their input's columns; `None` for an aggregate's.
    pub table: Option<usize>,
}

/// A column of the key a scan reads, in the order of its entries (N5): its position in the table's schema, or past the
/// table's columns that of a property of a multi-entry index's elements (TJ14), its direction and the place of its
/// nulls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyColumn {
    pub column: usize,
    pub desc: bool,
    pub nulls: Nulls,
}

/// A bound `table_scan` or `index_scan`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoundScan {
    pub ranges: Vec<BoundRange>,
    pub backward: bool,
    /// The key of its entries: the primary key, or the index's key followed by the primary key.
    pub key: Vec<KeyColumn>,
    /// The positions in the table's schema of the columns it gives, in the order of `cols`.
    pub cols: Vec<usize>,
}

/// A bound interval (PE6): `eq` fixes the first columns of the scan's key, and the bounds, or the value its values
/// start with (TJ14 of the text and JSON conditions PRD), the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundRange {
    pub path: Box<str>,
    pub eq: Vec<BoundEq>,
    pub lower: Vec<BoundBound>,
    pub upper: Vec<BoundBound>,
    pub text: Option<TextBound>,
}

impl BoundRange {
    /// Whether the interval has no members, so it is the whole key.
    pub(crate) fn is_whole(&self) -> bool {
        self.eq.is_empty() && self.lower.is_empty() && self.upper.is_empty() && self.text.is_none()
    }
}

/// An element of a bound `eq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundEq {
    /// The parameter `param`, a list when `list`.
    Param { param: usize, list: bool },
    /// The nulls of the column.
    IsNull,
}

/// A bound of a bound interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoundBound {
    pub param: usize,
    pub inclusive: bool,
}

/// What a bound operator does. The positions of columns are in its input's output (or, for `table` and the scans, in
/// the table's schema); parameters are by their number.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoundNode {
    TableScan(BoundScan),
    IndexScan {
        index: String,
        index_id: u64,
        scan: BoundScan,
    },
    /// `key` holds the positions in its input's output of the primary key's columns, in key order.
    KeyLookup {
        key: Vec<usize>,
        input: Box<BoundOp>,
    },
    /// Its predicate normalized (CU7) and compiled with the positions in its input's output.
    Filter {
        predicate: Pred,
        input: Box<BoundOp>,
    },
    Project {
        columns: Vec<usize>,
        input: Box<BoundOp>,
    },
    Sort {
        keys: Vec<BoundKey>,
        input: Box<BoundOp>,
    },
    Limit {
        count: Option<usize>,
        offset: Option<usize>,
        input: Box<BoundOp>,
    },
    Aggregate {
        aggregates: Vec<BoundAggregate>,
        input: Box<BoundOp>,
    },
    /// Its output is its keys, then the primary key's columns that are not keys; `key` holds the positions in its
    /// input's output of the primary key's columns, in key order.
    TopK {
        keys: Vec<BoundKey>,
        k: usize,
        offset: Option<usize>,
        key: Vec<usize>,
        input: Box<BoundOp>,
    },
    /// Its output is its vector column, at the copy `copy` (the number of its extraction), then the primary key's
    /// columns; `col` is the position in its input's output of its vector column, `distance` that of the distance its
    /// search orders by (VQ5), past the input's columns, and `key` those of the primary key's columns, in key order.
    Nearest {
        col: usize,
        distance: usize,
        copy: usize,
        k: usize,
        key: Vec<usize>,
        /// The vector index its search goes through (VQ6, VQ8), its `index`.
        index: Option<Arc<str>>,
        input: Box<BoundOp>,
    },
    /// `keys[i]` holds the positions in the output of `inputs[i]` of the primary key's columns, in key order.
    KeyUnion {
        keys: Vec<Vec<usize>>,
        inputs: Vec<BoundOp>,
    },
    KeyIntersect {
        keys: Vec<Vec<usize>>,
        inputs: Vec<BoundOp>,
    },
}

/// A different schema error at `path`.
fn different(path: String, message: String, expected: Detail, found: Detail) -> Error {
    QueryError::new(ErrorKind::DifferentSchema, message)
        .at(path)
        .expected(expected)
        .found(found)
        .into()
}

/// The one table of `refs`: a hand-built plan with another number fails as a document would (17.2 has one table).
pub(crate) fn single_ref<'p>(plan: &'p Plan, prefix: &str) -> Result<&'p TableRef> {
    match plan.refs.as_slice() {
        [refs] => Ok(refs),
        other => Err(QueryError::document(
            DocumentCode::InvalidRefs,
            format!("{prefix}/refs"),
            Some(Detail::text("exactly one table")),
            Some(Detail::text(format!("{} tables", other.len()))),
            "refs does not have exactly one table",
        )
        .into()),
    }
}

/// Checks that every reference to a parameter names a declared one: the structure phase of the documents does, so this
/// only keeps a hand-built plan from reaching the binding.
fn check_param_refs(plan: &Plan, prefix: &str) -> Result<()> {
    let n = plan.params.len();
    match plan.param_refs().into_iter().find(|r| r.index >= n) {
        Some(r) => Err(QueryError::document(
            DocumentCode::InvalidParamRef,
            format!("{prefix}{}", r.at.path),
            Some(Detail::text(format!("a parameter below {n}"))),
            Some(Detail::text(r.index.to_string())),
            "a reference to a parameter that does not exist",
        )
        .into()),
        None => Ok(()),
    }
}

/// The table of `refs` opened in `tx`: a name that no longer resolves fails with different schema, with the table's
/// identity in `expected` and null in `found`; a name of a tree or a sequence fails with different type (CU13).
pub(crate) fn open_plan_table<'t>(
    tx: &'t dyn QueryTx,
    refs: &TableRef,
    prefix: &str,
) -> Result<Rc<dyn TableAccess<'t> + 't>> {
    match tx.table(&refs.table) {
        Err(error) if error.kind() == ErrorKind::TreeNotFound => Err(different(
            format!("{prefix}{}/id", refs.at.path),
            format!(
                "table {:?} no longer exists, instead of identity {}",
                refs.table,
                identity(refs.id)
            ),
            Detail::text(identity(refs.id)),
            Detail::Null,
        )),
        other => other,
    }
}

/// Checks the identities of `refs` against `schema` (PE7): the table's identity, its schema state and version, then
/// each column's and each index's in the order of their names; the first that does not match fails with different
/// schema, at its path, with the pinned value in `expected` and the current one in `found` (null for a name that no
/// longer resolves). An index the table has and the plan does not name changes nothing.
fn check_refs(
    refs: &TableRef,
    schema: &TableSchema,
    searched: &[&str],
    prefix: &str,
) -> Result<()> {
    let at = |member: &str| format!("{prefix}{}/{member}", refs.at.path);
    let id = |v: u64| Detail::text(identity(v));
    let table = &refs.table;
    if schema.table_id() != refs.id {
        return Err(different(
            at("id"),
            format!(
                "table {table:?} has identity {} instead of {}",
                identity(schema.table_id()),
                identity(refs.id)
            ),
            id(refs.id),
            id(schema.table_id()),
        ));
    }
    if schema.schema_state() != refs.schema_state {
        return Err(different(
            at("schema_state"),
            format!(
                "the schema of table {table:?} is at version {} with state {}, not at version {} with state {}",
                schema.version(),
                identity(schema.schema_state()),
                refs.schema_version,
                identity(refs.schema_state)
            ),
            id(refs.schema_state),
            id(schema.schema_state()),
        ));
    }
    if u64::from(schema.version()) != refs.schema_version {
        return Err(different(
            at("schema_version"),
            format!(
                "the schema of table {table:?} is at version {}, not {}",
                schema.version(),
                refs.schema_version
            ),
            Detail::text(refs.schema_version.to_string()),
            Detail::text(schema.version().to_string()),
        ));
    }
    let pinned = |what: &str, p: &super::operators::Pinned, found: Option<u64>| {
        different(
            format!("{prefix}{}", p.at.path),
            format!(
                "{what} {:?} of table {table:?} has identity {} instead of {}",
                p.name,
                found.map_or_else(|| "none".to_owned(), identity),
                identity(p.id)
            ),
            id(p.id),
            found.map_or(Detail::Null, id),
        )
    };
    for p in &refs.columns {
        let found = schema.column(&p.name).map(|c| c.id);
        if found != Some(p.id) {
            return Err(pinned("column", p, found));
        }
    }
    for p in &refs.indexes {
        // A secondary index, or a vector index that a `nearest` goes through (VQ8): for the other operators, as for an
        // `index_scan`, a vector index is an index the table does not have.
        let vector = || {
            (searched.contains(&p.name.as_str()))
                .then(|| schema.vector_index(&p.name).map(|v| v.id))
                .flatten()
        };
        let found = schema.index(&p.name).map(|i| i.id).or_else(vector);
        if found != Some(p.id) {
            return Err(pinned("index", p, found));
        }
    }
    Ok(())
}

/// The `index` of each `nearest` under `op`, into `out`.
fn searched_indexes<'p>(op: &'p Operator, out: &mut Vec<&'p str>) {
    if let Op::Nearest {
        index: Some(index), ..
    } = &op.op
    {
        out.push(&index.name);
    }
    for input in op.op.inputs() {
        searched_indexes(input, out);
    }
}

/// Validates `plan` against the catalog `tx` sees, without executing it (PE7, PE22): its identities, its binding, its
/// types and its invariants. `prefix` goes before every path of its errors (`/statement` for the plan of an
/// execution document). Fails with different schema when its `refs` do not match the catalog, with different type for
/// a name of a tree or a sequence, and with invalid document for a plan that breaks PE5–PE7.
pub fn validate_plan(tx: &dyn QueryTx, plan: &Plan, prefix: &str) -> Result<()> {
    let refs = single_ref(plan, prefix)?;
    let table = open_plan_table(tx, refs, prefix)?;
    let schema = table.schema()?;
    bind_plan(plan, &schema, prefix).map(|_| ())
}

/// Binds `plan` to `schema`, the schema of its table as the transaction sees it; `prefix` goes before every path.
pub(crate) fn bind_plan(plan: &Plan, schema: &TableSchema, prefix: &str) -> Result<BoundPlan> {
    let refs = single_ref(plan, prefix)?;
    check_param_refs(plan, prefix)?;
    let mut searched = Vec::new();
    searched_indexes(&plan.root, &mut searched);
    check_refs(refs, schema, &searched, prefix)?;
    let columns = bound_columns(schema);
    let key = schema
        .primary_key()
        .iter()
        .map(|name| {
            columns
                .iter()
                .position(|c| c.name == *name)
                .expect("a key column")
        })
        .collect();
    let mut binder = Binder {
        schema,
        params: &plan.params,
        prefix,
        columns,
        key,
        lists: 0,
        extractions: Vec::new(),
        properties: Vec::new(),
        read: BTreeSet::new(),
        binding: First::default(),
        types: First::default(),
        invariants: First::default(),
    };
    let root = binder.op(&plan.root).op;
    binder.check_columns(refs);
    let Binder {
        columns,
        key,
        lists,
        extractions,
        properties,
        binding,
        types,
        invariants,
        ..
    } = binder;
    binding.result()?;
    types.result()?;
    invariants.result()?;
    let result = (root.output.iter())
        .map(|c| result_column(&c.name, c.kind, c.nullable))
        .collect();
    Ok(BoundPlan {
        table: refs.table.clone(),
        table_id: schema.table_id(),
        schema_state: schema.schema_state(),
        index_state: schema.index_state(),
        columns,
        key,
        params: plan.params.iter().map(|p| p.ty).collect(),
        lists,
        root,
        result,
        extractions: extractions.into(),
        multi_entry: !properties.is_empty(),
    })
}

/// What binding a plan collects: the faults of its three phases, the `in` slots so far, and the names of the table's
/// columns its `refs` must have.
struct Binder<'a> {
    schema: &'a TableSchema,
    params: &'a [Param],
    prefix: &'a str,
    columns: Vec<BoundColumn>,
    key: Vec<usize>,
    lists: usize,
    extractions: Vec<Extraction>,
    /// The positions of the properties of the multi-entry indexes its scans read, with the names their errors give them.
    properties: Vec<(usize, String)>,
    /// The columns `refs` must have (PE2): those its scans and lookups read, the primary key's and those of the keys of
    /// the indexes it uses, and those of a multi-entry index, its JSON column and its included columns (TJ14).
    read: BTreeSet<String>,
    binding: First,
    types: First,
    invariants: First,
}

/// An operator bound so far, with which of its columns are known: a column whose name did not resolve has no type, and
/// what uses it is neither checked for its type nor reported again.
struct Bound {
    op: BoundOp,
    known: Vec<bool>,
}

/// The column of `output` that a `top_k` gives for its key at `col`: that column, or the one an extraction comes from.
pub(crate) fn top_k_column(extractions: &[Extraction], output: &[OutColumn], col: usize) -> usize {
    match col.checked_sub(output.len()) {
        None => col,
        // A key whose column did not resolve has no extraction: it fails binding, whatever this gives.
        Some(number) => (extractions.get(number).and_then(|x| x.col))
            .and_then(|from| output.iter().position(|c| c.table == Some(from)))
            .unwrap_or(col),
    }
}

/// The input columns a `top_k` gives, by their position in `output`: its keys, then the primary key's columns `key`
/// that are not keys, in key order (PE5); in place of a key on an extraction, the column it comes from, once (TJ14).
/// Binding and execution both lay a `top_k`'s rows out with it, so two projected columns that read the same
/// extraction stay two columns.
pub(crate) fn top_k_output(
    extractions: &[Extraction],
    output: &[OutColumn],
    keys: impl Iterator<Item = usize> + Clone,
    key: &[usize],
) -> Vec<usize> {
    let mut taken: Vec<usize> = Vec::with_capacity(key.len() + 4);
    for col in keys.clone() {
        let at = top_k_column(extractions, output, col);
        if !taken.contains(&at) {
            taken.push(at);
        }
    }
    taken.extend(key.iter().filter(|&&at| !keys.clone().any(|col| col == at)));
    taken
}

/// [`Binder::place`], numbering in `extractions`; a sort key's distance (`key`) as the key it compares (VQ4).
fn place(
    extractions: &mut Vec<Extraction>,
    input: &Bound,
    at: usize,
    operand: &Operand,
    key: bool,
) -> usize {
    if let Some(d) = &operand.distance {
        // A distance of a column that is not a vector failed its type check, and its position is never read. A vector
        // column comes from the table, whose position in the rows the distance reads.
        let Some((ColumnType::Vector(vector), Some(table))) =
            input.op.output.get(at).map(|c| (c.kind.ty, c.table))
        else {
            return at;
        };
        return input.op.output.len()
            + number_distance(extractions, table, distance_of(d, vector, key || d.key));
    }
    if !operand.is_extraction() {
        return at;
    }
    // Only a column from the table, or an extraction projected from one, can be JSON; any other fails its type check.
    let base = input.op.output.get(at).and_then(|c| c.table);
    let path = operand.path.as_deref().unwrap_or_default();
    let number = number(
        extractions,
        base.unwrap_or(usize::MAX),
        path,
        operand.read,
        operand.elem,
    );
    input.op.output.len() + number
}

/// A name looked up among the columns an input gives.
enum Resolved {
    Known(usize),
    Unknown(usize),
    Missing,
}

/// A column whose name did not resolve: its type is never read, since the plan fails.
fn placeholder(name: &str) -> OutColumn {
    OutColumn {
        name: name.to_owned(),
        kind: ColumnKind {
            ty: ColumnType::Bool,
            collation: Default::default(),
        },
        nullable: true,
        table: None,
    }
}

fn resolve(input: &Bound, name: &str) -> Resolved {
    match input.op.output.iter().position(|c| c.name == name) {
        Some(at) if input.known[at] => Resolved::Known(at),
        Some(at) => Resolved::Unknown(at),
        None => Resolved::Missing,
    }
}

impl Binder<'_> {
    fn table_column(&self, at: usize) -> OutColumn {
        let c = &self.columns[at];
        OutColumn {
            name: c.name.clone(),
            kind: c.kind,
            nullable: c.nullable,
            table: Some(at),
        }
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == name)
    }

    /// The position of `operand`, over the column at `at` of `input`, in `input`'s columns: that column's, or past them
    /// its extraction's (TJ6), numbered across the whole plan.
    fn place(&mut self, input: &Bound, at: usize, operand: &Operand, key: bool) -> usize {
        place(&mut self.extractions, input, at, operand, key)
    }

    /// An `unavailable_column` at `col`, which `gives` does not have.
    fn unavailable(&mut self, col: &ColumnRef, gives: String) {
        let prefix = self.prefix;
        self.invariants.note(col.at.order, || {
            invalid(
                DocumentCode::UnavailableColumn,
                &col.at,
                prefix,
                gives,
                col.name.as_str(),
                format!("the column {} is not available there", col.name),
            )
        });
    }

    /// An `unavailable_column` at `col`, which `input` does not give.
    fn not_given(&mut self, col: &ColumnRef, input: &Bound) {
        let names: Vec<&str> = input.op.output.iter().map(|c| c.name.as_str()).collect();
        let gives = if names.is_empty() {
            "a column its input gives: none".to_owned()
        } else {
            format!("a column its input gives: {}", names.join(", "))
        };
        self.unavailable(col, gives);
    }

    /// A type mismatch at `at`.
    fn mismatch(&mut self, at: &Place, expected: String, found: String, message: String) {
        let prefix = self.prefix;
        self.types.note(at.order, || {
            invalid(
                DocumentCode::TypeMismatch,
                at,
                prefix,
                expected,
                found,
                message,
            )
        });
    }

    fn param(&self, r: &ParamRef) -> ParamType {
        self.params[r.index].ty
    }

    /// A `u64` parameter of `count`, `offset` or `k`, at the path of its operator `at` (CU11).
    fn check_u64(&mut self, r: &ParamRef, at: &Place, member: &str) {
        let ty = self.param(r);
        if ty != ParamType::Scalar(super::model::ScalarType::U64) {
            self.mismatch(
                &Place::new(at.path.clone(), r.at.order),
                "a u64 parameter".to_owned(),
                format!("a {ty} parameter"),
                format!("{member} takes a u64 parameter, not {ty}"),
            );
        }
    }

    /// The sort keys of `sort` or `top_k` at `at`, resolved in `input`; each must have an order (CU8).
    fn keys(&mut self, keys: &[SortKey], input: &Bound, at: &Place) -> Vec<BoundKey> {
        let mut out = Vec::with_capacity(keys.len());
        for (i, key) in keys.iter().enumerate() {
            let name = &key.col.col.name;
            let col = match resolve(input, name) {
                Resolved::Known(c) => {
                    let at = Place::new(at.path.clone(), key.col.col.at.order);
                    let column = &input.op.output[c];
                    let kind = operand_kind(
                        &mut self.types,
                        &key.col,
                        name,
                        &column.kind,
                        &at,
                        self.params,
                        self.prefix,
                    );
                    if kind.is_some() {
                        let earlier = keys[..i].iter().map(|k| &k.col);
                        repeated_distance(
                            &mut self.types,
                            &key.col,
                            earlier,
                            "sort key",
                            self.prefix,
                        );
                    }
                    if let Some(ty) = kind.map(|k| k.ty).filter(|ty| !ty.is_orderable()) {
                        self.mismatch(
                            &at,
                            "a column with an order".to_owned(),
                            format!("a {ty} column"),
                            format!("column {name} of type {ty} has no order"),
                        );
                    }
                    self.place(input, c, &key.col, true)
                }
                Resolved::Unknown(c) => c,
                Resolved::Missing => {
                    self.not_given(&key.col.col, input);
                    0
                }
            };
            out.push(BoundKey {
                col,
                desc: key.desc,
                nulls: key.nulls,
            });
        }
        out
    }

    /// The `index` of a `nearest` over `col` (VQ8): a vector index of the table over `col` with the distance's metric,
    /// whose search the `nearest` goes through; else a type mismatch whose `found` is the column and the metric of the
    /// vector index, or a secondary index (*Códigos de 17.4*). `refs` pins it, so the table has it.
    fn vector_index(&mut self, index: &NameRef, col: &Operand) -> Option<Arc<str>> {
        let metric = col.distance.as_ref()?.metric;
        let column = self.schema.column(&col.col.name).map(|c| c.id);
        let found = match self.schema.vector_index(&index.name) {
            Some(v) if Some(v.column.id) == column && v.metric == metric => {
                return Some(index.name.as_str().into());
            }
            Some(v) => {
                let name = (self.schema.column_by_id(v.column.id)).map_or("", |c| c.name.as_str());
                format!("{name} con {}", v.metric)
            }
            None => "índice secundario".to_owned(),
        };
        self.mismatch(
            &index.at,
            "un índice vectorial sobre la columna con la métrica".to_owned(),
            found,
            format!(
                "{} is not a vector index of the table over {} with {}",
                index.name, col.col.name, metric
            ),
        );
        None
    }

    /// The positions in `input`'s output of the primary key's columns, which must come from the table (PE5): else
    /// `missing_key` at the input `of`.
    fn key_of(&mut self, input: &Bound, of: &Operator) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.key.len());
        for &k in &self.key.clone() {
            let name = &self.columns[k].name;
            let found = input.op.output.iter().position(|c| &c.name == name);
            match found {
                Some(at) if !input.known[at] || input.op.output[at].table == Some(k) => {
                    out.push(at)
                }
                _ => {
                    let prefix = self.prefix;
                    let name = name.clone();
                    self.invariants.note(of.at.order, || {
                        invalid(
                            DocumentCode::MissingKey,
                            &of.at,
                            prefix,
                            format!("the primary key column {name}"),
                            of.op.name(),
                            format!(
                                "the {} at {} does not give the primary key column {name} of the table",
                                of.op.name(),
                                of.at.path
                            ),
                        )
                    });
                    out.push(0);
                }
            }
        }
        out
    }

    /// The name and the type of the key column at `column` of a scan: a table's column or a property of a multi-entry
    /// index's elements, named by its JSON column and its path from the element.
    fn key_column(&self, column: usize) -> (String, ColumnType) {
        match self.columns.get(column) {
            Some(c) => (c.name.clone(), c.kind.ty),
            None => {
                let (_, name) = (self.properties.iter())
                    .find(|(at, _)| *at == column)
                    .expect("a property of the scan");
                let x = &self.extractions[column - self.columns.len()];
                (name.clone(), x.kind().ty)
            }
        }
    }

    /// The parameter `r` of an interval on the key column `column`: a value of its type or, in `eq` when `list`
    /// allows it, a list of them (PE6, CU5).
    fn range_param(&mut self, r: &ParamRef, column: usize, list: bool) {
        let ty = self.param(r);
        let (name, cty) = self.key_column(column);
        let ok = match ty {
            ParamType::Scalar(s) => matches(s, &cty),
            ParamType::List(s) => list && matches(s, &cty),
            ParamType::Vector(_) => false,
        };
        if !ok {
            let expected = if list {
                format!("a parameter or a list that matches a {cty} column")
            } else {
                format!("a parameter that matches a {cty} column")
            };
            self.mismatch(
                &r.at,
                expected,
                format!("a {ty} parameter"),
                format!("the interval on column {name} of type {cty} has a parameter of type {ty}"),
            );
        }
    }

    /// The `prefix` (or, when `like`, `like_prefix`) `r` of an interval on the column `column` (TJ14, TJ18).
    fn text_param(&mut self, r: &ParamRef, column: usize, like: bool) {
        let (name, cty) = self.key_column(column);
        let op = if like { "like_prefix" } else { "prefix" };
        if let Some((expected, found, message)) = text_types(op, like, &name, &cty, self.param(r)) {
            self.mismatch(&r.at, expected, found, message);
        }
    }

    fn bounds(&mut self, bounds: &[RangeBound], column: Option<usize>) -> Vec<BoundBound> {
        bounds
            .iter()
            .map(|b| {
                if let Some(column) = column {
                    self.range_param(&b.value, column, false);
                }
                BoundBound {
                    param: b.value.index,
                    inclusive: b.inclusive,
                }
            })
            .collect()
    }

    /// An interval of a scan over `key` (PE6): `invalid_range` when `eq` has more elements than `key` columns, or
    /// bounds when it covers them all.
    fn range(&mut self, r: &Range, key: &[KeyColumn]) -> BoundRange {
        let prefix = self.prefix;
        // The members that bound the column after `eq`, in the order the errors name them.
        let bounding: Vec<&str> = [
            ("lower", !r.lower.is_empty()),
            ("upper", !r.upper.is_empty()),
            ("prefix", r.prefix.is_some()),
            ("like_prefix", r.like_prefix.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect();
        let text = match (&r.prefix, &r.like_prefix) {
            (Some(p), _) => Some((p, false)),
            (None, Some(p)) => Some((p, true)),
            (None, None) => None,
        };
        if r.eq.len() > key.len() {
            self.binding.note(r.at.order, || {
                invalid(
                    DocumentCode::InvalidRange,
                    &r.at,
                    prefix,
                    format!(
                        "at most {} elements in eq, one per column of the key",
                        key.len()
                    ),
                    format!("{} elements in eq", r.eq.len()),
                    format!(
                        "the interval fixes {} columns of a key of {}",
                        r.eq.len(),
                        key.len()
                    ),
                )
            });
        } else if let (true, Some(&bound)) = (r.eq.len() == key.len(), bounding.first()) {
            self.binding.note(r.at.order, || {
                invalid(
                    DocumentCode::InvalidRange,
                    &r.at,
                    prefix,
                    format!(
                        "no bounds, since eq fixes the {} columns of the key",
                        key.len()
                    ),
                    bound,
                    format!("the interval has a bound ({bound}) and eq fixes the whole key"),
                )
            });
        } else if text.is_some() && bounding.len() > 1 {
            let found = bounding.join(" and ");
            self.binding.note(r.at.order, || {
                invalid(
                    DocumentCode::InvalidRange,
                    &r.at,
                    prefix,
                    "lower and upper, prefix or like_prefix, one of them",
                    found.as_str(),
                    format!("the interval has {found}, which bound the same column"),
                )
            });
        }
        let eq =
            r.eq.iter()
                .enumerate()
                .map(|(i, e)| match e {
                    EqValue::IsNull(_) => BoundEq::IsNull,
                    EqValue::Param(p) => {
                        if let Some(k) = key.get(i) {
                            self.range_param(p, k.column, true);
                        }
                        BoundEq::Param {
                            param: p.index,
                            list: matches!(self.param(p), ParamType::List(_)),
                        }
                    }
                })
                .collect();
        let next = key.get(r.eq.len()).map(|k| k.column);
        if let (Some((p, like)), Some(column)) = (text, next) {
            self.text_param(p, column, like);
        }
        BoundRange {
            path: format!("{prefix}{}", r.at.path).into(),
            eq,
            lower: self.bounds(&r.lower, next),
            upper: self.bounds(&r.upper, next),
            text: text.map(|(p, like)| TextBound {
                param: p.index,
                like,
            }),
        }
    }

    /// A scan over `key`; with `gives`, the name of an index and the columns it can give (PE5).
    fn scan(
        &mut self,
        scan: &Scan,
        key: Vec<KeyColumn>,
        gives: Option<(&str, &[usize])>,
    ) -> (BoundScan, Vec<OutColumn>) {
        let ranges = scan.ranges.iter().map(|r| self.range(r, &key)).collect();
        let mut cols = Vec::with_capacity(scan.cols.len());
        let mut output = Vec::with_capacity(scan.cols.len());
        for c in &scan.cols {
            self.read.insert(c.name.clone());
            let Some(at) = self.position(&c.name) else {
                // Only a hand-built plan reaches here: a document reads columns of its `refs`, whose identities matched.
                self.unavailable(c, "a column of the table".to_owned());
                continue;
            };
            if let Some((index, gives)) = gives
                && !gives.contains(&at)
            {
                let names: Vec<&str> = gives
                    .iter()
                    .map(|&g| self.columns[g].name.as_str())
                    .collect();
                let expected = format!("a column index {index} gives: {}", names.join(", "));
                self.unavailable(c, expected);
            }
            cols.push(at);
            output.push(self.table_column(at));
        }
        let scan = BoundScan {
            ranges,
            backward: scan.dir == ScanDir::Backward,
            key,
            cols,
        };
        (scan, output)
    }

    fn index_scan(&mut self, scan: &Scan) -> (BoundNode, Vec<OutColumn>) {
        let name = &scan.source.name;
        let Some(index) = self.schema.index(name) else {
            // Only a hand-built plan reaches here: a document names an index of its `refs`, whose identity matched.
            let prefix = self.prefix;
            self.binding.note(scan.source.at.order, || {
                invalid(
                    DocumentCode::InvalidRefs,
                    &scan.source.at,
                    prefix,
                    "an index of the table",
                    name.as_str(),
                    format!("the table has no index {name}"),
                )
            });
            let (scan, output) = self.scan(scan, Vec::new(), None);
            let node = BoundNode::IndexScan {
                index: name.clone(),
                index_id: 0,
                scan,
            };
            return (node, output);
        };
        let by_id = |id: u64| {
            self.columns
                .iter()
                .position(|c| c.id == id)
                .expect("a column of the index")
        };
        let mut key: Vec<KeyColumn> = index
            .key
            .iter()
            .map(|k| KeyColumn {
                column: by_id(k.id),
                desc: k.direction == Direction::Descending,
                nulls: k.nulls,
            })
            .collect();
        let mut gives: Vec<usize> = key.iter().map(|k| k.column).collect();
        gives.extend(index.included.iter().map(|c| by_id(c.id)));
        for k in &key {
            self.read.insert(self.columns[k.column].name.clone());
        }
        // A multi-entry index (TJ14): the properties of its elements follow its ordinary columns in its key, each read
        // at a position past the table's columns; its JSON column and its included columns are in `refs`.
        if let Some(elements) = &index.elements {
            let json = self.columns[by_id(elements.id)].name.clone();
            for property in &elements.keys {
                let at = self.columns.len() + self.extractions.len();
                let path = path_text(&property.elem);
                self.properties.push((at, format!("{json} elem {path}")));
                self.extractions
                    .push(Extraction::property(&property.elem, property.read));
                key.push(KeyColumn {
                    column: at,
                    desc: property.direction == Direction::Descending,
                    nulls: property.nulls,
                });
            }
            self.read.insert(json);
            for c in &index.included {
                self.read.insert(self.columns[by_id(c.id)].name.clone());
            }
        }
        key.extend(self.key.iter().map(|&column| KeyColumn {
            column,
            desc: false,
            nulls: Nulls::First,
        }));
        gives.extend(&self.key);
        let (index_name, index_id) = (index.name.clone(), index.id);
        let (scan, output) = self.scan(scan, key, Some((&index_name, &gives)));
        let node = BoundNode::IndexScan {
            index: index_name,
            index_id,
            scan,
        };
        (node, output)
    }

    /// Binds `o` and its inputs.
    fn op(&mut self, o: &Operator) -> Bound {
        let path: Box<str> = format!("{}{}", self.prefix, o.at.path).into();
        let (node, output, known) = match &o.op {
            Op::TableScan(scan) => {
                let key = self
                    .key
                    .iter()
                    .map(|&column| KeyColumn {
                        column,
                        desc: false,
                        nulls: Nulls::First,
                    })
                    .collect();
                let (scan, output) = self.scan(scan, key, None);
                let known = vec![true; output.len()];
                (BoundNode::TableScan(scan), output, known)
            }
            Op::IndexScan(scan) => {
                let (node, output) = self.index_scan(scan);
                let known = vec![true; output.len()];
                (node, output, known)
            }
            Op::KeyLookup { cols, input, .. } => {
                let bound = self.op(input);
                let key = self.key_of(&bound, input);
                let mut output = Vec::with_capacity(cols.len());
                for c in cols {
                    self.read.insert(c.name.clone());
                    match self.position(&c.name) {
                        Some(at) => output.push(self.table_column(at)),
                        None => self.unavailable(c, "a column of the table".to_owned()),
                    }
                }
                let known = vec![true; output.len()];
                let node = BoundNode::KeyLookup {
                    key,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Filter { predicate, input } => {
                let bound = self.op(input);
                for leaf in leaves(predicate) {
                    let operand = leaf.operand().expect("a leaf");
                    let col = &operand.col;
                    if operand.elem {
                        // An element operand starts from a JSON value, the element (TJ11).
                        let kind = kind_of(None);
                        leaf_mismatch(
                            &mut self.types,
                            leaf,
                            "elem",
                            &kind,
                            self.params,
                            self.prefix,
                        );
                        continue;
                    }
                    match resolve(&bound, &col.name) {
                        Resolved::Known(at) => {
                            let c = &bound.op.output[at];
                            leaf_mismatch(
                                &mut self.types,
                                leaf,
                                &c.name,
                                &c.kind,
                                self.params,
                                self.prefix,
                            );
                        }
                        Resolved::Unknown(_) => {}
                        Resolved::Missing => self.not_given(col, &bound),
                    }
                }
                let output = &bound.op.output;
                let extractions = &mut self.extractions;
                let mut position = |o: &Operand| {
                    let at = output
                        .iter()
                        .position(|c| c.name == o.col.name)
                        .unwrap_or(0);
                    place(extractions, &bound, at, o, false)
                };
                let predicate = compile(
                    &normalize(predicate),
                    &mut position,
                    self.prefix,
                    &mut self.lists,
                );
                let (output, known) = (bound.op.output.clone(), bound.known);
                let node = BoundNode::Filter {
                    predicate,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Project { columns, input } => {
                let bound = self.op(input);
                let mut positions = Vec::with_capacity(columns.len());
                let mut output = Vec::with_capacity(columns.len());
                let mut known = Vec::with_capacity(columns.len());
                for p in columns {
                    let col = &p.col.col;
                    match resolve(&bound, &col.name) {
                        Resolved::Known(at) | Resolved::Unknown(at) if p.col.is_computed() => {
                            let column = &bound.op.output[at];
                            let kind = match bound.known[at] {
                                true => operand_kind(
                                    &mut self.types,
                                    &p.col,
                                    &col.name,
                                    &column.kind,
                                    &Place::new(o.at.path.clone(), col.at.order),
                                    self.params,
                                    self.prefix,
                                ),
                                false => None,
                            };
                            let position = self.place(&bound, at, &p.col, false);
                            // A distance of a column that is not a vector failed its type check and has no extraction:
                            // its position is the column's, and the plan fails.
                            let Some(number) = position.checked_sub(bound.op.output.len()) else {
                                positions.push(position);
                                output.push(placeholder(p.name()));
                                known.push(false);
                                continue;
                            };
                            // A new column for the operators above, read at its extraction's position in the rows
                            // (TJ14, PE5), which may be null in any row.
                            positions.push(position);
                            output.push(OutColumn {
                                name: p.name().to_owned(),
                                kind: kind.or(computed_kind(&p.col)).unwrap_or(column.kind),
                                nullable: true,
                                table: Some(self.columns.len() + number),
                            });
                            known.push(kind.is_some());
                        }
                        Resolved::Known(at) | Resolved::Unknown(at) => {
                            positions.push(at);
                            output.push(OutColumn {
                                name: p.name().to_owned(),
                                ..bound.op.output[at].clone()
                            });
                            known.push(bound.known[at]);
                        }
                        Resolved::Missing => {
                            self.not_given(col, &bound);
                            positions.push(0);
                            output.push(placeholder(p.name()));
                            known.push(false);
                        }
                    }
                }
                let node = BoundNode::Project {
                    columns: positions,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Sort { keys, input } => {
                let bound = self.op(input);
                let keys = self.keys(keys, &bound, &o.at);
                let (output, known) = (bound.op.output.clone(), bound.known);
                let node = BoundNode::Sort {
                    keys,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Limit { limit, input } => {
                let bound = self.op(input);
                for (r, member) in [(&limit.count, "count"), (&limit.offset, "offset")] {
                    if let Some(r) = r {
                        self.check_u64(r, &o.at, member);
                    }
                }
                let (output, known) = (bound.op.output.clone(), bound.known);
                let node = BoundNode::Limit {
                    count: limit.count.as_ref().map(|r| r.index),
                    offset: limit.offset.as_ref().map(|r| r.index),
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Aggregate { aggregates, input } => {
                let bound = self.op(input);
                let mut out = Vec::with_capacity(aggregates.len());
                let mut output = Vec::with_capacity(aggregates.len());
                let mut known = Vec::with_capacity(aggregates.len());
                for (i, a) in aggregates.iter().enumerate() {
                    let (col, input_kind, is_known) = match &a.col {
                        None => (None, None, true),
                        Some(operand) => match resolve(&bound, &operand.col.name) {
                            Resolved::Known(at) => {
                                let col = &operand.col;
                                let place = Place::new(o.at.path.clone(), col.at.order);
                                let column = &bound.op.output[at];
                                let Some(kind) = operand_kind(
                                    &mut self.types,
                                    operand,
                                    &col.name,
                                    &column.kind,
                                    &place,
                                    self.params,
                                    self.prefix,
                                ) else {
                                    output.push(placeholder(&a.name));
                                    known.push(false);
                                    out.push(BoundAggregate {
                                        func: a.func,
                                        col: Some(0),
                                        path: format!("{}{}", self.prefix, a.at.path).into(),
                                        name: a.name.clone(),
                                    });
                                    continue;
                                };
                                let earlier = (aggregates[..i].iter())
                                    .filter(|b| b.func == a.func)
                                    .filter_map(|b| b.col.as_ref());
                                let what = format!("aggregate {}", a.func.name());
                                repeated_distance(
                                    &mut self.types,
                                    operand,
                                    earlier,
                                    &what,
                                    self.prefix,
                                );
                                if !admits(a.func, &kind.ty) {
                                    self.mismatch(
                                        &Place::new(o.at.path.clone(), col.at.order),
                                        format!("a column that {} admits", a.func.name()),
                                        format!("a {} column", kind.ty),
                                        format!(
                                            "{} does not admit column {} of type {}",
                                            a.func.name(),
                                            col.name,
                                            kind.ty
                                        ),
                                    );
                                }
                                (
                                    Some(self.place(&bound, at, operand, false)),
                                    Some(kind),
                                    true,
                                )
                            }
                            Resolved::Unknown(at) => (Some(at), None, false),
                            Resolved::Missing => {
                                self.not_given(&operand.col, &bound);
                                (Some(0), None, false)
                            }
                        },
                    };
                    let ty = aggregate_type(a.func, input_kind.map(|k| k.ty));
                    output.push(OutColumn {
                        name: a.name.clone(),
                        kind: ColumnKind {
                            ty,
                            collation: input_kind.map(|k| k.collation).unwrap_or_default(),
                        },
                        nullable: a.func != AggregateFn::Count,
                        table: None,
                    });
                    known.push(is_known || a.func == AggregateFn::Count);
                    out.push(BoundAggregate {
                        func: a.func,
                        col,
                        path: format!("{}{}", self.prefix, a.at.path).into(),
                        name: a.name.clone(),
                    });
                }
                let node = BoundNode::Aggregate {
                    aggregates: out,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::TopK {
                keys,
                k,
                offset,
                input,
            } => {
                let bound = self.op(input);
                let keys = self.keys(keys, &bound, &o.at);
                self.check_u64(k, &o.at, "k");
                if let Some(offset) = offset {
                    self.check_u64(offset, &o.at, "offset");
                }
                let key = self.key_of(&bound, input);
                let cols = keys.iter().map(|k| k.col);
                let taken = top_k_output(&self.extractions, &bound.op.output, cols, &key);
                // A key that did not resolve has position 0 and its error noted; over an input with no
                // columns that position does not exist, so it is skipped instead of indexed.
                let output = taken
                    .iter()
                    .filter_map(|&at| bound.op.output.get(at).cloned())
                    .collect();
                let known = taken
                    .iter()
                    .filter_map(|&at| bound.known.get(at).copied())
                    .collect();
                let node = BoundNode::TopK {
                    keys,
                    k: k.index,
                    offset: offset.as_ref().map(|r| r.index),
                    key,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::Nearest {
                col,
                k,
                index,
                input,
            } => {
                let bound = self.op(input);
                let name = &col.col.name;
                let at = Place::new(o.at.path.clone(), col.col.at.order);
                let (position, distance) = match resolve(&bound, name) {
                    Resolved::Known(c) => {
                        let column = &bound.op.output[c];
                        operand_kind(
                            &mut self.types,
                            col,
                            name,
                            &column.kind,
                            &at,
                            self.params,
                            self.prefix,
                        );
                        (c, self.place(&bound, c, col, true))
                    }
                    Resolved::Unknown(c) => (c, c),
                    Resolved::Missing => {
                        self.not_given(&col.col, &bound);
                        (0, 0)
                    }
                };
                if col.distance.is_none() {
                    self.mismatch(
                        &at,
                        "a distance operand".to_owned(),
                        "a column without distance".to_owned(),
                        format!("the col of a nearest is a distance, not the column {name}"),
                    );
                }
                // At its `k`, the member (*Códigos de 17.4*), not at the node as a `k` of `top_k`.
                self.check_u64(k, &k.at, "k");
                let index = index
                    .as_ref()
                    .and_then(|index| self.vector_index(index, col));
                let key = self.key_of(&bound, input);
                // The vector column, which the operators above read as an owned copy (VQ5), then the key's columns.
                let mut output = Vec::with_capacity(key.len() + 1);
                let mut known = Vec::with_capacity(key.len() + 1);
                for &at in std::iter::once(&position).chain(&key) {
                    if let Some(column) = bound.op.output.get(at) {
                        output.push(column.clone());
                        known.push(bound.known[at]);
                    }
                }
                let copy = match bound.op.output.get(position) {
                    Some(OutColumn {
                        kind: ColumnKind { ty, .. },
                        table: Some(table),
                        ..
                    }) => number_copy(&mut self.extractions, *table, *ty),
                    // A column that is not the table's failed its type check, and the copy is never read.
                    _ => 0,
                };
                let node = BoundNode::Nearest {
                    col: position,
                    distance,
                    copy,
                    k: k.index,
                    key,
                    index,
                    input: Box::new(bound.op),
                };
                (node, output, known)
            }
            Op::KeyUnion { inputs } | Op::KeyIntersect { inputs } => {
                let mut bound_inputs = Vec::with_capacity(inputs.len());
                let mut keys = Vec::with_capacity(inputs.len());
                for input in inputs {
                    let bound = self.op(input);
                    keys.push(self.key_of(&bound, input));
                    bound_inputs.push(bound.op);
                }
                let output: Vec<OutColumn> =
                    self.key.iter().map(|&at| self.table_column(at)).collect();
                let known = vec![true; output.len()];
                let node = if matches!(o.op, Op::KeyUnion { .. }) {
                    BoundNode::KeyUnion {
                        keys,
                        inputs: bound_inputs,
                    }
                } else {
                    BoundNode::KeyIntersect {
                        keys,
                        inputs: bound_inputs,
                    }
                };
                (node, output, known)
            }
        };
        Bound {
            op: BoundOp { path, node, output },
            known,
        }
    }

    /// `refs` has exactly the columns of PE2: an `invalid_refs` of the binding phase, since only the catalog says which
    /// are the primary key's and those of the keys of the indexes.
    fn check_columns(&mut self, refs: &TableRef) {
        for &k in &self.key {
            self.read.insert(self.columns[k].name.clone());
        }
        let pinned: BTreeSet<&str> = refs.columns.iter().map(|p| p.name.as_str()).collect();
        let needed: BTreeSet<&str> = self.read.iter().map(String::as_str).collect();
        if pinned == needed {
            return;
        }
        let list = |set: &BTreeSet<&str>| {
            let mut names: Vec<&str> = set.iter().copied().collect();
            names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            names.join(", ")
        };
        let (expected, found) = (list(&needed), list(&pinned));
        let prefix = self.prefix;
        let at = Place::new(format!("{}/columns", refs.at.path), refs.at.order);
        self.binding.note(at.order, || {
            invalid(
                DocumentCode::InvalidRefs,
                &at,
                prefix,
                format!(
                    "exactly the columns the plan reads, those of the primary key and those of the keys of its indexes: {expected}"
                ),
                found,
                "refs does not have exactly the columns of the plan".to_owned(),
            )
        });
    }
}
