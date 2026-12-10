//! The execution sink and the record of each execution (PE20, PE21 of the plans and explain PRD).
//!
//! An application gives a store one sink when it opens it ([`StoreOptions::execution_sink`](crate::StoreOptions)).
//! Krummi calls it once for each execution that passed the checks of CU14, when the execution ends: its cursor gives its
//! end, fails, is cancelled or is dropped; and for the execution of an explanation with execution. It calls it on the
//! thread that ends the execution, with the execution's [`ExecutionRecord`].
//!
//! Without a sink nothing is built: an execution checks once whether its store has one, and keeps nothing else. With
//! one, the execution keeps what its record needs from the start (its statement, its values, the clock, the logical
//! pages and the CPU time of its thread), measures its operators as an explanation with execution does
//! ([`metrics`](super::metrics)), and at its end writes the plan it executed and estimates its operators with its
//! values ([`diagnose`](super::diagnose)): a query's plan is the one its explanation writes for the path it took
//! ([`plan_of`](super::plan_of)), and its operators' measures are those of that path's operators.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::table::TableSchema;
use crate::{Error, ErrorKind};

use super::access::{QueryTx, TableAccess};
use super::bind_plan::{BoundNode, BoundOp, BoundPlan, bind_plan};
use super::cursor::Tally;
use super::diagnose::{NodeEstimate, estimate_plan};
use super::exec::Control;
use super::explain::{access_path, micros, node_measures, preorder_paths};
use super::limits::ExecutionBudgets;
use super::lower::inputs;
use super::metrics::{Meter, input_path};
use super::model::Query;
use super::operators::Plan;
use super::plan_exec::{CompiledPlan, PlanRows};
use super::plan_of::plan_of;
use super::statement::{Args, Compiled, TakenPath};
use crate::table::without_sampling;

/// The function a store calls with the record of each execution (PE20): it returns nothing, and what it takes, the
/// execution takes. It may read the store's usage counters. A panic in it does not change the execution's result nor
/// leave through it: that record is lost.
type SinkFn = dyn Fn(&ExecutionRecord<'_>) + Send + Sync;

/// The execution sink of a store (PE20): one per store, given when it opens and kept until it closes. Krummi calls it
/// on the thread that ends each execution, and from several threads at once.
#[derive(Clone)]
pub struct ExecutionSink(Arc<SinkFn>);

impl ExecutionSink {
    /// The sink that calls `sink` with each record.
    pub fn new(sink: impl Fn(&ExecutionRecord<'_>) + Send + Sync + 'static) -> ExecutionSink {
        ExecutionSink(Arc::new(sink))
    }
}

impl std::fmt::Debug for ExecutionSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExecutionSink")
    }
}

/// Two sinks are equal when they are the same function, cloned.
impl PartialEq for ExecutionSink {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ExecutionSink {}

/// Where an execution was started (PE21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// An execution of a statement, read through its cursor.
    Execute,
    /// The execution of an explanation with execution.
    Explain,
    /// A bounded execution (PE15); one that stopped at its maximum of rows is finished.
    Bounded,
    /// One of the three executions of a comparison (PE16), with its role.
    Compare(Role),
}

impl Origin {
    /// Its name: `execute`, `explain`, `bounded` or `compare`.
    pub fn name(self) -> &'static str {
        match self {
            Origin::Execute => "execute",
            Origin::Explain => "explain",
            Origin::Bounded => "bounded",
            Origin::Compare(_) => "compare",
        }
    }

    /// Its role in a comparison, `None` outside one.
    pub fn role(self) -> Option<Role> {
        match self {
            Origin::Compare(role) => Some(role),
            _ => None,
        }
    }
}

/// The role of an execution in a comparison (PE16), which runs them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `r`: the reference query with the reference plan.
    Reference,
    /// `q`: the reference query with the plan Krummi chooses.
    Query,
    /// `c`: the candidate.
    Candidate,
}

