//! The general executor of plans (PE3–PE6, PE8 of the plans and explain PRD): the plans that are not lowered onto a
//! query's stages ([`lower`](super::lower)) run as a tree of [`Source`]s, pulled one row at a time from the root.
//!
//! Each operator keeps the rows of its input as they come (table rows, index entries, or owned values), so that a
//! column is read at the same position all the way up: a column of the table at its position in the schema, a column of
//! an `aggregate` at its position among the aggregates. `project` only changes which positions its parent reads. The
//! sorts of `sort`, `top_k`, `key_union` and `key_intersect` are the [`Sorter`] of the queries, with its memory budget and
//! its spill; the filters, the aggregates and the comparisons are the queries' own.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use krummi_pager::QueryError;

use crate::table::key::KeyColumn;
use crate::table::projection::RowColumns;
use crate::table::value::{ColumnType, Value};
use crate::table::{Direction, Nulls, TableSchema};
use crate::{Error, Result};

use super::access::TableAccess;
use super::bind::{BoundAggregate, BoundColumn, BoundKey, Pred, ResultColumn};
use super::bind_plan::{BoundNode, BoundOp, BoundPlan, OutColumn};
use super::compare::ColumnKind;
use super::cursor::SortedRows;
use super::exec::{Accumulator, Arg, Columns, Control, Predicate, RawRow};
use super::limits::ExecutionBudgets;
use super::lower::{Interval, Slot, filter_slots, intervals, remap, remap_keys};
use super::model::AggregateFn;
use super::plan::{Source, key_columns, keyed_source, ranges};
use super::sort::{Sorter, SpillPlace};

/// The bytes a merged scan keeps for each interval's next entry beyond its key.
const HEAD_OVERHEAD: u64 = 64;

/// A plan compiled for the general executor: its tree, the position of each column of its result in the rows of its
/// root, and the list slots of its filters and intervals.
#[derive(Debug)]
pub(crate) struct Template {
    root: Node,
    pub layout: Arc<[usize]>,
    pub slots: Vec<Slot>,
}

/// An operator of the tree, with the positions of its columns in its input's rows.
#[derive(Debug)]
enum Node {
    Scan {
        path: Arc<str>,
        intervals: Vec<Interval>,
        /// The columns of its entries' key, for merging its intervals: the index's key, then the primary key's other
        /// columns; or the primary key.
        order: Vec<(usize, KeyColumn)>,
        /// The entry position of each of the table's positions, for an index's entries.
        entries: Option<Vec<usize>>,
        backward: bool,
    },
    KeyLookup {
        path: Arc<str>,
        key: Vec<usize>,
        input: Box<Node>,
    },
    Filter {
        pred: Pred,
        kinds: Arc<[ColumnKind]>,
        input: Box<Node>,
    },
    Limit {
        count: Option<usize>,
        offset: Option<usize>,
        input: Box<Node>,
    },
    /// A `sort`, or a `top_k` with `k` and `offset`: the rows of the window it keeps.
    Sort {
        path: Arc<str>,
        keys: Vec<(usize, KeyColumn)>,
        project: Arc<[usize]>,
        /// The `count` and `offset` of a `limit` over it, or the `k` and `offset` of a `top_k`.
        window: Option<(Option<usize>, Option<usize>)>,
        top_k: bool,
        input: Box<Node>,
    },
    Aggregate {
        aggregates: Vec<BoundAggregate>,
        kinds: Arc<[ColumnKind]>,
        result: Vec<ResultColumn>,
        /// The path of a whole `table_scan` whose rows its `count`s alone count, by the table's row count (PE8).
        count_rows: Option<Arc<str>>,
        input: Box<Node>,
    },
    Keys {
        path: Arc<str>,
        intersect: bool,
        primary: Vec<(usize, KeyColumn)>,
        width: usize,
        inputs: Vec<(Vec<usize>, Node)>,
    },
}

