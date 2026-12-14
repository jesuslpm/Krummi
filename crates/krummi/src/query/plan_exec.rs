//! Statements of plans (PE1, PE4, PE7, PE8 of the plans and explain PRD): a plan bound to the catalog a transaction
//! sees, compiled into a query's stages when its shape is one of a query's ([`lower`](super::lower)), over a query's path
//! or over the lookup of a key set, or into the tree of the general executor ([`tree`](super::tree)), and its executions
//! admitted as PE8 says.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::Result;
use crate::table::TableSchema;
use crate::table::projection::RowColumns;
use crate::table::value::Value;

use super::access::{QueryTx, TableAccess};
use super::bind::{
    Bound as BoundQuery, BoundOutput, Pred, ValueCheck, check_values, distance_checks, leaves,
    pattern_checks,
};
use super::bind_plan::{
    BoundEq, BoundNode, BoundOp, BoundPlan, bind_plan, open_plan_table, single_ref,
};
use super::cursor::{Cursor, Execution, RowsFrom};
use super::exec::{Arg, Control, cancelled, normalize_list};
use super::explain::preorder_paths;
use super::extract::Queries;
use super::limits::{CancelToken, ExecuteOptions, ExecutionBudgets, exceeded, names};
use super::lower::{Lowered, LoweredRows, Slot, each_position, inputs, lower};
use super::metrics::Meter;
use super::model::{Expr, NodePaths, Operand, Param};
use super::operators::{Op, Operator, Plan};
use super::plan::{counts_rows, max_points};
use super::record::Taken;
use super::sort::SpillPlace;
use super::statement::{Compiled, Opened, Stages};
use super::tree::{Context, DistanceFinder, Distances, Template, Values, preparing};

/// How a compiled plan runs.
#[derive(Debug)]
pub(crate) enum Route {
    /// On the stages of a query, as its query; `count_rows` when the table's row count answers its aggregates.
    Lowered {
        compiled: Compiled,
        count_rows: bool,
    },
    /// On the stages of `bound`, a query, over the rows of `template`, the general executor's `key_lookup` of a key set,
    /// which `description` names.
    KeySet {
        template: Template,
        bound: Arc<BoundQuery>,
        reads: StageReads,
        description: String,
    },
    /// In the general executor, whose root the cursor reads through `bound`, a query that only projects.
    General {
        template: Template,
        bound: Arc<BoundQuery>,
        reads: StageReads,
    },
}

/// The query vectors that the stages of a route over a tree prepare before the first row of its root (VQ17).
#[derive(Debug)]
pub(crate) struct StageReads {
    /// The distances the stages read.
    distances: Distances,
    /// The path of the stages' `nearest`, which counts them; without one, the scan's.
    path: Option<Arc<str>>,
}

impl StageReads {
    /// What the stages of `bound` read of the rows of `template`'s root: those of its filter, its sort keys and its
    /// columns, or its aggregates'; no distance when they are an aggregate's rows, whose columns are its results. Finds
    /// the distances each node of `template` reads ([`Template::read_distances`]), and fails with the out-of-memory
    /// class if the system does not provide their lists (RR8).
    fn new(template: &mut Template, bound: &BoundQuery) -> Result<StageReads> {
        let width = bound.columns.len();
        let mut found = DistanceFinder::new(width, &bound.extractions);
        if !template.read_distances(width, &bound.extractions)? {
            if let Some(predicate) = &bound.predicate {
                each_position(predicate, &mut |at| found.add(at))?;
            }
            match &bound.output {
                BoundOutput::Rows {
                    sort,
                    project,
                    nearest,
                    ..
                } => {
                    let at = (sort.iter().map(|k| k.col))
                        .chain(project.iter().copied())
                        .chain(*nearest);
                    for at in at {
                        found.add(at)?;
                    }
                }
                BoundOutput::Aggregate(aggregates) => {
                    for at in aggregates.iter().filter_map(|a| a.col) {
                        found.add(at)?;
                    }
                }
            }
        }
        let distances = found.finish();
        let path = match &bound.output {
            BoundOutput::Rows {
                nearest: Some(_), ..
            } => bound.paths.nearest.as_deref().map(Arc::from),
            _ => None,
        };
        Ok(StageReads { distances, path })
    }
}

