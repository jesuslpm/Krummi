//! The typed plan of a `plan/1` document (PE2–PE6 of the plans and explain PRD): the identities it pins in `refs`, the
//! declarations of its parameters and a free tree of operators.
//!
//! The documents crate reads a plan into a [`Plan`] after its syntax and structure phases, and writes one back in
//! Krummi's form; the engine binds it, checks its types and its invariants ([`validate_plan`](super::validate_plan)).
//! As in a [`Query`](super::Query), every reference keeps the JSON Pointer of the document it came from and its place in
//! the reading order, for the errors (CU19).

use super::model::{
    Aggregate, ColumnRef, Expr, Limit, Operand, Param, ParamRef, Place, Projected, SortKey,
};

/// A plan: `plan/1` without its kind and version.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The tables it uses with the identities it pins; exactly one in 17.2.
    pub refs: Vec<TableRef>,
    /// The declarations of its parameters, in order.
    pub params: Vec<Param>,
    /// The root operator.
    pub root: Operator,
    /// Whether it reads a multi-entry index (TJ14 of the text and JSON conditions PRD), which Krummi learns when it
    /// prepares it, or writes it from a query's path, and which makes it a `plan/1.1`: false as a reader reads it.
    pub multi_entry: bool,
}

/// An entry of `refs` (PE2): a table with its identity, its schema state and version, and the identities of the
/// columns and indexes the plan uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRef {
    pub table: String,
    pub id: u64,
    pub schema_state: u64,
    pub schema_version: u64,
    /// The columns, in the order of their names' bytes.
    pub columns: Vec<Pinned>,
    /// The indexes, in the order of their names' bytes.
    pub indexes: Vec<Pinned>,
    /// Where the entry is; its members are at `{path}/id`, `{path}/schema_state` and so on.
    pub at: Place,
}

/// A name pinned to an identity in `refs`, with where its member is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub name: String,
    pub id: u64,
    pub at: Place,
}

/// A reference to a table or an index by its name, where the document has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRef {
    pub name: String,
    pub at: Place,
}

/// An operator of a plan, with where its object is.
#[derive(Debug, Clone, PartialEq)]
pub struct Operator {
    pub op: Op,
    pub at: Place,
}

/// The operators of 17.2 (PE3), each with its members and its input or inputs.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Reads the table by its primary key; `source` names the table.
    TableScan(Scan),
    /// Reads the entries of an index; `source` names the index.
    IndexScan(Scan),
    /// For each row of its input, the table's row with its primary key.
    KeyLookup {
        table: NameRef,
        cols: Vec<ColumnRef>,
        input: Box<Operator>,
    },
    Filter {
        predicate: Expr,
        input: Box<Operator>,
    },
    Project {
        columns: Vec<Projected>,
        input: Box<Operator>,
    },
    Sort {
        keys: Vec<SortKey>,
        input: Box<Operator>,
    },
    Limit {
        limit: Limit,
        input: Box<Operator>,
    },
    Aggregate {
        aggregates: Vec<Aggregate>,
        input: Box<Operator>,
    },
    /// The `k` rows after `offset` (zero when it is missing) in the order of `keys`, the ties broken by the primary key.
    TopK {
        keys: Vec<SortKey>,
        k: ParamRef,
        offset: Option<ParamRef>,
        input: Box<Operator>,
    },
    /// The `k` rows of its input whose distance `col` has least, each primary key once, ascending by that distance with
    /// the ties broken by the primary key (VQ5, VQ8 of the vectors in queries PRD); `col` is an operand with a distance.
    /// With `index`, the name of a vector index it may search by (VQ6).
    Nearest {
        col: Operand,
        k: ParamRef,
        index: Option<NameRef>,
        input: Box<Operator>,
    },
    /// The primary keys any of its inputs gives, once each, in ascending order of the key.
    KeyUnion {
        inputs: Vec<Operator>,
    },
    /// The primary keys all of its inputs give, once each, in ascending order of the key.
    KeyIntersect {
        inputs: Vec<Operator>,
    },
}

impl Op {
    /// The operator's name, its `op`.
    pub fn name(&self) -> &'static str {
        match self {
            Op::TableScan(_) => "table_scan",
            Op::IndexScan(_) => "index_scan",
            Op::KeyLookup { .. } => "key_lookup",
            Op::Filter { .. } => "filter",
            Op::Project { .. } => "project",
            Op::Sort { .. } => "sort",
            Op::Limit { .. } => "limit",
            Op::Aggregate { .. } => "aggregate",
            Op::TopK { .. } => "top_k",
            Op::Nearest { .. } => "nearest",
            Op::KeyUnion { .. } => "key_union",
            Op::KeyIntersect { .. } => "key_intersect",
        }
    }

    /// Its inputs, in order: none for a scan, one or, for `key_union` and `key_intersect`, two or more.
    pub fn inputs(&self) -> &[Operator] {
        match self {
            Op::TableScan(_) | Op::IndexScan(_) => &[],
            Op::KeyLookup { input, .. }
            | Op::Filter { input, .. }
            | Op::Project { input, .. }
            | Op::Sort { input, .. }
            | Op::Limit { input, .. }
            | Op::Aggregate { input, .. }
            | Op::TopK { input, .. }
            | Op::Nearest { input, .. } => std::slice::from_ref(&**input),
            Op::KeyUnion { inputs } | Op::KeyIntersect { inputs } => inputs,
        }
    }
}