/// The key column that a sort key of a column of `kind` sorts by, as a query's sort does.
fn sort_column(kind: &ColumnKind, desc: bool, nulls: Nulls) -> KeyColumn {
    KeyColumn {
        ty: kind.ty,
        direction: if desc {
            Direction::Descending
        } else {
            Direction::Ascending
        },
        nulls,
        nullable: true,
        collation: kind.collation,
    }
}

/// The result column of an operator's column (CU9).
fn result_column(c: &OutColumn) -> ResultColumn {
    ResultColumn {
        name: c.name.clone(),
        ty: c.kind.ty,
        nullable: c.nullable,
        collation: matches!(c.kind.ty, ColumnType::String).then_some(c.kind.collation),
    }
}

/// What building the tree keeps.
struct Builder<'a> {
    columns: &'a [BoundColumn],
    schema: &'a TableSchema,
    kinds: Arc<[ColumnKind]>,
    primary: Vec<(usize, KeyColumn)>,
    slots: Vec<Slot>,
}

/// A node built, with the position of each of its columns in its rows and the kinds of those positions.
struct Built {
    node: Node,
    layout: Vec<usize>,
    kinds: Arc<[ColumnKind]>,
}

impl Template {
    /// The tree of `plan` over `schema`.
    pub(crate) fn new(plan: &BoundPlan, schema: &TableSchema) -> Template {
        let mut builder = Builder {
            columns: &plan.columns,
            schema,
            kinds: plan.columns.iter().map(|c| c.kind).collect(),
            primary: key_columns(&plan.columns, schema, None),
            slots: filter_slots(plan),
        };
        let built = builder.build(&plan.root);
        Template {
            root: built.node,
            layout: built.layout.into(),
            slots: builder.slots,
        }
    }

    /// The root's source and how its rows hold their columns.
    pub(crate) fn open<'t>(&self, context: &Context<'t>) -> (Box<dyn Source<'t> + 't>, Columns) {
        self.root.open(context)
    }
}

