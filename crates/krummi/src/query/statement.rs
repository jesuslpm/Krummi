//! Statements and argument sets (CU13–CU16 of the single-table queries PRD): a query prepared against the catalog a
//! transaction sees, its parameters' values, and its executions.

use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use krummi_pager::{Detail, DocumentCode, ErrorKind, QueryError};

use crate::table::TableSchema;
use crate::table::json::Json;
use crate::table::projection::{ReadAs, RowColumns, other_type, out_of_range};
use crate::table::value::{
    ColumnType, DATE_MAX, DATE_MIN, DURATION_MAX, Decimal, TIME_MAX, TIMESTAMP_MAX, TIMESTAMP_MIN,
    Value, normalize,
};
use crate::{Error, Result};

use super::access::{QueryTx, TableAccess};
use super::bind::{
    Bound, BoundOutput, Pred, ResultColumn, ValueCheck, bind, check_bind, check_values, operands,
    value_checks,
};
use super::cursor::{Cursor, Execution, RowsFrom};
use super::exec::{Arg, Columns, Control, RawRow, cancelled, extended, normalize_list};
use super::explain::{
    Admitted, Call, Chosen, Explain, ExplainCheck, Explanation, explain_plan, explain_query,
};
use super::extract::Queries;
use super::limits::{
    ExecuteOptions, ExecutionBudgets, ExecutionLimits, PrepareLimits, QueryLimits, exceeded, names,
};
use super::metrics::{Meter, measured};
use super::model::{Expr, Operand, Output, ParamType, Query, ScalarType};
use super::operators::Plan;
use super::plan::{
    Candidates, Considered, KeyLookup, Planning, Source, candidates, choose, counts_rows, source,
};
use super::plan_exec::{PlanRows, PlanStatement};
use super::plan_of::Way;
use super::record::{
    ExecutionSink, ExplainRecording, Origin, RecordedStatement, Recorder, Recording, Sink, Taken,
};
use super::sort::SpillPlace;

/// What a store keeps for its queries: its identity, the count of its live statements and argument sets, and its
/// budgets.
pub struct QueryShared {
    pub(crate) id: u64,
    live: Arc<AtomicUsize>,
    pub(crate) limits: QueryLimits,
    /// The budgets of an execution whose call sets none: the store's, resolved once.
    store_budgets: ExecutionBudgets,
    cache: Mutex<PlanCache>,
    /// The execution sink the store was opened with (PE20).
    pub(crate) sink: Option<Arc<Sink>>,
}

impl QueryShared {
    pub(crate) fn new(id: u64, limits: QueryLimits, sink: Option<ExecutionSink>) -> QueryShared {
        QueryShared {
            id,
            live: Arc::default(),
            limits,
            store_budgets: limits
                .execution(&ExecutionLimits::default())
                .expect("a call without budgets checks none"),
            cache: Mutex::default(),
            sink: sink.map(Sink::new),
        }
    }

    /// The budgets of an execution called with `call`: the call's, else the store's, else the defaults (CU16).
    fn budgets(&self, call: &ExecutionLimits) -> Result<ExecutionBudgets> {
        if *call == ExecutionLimits::default() {
            return Ok(self.store_budgets);
        }
        self.limits.execution(call)
    }

    /// How many statements and argument sets of the store are alive: closing fails while there is one (CU13).
    pub(crate) fn live(&self) -> usize {
        self.live.load(Ordering::Acquire)
    }

    /// The store's query budgets.
    pub fn limits(&self) -> &QueryLimits {
        &self.limits
    }

    /// The entries of the plan cache (a test hook of CS8).
    pub fn cached_plans(&self) -> usize {
        self.cache.lock().expect("not poisoned").len()
    }

    /// A test hook, not part of the interface (PE23 of the plans and explain PRD, AC-CS16): how many execution records
    /// the store built, none without a sink.
    #[doc(hidden)]
    pub fn records_built(&self) -> u64 {
        self.sink.as_ref().map_or(0, |sink| sink.built())
    }
}

/// A guard of the count of a store's live statements and argument sets.
struct Live(Arc<AtomicUsize>);

impl Live {
    fn new(shared: &QueryShared) -> Live {
        Live::join(&shared.live)
    }

    fn join(count: &Arc<AtomicUsize>) -> Live {
        count.fetch_add(1, Ordering::AcqRel);
        Live(Arc::clone(count))
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Live")
    }
}

/// A bound query with its candidate paths, for one catalog state of its table.
#[derive(Debug)]
pub(crate) struct Compiled {
    pub bound: Arc<Bound>,
    pub candidates: Candidates,
    /// How its executions read the columns of the table's rows, prepared once for all of them.
    pub rows: Arc<RowColumns>,
}

/// A prepared query or plan (CS5, PE1): it belongs to its store and can be executed in any of its transactions, also
/// from several threads at once. The store cannot close while it lives.
#[derive(Debug)]
pub struct Statement {
    store: u64,
    /// The budget of its planning's work (CU16): the estimates it makes, one for each value of an `in` list in a
    /// path's prefix, past which the planner keeps the best plan so far. The budgets of the document itself apply where
    /// it is read (`krummi-query`).
    planning: u64,
    prefix: Box<str>,
    params: Arc<[ParamType]>,
    kind: Kind,
    _live: Live,
}

/// What a statement was prepared from.
#[derive(Debug)]
enum Kind {
    Query {
        query: Arc<Query>,
        /// The identities it bound when it was prepared, the table's and its used columns': what every later catalog
        /// must still have to bind it again (CS5), whatever the catalogs it was bound to since added.
        pinned: (u64, Vec<(String, u64)>),
        compiled: Mutex<Arc<Compiled>>,
        /// The values its executions admit before their budgets, in the order of its document (TJ18): its own, as the
        /// compiled query is shared by the queries of its shape, whatever the order of their members.
        checks: Vec<ValueCheck>,
    },
    Plan(PlanStatement),
}

fn misuse(tx: &dyn QueryTx, reason: &'static str) -> Error {
    Error::Misuse {
        folder: tx.folder().map(Into::into),
        reason,
    }
}

