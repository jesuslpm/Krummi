//! The typed query of a `query/1` document (CU2, CU3 and CU5 of the single-table queries PRD).
//!
//! The documents crate reads a document into a [`Query`] after its syntax and structure phases, and writes one back in
//! Krummi's form; the engine binds, checks the types of, normalizes, plans and executes it. Every reference keeps the
//! JSON Pointer of the document it came from and its place in the document's reading order, so that the binding and
//! type phases report the first failure as the document was written (CU19), also after normalization reorders the
//! predicate.

use crate::table::json::{JsonRead, JsonStep};
use crate::table::value::{ColumnType, VectorElement, VectorType};
use crate::table::{Nulls, VectorMetric};

/// A query of one table: `query/1` without its kind and version.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// The table's name.
    pub table: String,
    /// The identities the query pins, when it has a `bind` (CU5).
    pub bind: Option<Bind>,
    /// The declarations of its parameters, in order.
    pub params: Vec<Param>,
    /// The chain of nodes below the root.
    pub chain: Chain,
}

/// The `bind` of a query: the identity of its table and of each column it uses, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub table: u64,
    /// The columns, in the order of their names' bytes.
    pub columns: Vec<(String, u64)>,
    /// Where the `bind` member is, for errors.
    pub at: Place,
}

/// Where a value is in the document a query came from: its JSON Pointer and its place in the reading order (a
/// pre-order count of the document's values, in the order of their text).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    pub path: Box<str>,
    pub order: u32,
}

impl Place {
    pub fn new(path: impl Into<Box<str>>, order: u32) -> Place {
        Place {
            path: path.into(),
            order,
        }
    }
}

/// The declaration of a parameter (CU5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub ty: ParamType,
    /// A name used only in errors.
    pub name: Option<String>,
    /// Where the declaration is.
    pub at: Place,
}

/// The type of a parameter: a value of a scalar type, a list of them for `in` (CU5), or a vector, the query vector of a
/// distance (VQ2 of the vectors in queries PRD), whose type never has the cosine metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamType {
    Scalar(ScalarType),
    List(ScalarType),
    Vector(VectorType),
}

impl ParamType {
    /// The type of a vector parameter with `element` and `dimension`.
    pub fn vector(element: VectorElement, dimension: u16) -> ParamType {
        ParamType::Vector(VectorType {
            element,
            dimension,
            cosine: false,
        })
    }

    /// Its descriptor as Krummi writes it in a document, without a name, such as `{"type":"list","element":
    /// {"type":"u8"}}` or `{"type":"vector","element":"f32","dim":3}` (VQ12).
    pub fn descriptor(&self) -> String {
        fn scalar(ty: ScalarType) -> String {
            match ty {
                ScalarType::Decimal { precision, scale } => {
                    format!(r#"{{"type":"decimal","precision":{precision},"scale":{scale}}}"#)
                }
                other => format!(r#"{{"type":"{}"}}"#, other.name()),
            }
        }
        match *self {
            ParamType::Scalar(ty) => scalar(ty),
            ParamType::List(ty) => format!(r#"{{"type":"list","element":{}}}"#, scalar(ty)),
            ParamType::Vector(vector) => format!(
                r#"{{"type":"vector","element":"{}","dim":{}}}"#,
                vector.element.name(),
                vector.dimension
            ),
        }
    }
}

/// The types of the values of parameters: those of N4 but vectors, with no ordering or collation of their own (CU5),
/// and `json`, a JSON value compared by its meaning (TJ9, TJ10 of the text and JSON conditions PRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalarType {
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Decimal { precision: u8, scale: u8 },
    String,
    Bytes,
    Date,
    Time,
    Timestamp,
    Duration,
    Uuid,
    Ulid,
    Json,
}

impl ScalarType {
    /// The type's name in a type descriptor, such as `"decimal"`.
    pub fn name(self) -> &'static str {
        match self {
            ScalarType::Bool => "bool",
            ScalarType::I8 => "i8",
            ScalarType::I16 => "i16",
            ScalarType::I32 => "i32",
            ScalarType::I64 => "i64",
            ScalarType::U8 => "u8",
            ScalarType::U16 => "u16",
            ScalarType::U32 => "u32",
            ScalarType::U64 => "u64",
            ScalarType::F32 => "f32",
            ScalarType::F64 => "f64",
            ScalarType::Decimal { .. } => "decimal",
            ScalarType::String => "string",
            ScalarType::Bytes => "bytes",
            ScalarType::Date => "date",
            ScalarType::Time => "time",
            ScalarType::Timestamp => "timestamp",
            ScalarType::Duration => "duration",
            ScalarType::Uuid => "uuid",
            ScalarType::Ulid => "ulid",
            ScalarType::Json => "json",
        }
    }

    /// The scalar type of `name` in a type descriptor, other than `decimal`, which has more members.
    pub fn simple(name: &str) -> Option<ScalarType> {
        Some(match name {
            "bool" => ScalarType::Bool,
            "i8" => ScalarType::I8,
            "i16" => ScalarType::I16,
            "i32" => ScalarType::I32,
            "i64" => ScalarType::I64,
            "u8" => ScalarType::U8,
            "u16" => ScalarType::U16,
            "u32" => ScalarType::U32,
            "u64" => ScalarType::U64,
            "f32" => ScalarType::F32,
            "f64" => ScalarType::F64,
            "string" => ScalarType::String,
            "bytes" => ScalarType::Bytes,
            "date" => ScalarType::Date,
            "time" => ScalarType::Time,
            "timestamp" => ScalarType::Timestamp,
            "duration" => ScalarType::Duration,
            "uuid" => ScalarType::Uuid,
            "ulid" => ScalarType::Ulid,
            "json" => ScalarType::Json,
            _ => return None,
        })
    }
}

impl std::fmt::Display for ScalarType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScalarType::Decimal { precision, scale } => write!(f, "decimal({precision}, {scale})"),
            other => f.write_str(other.name()),
        }
    }
}