/// How the stages of a cursor read the rows of a route's tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TreeStages {
    /// Whether the stages read the values of the execution: they filter, sort or cut the rows.
    pub values: bool,
    /// Whether the stages filter the rows with their query's predicate.
    pub filter: bool,
    /// Whether the rows come in the order of the stages' sort keys, so that they do not sort them.
    pub ordered: bool,
}

impl Route {
    /// The tree of a route over the general executor, the query whose stages read its root, and how they read it;
    /// `None` for a lowered plan.
    pub(crate) fn tree(&self) -> Option<(&Template, &Arc<BoundQuery>, &StageReads, TreeStages)> {
        match self {
            Route::Lowered { .. } => None,
            // The key set gives its rows in the order of their keys, never in the order of a sort of the chain above
            // its lookup, and the stages filter, sort and cut them as the plan says.
            Route::KeySet {
                template,
                bound,
                reads,
                ..
            } => {
                let stages = TreeStages {
                    values: true,
                    filter: bound.predicate.is_some(),
                    ordered: false,
                };
                Some((template, bound, reads, stages))
            }
            // The root gives the plan's rows in the plan's order: the stages only project them, and never sort them.
            Route::General {
                template,
                bound,
                reads,
            } => {
                debug_assert!(
                    matches!(&bound.output, BoundOutput::Rows { sort, .. } if sort.is_empty()),
                    "the query of a general route has no sort"
                );
                let stages = TreeStages {
                    values: false,
                    filter: false,
                    ordered: true,
                };
                Some((template, bound, reads, stages))
            }
        }
    }
}

/// What admitting an execution checks against `max_lookup_points` (PE8), in the order of the document.
#[derive(Debug)]
enum Check {
    /// The list of a filter's `in`, at its slot.
    List {
        param: usize,
        slot: usize,
        path: Box<str>,
    },
    /// The points of a scan: for each interval, the slots of its lists.
    Points {
        path: Box<str>,
        intervals: Vec<Vec<usize>>,
    },
}

/// A bound plan compiled for one catalog state of its table.
#[derive(Debug)]
pub(crate) struct CompiledPlan {
    pub bound: BoundPlan,
    pub route: Route,
    slots: Vec<Slot>,
    checks: Vec<Check>,
    rows: Arc<RowColumns>,
}

/// The admission checks of `op` and its inputs, in document order: an operator's members come before its inputs.
/// `next` is the next slot of the intervals' lists, numbered in the same order as the routes number them.
fn checks(op: &BoundOp, next: &mut usize, out: &mut Vec<Check>) {
    match &op.node {
        BoundNode::Filter { predicate, .. } => {
            fn ins(pred: &Pred, out: &mut Vec<Check>) {
                match pred {
                    Pred::In {
                        param, list, path, ..
                    } => out.push(Check::List {
                        param: *param,
                        slot: *list,
                        path: path.clone(),
                    }),
                    Pred::Not(arg) | Pred::Quantified { condition: arg, .. } => ins(arg, out),
                    Pred::And(args) | Pred::Or(args) => args.iter().for_each(|a| ins(a, out)),
                    Pred::Cmp { .. }
                    | Pred::Text { .. }
                    | Pred::IsNull { .. }
                    | Pred::Exists { .. } => {}
                }
            }
            ins(predicate, out);
        }
        BoundNode::TableScan(scan) | BoundNode::IndexScan { scan, .. } => {
            let intervals = (scan.ranges.iter())
                .map(|range| {
                    let lists = range
                        .eq
                        .iter()
                        .filter(|e| matches!(e, BoundEq::Param { list: true, .. }));
                    lists
                        .map(|_| {
                            *next += 1;
                            *next - 1
                        })
                        .collect()
                })
                .collect();
            out.push(Check::Points {
                path: op.path.clone(),
                intervals,
            });
        }
        _ => {}
    }
    for input in inputs(op) {
        checks(input, next, out);
    }
}

