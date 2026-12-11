//! The fluent API (CU1 of the single-table queries PRD, TJ1 of the text and JSON conditions PRD): a query built in Rust
//! writes the document Krummi writes for the same query in JSON, without `bind`, byte for byte, with the lowest version
//! that has its constructs (`query/1`, or `query/1.1` with `prefix`, `like`, `exists`, a `path` or a `read`, or a JSON
//! constant, or `query/1.2` with a distance or a vector constant). Each constant it receives is a parameter of its own,
//! without a name, of the type of the Rust constant (an `i32` gives an `i32`, a text a `string`, a JSON value a `json`,
//! a [`VectorConstant`] a vector of its element and dimension, VQ1), numbered in the order in which they appear while it
//! is built: each call's constants after those of the calls before it, a filter's from left to right, the query vector
//! of a distance before the value it is compared with. The document is the query as it was built, not normalized: `ne`
//! is written as `not` of `eq` and `between` as `and` of `ge` and `le`.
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
    self as model, AggregateFn, CmpOp, ColumnRef, ParamRef, ParamType, Place, Quantifier, QueryTx,
    ScalarType, TextOp,
};
use krummi::table::json::{JsonRead, JsonStep};
use krummi::table::value::{Decimal, Value, VectorElement};
use krummi::table::{Nulls, VectorMetric};
use krummi::{Result, ids};

use crate::{Args, Cursor, ExecuteOptions, Statement, explain};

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