impl std::fmt::Display for ParamType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParamType::Scalar(ty) => ty.fmt(f),
            ParamType::List(ty) => write!(f, "list of {ty}"),
            ParamType::Vector(vector) => ColumnType::Vector(*vector).fmt(f),
        }
    }
}

/// The chain of nodes of CU2 above the `scan`: an optional filter, then either aggregates or the optional sort, limit
/// and projection.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub filter: Option<Filter>,
    pub output: Output,
}

/// A `filter` node.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub predicate: Expr,
}

/// What the chain gives after its filter.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Rows: the optional `sort`, `limit` and `project` nodes, in this order; or a `nearest` node, in place of `sort`
    /// and `limit`, and the optional `project` (VQ5 of the vectors in queries PRD).
    Rows {
        sort: Option<Vec<SortKey>>,
        limit: Option<Limit>,
        project: Option<Vec<Projected>>,
        nearest: Option<Box<Nearest>>,
    },
    /// An `aggregate` node, which ends the chain.
    Aggregate(Vec<Aggregate>),
}

/// A reference to a column by its name, where the document has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnRef {
    pub name: String,
    pub at: Place,
}

/// The operand of an expression, a sort key, a projected column or an aggregate (TJ5, TJ6 of the text and JSON
/// conditions PRD): a column, or an extraction of a JSON column, the value at its `path` read as JSON or with its
/// `read`. Without both it is the column, as in 17.1. Inside the `where` of a quantifier it may be an element operand
/// (`elem`, TJ11): the value at its `path` from the element of the innermost quantifier. With a `distance`, it is the
/// distance from its vector column to a query vector (VQ3 of the vectors in queries PRD).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operand {
    /// Its column; for an element operand, an empty name where its `elem` member is.
    pub col: ColumnRef,
    /// The steps of its path, 1 to 128 of them, or of its `elem`, 0 to 128; `None` for the column's whole value.
    pub path: Option<Vec<JsonStep>>,
    /// The type its value is read as; `None` for JSON.
    pub read: Option<JsonRead>,
    /// Whether it is an element operand, whose `path` starts at the element of the innermost quantifier.
    pub elem: bool,
    /// Its distance, when it is a distance operand.
    pub distance: Option<Distance>,
}

impl Operand {
    /// The column `col` itself.
    pub fn column(col: ColumnRef) -> Operand {
        Operand {
            col,
            path: None,
            read: None,
            elem: false,
            distance: None,
        }
    }

    /// Whether it is an extraction: it has a path or a read.
    pub fn is_extraction(&self) -> bool {
        self.path.is_some() || self.read.is_some()
    }

    /// Whether its value is computed from its column's rather than the column's own: an extraction or a distance.
    pub fn is_computed(&self) -> bool {
        self.is_extraction() || self.distance.is_some()
    }

    /// Whether it is the same operand as `other`, wherever each is: the same column or element, path and read, and
    /// the same distance (metric, parameter of `to` and whether it is the key), or none.
    pub fn same(&self, other: &Operand) -> bool {
        self.elem == other.elem
            && self.col.name == other.col.name
            && self.path == other.path
            && self.read == other.read
            && match (&self.distance, &other.distance) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.metric == b.metric && a.to.index == b.to.index && a.key == b.key
                }
                _ => false,
            }
    }
}