/// The table of a statement, opened for an execution: a name that no longer resolves fails with different schema when
/// the statement pins the table's identity.
fn open<'t>(
    tx: &'t dyn QueryTx,
    query: &Query,
    pinned: Option<u64>,
) -> Result<Rc<dyn TableAccess<'t> + 't>> {
    // A pinned table that is gone, also when another kind of object now has its name, is a different schema (CU13).
    match tx.table(&query.table) {
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::TreeNotFound | ErrorKind::DifferentTreeType
            ) =>
        {
            match pinned {
                Some(id) => Err(check_bind(&query.table, id, &[], None).expect_err("no table")),
                None => Err(error),
            }
        }
        other => other,
    }
}

/// Checks that every reference of a parameter names a declared one: the structure phase of the documents does, so this
/// only keeps a hand-built query from reaching an execution.
fn check_refs(query: &Query, prefix: &str) -> Result<()> {
    let n = query.params.len();
    let bad = |at: &super::model::Place| -> Error {
        QueryError::document(
            DocumentCode::InvalidParamRef,
            format!("{prefix}{}", at.path),
            Some(Detail::text(format!("a parameter below {n}"))),
            None,
            "a reference to a parameter that does not exist",
        )
        .into()
    };
    fn walk(e: &Expr, n: usize, bad: &dyn Fn(&super::model::Place) -> Error) -> Result<()> {
        match e {
            Expr::Cmp { value: r, .. }
            | Expr::In { values: r, .. }
            | Expr::Text { value: r, .. }
                if r.index >= n =>
            {
                Err(bad(&r.at))
            }
            Expr::And { args, .. } | Expr::Or { args, .. } => {
                args.iter().try_for_each(|a| walk(a, n, bad))
            }
            Expr::Not { arg, .. } | Expr::Quantified { condition: arg, .. } => walk(arg, n, bad),
            _ => Ok(()),
        }
    }
    if let Some(filter) = &query.chain.filter {
        walk(&filter.predicate, n, &bad)?;
    }
    // The query vector of each distance (VQ3).
    for d in operands(&query.chain)
        .into_iter()
        .filter_map(|o| o.distance.as_ref())
    {
        if d.to.index >= n {
            return Err(bad(&d.to.at));
        }
    }
    if let Output::Rows { limit, nearest, .. } = &query.chain.output {
        let counts = limit.iter().flat_map(|l| [&l.count, &l.offset]).flatten();
        for r in counts.chain(nearest.iter().map(|n| &n.k)) {
            if r.index >= n {
                return Err(bad(&r.at));
            }
        }
    }
    Ok(())
}

impl Statement {
    /// Prepares `query` in `tx` (CU13, CU21): binds it to the catalog that `tx` sees now, checks its types, normalizes
    /// it and plans it. `prefix` goes before every path of its errors (`/statement` for the query of an execution
    /// document). Fails with not found for a table that does not exist, with different type for a name of a tree or a
    /// sequence, with different schema for a `bind` whose identities do not match, and with invalid document for a
    /// column the table does not have or a type that does not match.
    pub fn prepare(
        tx: &dyn QueryTx,
        query: Query,
        prefix: &str,
        limits: &PrepareLimits,
    ) -> Result<Statement> {
        let shared = tx.queries();
        let budgets = shared.limits.document(limits)?;
        check_refs(&query, prefix)?;
        let pinned = query.bind.as_ref().map(|b| b.table);
        let table = open(tx, &query, pinned)?;
        let compiled = compile(shared, &query, &*table.schema()?, prefix)?;
        drop(table);
        Ok(Statement {
            store: shared.id,
            planning: budgets.planning,
            params: query.params.iter().map(|p| p.ty).collect(),
            prefix: prefix.into(),
            kind: Kind::Query {
                pinned: (compiled.bound.table_id, compiled.bound.used.clone()),
                checks: value_checks(&query, prefix),
                query: Arc::new(query),
                compiled: Mutex::new(compiled),
            },
            _live: Live::new(shared),
        })
    }

    /// Prepares `plan` in `tx` (PE1, PE7): binds it to the catalog that `tx` sees now, checks its types and its
    /// invariants, and compiles it, without planning it or waiting for a sample. `prefix` goes before every path of its
    /// errors (`/statement` for the plan of an execution document). Fails as [`validate_plan`](super::validate_plan)
    /// does.
    pub fn prepare_plan(
        tx: &dyn QueryTx,
        plan: Plan,
        prefix: &str,
        limits: &PrepareLimits,
    ) -> Result<Statement> {
        let shared = tx.queries();
        let budgets = shared.limits.document(limits)?;
        let params = plan.params.iter().map(|p| p.ty).collect();
        let statement = PlanStatement::prepare(tx, plan, prefix)?;
        Ok(Statement {
            store: shared.id,
            planning: budgets.planning,
            params,
            prefix: prefix.into(),
            kind: Kind::Plan(statement),
            _live: Live::new(shared),
        })
    }

    /// The query it was prepared from, as given; `None` for a plan.
    pub fn query(&self) -> Option<&Query> {
        match &self.kind {
            Kind::Query { query, .. } => Some(query.as_ref()),
            Kind::Plan(_) => None,
        }
    }

    /// The plan it was prepared from, as given but for [`Plan::multi_entry`], which preparing it learns; `None` for a
    /// query.
    pub fn plan(&self) -> Option<&Plan> {
        match &self.kind {
            Kind::Query { .. } => None,
            Kind::Plan(statement) => Some(statement.plan.as_ref()),
        }
    }

    /// The columns of its result for the catalog it was last bound to.
    fn result(&self) -> Arc<[ResultColumn]> {
        match &self.kind {
            Kind::Query { compiled, .. } => {
                Arc::clone(&compiled.lock().expect("not poisoned").bound.result)
            }
            Kind::Plan(statement) => Arc::clone(&statement.compiled().bound.result),
        }
    }

    /// A column of its result prepared to be read as `T` (LT5 of the typed reads PRD): `at` is the column's position in
    /// the result, and `T` a type that reads the column's type ([`ResultColumn::ty`]; a `string` also as
    /// [`TextBytes`](crate::table::projection::TextBytes)). It fails with [`Error::ColumnRead`], of the class misuse,
    /// for a position past the result or another type, as a read by position does. The column reads, with
    /// [`Row::get`](super::Row::get), the rows of every execution of every statement with the same result as this
    /// one's when it was obtained: the same columns, names and types, with their parameters and collations, in the
    /// same order; whether they admit nulls does not count.
    pub fn column<T: ReadAs>(&self, at: usize) -> Result<PreparedColumn<T>> {
        let result = self.result();
        let Some(column) = result.get(at) else {
            return Err(out_of_range(at, result.len()));
        };
        if !T::accepts(&column.ty) {
            return Err(other_type(&column.name, T::NAME, &column.ty));
        }
        Ok(PreparedColumn {
            result,
            at,
            _type: PhantomData,
        })
    }