/// The type of the parameter of a Rust value; `None` for a null or a vector, which have no parameter type.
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
        // A JSON value (JSON columns, 7.5) is a `json` parameter (TJ1, TJ10).
        Value::Json(_) => ScalarType::Json,
        Value::Null | Value::Vector(_) => return None,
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

    /// A constant of the type of `value`'s variant, a JSON value a `json` one (TJ10). A null or a vector has no type of
    /// a parameter (CU5) and fails with invalid value: a null takes its type with [`Constant::typed`].
    fn try_from(value: Value<'_>) -> Result<Constant> {
        match scalar_type(&value) {
            Some(ty) => Constant::typed(ty, value),
            None => Err(krummi::QueryError::new(
                krummi::ErrorKind::InvalidValue,
                "a null or a vector has no type of a parameter",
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

/// A query vector, the `to` of a distance (VQ1, VQ2): its element, its dimension and its value in the layout of a
/// vector column's values (N4), or null. Its parameter is a vector of its element and dimension. A value that is not
/// valid for that type (another length, a NaN or an infinity) or a dimension that a vector cannot have fails when the
/// query is prepared, with invalid value or `invalid_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectorConstant {
    element: VectorElement,
    dim: u16,
    value: Option<Vec<u8>>,
}

impl VectorConstant {
    /// The vector `value` of `dim` elements of `element`, in the layout of a vector column's values, or null
    /// (`Value::Null`). Any other value is no vector and fails with invalid value.
    pub fn new(element: VectorElement, dim: u16, value: Value<'_>) -> Result<VectorConstant> {
        let value = match value {
            Value::Vector(bytes) => Some(bytes.into_owned()),
            Value::Null => None,
            other => {
                return Err(krummi::QueryError::new(
                    krummi::ErrorKind::InvalidValue,
                    format!("a vector constant cannot be {other:?}"),
                )
                .expected(krummi::Detail::text("a vector or a null"))
                .into());
            }
        };
        Ok(VectorConstant {
            element,
            dim,
            value,
        })
    }

    /// The null vector of `dim` elements of `element`: every distance to it is null (VQ3).
    pub fn null(element: VectorElement, dim: u16) -> VectorConstant {
        VectorConstant {
            element,
            dim,
            value: None,
        }
    }

    /// Its parameter's type and value.
    fn constant(&self) -> Constant {
        let value = match &self.value {
            Some(bytes) => Value::Vector(Cow::Owned(bytes.clone())),
            None => Value::Null,
        };
        Constant {
            ty: ParamType::vector(self.element, self.dim),
            value: ConstantValue::Scalar(value),
        }
    }
}

/// An `f32` vector of the elements of `v`, as many as its dimension. A length past `u16::MAX` is past every dimension
/// a vector may have (1 to 4,096, N4), so it is written as `u16::MAX`, which preparing the query fails with
/// `invalid_type` as it fails any dimension past 4,096.
impl From<&[f32]> for VectorConstant {
    fn from(v: &[f32]) -> VectorConstant {
        VectorConstant {
            element: VectorElement::F32,
            dim: u16::try_from(v.len()).unwrap_or(u16::MAX),
            value: Some(v.iter().flat_map(|x| x.to_le_bytes()).collect()),
        }
    }
}

impl<const N: usize> From<&[f32; N]> for VectorConstant {
    fn from(v: &[f32; N]) -> VectorConstant {
        VectorConstant::from(&v[..])
    }
}

impl From<Vec<f32>> for VectorConstant {
    fn from(v: Vec<f32>) -> VectorConstant {
        VectorConstant::from(&v[..])
    }
}

/// A condition on a column or an extraction, built with [`col`].
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Cmp(CmpOp, Col, Constant),
    In(Col, Constant),
    /// A `prefix` or a `like` (TJ2, TJ3 of the text and JSON conditions PRD).
    Text(TextOp, Col, Constant),
    IsNull(Col),
    /// An `exists` (TJ7).
    Exists(Col),
    /// An `any` or an `all` (TJ11): the condition over each element of the array.
    Quantified(Quantifier, Col, Box<Condition>),
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
}

/// A column of the query's table, an extraction of a JSON column with [`Col::path`] and [`Col::read`] (TJ5, TJ6), or
/// the distance of a vector column to a query vector with [`Col::distance`] (VQ3): the operand of a condition, a sort
/// key, a projected column or an aggregate. Inside the condition of [`any`] or [`all`], also an element operand from
/// [`elem`] (TJ11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Col {
    name: String,
    path: Option<Vec<JsonStep>>,
    read: Option<JsonRead>,
    elem: bool,
    distance: Option<(VectorMetric, VectorConstant)>,
}

/// The column `name`.
pub fn col(name: impl Into<String>) -> Col {
    Col {
        name: name.into(),
        path: None,
        read: None,
        elem: false,
        distance: None,
    }
}

/// The value at `steps`, 0 to 128 of them, from the element of the innermost [`any`] or [`all`] (TJ11): an element
/// operand, which [`Col::read`] reads as a type; with no steps, the element itself.
pub fn elem<S: Into<JsonStep>>(steps: impl IntoIterator<Item = S>) -> Col {
    Col {
        name: String::new(),
        path: Some(steps.into_iter().map(Into::into).collect()),
        read: None,
        elem: true,
        distance: None,
    }
}

/// Whether `condition` is true for some element of the array `array` (TJ11): a JSON column, an extraction of one
/// with [`Col::path`], or inside another quantifier an [`elem`]. Unknown without an array.
pub fn any(array: impl Into<Col>, condition: Condition) -> Condition {
    Condition::Quantified(Quantifier::Any, array.into(), Box::new(condition))
}

/// Whether `condition` is true for every element of the array `array`, as [`any`] takes it (TJ11).
pub fn all(array: impl Into<Col>, condition: Condition) -> Condition {
    Condition::Quantified(Quantifier::All, array.into(), Box::new(condition))
}

/// The column of a name of any type a `String` is made from (`&str`, `String`, `&String` and the others).
impl<S: Into<String>> From<S> for Col {
    fn from(name: S) -> Col {
        col(name)
    }
}

impl Col {
    /// The value at `steps` of the JSON column, each a property name or an array position (TJ5).
    pub fn path<S: Into<JsonStep>>(self, steps: impl IntoIterator<Item = S>) -> Col {
        Col {
            path: Some(steps.into_iter().map(Into::into).collect()),
            ..self
        }
    }

    /// The value read as the type `read` (TJ6) instead of as JSON.
    pub fn read(self, read: JsonRead) -> Col {
        Col {
            read: Some(read),
            ..self
        }
    }

    /// The distance of this vector column to the query vector `to` with `metric` (VQ3): an `f64`, null when the
    /// column's value or `to` is null. `to` is a constant of its own, a vector parameter.
    pub fn distance(self, metric: VectorMetric, to: impl Into<VectorConstant>) -> Col {
        Col {
            distance: Some((metric, to.into())),
            ..self
        }
    }

    /// The projected column of this extraction or distance, with the result column `name` (TJ13, VQ4).
    pub fn named(self, name: impl Into<String>) -> Column {
        Column {
            col: self,
            name: Some(name.into()),
        }
    }

    /// How many constants it has: its query vector's.
    fn constants(&self) -> usize {
        usize::from(self.distance.is_some())
    }

    /// Its operand, with `param` giving the parameter of its query vector.
    fn operand(&self, param: &mut dyn FnMut(&Constant) -> ParamRef) -> model::Operand {
        model::Operand {
            col: ColumnRef {
                name: self.name.clone(),
                at: Place::default(),
            },
            path: self.path.clone(),
            read: self.read,
            elem: self.elem,
            distance: self.distance.as_ref().map(|(metric, to)| model::Distance {
                metric: *metric,
                to: param(&to.constant()),
                metric_at: Place::default(),
                holder: Place::default(),
                key: false,
            }),
        }
    }

    fn cmp(self, op: CmpOp, value: impl Into<Constant>) -> Condition {
        Condition::Cmp(op, self, value.into())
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
        Condition::And(vec![self.clone().ge(low), self.le(high)])
    }
    /// `in` the list `values`, a [`Constant::list`].
    pub fn is_in(self, values: Constant) -> Condition {
        Condition::In(self, values)
    }
    pub fn is_null(self) -> Condition {
        Condition::IsNull(self)
    }
    /// Whether the path of this extraction is there, even when its value is JSON's `null` (TJ7).
    pub fn exists(self) -> Condition {
        Condition::Exists(self)
    }
    /// Whether the column's value starts with `value`, a text on a `string` column, compared by the folded forms of
    /// the column's collation, or bytes on a `bytes` column (TJ2).
    pub fn prefix(self, value: impl Into<Constant>) -> Condition {
        Condition::Text(TextOp::Prefix, self, value.into())
    }
    /// Whether the column's value matches the `like` pattern `pattern` (TJ3): `%` any sequence of characters, `_` one
    /// character, and `\` escapes `%`, `_` and `\`.
    pub fn like(self, pattern: impl Into<Constant>) -> Condition {
        Condition::Text(TextOp::Like, self, pattern.into())
    }
}

/// A projected column: a column by its name, or an extraction with the name of its result column, from
/// [`Col::named`] (TJ13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    col: Col,
    name: Option<String>,
}

