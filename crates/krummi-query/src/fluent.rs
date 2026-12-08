//! The fluent API (CU1 of the single-table queries PRD, TJ1 of the text and JSON conditions PRD): a query built in Rust
//! writes the document Krummi writes for the same query in JSON, without `bind`, byte for byte, with the lowest version
//! that has its constructs (`query/1`, or `query/1.1` with `prefix` or `like`). Each constant it receives is a parameter of its
//! own, without a name, of the type of the Rust constant (an `i32` gives an `i32`, a text a `string`), numbered in the
//! order in which they appear while it is built: each call's constants after those of the calls before it, a filter's
//! from left to right. The document is the query as it was built, not normalized: `ne` is written as `not` of `eq` and
//! `between` as `and` of `ge` and `le`.
//!
//! ```
//! use krummi::table::value::{ColumnType, Value};
//! use krummi::{Column, Schema, Store, StoreOptions, TableMode};
//! use krummi_query::fluent::{col, desc, table};
//!
//! let store = Store::open_temporary(&StoreOptions::default())?;
//! let mut write = store.write()?;
//! let schema = Schema::new(
//!     vec![Column::new("id", ColumnType::I64).not_null(), Column::new("n", ColumnType::I32)],
//!     &["id"],
//! );
//! let t = write.open_table_with("t", TableMode::CreateNew(&schema))?;
//! for id in 0..10i64 {
//!     write.insert_row(&t, &[("id", Value::I64(id)), ("n", Value::I32((id % 3) as i32))])?;
//! }
//! write.commit()?;
//! let query = table("t").filter(col("n").eq(1i32)).sort([desc("id")]).limit(2u64).project(["id"]);
//! assert_eq!(
//!     query.document(),
//!     r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"u64"}],"root":{"op":"project","columns":["id"],"input":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"id","desc":true,"nulls":"first"}],"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}}}"#
//! );
//! let read = store.read()?;
//! let mut cursor = query.run(&read, &Default::default())?;
//! let mut ids: Vec<Value> = Vec::new();
//! while let Some(row) = cursor.next()? {
//!     ids.push(row.value(0).unwrap().into_owned());
//! }
//! assert_eq!(ids, [Value::I64(7), Value::I64(4)]);
//! # Ok::<(), krummi::Error>(())
//! ```

use std::borrow::Cow;

use krummi::query::{
    self as model, AggregateFn, CmpOp, ColumnRef, ParamRef, ParamType, Place, QueryTx, ScalarType,
    TextOp,
};
use krummi::table::Nulls;
use krummi::table::value::{Decimal, Value};
use krummi::{Result, ids};

use crate::{Args, Cursor, ExecuteOptions, Statement};

/// A constant of a query: a value of a parameter type, or a list of them for `in`.
#[derive(Debug, Clone, PartialEq)]
pub struct Constant {
    ty: ParamType,
    value: ConstantValue,
}