    /// The columns of its result (CU9), for the catalog it was prepared against, or bound to again by its last
    /// execution (CS5).
    pub fn columns(&self) -> Vec<ResultColumn> {
        self.result().to_vec()
    }

    /// The identities it bound, by the names of its columns (its `bind`) and the table's identity; for a plan, those
    /// of its `refs`.
    pub fn bound_identities(&self) -> (u64, Vec<(String, u64)>) {
        match &self.kind {
            Kind::Query { pinned, .. } => pinned.clone(),
            Kind::Plan(statement) => {
                let refs = &statement.plan.refs[0];
                let columns = refs
                    .columns
                    .iter()
                    .map(|c| (c.name.clone(), c.id))
                    .collect();
                (refs.id, columns)
            }
        }
    }

    /// What it was prepared from, for the record of an execution (PE21).
    fn recorded(&self) -> RecordedStatement {
        match &self.kind {
            Kind::Query { query, .. } => RecordedStatement::Query(Arc::clone(query)),
            Kind::Plan(statement) => RecordedStatement::Plan(Arc::clone(&statement.plan)),
        }
    }

    /// A set of values for its parameters, all unset.
    pub fn args(&self) -> Args {
        Args {
            store: self.store,
            types: Arc::clone(&self.params),
            values: vec![None; self.params.len()],
            _live: Live::join(&self._live.0),
        }
    }