/// The `distance` of an operand (VQ3 of the vectors in queries PRD): `{"metric": ..., "to": {"param": i}}`, the distance
/// with `metric` from the operand's vector column to the query vector, the vector parameter `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Distance {
    pub metric: VectorMetric,
    /// The reference to the vector parameter of the query vector.
    pub to: ParamRef,
    /// Where its `metric` member is.
    pub metric_at: Place,
    /// Where the object whose operand it is: the expression, the sort key, the element of `columns` or the aggregate,
    /// which its errors name (VQ13).
    pub holder: Place,
    /// Whether its value is the key the kernels compare, the square of the Euclidean distance with `l2`, rather than
    /// the distance: what a sort key orders by (VQ4). No document writes it: the readers and the fluent API leave it
    /// `false`, and only a plan built in Rust sets it, as the reference of a comparison does to tie two rows only when
    /// the sort ties them.
    pub key: bool,
}

/// A column of a projection (CU9, TJ13): a column by its name, or an operand with the name of its result column, its
/// `as`, with where that member is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projected {
    pub col: Operand,
    pub alias: Option<(String, Place)>,
}

impl Projected {
    /// The column `col` by its name.
    pub fn column(col: ColumnRef) -> Projected {
        Projected {
            col: Operand::column(col),
            alias: None,
        }
    }

    /// The name of its result column: its `as`, or its column's.
    pub fn name(&self) -> &str {
        self.alias
            .as_ref()
            .map_or(self.col.col.name.as_str(), |(name, _)| name)
    }
}

/// A reference to a parameter by its number, where the document has it (`{"param": i}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamRef {
    pub index: usize,
    pub at: Place,
}

/// A sort key (CU10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    pub col: Operand,
    pub desc: bool,
    pub nulls: Nulls,
}

/// A `nearest` node (VQ5 of the vectors in queries PRD): the `k` rows that pass whose distance, of its operand `col`,
/// is the least, nearest first and ties by the primary key; `approximate` permits the approximate path (VQ6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nearest {
    /// A distance operand: its column and its `distance`.
    pub col: Operand,
    pub k: ParamRef,
    pub approximate: bool,
}

/// A `limit` node (CU11): at least one of the two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    pub count: Option<ParamRef>,
    pub offset: Option<ParamRef>,
}

/// An aggregate (CU12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    pub func: AggregateFn,
    /// The column or extraction; `None` only for `count`, which then counts the rows.
    pub col: Option<Operand>,
    /// The name of the result column.
    pub name: String,
    /// Where the aggregate is (its entry of `aggregates`).
    pub at: Place,
    /// Where its `as` is.
    pub name_at: Place,
}

/// The function of an aggregate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggregateFn {
    Count,
    Min,
    Max,
    Sum,
    Avg,
}

impl AggregateFn {
    pub fn name(self) -> &'static str {
        match self {
            AggregateFn::Count => "count",
            AggregateFn::Min => "min",
            AggregateFn::Max => "max",
            AggregateFn::Sum => "sum",
            AggregateFn::Avg => "avg",
        }
    }

    pub fn from_name(name: &str) -> Option<AggregateFn> {
        Some(match name {
            "count" => AggregateFn::Count,
            "min" => AggregateFn::Min,
            "max" => AggregateFn::Max,
            "sum" => AggregateFn::Sum,
            "avg" => AggregateFn::Avg,
            _ => return None,
        })
    }
}

/// A comparison of a column with a parameter (CU3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CmpOp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    pub fn name(self) -> &'static str {
        match self {
            CmpOp::Eq => "eq",
            CmpOp::Lt => "lt",
            CmpOp::Le => "le",
            CmpOp::Gt => "gt",
            CmpOp::Ge => "ge",
        }
    }

    pub fn from_name(name: &str) -> Option<CmpOp> {
        Some(match name {
            "eq" => CmpOp::Eq,
            "lt" => CmpOp::Lt,
            "le" => CmpOp::Le,
            "gt" => CmpOp::Gt,
            "ge" => CmpOp::Ge,
            _ => return None,
        })
    }

    /// The comparison that `not` of this one is, for the order comparisons (CU7): `not lt` is `ge`, and so on.
    pub fn negated(self) -> Option<CmpOp> {
        Some(match self {
            CmpOp::Eq => return None,
            CmpOp::Lt => CmpOp::Ge,
            CmpOp::Le => CmpOp::Gt,
            CmpOp::Gt => CmpOp::Le,
            CmpOp::Ge => CmpOp::Lt,
        })
    }
}

/// A text operation of a column with a parameter (TJ2 and TJ3 of the text and JSON conditions PRD): whether the
/// column's value starts with the parameter, or matches it as a `like` pattern, compared by their folded forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextOp {
    Prefix,
    Like,
}

