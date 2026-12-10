//! The explanation of a statement (PE9–PE13 of the plans and explain PRD): the plan Krummi chooses, written as a
//! `plan/1` ([`plan_of`](super::plan_of) for a query), with the estimates of each operator
//! ([`diagnose`](super::diagnose)) and, when it is executed, what each one did ([`metrics`](super::metrics)).
//!
//! The plan of an explanation is prepared again with the prefix `/plan`, so that its operators' paths are their JSON
//! Pointers in the explanation (`/plan/root/input`), which `node` gives; an explained execution runs that plan with the
//! statement's values, which takes the route its statement takes (PE4), and a failure after it started names the
//! operator in the submitted statement, as its execution would (PE8, CU19): a plan statement's own operator, or the
//! node of the query that the plan's operator stands for ([`QueryPaths`]).

use std::rc::Rc;
use std::sync::Arc;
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
use super::nearest::NearestPath;
use super::operators::Plan;
use super::plan::{LOOKUP, Planning, choose, counts_rows, total_cost};
use super::plan_exec::{CompiledPlan, Opening, PlanRows};
use super::plan_of::{QueryPaths, Way, plan_and_paths, plan_of};
use super::record::{ExplainRecording, deliver_explained};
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
    /// For a `nearest`, the path its search took (VQ10 of the vectors in queries PRD): approximate when it probed lists
    /// of a generation of its vector index, exact in any other case, also when it never searched; `None` for the other
    /// operators.
    pub path: Option<NearestPath>,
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

/// What an explanation's call fixed before explaining: how it explains, when it started, the deadline and cancellation
/// of an execution (none without one, so that a wait for a sample has no limit, PE10), the budgets and the planning
/// budget.
pub(crate) struct Call<'a> {
    /// The mode, the one source of its values and of whether it executes.
    pub how: Explain<'a>,
    pub start: Instant,
    pub budgets: ExecutionBudgets,
    pub deadline: Option<Instant>,
    pub cancel: Option<CancelToken>,
    pub planning: u64,
    /// What goes before every path of the statement's errors (`/statement` for the statement of an execution document).
    pub prefix: &'a str,
    /// What the record of an explanation with execution keeps, when the store has a sink (PE20).
    pub record: Option<ExplainRecording>,
    /// The caller's check of the plan and the normalized query, once they are known and before anything executes.
    pub check: &'a ExplainCheck<'a>,
}

/// A check of the plan of an explanation and of its normalized query (`None` for a plan statement), run before the
/// explanation executes anything; its failure fails the call (PE27 of the plans and explain PRD).
pub type ExplainCheck<'a> = dyn Fn(&Plan, Option<&Query>) -> Result<()> + 'a;

impl<'a> Call<'a> {
    /// The values it explains with, if any.
    pub(crate) fn values(&self) -> Option<&'a [Option<Arg>]> {
        self.how.args().map(|args| &args.values[..])
    }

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

/// Explains the query `query`, normalized with its `bind`, compiled as `compiled` and over `table`: with the values of
/// `call` admitted as `admitted`, or without values when it has none.
pub(crate) fn explain_query<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    compiled: &Compiled,
    query: Query,
    admitted: Option<Admitted>,
    call: &Call<'_>,
) -> Result<Explanation> {
    debug_assert_eq!(admitted.is_some(), call.values().is_some());
    let bound = &compiled.bound;
    let control = call.control(&bound.scan_path);
    let samples = tx.samples();
    let schema = table.schema()?.into_owned();
    let mut truncated = false;
    let mut planned = false;
    let way = if counts_rows(bound) {
        Way::RowCount
    } else {
        match &admitted {
            Some((kept, lists)) => {
                let lookup = (compiled.candidates)
                    .lookup(bound, &*table, kept, lists, call.planning)
                    .map_err(|e| control.store_error(e))?;
                let chosen = match lookup {
                    Some(_) => None,
                    None => {
                        let mut planning = Planning::new(call.planning, &control);
                        let (forced, considered) = (None, false);
                        let chosen = choose(
                            &compiled.candidates,
                            bound,
                            &*table,
                            kept,
                            lists,
                            &mut planning,
                            forced,
                            considered,
                        )
                        .map_err(|e| control.store_error(e))?;
                        truncated = planning.truncated;
                        planned = true;
                        Some(chosen)
                    }
                };
                Way::taken(lookup, chosen.as_ref())
            }
            None => blind_choice(compiled, &query, &schema, &*table, &control)?,
        }
    };
    let (plan, paths) = plan_and_paths(&query, bound, &schema, &compiled.candidates, &way);
    let chosen = Chosen { truncated, planned };
    explain_plan(
        tx,
        table,
        &schema,
        plan,
        Some((query, paths)),
        chosen,
        call,
        samples,
        control,
    )
}