    /// Executes the statement in `tx` with `args` (CU14). The call checks, in this order: that the statement is of the
    /// store of `tx` and that every parameter has a value (misuse), the options (invalid options), the catalog `tx`
    /// sees (it binds again, or fails with different schema), the values of `count` and `offset` (invalid value) and
    /// the budget of the `in` lists (limit exceeded); then a token already cancelled fails with cancelled. Planning
    /// may wait for a sample of statistics (ST3), and a deadline or a cancellation reached in that wait fails the call
    /// with its class. On the first failure it returns no cursor. A query in a write transaction sees the changes that
    /// write made before. When the store has an execution sink, the execution gives it its record when it ends (PE20).
    pub fn execute<'t>(
        &self,
        tx: &'t dyn QueryTx,
        args: &Args,
        options: &ExecuteOptions,
    ) -> Result<Cursor<'t>> {
        self.execute_as(tx, args, options, Origin::Execute)
    }

    /// Not part of the interface: [`execute`](Self::execute) for the calls of `krummi-query` that execute as part of
    /// another (PE15, PE16): its record, if the store has a sink, has the origin `origin`.
    #[doc(hidden)]
    pub fn execute_as<'t>(
        &self,
        tx: &'t dyn QueryTx,
        args: &Args,
        options: &ExecuteOptions,
        origin: Origin,
    ) -> Result<Cursor<'t>> {
        let recording = Recording::start(tx, origin);
        self.run(
            tx,
            args,
            options,
            None,
            false,
            recording,
            &mut Opened::default(),
        )
    }

    /// A test hook, not part of the interface (AC-CS1, AC-CU15): the paths the planner considers for `args` in `tx`,
    /// with their costs, whether each gives the order asked for, and which it chooses.
    #[doc(hidden)]
    pub fn considered(&self, tx: &dyn QueryTx, args: &Args) -> Result<Vec<Considered>> {
        let mut opened = Opened::default();
        let options = ExecuteOptions::default();
        self.run(tx, args, &options, None, true, None, &mut opened)?;
        Ok(opened.considered)
    }

    /// A test hook, not part of the interface: the position, in the order of [`considered`](Self::considered), of
    /// the path an execution with `args` in `tx` reads, which plans without the test hook's list; `None` for an
    /// execution that the table's row count answers.
    #[doc(hidden)]
    pub fn chosen_position(&self, tx: &dyn QueryTx, args: &Args) -> Result<Option<usize>> {
        let mut opened = Opened::default();
        let options = ExecuteOptions::default();
        self.run(tx, args, &options, None, false, None, &mut opened)?;
        Ok(opened.at)
    }

    /// A test hook, not part of the interface (PE4): the route an execution of a plan with `args` takes: `general` for
    /// the general executor, `lookup` for the lookup by the primary key, `row count` for the `count(*)` the table's row
    /// count answers, or `stages over` the path of a query's stages or the key set whose rows they look up (`key union
    /// of ...`, `key intersection of ...`); `None` for a query.
    #[doc(hidden)]
    pub fn plan_route(&self, args: &Args) -> Option<String> {
        match &self.kind {
            Kind::Query { .. } => None,
            Kind::Plan(statement) => Some(statement.route(&args.values)),
        }
    }

    /// A test hook, not part of the interface (AC-CS1): executes with the path the planner considered at `alternative`
    /// in the order of [`considered`](Self::considered).
    #[doc(hidden)]
    pub fn execute_alternative<'t>(
        &self,
        tx: &'t dyn QueryTx,
        args: &Args,
        options: &ExecuteOptions,
        alternative: usize,
    ) -> Result<Cursor<'t>> {
        let mut opened = Opened::default();
        self.run(
            tx,
            args,
            options,
            Some(alternative),
            false,
            None,
            &mut opened,
        )
    }

    /// Explains the statement in `tx` (PE9–PE13): the plan Krummi chooses for it, without values or with `args`, with
    /// the estimates of each of its operators, and, explained with execution, what the execution and each operator
    /// did. The call checks what [`execute`](Self::execute) checks that does not depend on executing: without values,
    /// the statement and the catalog; with values, also the values and the budgets of the `in` lists and the points;
    /// executed, also a token already cancelled. A failure fails the call without an explanation. Without execution
    /// it waits for a sample without a limit (PE10); with execution, the wait counts in the execution's time and its
    /// token cancels it, failing the call, and a failure of the execution once it started is in the explanation.
    /// Explained with execution in a store with an execution sink, the execution gives it its record (PE20).
    pub fn explain(&self, tx: &dyn QueryTx, how: Explain<'_>) -> Result<Explanation> {
        self.explain_checked(tx, how, &|_, _| Ok(()))
    }

    /// [`explain`](Self::explain), with `check` run on the plan and the normalized query once they are known and
    /// before anything executes: its failure fails the call, as the explanation's other checks do (PE27).
    pub fn explain_checked(
        &self,
        tx: &dyn QueryTx,
        how: Explain<'_>,
        check: &ExplainCheck<'_>,
    ) -> Result<Explanation> {
        let start = std::time::Instant::now();
        let recording = (how.options().is_some())
            .then(|| Recording::start(tx, Origin::Explain))
            .flatten();
        match how.args() {
            Some(args) => self.check_args(tx, args)?,
            None if tx.store_id() != self.store => {
                return Err(misuse(tx, "the statement is of another store"));
            }
            None => {}
        }
        let options = how.options();
        let limits = options.map(|o| o.limits).unwrap_or_default();
        let budgets = tx.queries().budgets(&limits)?;
        let record = match (recording, how.args()) {
            (Some(recording), Some(args)) => Some(ExplainRecording {
                recording,
                statement: self.recorded(),
                args: args.snapshot(),
                transaction_id: tx.transaction_id(),
            }),
            _ => None,
        };
        let call = Call {
            how,
            start,
            budgets,
            deadline: options.and_then(|_| budgets.deadline()),
            cancel: options.and_then(|o| o.cancel.clone()),
            planning: self.planning,
            prefix: &self.prefix,
            record,
            check,
        };
        let values = call.values();
        let cancelled_now = || {
            options
                .and_then(|o| o.cancel.as_ref())
                .is_some_and(|c| c.is_cancelled())
        };
        match &self.kind {
            Kind::Query {
                query,
                pinned,
                compiled,
                checks,
            } => {
                let (table, compiled) = self.compiled_for(tx, query, pinned, compiled)?;
                let admitted = match values {
                    Some(values) => Some(admit(&compiled.bound, checks, values, budgets)?),
                    None => None,
                };
                if cancelled_now() {
                    return Err(cancelled());
                }
                let normalized = normalized_bound(query, pinned);
                explain_query(tx, table, &compiled, normalized, admitted, &call)
            }
            Kind::Plan(statement) => {
                let (table, compiled) = statement.compiled_for(tx)?;
                if let Some(values) = values {
                    statement.check_values(values)?;
                    compiled.admit(values, Some(budgets.max_lookup_points))?;
                }
                if cancelled_now() {
                    return Err(cancelled());
                }
                let schema = table.schema()?.into_owned();
                let control = Control::new(
                    call.deadline,
                    budgets,
                    call.cancel.clone(),
                    compiled.bound.root.path.as_ref().into(),
                );
                let samples = tx.samples();
                let plan = Plan::clone(&statement.plan);
                let chosen = Chosen::default();
                explain_plan(
                    tx, table, &schema, plan, None, chosen, &call, samples, control,
                )
            }
        }
    }

    /// Fails with misuse a call with values of another store or statement, or without a value for a parameter.
    fn check_args(&self, tx: &dyn QueryTx, args: &Args) -> Result<()> {
        if tx.store_id() != self.store || args.store != self.store {
            return Err(misuse(
                tx,
                "the statement or its values are of another store",
            ));
        }
        if args.types != self.params {
            return Err(misuse(tx, "the values are of another statement"));
        }
        if args.values.iter().any(Option::is_none) {
            return Err(misuse(tx, "a parameter of the statement has no value"));
        }
        Ok(())
    }

    /// Executes the statement (CU14): with the path at `forced` or the paths considered, for the test hooks, which
    /// [`Opened`] gives with the position of the path read; with a `recording`, the cursor gives the execution's record
    /// to the store's sink when it ends (PE20). An ordinary execution gives its cursor straight from where it is built,
    /// without moving it through the layers that only a recorded one needs.
    #[allow(clippy::too_many_arguments)]
    fn run<'t>(
        &self,
        tx: &'t dyn QueryTx,
        args: &Args,
        options: &ExecuteOptions,
        forced: Option<usize>,
        explain: bool,
        recording: Option<Recording>,
        opened: &mut Opened,
    ) -> Result<Cursor<'t>> {
        self.check_args(tx, args)?;
        let budgets = tx.queries().budgets(&options.limits)?;
        let (query, pinned, slot, checks) = match &self.kind {
            Kind::Query {
                query,
                pinned,
                compiled,
                checks,
            } => (query, pinned, compiled, checks),
            Kind::Plan(statement) => {
                let values = &args.values;
                let Some(recording) = recording else {
                    return statement.run(tx, values, options, budgets, self.planning, None);
                };
                let mut taken = None;
                let mut cursor = statement.run(
                    tx,
                    values,
                    options,
                    budgets,
                    self.planning,
                    Some(&mut taken),
                )?;
                if let Some((taken, schema)) = taken {
                    cursor.attach(self.recorder(tx, recording, args, schema, budgets, taken));
                }
                return Ok(cursor);
            }
        };
        // The deadline counts from here, before the statement is bound to the catalog: only checks of the call in
        // memory come before it.
        let deadline = budgets.deadline();
        let (table, compiled) = self.compiled_for(tx, query, pinned, slot)?;
        let bound = &compiled.bound;
        let (kept, in_values) = admit(bound, checks, &args.values, budgets)?;
        if options.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(cancelled());
        }
        let mut control = Control::new(
            deadline,
            budgets,
            options.cancel.clone(),
            Arc::clone(&bound.scan_path),
        );
        // A recorded execution measures its source, which its record's plan names by its access path (PE21).
        let schema = match &recording {
            Some(_) => {
                control.meter = Some(Box::new(Meter::new(vec![bound.paths.scan.as_str().into()])));
                Some(table.schema()?.into_owned())
            }
            None => None,
        };
        let row_count = if counts_rows(bound) {
            Some(table.row_count().map_err(|e| control.store_error(e))?)
        } else {
            None
        };
        // A lookup by the primary key needs no general choice; the test hooks make it.
        let lookup = if forced.is_some() || explain {
            None
        } else {
            (compiled.candidates)
                .lookup(bound, &*table, &kept, &in_values, self.planning)
                .map_err(|e| control.store_error(e))?
        };
        let stages = Stages {
            compiled: &compiled,
            args: kept,
            lists: in_values,
            control,
            row_count,
            lookup,
            planning: self.planning,
            forced,
            explain,
            record: recording.is_some(),
        };
        let Some(recording) = recording else {
            return stages.run(tx, table, opened);
        };
        let mut cursor = stages.run(tx, table, opened)?;
        if let (Some(schema), Some(path)) = (schema, opened.taken.take()) {
            let taken = Taken::Query {
                query: Box::new(normalized_bound(query, pinned)),
                compiled: Arc::clone(&compiled),
                path,
            };
            cursor.attach(self.recorder(tx, recording, args, schema, budgets, taken));
        }
        Ok(cursor)
    }

    /// What a recorded execution in `tx` with `args`, which passed the checks of CU14 now, keeps for its record: its
    /// number in the transaction is taken here.
    fn recorder(
        &self,
        tx: &dyn QueryTx,
        recording: Recording,
        args: &Args,
        schema: TableSchema,
        budgets: ExecutionBudgets,
        taken: Taken,
    ) -> Box<Recorder> {
        Box::new(Recorder {
            recording,
            statement: self.recorded(),
            args: args.snapshot(),
            transaction_id: tx.transaction_id(),
            sequence: tx.next_execution(),
            schema,
            budgets,
            taken,
        })
    }

    /// The table and the compiled statement for the catalog that `tx` sees: the one it has when the table's state is
    /// the same, else the query bound again, requiring the identities it bound (CS5).
    #[allow(clippy::type_complexity)]
    fn compiled_for<'t>(
        &self,
        tx: &'t dyn QueryTx,
        query: &Query,
        pinned: &(u64, Vec<(String, u64)>),
        slot: &Mutex<Arc<Compiled>>,
    ) -> Result<(Rc<dyn TableAccess<'t> + 't>, Arc<Compiled>)> {
        let current = Arc::clone(&slot.lock().expect("not poisoned"));
        let table = open(tx, query, Some(pinned.0))?;
        let schema = table.schema()?;
        if same_state(&current.bound, &schema) {
            drop(schema);
            return Ok((table, current));
        }
        check_bind(&query.table, pinned.0, &pinned.1, Some(&schema))?;
        let compiled = compile(tx.queries(), query, &schema, &self.prefix)?;
        drop(schema);
        *slot.lock().expect("not poisoned") = Arc::clone(&compiled);
        Ok((table, compiled))
    }
}