impl Role {
    /// Its name: `r`, `q` or `c`.
    pub fn name(self) -> &'static str {
        match self {
            Role::Reference => "r",
            Role::Query => "q",
            Role::Candidate => "c",
        }
    }
}

/// How an execution ended (PE21).
#[derive(Debug, Clone, Copy)]
pub enum Outcome<'a> {
    /// It gave every row; also a bounded execution that stopped at its maximum.
    Finished,
    /// It failed with this error, after it started.
    Failed(&'a Error),
    /// Its token cancelled it.
    Cancelled,
    /// Its cursor was dropped before its end.
    Dropped,
}

impl Outcome<'_> {
    /// The outcome of an execution that failed with `error`: cancelled when its token cancelled it.
    pub(crate) fn of(error: &Error) -> Outcome<'_> {
        match error.kind() {
            ErrorKind::Cancelled => Outcome::Cancelled,
            _ => Outcome::Failed(error),
        }
    }

    /// Its name: `finished`, `failed`, `cancelled` or `dropped`.
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Finished => "finished",
            Outcome::Failed(_) => "failed",
            Outcome::Cancelled => "cancelled",
            Outcome::Dropped => "dropped",
        }
    }
}

/// The statement of an execution, as it was prepared: a query, or a plan. `krummi-query` writes its document.
#[derive(Debug, Clone)]
pub enum RecordedStatement {
    Query(Arc<Query>),
    Plan(Arc<Plan>),
}

/// What one operator of the executed plan did (PE21).
#[derive(Debug, Clone, PartialEq)]
pub struct RecordNode {
    /// The JSON Pointer of the operator in the plan (`/root/input`).
    pub node: String,
    /// The rows it was estimated to give with the execution's values; `None` when the estimates could not be read,
    /// for a failure of the store while they read its statistics.
    pub est_rows: Option<f64>,
    /// The rows it gave.
    pub rows: u64,
    /// Whether it gave every row it had to give (PE13).
    pub completed: bool,
}

/// The record of one execution (PE21), which the store's sink receives when the execution ends.
#[derive(Debug)]
pub struct ExecutionRecord<'a> {
    /// The statement it executed, as it was prepared.
    pub statement: RecordedStatement,
    /// The plan it executed: a plan statement's plan, or the plan of the path a query took, as its explanation writes
    /// it. `krummi-query` writes its `plan/1` document.
    pub plan: Arc<Plan>,
    /// Whether the planner chose its path in this execution: a query that it planned with its values. Not a plan
    /// statement, nor a query that a lookup by its whole primary key or the table's row count answered.
    pub planned: bool,
    pub origin: Origin,
    /// The identity of its transaction ([`ReadTransaction::id`](crate::ReadTransaction::id),
    /// [`WriteTransaction::id`](crate::WriteTransaction::id)).
    pub transaction_id: u64,
    /// Its number among the executions of its transaction that passed the checks of CU14, from 1.
    pub sequence: u64,
    /// The values of its parameters.
    pub args: Args,
    pub outcome: Outcome<'a>,
    /// The wall-clock instant of its start, the call that started it.
    pub started_at: SystemTime,
    /// Its time from the call to its end (CU16), in microseconds.
    pub duration_us: u64,
    /// The CPU time of its thread from the call to its end, in microseconds.
    pub cpu_us: u64,
    /// The logical pages its thread read from the call to its end, in the cache or from the disk: with those its
    /// planning read for the statistics and the estimates, which an explanation's `execution` and a comparison's work
    /// leave out.
    pub pages: u64,
    /// The rows it gave.
    pub rows: u64,
    pub rows_examined: u64,
    /// The most memory it kept at once, and the bytes it wrote to disk.
    pub memory_bytes: u64,
    pub spill_bytes: u64,
    /// Each operator of its plan, in preorder.
    pub nodes: Vec<RecordNode>,
}

