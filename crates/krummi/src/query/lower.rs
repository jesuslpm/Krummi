//! A bound plan as the paths of a query (PE4, PE6 of the plans and explain PRD): the intervals of its scans as the
//! leaves and keyed paths the planner of 17.1 reads, and the plans of a query's shape lowered onto that query's stages,
//! so that they run as fast as it does.
//!
//! A plan is lowered when its shape is one of a query's chain: from the root, an optional `project`; then an `aggregate`,
//! or an optional `limit` over an optional `sort`; then an optional `filter`; then a `table_scan`, an `index_scan`, or a
//! `key_lookup` over an `index_scan`, with one interval. Its query is the conjunction of the interval's leaves and the
//! filter's, its access path the interval's ([`Candidates::lowered`]). Explaining a query writes the inverse: the path
//! it chose as a plan of this shape, which lowers onto the same path.
//!
//! The same chain over a `key_lookup` of the key set of a query's union or intersection (a `key_union` of two or more
//! scans, or a `key_intersect` of two, each with one interval) runs on the stages of its query too, over that
//! `key_lookup` read as the general executor reads it: the key set a query's union and intersection spill to
//! ([`KeySet`](super::keyset::KeySet)), which gives the keys in the ascending order PE3 fixes, and the lookup of their
//! rows. Every other plan runs in the general executor ([`tree`](super::tree)).

use std::sync::Arc;

use crate::table::TableSchema;
use crate::table::key::KeyColumn;

use super::bind::{
    Bound as BoundQuery, BoundAggregate, BoundColumn, BoundKey, BoundOutput, Pred, TextTest,
};
use super::bind_plan::{BoundEq, BoundNode, BoundOp, BoundPlan, BoundRange, BoundScan};
use super::compare::ColumnKind;
use super::model::{CmpOp, NodePaths};
use super::plan::{Access, Candidates, Keyed, Point, entry_map, key_columns, property_columns};
use super::tree::Template;

/// A slot of an execution's lists: the parameter whose list it holds and the kind it is normalized for (CU7).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Slot {
    pub param: usize,
    pub kind: ColumnKind,
}

/// The list slots of a bound plan's filters, in their numbering: the kind of each `in`'s column in its filter's input.
pub(crate) fn filter_slots(plan: &BoundPlan) -> Vec<Slot> {
    fn walk(op: &BoundOp, plan: &BoundPlan, out: &mut Vec<Option<Slot>>) {
        if let BoundNode::Filter { predicate, input } = &op.node {
            fn ins(pred: &Pred, input: &BoundOp, plan: &BoundPlan, out: &mut Vec<Option<Slot>>) {
                match pred {
                    Pred::In {
                        col, param, list, ..
                    } => {
                        if out.len() <= *list {
                            out.resize(*list + 1, None);
                        }
                        out[*list] = Some(Slot {
                            param: *param,
                            kind: plan.kind(input, *col),
                        });
                    }
                    Pred::Not(arg) | Pred::Quantified { condition: arg, .. } => {
                        ins(arg, input, plan, out)
                    }
                    Pred::And(args) | Pred::Or(args) => {
                        args.iter().for_each(|a| ins(a, input, plan, out))
                    }
                    Pred::Cmp { .. }
                    | Pred::Text { .. }
                    | Pred::IsNull { .. }
                    | Pred::Exists { .. } => {}
                }
            }
            ins(predicate, input, plan, out);
        }
        for input in inputs(op) {
            walk(input, plan, out);
        }
    }
    let mut out = vec![None; plan.lists];
    walk(&plan.root, plan, &mut out);
    out.into_iter()
        .map(|s| s.expect("a slot of each in"))
        .collect()
}