impl Builder<'_> {
    fn index(&self, name: &str) -> usize {
        (self.schema.indexes().iter())
            .position(|i| i.name == name)
            .expect("an index of the bound plan")
    }

    fn build(&mut self, op: &BoundOp) -> Built {
        let path: Arc<str> = Arc::from(&*op.path);
        let table = |kinds: &Arc<[ColumnKind]>, node, layout| Built {
            node,
            layout,
            kinds: Arc::clone(kinds),
        };
        match &op.node {
            BoundNode::TableScan(scan) | BoundNode::IndexScan { scan, .. } => {
                let index = match &op.node {
                    BoundNode::IndexScan { index, .. } => Some(self.index(index)),
                    _ => None,
                };
                let intervals = intervals(
                    scan,
                    index,
                    self.columns,
                    self.schema,
                    true,
                    &mut self.slots,
                );
                let mut order = key_columns(self.columns, self.schema, index);
                if index.is_some() {
                    let rest: Vec<_> = (self.primary.iter())
                        .filter(|(at, _)| !order.iter().any(|(o, _)| o == at))
                        .copied()
                        .collect();
                    order.extend(rest);
                }
                let entries = index.map(|i| super::plan::entry_map(self.columns, self.schema, i));
                let node = Node::Scan {
                    path,
                    intervals,
                    order,
                    entries,
                    backward: scan.backward,
                };
                table(&self.kinds, node, scan.cols.clone())
            }
            BoundNode::KeyLookup { key, input } => {
                let built = self.build(input);
                let key = key.iter().map(|&k| built.layout[k]).collect();
                let layout = op
                    .output
                    .iter()
                    .map(|c| c.table.expect("a column of the table"))
                    .collect();
                let node = Node::KeyLookup {
                    path,
                    key,
                    input: Box::new(built.node),
                };
                table(&self.kinds, node, layout)
            }
            BoundNode::Filter { predicate, input } => {
                let built = self.build(input);
                let node = Node::Filter {
                    pred: remap(predicate, &built.layout),
                    kinds: Arc::clone(&built.kinds),
                    input: Box::new(built.node),
                };
                Built { node, ..built }
            }
            BoundNode::Project { columns, input } => {
                let built = self.build(input);
                let layout = columns.iter().map(|&c| built.layout[c]).collect();
                Built { layout, ..built }
            }
            BoundNode::Sort { keys, input } => {
                let built = self.build(input);
                let keys = self.sort_keys(&remap_keys(keys, &built.layout), &built.kinds);
                let node = Node::Sort {
                    path,
                    keys,
                    project: built.layout.clone().into(),
                    window: None,
                    top_k: false,
                    input: Box::new(built.node),
                };
                Built { node, ..built }
            }
            BoundNode::Limit {
                count,
                offset,
                input,
            } => {
                let mut built = self.build(input);
                // A sort under a limit keeps only the rows of its window, as a query's sort with `count` does.
                if let Node::Sort {
                    window,
                    top_k: false,
                    ..
                } = &mut built.node
                    && window.is_none()
                {
                    *window = Some((*count, *offset));
                }
                let node = Node::Limit {
                    count: *count,
                    offset: *offset,
                    input: Box::new(built.node),
                };
                Built { node, ..built }
            }
            BoundNode::Aggregate { aggregates, input } => {
                let built = self.build(input);
                let aggregates: Vec<BoundAggregate> = (aggregates.iter())
                    .map(|a| BoundAggregate {
                        col: a.col.map(|c| built.layout[c]),
                        ..a.clone()
                    })
                    .collect();
                let count_rows = match &input.node {
                    BoundNode::TableScan(scan)
                        if aggregates
                            .iter()
                            .all(|a| a.func == AggregateFn::Count && a.col.is_none())
                            && matches!(scan.ranges.as_slice(),
                                [r] if r.eq.is_empty() && r.lower.is_empty() && r.upper.is_empty()) =>
                    {
                        Some(Arc::from(&*input.path))
                    }
                    _ => None,
                };
                let kinds: Arc<[ColumnKind]> = op.output.iter().map(|c| c.kind).collect();
                let node = Node::Aggregate {
                    aggregates,
                    kinds: built.kinds,
                    result: op.output.iter().map(result_column).collect(),
                    count_rows,
                    input: Box::new(built.node),
                };
                Built {
                    node,
                    layout: (0..op.output.len()).collect(),
                    kinds,
                }
            }
            BoundNode::TopK {
                keys,
                k,
                offset,
                key,
                input,
            } => {
                let built = self.build(input);
                let keys = remap_keys(keys, &built.layout);
                let mut columns = self.sort_keys(&keys, &built.kinds);
                // Ties broken by the primary key, ascending (PE3).
                for (&at, (_, primary)) in key.iter().zip(&self.primary) {
                    let at = built.layout[at];
                    if !keys.iter().any(|k| k.col == at) {
                        columns.push((at, *primary));
                    }
                }
                let layout: Vec<usize> = columns.iter().map(|(at, _)| *at).collect();
                let node = Node::Sort {
                    path,
                    keys: columns,
                    project: layout.clone().into(),
                    window: Some((Some(*k), *offset)),
                    top_k: true,
                    input: Box::new(built.node),
                };
                Built {
                    node,
                    layout,
                    kinds: built.kinds,
                }
            }
            BoundNode::KeyUnion { keys, inputs } | BoundNode::KeyIntersect { keys, inputs } => {
                let inputs = (keys.iter().zip(inputs))
                    .map(|(key, input)| {
                        let built = self.build(input);
                        (key.iter().map(|&k| built.layout[k]).collect(), built.node)
                    })
                    .collect();
                let node = Node::Keys {
                    path,
                    intersect: matches!(op.node, BoundNode::KeyIntersect { .. }),
                    primary: self.primary.clone(),
                    width: self.columns.len(),
                    inputs,
                };
                let layout = self.primary.iter().map(|(at, _)| *at).collect();
                table(&self.kinds, node, layout)
            }
        }
    }

    fn sort_keys(&self, keys: &[BoundKey], kinds: &[ColumnKind]) -> Vec<(usize, KeyColumn)> {
        keys.iter()
            .map(|k| (k.col, sort_column(&kinds[k.col], k.desc, k.nulls)))
            .collect()
    }
}