#[derive(Debug, Clone, PartialEq)]
enum ConstantValue {
    Scalar(Value<'static>),
    List(Vec<Value<'static>>),
}

/// The type of the parameter of a Rust value; `None` for a null, a vector or JSON, which have no parameter type.
fn scalar_type(value: &Value<'_>) -> Option<ScalarType> {
    Some(match value {
        Value::Bool(_) => ScalarType::Bool,
        Value::I8(_) => ScalarType::I8,
        Value::I16(_) => ScalarType::I16,
        Value::I32(_) => ScalarType::I32,
        Value::I64(_) => ScalarType::I64,
        Value::U8(_) => ScalarType::U8,
        Value::U16(_) => ScalarType::U16,
        Value::U32(_) => ScalarType::U32,
        Value::U64(_) => ScalarType::U64,
        Value::F32(_) => ScalarType::F32,
        Value::F64(_) => ScalarType::F64,
        // A decimal constant: its scale, and the widest precision.
        Value::Decimal(d) => ScalarType::Decimal {
            precision: 38,
            scale: d.scale,
        },
        Value::String(_) => ScalarType::String,
        Value::Bytes(_) => ScalarType::Bytes,
        Value::Date(_) => ScalarType::Date,
        Value::Time(_) => ScalarType::Time,
        Value::Timestamp(_) => ScalarType::Timestamp,
        Value::Duration(_) => ScalarType::Duration,
        Value::Uuid(_) => ScalarType::Uuid,
        Value::Ulid(_) => ScalarType::Ulid,
        Value::Null | Value::Vector(_) | Value::Json(_) => return None,
    })
}

impl Constant {
    /// A constant of type `ty` with `value`, which must be a value of `ty` or a null (CU5, CU6); else invalid value.
    pub fn typed(ty: ScalarType, value: Value<'_>) -> Result<Constant> {
        let value = krummi::query::check_value(ty, value).map_err(|found| {
            krummi::Error::from(
                krummi::QueryError::new(
                    krummi::ErrorKind::InvalidValue,
                    format!("a constant of type {ty} cannot be {found}"),
                )
                .expected(krummi::Detail::text(ty.to_string()))
                .found(krummi::Detail::text(found)),
            )
        })?;
        Ok(Constant {
            ty: ParamType::Scalar(ty),
            value: ConstantValue::Scalar(value),
        })
    }

    /// A list for `in` of values of `element`.
    pub fn list(element: ScalarType, values: Vec<Value<'_>>) -> Constant {
        Constant {
            ty: ParamType::List(element),
            value: ConstantValue::List(values.into_iter().map(Value::into_owned).collect()),
        }
    }
}

impl TryFrom<Value<'_>> for Constant {
    type Error = krummi::Error;

    /// A constant of the type of `value`'s variant. A null, a vector or JSON has no type of a parameter (CU5) and
    /// fails with invalid value: a null takes its type with [`Constant::typed`].
    fn try_from(value: Value<'_>) -> Result<Constant> {
        match scalar_type(&value) {
            Some(ty) => Constant::typed(ty, value),
            None => Err(krummi::QueryError::new(
                krummi::ErrorKind::InvalidValue,
                "a null, a vector or a JSON value has no type of a parameter",
            )
            .into()),
        }
    }
}

macro_rules! constants {
    ($($t:ty => $variant:ident),* $(,)?) => {
        $(impl From<$t> for Constant {
            fn from(v: $t) -> Constant {
                Constant::try_from(Value::$variant(v)).expect("every value of a Rust scalar type is valid")
            }
        })*
    };
}

constants!(bool => Bool, i8 => I8, i16 => I16, i32 => I32, i64 => I64, u8 => U8, u16 => U16, u32 => U32,
    u64 => U64, f32 => F32, f64 => F64, Decimal => Decimal, ids::Uuid => Uuid, ids::Ulid => Ulid);

impl From<&str> for Constant {
    fn from(v: &str) -> Constant {
        Constant::from(v.to_owned())
    }
}

impl From<String> for Constant {
    fn from(v: String) -> Constant {
        Constant::try_from(Value::String(Cow::Owned(v))).expect("any text is a valid string")
    }
}

impl From<&[u8]> for Constant {
    fn from(v: &[u8]) -> Constant {
        Constant::try_from(Value::Bytes(Cow::Owned(v.to_vec()))).expect("any bytes are valid")
    }
}

/// A condition on a column, built with [`col`].
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Cmp(CmpOp, String, Constant),
    In(String, Constant),
    /// A `prefix` or a `like` (TJ2, TJ3 of the text and JSON conditions PRD).
    Text(TextOp, String, Constant),
    IsNull(String),
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
}

/// A column of the query's table, to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Col(String);

/// The column `name`.
pub fn col(name: impl Into<String>) -> Col {
    Col(name.into())
}