impl CompiledPlan {
    /// `plan` bound to `schema` and compiled; `prefix` goes before every path of its errors. Nothing is estimated.
    pub(crate) fn new(plan: &Plan, schema: &TableSchema, prefix: &str) -> Result<CompiledPlan> {
        let bound = bind_plan(plan, schema, prefix)?;
        let mut checks_found = Vec::new();
        checks(&bound.root, &mut bound.lists.clone(), &mut checks_found);
        let (route, slots) = match lower(&bound, schema) {
            Some(Lowered {
                query,
                rows: LoweredRows::Path(candidates),
                count_rows,
                slots,
            }) => {
                let compiled = Compiled {
                    bound: Arc::new(query),
                    candidates,
                    rows: Arc::default(),
                };
                (
                    Route::Lowered {
                        compiled,
                        count_rows,
                    },
                    slots,
                )
            }
            Some(Lowered {
                query,
                rows:
                    LoweredRows::KeySet {
                        mut template,
                        description,
                    },
                slots,
                ..
            }) => {
                let route = Route::KeySet {
                    reads: StageReads::new(&mut template, &query)?,
                    template,
                    bound: Arc::new(query),
                    description,
                };
                (route, slots)
            }
            None => {
                let mut template = Template::new(&bound, schema);
                let query = BoundQuery {
                    table_id: bound.table_id,
                    schema_state: bound.schema_state,
                    index_state: bound.index_state,
                    columns: bound.columns.clone(),
                    kinds: (bound.columns.iter().map(|c| c.kind))
                        .chain(bound.extractions.iter().map(|x| x.kind()))
                        .collect(),
                    extractions: Arc::clone(&bound.extractions),
                    predicate: None,
                    lists: 0,
                    output: BoundOutput::Rows {
                        sort: Vec::new(),
                        count: None,
                        offset: None,
                        project: Arc::clone(&template.layout),
                        nearest: None,
                        through: None,
                    },
                    params: bound.params.clone(),
                    result: Arc::clone(&bound.result),
                    used: Vec::new(),
                    paths: NodePaths {
                        scan: bound.root.path.to_string(),
                        filter: None,
                        aggregate: None,
                        sort: None,
                        limit: None,
                        project: None,
                        nearest: None,
                    },
                    scan_path: Arc::from(&*bound.root.path),
                };
                let slots = template.slots.clone();
                let route = Route::General {
                    reads: StageReads::new(&mut template, &query)?,
                    template,
                    bound: Arc::new(query),
                };
                (route, slots)
            }
        };
        let rows = match &route {
            Route::Lowered { compiled, .. } => Arc::clone(&compiled.rows),
            Route::KeySet { .. } | Route::General { .. } => Arc::default(),
        };
        Ok(CompiledPlan {
            bound,
            route,
            slots,
            checks: checks_found,
            rows,
        })
    }
}

/// What opening an execution of a compiled plan takes besides its values: the deadline from the call, the budgets, the
/// cancellation, the planning budget of a lowered plan's path, and the meter of an explained execution.
pub(crate) struct Opening {
    pub deadline: Option<std::time::Instant>,
    pub budgets: ExecutionBudgets,
    pub cancel: Option<CancelToken>,
    pub planning: u64,
    pub meter: Option<Box<Meter>>,
}