/// The values of an execution, which its operators share.
pub(crate) struct Values {
    pub args: Vec<Arg>,
    pub lists: Vec<Option<Vec<Value<'static>>>>,
}

/// What opening a tree for an execution needs.
pub(crate) struct Context<'t> {
    pub table: Rc<dyn TableAccess<'t> + 't>,
    pub rows: Arc<RowColumns>,
    /// The comparison kinds of the table's columns.
    pub kinds: Arc<[ColumnKind]>,
    pub values: Rc<Values>,
    pub budgets: ExecutionBudgets,
    pub spill: Option<SpillPlace>,
    pub folder: Option<PathBuf>,
    /// The most points a path builds ([`max_points`](super::plan::max_points)).
    pub max_points: usize,
}

impl Context<'_> {
    fn u64_arg(&self, param: Option<usize>) -> Option<u64> {
        match param.map(|p| &self.values.args[p]) {
            Some(Arg::Scalar(Value::U64(v))) => Some(*v),
            _ => None,
        }
    }
}

/// A source that gives no row.
struct Empty;

impl<'t> Source<'t> for Empty {
    fn next(&mut self, _: &mut Control) -> Result<Option<RawRow<'t>>> {
        Ok(None)
    }
}

/// Makes `path` the path of the work that follows: the rows it examines and the store's errors (PE8).
fn at_path(control: &mut Control, path: &Arc<str>) {
    if !Arc::ptr_eq(&control.scan_path, path) {
        control.scan_path = Arc::clone(path);
    }
}

