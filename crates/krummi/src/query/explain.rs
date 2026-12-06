//! The explanation of a statement (PE9–PE13 of the plans and explain PRD): the plan Krummi chooses, written as a
//! `plan/1` ([`plan_of`](super::plan_of) for a query), with the estimates of each operator
//! ([`diagnose`](super::diagnose)) and, when it is executed, what each one did ([`metrics`](super::metrics)).
//!
//! The plan of an explanation is prepared again with the prefix `/plan`, so that its operators' paths are their JSON
//! Pointers in the explanation (`/plan/root/input`), which `node` gives; an explained execution runs that plan with the
//! statement's values, which takes the route its statement takes (PE4), and a failure after it started names the
//! operator by the same pointer.

use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::table::TableSchema;
use crate::table::value::Value;
use crate::{Error, Result};

use super::access::{QueryTx, TableAccess};
use super::bind::BoundOutput;
use super::bind_plan::{BoundNode, BoundOp, BoundPlan, bind_plan};
use super::cursor::Tally;
use super::diagnose::{Confidence, NodeEstimate, estimate_plan};
use super::exec::{Arg, Control};
use super::limits::{CancelToken, ExecuteOptions, ExecutionBudgets};
use super::lower::inputs;
use super::metrics::{Meter, NodeMeasure};
use super::model::Query;
use super::operators::Plan;
use super::plan::{Planning, choose, counts_rows, total_cost};
use super::plan_exec::{CompiledPlan, Opening, PlanRows};
use super::plan_of::{Way, plan_of};
use super::statement::{Args, Compiled};

/// How a statement is explained (PE9).
#[derive(Debug, Clone, Copy)]
pub enum Explain<'a> {
    /// The plan Krummi would choose without knowing the values.
    WithoutValues,
    /// The plan it would choose with these values.
    WithValues(&'a Args),
    /// The plan with these values, executed within `options`: its rows are read and dropped.
    Executed(&'a Args, &'a ExecuteOptions),
}

impl<'a> Explain<'a> {
    /// The values it explains with, if any.
    pub fn args(&self) -> Option<&'a Args> {
        match self {
            Explain::WithoutValues => None,
            Explain::WithValues(args) | Explain::Executed(args, _) => Some(args),
        }
    }

    /// The options of its execution, if it executes.
    pub fn options(&self) -> Option<&'a ExecuteOptions> {
        match self {
            Explain::Executed(_, options) => Some(options),
            _ => None,
        }
    }
}

/// An explanation (PE9): an `explain/1` document without its kind, its version and its `args`, which are those of the
/// call.
#[derive(Debug)]
pub struct Explanation {
    /// The plan, in Krummi's form: the one a query chose, or the plan of a plan statement.
    pub plan: Plan,
    /// The query normalized, with its `bind`, as validating it gives it (CU5, CU7); `None` for a plan statement.
    pub query: Option<Query>,
    pub diagnostics: Diagnostics,
}

/// The diagnostics of an explanation (PE11).
#[derive(Debug)]
pub struct Diagnostics {
    /// Whether the planning used up its budget and kept the best plan it had found (CS8); false for a plan statement.
    pub search_truncated: bool,
    /// One entry for each operator of the plan, in preorder.
    pub nodes: Vec<NodeDiagnostics>,
    /// What the execution did, when the statement was explained with execution.
    pub execution: Option<ExecutionDiagnostics>,
}

/// The diagnostics of one operator (PE11).
#[derive(Debug, Clone, PartialEq)]
pub struct NodeDiagnostics {
    /// The JSON Pointer of the operator in the explanation (`/plan/root/input`).
    pub node: String,
    /// The rows it is estimated to give.
    pub est_rows: f64,
    pub confidence: Confidence,
    /// Its estimated cost with its inputs', in the units of the cost model.
    pub cost: f64,
    /// What it did, when the statement was explained with execution.
    pub measured: Option<NodeMeasures>,
}

/// What an operator did in an explained execution (PE11, PE13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeMeasures {
    /// The rows it gave.
    pub rows: u64,
    /// Whether it gave every row it had to give (PE13).
    pub completed: bool,
    /// The wall-clock time of the operator with its inputs, in microseconds.
    pub time_us: u64,
    /// The most memory its own structures kept at once, in bytes.
    pub memory_bytes: u64,
    /// The bytes it wrote to disk.
    pub spill_bytes: u64,
}