impl TextOp {
    pub fn name(self) -> &'static str {
        match self {
            TextOp::Prefix => "prefix",
            TextOp::Like => "like",
        }
    }

    pub fn from_name(name: &str) -> Option<TextOp> {
        Some(match name {
            "prefix" => TextOp::Prefix,
            "like" => TextOp::Like,
            _ => return None,
        })
    }
}

/// A quantifier over the elements of an array (TJ11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantifier {
    Any,
    All,
}

impl Quantifier {
    pub fn name(self) -> &'static str {
        match self {
            Quantifier::Any => "any",
            Quantifier::All => "all",
        }
    }

    pub fn from_name(name: &str) -> Option<Quantifier> {
        Some(match name {
            "any" => Quantifier::Any,
            "all" => Quantifier::All,
            _ => return None,
        })
    }
}

/// An expression of a predicate (CU3). Each has where its node is in the document.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Cmp {
        op: CmpOp,
        col: Operand,
        value: ParamRef,
        at: Place,
    },
    In {
        col: Operand,
        values: ParamRef,
        at: Place,
    },
    /// A `prefix` or a `like` (TJ2, TJ3).
    Text {
        op: TextOp,
        col: Operand,
        value: ParamRef,
        at: Place,
    },
    IsNull {
        col: Operand,
        at: Place,
    },
    /// Whether the path of its operand is there in the JSON column, also when its value is JSON's `null` (TJ7).
    Exists {
        col: Operand,
        at: Place,
    },
    /// An `any` or an `all` (TJ11): `condition`, its `where`, over each element of the array that `array` gives, a
    /// column with an optional path or, inside another quantifier's `where`, an element operand without a read.
    Quantified {
        quantifier: Quantifier,
        array: Operand,
        condition: Box<Expr>,
        at: Place,
    },
    And {
        args: Vec<Expr>,
        at: Place,
    },
    Or {
        args: Vec<Expr>,
        at: Place,
    },
    Not {
        arg: Box<Expr>,
        at: Place,
    },
}

impl Expr {
    /// Where the expression is.
    pub fn at(&self) -> &Place {
        match self {
            Expr::Cmp { at, .. }
            | Expr::In { at, .. }
            | Expr::Text { at, .. }
            | Expr::IsNull { at, .. }
            | Expr::Exists { at, .. }
            | Expr::Quantified { at, .. }
            | Expr::And { at, .. }
            | Expr::Or { at, .. }
            | Expr::Not { at, .. } => at,
        }
    }

    /// The expression's operation name.
    pub fn op(&self) -> &'static str {
        match self {
            Expr::Cmp { op, .. } => op.name(),
            Expr::In { .. } => "in",
            Expr::Text { op, .. } => op.name(),
            Expr::IsNull { .. } => "is_null",
            Expr::Exists { .. } => "exists",
            Expr::Quantified { quantifier, .. } => quantifier.name(),
            Expr::And { .. } => "and",
            Expr::Or { .. } => "or",
            Expr::Not { .. } => "not",
        }
    }

    /// The operand of a leaf (a comparison, `in`, `prefix`, `like`, `is_null` or `exists`), or the array of a
    /// quantifier.
    pub fn operand(&self) -> Option<&Operand> {
        match self {
            Expr::Cmp { col, .. }
            | Expr::In { col, .. }
            | Expr::Text { col, .. }
            | Expr::IsNull { col, .. }
            | Expr::Exists { col, .. }
            | Expr::Quantified { array: col, .. } => Some(col),
            Expr::And { .. } | Expr::Or { .. } | Expr::Not { .. } => None,
        }
    }
}

/// The JSON Pointers of the nodes of a chain, root first: the root is `/root` and each `input` goes one level down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodePaths {
    pub scan: String,
    pub filter: Option<String>,
    pub aggregate: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<String>,
    pub project: Option<String>,
    pub nearest: Option<String>,
}

impl Chain {
    /// The paths of its nodes in a document in the order of CU2.
    pub fn paths(&self) -> NodePaths {
        let mut path = String::from("/root");
        let mut next = |present: bool| {
            present.then(|| {
                let at = path.clone();
                path.push_str("/input");
                at
            })
        };
        let (project, nearest, limit, sort, aggregate) = match &self.output {
            Output::Rows {
                sort,
                limit,
                project,
                nearest,
            } => {
                let project = next(project.is_some());
                let nearest = next(nearest.is_some());
                let limit = next(limit.is_some());
                let sort = next(sort.is_some());
                (project, nearest, limit, sort, None)
            }
            Output::Aggregate(_) => (None, None, None, None, next(true)),
        };
        let filter = next(self.filter.is_some());
        NodePaths {
            scan: path,
            filter,
            aggregate,
            sort,
            limit,
            project,
            nearest,
        }
    }
}