/// The inputs of a bound operator, in document order.
pub(crate) fn inputs(op: &BoundOp) -> &[BoundOp] {
    match &op.node {
        BoundNode::TableScan(_) | BoundNode::IndexScan { .. } => &[],
        BoundNode::KeyLookup { input, .. }
        | BoundNode::Filter { input, .. }
        | BoundNode::Project { input, .. }
        | BoundNode::Sort { input, .. }
        | BoundNode::Limit { input, .. }
        | BoundNode::Aggregate { input, .. }
        | BoundNode::TopK { input, .. }
        | BoundNode::Nearest { input, .. } => std::slice::from_ref(&**input),
        BoundNode::KeyUnion { inputs, .. } | BoundNode::KeyIntersect { inputs, .. } => inputs,
    }
}

/// An interval of a scan as a query reads it: its leaves over the table's positions (`eq` as `=`, `in` or `is_null`, the
/// bounds as comparisons) and the keyed path that holds at least the rows they make true.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Interval {
    pub leaves: Vec<Pred>,
    /// `None` when no entry can be in it: `is_null` on a column without nulls.
    pub keyed: Option<Keyed>,
    /// Whether the keyed path expresses every leaf, so that only inexact values of an execution leave a filter.
    pub whole: bool,
    /// The list slots of its `eq`, whose product of lengths is its count of points (PE6).
    pub lists: Vec<usize>,
}

/// The positions in the rows of the properties of the elements of a multi-entry index that `scan`, over the index at
/// `index`, reads, in key order: its key's columns after the index's ordinary ones (TJ14 of the text and JSON
/// conditions PRD); none for another index or the primary key.
pub(crate) fn properties(
    scan: &BoundScan,
    index: Option<usize>,
    schema: &TableSchema,
) -> Vec<usize> {
    let Some(ix) = index.map(|i| &schema.indexes()[i]) else {
        return Vec::new();
    };
    let count = ix.elements.as_ref().map_or(0, |e| e.keys.len());
    (scan.key[ix.key.len()..ix.key.len() + count].iter())
        .map(|k| k.column)
        .collect()
}

/// The key columns of the primary key, or of the index at `index` with the properties of a multi-entry index's
/// elements at `properties`, as [`key_columns`] and [`property_columns`] give them.
pub(crate) fn scan_key_columns(
    columns: &[BoundColumn],
    schema: &TableSchema,
    index: Option<usize>,
    properties: &[usize],
) -> Vec<(usize, KeyColumn)> {
    let mut key = key_columns(columns, schema, index);
    if let Some(i) = index {
        key.extend(property_columns(schema, i, properties));
    }
    key
}

/// A scan of a plan: the index it reads and its intervals translated, their lists in slots from `slots`. `covering`
/// says whether an index scan reads its entries (else the rows through them).
pub(crate) fn intervals(
    scan: &BoundScan,
    index: Option<usize>,
    columns: &[BoundColumn],
    schema: &TableSchema,
    covering: bool,
    slots: &mut Vec<Slot>,
) -> Vec<Interval> {
    let properties = properties(scan, index, schema);
    let key = scan_key_columns(columns, schema, index, &properties);
    let path_kind = PathKind {
        unique: index.is_none_or(|i| schema.indexes()[i].unique),
        multi_entry: !properties.is_empty(),
    };
    let name = index.map(|i| (i, schema.indexes()[i].name.as_str()));
    let covering = index
        .filter(|_| covering)
        .map(|i| entry_map(columns, schema, i, &properties));
    scan.ranges
        .iter()
        .map(|range| {
            interval(
                range,
                scan,
                &key,
                name,
                path_kind,
                covering.clone(),
                columns,
                slots,
            )
        })
        .collect()
}

/// The kind of the path of a scan's intervals.
#[derive(Debug, Clone, Copy)]
struct PathKind {
    /// Whether it is a unique index's or the primary key's.
    unique: bool,
    /// Whether it is a multi-entry index's (TJ14 of the text and JSON conditions PRD).
    multi_entry: bool,
}