impl Col {
    fn cmp(self, op: CmpOp, value: impl Into<Constant>) -> Condition {
        Condition::Cmp(op, self.0, value.into())
    }
    pub fn eq(self, value: impl Into<Constant>) -> Condition {
        self.cmp(CmpOp::Eq, value)
    }
    /// `not` of `eq`: the document has no `ne`.
    pub fn ne(self, value: impl Into<Constant>) -> Condition {
        Condition::Not(Box::new(self.eq(value)))
    }
    pub fn lt(self, value: impl Into<Constant>) -> Condition {
        self.cmp(CmpOp::Lt, value)
    }
    pub fn le(self, value: impl Into<Constant>) -> Condition {
        self.cmp(CmpOp::Le, value)
    }
    pub fn gt(self, value: impl Into<Constant>) -> Condition {
        self.cmp(CmpOp::Gt, value)
    }
    pub fn ge(self, value: impl Into<Constant>) -> Condition {
        self.cmp(CmpOp::Ge, value)
    }
    /// `and` of `ge` and `le`: the document has no `between`.
    pub fn between(self, low: impl Into<Constant>, high: impl Into<Constant>) -> Condition {
        let name = self.0;
        Condition::And(vec![Col(name.clone()).ge(low), Col(name).le(high)])
    }
    /// `in` the list `values`, a [`Constant::list`].
    pub fn is_in(self, values: Constant) -> Condition {
        Condition::In(self.0, values)
    }
    pub fn is_null(self) -> Condition {
        Condition::IsNull(self.0)
    }
    /// Whether the column's value starts with `value`, a text on a `string` column, compared by the folded forms of
    /// the column's collation, or bytes on a `bytes` column (TJ2).
    pub fn prefix(self, value: impl Into<Constant>) -> Condition {
        Condition::Text(TextOp::Prefix, self.0, value.into())
    }
    /// Whether the column's value matches the `like` pattern `pattern` (TJ3): `%` any sequence of characters, `_` one
    /// character, and `\` escapes `%`, `_` and `\`.
    pub fn like(self, pattern: impl Into<Constant>) -> Condition {
        Condition::Text(TextOp::Like, self.0, pattern.into())
    }
}

impl Condition {
    /// This condition and `other`: chained `and`s make one `and` of all their arguments.
    pub fn and(self, other: Condition) -> Condition {
        match self {
            Condition::And(mut args) => {
                args.push(other);
                Condition::And(args)
            }
            first => Condition::And(vec![first, other]),
        }
    }

    /// This condition or `other`: chained `or`s make one `or` of all their arguments.
    pub fn or(self, other: Condition) -> Condition {
        match self {
            Condition::Or(mut args) => {
                args.push(other);
                Condition::Or(args)
            }
            first => Condition::Or(vec![first, other]),
        }
    }

    /// `not` of this condition.
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Condition {
        Condition::Not(Box::new(self))
    }
}

/// A sort key: ascending with [`asc`], descending with [`desc`], nulls first unless [`SortKey::nulls_last`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    col: String,
    desc: bool,
    nulls: Nulls,
}

pub fn asc(column: impl Into<String>) -> SortKey {
    SortKey {
        col: column.into(),
        desc: false,
        nulls: Nulls::First,
    }
}

pub fn desc(column: impl Into<String>) -> SortKey {
    SortKey {
        desc: true,
        ..asc(column)
    }
}

impl SortKey {
    pub fn nulls_last(self) -> SortKey {
        SortKey {
            nulls: Nulls::Last,
            ..self
        }
    }
}

/// An aggregate, named with [`Aggregate::named`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    func: AggregateFn,
    col: Option<String>,
    name: String,
}

/// `count(*)`.
pub fn count_rows() -> Aggregate {
    Aggregate {
        func: AggregateFn::Count,
        col: None,
        name: "count".to_owned(),
    }
}

fn aggregate(func: AggregateFn, column: impl Into<String>) -> Aggregate {
    let column = column.into();
    Aggregate {
        func,
        name: format!("{}_{column}", func.name()),
        col: Some(column),
    }
}

pub fn count(column: impl Into<String>) -> Aggregate {
    aggregate(AggregateFn::Count, column)
}
pub fn min(column: impl Into<String>) -> Aggregate {
    aggregate(AggregateFn::Min, column)
}
pub fn max(column: impl Into<String>) -> Aggregate {
    aggregate(AggregateFn::Max, column)
}
pub fn sum(column: impl Into<String>) -> Aggregate {
    aggregate(AggregateFn::Sum, column)
}
pub fn avg(column: impl Into<String>) -> Aggregate {
    aggregate(AggregateFn::Avg, column)
}