/// A store's sink, with the count of the records it built (the test hook of PE23, AC-CS16).
pub(crate) struct Sink {
    sink: ExecutionSink,
    built: AtomicU64,
}

impl Sink {
    pub(crate) fn new(sink: ExecutionSink) -> Arc<Sink> {
        Arc::new(Sink {
            sink,
            built: AtomicU64::new(0),
        })
    }

    /// How many records it built.
    pub(crate) fn built(&self) -> u64 {
        self.built.load(Ordering::Relaxed)
    }

    /// Calls the sink with `record`: a panic in it loses the record and goes no further (PE20).
    fn deliver(&self, record: &ExecutionRecord<'_>) {
        self.built.fetch_add(1, Ordering::Relaxed);
        let _lost = catch_unwind(AssertUnwindSafe(|| (self.sink.0)(record)));
    }
}

/// What an execution with a sink fixes when its call starts.
pub(crate) struct Recording {
    sink: Arc<Sink>,
    pub origin: Origin,
    started_at: SystemTime,
    start: Instant,
    pages: u64,
    cpu: Option<Duration>,
}

impl Recording {
    /// The recording of an execution started now from `origin` in `tx`, when its store has a sink.
    #[inline]
    pub(crate) fn start(tx: &dyn QueryTx, origin: Origin) -> Option<Recording> {
        let sink = tx.queries().sink.as_ref()?;
        Some(Recording {
            sink: Arc::clone(sink),
            origin,
            started_at: SystemTime::now(),
            start: Instant::now(),
            pages: krummi_tx::thread_pages_read(),
            cpu: krummi_pager::thread_cpu_time(),
        })
    }

    /// The pages and the CPU time of this thread since the call started.
    fn thread_work(&self) -> (u64, u64) {
        let pages = krummi_tx::thread_pages_read().wrapping_sub(self.pages);
        let cpu = match (self.cpu, krummi_pager::thread_cpu_time()) {
            (Some(before), Some(after)) => after.saturating_sub(before),
            _ => Duration::ZERO,
        };
        (pages, micros(cpu))
    }
}

/// The route an execution took, which its record's plan and operators come from.
pub(crate) enum Taken {
    /// A query's stages: `query` normalized with its `bind`, compiled as `compiled`, over the path it took.
    Query {
        query: Box<Query>,
        compiled: Arc<Compiled>,
        path: TakenPath,
    },
    /// A plan statement's plan, compiled as `compiled`, whose paths start with `prefix`.
    Plan {
        plan: Arc<Plan>,
        compiled: Arc<CompiledPlan>,
        prefix: Box<str>,
        from: PlanRows,
    },
}

/// What an execution with a sink keeps until it ends, to build its record.
pub(crate) struct Recorder {
    pub recording: Recording,
    pub statement: RecordedStatement,
    pub args: Args,
    pub transaction_id: u64,
    pub sequence: u64,
    /// The table's schema as the execution bound it.
    pub schema: TableSchema,
    pub budgets: ExecutionBudgets,
    pub taken: Taken,
}

/// What a cursor did by its end.
pub(crate) struct Ended<'c, 't> {
    pub tally: Tally,
    pub examined: u64,
    pub meter: Option<Box<Meter>>,
    pub table: &'c Rc<dyn TableAccess<'t> + 't>,
}

impl Recorder {
    /// Builds the record of an execution that ended with `outcome` and gives it to the sink. Building it writes the
    /// plan and estimates its operators: a panic there loses the record, as a panic of the sink does, and goes no
    /// further than here, also when the cursor's drop ends the execution (PE20).
    pub(crate) fn finish(self, outcome: Outcome<'_>, ended: Ended<'_, '_>) {
        let sink = Arc::clone(&self.recording.sink);
        let _lost = catch_unwind(AssertUnwindSafe(|| {
            let record = self.record(outcome, ended);
            sink.deliver(&record);
        }));
    }