impl CompiledPlan {
    /// The values of an execution as its route reads them, once their lists and points pass `max_lookup_points` (PE8):
    /// the scalars, with each list in its slot, normalized for its column (CU7). Without `max_lookup_points`, nothing is
    /// checked: the values were admitted by the query whose explanation this plan is, which never fails by its path's
    /// points.
    #[allow(clippy::type_complexity)]
    pub(crate) fn admit(
        &self,
        values: &[Option<Arg>],
        max_lookup_points: Option<u64>,
    ) -> Result<(Vec<Arg>, Vec<Option<Vec<Value<'static>>>>)> {
        let over = |n: u64| max_lookup_points.filter(|&max| n > max);
        let value = |p: usize| values[p].as_ref().expect("set");
        let slots = &self.slots;
        let mut lists: Vec<Option<Vec<Value<'static>>>> = vec![None; slots.len()];
        let normalized = |slot: usize, lists: &mut Vec<Option<Vec<Value<'static>>>>| {
            if let Arg::List(Some(list)) = value(slots[slot].param) {
                lists[slot] = Some(normalize_list(&slots[slot].kind, list.clone()));
            }
        };
        for check in &self.checks {
            match check {
                Check::List { param, slot, path } => {
                    if let Arg::List(Some(list)) = value(*param)
                        && let Some(max) = over(list.len() as u64)
                    {
                        return Err(exceeded(names::MAX_LOOKUP_POINTS, max, Some(path)));
                    }
                    normalized(*slot, &mut lists);
                }
                Check::Points { path, intervals } => {
                    let mut points = 0u64;
                    for interval in intervals {
                        // A range without lists counts no points (PE8, PRD v1.1): it is not a lookup by lists.
                        if interval.is_empty() {
                            continue;
                        }
                        let mut product = 1u64;
                        for &slot in interval {
                            normalized(slot, &mut lists);
                            let n = lists[slot].as_ref().map_or(0, Vec::len);
                            product = product.saturating_mul(n as u64);
                        }
                        points = points.saturating_add(product);
                    }
                    if let Some(max) = over(points) {
                        return Err(exceeded(names::MAX_LOOKUP_POINTS, max, Some(path)));
                    }
                }
            }
        }
        let kept: Vec<Arg> = (0..values.len())
            .map(|p| match value(p) {
                Arg::Scalar(value) => Arg::Scalar(value.clone()),
                Arg::List(_) => Arg::List(None),
            })
            .collect();
        Ok((kept, lists))
    }

    /// Opens the cursor of an execution over `table` with the values `admit` gave, by its route.
    pub(crate) fn open<'t>(
        &self,
        tx: &'t dyn QueryTx,
        table: Rc<dyn TableAccess<'t> + 't>,
        kept: Vec<Arg>,
        lists: Vec<Option<Vec<Value<'static>>>>,
        opening: Opening,
    ) -> Result<Cursor<'t>> {
        let Opening {
            deadline,
            budgets,
            cancel,
            planning,
            meter,
        } = opening;
        let control = |scan_path: &Arc<str>| {
            let mut control =
                Control::new(deadline, budgets, cancel.clone(), Arc::clone(scan_path));
            control.meter = meter;
            control
        };
        if let Route::Lowered {
            compiled: lowered,
            count_rows,
        } = &self.route
        {
            let bound = &lowered.bound;
            let control = control(&bound.scan_path);
            let row_count = if *count_rows && counts_rows(bound) {
                Some(table.row_count().map_err(|e| control.store_error(e))?)
            } else {
                None
            };
            let lookup = (row_count.is_none())
                .then(|| lowered.candidates.plan_lookup(&lists))
                .flatten();
            let stages = Stages {
                compiled: lowered,
                args: kept,
                lists,
                control,
                row_count,
                lookup,
                planning,
                forced: None,
                explain: false,
                record: false,
            };
            return stages.run(tx, table, &mut Opened::default());
        }
        let (template, bound, reads, stages) = self.route.tree().expect("a route over a tree");
        let mut control = control(&bound.scan_path);
        let folder = tx.folder().map(|f| f.to_path_buf());
        let spill = folder.clone().map(|folder| SpillPlace { folder });
        let (args, stage_lists) = match stages.values {
            true => (kept.clone(), lists.clone()),
            false => (Vec::new(), Vec::new()),
        };
        let context = Context {
            table: Rc::clone(&table),
            rows: Arc::clone(&self.rows),
            kinds: Arc::clone(&bound.kinds),
            extractions: Arc::clone(&bound.extractions),
            // Each prepared by the first node that reads it, before its first row (VQ17); none for stages that give no
            // row, as with a `k` or a `count` of 0 (VQ5).
            queries: match &bound.output {
                BoundOutput::Rows { count: Some(c), .. }
                    if matches!(kept.get(*c), Some(Arg::Scalar(Value::U64(0)))) =>
                {
                    Queries::default()
                }
                _ => Queries::copied(&bound.extractions, &kept)?,
            },
            values: Rc::new(Values { args: kept, lists }),
            budgets,
            spill: spill.clone(),
            folder,
            max_points: max_points(budgets.max_lookup_points),
        };
        let (root, columns) = template.open(&context, &mut control)?;
        let root = preparing(
            root,
            &context.queries,
            reads.path.as_ref(),
            &reads.distances,
        );
        // Only a sort of the stages spills.
        let sorts = matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
        let exec = Execution {
            bound: Arc::clone(bound),
            args,
            lists: stage_lists,
            rows: RowsFrom::Source(root),
            columns,
            queries: context.queries.clone(),
            ordered: stages.ordered,
            filter: stages.filter,
            row_count: None,
            control,
            spill: spill.filter(|_| sorts),
        };
        Ok(Cursor::new(exec, table))
    }

    /// How the rows of an execution with the lists `lists` come, for its explanation: from the table's row count,
    /// from lookups by the primary key, or from a source.
    pub(crate) fn rows_from(&self, lists: &[Option<Vec<Value<'static>>>]) -> PlanRows {
        match &self.route {
            Route::Lowered {
                compiled: lowered,
                count_rows,
            } => {
                if *count_rows && counts_rows(&lowered.bound) {
                    PlanRows::RowCount
                } else if lowered.candidates.plan_lookup(lists).is_some() {
                    PlanRows::Lookup
                } else {
                    PlanRows::Source
                }
            }
            _ => PlanRows::Source,
        }
    }
}