impl Aggregate {
    /// The aggregate with the result column `name`.
    pub fn named(self, name: impl Into<String>) -> Aggregate {
        Aggregate {
            name: name.into(),
            ..self
        }
    }
}

/// A query built with the fluent API, from [`table`].
#[derive(Debug, Clone, PartialEq)]
pub struct QueryBuilder {
    table: String,
    filter: Option<Condition>,
    sort: Option<Vec<SortKey>>,
    count: Option<u64>,
    offset: Option<u64>,
    project: Option<Vec<String>>,
    aggregates: Option<Vec<Aggregate>>,
    /// The order of the calls that gave constants, for their numbers (CU1): each filter's call and its number of
    /// constants, and the calls of the latest `limit` and `offset`.
    filter_calls: Vec<(u32, usize)>,
    count_call: u32,
    offset_call: u32,
    calls: u32,
}

/// A call of the fluent API that gave constants.
#[derive(Clone, Copy)]
enum Call {
    /// The filter call at this position among the filter calls.
    Filter(usize),
    Count,
    Offset,
}

/// The number of the parameter of each constant of a query built with the fluent API: those of the filter, in the
/// order in which `build` takes them, and those of `count` and `offset`.
struct Numbering {
    filter: Vec<usize>,
    count: usize,
    offset: usize,
    total: usize,
}

/// A query of the table `name`.
pub fn table(name: impl Into<String>) -> QueryBuilder {
    QueryBuilder {
        table: name.into(),
        filter: None,
        sort: None,
        count: None,
        offset: None,
        project: None,
        aggregates: None,
        filter_calls: Vec::new(),
        count_call: 0,
        offset_call: 0,
        calls: 0,
    }
}

/// How many constants `c` has: one for each comparison and each `in`, the parameters `build_with` gives it.
fn constants_of(c: &Condition) -> usize {
    match c {
        Condition::Cmp(..) | Condition::In(..) | Condition::Text(..) => 1,
        Condition::IsNull(_) => 0,
        Condition::And(args) | Condition::Or(args) => args.iter().map(constants_of).sum(),
        Condition::Not(arg) => constants_of(arg),
    }
}

impl QueryBuilder {
    /// Keeps the rows that `condition` makes true; a second filter keeps those both make true, with `and`.
    pub fn filter(mut self, condition: Condition) -> QueryBuilder {
        self.filter_calls
            .push((self.calls, constants_of(&condition)));
        let filter = match self.filter {
            Some(first) => first.and(condition),
            None => condition,
        };
        QueryBuilder {
            filter: Some(filter),
            calls: self.calls + 1,
            ..self
        }
    }

    pub fn sort(self, keys: impl IntoIterator<Item = SortKey>) -> QueryBuilder {
        QueryBuilder {
            sort: Some(keys.into_iter().collect()),
            ..self
        }
    }

    /// At most `count` rows.
    pub fn limit(self, count: u64) -> QueryBuilder {
        QueryBuilder {
            count: Some(count),
            count_call: self.calls,
            calls: self.calls + 1,
            ..self
        }
    }

    /// Skips `offset` rows.
    pub fn offset(self, offset: u64) -> QueryBuilder {
        QueryBuilder {
            offset: Some(offset),
            offset_call: self.calls,
            calls: self.calls + 1,
            ..self
        }
    }

    pub fn project<S: Into<String>>(self, columns: impl IntoIterator<Item = S>) -> QueryBuilder {
        QueryBuilder {
            project: Some(columns.into_iter().map(Into::into).collect()),
            ..self
        }
    }

    /// Aggregates over all the filtered rows; it ends the chain, so a sort, limit or projection makes the document
    /// invalid (CU2).
    pub fn aggregate(self, aggregates: impl IntoIterator<Item = Aggregate>) -> QueryBuilder {
        QueryBuilder {
            aggregates: Some(aggregates.into_iter().collect()),
            ..self
        }
    }