/// `query` normalized (CU7) with the identities it bound as its `bind`: the query an explanation gives, and the one whose
/// path a record writes as a plan (PE9, PE21).
fn normalized_bound(query: &Query, pinned: &(u64, Vec<(String, u64)>)) -> Query {
    let mut normalized = super::bind::normalized(query);
    normalized.bind = Some(super::model::Bind {
        table: pinned.0,
        columns: pinned.1.clone(),
        at: super::model::Place::default(),
    });
    normalized
}

/// Admits the values of an execution of `bound` (CU14): fails a null `count` or `offset` and an invalid `like` pattern
/// (invalid value, in the order of the document, TJ18), then an `in` list longer than the budget (limit exceeded), and
/// gives the scalars and each list normalized for its column (CU7) in its slot.
fn admit(
    bound: &Bound,
    checks: &[ValueCheck],
    args: &[Option<Arg>],
    budgets: ExecutionBudgets,
) -> Result<Admitted> {
    let values = |p: usize| args[p].as_ref().expect("set");
    check_values(checks, args)?;
    let mut lists = Vec::new();
    if let Some(pred) = &bound.predicate {
        in_lists(pred, &mut lists);
    }
    for (_, param, _, path) in &lists {
        if let Arg::List(Some(list)) = values(*param)
            && list.len() as u64 > budgets.max_lookup_points
        {
            return Err(exceeded(
                names::MAX_LOOKUP_POINTS,
                budgets.max_lookup_points,
                Some(path),
            ));
        }
    }
    // The list of each `in`, normalized for its own column (CU7).
    let mut in_values = if bound.lists == 0 {
        Vec::new()
    } else {
        vec![None; bound.lists]
    };
    for (col, param, slot, _) in &lists {
        if let Arg::List(Some(list)) = values(*param) {
            // `col` is a position of the bound query, which can be an extraction or an element operand past the
            // table's columns: its kind is in `bound.kinds`, never in `bound.columns`.
            in_values[*slot] = Some(normalize_list(&bound.kinds[*col], list.clone()));
        }
    }
    // The execution reads its lists in `in_values`.
    let kept: Vec<Arg> = (0..args.len())
        .map(|p| match values(p) {
            Arg::Scalar(value) => Arg::Scalar(value.clone()),
            Arg::List(_) => Arg::List(None),
        })
        .collect();
    Ok((kept, in_values))
}

/// An execution of a bound query, or of a plan lowered onto one, through the stages of its cursor: what is left once its
/// values are admitted.
pub(crate) struct Stages<'a> {
    pub compiled: &'a Compiled,
    pub args: Vec<Arg>,
    pub lists: Vec<Option<Vec<Value<'static>>>>,
    pub control: Control,
    /// The table's row count, for aggregates that it answers.
    pub row_count: Option<u64>,
    /// The lookup by the primary key the execution is, if any.
    pub lookup: Option<&'a KeyLookup>,
    pub planning: u64,
    pub forced: Option<usize>,
    pub explain: bool,
    /// Whether the execution keeps a record, which needs the path it took.
    pub record: bool,
}

/// The path a recorded execution of a query took (PE21).
pub(crate) struct TakenPath {
    /// The path, as its explanation writes it.
    pub way: Way,
    /// Whether the planner chose it in this execution.
    pub planned: bool,
    /// How its rows came.
    pub from: PlanRows,
}

/// What [`Stages::run`] tells besides its cursor, which it gives alone so that the cursor is not moved through a tuple:
/// the paths the planner considered for the test hook, the position of the one read, and, for a record, the path taken.
#[derive(Default)]
pub(crate) struct Opened {
    pub considered: Vec<Considered>,
    pub at: Option<usize>,
    pub taken: Option<TakenPath>,
}