    /// The record of an execution that ended with `outcome`.
    fn record<'o>(self, outcome: Outcome<'o>, ended: Ended<'_, '_>) -> ExecutionRecord<'o> {
        let total = self.recording.start.elapsed();
        let (pages, cpu_us) = self.recording.thread_work();
        let values = &self.args.values[..];
        let meter = ended.meter.as_deref();
        let (plan, nodes, planned) = match &self.taken {
            Taken::Plan {
                plan,
                compiled,
                prefix,
                from,
            } => {
                let estimates = self.estimates(&compiled.bound, &**ended.table);
                // A record keeps no path of a `nearest` (PE20): its nodes have their rows and completion only.
                let measures = node_measures(
                    &compiled.bound,
                    meter,
                    &ended.tally,
                    *from,
                    total,
                    values,
                    &[],
                );
                (Arc::clone(plan), nodes(estimates, measures, prefix), false)
            }
            Taken::Query {
                query,
                compiled,
                path,
            } => {
                let plan = plan_of(
                    query,
                    &compiled.bound,
                    &self.schema,
                    &compiled.candidates,
                    &path.way,
                );
                let nodes = match bind_plan(&plan, &self.schema, "") {
                    Ok(bound) => {
                        let estimates = self.estimates(&bound, &**ended.table);
                        let meter =
                            meter.map(|m| query_meter(m, &bound, &compiled.bound.paths.scan));
                        let measures = node_measures(
                            &bound,
                            meter.as_ref(),
                            &ended.tally,
                            path.from,
                            total,
                            values,
                            &[],
                        );
                        nodes(estimates, measures, "")
                    }
                    // The plan of a query's path binds to the schema the query was bound to (PE9).
                    Err(_) => Vec::new(),
                };
                (Arc::new(plan), nodes, path.planned)
            }
        };
        ExecutionRecord {
            statement: self.statement.clone(),
            plan,
            planned,
            origin: self.recording.origin,
            transaction_id: self.transaction_id,
            sequence: self.sequence,
            args: self.args.snapshot(),
            outcome,
            started_at: self.recording.started_at,
            duration_us: micros(total),
            cpu_us,
            pages,
            rows: ended.tally.returned,
            rows_examined: ended.examined,
            // The meter's totals count every operator's reservations and spill, the sort's and the key sets' included,
            // whatever operators it knows by their paths.
            memory_bytes: meter.map_or(0, |m| m.peak),
            spill_bytes: meter.map_or(0, |m| m.spilled),
            nodes,
        }
    }

    /// The estimates of `plan`'s operators with the execution's values, `None` when they fail or need a sample of
    /// statistics: an execution that ends, also when its cursor is dropped or cancelled, never waits for a sample nor
    /// reads the table to take one (PE20).
    fn estimates(
        &self,
        plan: &BoundPlan,
        table: &dyn TableAccess<'_>,
    ) -> Option<Vec<NodeEstimate>> {
        let control = Control::new(None, self.budgets, None, plan.root.path.as_ref().into());
        let values = Some(&self.args.values[..]);
        without_sampling(|| estimate_plan(plan, &self.schema, table, values, &control)).ok()
    }
}

/// The nodes of a record: each operator's pointer, its path with `prefix` taken off, its estimate when `estimates` has
/// it for the same path, and what it did.
fn nodes(
    estimates: Option<Vec<NodeEstimate>>,
    measures: Vec<(Box<str>, super::explain::NodeMeasures)>,
    prefix: &str,
) -> Vec<RecordNode> {
    let estimates = estimates.unwrap_or_default();
    (measures.into_iter().enumerate())
        .map(|(at, (path, measured))| RecordNode {
            node: path.strip_prefix(prefix).unwrap_or(&path).to_owned(),
            est_rows: estimates.get(at).filter(|e| e.path == path).map(|e| e.rows),
            rows: measured.rows,
            completed: measured.completed,
        })
        .collect()
}

