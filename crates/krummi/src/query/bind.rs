//! The binding and type phases of a query (CU5, CU8–CU13 and CU19 of the single-table queries PRD): its column names
//! resolved against the schema that a transaction sees, the identities of a `bind` checked, and the types of its
//! parameters, comparisons, sort keys and aggregates checked; then the predicate normalized (CU7) and compiled with the
//! columns' positions.

use krummi_pager::{Detail, DocumentCode, QueryError};

use crate::table::value::ColumnType;
use crate::table::{Collation, Nulls, TableSchema};
use crate::{Error, Result};

use super::compare::{ColumnKind, matches};
use super::exec::Arg;
use super::extract::{
    DISTANCE_KIND, DistanceOf, Extraction, kind_of, number, number_copy, number_distance,
};
use super::model::{
    AggregateFn, Chain, CmpOp, ColumnRef, Distance, Expr, NodePaths, Operand, Output, Param,
    ParamRef, ParamType, Place, Quantifier, Query, ScalarType, TextOp,
};
use super::nearest::ThroughIndex;
use super::normalize::normalize;
use super::text::valid_pattern;
use crate::table::VectorMetric;
use crate::table::json::JsonStep;
use crate::table::value::{Value, VectorElement, VectorType, is_zero_vector};

/// A column of a bound query's table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoundColumn {
    pub name: String,
    pub id: u64,
    pub kind: ColumnKind,
    pub nullable: bool,
}

/// A compiled predicate: normalized, with the columns by their positions in the schema.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pred {
    Cmp {
        op: CmpOp,
        col: usize,
        param: usize,
    },
    /// An `in`, with its own slot among the execution's lists (each normalized for its column, CU7) and the path of
    /// its expression for the error of its list's budget.
    In {
        col: usize,
        param: usize,
        list: usize,
        path: Box<str>,
    },
    /// A `prefix` or a `like` (TJ2, TJ3), or the `like_prefix` of a plan's interval (TJ14): the column's own collation
    /// compares them.
    Text {
        op: TextTest,
        col: usize,
        param: usize,
    },
    IsNull {
        col: usize,
    },
    /// An `exists` (TJ7): whether `path` is there in the JSON value at `col`, a column or an element.
    Exists {
        col: usize,
        path: Box<[JsonStep]>,
    },
    /// An `any` or an `all` (TJ11): `condition` over each element of the array at `array`.
    Quantified {
        quantifier: Quantifier,
        array: usize,
        condition: Box<Pred>,
    },
    Not(Box<Pred>),
    And(Vec<Pred>),
    Or(Vec<Pred>),
}

/// What a [`Pred::Text`] tests: a text operation of the queries, or that the value starts with the literal part of a
/// pattern, as a `like_prefix` interval of a plan bounds it (TJ14 of the text and JSON conditions PRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextTest {
    Prefix,
    Like,
    LikePrefix,
}

impl From<TextOp> for TextTest {
    fn from(op: TextOp) -> TextTest {
        match op {
            TextOp::Prefix => TextTest::Prefix,
            TextOp::Like => TextTest::Like,
        }
    }
}

/// A sort key of a bound query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoundKey {
    pub col: usize,
    pub desc: bool,
    pub nulls: Nulls,
}

/// An aggregate of a bound query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundAggregate {
    pub func: AggregateFn,
    pub col: Option<usize>,
    /// Its entry of `aggregates`, for the error of an overflowing sum.
    pub path: Box<str>,
    pub name: String,
}

/// What a bound query gives.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoundOutput {
    Rows {
        sort: Vec<BoundKey>,
        count: Option<usize>,
        offset: Option<usize>,
        /// The positions of the result's columns, shared by the executions' cursors.
        project: std::sync::Arc<[usize]>,
        /// For a `nearest` (VQ5), the position of the distance its search computes, its first sort key: a row whose
        /// distance is null never passes.
        nearest: Option<usize>,
        /// For a `nearest` that permits the approximate path, the vector index of its column with its metric that its
        /// search goes through (VQ6).
        through: Option<ThroughIndex>,
    },
    Aggregate(Vec<BoundAggregate>),
}

/// A column of a query's result (CU9): its name, its type, whether it may be null and, for text, its collation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultColumn {
    pub name: String,
    pub ty: ColumnType,
    pub nullable: bool,
    pub collation: Option<Collation>,
}

/// A query bound to a schema.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bound {
    pub table_id: u64,
    pub schema_state: u64,
    pub index_state: u64,
    pub columns: Vec<BoundColumn>,
    /// The comparison kinds of the columns, in schema order, then those of its extractions, shared by the executions.
    pub kinds: std::sync::Arc<[ColumnKind]>,
    /// Its extractions (TJ6), which its rows hold past the table's columns ([`extract`](super::extract)).
    pub extractions: std::sync::Arc<[Extraction]>,
    pub predicate: Option<Pred>,
    /// How many `in` expressions the predicate has: each has its slot of lists.
    pub lists: usize,
    pub output: BoundOutput,
    pub params: Vec<ParamType>,
    pub result: std::sync::Arc<[ResultColumn]>,
    /// The columns the query uses, by their names' bytes, with their identities: the `bind` of the query.
    pub used: Vec<(String, u64)>,
    pub paths: NodePaths,
    /// The scan's path of `paths`, shared by the executions, which name it in their errors.
    pub scan_path: std::sync::Arc<str>,
}

/// A value of an execution that its admission checks before its budgets, in the order of the document (CU14, PE8,
/// TJ18), with the path of its error.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ValueCheck {
    /// A `count`, `offset` or `k`, which cannot be null; `message` says which.
    NotNull {
        param: usize,
        path: Box<str>,
        message: &'static str,
    },
    /// The pattern of a `like`, which must be valid (TJ3).
    Pattern { param: usize, path: Box<str> },
    /// The `k` of a `nearest`, which cannot be null nor greater than [`MAX_NEAREST_K`] (VQ5, VQ13); `path` is that of
    /// the `nearest`.
    NearestK { param: usize, path: Box<str> },
    /// The query vector of a distance with the cosine metric, of type `vector`, which cannot be zero (VQ13); `path` is
    /// that of the object whose operand the distance is.
    NonZero {
        param: usize,
        vector: VectorType,
        path: Box<str>,
    },
}

/// What `expected` says of a zero query vector of a cosine distance (VQ13).
const NON_ZERO: &str = "un vector no cero (N4)";