    /// The numbers of the parameters of the constants, in the order in which their calls were made (CU1).
    fn numbering(&self) -> Numbering {
        // Each call that gave constants: its order, its number of constants, and which call it is.
        let mut calls: Vec<(u32, usize, Call)> = self
            .filter_calls
            .iter()
            .enumerate()
            .map(|(k, &(order, n))| (order, n, Call::Filter(k)))
            .collect();
        if self.count.is_some() {
            calls.push((self.count_call, 1, Call::Count));
        }
        if self.offset.is_some() {
            calls.push((self.offset_call, 1, Call::Offset));
        }
        calls.sort_by_key(|c| c.0);
        let mut bases = vec![0; self.filter_calls.len()];
        let (mut count, mut offset, mut next) = (0, 0, 0);
        for (_, n, call) in calls {
            match call {
                Call::Filter(k) => bases[k] = next,
                Call::Count => count = next,
                Call::Offset => offset = next,
            }
            next += n;
        }
        let filter = self
            .filter_calls
            .iter()
            .zip(&bases)
            .flat_map(|(&(_, n), &base)| base..base + n)
            .collect();
        Numbering {
            filter,
            count,
            offset,
            total: next,
        }
    }

    /// The typed query and its constants, in the order of their parameters.
    fn build(&self) -> (model::Query, Vec<Constant>) {
        let (query, constants) = self.build_with(&self.numbering());
        (query, constants.into_iter().flatten().collect())
    }

    /// The typed query with the parameters of `numbering`, and its constants at their numbers; a number that none of
    /// its constants takes, when the numbering is that of a larger query, holds `None`.
    fn build_with(&self, numbering: &Numbering) -> (model::Query, Vec<Option<Constant>>) {
        let mut constants: Vec<Option<Constant>> = vec![None; numbering.total];
        let place = Place::default;
        let mut filter_numbers = numbering.filter.iter().copied();
        let mut param = |c: &Constant, constants: &mut Vec<Option<Constant>>| {
            let index = filter_numbers.next().expect("a number for each constant");
            constants[index] = Some(c.clone());
            ParamRef { index, at: place() }
        };
        fn column(name: &str) -> ColumnRef {
            ColumnRef {
                name: name.to_owned(),
                at: Place::default(),
            }
        }
        fn expr(
            c: &Condition,
            constants: &mut Vec<Option<Constant>>,
            param: &mut dyn FnMut(&Constant, &mut Vec<Option<Constant>>) -> ParamRef,
        ) -> model::Expr {
            let at = Place::default();
            match c {
                Condition::Cmp(op, name, value) => model::Expr::Cmp {
                    op: *op,
                    col: column(name),
                    value: param(value, constants),
                    at,
                },
                Condition::In(name, values) => model::Expr::In {
                    col: column(name),
                    values: param(values, constants),
                    at,
                },
                Condition::Text(op, name, value) => model::Expr::Text {
                    op: *op,
                    col: column(name),
                    value: param(value, constants),
                    at,
                },
                Condition::IsNull(name) => model::Expr::IsNull {
                    col: column(name),
                    at,
                },
                Condition::And(args) => model::Expr::And {
                    args: args.iter().map(|a| expr(a, constants, param)).collect(),
                    at,
                },
                Condition::Or(args) => model::Expr::Or {
                    args: args.iter().map(|a| expr(a, constants, param)).collect(),
                    at,
                },
                Condition::Not(arg) => model::Expr::Not {
                    arg: Box::new(expr(arg, constants, param)),
                    at,
                },
            }
        }
        let filter = self.filter.as_ref().map(|c| model::Filter {
            predicate: expr(c, &mut constants, &mut param),
        });
        drop(param);
        // `constants_of` counted, call by call, the constants that `expr` just numbered.
        debug_assert!(
            filter_numbers.next().is_none(),
            "a number for each constant"
        );
        // The limit's constants, also beside an aggregate, where they make the chain invalid.
        let mut limit_ref = |v: Option<u64>, index: usize| {
            v.map(|v| {
                constants[index] = Some(Constant::from(v));
                ParamRef { index, at: place() }
            })
        };
        let count = limit_ref(self.count, numbering.count);
        let offset = limit_ref(self.offset, numbering.offset);
        let rows = model::Output::Rows {
            sort: self.sort.as_ref().map(|keys| {
                keys.iter()
                    .map(|k| model::SortKey {
                        col: column(&k.col),
                        desc: k.desc,
                        nulls: k.nulls,
                    })
                    .collect()
            }),
            limit: (count.is_some() || offset.is_some()).then_some(model::Limit { count, offset }),
            project: self
                .project
                .as_ref()
                .map(|cols| cols.iter().map(|c| column(c)).collect()),
        };
        let output = match &self.aggregates {
            Some(aggregates) => model::Output::Aggregate(
                aggregates
                    .iter()
                    .map(|a| model::Aggregate {
                        func: a.func,
                        col: a.col.as_deref().map(column),
                        name: a.name.clone(),
                        at: place(),
                        name_at: place(),
                    })
                    .collect(),
            ),
            None => rows,
        };
        let params = constants
            .iter()
            .flatten()
            .map(|c| model::Param {
                ty: c.ty,
                name: None,
                at: place(),
            })
            .collect();
        (
            model::Query {
                table: self.table.clone(),
                bind: None,
                params,
                chain: model::Chain { filter, output },
            },
            constants,
        )
    }