/// How the rows of an execution of a plan come ([`CompiledPlan::rows_from`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanRows {
    RowCount,
    Lookup,
    Source,
}

/// The values an execution of `plan` admits before its budgets, in the order they appear in the document (PE8, TJ18):
/// the parameters of `count` and `offset` of each `limit` and of `k` and `offset` of each `top_k`, which cannot be null,
/// the `k` of each `nearest`, from 0 to 10,000, the patterns of the `like` expressions of its filters, and the query
/// vectors of its cosine distances (VQ13).
fn value_checks(plan: &Plan, prefix: &str) -> Vec<ValueCheck> {
    fn walk(o: &Operator, params: &[Param], prefix: &str, out: &mut Vec<(u32, ValueCheck)>) {
        let (refs, message) = match &o.op {
            Op::Limit { limit, .. } => (
                [limit.count.as_ref(), limit.offset.as_ref()],
                "count and offset cannot be null",
            ),
            Op::TopK { k, offset, .. } => {
                ([Some(k), offset.as_ref()], "k and offset cannot be null")
            }
            _ => ([None, None], ""),
        };
        for r in refs.into_iter().flatten() {
            let check = ValueCheck::NotNull {
                param: r.index,
                path: format!("{prefix}{}", o.at.path).into(),
                message,
            };
            out.push((r.at.order, check));
        }
        if let Op::Nearest { k, .. } = &o.op {
            let check = ValueCheck::NearestK {
                param: k.index,
                path: format!("{prefix}{}", o.at.path).into(),
            };
            out.push((k.at.order, check));
        }
        let operands: Vec<&Operand> = match &o.op {
            Op::Filter { predicate, .. } => (leaves(predicate).into_iter())
                .filter_map(Expr::operand)
                .collect(),
            Op::Project { columns, .. } => columns.iter().map(|p| &p.col).collect(),
            Op::Sort { keys, .. } | Op::TopK { keys, .. } => keys.iter().map(|k| &k.col).collect(),
            Op::Nearest { col, .. } => vec![col],
            Op::Aggregate { aggregates, .. } => {
                aggregates.iter().filter_map(|a| a.col.as_ref()).collect()
            }
            _ => Vec::new(),
        };
        distance_checks(operands.into_iter(), params, prefix, out);
        match &o.op {
            Op::Filter { predicate, .. } => pattern_checks(predicate, prefix, out),
            // The pattern of a `like_prefix`, at its interval (TJ18).
            Op::TableScan(scan) | Op::IndexScan(scan) => {
                for range in &scan.ranges {
                    if let Some(p) = &range.like_prefix {
                        let check = ValueCheck::Pattern {
                            param: p.index,
                            path: format!("{prefix}{}", range.at.path).into(),
                        };
                        out.push((p.at.order, check));
                    }
                }
            }
            _ => {}
        }
        for input in o.op.inputs() {
            walk(input, params, prefix, out);
        }
    }
    let mut out = Vec::new();
    walk(&plan.root, &plan.params, prefix, &mut out);
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, check)| check).collect()
}

/// What a statement of a plan keeps.
#[derive(Debug)]
pub(crate) struct PlanStatement {
    pub plan: Arc<Plan>,
    prefix: Box<str>,
    checks: Vec<ValueCheck>,
    compiled: Mutex<Arc<CompiledPlan>>,
}

/// Whether `bound` was bound to the catalog state of `schema`.
fn same_state(bound: &BoundPlan, schema: &TableSchema) -> bool {
    bound.table_id == schema.table_id()
        && bound.schema_state == schema.schema_state()
        && bound.index_state == schema.index_state()
}

impl PlanStatement {
    /// Binds `plan` to the catalog `tx` sees and compiles it, without planning or waiting for a sample (PE1, PE7).
    pub(crate) fn prepare(tx: &dyn QueryTx, plan: Plan, prefix: &str) -> Result<PlanStatement> {
        let table = open_plan_table(tx, single_ref(&plan, prefix)?, prefix)?;
        let compiled = CompiledPlan::new(&plan, &*table.schema()?, prefix)?;
        drop(table);
        let plan = Plan {
            multi_entry: compiled.bound.multi_entry,
            ..plan
        };
        Ok(PlanStatement {
            checks: value_checks(&plan, prefix),
            plan: Arc::new(plan),
            prefix: prefix.into(),
            compiled: Mutex::new(Arc::new(compiled)),
        })
    }