/// What an explained execution did (PE11): finished, or failed with `error` after it started.
#[derive(Debug)]
pub struct ExecutionDiagnostics {
    /// The failure of the execution, `None` when it finished.
    pub error: Option<Error>,
    /// The rows it gave before it finished or failed.
    pub rows: u64,
    pub rows_examined: u64,
    /// The logical pages it read, in the cache or from the disk.
    pub pages: u64,
    /// The CPU time its thread spent, in microseconds.
    pub cpu_us: u64,
    /// Its time from the call to its end (CU16), in microseconds.
    pub duration_us: u64,
    /// The most memory it kept at once, and the bytes it wrote to disk.
    pub memory_bytes: u64,
    pub spill_bytes: u64,
}

/// What an explanation's call fixed before explaining: when it started, the deadline and cancellation of an execution
/// (none without one, so that a wait for a sample has no limit, PE10), the budgets and the planning budget.
pub(crate) struct Call {
    pub start: Instant,
    pub budgets: ExecutionBudgets,
    pub deadline: Option<Instant>,
    pub cancel: Option<CancelToken>,
    pub planning: u64,
    pub executed: bool,
}

impl Call {
    fn control(&self, scan_path: &std::sync::Arc<str>) -> Control {
        Control::new(
            self.deadline,
            self.budgets,
            self.cancel.clone(),
            std::sync::Arc::clone(scan_path),
        )
    }
}

/// The admitted values of a query's execution: its scalars, and its lists by the query's slots.
pub(crate) type Admitted = (Vec<Arg>, Vec<Option<Vec<Value<'static>>>>);

/// Explains the query `query`, normalized with its `bind`, compiled as `compiled` and over `table`: with the values
/// `values` admitted as `admitted`, or without values.
pub(crate) fn explain_query<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    compiled: &Compiled,
    query: Query,
    values: Option<(&[Option<Arg>], Admitted)>,
    call: &Call,
) -> Result<Explanation> {
    let bound = &compiled.bound;
    let control = call.control(&bound.scan_path);
    let samples = tx.samples();
    let schema = table.schema()?.into_owned();
    let mut truncated = false;
    let way = if counts_rows(bound) {
        Way::RowCount
    } else {
        match &values {
            Some((_, (kept, lists))) => {
                let lookup = (compiled.candidates)
                    .lookup(bound, &*table, kept, lists, call.planning)
                    .map_err(|e| control.store_error(e))?;
                match lookup {
                    Some(lookup) => Way::Candidate {
                        at: lookup.at,
                        used: Vec::new(),
                    },
                    None => {
                        let mut planning = Planning::new(call.planning, &control);
                        let chosen = choose(
                            &compiled.candidates,
                            bound,
                            &*table,
                            kept,
                            lists,
                            &mut planning,
                            None,
                            false,
                        )
                        .map_err(|e| control.store_error(e))?;
                        truncated = planning.truncated;
                        Way::Candidate {
                            at: chosen.at,
                            used: chosen.ranges.iter().map(|r| r.used()).collect(),
                        }
                    }
                }
            }
            None => blind_choice(compiled, &query, &schema, &*table, &control)?,
        }
    };
    let plan = plan_of(&query, bound, &schema, &compiled.candidates, &way);
    let values = values.map(|(values, _)| values);
    explain_plan(
        tx,
        table,
        &schema,
        plan,
        Some(query),
        values,
        truncated,
        call,
        samples,
        control,
    )
}