    /// The `query/1` document of the query, in Krummi's form, without `bind`. A sort, a limit or a projection with an
    /// aggregate is written as it was built, above the aggregate, which CU2 does not admit: preparing it fails with
    /// `invalid_chain`.
    pub fn document(&self) -> String {
        let (query, _) = self.build();
        let doc = crate::write::query(&query);
        let above = self.sort.is_some()
            || self.count.is_some()
            || self.offset.is_some()
            || self.project.is_some();
        if self.aggregates.is_none() || !above {
            return doc;
        }
        // The nodes above the aggregate, written over the filter as a chain of rows, with the filter's chain replaced
        // by the aggregate's; the constants keep their numbers, as `build` gives them.
        let root = |d: &str| d[d.find(r#""root":"#).expect("a root") + 7..d.len() - 1].to_owned();
        let rows = QueryBuilder {
            aggregates: None,
            ..self.clone()
        };
        // The filter's chain alone, with the numbers its constants have in the whole query.
        let below = QueryBuilder {
            table: self.table.clone(),
            filter: self.filter.clone(),
            filter_calls: self.filter_calls.clone(),
            ..table(self.table.clone())
        };
        let below_doc = crate::write::query(&below.build_with(&self.numbering()).0);
        let (rows_root, below_root, aggregate_root) =
            (root(&rows.document()), root(&below_doc), root(&doc));
        let at = rows_root.rfind(&below_root).expect("the filter's chain");
        let chained = format!(
            "{}{aggregate_root}{}",
            &rows_root[..at],
            &rows_root[at + below_root.len()..]
        );
        format!(
            "{}{chained}}}",
            &doc[..doc.find(r#""root":"#).expect("a root") + 7]
        )
    }

    /// Prepares the query's document in `tx` (its errors' paths are those of [`document`](Self::document)) and gives
    /// its statement with the values of its constants.
    pub fn prepare(&self, tx: &dyn QueryTx) -> Result<(Statement, Args)> {
        // The document's parameters are numbered as `build` numbers the constants, which this takes again.
        let (_, constants) = self.build();
        let statement = crate::prepare(tx, self.document())?;
        let mut args = statement.args();
        for (at, c) in constants.into_iter().enumerate() {
            match c.value {
                ConstantValue::Scalar(v) => args.set(at, v)?,
                ConstantValue::List(l) => args.set_list(at, Some(l))?,
            }
        }
        Ok((statement, args))
    }

    /// Prepares and executes the query in `tx` with `options`.
    pub fn run<'t>(&self, tx: &'t dyn QueryTx, options: &ExecuteOptions) -> Result<Cursor<'t>> {
        let (statement, args) = self.prepare(tx)?;
        statement.execute(tx, &args, options)
    }
}