impl Node {
    fn open<'t>(&self, context: &Context<'t>) -> (Box<dyn Source<'t> + 't>, Columns) {
        let table_columns = || Columns::Table(Arc::clone(&context.rows));
        match self {
            Node::Scan {
                path,
                intervals,
                order,
                entries,
                backward,
            } => {
                let columns = match entries {
                    Some(map) => Columns::Entry(map.clone()),
                    None => table_columns(),
                };
                let values = &context.values;
                let mut streams = Vec::new();
                let mut exact = true;
                for interval in intervals {
                    let Some(k) = &interval.keyed else { continue };
                    let Some(r) = ranges(
                        k,
                        &context.kinds,
                        &values.args,
                        &values.lists,
                        context.max_points,
                    ) else {
                        continue;
                    };
                    exact &= interval.whole && r.exact();
                    streams.push(keyed_source(k, r, &context.table, &context.rows).0);
                }
                // The rows of an inexact interval may not be in it: each passes if any interval holds it.
                let residual = (!exact).then(|| {
                    Pred::Or(
                        intervals
                            .iter()
                            .map(|i| Pred::And(i.leaves.clone()))
                            .collect(),
                    )
                });
                let source: Box<dyn Source<'t> + 't> = Box::new(Scan {
                    path: Arc::clone(path),
                    merge: (streams.len() > 1)
                        .then(|| Merge::new(streams.len(), order.clone(), *backward)),
                    streams,
                    columns: columns.clone(),
                    residual,
                    values: Rc::clone(values),
                    kinds: Arc::clone(&context.kinds),
                });
                (source, columns)
            }
            Node::KeyLookup { path, key, input } => {
                let (input, input_columns) = input.open(context);
                let source = Lookup {
                    input,
                    input_columns,
                    key: key.clone(),
                    table: Rc::clone(&context.table),
                    path: Arc::clone(path),
                    folder: context.folder.clone(),
                };
                (Box::new(source), table_columns())
            }
            Node::Filter { pred, kinds, input } => {
                let (input, columns) = input.open(context);
                let source = Filter {
                    input,
                    columns: columns.clone(),
                    pred: pred.clone(),
                    kinds: Arc::clone(kinds),
                    values: Rc::clone(&context.values),
                };
                (Box::new(source), columns)
            }
            Node::Limit {
                count,
                offset,
                input,
            } => {
                let (input, columns) = input.open(context);
                let source = Limit {
                    input,
                    skip: context.u64_arg(*offset).unwrap_or(0),
                    remaining: context.u64_arg(*count).unwrap_or(u64::MAX),
                };
                (Box::new(source), columns)
            }
            Node::Sort {
                path,
                keys,
                project,
                window,
                top_k,
                input,
            } => {
                let (count, offset) = match window {
                    Some((count, offset)) => (context.u64_arg(*count), context.u64_arg(*offset)),
                    None => (None, None),
                };
                let skip = offset.unwrap_or(0);
                let remaining = count.unwrap_or(u64::MAX);
                // A `top_k` with `k` 0 reads nothing (PE3).
                if *top_k && remaining == 0 {
                    return (Box::new(Empty), table_columns());
                }
                let (input, columns) = input.open(context);
                let sorter = Sorter::new(
                    keys.clone(),
                    Arc::clone(project),
                    skip.saturating_add(remaining),
                    context.budgets,
                    context.spill.clone(),
                    path.as_ref().into(),
                );
                let sort = Sort {
                    input: Some((input, sorter)),
                    columns: columns.clone(),
                    rows: None,
                };
                // The `top_k`'s window; a `limit` over a sort applies its own.
                let source: Box<dyn Source<'t> + 't> = if *top_k {
                    Box::new(Limit {
                        input: Box::new(sort),
                        skip,
                        remaining,
                    })
                } else {
                    Box::new(sort)
                };
                (source, columns)
            }
            Node::Aggregate {
                aggregates,
                kinds,
                result,
                count_rows,
                input,
            } => {
                let (input, columns) = input.open(context);
                let source = Aggregate {
                    input,
                    columns,
                    aggregates: aggregates.clone(),
                    kinds: Arc::clone(kinds),
                    result: result.clone(),
                    count_rows: count_rows
                        .as_ref()
                        .map(|path| (Rc::clone(&context.table), Arc::clone(path))),
                    done: false,
                };
                (Box::new(source), table_columns())
            }
            Node::Keys {
                path,
                intersect,
                primary,
                width,
                inputs,
            } => {
                let inputs: Vec<_> = inputs
                    .iter()
                    .map(|(key, node)| {
                        let (source, columns) = node.open(context);
                        (source, columns, key.clone())
                    })
                    .collect();
                // The primary key's values, then the input that gave them.
                let mut project: Vec<usize> = primary.iter().map(|(at, _)| *at).collect();
                project.push(*width);
                let sorter = Sorter::new(
                    primary.clone(),
                    project.into(),
                    u64::MAX,
                    context.budgets,
                    context.spill.clone(),
                    path.as_ref().into(),
                );
                let source = Keys {
                    count: inputs.len(),
                    inputs,
                    sorter: Some(sorter),
                    rows: None,
                    primary: primary.clone(),
                    width: *width,
                    intersect: *intersect,
                    group: None,
                };
                (Box::new(source), table_columns())
            }
        }
    }
}

/// The rows of a scan's intervals, each entry once, in the order of the entries in its direction (PE6).
struct Scan<'t> {
    path: Arc<str>,
    streams: Vec<Box<dyn Source<'t> + 't>>,
    /// The merge of several intervals' streams.
    merge: Option<Merge<'t>>,
    columns: Columns,
    residual: Option<Pred>,
    values: Rc<Values>,
    kinds: Arc<[ColumnKind]>,
}