/// An interval of `scan` over `key`, through a path of the kind `path_kind`.
#[allow(clippy::too_many_arguments)]
fn interval(
    range: &BoundRange,
    scan: &BoundScan,
    key: &[(usize, KeyColumn)],
    index: Option<(usize, &str)>,
    path_kind: PathKind,
    covering: Option<Vec<usize>>,
    columns: &[BoundColumn],
    slots: &mut Vec<Slot>,
) -> Interval {
    // The kind and the nulls of the key column at `i`, at `col` of the rows: a table's column, or past them a property
    // of the elements of a multi-entry index, which its key column describes.
    let kind = |i: usize, col: usize| match columns.get(col) {
        Some(c) => (c.kind, c.nullable),
        None => {
            let (_, k) = &key[i];
            let kind = ColumnKind {
                ty: k.ty,
                collation: k.collation,
            };
            (kind, k.nullable)
        }
    };
    let mut leaves = Vec::new();
    let mut prefix = Vec::new();
    let mut consumed = Vec::new();
    let mut lists = Vec::new();
    let mut empty = false;
    for (i, eq) in range.eq.iter().enumerate() {
        let col = scan.key[i].column;
        let (leaf, point) = match *eq {
            BoundEq::Param { param, list: false } => (
                Pred::Cmp {
                    op: CmpOp::Eq,
                    col,
                    param,
                },
                Point::Param(param),
            ),
            BoundEq::Param { param, list: true } => {
                let slot = slots.len();
                slots.push(Slot {
                    param,
                    kind: kind(i, col).0,
                });
                lists.push(slot);
                let path = range.path.clone();
                let leaf = Pred::In {
                    col,
                    param,
                    list: slot,
                    path,
                };
                (leaf, Point::List(slot))
            }
            BoundEq::IsNull => {
                // A column without nulls has no entry with one (PE6).
                empty |= !kind(i, col).1;
                (Pred::IsNull { col }, Point::Null)
            }
        };
        // The primary key's columns after an index's own are no part of its prefix: they stay leaves.
        if i < key.len() {
            consumed.push(leaves.len());
            prefix.push(point);
        }
        leaves.push(leaf);
    }
    // The column the bounds and the text member test. Binding rejects them when `eq` fixes the whole scan key, its
    // index's columns and the primary key's after them (PE6), so `scan.key[next]` exists whenever they do; only a
    // column of the index's own key (`next < key.len()`) bounds the interval, a later one stays a leaf.
    let next = range.eq.len();
    debug_assert!(
        next < scan.key.len()
            || (range.lower.is_empty() && range.upper.is_empty() && range.text.is_none()),
        "binding leaves a column for the bounds"
    );
    let (mut lower, mut upper) = (Vec::new(), Vec::new());
    for (bounds, is_lower) in [(&range.lower, true), (&range.upper, false)] {
        for b in bounds {
            let op = match (is_lower, b.inclusive) {
                (true, true) => CmpOp::Ge,
                (true, false) => CmpOp::Gt,
                (false, true) => CmpOp::Le,
                (false, false) => CmpOp::Lt,
            };
            if next < key.len() {
                consumed.push(leaves.len());
                let side = if is_lower { &mut lower } else { &mut upper };
                side.push((b.param, b.inclusive));
            }
            leaves.push(Pred::Cmp {
                op,
                col: scan.key[next].column,
                param: b.param,
            });
        }
    }
    // The start of the values of the next column (TJ14): a `like_prefix` holds those that start with its pattern's
    // literal part, which its leaf tests.
    let mut text = None;
    if let Some(t) = range.text {
        let op = if t.like {
            TextTest::LikePrefix
        } else {
            TextTest::Prefix
        };
        if next < key.len() {
            consumed.push(leaves.len());
            text = Some(t);
        }
        leaves.push(Pred::Text {
            op,
            col: scan.key[next].column,
            param: t.param,
        });
    }
    let whole = consumed.len() == leaves.len();
    let keyed = (!empty).then(|| {
        Keyed::new(
            index,
            path_kind.unique,
            path_kind.multi_entry,
            key.to_vec(),
            prefix,
            lower,
            upper,
            text,
            scan.backward,
            covering,
            consumed,
        )
    });
    Interval {
        leaves,
        keyed,
        whole,
        lists,
    }
}