/// The path a query would take without values: its candidate of least cost with the estimates of PE12, which make an
/// interval or an `in` list as costly as reading the whole table through its path.
fn blind_choice(
    compiled: &Compiled,
    query: &Query,
    schema: &TableSchema,
    table: &dyn TableAccess<'_>,
    control: &Control,
) -> Result<Way> {
    let candidates = &compiled.candidates;
    let sorted =
        matches!(&compiled.bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
    let mut best = (0, f64::INFINITY);
    for (at, candidate) in candidates.list.iter().enumerate() {
        let way = Way::Candidate {
            at,
            used: Vec::new(),
        };
        let plan = plan_of(query, &compiled.bound, schema, candidates, &way);
        let bound = bind_plan(&plan, schema, "")?;
        let estimates = estimate_plan(&bound, schema, table, None, control)?;
        let access = access_path(&bound.root);
        let read = (estimates.iter())
            .find(|e| e.path == access.path)
            .map_or(f64::INFINITY, |e| e.cost);
        let cost = total_cost(read, None, sorted, candidate.ordered);
        if cost < best.1 {
            best = (at, cost);
        }
    }
    Ok(Way::Candidate {
        at: best.0,
        used: Vec::new(),
    })
}

/// The access path of a plan of a query's shape: the operator under its chain.
fn access_path(mut op: &BoundOp) -> &BoundOp {
    while let BoundNode::Project { input, .. }
    | BoundNode::Limit { input, .. }
    | BoundNode::Sort { input, .. }
    | BoundNode::Aggregate { input, .. }
    | BoundNode::Filter { input, .. } = &op.node
    {
        op = input;
    }
    op
}

/// Explains `plan` over `table`, whose schema is `schema`: the explanation of a query when `query` is its normalized
/// query, else of a plan statement. With `values`, the estimates read them and an execution with `call` runs the plan
/// with them. `samples` is the store's count of samples when the call started planning, and `control` its control.
#[allow(clippy::too_many_arguments)]
pub(crate) fn explain_plan<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    schema: &TableSchema,
    plan: Plan,
    query: Option<Query>,
    values: Option<&[Option<Arg>]>,
    truncated: bool,
    call: &Call,
    samples: u64,
    control: Control,
) -> Result<Explanation> {
    let compiled = CompiledPlan::new(&plan, schema, "/plan")?;
    let estimates = estimate_plan(&compiled.bound, schema, &*table, values, &control)
        .map_err(|e| control.store_error(e))?;
    // A wait for a sample, this call's or another's, fails an explanation with execution when its deadline passed or
    // its token was cancelled (PE10); without execution it has no limit.
    if tx.samples() != samples {
        control.check()?;
    }
    drop(control);
    let (execution, measures) = match (call.executed, values) {
        (true, Some(values)) => {
            let (execution, measures) = execute(tx, table, &compiled, values, call);
            (Some(execution), Some(measures))
        }
        _ => (None, None),
    };
    let nodes = (estimates.into_iter().enumerate())
        .map(|(i, e): (usize, NodeEstimate)| NodeDiagnostics {
            node: e.path.into(),
            est_rows: e.rows,
            confidence: e.confidence,
            cost: e.cost,
            measured: measures.as_ref().map(|m: &Vec<NodeMeasures>| m[i]),
        })
        .collect();
    Ok(Explanation {
        plan,
        query,
        diagnostics: Diagnostics {
            search_truncated: truncated,
            nodes,
            execution,
        },
    })
}

/// The operators' paths of `op` and its inputs, in preorder.
fn paths(op: &BoundOp, out: &mut Vec<Box<str>>) {
    out.push(op.path.clone());
    for input in inputs(op) {
        paths(input, out);
    }
}