impl Stages<'_> {
    /// Chooses the path, unless a lookup or the row count answers, and opens the cursor over `table`; `opened` gets the
    /// paths the planner considered for the test hook, the position of the one it reads, and, for a record, the path it
    /// took.
    pub(crate) fn run<'t>(
        self,
        tx: &'t dyn QueryTx,
        table: Rc<dyn TableAccess<'t> + 't>,
        opened: &mut Opened,
    ) -> Result<Cursor<'t>> {
        let Stages {
            compiled,
            args,
            lists,
            mut control,
            row_count,
            lookup,
            planning,
            forced,
            explain,
            record,
        } = self;
        let bound = &compiled.bound;
        let mut chosen = if row_count.is_some() || lookup.is_some() {
            None
        } else {
            let samples = tx.samples();
            let mut planning = Planning::new(planning, &control);
            let chosen = choose(
                &compiled.candidates,
                bound,
                &*table,
                &args,
                &lists,
                &mut planning,
                forced,
                explain,
            )
            .map_err(|e| control.store_error(e))?;
            // Planning that may have waited for a sample (the store read one while it planned, this call's or another's)
            // fails the call when its deadline passed or its token was cancelled (CU14); otherwise they show at the first
            // read.
            if tx.samples() != samples {
                control.check()?;
            }
            // What planning read is not the execution's, as in its explanation, which plans before it executes (PE11).
            control.pages_from = krummi_tx::thread_pages_read();
            Some(chosen)
        };
        if let Some(chosen) = chosen.as_mut() {
            opened.considered = std::mem::take(&mut chosen.considered);
        }
        opened.at = lookup.map(|l| l.at).or(chosen.as_ref().map(|c| c.at));
        opened.taken = record.then(|| match row_count {
            Some(_) => TakenPath {
                way: Way::RowCount,
                planned: false,
                from: PlanRows::RowCount,
            },
            None => TakenPath {
                way: Way::taken(lookup, chosen.as_ref()),
                planned: lookup.is_none(),
                from: match lookup {
                    Some(_) => PlanRows::Lookup,
                    None => PlanRows::Source,
                },
            },
        });
        let table_columns = || Columns::Table(Arc::clone(&compiled.rows));
        let (rows, columns, ordered, filter) = match (lookup, chosen) {
            (Some(lookup), _) => (
                RowsFrom::Keys(lookup.keys.clone()),
                table_columns(),
                true,
                false,
            ),
            (None, Some(chosen)) => {
                let (ordered, filter) = (chosen.ordered, chosen.filter);
                let (source, columns) = source(
                    chosen,
                    &compiled.candidates,
                    Rc::clone(&table),
                    &compiled.rows,
                    tx.folder(),
                    &mut control,
                );
                let source = measured(source, &mut control, &bound.paths.scan);
                (RowsFrom::Source(source), columns, ordered, filter)
            }
            (None, None) => (
                RowsFrom::Source(empty_source()),
                table_columns(),
                true,
                true,
            ),
        };
        // The rows also hold the query's extractions, past the table's columns, and its distances to the query vectors
        // of its values, which count in the memory of the `nearest` that orders by them (VQ17); without a row to give,
        // as with a `k` or a `count` of 0, it prepares none (VQ5).
        let queries = match &bound.output {
            BoundOutput::Rows { count: Some(c), .. }
                if matches!(args.get(*c), Some(Arg::Scalar(Value::U64(0)))) =>
            {
                Queries::default()
            }
            BoundOutput::Rows {
                nearest: Some(_), ..
            } => {
                let path = bound.paths.nearest.as_deref().unwrap_or_default();
                Queries::new(&bound.extractions, &args, &mut control, path)?
            }
            _ => {
                let path = Arc::clone(&control.scan_path);
                Queries::new(&bound.extractions, &args, &mut control, &path)?
            }
        };
        let columns = extended(columns, bound.columns.len(), &bound.extractions, &queries);
        let sorts =
            !ordered && matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
        let exec = Execution {
            bound: Arc::clone(bound),
            args,
            lists,
            rows,
            columns,
            ordered,
            filter,
            row_count,
            control,
            // Only a sort spills.
            spill: tx.folder().filter(|_| sorts).map(|folder| SpillPlace {
                folder: folder.to_path_buf(),
            }),
        };
        Ok(Cursor::new(exec, table))
    }
}

/// A column of the result of a statement prepared to be read as `T` (LT5 of the typed reads PRD), from
/// [`Statement::column`]. It reads the rows of every statement with the same result, from any thread, and does not keep
/// its statement or its store alive.
pub struct PreparedColumn<T: ReadAs> {
    result: Arc<[ResultColumn]>,
    at: usize,
    _type: PhantomData<fn() -> T>,
}

impl<T: ReadAs> Clone for PreparedColumn<T> {
    fn clone(&self) -> Self {
        PreparedColumn {
            result: Arc::clone(&self.result),
            at: self.at,
            _type: PhantomData,
        }
    }
}

impl<T: ReadAs> std::fmt::Debug for PreparedColumn<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedColumn")
            .field("position", &self.at)
            .field("type", &T::NAME)
            .finish()
    }
}

impl<T: ReadAs> PreparedColumn<T> {
    /// Its position in the result.
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    /// Whether `result` is the result it was prepared for: the same columns, names, types (with their parameters)
    /// and collations in the same order, nullability aside (LT5).
    #[inline]
    pub(crate) fn serves(&self, result: &[ResultColumn]) -> bool {
        if self.result.len() != result.len() {
            return false;
        }
        // Either the very result an execution of its statement shares (the same pointer), or a result compiled again
        // that matches it column by column in name, type and collation.
        std::ptr::eq(self.result.as_ptr(), result.as_ptr())
            || (self.result.iter().zip(result))
                .all(|(a, b)| a.name == b.name && a.ty == b.ty && a.collation == b.collation)
    }
}

/// A source without rows, for the aggregates that the row count answers.
fn empty_source<'t>() -> Box<dyn Source<'t> + 't> {
    struct Empty;
    impl<'t> Source<'t> for Empty {
        fn next(&mut self, _: &mut Control) -> Result<Option<RawRow<'t>>> {
            Ok(None)
        }
    }
    Box::new(Empty)
}

/// Whether `schema` is the catalog state `bound` was bound to.
fn same_state(bound: &Bound, schema: &TableSchema) -> bool {
    bound.table_id == schema.table_id()
        && bound.schema_state == schema.schema_state()
        && bound.index_state == schema.index_state()
}