/// The greatest `k` of a `nearest` (VQ5): the ceiling of CS8, the most neighbours a search of 7.6 returns.
pub(crate) const MAX_NEAREST_K: u64 = crate::table::nearest::MAX_K as u64;

/// What `expected` says of an invalid `like` pattern (TJ18).
const VALID_PATTERN: &str = "\\ followed by %, _ or \\";

/// The checks of the patterns of the `like` expressions of `predicate`, each with its place in the reading order, its
/// path with `prefix` before it.
pub(crate) fn pattern_checks(predicate: &Expr, prefix: &str, out: &mut Vec<(u32, ValueCheck)>) {
    for leaf in leaves(predicate) {
        if let Expr::Text {
            op: TextOp::Like,
            value,
            at,
            ..
        } = leaf
        {
            let path = format!("{prefix}{}", at.path).into();
            out.push((
                at.order,
                ValueCheck::Pattern {
                    param: value.index,
                    path,
                },
            ));
        }
    }
}

/// Fails with invalid value the first of `checks` whose value in `values`, every one set, is not admitted: a null
/// `count`, `offset` or `k`, an invalid pattern, or a zero query vector of a cosine distance (CU14, PE8, TJ18, VQ13).
pub(crate) fn check_values(checks: &[ValueCheck], values: &[Option<Arg>]) -> Result<()> {
    for check in checks {
        match check {
            ValueCheck::NotNull {
                param,
                path,
                message,
            } => {
                if matches!(values[*param], Some(Arg::Scalar(Value::Null))) {
                    return Err(
                        QueryError::new(krummi_pager::ErrorKind::InvalidValue, *message)
                            .at(path.to_string())
                            .found(Detail::Null)
                            .into(),
                    );
                }
            }
            ValueCheck::Pattern { param, path } => {
                if let Some(Arg::Scalar(Value::String(pattern))) = &values[*param]
                    && !valid_pattern(pattern)
                {
                    return Err(QueryError::new(
                        krummi_pager::ErrorKind::InvalidValue,
                        format!(
                            "the like pattern {pattern:?} has a \\ that is not followed by %, _ or \\"
                        ),
                    )
                    .at(path.to_string())
                    .expected(Detail::text(VALID_PATTERN))
                    .found(Detail::text(pattern.as_ref()))
                    .into());
                }
            }
            ValueCheck::NearestK { param, path } => {
                let found = match &values[*param] {
                    Some(Arg::Scalar(Value::Null)) => Detail::Null,
                    Some(Arg::Scalar(Value::U64(k))) if *k > MAX_NEAREST_K => {
                        Detail::Json(k.to_string().into())
                    }
                    _ => continue,
                };
                // What `expected` says (VQ13): «de 0 a 10000», from the ceiling itself.
                return Err(QueryError::new(
                    krummi_pager::ErrorKind::InvalidValue,
                    format!("the k of a nearest is null or greater than {MAX_NEAREST_K}"),
                )
                .at(path.to_string())
                .expected(Detail::text(format!("de 0 a {MAX_NEAREST_K}")))
                .found(found)
                .into());
            }
            ValueCheck::NonZero {
                param,
                vector,
                path,
            } => {
                if let Some(Arg::Scalar(Value::Vector(bytes))) = &values[*param]
                    && is_zero_vector(vector, bytes)
                {
                    return Err(QueryError::new(
                        krummi_pager::ErrorKind::InvalidValue,
                        "the query vector of a distance with the cosine metric is zero",
                    )
                    .at(path.to_string())
                    .expected(Detail::text(NON_ZERO))
                    .found(Detail::Json(zero_vector_text(vector, bytes).into()))
                    .into());
                }
            }
        }
    }
    Ok(())
}

