//! Statements of plans (PE1, PE4, PE7, PE8 of the plans and explain PRD): a plan bound to the catalog a transaction
//! sees, compiled into a query's stages when its shape is one of a query's ([`lower`](super::lower)), over a query's path
//! or over the lookup of a key set, or into the tree of the general executor ([`tree`](super::tree)), and its executions
//! admitted as PE8 says.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use krummi_pager::{Detail, ErrorKind, QueryError};

use crate::Result;
use crate::table::TableSchema;
use crate::table::projection::RowColumns;
use crate::table::value::Value;

use super::access::{QueryTx, TableAccess};
use super::bind::{Bound as BoundQuery, BoundOutput, Pred};
use super::bind_plan::{
    BoundEq, BoundNode, BoundOp, BoundPlan, bind_plan, open_plan_table, single_ref,
};
use super::cursor::{Cursor, Execution, RowsFrom};
use super::exec::{Arg, Control, cancelled, normalize_list};
use super::limits::{ExecuteOptions, ExecutionBudgets, exceeded, names};
use super::lower::{Lowered, LoweredRows, Slot, inputs, lower};
use super::model::NodePaths;
use super::operators::{Op, Operator, Plan};
use super::plan::{counts_rows, max_points};
use super::sort::SpillPlace;
use super::statement::{Compiled, Stages};
use super::tree::{Context, Template, Values};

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
        description: String,
    },
    /// In the general executor, whose root the cursor reads through `bound`, a query that only projects.
    General {
        template: Template,
        bound: Arc<BoundQuery>,
    },
}

/// What admitting an execution checks against `in_list` (PE8), in the order of the document.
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
                    Pred::Not(arg) => ins(arg, out),
                    Pred::And(args) | Pred::Or(args) => args.iter().for_each(|a| ins(a, out)),
                    Pred::Cmp { .. } | Pred::IsNull { .. } => {}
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
    fn new(plan: &Plan, schema: &TableSchema, prefix: &str) -> Result<CompiledPlan> {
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
                        template,
                        description,
                    },
                slots,
                ..
            }) => {
                let route = Route::KeySet {
                    template,
                    bound: Arc::new(query),
                    description,
                };
                (route, slots)
            }
            None => {
                let template = Template::new(&bound, schema);
                let query = BoundQuery {
                    table_id: bound.table_id,
                    schema_state: bound.schema_state,
                    index_state: bound.index_state,
                    columns: bound.columns.clone(),
                    kinds: bound.columns.iter().map(|c| c.kind).collect(),
                    predicate: None,
                    lists: 0,
                    output: BoundOutput::Rows {
                        sort: Vec::new(),
                        count: None,
                        offset: None,
                        project: Arc::clone(&template.layout),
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
                    },
                    scan_path: Arc::from(&*bound.root.path),
                };
                let slots = template.slots.clone();
                let route = Route::General {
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

/// A `count`, `offset` or `k` of the plan, which an execution cannot give as null (PE8).
#[derive(Debug)]
struct NullCheck {
    param: usize,
    path: Box<str>,
    message: &'static str,
}

/// The parameters of `count` and `offset` of each `limit` and of `k` and `offset` of each `top_k`, in the order they
/// appear in the document.
fn null_checks(plan: &Plan, prefix: &str) -> Vec<NullCheck> {
    fn walk(o: &Operator, prefix: &str, out: &mut Vec<(u32, NullCheck)>) {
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
            let check = NullCheck {
                param: r.index,
                path: format!("{prefix}{}", o.at.path).into(),
                message,
            };
            out.push((r.at.order, check));
        }
        for input in o.op.inputs() {
            walk(input, prefix, out);
        }
    }
    let mut out = Vec::new();
    walk(&plan.root, prefix, &mut out);
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, check)| check).collect()
}