/// What the planning of an explained query did: whether it used up its budget, and whether the planner chose its path
/// (a lookup by the whole primary key or the table's row count need no choice); neither for a plan statement.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Chosen {
    pub truncated: bool,
    pub planned: bool,
}

/// The path a query would take without values: its candidate of least cost with the estimates of PE12, which make an
/// interval or an `in` list as costly as reading the whole table through its path. When no candidate has a finite cost,
/// it is the first, the full scan forward, as the planner's list begins.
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
    let full_scan = 0;
    let mut best: Option<(usize, f64)> = None;
    for (at, candidate) in candidates.list.iter().enumerate() {
        let way = Way::Candidate {
            at,
            used: Vec::new(),
        };
        let plan = plan_of(query, &compiled.bound, schema, candidates, &way);
        let bound = bind_plan(&plan, schema, "")?;
        let estimates = (estimate_plan(&bound, schema, table, None, control))
            .map_err(|e| control.store_error(e))?;
        let access = access_path(&bound.root);
        let read = (estimates.iter())
            .find(|e| e.path == access.path)
            .map_or(f64::INFINITY, |e| e.cost);
        // Without values an interval is estimated at its upper bound (PE12), the rows it bounds, plus the seek that starts
        // it (`LOOKUP`). Its rows are at most that bound and the full scan reads all of them, so the rank leaves one seek
        // out of every candidate but the full scan: a bounded candidate within one seek of the full scan, or tied with
        // it, takes its place. A candidate that also fetches rows or reads more intervals still pays for them.
        let cost = total_cost(read, None, sorted, candidate.ordered);
        let rank = if at == full_scan { cost } else { cost - LOOKUP };
        let better =
            |(chosen, least): (usize, f64)| rank < least || (rank == least && chosen == full_scan);
        if rank.is_finite() && best.is_none_or(better) {
            best = Some((at, rank));
        }
    }
    Ok(Way::Candidate {
        at: best.map_or(full_scan, |(at, _)| at),
        used: Vec::new(),
    })
}