/// The meter of a query's execution, `measured`, as the meter of the operators of `plan`, its path written as a plan:
/// its source, at `scan`, measured the access path, the operator under the plan's chain; and the inputs of a union or
/// an intersection measured the scans under its key set.
fn query_meter(measured: &Meter, plan: &BoundPlan, scan: &str) -> Meter {
    let mut ops: Vec<&BoundOp> = Vec::new();
    fn walk<'p>(op: &'p BoundOp, out: &mut Vec<&'p BoundOp>) {
        out.push(op);
        inputs(op).iter().for_each(|i| walk(i, out));
    }
    walk(&plan.root, &mut ops);
    let at = |op: &BoundOp| ops.iter().position(|o| std::ptr::eq(*o, op));
    let mut meter = Meter::new(preorder_paths(&plan.root));
    meter.peak = measured.peak;
    meter.spilled = measured.spilled;
    let mut copy = |from: &str, to: &BoundOp| {
        if let (Some(from), Some(to)) = (measured.node(from), at(to)) {
            meter.nodes[to] = measured.nodes[from].clone();
        }
    };
    let access = access_path(&plan.root);
    copy(scan, access);
    if let BoundNode::KeyLookup { input, .. } = &access.node
        && matches!(
            input.node,
            BoundNode::KeyUnion { .. } | BoundNode::KeyIntersect { .. }
        )
    {
        for (i, scan) in inputs(input).iter().enumerate() {
            copy(&input_path(i), scan);
        }
    }
    meter
}

/// What an explanation with execution and a sink keeps for its record.
pub(crate) struct ExplainRecording {
    pub recording: Recording,
    pub statement: RecordedStatement,
    pub args: Args,
    pub transaction_id: u64,
}

/// The record of the execution of an explanation (PE20, PE21): its plan, the explanation's, whose pointers lose their
/// `/plan`; its nodes and work, the explanation's.
pub(crate) fn deliver_explained(
    explaining: &ExplainRecording,
    sequence: u64,
    planned: bool,
    plan: &Plan,
    nodes: &[super::explain::NodeDiagnostics],
    execution: &super::explain::ExecutionDiagnostics,
) {
    // A panic while it is built loses the record and goes no further, as one of the sink does (PE20).
    let _lost = catch_unwind(AssertUnwindSafe(|| {
        let record = explained_record(explaining, sequence, planned, plan, nodes, execution);
        explaining.recording.sink.deliver(&record);
    }));
}

/// The record of the execution of an explanation.
fn explained_record<'e>(
    explaining: &ExplainRecording,
    sequence: u64,
    planned: bool,
    plan: &Plan,
    nodes: &[super::explain::NodeDiagnostics],
    execution: &'e super::explain::ExecutionDiagnostics,
) -> ExecutionRecord<'e> {
    let outcome = execution
        .error
        .as_ref()
        .map_or(Outcome::Finished, Outcome::of);
    ExecutionRecord {
        statement: explaining.statement.clone(),
        plan: Arc::new(plan.clone()),
        planned,
        origin: explaining.recording.origin,
        transaction_id: explaining.transaction_id,
        sequence,
        args: explaining.args.snapshot(),
        outcome,
        started_at: explaining.recording.started_at,
        duration_us: execution.duration_us,
        cpu_us: execution.cpu_us,
        pages: execution.pages,
        rows: execution.rows,
        rows_examined: execution.rows_examined,
        memory_bytes: execution.memory_bytes,
        spill_bytes: execution.spill_bytes,
        nodes: (nodes.iter())
            .map(|n| {
                let measured = n.measured.unwrap_or(super::explain::NodeMeasures {
                    rows: 0,
                    completed: false,
                    time_us: 0,
                    memory_bytes: 0,
                    spill_bytes: 0,
                    path: None,
                });
                RecordNode {
                    node: n.node.strip_prefix("/plan").unwrap_or(&n.node).to_owned(),
                    est_rows: Some(n.est_rows),
                    rows: measured.rows,
                    completed: measured.completed,
                }
            })
            .collect(),
    }
}