/// `query` bound to `schema` and its candidate paths listed: from the store's plan cache when a statement of the same
/// shape compiled it for the same catalog state (CS5, CS8), else compiled and kept there.
fn compile(
    shared: &QueryShared,
    query: &Query,
    schema: &TableSchema,
    prefix: &str,
) -> Result<Arc<Compiled>> {
    let key = PlanKey {
        shape: shape(query, prefix),
        table: schema.table_id(),
        schema_state: schema.schema_state(),
        index_state: schema.index_state(),
    };
    if let Some(found) = shared.cache.lock().expect("not poisoned").get(&key) {
        return Ok(found);
    }
    let bound = bind(query, schema, prefix)?;
    let candidates = candidates(&bound, schema);
    let compiled = Arc::new(Compiled {
        bound: Arc::new(bound),
        candidates,
        rows: Arc::default(),
    });
    shared.cache.lock().expect("not poisoned").insert(
        key,
        Arc::clone(&compiled),
        shared.limits.plan_cache_entries(),
    );
    Ok(compiled)
}

/// The shape of a query for the plan cache: the query without the places of its values in the reading order, which
/// the member order of its text changes, and the prefix of its paths.
fn shape(query: &Query, prefix: &str) -> String {
    let mut query = query.clone();
    clear_orders(&mut query);
    format!("{prefix}{query:?}")
}

fn clear_orders(query: &mut Query) {
    fn operand(o: &mut Operand) {
        o.col.at.order = 0;
        if let Some(d) = &mut o.distance {
            d.to.at.order = 0;
            d.metric_at.order = 0;
            d.holder.order = 0;
        }
    }
    fn expr(e: &mut Expr) {
        match e {
            Expr::Cmp { col, value, at, .. }
            | Expr::Text { col, value, at, .. }
            | Expr::In {
                col,
                values: value,
                at,
            } => {
                operand(col);
                value.at.order = 0;
                at.order = 0;
            }
            Expr::IsNull { col, at } | Expr::Exists { col, at } => {
                operand(col);
                at.order = 0;
            }
            Expr::And { args, at } | Expr::Or { args, at } => {
                at.order = 0;
                args.iter_mut().for_each(expr);
            }
            Expr::Not { arg, at } => {
                at.order = 0;
                expr(arg);
            }
            Expr::Quantified {
                array,
                condition,
                at,
                ..
            } => {
                operand(array);
                at.order = 0;
                expr(condition);
            }
        }
    }
    if let Some(bind) = &mut query.bind {
        bind.at.order = 0;
    }
    for p in &mut query.params {
        p.at.order = 0;
        p.name = None;
    }
    if let Some(filter) = &mut query.chain.filter {
        expr(&mut filter.predicate);
    }
    match &mut query.chain.output {
        Output::Rows {
            sort,
            limit,
            project,
            nearest,
        } => {
            for k in sort.iter_mut().flatten() {
                operand(&mut k.col);
            }
            if let Some(n) = nearest {
                operand(&mut n.col);
                n.k.at.order = 0;
            }
            if let Some(limit) = limit {
                for r in [&mut limit.count, &mut limit.offset].into_iter().flatten() {
                    r.at.order = 0;
                }
            }
            for c in project.iter_mut().flatten() {
                operand(&mut c.col);
                if let Some((_, at)) = &mut c.alias {
                    at.order = 0;
                }
            }
        }
        Output::Aggregate(aggregates) => {
            for a in aggregates {
                a.at.order = 0;
                a.name_at.order = 0;
                if let Some(c) = &mut a.col {
                    operand(c);
                }
            }
        }
    }
}

/// The key of a compiled statement in the plan cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlanKey {
    shape: String,
    table: u64,
    schema_state: u64,
    index_state: u64,
}

/// The store's plan cache (CS8): compiled statements by shape and catalog state, the least used dropped when it is full.
#[derive(Default)]
pub(crate) struct PlanCache {
    entries: std::collections::HashMap<PlanKey, (Arc<Compiled>, u64)>,
    clock: u64,
}

impl PlanCache {
    fn get(&mut self, key: &PlanKey) -> Option<Arc<Compiled>> {
        self.clock += 1;
        let clock = self.clock;
        self.entries.get_mut(key).map(|(compiled, used)| {
            *used = clock;
            Arc::clone(compiled)
        })
    }

    fn insert(&mut self, key: PlanKey, compiled: Arc<Compiled>, capacity: u64) {
        self.clock += 1;
        if !self.entries.contains_key(&key) && self.entries.len() as u64 >= capacity {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        if capacity > 0 {
            self.entries.insert(key, (compiled, self.clock));
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The `in` expressions of a predicate: their column, their parameter, their slot and their path.
fn in_lists(pred: &Pred, out: &mut Vec<(usize, usize, usize, Box<str>)>) {
    match pred {
        Pred::In {
            col,
            param,
            list,
            path,
        } => out.push((*col, *param, *list, path.clone())),
        Pred::Not(arg) | Pred::Quantified { condition: arg, .. } => in_lists(arg, out),
        Pred::And(args) | Pred::Or(args) => args.iter().for_each(|a| in_lists(a, out)),
        Pred::Cmp { .. } | Pred::Text { .. } | Pred::IsNull { .. } | Pred::Exists { .. } => {}
    }
}

/// The values of a statement's parameters (CS5): used by one thread at a time; the store cannot close while it lives.
#[derive(Debug)]
pub struct Args {
    store: u64,
    types: Arc<[ParamType]>,
    pub(super) values: Vec<Option<Arg>>,
    _live: Live,
}

impl Args {
    /// The number of parameters.
    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// The declared type of the parameter `at`.
    pub fn param_type(&self, at: usize) -> Option<ParamType> {
        self.types.get(at).copied()
    }

    /// Sets the parameter `at`, of a scalar or vector type, to `value`, which must be a value of its declared type, or
    /// null (CU5, CU6, VQ2). Fails with misuse for a parameter that does not exist or is a list, and with invalid value
    /// for a value of another type or out of its domain: a vector of another dimension or with a NaN or an infinity,
    /// whose `-0` become `+0` (E7).
    pub fn set(&mut self, at: usize, value: Value<'_>) -> Result<()> {
        let ty = match self.types.get(at) {
            Some(ParamType::Scalar(ty)) => *ty,
            Some(&ParamType::Vector(vector)) => {
                let ty = ParamType::Vector(vector);
                let value = normalize(&ColumnType::Vector(vector), true, value)
                    .map_err(|rule| invalid_param(at, ty, format!("{rule:?}")))?;
                self.values[at] = Some(Arg::Scalar(value.into_owned()));
                return Ok(());
            }
            _ => return Err(arg_misuse("the parameter does not exist or is a list")),
        };
        let value = check_value(ty, value).map_err(|found| invalid_arg(at, ty, found))?;
        self.values[at] = Some(Arg::Scalar(value));
        Ok(())
    }

    /// Sets the parameter `at`, a list for `in`, to `values`, or to null with `None` (CU5). Its elements are values of
    /// its element type and never null.
    pub fn set_list(&mut self, at: usize, values: Option<Vec<Value<'_>>>) -> Result<()> {
        let ty = match self.types.get(at) {
            Some(ParamType::List(ty)) => *ty,
            _ => return Err(arg_misuse("the parameter does not exist or is not a list")),
        };
        let list = match values {
            None => None,
            Some(values) => Some(
                values
                    .into_iter()
                    // JSON's `null` is the parameter's null (TJ10), which an element never is.
                    .map(|v| match check_value(ty, v)? {
                        Value::Null => Err("null".to_owned()),
                        v => Ok(v),
                    })
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|found| invalid_arg(at, ty, found))?,
            ),
        };
        self.values[at] = Some(Arg::List(list));
        Ok(())
    }

    /// Unsets every value.
    pub fn clear(&mut self) {
        self.values.iter_mut().for_each(|v| *v = None);
    }

    /// A copy of these values, for the record of an execution (PE21).
    pub(crate) fn snapshot(&self) -> Args {
        Args {
            store: self.store,
            types: Arc::clone(&self.types),
            values: self.values.clone(),
            _live: Live::join(&self._live.0),
        }
    }

    /// The value of the parameter `at`, if it is set: what an explanation writes in its `args` (PE9).
    pub fn get(&self, at: usize) -> Option<ArgRef<'_>> {
        self.values.get(at)?.as_ref().map(|arg| match arg {
            Arg::Scalar(value) => ArgRef::Scalar(value),
            Arg::List(list) => ArgRef::List(list.as_deref()),
        })
    }
}

/// The value of a parameter that [`Args`] holds: a scalar, or the elements of a list, `None` for a null list.
#[derive(Debug, Clone, Copy)]
pub enum ArgRef<'a> {
    Scalar(&'a Value<'static>),
    List(Option<&'a [Value<'static>]>),
}