/// The access path of a plan of a query's shape: the operator under its chain.
pub(crate) fn access_path(mut op: &BoundOp) -> &BoundOp {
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
/// query, with where the plan's places are in it, else of a plan statement, `chosen` as its planning chose it. With the
/// values of `call`, the estimates read them, and explained with execution, it runs the plan with them and gives its
/// record to the store's sink, if it has one. `samples` is the store's count of samples when the call started
/// planning, and `control` its control.
#[allow(clippy::too_many_arguments)]
pub(crate) fn explain_plan<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    schema: &TableSchema,
    plan: Plan,
    query: Option<(Query, QueryPaths)>,
    chosen: Chosen,
    call: &Call<'_>,
    samples: u64,
    control: Control,
) -> Result<Explanation> {
    let (query, paths) = query.unzip();
    (call.check)(&plan, query.as_ref())?;
    let compiled = CompiledPlan::new(&plan, schema, "/plan")?;
    let estimates = estimate_plan(&compiled.bound, schema, &*table, call.values(), &control)
        .map_err(|e| control.store_error(e))?;
    // A wait for a sample, this call's or another's, fails an explanation with execution when its deadline passed or
    // its token was cancelled (PE10); without execution it has no limit.
    if tx.samples() != samples {
        control.check()?;
    }
    drop(control);
    let (execution, measures, sequence) = match call.how {
        Explain::Executed(args, _) => {
            // Its number among the transaction's executions, taken as it starts, when it keeps a record.
            let sequence = call.record.as_ref().map(|_| tx.next_execution());
            let (mut execution, measures) =
                execute(tx, table, &compiled, &args.values, paths.is_none(), call);
            execution.error = (execution.error).map(|e| submitted(e, call.prefix, paths.as_ref()));
            (Some(execution), Some(measures), sequence)
        }
        // Only an explanation with execution keeps a record, and only an execution takes a number (PE21).
        Explain::WithoutValues | Explain::WithValues(_) => {
            debug_assert!(call.record.is_none(), "a record without an execution");
            (None, None, None)
        }
    };
    // Both list the operators of the same bound plan in preorder, so each measure is its estimate's, by the same path.
    // A pairing that breaks that invariant fails with misuse, the class of a broken invariant, rather than a panic
    // after the execution ran.
    let mut measures = measures.map(Vec::into_iter);
    let nodes = (estimates.into_iter())
        .map(|e: NodeEstimate| {
            let measured = match measures.as_mut().map(Iterator::next) {
                None => None,
                Some(Some((path, measured))) if path == e.path => Some(measured),
                Some(_) => return Err(unpaired(tx)),
            };
            Ok(NodeDiagnostics {
                node: e.path.into(),
                est_rows: e.rows,
                confidence: e.confidence,
                cost: e.cost,
                measured,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if measures.is_some_and(|mut m| m.next().is_some()) {
        return Err(unpaired(tx));
    }
    if let (Some(explaining), Some(sequence), Some(execution)) =
        (&call.record, sequence, &execution)
    {
        deliver_explained(
            explaining,
            sequence,
            chosen.planned,
            &plan,
            &nodes,
            execution,
        );
    }
    Ok(Explanation {
        plan,
        query,
        diagnostics: Diagnostics {
            search_truncated: chosen.truncated,
            nodes,
            execution,
        },
    })
}

/// `error` of an explained execution with the path it has in the submitted statement, under `prefix` (PE8, CU19): a
/// path of the explanation's plan, under `/plan`, is a plan statement's own path, or the path in its query that
/// `paths` gives. Any other path, and an error without one, stay as they are.
fn submitted(error: Error, prefix: &str, paths: Option<&QueryPaths>) -> Error {
    let Error::Query(mut q) = error else {
        return error;
    };
    let relative = (q.path.as_deref())
        .and_then(|p| p.strip_prefix("/plan"))
        .filter(|p| p.starts_with('/'));
    if let Some(relative) = relative {
        let path = match paths {
            None => Some(relative),
            Some(paths) => paths.of(relative),
        };
        if let Some(path) = path {
            q.path = Some(format!("{prefix}{path}").into());
        }
    }
    Error::Query(q)
}

/// The failure of measures that do not pair with the estimates of the same operators.
fn unpaired(tx: &dyn QueryTx) -> Error {
    Error::Misuse {
        folder: tx.folder().map(Into::into),
        reason: "the measures of an explained execution do not pair with its plan's operators",
    }
}

/// The operators' paths of `op` and its inputs, in preorder.
pub(crate) fn preorder_paths(op: &BoundOp) -> Vec<Box<str>> {
    fn walk(op: &BoundOp, out: &mut Vec<Box<str>>) {
        out.push(op.path.clone());
        for input in inputs(op) {
            walk(input, out);
        }
    }
    let mut out = Vec::new();
    walk(op, &mut out);
    out
}

/// Executes `compiled` with `values`, reading every row and dropping it, and measures it: what the execution did, and
/// what each operator did, in preorder. A failure after it started is in what it gives (PE10). The values of a plan
/// statement are admitted against its points (`plan`, PE8); those of a query were admitted by the query, which never
/// fails by the points of its path, so its plan's points are not checked again.
fn execute<'t>(
    tx: &'t dyn QueryTx,
    table: Rc<dyn TableAccess<'t> + 't>,
    compiled: &CompiledPlan,
    values: &[Option<Arg>],
    plan: bool,
    call: &Call<'_>,
) -> (ExecutionDiagnostics, Vec<(Box<str>, NodeMeasures)>) {
    let order = preorder_paths(&compiled.bound.root);
    let pages = krummi_tx::thread_pages_read();
    let cpu = krummi_pager::thread_cpu_time();
    let started = Instant::now();
    let mut rows = 0u64;
    let mut examined = 0;
    let mut meter = None;
    let mut tally = Tally::default();
    let mut taken = Vec::new();
    let mut from = PlanRows::Source;
    let error = (|| -> Result<()> {
        let max_lookup_points = plan.then_some(call.budgets.max_lookup_points);
        let (kept, lists) = compiled.admit(values, max_lookup_points)?;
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
        taken = std::mem::take(&mut cursor.control_mut().nearest_paths);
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
        &taken,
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

pub(crate) fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

/// What each operator of `plan` did, with its path, in preorder (PE11, PE13): the sources the meter measured; the operators the
/// cursor's stages ran from its `tally`, with the time of the whole execution, `total`; the scan of a lookup by the
/// primary key from the keys it read, that of the row count unread, and the index scan under a measured `key_lookup` as
/// that lookup, which reads its entries and their rows as one source. Each `nearest` has the path `taken` records for
/// its operator's path, or the exact one when it never searched (VQ10).
pub(crate) fn node_measures(
    plan: &BoundPlan,
    meter: Option<&Meter>,
    tally: &Tally,
    from: PlanRows,
    total: Duration,
    values: &[Option<Arg>],
    taken: &[(Arc<str>, NearestPath)],
) -> Vec<(Box<str>, NodeMeasures)> {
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
            path: None,
        };
        ops.len()
    ];
    // Each operator after its inputs, which come after it in preorder.
    for (at, (op, children)) in ops.iter().enumerate().rev() {
        let node = meter.map_or(&zero, |m| &m.nodes[at]);
        let staged = |rows: u64, completed: bool| (rows, completed, total);
        let child = children.first().map(|&c| out[c]);
        let child_done = child.is_some_and(|c| c.completed);
        // A limit, a top_k or a nearest that started and gave its count or k rows gave all it had to give, though the
        // operator above it stopped asking before it read its input's end (PE13, VQ8); one never asked did not start,
        // and is not completed even with a count or k of 0 (PE11).
        let filled = |started: bool, rows: u64| {
            let bound = match &op.node {
                BoundNode::Limit { count: c, .. } => *c,
                BoundNode::TopK { k, .. } | BoundNode::Nearest { k, .. } => Some(*k),
                _ => None,
            };
            started && count(bound).is_some_and(|c| rows == c)
        };
        let (rows, completed, time) = if node.measured {
            let filled = filled(node.started, node.rows);
            (node.rows, node.ended || filled, node.time)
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
                BoundNode::Limit { .. } => staged(
                    tally.returned,
                    filled(tally.started, tally.returned) || child_done,
                ),
                // Its one row comes only after its input ended, or from the row count without reading it (PE8): it
                // gave every row it had to give exactly when it gave that one (PE13).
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
        // A `nearest` without a recorded path did not get to search, so it took the exact one (VQ10): the search
        // records the approximate path as soon as it begins to search through the index.
        let nearest_path = matches!(op.node, BoundNode::Nearest { .. }).then(|| {
            (taken.iter())
                .find(|(op_path, _)| **op_path == *op.path)
                .map_or(NearestPath::Exact, |&(_, taken_path)| taken_path)
        });
        out[at] = NodeMeasures {
            rows,
            completed,
            time_us: micros(time),
            memory_bytes: node.peak,
            spill_bytes: node.spill,
            path: nearest_path,
        };
    }
    (ops.iter().map(|(op, _)| op.path.clone()))
        .zip(out)
        .collect()
}