    /// The compiled plan its last execution used, or the one it was prepared with.
    pub(crate) fn compiled(&self) -> Arc<CompiledPlan> {
        Arc::clone(&self.compiled.lock().expect("not poisoned"))
    }

    /// The table and the compiled plan for the catalog that `tx` sees: the one it has for the same state, else the plan
    /// bound again, which fails with different schema when its `refs` no longer match (PE7).
    #[allow(clippy::type_complexity)]
    pub(crate) fn compiled_for<'t>(
        &self,
        tx: &'t dyn QueryTx,
    ) -> Result<(Rc<dyn TableAccess<'t> + 't>, Arc<CompiledPlan>)> {
        let current = self.compiled();
        let refs = self
            .plan
            .refs
            .first()
            .expect("a prepared plan has its table");
        let table = open_plan_table(tx, refs, &self.prefix)?;
        let schema = table.schema()?;
        if same_state(&current.bound, &schema) {
            drop(schema);
            return Ok((table, current));
        }
        let compiled = Arc::new(CompiledPlan::new(&self.plan, &schema, &self.prefix)?);
        drop(schema);
        *self.compiled.lock().expect("not poisoned") = Arc::clone(&compiled);
        Ok((table, compiled))
    }

    /// Fails an execution whose `count`, `offset` or `k` is null, or whose `like` pattern is invalid (PE8, TJ18).
    pub(crate) fn check_values(&self, values: &[Option<Arg>]) -> Result<()> {
        check_values(&self.checks, values)
    }

    /// Executes the plan in `tx` with `values`, every one set, and `budgets` (CU14, PE8): binds it again for another
    /// catalog, checks its `count`, `offset` and `k` and its lists and points, then the cancellation, and opens its
    /// cursor. A recorded execution, given `taken`, measures its operators and puts there, for its record (PE21), how
    /// it ran and the table's schema.
    pub(crate) fn run<'t>(
        &self,
        tx: &'t dyn QueryTx,
        values: &[Option<Arg>],
        options: &ExecuteOptions,
        budgets: ExecutionBudgets,
        planning: u64,
        taken: Option<&mut Option<(Taken, TableSchema)>>,
    ) -> Result<Cursor<'t>> {
        let deadline = budgets.deadline();
        let (table, compiled) = self.compiled_for(tx)?;
        self.check_values(values)?;
        let (kept, lists) = compiled.admit(values, Some(budgets.max_lookup_points))?;
        if options.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(cancelled());
        }
        let record = taken.is_some();
        if let Some(taken) = taken {
            let plan = Taken::Plan {
                plan: Arc::clone(&self.plan),
                compiled: Arc::clone(&compiled),
                prefix: self.prefix.clone(),
                from: compiled.rows_from(&lists),
            };
            *taken = Some((plan, table.schema()?.into_owned()));
        }
        let opened = Opening {
            deadline,
            budgets,
            cancel: options.cancel.clone(),
            planning,
            meter: (record).then(|| Box::new(Meter::new(preorder_paths(&compiled.bound.root)))),
        };
        compiled.open(tx, table, kept, lists, opened)
    }

    /// The route an execution with `values` takes, for the test hook: `general`, `lookup`, or the stages of a query
    /// over the path the planner describes.
    pub(crate) fn route(&self, values: &[Option<Arg>]) -> String {
        let compiled = self.compiled();
        let lists: Vec<Option<Vec<Value<'static>>>> = (compiled.slots.iter())
            .map(|slot| match values[slot.param].as_ref() {
                Some(Arg::List(Some(list))) => Some(list.clone()),
                _ => None,
            })
            .collect();
        match (&compiled.route, compiled.rows_from(&lists)) {
            (Route::General { .. }, _) => "general".to_owned(),
            (Route::KeySet { description, .. }, _) => format!("stages over {description}"),
            (_, PlanRows::RowCount) => "row count".to_owned(),
            (_, PlanRows::Lookup) => "lookup".to_owned(),
            (
                Route::Lowered {
                    compiled: lowered, ..
                },
                PlanRows::Source,
            ) => {
                format!("stages over {}", lowered.candidates.description(0))
            }
        }
    }
}