/// The members of a `table_scan` or an `index_scan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// The table of a `table_scan`, the index of an `index_scan`.
    pub source: NameRef,
    /// Its intervals, never empty.
    pub ranges: Vec<Range>,
    pub dir: ScanDir,
    /// The columns it gives, in order; possibly none.
    pub cols: Vec<ColumnRef>,
}

/// The direction of a scan in the order of the entries of N5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanDir {
    Forward,
    Backward,
}

impl ScanDir {
    pub fn name(self) -> &'static str {
        match self {
            ScanDir::Forward => "forward",
            ScanDir::Backward => "backward",
        }
    }
}

/// An interval of a scan (PE6). A missing member is an empty list, or `None`: an interval without members is the whole
/// key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// The values of the first columns of the key, one per element.
    pub eq: Vec<EqValue>,
    /// The lower bounds of the next column; the narrowest one counts.
    pub lower: Vec<RangeBound>,
    /// The upper bounds of the next column; the narrowest one counts.
    pub upper: Vec<RangeBound>,
    /// The `string` or `bytes` parameter that the values of the next column start with (TJ14 of the text and JSON
    /// conditions PRD).
    pub prefix: Option<ParamRef>,
    /// The `string` pattern whose literal part, up to its first unescaped wildcard, the values of the next column start
    /// with (TJ14).
    pub like_prefix: Option<ParamRef>,
    /// Where the interval is.
    pub at: Place,
}

impl Range {
    /// The interval without members at `at`: the whole key.
    pub fn whole(at: Place) -> Range {
        Range {
            eq: Vec::new(),
            lower: Vec::new(),
            upper: Vec::new(),
            prefix: None,
            like_prefix: None,
            at,
        }
    }

    /// Whether the interval has no members, so it is the whole key.
    pub fn is_whole(&self) -> bool {
        self.eq.is_empty() && !self.bounds()
    }

    /// Whether the interval bounds the column after its `eq`: by `lower`, `upper`, `prefix` or `like_prefix`.
    pub fn bounds(&self) -> bool {
        !self.lower.is_empty()
            || !self.upper.is_empty()
            || self.prefix.is_some()
            || self.like_prefix.is_some()
    }
}

/// An element of `eq`: a parameter of the column's type or a list of them, or the nulls of the column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EqValue {
    Param(ParamRef),
    /// `{"is_null": true}`, with where it is.
    IsNull(Place),
}

/// A bound of `lower` or `upper`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeBound {
    pub value: ParamRef,
    pub inclusive: bool,
}

impl Plan {
    /// Every reference to a parameter, in no particular order.
    pub fn param_refs(&self) -> Vec<&ParamRef> {
        fn expr<'p>(e: &'p Expr, out: &mut Vec<&'p ParamRef>) {
            match e {
                Expr::Cmp { value, .. }
                | Expr::Text { value, .. }
                | Expr::In { values: value, .. } => out.push(value),
                Expr::IsNull { .. } | Expr::Exists { .. } => {}
                Expr::And { args, .. } | Expr::Or { args, .. } => {
                    args.iter().for_each(|a| expr(a, out))
                }
                Expr::Not { arg, .. } => expr(arg, out),
                Expr::Quantified { condition, .. } => expr(condition, out),
            }
        }
        fn walk<'p>(o: &'p Operator, out: &mut Vec<&'p ParamRef>) {
            match &o.op {
                Op::TableScan(scan) | Op::IndexScan(scan) => {
                    for range in &scan.ranges {
                        out.extend(range.eq.iter().filter_map(|e| match e {
                            EqValue::Param(p) => Some(p),
                            EqValue::IsNull(_) => None,
                        }));
                        out.extend(range.lower.iter().chain(&range.upper).map(|b| &b.value));
                        out.extend(range.prefix.iter().chain(&range.like_prefix));
                    }
                }
                Op::Filter { predicate, .. } => expr(predicate, out),
                Op::Limit { limit, .. } => out.extend(limit.count.iter().chain(&limit.offset)),
                Op::TopK { k, offset, .. } => out.extend(std::iter::once(k).chain(offset)),
                Op::Nearest { col, k, .. } => {
                    out.extend(col.distance.iter().map(|d| &d.to).chain([k]))
                }
                _ => {}
            }
            o.op.inputs().iter().for_each(|i| walk(i, out));
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }
}
