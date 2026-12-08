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
use super::model::{
    AggregateFn, Chain, CmpOp, ColumnRef, Expr, NodePaths, Output, Param, ParamRef, ParamType,
    Place, Query, ScalarType, TextOp,
};
use super::normalize::normalize;
use super::text::valid_pattern;
use crate::table::value::Value;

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
    /// A `prefix` or a `like` (TJ2, TJ3): the column's own collation compares them.
    Text {
        op: TextOp,
        col: usize,
        param: usize,
    },
    IsNull {
        col: usize,
    },
    Not(Box<Pred>),
    And(Vec<Pred>),
    Or(Vec<Pred>),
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
    /// The comparison kinds of the columns, in schema order, shared by the executions.
    pub kinds: std::sync::Arc<[ColumnKind]>,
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
}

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
/// `count`, `offset` or `k`, or an invalid pattern (CU14, PE8, TJ18).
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
        }
    }
    Ok(())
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

/// Every column reference of a chain, in no particular order.
fn column_refs(chain: &Chain) -> Vec<&ColumnRef> {
    fn expr<'q>(e: &'q Expr, out: &mut Vec<&'q ColumnRef>) {
        match e {
            Expr::Cmp { col, .. }
            | Expr::In { col, .. }
            | Expr::Text { col, .. }
            | Expr::IsNull { col, .. } => out.push(col),
            Expr::And { args, .. } | Expr::Or { args, .. } => {
                args.iter().for_each(|a| expr(a, out))
            }
            Expr::Not { arg, .. } => expr(arg, out),
        }
    }
    let mut out = Vec::new();
    if let Some(filter) = &chain.filter {
        expr(&filter.predicate, &mut out);
    }
    match &chain.output {
        Output::Rows { sort, project, .. } => {
            out.extend(sort.iter().flatten().map(|key| &key.col));
            out.extend(project.iter().flatten());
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
    let refs = column_refs(&query.chain);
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
    let predicate = query
        .chain
        .filter
        .as_ref()
        .map(|f| compile(&normalize(&f.predicate), &position, prefix, &mut lists));
    let (output, result) = bind_output(query, &columns, &position, prefix);
    let kinds = columns.iter().map(|c| c.kind).collect();
    let paths = prefixed(paths, prefix);
    Ok(Bound {
        kinds,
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

/// The values the admission of an execution of `query` checks, in the order of the document: its `count` and `offset`
/// and its patterns (CU14, TJ18), with `prefix` before their paths.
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
    if let Some(filter) = &query.chain.filter {
        pattern_checks(&filter.predicate, prefix, &mut out);
    }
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
    }
}

/// The parameter a reference names; the structure phase checked that it exists.
fn param<'q>(params: &'q [Param], r: &ParamRef) -> &'q Param {
    &params[r.index]
}

/// The comparisons, `in` and `is_null` of a predicate, in the order of the document.
pub(crate) fn leaves(predicate: &Expr) -> Vec<&Expr> {
    fn walk<'q>(e: &'q Expr, out: &mut Vec<&'q Expr>) {
        match e {
            Expr::And { args, .. } | Expr::Or { args, .. } => {
                args.iter().for_each(|a| walk(a, out))
            }
            Expr::Not { arg, .. } => walk(arg, out),
            leaf => out.push(leaf),
        }
    }
    let mut out = Vec::new();
    walk(predicate, &mut out);
    out
}