/// What a statement of a plan keeps.
#[derive(Debug)]
pub(crate) struct PlanStatement {
    pub plan: Plan,
    prefix: Box<str>,
    nulls: Vec<NullCheck>,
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
        Ok(PlanStatement {
            nulls: null_checks(&plan, prefix),
            plan,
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
    fn compiled_for<'t>(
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

    /// Executes the plan in `tx` with `values`, every one set, and `budgets` (CU14, PE8): binds it again for another
    /// catalog, checks its `count`, `offset` and `k` and its lists and points, then the cancellation, and opens its
    /// cursor.
    pub(crate) fn run<'t>(
        &self,
        tx: &'t dyn QueryTx,
        values: &[Option<Arg>],
        options: &ExecuteOptions,
        budgets: ExecutionBudgets,
        planning: u64,
    ) -> Result<Cursor<'t>> {
        let deadline = budgets.deadline();
        let (table, compiled) = self.compiled_for(tx)?;
        let value = |p: usize| values[p].as_ref().expect("set");
        for check in &self.nulls {
            if matches!(value(check.param), Arg::Scalar(Value::Null)) {
                return Err(QueryError::new(ErrorKind::InvalidValue, check.message)
                    .at(check.path.to_string())
                    .found(Detail::Null)
                    .into());
            }
        }
        // The lists, normalized for their columns (CU7), and the points of each scan counted with them.
        let slots = &compiled.slots;
        let mut lists: Vec<Option<Vec<Value<'static>>>> = vec![None; slots.len()];
        let normalized = |slot: usize, lists: &mut Vec<Option<Vec<Value<'static>>>>| {
            if let Arg::List(Some(list)) = value(slots[slot].param) {
                lists[slot] = Some(normalize_list(&slots[slot].kind, list.clone()));
            }
        };
        for check in &compiled.checks {
            match check {
                Check::List { param, slot, path } => {
                    if let Arg::List(Some(list)) = value(*param)
                        && list.len() as u64 > budgets.in_list
                    {
                        return Err(exceeded(names::IN_LIST, budgets.in_list, Some(path)));
                    }
                    normalized(*slot, &mut lists);
                }
                Check::Points { path, intervals } => {
                    let mut points = 0u64;
                    for interval in intervals {
                        let mut product = 1u64;
                        for &slot in interval {
                            normalized(slot, &mut lists);
                            let n = lists[slot].as_ref().map_or(0, Vec::len);
                            product = product.saturating_mul(n as u64);
                        }
                        points = points.saturating_add(product);
                    }
                    if points > budgets.in_list {
                        return Err(exceeded(names::IN_LIST, budgets.in_list, Some(path)));
                    }
                }
            }
        }
        if options.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(cancelled());
        }
        let kept: Vec<Arg> = (0..values.len())
            .map(|p| match value(p) {
                Arg::Scalar(value) => Arg::Scalar(value.clone()),
                Arg::List(_) => Arg::List(None),
            })
            .collect();
        match &compiled.route {
            Route::Lowered {
                compiled: lowered,
                count_rows,
            } => {
                let bound = &lowered.bound;
                let control = Control::new(
                    deadline,
                    budgets,
                    options.cancel.clone(),
                    Arc::clone(&bound.scan_path),
                );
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
                };
                stages.run(tx, table).map(|(cursor, ..)| cursor)
            }
            Route::KeySet {
                template, bound, ..
            }
            | Route::General { template, bound } => {
                let control = Control::new(
                    deadline,
                    budgets,
                    options.cancel.clone(),
                    Arc::clone(&bound.scan_path),
                );
                let folder = tx.folder().map(|f| f.to_path_buf());
                let spill = folder.clone().map(|folder| SpillPlace { folder });
                // The stages of a key set's lookup read the values too; the general executor's root only projects.
                let (args, stage_lists, filter) = match &compiled.route {
                    Route::KeySet { .. } => {
                        (kept.clone(), lists.clone(), bound.predicate.is_some())
                    }
                    _ => (Vec::new(), Vec::new(), false),
                };
                let context = Context {
                    table: Rc::clone(&table),
                    rows: Arc::clone(&compiled.rows),
                    kinds: Arc::clone(&bound.kinds),
                    values: Rc::new(Values { args: kept, lists }),
                    budgets,
                    spill: spill.clone(),
                    folder,
                    max_points: max_points(budgets.in_list),
                };
                let (root, columns) = template.open(&context);
                // Only a sort of the stages spills.
                let sorts =
                    matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
                let exec = Execution {
                    bound: Arc::clone(bound),
                    args,
                    lists: stage_lists,
                    rows: RowsFrom::Source(root),
                    columns,
                    ordered: false,
                    filter,
                    row_count: None,
                    control,
                    spill: spill.filter(|_| sorts),
                };
                Ok(Cursor::new(exec, table))
            }
        }
    }

    /// The route an execution with `values` takes, for the test hook: `general`, `lookup`, or the stages of a query
    /// over the path the planner describes.
    pub(crate) fn route(&self, values: &[Option<Arg>]) -> String {
        let compiled = self.compiled();
        match &compiled.route {
            Route::General { .. } => "general".to_owned(),
            Route::KeySet { description, .. } => format!("stages over {description}"),
            Route::Lowered {
                compiled: lowered,
                count_rows,
            } => {
                if *count_rows && counts_rows(&lowered.bound) {
                    return "row count".to_owned();
                }
                let lists: Vec<Option<Vec<Value<'static>>>> = (compiled.slots.iter())
                    .map(|slot| match values[slot.param].as_ref() {
                        Some(Arg::List(Some(list))) => Some(list.clone()),
                        _ => None,
                    })
                    .collect();
                match lowered.candidates.plan_lookup(&lists) {
                    Some(_) => "lookup".to_owned(),
                    None => format!("stages over {}", lowered.candidates.description(0)),
                }
            }
        }
    }
}