/// A zero vector of `vector`, `bytes`, in the form of VQ2, for `found`: its elements, all zero (`0.0` for `f32` and
/// `f16`, `0` for `bit`); an `i8` one as `{"scale", "elements"}`, its scale written as the shortest number that reads
/// back as the same `f32`.
fn zero_vector_text(vector: &VectorType, bytes: &[u8]) -> String {
    let dim = usize::from(vector.dimension);
    let list = |items: Vec<String>| format!("[{}]", items.join(","));
    match vector.element {
        VectorElement::F32 | VectorElement::F16 => list(vec!["0.0".to_owned(); dim]),
        VectorElement::Bit => list(vec!["0".to_owned(); dim]),
        VectorElement::I8 => {
            let (elements, scale) = bytes.split_at(dim.min(bytes.len()));
            let scale = (scale.as_chunks::<4>().0.first()).map_or(0.0, |s| f32::from_le_bytes(*s));
            let elements = elements.iter().map(|b| (*b as i8).to_string()).collect();
            format!(r#"{{"scale":{scale:?},"elements":{}}}"#, list(elements))
        }
    }
}

/// An invalid document error of `code` at `at`.
pub(crate) fn invalid(
    code: DocumentCode,
    at: &Place,
    prefix: &str,
    expected: impl Into<Box<str>>,
    found: impl Into<Box<str>>,
    message: String,
) -> Error {
    QueryError::document(
        code,
        format!("{prefix}{}", at.path),
        Some(Detail::Text(expected.into())),
        Some(Detail::Text(found.into())),
        message,
    )
    .into()
}

/// The first failure of a phase, by the reading order of the value that fails.
#[derive(Default)]
pub(crate) struct First(Option<(u32, Error)>);

impl First {
    pub(crate) fn note(&mut self, order: u32, error: impl FnOnce() -> Error) {
        if self.0.as_ref().is_none_or(|(o, _)| order < *o) {
            self.0 = Some((order, error()));
        }
    }

    pub(crate) fn result(self) -> Result<()> {
        match self.0 {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }
}

/// Every operand of a chain, in no particular order.
pub(crate) fn operands(chain: &Chain) -> Vec<&Operand> {
    let mut out: Vec<&Operand> = Vec::new();
    if let Some(filter) = &chain.filter {
        out.extend(
            leaves(&filter.predicate)
                .into_iter()
                .filter_map(Expr::operand),
        );
    }
    match &chain.output {
        Output::Rows {
            sort,
            project,
            nearest,
            ..
        } => {
            out.extend(sort.iter().flatten().map(|key| &key.col));
            out.extend(project.iter().flatten().map(|p| &p.col));
            out.extend(nearest.iter().map(|n| &n.col));
        }
        Output::Aggregate(aggregates) => {
            out.extend(aggregates.iter().filter_map(|a| a.col.as_ref()))
        }
    }
    out
}

/// The identity of a table or column in a document: 16 lowercase hexadecimal digits.
pub(crate) fn identity(id: u64) -> String {
    format!("{id:016x}")
}

/// Checks the `bind` of `query` against `schema` (CU13): the table's identity, then each column's, in the order of
/// their names; a name that no longer resolves, or resolves to another identity, fails with different schema.
pub(crate) fn check_bind(
    table: &str,
    pinned_table: u64,
    columns: &[(String, u64)],
    schema: Option<&TableSchema>,
) -> Result<()> {
    let different = |what: String, expected: u64, found: Option<u64>| -> Error {
        QueryError::new(
            krummi_pager::ErrorKind::DifferentSchema,
            format!(
                "{what} has identity {} instead of {}",
                found.map_or_else(|| "none".to_owned(), identity),
                identity(expected)
            ),
        )
        .expected(Detail::text(identity(expected)))
        .found(found.map_or(Detail::Null, |id| Detail::text(identity(id))))
        .into()
    };
    let Some(schema) = schema else {
        return Err(different(format!("table {table:?}"), pinned_table, None));
    };
    if schema.table_id() != pinned_table {
        return Err(different(
            format!("table {table:?}"),
            pinned_table,
            Some(schema.table_id()),
        ));
    }
    for (name, id) in columns {
        let found = schema.column(name).map(|c| c.id);
        if found != Some(*id) {
            return Err(different(
                format!("column {name:?} of table {table:?}"),
                *id,
                found,
            ));
        }
    }
    Ok(())
}

/// Binds `query` to `schema`, the schema of its table as the transaction sees it; `prefix` goes before every path
/// (`/statement` in an execution document). A query with a `bind` has its identities checked first.
pub(crate) fn bind(query: &Query, schema: &TableSchema, prefix: &str) -> Result<Bound> {
    if let Some(pinned) = &query.bind {
        check_bind(&query.table, pinned.table, &pinned.columns, Some(schema))?;
    }
    let refs: Vec<&ColumnRef> = (operands(&query.chain).into_iter())
        .filter(|o| !o.elem)
        .map(|o| &o.col)
        .collect();
    // The binding phase: every name resolves (CU13).
    let mut first = First(None);
    for col in &refs {
        if schema.column(&col.name).is_none() {
            first.note(col.at.order, || {
                invalid(
                    DocumentCode::UnknownColumn,
                    &col.at,
                    prefix,
                    format!("a column of table {}", query.table),
                    col.name.as_str(),
                    format!("unknown column {} in table {}", col.name, query.table),
                )
            });
        }
    }
    first.result()?;
    let position = |col: &ColumnRef| {
        schema
            .columns()
            .iter()
            .position(|c| c.name == col.name)
            .expect("a resolved column")
    };
    let position = &position;
    let columns = bound_columns(schema);
    let paths = query.chain.paths();
    check_types(query, &columns, &position, prefix, &paths)?;
    let mut used: Vec<(String, u64)> = refs
        .iter()
        .map(|col| (col.name.clone(), columns[position(col)].id))
        .collect();
    // Rows without `project` return every column: each is used, and its identity pinned (CS5).
    if matches!(query.chain.output, Output::Rows { project: None, .. }) {
        used.extend(columns.iter().map(|c| (c.name.clone(), c.id)));
    }
    used.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    used.dedup();
    let mut lists = 0;
    // Each extraction, and each distance, at its number past the table's columns (TJ6, VQ3); a sort key's distance as
    // the key it compares (`key`).
    let width = columns.len();
    let mut extractions = Vec::new();
    let mut place = |operand: &Operand, key: bool| {
        let path = operand.path.as_deref().unwrap_or_default();
        if operand.elem {
            return width + number(&mut extractions, 0, path, operand.read, true);
        }
        let col = position(&operand.col);
        if let Some(d) = &operand.distance {
            let ColumnType::Vector(vector) = columns[col].kind.ty else {
                unreachable!("the type phase checked that a distance is of a vector column")
            };
            let distance = distance_of(d, vector, key || d.key);
            return width + number_distance(&mut extractions, col, distance);
        }
        match operand.is_extraction() {
            false => col,
            true => width + number(&mut extractions, col, path, operand.read, false),
        }
    };
    let predicate = query.chain.filter.as_ref().map(|f| {
        let mut position = |o: &Operand| place(o, false);
        compile(&normalize(&f.predicate), &mut position, prefix, &mut lists)
    });
    // The primary key's positions, which break the ties of a `nearest` (VQ5).
    let key: Vec<usize> = (schema.primary_key().into_iter())
        .filter_map(|name| columns.iter().position(|c| c.name == name))
        .collect();
    let (mut output, result) = bind_output(query, &columns, &key, &mut place, prefix);
    if let (
        BoundOutput::Rows {
            through, project, ..
        },
        Output::Rows {
            nearest: Some(n), ..
        },
    ) = (&mut output, &query.chain.output)
    {
        *through = through_index(schema, &columns, n);
        // The vector column a `nearest` gives is an owned copy, never borrowed from the store's pages, though it did
        // not spill (*Salida* of the vectors in queries PRD); the other columns of its rows still borrow them.
        let col = position(&n.col.col);
        if project.contains(&col) {
            let copy = width + number_copy(&mut extractions, col, columns[col].kind.ty);
            *project = (project.iter())
                .map(|&at| if at == col { copy } else { at })
                .collect();
        }
    }
    let kinds = (columns.iter().map(|c| c.kind))
        .chain(extractions.iter().map(Extraction::kind))
        .collect();
    let paths = prefixed(paths, prefix);
    Ok(Bound {
        kinds,
        extractions: extractions.into(),
        table_id: schema.table_id(),
        schema_state: schema.schema_state(),
        index_state: schema.index_state(),
        columns,
        predicate,
        lists,
        output,
        params: query.params.iter().map(|p| p.ty).collect(),
        result: result.into(),
        used,
        scan_path: paths.scan.as_str().into(),
        paths,
    })
}

/// The vector index that the query's `nearest` `n` goes through (VQ6): with `"approximate": true`, the vector index of
/// its column with its metric (VI1 admits one); none without the permission, or when the table has no such index, and
/// the search is exact.
pub(crate) fn nearest_index<'s>(
    schema: &'s TableSchema,
    n: &crate::query::model::Nearest,
) -> Option<&'s crate::table::SchemaVectorIndex> {
    let metric = n.col.distance.as_ref().filter(|_| n.approximate)?.metric;
    let column = schema.column(&n.col.col.name)?.id;
    (schema.vector_indexes().iter()).find(|v| v.column.id == column && v.metric == metric)
}