impl<'t> Source<'t> for Scan<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        loop {
            let row = match &mut self.merge {
                None => match self.streams.first_mut() {
                    Some(stream) => {
                        at_path(control, &self.path);
                        stream.next(control)?
                    }
                    None => None,
                },
                Some(merge) => merge.next(&mut self.streams, &self.columns, &self.path, control)?,
            };
            let Some(row) = row else { return Ok(None) };
            let passes = self.residual.as_ref().is_none_or(|pred| {
                let predicate = Predicate {
                    pred,
                    kinds: &self.kinds,
                    args: &self.values.args,
                    lists: &self.values.lists,
                };
                predicate.passes(&self.columns, &row)
            });
            if passes {
                return Ok(Some(row));
            }
        }
    }
}

/// The next entry of one interval's stream, by its encoded key.
struct Head {
    key: Vec<u8>,
    stream: usize,
    backward: bool,
}

impl PartialEq for Head {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Head {}

impl PartialOrd for Head {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Head {
    /// The greatest is the next entry: the smallest key forward, the largest backward.
    fn cmp(&self, other: &Self) -> Ordering {
        let order = (self.key.cmp(&other.key)).then(other.stream.cmp(&self.stream));
        if self.backward {
            order
        } else {
            order.reverse()
        }
    }
}

/// The merge of the streams of a scan's intervals by the keys of their entries, each in the scan's order: each entry
/// once, though several intervals give it.
struct Merge<'t> {
    heads: Vec<Option<RawRow<'t>>>,
    heap: BinaryHeap<Head>,
    order: Vec<(usize, KeyColumn)>,
    /// Whether the scan goes backward: its streams give their entries in that order.
    backward: bool,
    started: bool,
    /// The stream whose entry the last read gave, advanced at the next read.
    pending: Option<usize>,
}

impl<'t> Merge<'t> {
    fn new(streams: usize, order: Vec<(usize, KeyColumn)>, backward: bool) -> Merge<'t> {
        Merge {
            heads: (0..streams).map(|_| None).collect(),
            heap: BinaryHeap::new(),
            order,
            backward,
            started: false,
            pending: None,
        }
    }

    fn advance(
        &mut self,
        at: usize,
        streams: &mut [Box<dyn Source<'t> + 't>],
        columns: &Columns,
        path: &Arc<str>,
        control: &mut Control,
    ) -> Result<()> {
        at_path(control, path);
        let Some(row) = streams[at].next(control)? else {
            return Ok(());
        };
        let mut key = Vec::new();
        for (col, column) in &self.order {
            column
                .encode(&columns.value(&row, *col), &mut key)
                .expect("a value of its column");
        }
        control.reserve_at(key.len() as u64 + HEAD_OVERHEAD, path)?;
        self.heads[at] = Some(row);
        self.heap.push(Head {
            key,
            stream: at,
            backward: self.backward,
        });
        Ok(())
    }

    fn next(
        &mut self,
        streams: &mut [Box<dyn Source<'t> + 't>],
        columns: &Columns,
        path: &Arc<str>,
        control: &mut Control,
    ) -> Result<Option<RawRow<'t>>> {
        if !self.started {
            self.started = true;
            for at in 0..streams.len() {
                self.advance(at, streams, columns, path, control)?;
            }
        }
        if let Some(at) = self.pending.take() {
            self.advance(at, streams, columns, path, control)?;
        }
        let Some(top) = self.heap.pop() else {
            return Ok(None);
        };
        control.release(top.key.len() as u64 + HEAD_OVERHEAD);
        let row = self.heads[top.stream].take();
        // The same entry from other intervals is given once.
        while self.heap.peek().is_some_and(|h| h.key == top.key) {
            let same = self.heap.pop().expect("peeked");
            control.release(same.key.len() as u64 + HEAD_OVERHEAD);
            self.heads[same.stream] = None;
            self.advance(same.stream, streams, columns, path, control)?;
        }
        self.pending = Some(top.stream);
        Ok(row)
    }
}

