//! A bound plan as the paths of a query (PE4, PE6 of the plans and explain PRD): the intervals of its scans as the
//! leaves and keyed paths the planner of 17.1 reads, and the plans of a query's shape lowered onto that query's stages,
//! so that they run as fast as it does.
//!
//! A plan is lowered when its shape is one of a query's chain: from the root, an optional `project`; then an `aggregate`,
//! or an optional `limit` over an optional `sort`; then an optional `filter`; then a `table_scan`, an `index_scan`, or a
//! `key_lookup` over an `index_scan`, with one interval. Its query is the conjunction of the interval's leaves and the
//! filter's, its access path the interval's ([`Candidates::lowered`]). Explaining a query writes the inverse: the path
//! it chose as a plan of this shape, which lowers onto the same path. Every other plan runs in the general executor
//! ([`tree`](super::tree)).

use std::sync::Arc;

use crate::table::TableSchema;

use super::bind::{Bound as BoundQuery, BoundColumn, BoundKey, BoundOutput, Pred};
use super::bind_plan::{BoundEq, BoundNode, BoundOp, BoundPlan, BoundRange, BoundScan};
use super::compare::ColumnKind;
use super::model::{CmpOp, NodePaths};
use super::plan::{Access, Candidates, Keyed, Point, entry_map, key_columns};

/// A slot of an execution's lists: the parameter whose list it holds and the kind it is normalized for (CU7).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Slot {
    pub param: usize,
    pub kind: ColumnKind,
}

/// The list slots of a bound plan's filters, in their numbering: the kind of each `in`'s column in its filter's input.
pub(crate) fn filter_slots(plan: &BoundPlan) -> Vec<Slot> {
    fn walk(op: &BoundOp, out: &mut Vec<Option<Slot>>) {
        if let BoundNode::Filter { predicate, input } = &op.node {
            fn ins(pred: &Pred, input: &BoundOp, out: &mut Vec<Option<Slot>>) {
                match pred {
                    Pred::In {
                        col, param, list, ..
                    } => {
                        if out.len() <= *list {
                            out.resize(*list + 1, None);
                        }
                        out[*list] = Some(Slot {
                            param: *param,
                            kind: input.output[*col].kind,
                        });
                    }
                    Pred::Not(arg) => ins(arg, input, out),
                    Pred::And(args) | Pred::Or(args) => {
                        args.iter().for_each(|a| ins(a, input, out))
                    }
                    Pred::Cmp { .. } | Pred::IsNull { .. } => {}
                }
            }
            ins(predicate, input, out);
        }
        for input in inputs(op) {
            walk(input, out);
        }
    }
    let mut out = vec![None; plan.lists];
    walk(&plan.root, &mut out);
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
        | BoundNode::TopK { input, .. } => std::slice::from_ref(&**input),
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
    let key = key_columns(columns, schema, index);
    let unique = index.is_none_or(|i| schema.indexes()[i].unique);
    let name = index.map(|i| (i, schema.indexes()[i].name.as_str()));
    let covering = index
        .filter(|_| covering)
        .map(|i| entry_map(columns, schema, i));
    scan.ranges
        .iter()
        .map(|range| {
            interval(
                range,
                scan,
                &key,
                name,
                unique,
                covering.clone(),
                columns,
                slots,
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn interval(
    range: &BoundRange,
    scan: &BoundScan,
    key: &[(usize, crate::table::key::KeyColumn)],
    index: Option<(usize, &str)>,
    unique: bool,
    covering: Option<Vec<usize>>,
    columns: &[BoundColumn],
    slots: &mut Vec<Slot>,
) -> Interval {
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
                    kind: columns[col].kind,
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
                empty |= !columns[col].nullable;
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
    let next = range.eq.len();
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
    let whole = consumed.len() == leaves.len();
    let keyed = (!empty).then(|| {
        Keyed::new(
            index,
            unique,
            key.to_vec(),
            prefix,
            lower,
            upper,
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

/// A plan lowered onto a query's stages: its query, its one candidate, and whether its aggregates are the `count(*)`
/// of a whole `table_scan`, which the table's row count answers (PE8).
#[derive(Debug)]
pub(crate) struct Lowered {
    pub query: BoundQuery,
    pub candidates: Candidates,
    pub count_rows: bool,
    /// The list slots of the plan: its filter's, then its interval's.
    pub slots: Vec<Slot>,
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
        Pred::IsNull { col } => Pred::IsNull {
            col: positions[*col],
        },
        Pred::Not(arg) => Pred::Not(Box::new(remap(arg, positions))),
        Pred::And(args) => Pred::And(args.iter().map(|a| remap(a, positions)).collect()),
        Pred::Or(args) => Pred::Or(args.iter().map(|a| remap(a, positions)).collect()),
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
    let mut paths = NodePaths {
        scan: String::new(),
        filter: None,
        aggregate: None,
        sort: None,
        limit: None,
        project: None,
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
    let unbounded = range.eq.is_empty() && range.lower.is_empty() && range.upper.is_empty();
    let access = if index.is_none() && unbounded {
        Access::FullScan {
            reverse: scan.backward,
        }
    } else {
        Access::Keyed(keyed)
    };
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
    let count_rows = index.is_none() && unbounded && predicate.is_none();
    let output = match aggregates {
        Some(a) => BoundOutput::Aggregate(a),
        None => BoundOutput::Rows {
            sort,
            count,
            offset,
            project: root?.into(),
        },
    };
    let scan_path: Arc<str> = paths.scan.as_str().into();
    let query = BoundQuery {
        table_id: plan.table_id,
        schema_state: plan.schema_state,
        index_state: plan.index_state,
        columns: plan.columns.clone(),
        kinds: plan.columns.iter().map(|c| c.kind).collect(),
        predicate,
        lists: slots.len(),
        output,
        params: plan.params.clone(),
        result: Arc::clone(&plan.result),
        used: Vec::new(),
        paths,
        scan_path,
    };
    let candidates = Candidates::lowered(&query, schema, access);
    Some(Lowered {
        query,
        candidates,
        count_rows,
        slots,
    })
}