/// Notes in `first` the type error of the comparison or `in` `leaf` on the column `name` of `kind`, when its parameter
/// does not match it or the column has no order (CU5, CU8); `is_null` admits every column. The error is built only when
/// it is the first so far.
pub(crate) fn leaf_mismatch(
    first: &mut First,
    leaf: &Expr,
    name: &str,
    kind: &ColumnKind,
    params: &[Param],
    prefix: &str,
) {
    let (value, list) = match leaf {
        Expr::Cmp { value, .. } => (value, false),
        Expr::In { values, .. } => (values, true),
        Expr::Text { op, value, .. } => {
            return text_mismatch(first, leaf, *op, value, name, kind, params, prefix);
        }
        _ => return,
    };
    let ty = param(params, value).ty;
    let ok = kind.ty.is_orderable()
        && match (ty, list) {
            (ParamType::Scalar(s), false) | (ParamType::List(s), true) => matches(s, &kind.ty),
            _ => false,
        };
    if ok {
        return;
    }
    first.note(leaf.at().order, || {
        let expected = if kind.ty.is_orderable() {
            format!(
                "a {}parameter that matches a {} column",
                if list { "list " } else { "" },
                kind.ty
            )
        } else {
            format!("is_null on a {} column", kind.ty)
        };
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
    let (admitted, columns) = match op {
        TextOp::Prefix => (
            matches!(kind.ty, ColumnType::String | ColumnType::Bytes),
            "a string or bytes column",
        ),
        TextOp::Like => (kind.ty == ColumnType::String, "a string column"),
    };
    let ty = param(params, value).ty;
    let (expected, found, message) = if !admitted {
        (
            columns.to_owned(),
            format!("{} on a {} column", op.name(), kind.ty),
            format!(
                "{} does not take column {name} of type {}",
                op.name(),
                kind.ty
            ),
        )
    } else if matches!(ty, ParamType::Scalar(s) if matches(s, &kind.ty)) {
        return;
    } else {
        (
            format!("a parameter that matches a {} column", kind.ty),
            format!("{} with a {ty} parameter", op.name()),
            format!(
                "{} on column {name} of type {} with a parameter of type {ty}",
                op.name(),
                kind.ty
            ),
        )
    };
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
        let (Expr::Cmp { col, .. }
        | Expr::In { col, .. }
        | Expr::Text { col, .. }
        | Expr::IsNull { col, .. }) = leaf
        else {
            unreachable!("a leaf")
        };
        let c = column(col);
        leaf_mismatch(&mut first, leaf, &c.name, &c.kind, &query.params, prefix);
    }
    match &query.chain.output {
        Output::Rows { sort, limit, .. } => {
            let sort_at = paths.sort.clone().unwrap_or_default();
            for key in sort.iter().flatten() {
                let c = column(&key.col);
                if !c.kind.ty.is_orderable() {
                    first.note(key.col.at.order, || {
                        mismatch(
                            &Place::new(sort_at.as_str(), key.col.at.order),
                            "a column with an order".to_owned(),
                            format!("a {} column", c.kind.ty),
                            format!("column {} of type {} has no order", c.name, c.kind.ty),
                        )
                    });
                }
            }
            if let Some(limit) = limit {
                let limit_at = paths.limit.clone().unwrap_or_default();
                for r in [&limit.count, &limit.offset].into_iter().flatten() {
                    let ty = param(&query.params, r).ty;
                    if ty != ParamType::Scalar(ScalarType::U64) {
                        first.note(r.at.order, || {
                            mismatch(
                                &Place::new(limit_at.as_str(), r.at.order),
                                "a u64 parameter".to_owned(),
                                format!("a {ty} parameter"),
                                format!("count and offset take u64 parameters, not {ty}"),
                            )
                        });
                    }
                }
            }
        }
        Output::Aggregate(aggregates) => {
            let node = paths.aggregate.clone().unwrap_or_default();
            for a in aggregates {
                let Some(col) = &a.col else { continue };
                let c = column(col);
                let ty = c.kind.ty;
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

/// A normalized expression compiled with its columns' positions; each `in` takes the next slot of `lists`.
pub(crate) fn compile(
    expr: &Expr,
    position: &dyn Fn(&ColumnRef) -> usize,
    prefix: &str,
    lists: &mut usize,
) -> Pred {
    let all = |args: &[Expr], lists: &mut usize| -> Vec<Pred> {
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
            op: *op,
            col: position(col),
            param: value.index,
        },
        Expr::IsNull { col, .. } => Pred::IsNull { col: position(col) },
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

fn bind_output(
    query: &Query,
    columns: &[BoundColumn],
    position: &dyn Fn(&ColumnRef) -> usize,
    prefix: &str,
) -> (BoundOutput, Vec<ResultColumn>) {
    let result_of = |at: usize| {
        let c = &columns[at];
        ResultColumn {
            name: c.name.clone(),
            ty: c.kind.ty,
            nullable: c.nullable,
            collation: matches!(c.kind.ty, ColumnType::String).then_some(c.kind.collation),
        }
    };
    match &query.chain.output {
        Output::Rows {
            sort,
            limit,
            project,
        } => {
            let project: std::sync::Arc<[usize]> = match project {
                Some(cols) => cols.iter().map(position).collect(),
                None => (0..columns.len()).collect(),
            };
            let result = project.iter().map(|&at| result_of(at)).collect();
            let sort = sort
                .iter()
                .flatten()
                .map(|key| BoundKey {
                    col: position(&key.col),
                    desc: key.desc,
                    nulls: key.nulls,
                })
                .collect();
            let (count, offset) = limit.as_ref().map_or((None, None), |l| {
                (
                    l.count.as_ref().map(|r| r.index),
                    l.offset.as_ref().map(|r| r.index),
                )
            });
            (
                BoundOutput::Rows {
                    sort,
                    count,
                    offset,
                    project,
                },
                result,
            )
        }
        Output::Aggregate(aggregates) => {
            let mut result = Vec::new();
            let bound = aggregates
                .iter()
                .map(|a| {
                    let col = a.col.as_ref().map(position);
                    let ty = col.map(|at| columns[at].kind.ty);
                    let out = aggregate_type(a.func, ty);
                    result.push(ResultColumn {
                        name: a.name.clone(),
                        ty: out,
                        nullable: a.func != AggregateFn::Count,
                        collation: col
                            .filter(|_| matches!(out, ColumnType::String))
                            .map(|at| columns[at].kind.collation),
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