/// What the search of the query's `nearest` `n` reads to go through [its vector index](nearest_index).
fn through_index(
    schema: &TableSchema,
    columns: &[BoundColumn],
    n: &crate::query::model::Nearest,
) -> Option<ThroughIndex> {
    let index = nearest_index(schema, n)?;
    let column = columns.iter().position(|c| c.id == index.column.id)?;
    Some(ThroughIndex {
        index: index.name.as_str().into(),
        column,
        primary: (super::plan::key_columns(columns, schema, None).into_iter())
            .map(|(at, key)| (at, at, key))
            .collect(),
        width: columns.len(),
    })
}

/// The distance of an extraction for `distance`, of a vector column of type `vector`; with `key`, of a sort key, which
/// orders by the key the kernels compare: the square of the Euclidean distance with `l2`, the distance itself with the
/// other metrics (VQ4).
pub(crate) fn distance_of(distance: &Distance, vector: VectorType, key: bool) -> DistanceOf {
    DistanceOf {
        metric: distance.metric,
        param: distance.to.index,
        vector,
        key: key && distance.metric == VectorMetric::L2,
    }
}

/// The checks of the zero query vectors of the cosine distances of `operands` (VQ13), each with its place in the
/// reading order and the path of the object that holds its operand, with `prefix` before it; `params` are the
/// declarations, whose types the type phase checked.
pub(crate) fn distance_checks<'q>(
    operands: impl Iterator<Item = &'q Operand>,
    params: &[Param],
    prefix: &str,
    out: &mut Vec<(u32, ValueCheck)>,
) {
    for d in operands.filter_map(|o| o.distance.as_ref()) {
        if let (VectorMetric::Cosine, Some(ParamType::Vector(vector))) =
            (d.metric, params.get(d.to.index).map(|p| p.ty))
        {
            let path = format!("{prefix}{}", d.holder.path).into();
            out.push((
                d.holder.order,
                ValueCheck::NonZero {
                    param: d.to.index,
                    vector,
                    path,
                },
            ));
        }
    }
}

/// The values the admission of an execution of `query` checks, in the order of the document: its `count` and `offset`,
/// its patterns and the query vectors of its cosine distances (CU14, TJ18, VQ13), with `prefix` before their paths.
pub(crate) fn value_checks(query: &Query, prefix: &str) -> Vec<ValueCheck> {
    let paths = query.chain.paths();
    let mut out = Vec::new();
    if let Output::Rows {
        limit: Some(limit), ..
    } = &query.chain.output
    {
        for r in [&limit.count, &limit.offset].into_iter().flatten() {
            let check = ValueCheck::NotNull {
                param: r.index,
                path: format!("{prefix}{}", paths.limit.clone().unwrap_or_default()).into(),
                message: "count and offset cannot be null",
            };
            out.push((r.at.order, check));
        }
    }
    if let Output::Rows {
        nearest: Some(n), ..
    } = &query.chain.output
    {
        let check = ValueCheck::NearestK {
            param: n.k.index,
            path: format!("{prefix}{}", paths.nearest.clone().unwrap_or_default()).into(),
        };
        out.push((n.k.at.order, check));
    }
    if let Some(filter) = &query.chain.filter {
        pattern_checks(&filter.predicate, prefix, &mut out);
    }
    distance_checks(
        operands(&query.chain).into_iter(),
        &query.params,
        prefix,
        &mut out,
    );
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, check)| check).collect()
}

/// The columns of `schema`, in schema order, as a bound query or plan has them.
pub(crate) fn bound_columns(schema: &TableSchema) -> Vec<BoundColumn> {
    schema
        .columns()
        .iter()
        .map(|c| BoundColumn {
            name: c.name.clone(),
            id: c.id,
            kind: ColumnKind::of(c),
            nullable: c.nullable,
        })
        .collect()
}

fn prefixed(paths: NodePaths, prefix: &str) -> NodePaths {
    let p = |s: String| format!("{prefix}{s}");
    NodePaths {
        scan: p(paths.scan),
        filter: paths.filter.map(p),
        aggregate: paths.aggregate.map(p),
        sort: paths.sort.map(p),
        limit: paths.limit.map(p),
        project: paths.project.map(p),
        nearest: paths.nearest.map(p),
    }
}

/// The parameter a reference names; the structure phase checked that it exists.
fn param<'q>(params: &'q [Param], r: &ParamRef) -> &'q Param {
    &params[r.index]
}

/// The leaves of a predicate and its quantifiers, each before the leaves of its `where`, in the order of the document.
pub(crate) fn leaves(predicate: &Expr) -> Vec<&Expr> {
    fn walk<'q>(e: &'q Expr, out: &mut Vec<&'q Expr>) {
        match e {
            Expr::And { args, .. } | Expr::Or { args, .. } => {
                args.iter().for_each(|a| walk(a, out))
            }
            Expr::Not { arg, .. } => walk(arg, out),
            Expr::Quantified { condition, .. } => {
                out.push(e);
                walk(condition, out);
            }
            leaf => out.push(leaf),
        }
    }
    let mut out = Vec::new();
    walk(predicate, &mut out);
    out
}

/// The kind of the values of `operand`, an operand at `at` over the column `name` of `kind`, with the declarations
/// `params`; or `None` after noting in `first` its type error: a path or a read on a column that is not JSON (TJ5,
/// TJ18), or a distance's ([`distance_kind`]).
pub(crate) fn operand_kind(
    first: &mut First,
    operand: &Operand,
    name: &str,
    kind: &ColumnKind,
    at: &Place,
    params: &[Param],
    prefix: &str,
) -> Option<ColumnKind> {
    if let Some(distance) = &operand.distance {
        return distance_kind(first, operand, distance, name, kind, params, prefix);
    }
    if !operand.is_extraction() {
        return Some(*kind);
    }
    if kind.ty != ColumnType::Json {
        let member = if operand.path.is_some() {
            "path"
        } else {
            "read"
        };
        first.note(at.order, || {
            invalid(
                DocumentCode::TypeMismatch,
                at,
                prefix,
                "a json column",
                format!("{member} on a {} column", kind.ty),
                format!(
                    "{member} on column {name} of type {}, which is not json",
                    kind.ty
                ),
            )
        });
        return None;
    }
    Some(kind_of(operand.read))
}