/// The projected column of a name of any type a `String` is made from (`&str`, `String`, `&String` and the others).
impl<S: Into<String>> From<S> for Column {
    fn from(name: S) -> Column {
        Column {
            col: col(name),
            name: None,
        }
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

/// A sort key: ascending with [`asc`], descending with [`desc`], nulls first unless [`SortKey::nulls_last`]; a column,
/// or an extraction with a `read` (TJ13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    col: Col,
    desc: bool,
    nulls: Nulls,
}

pub fn asc(column: impl Into<Col>) -> SortKey {
    SortKey {
        col: column.into(),
        desc: false,
        nulls: Nulls::First,
    }
}

pub fn desc(column: impl Into<Col>) -> SortKey {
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

/// An aggregate, named with [`Aggregate::named`]: of a column, or of an extraction (TJ13). Without a name, it has the
/// default name of [`default_name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    func: AggregateFn,
    col: Option<Col>,
    name: Option<String>,
}

/// `count(*)`.
pub fn count_rows() -> Aggregate {
    Aggregate {
        func: AggregateFn::Count,
        col: None,
        name: None,
    }
}

fn aggregate(func: AggregateFn, column: impl Into<Col>) -> Aggregate {
    Aggregate {
        func,
        name: None,
        col: Some(column.into()),
    }
}

/// The default name of an aggregate of `func` over `operand`: `count` for `count(*)`, else `{fn}_{operand}`, the
/// operand as explain writes it: the column's name, then for an extraction its path and read, such as
/// `min_doc["a"]::i64`, so that the aggregates of other extractions of a column have other names; and for a distance its
/// metric and `vector`, the number of its query vector among the distinct query vectors of the aggregates
/// ([`vector_numbers`]), such as `min_emb_l2_0`, so that two distances of a column that differ in their query vector,
/// which are two operands (VQ4), have other names too. The number depends on the aggregates alone, not on the order of
/// the calls that built the query, as the parameter's number would.
fn default_name(func: AggregateFn, operand: Option<&model::Operand>, vector: usize) -> String {
    let Some(operand) = operand else {
        return func.name().to_owned();
    };
    let plain = model::Operand {
        distance: None,
        ..operand.clone()
    };
    let name = format!("{}_{}", func.name(), explain::operand(&plain));
    match &operand.distance {
        Some(d) => format!("{name}_{}_{vector}", d.metric),
        None => name,
    }
}

/// The number of the query vector of each aggregate of a distance among the distinct query vectors of `aggregates`, in
/// the order they first appear; 0 for the others.
fn vector_numbers(aggregates: &[Aggregate]) -> Vec<usize> {
    let mut seen: Vec<&VectorConstant> = Vec::new();
    (aggregates.iter())
        .map(|a| match a.col.as_ref().and_then(|c| c.distance.as_ref()) {
            Some((_, to)) => seen.iter().position(|v| *v == to).unwrap_or_else(|| {
                seen.push(to);
                seen.len() - 1
            }),
            None => 0,
        })
        .collect()
}

pub fn count(column: impl Into<Col>) -> Aggregate {
    aggregate(AggregateFn::Count, column)
}
pub fn min(column: impl Into<Col>) -> Aggregate {
    aggregate(AggregateFn::Min, column)
}
pub fn max(column: impl Into<Col>) -> Aggregate {
    aggregate(AggregateFn::Max, column)
}
pub fn sum(column: impl Into<Col>) -> Aggregate {
    aggregate(AggregateFn::Sum, column)
}
pub fn avg(column: impl Into<Col>) -> Aggregate {
    aggregate(AggregateFn::Avg, column)
}

impl Aggregate {
    /// The aggregate with the result column `name`.
    pub fn named(self, name: impl Into<String>) -> Aggregate {
        Aggregate {
            name: Some(name.into()),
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
    project: Option<Vec<Column>>,
    aggregates: Option<Vec<Aggregate>>,
    /// The `nearest`: its distance operand, its `k` and whether it permits the approximate path (VQ5, VQ6).
    nearest: Option<(Col, u64, bool)>,
    /// The order of the calls that gave constants, for their numbers (CU1): each filter's call and its number of
    /// constants, and the calls of the latest `limit`, `offset`, `sort`, `project`, `aggregate` and `nearest`.
    filter_calls: Vec<(u32, usize)>,
    nearest_call: u32,
    count_call: u32,
    offset_call: u32,
    sort_call: u32,
    project_call: u32,
    aggregate_call: u32,
    calls: u32,
}

/// A call of the fluent API that gave constants.
#[derive(Clone, Copy)]
enum Call {
    /// The filter call at this position among the filter calls.
    Filter(usize),
    Count,
    Offset,
    Sort,
    Project,
    Aggregate,
    Nearest,
}

/// The number of the parameter of each constant of a query built with the fluent API: those of the filter, of the sort
/// keys, of the projection and of the aggregates, each in the order in which `build` takes them, and those of `count`
/// and `offset`.
struct Numbering {
    filter: Vec<usize>,
    sort: Vec<usize>,
    project: Vec<usize>,
    aggregates: Vec<usize>,
    /// Those of the `nearest`: its query vector's, then its `k`'s.
    nearest: Vec<usize>,
    count: usize,
    offset: usize,
    total: usize,
}

/// A source of parameters that numbers its constants with `numbers`, in order, and puts each in `constants` at its
/// number.
fn numbered<'c>(
    numbers: &'c [usize],
    constants: &'c mut [Option<Constant>],
) -> impl FnMut(&Constant) -> ParamRef + 'c {
    let mut numbers = numbers.iter().copied();
    move |c| {
        let index = numbers.next().expect("a number for each constant");
        constants[index] = Some(c.clone());
        ParamRef {
            index,
            at: Place::default(),
        }
    }
}

/// Krummi writes no execution document it could not read back (TJ18, as PE27): a `json` constant embedded in the `args`
/// of one may not pass the JSON nesting ceiling, or preparing fails with `too_deep` at its first value past it.
fn within_the_nesting_ceiling(constants: &[Constant]) -> Result<()> {
    let json = |v: &Value<'_>| matches!(v, Value::Json(_));
    let any = constants.iter().any(|c| match &c.value {
        ConstantValue::Scalar(v) => json(v),
        ConstantValue::List(l) => l.iter().any(json),
    });
    if !any {
        return Ok(());
    }
    let args: Vec<String> = (constants.iter())
        .map(|c| match &c.value {
            ConstantValue::Scalar(v) => crate::values::write(v),
            ConstantValue::List(l) => {
                let items: Vec<String> = l.iter().map(crate::values::write).collect();
                format!("[{}]", items.join(","))
            }
        })
        .collect();
    let skeleton = format!(r#"{{"args":[{}]}}"#, args.join(","));
    match crate::json::parse(skeleton.as_bytes()) {
        Err(too_deep @ crate::json::SyntaxError::TooDeep { .. }) => {
            Err(crate::read::syntax_error(too_deep))
        }
        Err(_) | Ok(_) => Ok(()),
    }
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
        nearest: None,
        filter_calls: Vec::new(),
        nearest_call: 0,
        count_call: 0,
        offset_call: 0,
        sort_call: 0,
        project_call: 0,
        aggregate_call: 0,
        calls: 0,
    }
}

/// How many constants `c` has: one for each comparison and each `in`, and one for each distance, the parameters
/// `build_with` gives it.
fn constants_of(c: &Condition) -> usize {
    match c {
        Condition::Cmp(_, col, _) | Condition::In(col, _) | Condition::Text(_, col, _) => {
            1 + col.constants()
        }
        Condition::IsNull(col) | Condition::Exists(col) => col.constants(),
        Condition::And(args) | Condition::Or(args) => args.iter().map(constants_of).sum(),
        Condition::Not(arg) => constants_of(arg),
        Condition::Quantified(_, col, arg) => col.constants() + constants_of(arg),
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
            sort_call: self.calls,
            calls: self.calls + 1,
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

    /// Projects `columns`: names of columns, and extractions with the names of their result columns (TJ13).
    pub fn project<S: Into<Column>>(self, columns: impl IntoIterator<Item = S>) -> QueryBuilder {
        QueryBuilder {
            project: Some(columns.into_iter().map(Into::into).collect()),
            project_call: self.calls,
            calls: self.calls + 1,
            ..self
        }
    }

    /// Aggregates over all the filtered rows; it ends the chain, so a sort, limit or projection makes the document
    /// invalid (CU2).
    pub fn aggregate(self, aggregates: impl IntoIterator<Item = Aggregate>) -> QueryBuilder {
        QueryBuilder {
            aggregates: Some(aggregates.into_iter().collect()),
            aggregate_call: self.calls,
            calls: self.calls + 1,
            ..self
        }
    }

    /// The `k` rows nearest to the query vector of `col`, a distance operand from [`Col::distance`] (VQ5): the rows that
    /// pass whose distance is the least, nearest first and ties by the primary key. It takes the place of `sort` and
    /// `limit`, so either one makes the document invalid; the result is exact.
    pub fn nearest(self, col: impl Into<Col>, k: u64) -> QueryBuilder {
        self.nearest_with(col.into(), k, false)
    }

    /// As [`nearest`](Self::nearest), with the approximate path permitted (VQ6): `"approximate": true`.
    pub fn approximate_nearest(self, col: impl Into<Col>, k: u64) -> QueryBuilder {
        self.nearest_with(col.into(), k, true)
    }

    fn nearest_with(self, col: Col, k: u64, approximate: bool) -> QueryBuilder {
        QueryBuilder {
            nearest: Some((col, k, approximate)),
            nearest_call: self.calls,
            calls: self.calls + 1,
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
        if let Some((col, _, _)) = &self.nearest {
            calls.push((self.nearest_call, col.constants() + 1, Call::Nearest));
        }
        let cols = |cols: &mut dyn Iterator<Item = &Col>| cols.map(Col::constants).sum::<usize>();
        let sort = cols(&mut self.sort.iter().flatten().map(|k| &k.col));
        let project = cols(&mut self.project.iter().flatten().map(|c| &c.col));
        let aggregates = cols(
            &mut self
                .aggregates
                .iter()
                .flatten()
                .filter_map(|a| a.col.as_ref()),
        );
        calls.push((self.sort_call, sort, Call::Sort));
        calls.push((self.project_call, project, Call::Project));
        calls.push((self.aggregate_call, aggregates, Call::Aggregate));
        calls.sort_by_key(|c| c.0);
        let mut bases = vec![0; self.filter_calls.len()];
        let (mut count, mut offset, mut next) = (0, 0, 0);
        let (mut sort_base, mut project_base, mut aggregate_base, mut nearest_base) = (0, 0, 0, 0);
        for (_, n, call) in calls {
            match call {
                Call::Filter(k) => bases[k] = next,
                Call::Count => count = next,
                Call::Offset => offset = next,
                Call::Sort => sort_base = next,
                Call::Project => project_base = next,
                Call::Aggregate => aggregate_base = next,
                Call::Nearest => nearest_base = next,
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
            sort: (sort_base..sort_base + sort).collect(),
            project: (project_base..project_base + project).collect(),
            aggregates: (aggregate_base..aggregate_base + aggregates).collect(),
            nearest: match &self.nearest {
                Some((col, _, _)) => (nearest_base..nearest_base + col.constants() + 1).collect(),
                None => Vec::new(),
            },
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
        fn expr(c: &Condition, param: &mut dyn FnMut(&Constant) -> ParamRef) -> model::Expr {
            let at = Place::default();
            match c {
                // The query vector of a distance before the value it is compared with, in the document's order.
                Condition::Cmp(op, col, value) => model::Expr::Cmp {
                    op: *op,
                    col: col.operand(param),
                    value: param(value),
                    at,
                },
                Condition::In(col, values) => model::Expr::In {
                    col: col.operand(param),
                    values: param(values),
                    at,
                },
                Condition::Text(op, col, value) => model::Expr::Text {
                    op: *op,
                    col: col.operand(param),
                    value: param(value),
                    at,
                },
                Condition::IsNull(col) => model::Expr::IsNull {
                    col: col.operand(param),
                    at,
                },
                Condition::Exists(col) => model::Expr::Exists {
                    col: col.operand(param),
                    at,
                },
                Condition::And(args) => model::Expr::And {
                    args: args.iter().map(|a| expr(a, param)).collect(),
                    at,
                },
                Condition::Or(args) => model::Expr::Or {
                    args: args.iter().map(|a| expr(a, param)).collect(),
                    at,
                },
                Condition::Not(arg) => model::Expr::Not {
                    arg: Box::new(expr(arg, param)),
                    at,
                },
                Condition::Quantified(quantifier, array, condition) => model::Expr::Quantified {
                    quantifier: *quantifier,
                    array: array.operand(param),
                    condition: Box::new(expr(condition, param)),
                    at,
                },
            }
        }
        // `constants_of` counted, call by call, the constants that `expr` numbers.
        let filter = self.filter.as_ref().map(|c| model::Filter {
            predicate: expr(c, &mut numbered(&numbering.filter, &mut constants)),
        });
        // The limit's constants, also beside an aggregate, where they make the chain invalid.
        let mut limit_ref = |v: Option<u64>, index: usize| {
            v.map(|v| {
                constants[index] = Some(Constant::from(v));
                ParamRef { index, at: place() }
            })
        };
        let count = limit_ref(self.count, numbering.count);
        let offset = limit_ref(self.offset, numbering.offset);
        let mut param = numbered(&numbering.sort, &mut constants);
        let sort = self.sort.as_ref().map(|keys| {
            (keys.iter())
                .map(|k| model::SortKey {
                    col: k.col.operand(&mut param),
                    desc: k.desc,
                    nulls: k.nulls,
                })
                .collect()
        });
        drop(param);
        let mut param = numbered(&numbering.project, &mut constants);
        let project = self.project.as_ref().map(|cols| {
            (cols.iter())
                .map(|c| model::Projected {
                    col: c.col.operand(&mut param),
                    alias: c.name.clone().map(|name| (name, place())),
                })
                .collect()
        });
        drop(param);
        let mut param = numbered(&numbering.nearest, &mut constants);
        let nearest = self
            .nearest
            .as_ref()
            .map(|(col, k, approximate)| model::Nearest {
                col: col.operand(&mut param),
                k: param(&Constant::from(*k)),
                approximate: *approximate,
            });
        drop(param);
        let rows = model::Output::Rows {
            sort,
            limit: (count.is_some() || offset.is_some()).then_some(model::Limit { count, offset }),
            project,
            nearest: nearest.map(Box::new),
        };
        let mut param = numbered(&numbering.aggregates, &mut constants);
        let output = match &self.aggregates {
            Some(aggregates) => model::Output::Aggregate(
                (aggregates.iter().zip(vector_numbers(aggregates)))
                    .map(|(a, vector)| {
                        let col = a.col.as_ref().map(|c| c.operand(&mut param));
                        model::Aggregate {
                            func: a.func,
                            name: (a.name.clone())
                                .unwrap_or_else(|| default_name(a.func, col.as_ref(), vector)),
                            col,
                            at: place(),
                            name_at: place(),
                        }
                    })
                    .collect(),
            ),
            None => rows,
        };
        drop(param);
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
            || self.nearest.is_some()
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
        let rows_doc = crate::write::query(&rows.build_with(&self.numbering()).0);
        // The filter's chain alone, with the numbers its constants have in the whole query.
        let below = QueryBuilder {
            table: self.table.clone(),
            filter: self.filter.clone(),
            filter_calls: self.filter_calls.clone(),
            ..table(self.table.clone())
        };
        let below_doc = crate::write::query(&below.build_with(&self.numbering()).0);
        let (rows_root, below_root, aggregate_root) =
            (root(&rows_doc), root(&below_doc), root(&doc));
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
        within_the_nesting_ceiling(&constants)?;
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