/// Executes `compiled` with `values`, reading every row and dropping it, and measures it: what the execution did, and
/// what each operator did, in preorder. A failure after it started is in what it gives (PE10).
fn execute<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    compiled: &CompiledPlan,
    values: &[Option<Arg>],
    call: &Call,
) -> (ExecutionDiagnostics, Vec<NodeMeasures>) {
    let mut order = Vec::new();
    paths(&compiled.bound.root, &mut order);
    let pages = krummi_tx::thread_pages_read();
    let cpu = krummi_pager::thread_cpu_time();
    let started = Instant::now();
    let mut rows = 0u64;
    let mut examined = 0;
    let mut meter = None;
    let mut tally = Tally::default();
    let mut from = PlanRows::Source;
    let error = (|| -> Result<()> {
        let (kept, lists) = compiled.admit(values, call.budgets)?;
        from = compiled.rows_from(&lists);
        let opening = Opening {
            deadline: call.deadline,
            budgets: call.budgets,
            cancel: call.cancel.clone(),
            planning: call.planning,
            meter: Some(Box::new(Meter::new(order.clone()))),
        };
        let mut cursor = compiled.open(tx, table, kept, lists, opening)?;
        let read = loop {
            match cursor.next() {
                Ok(Some(_)) => rows += 1,
                Ok(None) => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        tally = cursor.tally();
        examined = cursor.rows_examined();
        meter = cursor.control_mut().meter.take();
        read
    })()
    .err();
    let total = started.elapsed();
    let pages = krummi_tx::thread_pages_read().wrapping_sub(pages);
    let cpu = match (cpu, krummi_pager::thread_cpu_time()) {
        (Some(before), Some(after)) => after.saturating_sub(before),
        _ => Duration::ZERO,
    };
    let measures = node_measures(
        &compiled.bound,
        meter.as_deref(),
        &tally,
        from,
        total,
        values,
    );
    let execution = ExecutionDiagnostics {
        error,
        rows,
        rows_examined: examined,
        pages,
        cpu_us: micros(cpu),
        duration_us: micros(call.start.elapsed()),
        memory_bytes: meter.as_ref().map_or(0, |m| m.peak),
        spill_bytes: meter.as_ref().map_or(0, |m| m.spilled),
    };
    (execution, measures)
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

/// What each operator of `plan` did, in preorder (PE11, PE13): the sources the meter measured; the operators the
/// cursor's stages ran from its `tally`, with the time of the whole execution, `total`; the scan of a lookup by the
/// primary key from the keys it read, that of the row count unread, and the index scan under a measured `key_lookup` as
/// that lookup, which reads its entries and their rows as one source.
fn node_measures(
    plan: &BoundPlan,
    meter: Option<&Meter>,
    tally: &Tally,
    from: PlanRows,
    total: Duration,
    values: &[Option<Arg>],
) -> Vec<NodeMeasures> {
    /// The operators in preorder, each with the positions of its inputs.
    fn preorder<'p>(op: &'p BoundOp, out: &mut Vec<(&'p BoundOp, Vec<usize>)>) -> usize {
        let at = out.len();
        out.push((op, Vec::new()));
        let children = inputs(op).iter().map(|i| preorder(i, out)).collect();
        out[at].1 = children;
        at
    }
    let mut ops = Vec::new();
    preorder(&plan.root, &mut ops);
    let zero = NodeMeasure::default();
    let count = |p: Option<usize>| match p.and_then(|p| values[p].as_ref()) {
        Some(Arg::Scalar(Value::U64(v))) => Some(*v),
        _ => None,
    };
    let mut out = vec![
        NodeMeasures {
            rows: 0,
            completed: false,
            time_us: 0,
            memory_bytes: 0,
            spill_bytes: 0,
        };
        ops.len()
    ];
    // Each operator after its inputs, which come after it in preorder.
    for (at, (op, children)) in ops.iter().enumerate().rev() {
        let node = meter.map_or(&zero, |m| &m.nodes[at]);
        let staged = |rows: u64, completed: bool| (rows, completed, total);
        let child = children.first().map(|&c| out[c]);
        let child_done = child.is_some_and(|c| c.completed);
        let (rows, completed, time) = if node.measured {
            (node.rows, node.ended, node.time)
        } else {
            match &op.node {
                BoundNode::Project { .. } => {
                    let c = child.expect("an input");
                    (c.rows, c.completed, Duration::from_micros(c.time_us))
                }
                BoundNode::Filter { .. } => staged(tally.passed, child_done),
                BoundNode::Sort { .. } => match tally.sorted {
                    Some(sorted) => staged(sorted, child_done && sorted == tally.passed),
                    None => staged(tally.passed, child_done),
                },
                BoundNode::Limit { count: c, .. } => {
                    let done = count(*c).is_some_and(|c| tally.returned == c);
                    staged(tally.returned, done || child_done)
                }
                BoundNode::Aggregate { .. } => staged(tally.returned, tally.returned == 1),
                BoundNode::TableScan(_) | BoundNode::IndexScan { .. } => match from {
                    PlanRows::Lookup => staged(tally.passed, tally.ended),
                    PlanRows::RowCount | PlanRows::Source => (0, false, Duration::ZERO),
                },
                _ => (0, false, Duration::ZERO),
            }
        };
        // The index scan under a measured lookup: the same source.
        if let BoundNode::KeyLookup { .. } = &op.node
            && node.measured
            && let Some(&c) = children.first()
            && !meter.is_some_and(|m| m.nodes[c].measured)
        {
            out[c].rows = node.rows;
            out[c].completed = node.ended;
            out[c].time_us = micros(node.time);
        }
        out[at] = NodeMeasures {
            rows,
            completed,
            time_us: micros(time),
            memory_bytes: node.peak,
            spill_bytes: node.spill,
        };
    }
    out
}