/// A plan lowered onto a query's stages: its query, where its rows come from, and whether its aggregates are the
/// `count(*)` of a whole `table_scan`, which the table's row count answers (PE8).
#[derive(Debug)]
pub(crate) struct Lowered {
    pub query: BoundQuery,
    pub rows: LoweredRows,
    pub count_rows: bool,
    /// The list slots of the plan: its filter's, then its intervals'.
    pub slots: Vec<Slot>,
}

/// Where the rows of a lowered plan come from.
#[derive(Debug)]
pub(crate) enum LoweredRows {
    /// A query's access path: its one candidate.
    Path(Candidates),
    /// The `key_lookup` of a key set, read by the general executor, and how `stages over` names it.
    KeySet {
        template: Template,
        description: String,
    },
}

/// A key set a query's union or intersection reads, whose `key_lookup` runs on a query's stages: a `key_union` of two
/// or more scans, or a `key_intersect` of two, each with one interval.
struct QueryKeySet<'p> {
    union: bool,
    /// Each scan: the index it reads, `None` for the primary key, and whether it reads backward.
    scans: Vec<(Option<&'p str>, bool)>,
}

impl<'p> QueryKeySet<'p> {
    /// `op` as such a key set, if it is one.
    fn of(op: &'p BoundOp) -> Option<QueryKeySet<'p>> {
        let (union, inputs) = match &op.node {
            BoundNode::KeyUnion { inputs, .. } if inputs.len() >= 2 => (true, inputs),
            BoundNode::KeyIntersect { inputs, .. } if inputs.len() == 2 => (false, inputs),
            _ => return None,
        };
        let scans = (inputs.iter())
            .map(|input| match &input.node {
                BoundNode::TableScan(scan) if scan.ranges.len() == 1 => Some((None, scan.backward)),
                BoundNode::IndexScan { index, scan, .. } if scan.ranges.len() == 1 => {
                    Some((Some(&**index), scan.backward))
                }
                _ => None,
            })
            .collect::<Option<_>>()?;
        Some(QueryKeySet { union, scans })
    }

    /// How `stages over` names it.
    fn description(&self) -> String {
        let (name, between) = match self.union {
            true => ("key union", ", "),
            false => ("key intersection", " and "),
        };
        let scans: Vec<String> = (self.scans.iter())
            .map(|(index, backward)| {
                let name = match index {
                    Some(index) => format!("index {index}"),
                    None => "primary key".to_owned(),
                };
                let backward = if *backward { " backward" } else { "" };
                format!("{name}{backward}")
            })
            .collect();
        format!("{name} of {}", scans.join(between))
    }
}

/// The table's position of each column `op` gives: lowered plans give only the table's columns.
fn table_positions(op: &BoundOp) -> Option<Vec<usize>> {
    op.output.iter().map(|c| c.table).collect()
}

/// `pred`, whose columns are positions in an operator's input, with the table's positions of `input`'s columns.
pub(crate) fn remap(pred: &Pred, positions: &[usize]) -> Pred {
    match pred {
        Pred::Cmp { op, col, param } => Pred::Cmp {
            op: *op,
            col: positions[*col],
            param: *param,
        },
        Pred::In {
            col,
            param,
            list,
            path,
        } => Pred::In {
            col: positions[*col],
            param: *param,
            list: *list,
            path: path.clone(),
        },
        Pred::Text { op, col, param } => Pred::Text {
            op: *op,
            col: positions[*col],
            param: *param,
        },
        Pred::IsNull { col } => Pred::IsNull {
            col: positions[*col],
        },
        Pred::Exists { col, path } => Pred::Exists {
            col: positions[*col],
            path: path.clone(),
        },
        Pred::Not(arg) => Pred::Not(Box::new(remap(arg, positions))),
        Pred::Quantified {
            quantifier,
            array,
            condition,
        } => Pred::Quantified {
            quantifier: *quantifier,
            array: positions[*array],
            condition: Box::new(remap(condition, positions)),
        },
        Pred::And(args) => Pred::And(args.iter().map(|a| remap(a, positions)).collect()),
        Pred::Or(args) => Pred::Or(args.iter().map(|a| remap(a, positions)).collect()),
    }
}

/// Calls `f` with the position of each column `pred` reads, as [`remap`] maps them, up to its first error.
pub(crate) fn each_position<F>(pred: &Pred, f: &mut F) -> crate::Result<()>
where
    F: FnMut(usize) -> crate::Result<()>,
{
    match pred {
        Pred::Cmp { col, .. }
        | Pred::In { col, .. }
        | Pred::Text { col, .. }
        | Pred::IsNull { col }
        | Pred::Exists { col, .. } => f(*col),
        Pred::Not(arg) => each_position(arg, f),
        Pred::Quantified {
            array, condition, ..
        } => {
            f(*array)?;
            each_position(condition, f)
        }
        Pred::And(args) | Pred::Or(args) => args.iter().try_for_each(|a| each_position(a, f)),
    }
}

/// The sort keys `keys`, over positions of an input, with `positions`.
pub(crate) fn remap_keys(keys: &[BoundKey], positions: &[usize]) -> Vec<BoundKey> {
    keys.iter()
        .map(|k| BoundKey {
            col: positions[k.col],
            ..*k
        })
        .collect()
}

/// `plan` lowered onto a query's stages over `schema`, when its shape is one of a query's (see the module).
pub(crate) fn lower(plan: &BoundPlan, schema: &TableSchema) -> Option<Lowered> {
    // A plan with extractions runs in the general executor, which reads them past the table's columns.
    if !plan.extractions.is_empty() {
        return None;
    }
    let mut paths = NodePaths {
        scan: String::new(),
        filter: None,
        aggregate: None,
        sort: None,
        limit: None,
        project: None,
        nearest: None,
    };
    let mut op = &plan.root;
    let root = table_positions(op);
    if let BoundNode::Project { input, .. } = &op.node {
        paths.project = Some(op.path.to_string());
        op = input;
    }
    let mut aggregates = None;
    let (mut sort, mut count, mut offset) = (Vec::new(), None, None);
    match &op.node {
        BoundNode::Aggregate {
            aggregates: a,
            input,
        } if paths.project.is_none() => {
            paths.aggregate = Some(op.path.to_string());
            let positions = table_positions(input)?;
            aggregates = Some(
                a.iter()
                    .map(|a| {
                        let mut a = a.clone();
                        a.col = a.col.map(|c| positions[c]);
                        a
                    })
                    .collect::<Vec<_>>(),
            );
            op = input;
        }
        _ => {
            if let BoundNode::Limit {
                count: c,
                offset: o,
                input,
            } = &op.node
            {
                paths.limit = Some(op.path.to_string());
                (count, offset) = (*c, *o);
                op = input;
            }
            if let BoundNode::Sort { keys, input } = &op.node {
                paths.sort = Some(op.path.to_string());
                sort = remap_keys(keys, &table_positions(input)?);
                op = input;
            }
        }
    }
    let mut filter = None;
    if let BoundNode::Filter { predicate, input } = &op.node {
        paths.filter = Some(op.path.to_string());
        filter = Some(remap(predicate, &table_positions(input)?));
        op = input;
    }
    // A key set's lookup: its rows are the `key_lookup`'s, with nothing to filter but the filter's.
    if let BoundNode::KeyLookup { input, .. } = &op.node
        && let Some(key_set) = QueryKeySet::of(input)
    {
        let description = key_set.description();
        paths.scan = op.path.to_string();
        let template = Template::of(plan, op, schema);
        let slots = template.slots.clone();
        let rows = LoweredRows::KeySet {
            template,
            description,
        };
        let output = output(aggregates, sort, count, offset, root)?;
        let query = query(plan, Vec::new(), filter, output, slots.len(), paths);
        return Some(Lowered {
            query,
            rows,
            count_rows: false,
            slots,
        });
    }
    let mut fetch = None;
    if let BoundNode::KeyLookup { input, .. } = &op.node {
        fetch = Some(op.path.clone());
        op = input;
    }
    let (scan, index) = match &op.node {
        BoundNode::TableScan(scan) if fetch.is_none() => (scan, None),
        BoundNode::IndexScan { index, scan, .. } => (
            scan,
            Some(schema.indexes().iter().position(|i| &i.name == index)?),
        ),
        _ => return None,
    };
    let [range] = scan.ranges.as_slice() else {
        return None;
    };
    paths.scan = fetch.as_deref().unwrap_or(&op.path).to_string();
    let mut slots = filter_slots(plan);
    let mut interval = intervals(
        scan,
        index,
        &plan.columns,
        schema,
        fetch.is_none(),
        &mut slots,
    );
    let Interval { leaves, keyed, .. } = interval.pop().expect("one interval");
    let keyed = keyed?;
    let unbounded = range.is_whole();
    let access = if index.is_none() && unbounded {
        Access::FullScan {
            reverse: scan.backward,
        }
    } else {
        Access::Keyed(keyed)
    };
    let output = output(aggregates, sort, count, offset, root)?;
    let query = query(plan, leaves, filter, output, slots.len(), paths);
    let count_rows = index.is_none() && unbounded && query.predicate.is_none();
    let candidates = Candidates::lowered(&query, schema, access);
    Some(Lowered {
        query,
        rows: LoweredRows::Path(candidates),
        count_rows,
        slots,
    })
}

/// The output of a lowered plan: its aggregates, or its rows sorted, cut and projected onto `project`, the table's
/// positions of its root's columns, which a query's rows need.
fn output(
    aggregates: Option<Vec<BoundAggregate>>,
    sort: Vec<BoundKey>,
    count: Option<usize>,
    offset: Option<usize>,
    project: Option<Vec<usize>>,
) -> Option<BoundOutput> {
    Some(match aggregates {
        Some(a) => BoundOutput::Aggregate(a),
        None => BoundOutput::Rows {
            sort,
            count,
            offset,
            project: project?.into(),
            nearest: None,
            through: None,
        },
    })
}

/// The query of a lowered plan: the conjunction of `leaves` and `filter`, with `output`, `lists` list slots and the
/// paths of its stages.
fn query(
    plan: &BoundPlan,
    leaves: Vec<Pred>,
    filter: Option<Pred>,
    output: BoundOutput,
    lists: usize,
    paths: NodePaths,
) -> BoundQuery {
    let mut conjunction = leaves;
    match filter {
        Some(Pred::And(args)) => conjunction.extend(args),
        Some(pred) => conjunction.push(pred),
        None => {}
    }
    let predicate = match conjunction.len() {
        0 => None,
        1 => conjunction.pop(),
        _ => Some(Pred::And(conjunction)),
    };
    let scan_path: Arc<str> = paths.scan.as_str().into();
    BoundQuery {
        table_id: plan.table_id,
        schema_state: plan.schema_state,
        index_state: plan.index_state,
        columns: plan.columns.clone(),
        kinds: plan.columns.iter().map(|c| c.kind).collect(),
        extractions: Arc::default(),
        predicate,
        lists,
        output,
        params: plan.params.clone(),
        result: Arc::clone(&plan.result),
        used: Vec::new(),
        paths,
        scan_path,
    }
}