/// What `expected` says of a distance over an operand that is not a vector column (VQ13).
const DISTANCE_OPERAND: &str = "una columna vector sin path, read ni elem";

/// The kind of the values of the distance operand `operand`, `distance` over the column (or element) `name` of `kind`:
/// `f64`; or `None` after noting in `first` the first of its type errors (VQ3, VQ13), with the data of the codes of
/// 17.4: an operand with a `path`, a `read` or an `elem`, or over a column that is not a vector, at the object that
/// holds it; a metric the column does not admit (VI16), at `metric`; and a `to` that is not a vector parameter of the
/// column's element and dimension, at `to`.
fn distance_kind(
    first: &mut First,
    operand: &Operand,
    distance: &Distance,
    name: &str,
    kind: &ColumnKind,
    params: &[Param],
    prefix: &str,
) -> Option<ColumnKind> {
    // The steps of an element operand are its `elem`, not a `path`.
    let extra = [
        ("path", operand.path.is_some() && !operand.elem),
        ("read", operand.read.is_some()),
        ("elem", operand.elem),
    ]
    .into_iter()
    .find_map(|(member, there)| there.then_some(member));
    let holder = &distance.holder;
    let vector = match (kind.ty, extra) {
        (ColumnType::Vector(vector), None) => vector,
        (ty, extra) => {
            let found = extra.map_or_else(|| ty.to_string(), str::to_owned);
            first.note(holder.order, || {
                let message = match extra {
                    Some(member) => format!("a distance on {name} has a {member}"),
                    None => {
                        format!("a distance on column {name} of type {ty}, which is not a vector")
                    }
                };
                invalid(
                    DocumentCode::TypeMismatch,
                    holder,
                    prefix,
                    DISTANCE_OPERAND,
                    found,
                    message,
                )
            });
            return None;
        }
    };
    let metric = distance.metric;
    if !metric.fits(&vector) {
        first.note(distance.metric_at.order, || {
            invalid(
                DocumentCode::TypeMismatch,
                &distance.metric_at,
                prefix,
                admitted_metrics(&vector),
                metric.to_string(),
                format!(
                    "column {name} of type {} does not admit the metric {metric}",
                    kind.ty
                ),
            )
        });
        return None;
    }
    // The query vector's type: the column's element and dimension, cosine or not (VQ2).
    let wanted = ParamType::vector(vector.element, vector.dimension);
    let to = &distance.to;
    let ty = params.get(to.index).map(|p| p.ty);
    if ty != Some(wanted) {
        first.note(to.at.order, || {
            let found = ty.map_or_else(|| "no parameter".to_owned(), |ty| ty.descriptor());
            invalid(
                DocumentCode::TypeMismatch,
                &to.at,
                prefix,
                wanted.descriptor(),
                found,
                format!(
                    "the query vector of a distance on column {name} of type {} is not a {wanted} parameter",
                    kind.ty
                ),
            )
        });
        return None;
    }
    Some(DISTANCE_KIND)
}

/// The metrics a vector column of `vector` admits, as `expected` names them (VI16): `hamming` on `bit`, `cosine` on a
/// cosine column, `l2` and `dot` on the others.
fn admitted_metrics(vector: &VectorType) -> &'static str {
    [
        VectorMetric::L2,
        VectorMetric::Dot,
        VectorMetric::Cosine,
        VectorMetric::Hamming,
    ]
    .into_iter()
    .find(|m| m.fits(vector))
    .map_or("", |first| match first {
        VectorMetric::L2 => "l2 o dot",
        VectorMetric::Cosine => "cosine",
        _ => "hamming",
    })
}

/// Notes in `first` the type mismatch of the vector parameter at `r`, of type `ty`, where `expected` says what that
/// place asks for (VQ2): a vector parameter is only the `to` of a distance. Whether `ty` is a vector.
pub(crate) fn vector_outside(
    first: &mut First,
    r: &ParamRef,
    ty: ParamType,
    expected: impl FnOnce() -> String,
    prefix: &str,
) -> bool {
    if !matches!(ty, ParamType::Vector(_)) {
        return false;
    }
    first.note(r.at.order, || {
        invalid(
            DocumentCode::TypeMismatch,
            &r.at,
            prefix,
            expected(),
            ty.descriptor(),
            format!(
                "the vector parameter {} is used outside the to of a distance",
                r.index
            ),
        )
    });
    true
}

/// Notes in `first` the type error of the leaf `leaf` on the column `name` of `kind` (CU5, CU8, TJ8, TJ18): an
/// operand with a path or a read on a column that is not JSON, an `exists` with a read, a parameter that does not match
/// the operand, or an operation that its type does not admit. `is_null` admits every operand, and a JSON operand admits
/// `eq` and `in` with `json` parameters. The error is built only when it is the first so far.
pub(crate) fn leaf_mismatch(
    first: &mut First,
    leaf: &Expr,
    name: &str,
    kind: &ColumnKind,
    params: &[Param],
    prefix: &str,
) {
    let Some(operand) = leaf.operand() else {
        return;
    };
    // A quantifier's array is of a JSON column or an element (TJ11, TJ18).
    if let Expr::Quantified { .. } = leaf {
        if kind.ty != ColumnType::Json {
            first.note(leaf.at().order, || {
                invalid(
                    DocumentCode::TypeMismatch,
                    leaf.at(),
                    prefix,
                    "a json column",
                    format!("{} on a {} column", leaf.op(), kind.ty),
                    format!(
                        "{} on column {name} of type {}, which is not json",
                        leaf.op(),
                        kind.ty
                    ),
                )
            });
        }
        return;
    }
    // `exists` looks for a path, which a distance never has (VQ4).
    if let (Expr::Exists { .. }, Some(_)) = (leaf, &operand.distance) {
        first.note(leaf.at().order, || {
            invalid(
                DocumentCode::TypeMismatch,
                leaf.at(),
                prefix,
                "an operation that a f64 admits",
                "exists",
                format!("exists on a distance on column {name}"),
            )
        });
        return;
    }
    let Some(kind) = operand_kind(first, operand, name, kind, leaf.at(), params, prefix) else {
        return;
    };
    let kind = &kind;
    let (value, list) = match leaf {
        Expr::Cmp { value, .. } => (value, false),
        Expr::In { values, .. } => (values, true),
        Expr::Text { op, value, .. } => {
            return text_mismatch(first, leaf, *op, value, name, kind, params, prefix);
        }
        Expr::Exists { col, .. } => {
            if col.read.is_some() {
                first.note(leaf.at().order, || {
                    invalid(
                        DocumentCode::TypeMismatch,
                        leaf.at(),
                        prefix,
                        "exists without read",
                        "exists with read",
                        format!("exists on column {name} has a read"),
                    )
                });
            }
            return;
        }
        _ => return,
    };
    let ty = param(params, value).ty;
    let json = kind.ty == ColumnType::Json;
    let admitted = if json {
        matches!(leaf, Expr::Cmp { op: CmpOp::Eq, .. } | Expr::In { .. })
    } else {
        kind.ty.is_orderable()
    };
    let ok = admitted
        && match (ty, list) {
            (ParamType::Scalar(s), false) | (ParamType::List(s), true) => matches(s, &kind.ty),
            _ => false,
        };
    if ok {
        return;
    }
    let expected = || {
        if json && !admitted {
            "eq, in or is_null on a json value".to_owned()
        } else if admitted {
            format!(
                "a {}parameter that matches a {} column",
                if list { "list " } else { "" },
                kind.ty
            )
        } else {
            format!("is_null on a {} column", kind.ty)
        }
    };
    if vector_outside(first, value, ty, expected, prefix) {
        return;
    }
    first.note(leaf.at().order, || {
        let expected = expected();
        invalid(
            DocumentCode::TypeMismatch,
            leaf.at(),
            prefix,
            expected,
            format!("{} with a {ty} parameter", leaf.op()),
            format!(
                "{} on column {name} of type {} with a parameter of type {ty}",
                leaf.op(),
                kind.ty
            ),
        )
    });
}

