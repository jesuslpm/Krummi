//! The general executor of plans (PE3–PE6, PE8 of the plans and explain PRD): the plans that are not lowered onto a
//! query's stages ([`lower`](super::lower)) run as a tree of [`Source`]s, pulled one row at a time from the root.
//!
//! Each operator keeps the rows of its input as they come (table rows, index entries, or owned values), so that a
//! column is read at the same position all the way up: a column of the table at its position in the schema, a column of
//! an `aggregate` at its position among the aggregates. `project` only changes which positions its parent reads. The
//! sorts of `sort` and `top_k` are the [`Sorter`] of the queries, with its memory budget and its spill, and `key_union` and
//! `key_intersect` are the [`KeySet`] that queries' unions and intersections spill to; the filters, the aggregates and the
//! comparisons are the queries' own. After a failure, every read of the tree fails ([`Guarded`]).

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
use super::bind_plan::{BoundNode, BoundOp, BoundPlan, OutColumn, top_k_output};
use super::compare::ColumnKind;
use super::cursor::SortedRows;
use super::exec::{
    Accumulator, Arg, Columns, Control, Held, Patterns, Predicate, RawRow, extended,
};
use super::extract::{Extraction, Queries};
use super::keyset::{Combine, KeptColumns, KeyOrder, KeyRows, KeySet};
use super::limits::ExecutionBudgets;
use super::lower::{
    Interval, Slot, each_position, filter_slots, intervals, properties, remap, remap_keys,
    scan_key_columns,
};
use super::metrics::measured;
use super::model::AggregateFn;
use super::nearest::{Members, NearestSearch, Sorting, Start, ThroughIndex, query_vector};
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
        path: Arc<str>,
        pred: Pred,
        kinds: Arc<[ColumnKind]>,
        /// The distances its predicate reads ([`Template::read_distances`]).
        distances: Distances,
        input: Box<Node>,
    },
    Limit {
        path: Arc<str>,
        count: Option<usize>,
        offset: Option<usize>,
        input: Box<Node>,
    },
    /// A `sort`, or a `top_k` with `k` and `offset`: the rows of the window it keeps. A `nearest` is a `top_k` by its
    /// distance and the primary key (VQ5, VQ8) whose rows are the input's with a distance, at the position `nearest`,
    /// each primary key once.
    Sort {
        path: Arc<str>,
        keys: Vec<(usize, KeyColumn)>,
        project: Arc<[usize]>,
        /// The `count` and `offset` of a `limit` over it, or the `k` and `offset` of a `top_k`.
        window: Option<(Option<usize>, Option<usize>)>,
        top_k: bool,
        /// For a `nearest`, the position of its distance and the vector index its search goes through (VQ6, VQ8).
        nearest: Option<(usize, Option<ThroughIndex>)>,
        /// The distances its keys and the columns it keeps read, a `nearest`'s among them (VQ17).
        distances: Distances,
        input: Box<Node>,
    },
    Aggregate {
        path: Arc<str>,
        aggregates: Vec<BoundAggregate>,
        kinds: Arc<[ColumnKind]>,
        result: Vec<ResultColumn>,
        /// The path of a whole `table_scan` whose rows its `count`s alone count, by the table's row count (PE8).
        count_rows: Option<Arc<str>>,
        /// The distances its aggregates read.
        distances: Distances,
        input: Box<Node>,
    },
    /// A `key_union` or `key_intersect`: its inputs give the primary key at the table's positions, which `laid_out`
    /// says held when the tree was built.
    Keys {
        path: Arc<str>,
        intersect: bool,
        kept: KeptColumns,
        inputs: Vec<Node>,
        laid_out: bool,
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
    /// The kinds of the table's columns, then those of the plan's extractions.
    kinds: Arc<[ColumnKind]>,
    extractions: &'a [Extraction],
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
        Template::of(plan, &plan.root, schema)
    }

    /// The tree of `op`, an operator of `plan`, over `schema`: its slots are those of the plan's filters, then those of
    /// `op`'s intervals, so that the operators above `op` keep their slots.
    pub(crate) fn of(plan: &BoundPlan, op: &BoundOp, schema: &TableSchema) -> Template {
        let mut builder = Builder {
            columns: &plan.columns,
            schema,
            kinds: (plan.columns.iter().map(|c| c.kind))
                .chain(plan.extractions.iter().map(Extraction::kind))
                .collect(),
            extractions: &plan.extractions,
            primary: key_columns(&plan.columns, schema, None),
            slots: filter_slots(plan),
        };
        let built = builder.build(op);
        Template {
            root: built.node,
            layout: built.layout.into(),
            slots: builder.slots,
        }
    }

    /// Finds the distances among `extractions` that each node reads at positions of rows that hold them past the
    /// table's `width` columns, and returns whether the root gives an aggregate's rows, whose columns are its results
    /// and never distances. Fails with the out-of-memory class if the system does not provide their lists (RR8).
    pub(crate) fn read_distances(
        &mut self,
        width: usize,
        extractions: &[Extraction],
    ) -> Result<bool> {
        self.root.read_distances(width, extractions)
    }

    /// The root's source and how its rows hold their columns; with a meter in `control`, each operator measured
    /// ([`measured`]). Fails with misuse only on a broken invariant of the engine: a `count`, `offset` or `k` that
    /// admission let through as other than a `u64`, or a key set whose inputs do not give the primary key at the table's
    /// positions.
    pub(crate) fn open<'t>(
        &self,
        context: &Context<'t>,
        control: &mut Control,
    ) -> Result<(Box<dyn Source<'t> + 't>, Columns)> {
        let (source, columns) = self.root.open(context, control)?;
        let guarded = Guarded {
            source,
            failed: false,
        };
        Ok((Box::new(guarded), columns))
    }
}