/// The rows of the table with the primary keys of its input's rows, in their order (PE3).
struct Lookup<'t> {
    input: Box<dyn Source<'t> + 't>,
    input_columns: Columns,
    key: Vec<usize>,
    table: Rc<dyn TableAccess<'t> + 't>,
    path: Arc<str>,
    folder: Option<PathBuf>,
}

impl<'t> Source<'t> for Lookup<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let Some(row) = self.input.next(control)? else {
            return Ok(None);
        };
        at_path(control, &self.path);
        control.tick()?;
        let key: Vec<Value<'_>> = (self.key.iter())
            .map(|&at| self.input_columns.value(&row, at))
            .collect();
        let found = self.table.get(&key).map_err(|e| control.store_error(e))?;
        // In a snapshot, every key its input gives has its row: one missing is damage (PE8).
        let Some(found) = found else {
            let damaged = Error::Damaged {
                folder: self.folder.clone(),
                page: None,
            };
            return Err(QueryError::engine(damaged, Some(self.path.as_ref().into())).into());
        };
        control.examine()?;
        Ok(Some(RawRow::Table(found)))
    }
}

/// The rows of its input that its predicate makes true.
struct Filter<'t> {
    input: Box<dyn Source<'t> + 't>,
    columns: Columns,
    pred: Pred,
    kinds: Arc<[ColumnKind]>,
    values: Rc<Values>,
}

impl<'t> Source<'t> for Filter<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let predicate = Predicate {
            pred: &self.pred,
            kinds: &self.kinds,
            args: &self.values.args,
            lists: &self.values.lists,
        };
        while let Some(row) = self.input.next(control)? {
            if predicate.passes(&self.columns, &row) {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }
}

/// The rows of its input after skipping `skip`, at most `remaining`.
struct Limit<'t> {
    input: Box<dyn Source<'t> + 't>,
    skip: u64,
    remaining: u64,
}

impl<'t> Source<'t> for Limit<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        while self.remaining > 0 {
            let Some(row) = self.input.next(control)? else {
                break;
            };
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            self.remaining -= 1;
            return Ok(Some(row));
        }
        // Nothing more is read from the input.
        self.remaining = 0;
        Ok(None)
    }
}

/// The rows of its input sorted, at its first read.
struct Sort<'t> {
    input: Option<(Box<dyn Source<'t> + 't>, Sorter<'t>)>,
    columns: Columns,
    rows: Option<SortedRows<'t>>,
}

impl<'t> Source<'t> for Sort<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if let Some((mut input, mut sorter)) = self.input.take() {
            while let Some(row) = input.next(control)? {
                sorter.push(&self.columns, row, control)?;
            }
            drop(input);
            self.rows = Some(sorter.finish(&self.columns, control)?);
        }
        let Some(row) = self.rows.as_mut().and_then(Iterator::next).transpose()? else {
            return Ok(None);
        };
        control.tick()?;
        Ok(Some(row))
    }
}

/// The one row of the aggregates of its input's rows (CU12).
struct Aggregate<'t> {
    input: Box<dyn Source<'t> + 't>,
    columns: Columns,
    aggregates: Vec<BoundAggregate>,
    kinds: Arc<[ColumnKind]>,
    result: Vec<ResultColumn>,
    count_rows: Option<(Rc<dyn TableAccess<'t> + 't>, Arc<str>)>,
    done: bool,
}