/// Notes in `first` the type error of the `prefix` or `like` `leaf` on the column `name` of `kind`: `prefix` takes a
/// `string` or `bytes` column and `like` a `string` one, each with a parameter of the column's type (TJ2, TJ3, TJ18).
#[allow(clippy::too_many_arguments)]
fn text_mismatch(
    first: &mut First,
    leaf: &Expr,
    op: TextOp,
    value: &ParamRef,
    name: &str,
    kind: &ColumnKind,
    params: &[Param],
    prefix: &str,
) {
    let like = op == TextOp::Like;
    let ty = param(params, value).ty;
    let Some((expected, found, message)) = text_types(op.name(), like, name, &kind.ty, ty) else {
        return;
    };
    if text_admits(like, &kind.ty) && vector_outside(first, value, ty, || expected.clone(), prefix)
    {
        return;
    }
    first.note(leaf.at().order, || {
        invalid(
            DocumentCode::TypeMismatch,
            leaf.at(),
            prefix,
            expected,
            found,
            message,
        )
    });
}

/// The `expected`, `found` and message of the type mismatch of the text operation `op` on the column `name` of type
/// `column` with a parameter of type `ty` (TJ18): a pattern (`like`) takes a `string` column, a prefix a `string` or
/// `bytes` column, and both a parameter of the column's type; `None` when they match.
pub(crate) fn text_types(
    op: &str,
    like: bool,
    name: &str,
    column: &ColumnType,
    ty: ParamType,
) -> Option<(String, String, String)> {
    let admitted = text_admits(like, column);
    let columns = if like {
        "a string column"
    } else {
        "a string or bytes column"
    };
    if !admitted {
        Some((
            columns.to_owned(),
            format!("{op} on a {column} column"),
            format!("{op} does not take column {name} of type {column}"),
        ))
    } else if matches!(ty, ParamType::Scalar(s) if matches(s, column)) {
        None
    } else {
        Some((
            format!("a parameter that matches a {column} column"),
            format!("{op} with a {ty} parameter"),
            format!("{op} on column {name} of type {column} with a parameter of type {ty}"),
        ))
    }
}

/// Whether a pattern (`like`) or a prefix takes a column of type `column`: a pattern a `string` one, a prefix a
/// `string` or `bytes` one (TJ2, TJ3).
pub(crate) fn text_admits(like: bool, column: &ColumnType) -> bool {
    if like {
        *column == ColumnType::String
    } else {
        matches!(column, ColumnType::String | ColumnType::Bytes)
    }
}

/// Whether the aggregate `func` admits a column of `ty` (CU12).
pub(crate) fn admits(func: AggregateFn, ty: &ColumnType) -> bool {
    match func {
        AggregateFn::Count => true,
        AggregateFn::Min | AggregateFn::Max => ty.is_orderable(),
        AggregateFn::Sum | AggregateFn::Avg => summable(ty),
    }
}