/// The root of a tree: after a failure every read fails with misuse, so that no later read looks like a clean end
/// (CF1, CF2 of the one-row cursor PRD), whichever operator failed and whatever it kept.
struct Guarded<'t> {
    source: Box<dyn Source<'t> + 't>,
    failed: bool,
}

impl<'t> Source<'t> for Guarded<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if self.failed {
            return Err(Error::Misuse {
                folder: None,
                reason: "the execution of the plan failed",
            });
        }
        let next = self.source.next(control);
        self.failed = next.is_err();
        next
    }
}

impl Builder<'_> {
    /// The positions in the rows of an operator's input, whose columns are at `layout`, of the columns and then the
    /// extractions an operator reads in it ([`BoundPlan::extractions`](super::bind_plan::BoundPlan)).
    fn with_extractions(&self, layout: &[usize]) -> Vec<usize> {
        let width = self.columns.len();
        (layout.iter().copied())
            .chain((0..self.extractions.len()).map(|i| width + i))
            .collect()
    }

    /// The positions a sort keeps of the rows of `input`, whose columns are at `layout`: the values its spill writes.
    /// The vector column that a `nearest` gives as a copy (VQ5) is kept as the table's column it copies, so that after a
    /// spill the copy and the distances above it, computed from that column, are read again, never null. The positions
    /// of an aggregate's rows are its results', never extractions, and stay as they are.
    fn kept(&self, input: &Node, layout: &[usize]) -> Arc<[usize]> {
        if input.aggregated() {
            return layout.into();
        }
        let width = self.columns.len();
        (layout.iter())
            .map(
                |&at| match at.checked_sub(width).and_then(|n| self.extractions.get(n)) {
                    Some(Extraction {
                        col: Some(col),
                        copy: Some(_),
                        ..
                    }) => *col,
                    _ => at,
                },
            )
            .collect()
    }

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
                let properties = properties(scan, index, self.schema);
                let mut order = scan_key_columns(self.columns, self.schema, index, &properties);
                if index.is_some() {
                    let rest: Vec<_> = (self.primary.iter())
                        .filter(|(at, _)| !order.iter().any(|(o, _)| o == at))
                        .copied()
                        .collect();
                    order.extend(rest);
                }
                let entries = index
                    .map(|i| super::plan::entry_map(self.columns, self.schema, i, &properties));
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
                    path,
                    pred: remap(predicate, &self.with_extractions(&built.layout)),
                    distances: None,
                    kinds: Arc::clone(&built.kinds),
                    input: Box::new(built.node),
                };
                Built { node, ..built }
            }
            BoundNode::Project { columns, input } => {
                let built = self.build(input);
                let positions = self.with_extractions(&built.layout);
                let layout = columns.iter().map(|&c| positions[c]).collect();
                Built { layout, ..built }
            }
            BoundNode::Sort { keys, input } => {
                let built = self.build(input);
                let positions = self.with_extractions(&built.layout);
                let keys = self.sort_keys(&remap_keys(keys, &positions), &built.kinds);
                let node = Node::Sort {
                    path,
                    keys,
                    project: self.kept(&built.node, &built.layout),
                    window: None,
                    top_k: false,
                    nearest: None,
                    distances: None,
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
                    path,
                    count: *count,
                    offset: *offset,
                    input: Box::new(built.node),
                };
                Built { node, ..built }
            }
            BoundNode::Aggregate { aggregates, input } => {
                let built = self.build(input);
                let positions = self.with_extractions(&built.layout);
                let aggregates: Vec<BoundAggregate> = (aggregates.iter())
                    .map(|a| BoundAggregate {
                        col: a.col.map(|c| positions[c]),
                        ..a.clone()
                    })
                    .collect();
                let count_rows = match &input.node {
                    BoundNode::TableScan(scan)
                        if aggregates
                            .iter()
                            .all(|a| a.func == AggregateFn::Count && a.col.is_none())
                            && matches!(scan.ranges.as_slice(),
                                [r] if r.is_whole()) =>
                    {
                        Some(Arc::from(&*input.path))
                    }
                    _ => None,
                };
                let kinds: Arc<[ColumnKind]> = op.output.iter().map(|c| c.kind).collect();
                let node = Node::Aggregate {
                    path,
                    aggregates,
                    distances: None,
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
                let positions = self.with_extractions(&built.layout);
                let mut columns = self.sort_keys(&remap_keys(keys, &positions), &built.kinds);
                // Ties broken by the primary key, ascending (PE3): its columns that are not keys, compared by their
                // positions in the input as binding does, so that the rows hold the bound output (PE5).
                for (&at, (_, primary)) in key.iter().zip(&self.primary) {
                    if !keys.iter().any(|k| k.col == at) {
                        columns.push((built.layout[at], *primary));
                    }
                }
                // The rows give the columns binding gives, chosen among the input's columns before they become
                // positions: two projected columns that read one extraction share a position and stay two.
                let cols = keys.iter().map(|k| k.col);
                let layout: Vec<usize> = top_k_output(self.extractions, &input.output, cols, key)
                    .into_iter()
                    .map(|at| positions[at])
                    .collect();
                let node = Node::Sort {
                    path,
                    keys: columns,
                    project: self.kept(&built.node, &layout),
                    window: Some((Some(*k), *offset)),
                    top_k: true,
                    nearest: None,
                    distances: None,
                    input: Box::new(built.node),
                };
                Built {
                    node,
                    layout,
                    kinds: built.kinds,
                }
            }
            BoundNode::Nearest {
                col,
                distance,
                copy,
                k,
                key,
                index,
                input,
            } => {
                let built = self.build(input);
                let distance = self.with_extractions(&built.layout)[*distance];
                // The rows' vector column and primary key, which the search through the index reads (VQ6).
                let through = index.as_ref().map(|index| ThroughIndex {
                    index: Arc::clone(index),
                    column: built.layout[*col],
                    primary: (key.iter().zip(&self.primary))
                        .map(|(&at, &(place, column))| (built.layout[at], place, column))
                        .collect(),
                    width: self.columns.len(),
                });
                // By the distance's key, then by the primary key, ascending (VQ5).
                let mut keys = vec![(
                    distance,
                    sort_column(&built.kinds[distance], false, Nulls::First),
                )];
                let primary = key.iter().map(|&at| built.layout[at]);
                keys.extend(primary.clone().zip(self.primary.iter().map(|(_, c)| *c)));
                // The rows keep the vector column and the key, which a spill writes; the operators above read the
                // vector column as its copy (VQ5), computed from it.
                let project: Vec<usize> = std::iter::once(built.layout[*col])
                    .chain(primary.clone())
                    .collect();
                let layout = std::iter::once(self.columns.len() + copy)
                    .chain(primary)
                    .collect();
                let node = Node::Sort {
                    path,
                    keys,
                    project: self.kept(&built.node, &project),
                    window: Some((Some(*k), None)),
                    top_k: true,
                    nearest: Some((distance, through)),
                    distances: None,
                    input: Box::new(built.node),
                };
                Built {
                    node,
                    layout,
                    kinds: built.kinds,
                }
            }
            BoundNode::KeyUnion { keys, inputs } | BoundNode::KeyIntersect { keys, inputs } => {
                // The key comes from the table through operators that let it pass (PE5): its columns are at the
                // table's positions, where the key set reads them. Opening the tree fails if they are not.
                let mut laid_out = true;
                let inputs = (keys.iter().zip(inputs))
                    .map(|(key, input)| {
                        let built = self.build(input);
                        laid_out &= key.len() == self.primary.len()
                            && (key.iter().zip(&self.primary))
                                .all(|(&k, (at, _))| built.layout.get(k) == Some(at));
                        built.node
                    })
                    .collect();
                let node = Node::Keys {
                    path,
                    intersect: matches!(op.node, BoundNode::KeyIntersect { .. }),
                    kept: KeptColumns::keys(self.primary.clone(), self.columns.len()),
                    inputs,
                    laid_out,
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
    /// The comparison kinds of the table's columns, then those of the extractions.
    pub kinds: Arc<[ColumnKind]>,
    /// The plan's extractions, which the rows of the table hold past its columns.
    pub extractions: Arc<[Extraction]>,
    /// The query vectors of its distances, for the execution's values, prepared before the first row that holds them.
    pub queries: Queries,
    pub values: Rc<Values>,
    pub budgets: ExecutionBudgets,
    pub spill: Option<SpillPlace>,
    pub folder: Option<PathBuf>,
    /// The most points a path builds ([`max_points`](super::plan::max_points)).
    pub max_points: usize,
}

/// The numbers of the distances among a plan's extractions that a node reads, sorted, each once; `None` when it reads
/// none. They are found when the plan compiles, so that an execution allocates no list.
pub(crate) type Distances = Option<Arc<Vec<usize>>>;

/// Finds the distances among `extractions` at positions of rows that hold them past the table's `width` columns,
/// reserving their list fallibly (RR8).
pub(crate) struct DistanceFinder<'a> {
    width: usize,
    extractions: &'a [Extraction],
    numbers: Vec<usize>,
}

impl<'a> DistanceFinder<'a> {
    pub(crate) fn new(width: usize, extractions: &'a [Extraction]) -> DistanceFinder<'a> {
        DistanceFinder {
            width,
            extractions,
            numbers: Vec::new(),
        }
    }

    /// Adds the distance at the position `at` of the rows, if one is there; fails with the out-of-memory class if the
    /// system does not provide the room.
    pub(crate) fn add(&mut self, at: usize) -> Result<()> {
        let Some(n) = at.checked_sub(self.width) else {
            return Ok(());
        };
        let distance = (self.extractions.get(n)).is_some_and(|x| x.distance.is_some());
        if distance && !self.numbers.contains(&n) {
            krummi_tx::try_reserve(&mut self.numbers, 1)?;
            self.numbers.push(n);
        }
        Ok(())
    }

    /// The distances found.
    pub(crate) fn finish(mut self) -> Distances {
        if self.numbers.is_empty() {
            return None;
        }
        self.numbers.sort_unstable();
        Some(Arc::new(self.numbers))
    }
}

/// `source`, the input of the node at `path`, preparing the query vectors of the distances `numbers` that the node
/// reads before it gives its first row ([`Queries::prepare`]): counted in the node's memory, a `nearest`'s (VQ17), or
/// the scan's without a path. A node that never reads a row, as one below a `nearest` of `k` 0, prepares none (VQ5).
pub(crate) fn preparing<'t>(
    source: Box<dyn Source<'t> + 't>,
    queries: &Queries,
    path: Option<&Arc<str>>,
    numbers: &Distances,
) -> Box<dyn Source<'t> + 't> {
    let Some(numbers) = numbers else {
        return source;
    };
    if !queries.pending(numbers) {
        return source;
    }
    Box::new(Preparing {
        source,
        queries: queries.clone(),
        path: path.cloned(),
        numbers: Arc::clone(numbers),
    })
}

/// See [`preparing`].
struct Preparing<'t> {
    source: Box<dyn Source<'t> + 't>,
    queries: Queries,
    path: Option<Arc<str>>,
    numbers: Arc<Vec<usize>>,
}