impl<'t> Source<'t> for Aggregate<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if std::mem::replace(&mut self.done, true) {
            return Ok(None);
        }
        if let Some((table, path)) = &self.count_rows {
            at_path(control, path);
            let rows = table.row_count().map_err(|e| control.store_error(e))?;
            return Ok(Some(RawRow::Aggregate(
                self.aggregates.iter().map(|_| Value::U64(rows)).collect(),
            )));
        }
        let mut accumulators: Vec<Accumulator> = (self.aggregates.iter())
            .map(|a| Accumulator::new(a, &self.kinds))
            .collect();
        while let Some(row) = self.input.next(control)? {
            for (acc, a) in accumulators.iter_mut().zip(&self.aggregates) {
                let value = a.col.map(|at| self.columns.value(&row, at));
                acc.add(a, a.col.map(|at| &self.kinds[at]), value);
            }
        }
        let row = (accumulators
            .into_iter()
            .zip(&self.aggregates)
            .zip(&self.result))
        .map(|((acc, a), result)| acc.finish(a, result))
        .collect::<Result<Vec<_>>>()?;
        Ok(Some(RawRow::Aggregate(row)))
    }
}

/// The primary keys that any of its inputs gives (a union) or all of them (an intersection), each once, in ascending
/// order: sorted by the [`Sorter`], which spills past the memory budget (PE3).
struct Keys<'t> {
    inputs: Vec<(Box<dyn Source<'t> + 't>, Columns, Vec<usize>)>,
    /// How many inputs it has.
    count: usize,
    sorter: Option<Sorter<'t>>,
    rows: Option<SortedRows<'t>>,
    primary: Vec<(usize, KeyColumn)>,
    /// The position of the input's number in the sorted rows, after the table's columns.
    width: usize,
    intersect: bool,
    /// The key of the group being read, its first row and the inputs that gave it.
    group: Option<(Vec<u8>, RawRow<'t>, Vec<bool>)>,
}

impl<'t> Keys<'t> {
    fn key(&self, row: &RawRow<'_>) -> Vec<u8> {
        let mut key = Vec::new();
        for (at, column) in &self.primary {
            let _ = column.encode(&OWNED.value(row, *at), &mut key);
        }
        key
    }

    /// The rows of the inputs, as owned values at the table's positions with the input's number, sorted.
    fn sort(&mut self, control: &mut Control) -> Result<()> {
        let mut sorter = self.sorter.take().expect("sorted once");
        for (number, (input, columns, key)) in
            std::mem::take(&mut self.inputs).into_iter().enumerate()
        {
            let mut input = input;
            while let Some(row) = input.next(control)? {
                let mut values = vec![Value::Null; self.width + 1];
                for ((at, _), &from) in self.primary.iter().zip(&key) {
                    values[*at] = columns.value(&row, from).into_owned();
                }
                values[self.width] = Value::U64(number as u64);
                sorter.push(&OWNED, RawRow::Owned(values), control)?;
            }
        }
        self.rows = Some(sorter.finish(&OWNED, control)?);
        Ok(())
    }
}

/// How the rows of owned values are read: by their positions, whatever the map.
const OWNED: Columns = Columns::Entry(Vec::new());

impl<'t> Source<'t> for Keys<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if self.sorter.is_some() {
            self.sort(control)?;
        }
        let inputs = self.count;
        loop {
            let next = self.rows.as_mut().and_then(Iterator::next).transpose()?;
            if next.is_some() {
                control.tick()?;
            }
            let key = next.as_ref().map(|row| self.key(row));
            let number = next.as_ref().map(|row| match OWNED.value(row, self.width) {
                Value::U64(n) => n as usize,
                _ => unreachable!("the input's number"),
            });
            // A row of the group being read only adds its input.
            if let (Some((group, _, seen)), Some(key), Some(number)) =
                (&mut self.group, &key, number)
                && group == key
            {
                seen[number] = true;
                continue;
            }
            let done = std::mem::replace(
                &mut self.group,
                next.zip(key).zip(number).map(|((row, key), number)| {
                    let mut seen = vec![false; inputs];
                    seen[number] = true;
                    (key, row, seen)
                }),
            );
            match done {
                Some((_, row, seen)) if !self.intersect || seen.iter().all(|s| *s) => {
                    return Ok(Some(row));
                }
                Some(_) => {}
                None if self.group.is_none() => return Ok(None),
                None => {}
            }
        }
    }
}