/// The type phase (CU5, CU8, CU11, CU12): the first failure in reading order.
fn check_types(
    query: &Query,
    columns: &[BoundColumn],
    position: &dyn Fn(&ColumnRef) -> usize,
    prefix: &str,
    paths: &NodePaths,
) -> Result<()> {
    let mut first = First(None);
    let column = |col: &ColumnRef| &columns[position(col)];
    let mismatch = |at: &Place, expected: String, found: String, message: String| {
        invalid(
            DocumentCode::TypeMismatch,
            at,
            prefix,
            expected,
            found,
            message,
        )
    };
    for leaf in query.chain.filter.iter().flat_map(|f| leaves(&f.predicate)) {
        let operand = leaf.operand().expect("a leaf");
        let (name, kind) = match operand.elem {
            // An element operand starts from a JSON value, the element (TJ11).
            true => ("elem", kind_of(None)),
            false => {
                let c = column(&operand.col);
                (c.name.as_str(), c.kind)
            }
        };
        leaf_mismatch(&mut first, leaf, name, &kind, &query.params, prefix);
    }
    match &query.chain.output {
        Output::Rows {
            sort,
            limit,
            project,
            nearest,
        } => {
            if let Some(n) = nearest {
                let c = column(&n.col.col);
                let at = Place::new(
                    paths.nearest.clone().unwrap_or_default(),
                    n.col.col.at.order,
                );
                operand_kind(
                    &mut first,
                    &n.col,
                    &c.name,
                    &c.kind,
                    &at,
                    &query.params,
                    prefix,
                );
                u64_param(&mut first, &n.k, &n.k.at, &query.params, prefix, "k takes");
            }
            let sort_at = paths.sort.clone().unwrap_or_default();
            let keys = sort.as_deref().unwrap_or_default();
            for (i, key) in keys.iter().enumerate() {
                let c = column(&key.col.col);
                let at = Place::new(sort_at.as_str(), key.col.col.at.order);
                let Some(kind) = operand_kind(
                    &mut first,
                    &key.col,
                    &c.name,
                    &c.kind,
                    &at,
                    &query.params,
                    prefix,
                ) else {
                    continue;
                };
                let earlier = keys[..i].iter().map(|k| &k.col);
                repeated_distance(&mut first, &key.col, earlier, "sort key", prefix);
                if !kind.ty.is_orderable() {
                    first.note(at.order, || {
                        mismatch(
                            &at,
                            "a column with an order".to_owned(),
                            format!("a {} column", kind.ty),
                            format!("column {} of type {} has no order", c.name, kind.ty),
                        )
                    });
                }
            }
            let project_at = paths.project.clone().unwrap_or_default();
            for p in project.iter().flatten() {
                let c = column(&p.col.col);
                let at = Place::new(project_at.as_str(), p.col.col.at.order);
                operand_kind(
                    &mut first,
                    &p.col,
                    &c.name,
                    &c.kind,
                    &at,
                    &query.params,
                    prefix,
                );
            }
            if let Some(limit) = limit {
                let limit_at = paths.limit.clone().unwrap_or_default();
                for r in [&limit.count, &limit.offset].into_iter().flatten() {
                    let at = Place::new(limit_at.as_str(), r.at.order);
                    u64_param(
                        &mut first,
                        r,
                        &at,
                        &query.params,
                        prefix,
                        "count and offset take",
                    );
                }
            }
        }
        Output::Aggregate(aggregates) => {
            let node = paths.aggregate.clone().unwrap_or_default();
            for (i, a) in aggregates.iter().enumerate() {
                let Some(operand) = &a.col else { continue };
                let col = &operand.col;
                let c = column(col);
                let at = Place::new(node.as_str(), col.at.order);
                let Some(kind) = operand_kind(
                    &mut first,
                    operand,
                    &c.name,
                    &c.kind,
                    &at,
                    &query.params,
                    prefix,
                ) else {
                    continue;
                };
                let earlier = (aggregates[..i].iter())
                    .filter(|b| b.func == a.func)
                    .filter_map(|b| b.col.as_ref());
                let what = format!("aggregate {}", a.func.name());
                repeated_distance(&mut first, operand, earlier, &what, prefix);
                let ty = kind.ty;
                if !admits(a.func, &ty) {
                    first.note(col.at.order, || {
                        mismatch(
                            &Place::new(node.as_str(), col.at.order),
                            format!("a column that {} admits", a.func.name()),
                            format!("a {ty} column"),
                            format!(
                                "{} does not admit column {} of type {ty}",
                                a.func.name(),
                                c.name
                            ),
                        )
                    });
                }
            }
        }
    }
    first.result()
}

/// Notes in `first` a `type_mismatch` at `at` when the parameter `r` is not a `u64` (CU11, VQ5): `count` and `offset`,
/// whose errors are at their node, or a `k`, at its member; `what` names them, with the verb.
fn u64_param(
    first: &mut First,
    r: &ParamRef,
    at: &Place,
    params: &[Param],
    prefix: &str,
    what: &str,
) {
    let ty = param(params, r).ty;
    let u64 = || "a u64 parameter".to_owned();
    if vector_outside(first, r, ty, u64, prefix) || ty == ParamType::Scalar(ScalarType::U64) {
        return;
    }
    first.note(r.at.order, || {
        invalid(
            DocumentCode::TypeMismatch,
            at,
            prefix,
            "a u64 parameter".to_owned(),
            format!("a {ty} parameter"),
            format!("{what} u64 parameters, not {ty}"),
        )
    });
}

/// Notes in `first` a `duplicate_name` at the distance operand `operand` when one of `earlier`, the operands of the
/// sort keys or the aggregates of the same function before it, is the same distance (VQ4): the same column, metric
/// and `to`. `what` names them.
pub(crate) fn repeated_distance<'q>(
    first: &mut First,
    operand: &Operand,
    mut earlier: impl Iterator<Item = &'q Operand>,
    what: &str,
    prefix: &str,
) {
    let Some(distance) = &operand.distance else {
        return;
    };
    if !earlier.any(|o| o.same(operand)) {
        return;
    }
    let holder = &distance.holder;
    first.note(holder.order, || {
        invalid(
            DocumentCode::DuplicateName,
            holder,
            prefix,
            format!("an operand that no other {what} has"),
            operand.col.name.as_str(),
            format!(
                "the {what} repeats the distance {} on column {}",
                distance.metric, operand.col.name
            ),
        )
    });
}

/// Whether `sum` and `avg` admit a column of `ty`: the integers, the floats and `decimal` (CU12).
fn summable(ty: &ColumnType) -> bool {
    matches!(
        ty,
        ColumnType::I8
            | ColumnType::I16
            | ColumnType::I32
            | ColumnType::I64
            | ColumnType::U8
            | ColumnType::U16
            | ColumnType::U32
            | ColumnType::U64
            | ColumnType::F32
            | ColumnType::F64
            | ColumnType::Decimal { .. }
    )
}

/// A normalized expression compiled with its operands' positions, which `position` gives (numbering their extractions
/// as it goes); each `in` takes the next slot of `lists`.
pub(crate) fn compile(
    expr: &Expr,
    position: &mut dyn FnMut(&Operand) -> usize,
    prefix: &str,
    lists: &mut usize,
) -> Pred {
    let mut all = |args: &[Expr], lists: &mut usize| -> Vec<Pred> {
        args.iter()
            .map(|a| compile(a, position, prefix, lists))
            .collect()
    };
    match expr {
        Expr::Cmp { op, col, value, .. } => Pred::Cmp {
            op: *op,
            col: position(col),
            param: value.index,
        },
        Expr::In { col, values, at } => {
            let list = *lists;
            *lists += 1;
            Pred::In {
                col: position(col),
                param: values.index,
                list,
                path: format!("{prefix}{}", at.path).into(),
            }
        }
        Expr::Text { op, col, value, .. } => Pred::Text {
            op: (*op).into(),
            col: position(col),
            param: value.index,
        },
        Expr::IsNull { col, .. } => Pred::IsNull { col: position(col) },
        // The JSON value whose path it looks for: the column's, or the element itself.
        Expr::Exists { col, .. } => Pred::Exists {
            col: position(&Operand {
                path: col.elem.then(Vec::new),
                read: None,
                ..col.clone()
            }),
            path: col.path.as_deref().unwrap_or_default().into(),
        },
        Expr::Quantified {
            quantifier,
            array,
            condition,
            ..
        } => Pred::Quantified {
            quantifier: *quantifier,
            array: position(array),
            condition: Box::new(compile(condition, position, prefix, lists)),
        },
        Expr::Not { arg, .. } => Pred::Not(Box::new(compile(arg, position, prefix, lists))),
        Expr::And { args, .. } => Pred::And(all(args, lists)),
        Expr::Or { args, .. } => Pred::Or(all(args, lists)),
    }
}