impl<'t> Source<'t> for Preparing<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let row = self.source.next(control)?;
        if row.is_some() {
            (self.queries).prepare(control, self.path.as_deref(), &self.numbers)?;
        }
        Ok(row)
    }

    fn next_into(&mut self, control: &mut Control, slot: &mut RawRow<'t>) -> Result<bool> {
        let got = self.source.next_into(control, slot)?;
        if got {
            (self.queries).prepare(control, self.path.as_deref(), &self.numbers)?;
        }
        Ok(got)
    }
}

/// The value of the `count` or `offset` of a `limit`, or the `k` or `offset` of a `top_k`, at `param` of `values`;
/// `None` when the operator has none. Binding gives those members `u64` parameters, and admission fails a null one
/// before the tree opens (PE8): any other value is a broken invariant, never "no limit", and fails with misuse.
fn u64_arg(values: &Values, param: Option<usize>) -> Result<Option<u64>> {
    let Some(param) = param else { return Ok(None) };
    match values.args.get(param) {
        Some(Arg::Scalar(Value::U64(v))) => Ok(Some(*v)),
        _ => Err(broken(
            "a count, an offset or a k admitted as other than a u64",
        )),
    }
}

/// The misuse error of a broken invariant of the engine, which no document or value can cause.
fn broken(reason: &'static str) -> Error {
    Error::Misuse {
        folder: None,
        reason,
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
    /// Whether its rows are an aggregate's, whose positions are its results', as [`Node::read_distances`] finds.
    fn aggregated(&self) -> bool {
        match self {
            Node::Aggregate { .. } => true,
            Node::Filter { input, .. } | Node::Limit { input, .. } | Node::Sort { input, .. } => {
                input.aggregated()
            }
            Node::Scan { .. } | Node::KeyLookup { .. } | Node::Keys { .. } => false,
        }
    }

    /// See [`Template::read_distances`]: whether its rows are an aggregate's.
    fn read_distances(&mut self, width: usize, extractions: &[Extraction]) -> Result<bool> {
        let mut found = DistanceFinder::new(width, extractions);
        match self {
            Node::Scan { .. } => Ok(false),
            Node::KeyLookup { input, .. } => {
                input.read_distances(width, extractions)?;
                Ok(false)
            }
            Node::Limit { input, .. } => input.read_distances(width, extractions),
            Node::Keys { inputs, .. } => {
                for input in inputs {
                    input.read_distances(width, extractions)?;
                }
                Ok(false)
            }
            Node::Filter {
                pred,
                distances,
                input,
                ..
            } => {
                let aggregated = input.read_distances(width, extractions)?;
                if !aggregated {
                    each_position(pred, &mut |at| found.add(at))?;
                    *distances = found.finish();
                }
                Ok(aggregated)
            }
            Node::Sort {
                keys,
                project,
                distances,
                input,
                ..
            } => {
                let aggregated = input.read_distances(width, extractions)?;
                if !aggregated {
                    for at in (keys.iter().map(|(at, _)| *at)).chain(project.iter().copied()) {
                        found.add(at)?;
                    }
                    *distances = found.finish();
                }
                Ok(aggregated)
            }
            Node::Aggregate {
                aggregates,
                distances,
                input,
                ..
            } => {
                if !input.read_distances(width, extractions)? {
                    for at in aggregates.iter().filter_map(|a| a.col) {
                        found.add(at)?;
                    }
                    *distances = found.finish();
                }
                Ok(true)
            }
        }
    }

    /// The path of its operator.
    fn path(&self) -> &str {
        match self {
            Node::Scan { path, .. }
            | Node::KeyLookup { path, .. }
            | Node::Filter { path, .. }
            | Node::Limit { path, .. }
            | Node::Sort { path, .. }
            | Node::Aggregate { path, .. }
            | Node::Keys { path, .. } => path,
        }
    }

    /// Its source, measured when `control` has a meter, and how its rows hold their columns.
    fn open<'t>(
        &self,
        context: &Context<'t>,
        control: &mut Control,
    ) -> Result<(Box<dyn Source<'t> + 't>, Columns)> {
        let (source, columns) = self.open_source(context, control)?;
        Ok((measured(source, control, self.path()), columns))
    }

    fn open_source<'t>(
        &self,
        context: &Context<'t>,
        control: &mut Control,
    ) -> Result<(Box<dyn Source<'t> + 't>, Columns)> {
        let table_columns = || Columns::Table(Arc::clone(&context.rows));
        // The rows of the table, which also hold the extractions past its columns.
        let width = context.kinds.len() - context.extractions.len();
        let rows =
            |columns: Columns| extended(columns, width, &context.extractions, &context.queries);
        match self {
            Node::Scan {
                path,
                intervals,
                order,
                entries,
                backward,
            } => {
                let columns = rows(match entries {
                    Some(map) => Columns::Entry(map.clone()),
                    None => table_columns(),
                });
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
                    patterns: None,
                    values: Rc::clone(values),
                    kinds: Arc::clone(&context.kinds),
                });
                Ok((source, columns))
            }
            Node::KeyLookup { path, key, input } => {
                let (input, input_columns) = input.open(context, control)?;
                let source = Lookup {
                    input,
                    input_columns,
                    key: key.clone(),
                    table: Rc::clone(&context.table),
                    path: Arc::clone(path),
                    folder: context.folder.clone(),
                };
                Ok((Box::new(source), rows(table_columns())))
            }
            Node::Filter {
                path,
                pred,
                kinds,
                distances,
                input,
            } => {
                let (input, columns) = input.open(context, control)?;
                let input = preparing(input, &context.queries, Some(path), distances);
                let source = Filter {
                    path: Arc::clone(path),
                    patterns: None,
                    input,
                    columns: columns.clone(),
                    pred: pred.clone(),
                    kinds: Arc::clone(kinds),
                    values: Rc::clone(&context.values),
                };
                Ok((Box::new(source), columns))
            }
            Node::Limit {
                count,
                offset,
                input,
                ..
            } => {
                let skip = u64_arg(&context.values, *offset)?.unwrap_or(0);
                let remaining = u64_arg(&context.values, *count)?.unwrap_or(u64::MAX);
                let (input, columns) = input.open(context, control)?;
                let source = Limit {
                    input,
                    skip,
                    remaining,
                };
                Ok((Box::new(source), columns))
            }
            Node::Sort {
                path,
                keys,
                project,
                window,
                top_k,
                nearest,
                distances,
                input,
            } => {
                let (count, offset) = match window {
                    Some((count, offset)) => (
                        u64_arg(&context.values, *count)?,
                        u64_arg(&context.values, *offset)?,
                    ),
                    None => (None, None),
                };
                let skip = offset.unwrap_or(0);
                let remaining = count.unwrap_or(u64::MAX);
                // A `top_k` with `k` 0 reads nothing (PE3).
                if *top_k && remaining == 0 {
                    return Ok((Box::new(Empty), table_columns()));
                }
                let (input, columns) = input.open(context, control)?;
                let input = preparing(input, &context.queries, Some(path), distances);
                let sorter = Sorter::new(
                    keys.clone(),
                    Arc::clone(project),
                    skip.saturating_add(remaining),
                    context.budgets,
                    context.spill.clone(),
                    path.as_ref().into(),
                );
                let sorting = match nearest {
                    None => Sorting::Rows(sorter),
                    Some((distance, through)) => {
                        // Past the table's columns, the rows hold the plan's extractions.
                        let width = context.kinds.len() - context.extractions.len();
                        let start = through.as_ref().map(|through| Start {
                            table: Rc::clone(&context.table),
                            through: through.clone(),
                            vector: (query_vector(
                                &context.extractions,
                                width,
                                *distance,
                                &context.values.args,
                            ))
                            .clone(),
                            k: remaining,
                            budgets: context.budgets,
                            spill: context.spill.clone(),
                            // A plan's input may give a primary key more than once (VQ8).
                            members: Members::Keys,
                            fallback: Sorter::new(
                                keys.clone(),
                                Arc::clone(project),
                                skip.saturating_add(remaining),
                                context.budgets,
                                context.spill.clone(),
                                path.as_ref().into(),
                            )
                            .distinct(),
                        });
                        let sorter = sorter.distinct();
                        Sorting::Nearest(NearestSearch::new(
                            sorter,
                            *distance,
                            Arc::clone(path),
                            start,
                        ))
                    }
                };
                let sort = Sort {
                    input: Some((input, sorting)),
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
                Ok((source, columns))
            }
            Node::Aggregate {
                path,
                aggregates,
                kinds,
                result,
                count_rows,
                distances,
                input,
            } => {
                let (input, columns) = input.open(context, control)?;
                let input = preparing(input, &context.queries, Some(path), distances);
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
                Ok((Box::new(source), table_columns()))
            }
            Node::Keys {
                path,
                intersect,
                kept,
                inputs,
                laid_out,
            } => {
                if !laid_out {
                    return Err(broken(
                        "a key set whose inputs do not give the primary key at the table's positions",
                    ));
                }
                let inputs = (inputs.iter())
                    .map(|node| node.open(context, control))
                    .collect::<Result<Vec<_>>>()?;
                let combine = if *intersect {
                    Combine::Intersect {
                        inputs: inputs.len(),
                    }
                } else {
                    Combine::Union
                };
                let set = KeySet::new(
                    combine,
                    KeyOrder::Keys,
                    kept.clone(),
                    context.budgets,
                    context.spill.clone(),
                    path.as_ref().into(),
                );
                let source = Keys {
                    inputs,
                    intersect: *intersect,
                    set: Some(set),
                    rows: None,
                };
                Ok((Box::new(source), rows(table_columns())))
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
    /// The `like` patterns of the residual, tokenized at its first read.
    patterns: Option<Patterns>,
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
            let Some(pred) = &self.residual else {
                return Ok(Some(row));
            };
            let patterns = match &mut self.patterns {
                Some(patterns) => patterns,
                None => self.patterns.insert(Patterns::new(
                    pred,
                    &self.kinds,
                    &self.values.args,
                    control,
                    &self.path,
                )?),
            };
            let predicate = Predicate {
                pred,
                kinds: &self.kinds,
                args: &self.values.args,
                lists: &self.values.lists,
                patterns,
            };
            let passes = predicate.passes(&self.columns, &row);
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
    /// The memory of the heads, given back as they are read and when the merge is dropped.
    held: Option<Held>,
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
            held: None,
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
        let held = self.held.get_or_insert_with(|| control.held());
        held.reserve(control, key.len() as u64 + HEAD_OVERHEAD, path)?;
        self.heads[at] = Some(row);
        self.heap.push(Head {
            key,
            stream: at,
            backward: self.backward,
        });
        Ok(())
    }

    /// Gives back the memory of `head`, read, which the scan at `path` kept.
    fn release(&mut self, head: &Head, control: &mut Control, path: &str) {
        if let Some(held) = &mut self.held {
            held.release(control, head.key.len() as u64 + HEAD_OVERHEAD, path);
        }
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
        self.release(&top, control, path);
        let row = self.heads[top.stream].take();
        // The same entry from other intervals is given once.
        while self.heap.peek().is_some_and(|h| h.key == top.key) {
            let same = self.heap.pop().expect("peeked");
            self.release(&same, control, path);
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
    path: Arc<str>,
    /// The `like` patterns of the predicate, tokenized at its first read.
    patterns: Option<Patterns>,
    input: Box<dyn Source<'t> + 't>,
    columns: Columns,
    pred: Pred,
    kinds: Arc<[ColumnKind]>,
    values: Rc<Values>,
}

impl<'t> Source<'t> for Filter<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let patterns = match &mut self.patterns {
            Some(patterns) => patterns,
            None => self.patterns.insert(Patterns::new(
                &self.pred,
                &self.kinds,
                &self.values.args,
                control,
                &self.path,
            )?),
        };
        let predicate = Predicate {
            pred: &self.pred,
            kinds: &self.kinds,
            args: &self.values.args,
            lists: &self.values.lists,
            patterns,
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

/// The rows of its input sorted, at its first read; for a `nearest`, those its search finds.
struct Sort<'t> {
    input: Option<(Box<dyn Source<'t> + 't>, Sorting<'t>)>,
    columns: Columns,
    rows: Option<SortedRows<'t>>,
}

impl<'t> Source<'t> for Sort<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if let Some((mut input, mut sorter)) = self.input.take() {
            // Each row is read in the place of the previous one, which the sort did not keep (RR14).
            let mut more = sorter.begin(control)?;
            let mut slot = RawRow::Vacant;
            while more && input.next_into(control, &mut slot)? {
                more = sorter.push(&self.columns, &mut slot, control)?;
            }
            drop(slot);
            drop(input);
            self.rows = Some(sorter.finish(&self.columns, None, control)?);
        }
        let next = self.rows.as_mut().and_then(|rows| rows.next_row(control));
        let Some(row) = next.transpose()? else {
            // Consumed: the rows give their memory back.
            self.rows = None;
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
/// order: grouped by the [`KeySet`], which spills past the memory budget (PE3).
struct Keys<'t> {
    inputs: Vec<(Box<dyn Source<'t> + 't>, Columns)>,
    /// Whether the keys are an intersection's: past an input without rows, it reads no other (PE13).
    intersect: bool,
    set: Option<KeySet<'t>>,
    rows: Option<KeyRows<'t>>,
}

impl<'t> Source<'t> for Keys<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if let Some(mut set) = self.set.take() {
            let inputs = std::mem::take(&mut self.inputs);
            for (input, (mut source, columns)) in inputs.into_iter().enumerate() {
                let mut any = false;
                while let Some(row) = source.next(control)? {
                    any = true;
                    set.push(input, &columns, &row, control)?;
                }
                // No key is in every input once one gives none: the others are not needed.
                if self.intersect && !any {
                    break;
                }
            }
            self.rows = Some(set.finish(control)?);
        }
        match &mut self.rows {
            Some(rows) => rows.next(control),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::value::ColumnType;

    use super::super::exec::OWNED;

    fn control() -> Control {
        let budgets = ExecutionBudgets {
            memory_bytes: 1 << 20,
            spill_bytes: 0,
            rows_examined: None,
            deadline_ms: None,
            max_lookup_points: 10,
        };
        Control::new(None, budgets, None, Arc::from("/root"))
    }

    /// Rows of one `i64` column, then a failure when `fails`, and then the end.
    struct Stream {
        values: Vec<i64>,
        fails: bool,
    }

    impl<'t> Source<'t> for Stream {
        fn next(&mut self, _: &mut Control) -> Result<Option<RawRow<'t>>> {
            if self.values.is_empty() {
                if std::mem::take(&mut self.fails) {
                    return Err(Error::Misuse {
                        folder: None,
                        reason: "a failure of the test",
                    });
                }
                return Ok(None);
            }
            Ok(Some(RawRow::Owned(
                vec![Value::I64(self.values.remove(0))],
                Vec::new(),
            )))
        }
    }

    /// R4/R3-u64-arg-panic and R1-001 of T2b's review: a `count`, `offset` or `k` that is not a `u64` fails with misuse
    /// instead of a panic; an absent one is none, and a `u64` its value.
    #[test]
    fn a_count_that_is_not_a_u64_fails_with_misuse() {
        let values = Values {
            args: vec![
                Arg::Scalar(Value::U64(7)),
                Arg::Scalar(Value::I64(7)),
                Arg::List(None),
            ],
            lists: Vec::new(),
        };
        assert_eq!(u64_arg(&values, None).unwrap(), None);
        assert_eq!(u64_arg(&values, Some(0)).unwrap(), Some(7));
        for param in [1, 2, 3] {
            let error = u64_arg(&values, Some(param)).unwrap_err();
            assert!(
                matches!(error, Error::Misuse { reason, .. } if reason.contains("other than a u64")),
                "{error:?}"
            );
        }
    }

    /// R4-merge-reservation-leak of T2's review: the heads' memory goes back when a parent stops reading the merge
    /// early and drops it, and when it fails.
    #[test]
    fn a_merge_gives_back_its_heads_memory_when_dropped_early_or_after_a_failure() {
        for fails in [false, true] {
            let mut control = control();
            let mut streams: Vec<Box<dyn Source<'static>>> = vec![
                Box::new(Stream {
                    values: vec![1, 4],
                    fails: false,
                }),
                Box::new(Stream {
                    values: vec![2],
                    fails,
                }),
            ];
            let order = vec![(0, KeyColumn::primary(ColumnType::I64))];
            let path: Arc<str> = Arc::from("/root");
            let mut merge = Merge::new(streams.len(), order, false);
            let mut next = |merge: &mut Merge<'static>, control: &mut Control| {
                merge.next(&mut streams, &OWNED, &path, control)
            };
            assert!(next(&mut merge, &mut control).unwrap().is_some());
            assert!(control.memory() > 0);
            if fails {
                assert!(next(&mut merge, &mut control).unwrap().is_some());
                assert!(next(&mut merge, &mut control).is_err());
            }
            drop(merge);
            assert_eq!(control.memory(), 0, "fails: {fails}");
        }
    }

    /// A source that counts its reads in `reads`, giving the rows of `stream`.
    struct Counted {
        stream: Stream,
        reads: Rc<std::cell::Cell<usize>>,
    }

    impl<'t> Source<'t> for Counted {
        fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
            self.reads.set(self.reads.get() + 1);
            self.stream.next(control)
        }
    }

    /// R3-intersect-short-circuit-untested of T3's review (PE13): a `key_intersect` whose first input gives no row
    /// reads none of the others and gives no row; with rows in every input it reads them all and gives the common
    /// keys in ascending order.
    #[test]
    fn a_key_intersect_reads_no_input_after_one_without_rows() {
        let run = |values: [Vec<i64>; 3]| {
            let mut control = control();
            let reads: Vec<Rc<std::cell::Cell<usize>>> = (0..3).map(|_| Rc::default()).collect();
            let inputs = (values.into_iter().zip(&reads))
                .map(|(values, reads)| {
                    let source: Box<dyn Source<'static>> = Box::new(Counted {
                        stream: Stream {
                            values,
                            fails: false,
                        },
                        reads: Rc::clone(reads),
                    });
                    (source, OWNED)
                })
                .collect();
            let kept = KeptColumns::keys(vec![(0, KeyColumn::primary(ColumnType::I64))], 1);
            let set = KeySet::new(
                Combine::Intersect { inputs: 3 },
                KeyOrder::Keys,
                kept,
                control.budgets,
                None,
                "/root".into(),
            );
            let mut keys = Keys {
                inputs,
                intersect: true,
                set: Some(set),
                rows: None,
            };
            let mut rows = Vec::new();
            while let Some(row) = keys.next(&mut control).unwrap() {
                rows.push(OWNED.value(&row, 0).into_owned());
            }
            let reads: Vec<usize> = reads.iter().map(|r| r.get()).collect();
            (rows, reads)
        };
        let (rows, reads) = run([vec![], vec![1, 2], vec![2]]);
        assert!(rows.is_empty());
        assert_eq!(reads, [1, 0, 0], "only the empty first input is read");
        let (rows, reads) = run([vec![3, 1, 2], vec![2, 3], vec![3, 2, 5]]);
        assert_eq!(rows, [Value::I64(2), Value::I64(3)]);
        assert_eq!(reads, [4, 3, 4], "each input to its end");
    }

    /// R3-error-then-empty of T2's review: after a failure, a read of the tree fails with misuse, though the operator
    /// that failed would then give a clean end.
    #[test]
    fn after_a_failure_every_read_of_a_tree_fails() {
        let mut control = control();
        let mut root = Guarded {
            source: Box::new(Stream {
                values: vec![7],
                fails: true,
            }),
            failed: false,
        };
        assert!(root.next(&mut control).unwrap().is_some());
        assert!(root.next(&mut control).is_err());
        for _ in 0..2 {
            assert!(matches!(
                root.next(&mut control),
                Err(Error::Misuse { reason, .. }) if reason == "the execution of the plan failed"
            ));
        }
    }
}