fn arg_misuse(reason: &'static str) -> Error {
    Error::Misuse {
        folder: None,
        reason,
    }
}

fn invalid_arg(at: usize, ty: ScalarType, found: String) -> Error {
    invalid_param(at, ParamType::Scalar(ty), found)
}

fn invalid_param(at: usize, ty: ParamType, found: String) -> Error {
    QueryError::new(
        ErrorKind::InvalidValue,
        format!("the value of parameter {at} is not a valid {ty}: {found}"),
    )
    .expected(Detail::text(ty.to_string()))
    .found(Detail::text(found))
    .into()
}

/// `value` as the value of a parameter of `ty` (CU5, CU6): its type's variant, within the domain of E8, a decimal
/// exact at its scale and within its precision; floats with `-0` as `+0` and the one NaN. Else the text of what was
/// found.
pub fn check_value(
    ty: ScalarType,
    value: Value<'_>,
) -> std::result::Result<Value<'static>, String> {
    let bad = |v: &Value<'_>| Err(format!("{v:?}"));
    let in_domain = |v: i64, min: i64, max: i64| (min..=max).contains(&v);
    Ok(match (ty, value) {
        (_, Value::Null) => Value::Null,
        (ScalarType::Bool, v @ Value::Bool(_))
        | (ScalarType::I8, v @ Value::I8(_))
        | (ScalarType::I16, v @ Value::I16(_))
        | (ScalarType::I32, v @ Value::I32(_))
        | (ScalarType::I64, v @ Value::I64(_))
        | (ScalarType::U8, v @ Value::U8(_))
        | (ScalarType::U16, v @ Value::U16(_))
        | (ScalarType::U32, v @ Value::U32(_))
        | (ScalarType::U64, v @ Value::U64(_))
        | (ScalarType::String, v @ Value::String(_))
        | (ScalarType::Bytes, v @ Value::Bytes(_))
        | (ScalarType::Uuid, v @ Value::Uuid(_))
        | (ScalarType::Ulid, v @ Value::Ulid(_)) => v.into_owned(),
        // A JSON value in its normalized text (JS4), which compares by its meaning (TJ9, TJ10). JSON's `null` is the
        // parameter's null: no parameter holds JSON's `null` (TJ10).
        (ScalarType::Json, Value::Json(json)) => {
            let text = match json.text() {
                Some(text) => text.to_owned(),
                None => crate::table::json::normalize(json.as_bytes()).map_err(|fault| {
                    format!("a JSON text that is not valid at byte {}", fault.position)
                })?,
            };
            if text == "null" {
                Value::Null
            } else {
                Value::Json(Json::normalized(text.into()))
            }
        }
        (ScalarType::F32, Value::F32(v)) => Value::F32(if v.is_nan() { f32::NAN } else { v + 0.0 }),
        (ScalarType::F64, Value::F64(v)) => Value::F64(if v.is_nan() { f64::NAN } else { v + 0.0 }),
        (ScalarType::Date, Value::Date(d)) if (DATE_MIN..=DATE_MAX).contains(&d) => Value::Date(d),
        (ScalarType::Time, Value::Time(t)) if in_domain(t, 0, TIME_MAX) => Value::Time(t),
        (ScalarType::Timestamp, Value::Timestamp(t))
            if in_domain(t, TIMESTAMP_MIN, TIMESTAMP_MAX) =>
        {
            Value::Timestamp(t)
        }
        (ScalarType::Duration, Value::Duration(t)) if in_domain(t, -DURATION_MAX, DURATION_MAX) => {
            Value::Duration(t)
        }
        (ScalarType::Decimal { precision, scale }, Value::Decimal(d)) => {
            let Some(mantissa) = exact_scale(d, scale) else {
                return bad(&Value::Decimal(d));
            };
            if !crate::table::value::fits_precision(mantissa, precision) {
                return bad(&Value::Decimal(d));
            }
            Value::Decimal(Decimal { mantissa, scale })
        }
        (_, v) => return bad(&v),
    })
}

/// The mantissa of `d` at `scale`, when it is exact there.
fn exact_scale(d: Decimal, scale: u8) -> Option<i128> {
    if d.scale <= scale {
        10i128
            .checked_pow(u32::from(scale - d.scale))?
            .checked_mul(d.mantissa)
    } else {
        let factor = 10i128.checked_pow(u32::from(d.scale - scale))?;
        (d.mantissa % factor == 0).then(|| d.mantissa / factor)
    }
}