/// The type of the result of an aggregate over a column of `ty` (CU12).
pub(crate) fn aggregate_type(func: AggregateFn, ty: Option<ColumnType>) -> ColumnType {
    match (func, ty) {
        (AggregateFn::Count, _) => ColumnType::U64,
        (AggregateFn::Min | AggregateFn::Max, Some(ty)) => ty,
        (AggregateFn::Sum, Some(ColumnType::Decimal { scale, .. }))
        | (AggregateFn::Avg, Some(ColumnType::Decimal { scale, .. })) => ColumnType::Decimal {
            precision: 38,
            scale,
        },
        (
            AggregateFn::Sum,
            Some(ColumnType::I8 | ColumnType::I16 | ColumnType::I32 | ColumnType::I64),
        ) => ColumnType::I64,
        (
            AggregateFn::Sum,
            Some(ColumnType::U8 | ColumnType::U16 | ColumnType::U32 | ColumnType::U64),
        ) => ColumnType::U64,
        _ => ColumnType::F64,
    }
}

/// The result column of `name` with values of `kind`.
pub(crate) fn result_column(name: &str, kind: ColumnKind, nullable: bool) -> ResultColumn {
    ResultColumn {
        name: name.to_owned(),
        ty: kind.ty,
        nullable,
        collation: matches!(kind.ty, ColumnType::String).then_some(kind.collation),
    }
}

/// The kind of the values of a computed operand, which may be null in any row (TJ13, VQ4): an extraction's from its
/// `read`, a distance's `f64`; `None` for a column, whose kind is the column's.
pub(crate) fn computed_kind(operand: &Operand) -> Option<ColumnKind> {
    match (&operand.distance, operand.is_extraction()) {
        (Some(_), _) => Some(DISTANCE_KIND),
        (None, true) => Some(kind_of(operand.read)),
        (None, false) => None,
    }
}

/// The kind of the values of `operand`, at the position `at` of the bound operands: a column's kind at its place among
/// `columns`, a computed operand's ([`computed_kind`]).
fn kind_at(columns: &[BoundColumn], at: usize, operand: &Operand) -> ColumnKind {
    computed_kind(operand).unwrap_or_else(|| columns[at].kind)
}

/// The output of `query` and its result's columns, with `position` giving the position of each operand (a sort key's
/// when its flag is set); `key` holds the positions of the primary key's columns.
fn bind_output(
    query: &Query,
    columns: &[BoundColumn],
    key: &[usize],
    position: &mut dyn FnMut(&Operand, bool) -> usize,
    prefix: &str,
) -> (BoundOutput, Vec<ResultColumn>) {
    match &query.chain.output {
        Output::Rows {
            sort,
            limit,
            project,
            nearest,
        } => {
            let (project, result): (std::sync::Arc<[usize]>, Vec<ResultColumn>) = match project {
                Some(items) => {
                    let (at, result): (Vec<usize>, Vec<ResultColumn>) = (items.iter())
                        .map(|p| {
                            let at = position(&p.col, false);
                            let result = match computed_kind(&p.col) {
                                // An extraction or a distance may be null in any row (TJ13, VQ4).
                                Some(kind) => result_column(p.name(), kind, true),
                                // A column's position is its place among the table's columns.
                                None => {
                                    let column = &columns[at];
                                    result_column(p.name(), column.kind, column.nullable)
                                }
                            };
                            (at, result)
                        })
                        .unzip();
                    (at.into(), result)
                }
                None => (
                    (0..columns.len()).collect(),
                    (columns.iter())
                        .map(|c| result_column(&c.name, c.kind, c.nullable))
                        .collect(),
                ),
            };
            let mut sort: Vec<BoundKey> = sort
                .iter()
                .flatten()
                .map(|key| BoundKey {
                    col: position(&key.col, true),
                    desc: key.desc,
                    nulls: key.nulls,
                })
                .collect();
            let (mut count, offset) = limit.as_ref().map_or((None, None), |l| {
                (
                    l.count.as_ref().map(|r| r.index),
                    l.offset.as_ref().map(|r| r.index),
                )
            });
            // A `nearest` sorts by the key its kernel compares, then by the primary key, and keeps `k` rows (VQ5).
            let nearest = nearest.as_ref().map(|n| {
                let distance = position(&n.col, true);
                let ascending = |col| BoundKey {
                    col,
                    desc: false,
                    nulls: Nulls::First,
                };
                sort = std::iter::once(distance)
                    .chain(key.iter().copied())
                    .map(ascending)
                    .collect();
                count = Some(n.k.index);
                distance
            });
            (
                BoundOutput::Rows {
                    sort,
                    count,
                    offset,
                    project,
                    nearest,
                    through: None,
                },
                result,
            )
        }
        Output::Aggregate(aggregates) => {
            let mut result = Vec::new();
            let bound = aggregates
                .iter()
                .map(|a| {
                    let col = a.col.as_ref().map(|o| position(o, false));
                    let kind = (a.col.as_ref())
                        .zip(col)
                        .map(|(o, at)| kind_at(columns, at, o));
                    let out = aggregate_type(a.func, kind.map(|k| k.ty));
                    result.push(ResultColumn {
                        name: a.name.clone(),
                        ty: out,
                        nullable: a.func != AggregateFn::Count,
                        collation: kind
                            .filter(|_| matches!(out, ColumnType::String))
                            .map(|k| k.collation),
                    });
                    BoundAggregate {
                        func: a.func,
                        col,
                        path: format!("{prefix}{}", a.at.path).into(),
                        name: a.name.clone(),
                    }
                })
                .collect();
            (BoundOutput::Aggregate(bound), result)
        }
    }
}

/// `query` with its predicate normalized (CU7): the form that validating without executing returns.
pub fn normalized(query: &Query) -> Query {
    let mut out = query.clone();
    if let Some(filter) = &mut out.chain.filter {
        filter.predicate = normalize(&filter.predicate);
    }
    out
}
