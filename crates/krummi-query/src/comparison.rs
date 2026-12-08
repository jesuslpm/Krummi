//! The comparison of a candidate statement with a reference query (PE16 of the plans and explain PRD) and its
//! `comparison/1` document. Krummi executes three times, in this order: the reference query with the reference plan (a
//! whole `table_scan`, `filter`, `sort` without a limit and `project` or `aggregate`), which gives R; the reference
//! query with the plan Krummi chooses, which gives Q; and the candidate, which gives C. Q must be admissible against R
//! (CS7), else the verdict is an engine defect; then C is admissible or not.

use std::cell::Cell;
use std::collections::HashMap;
use std::mem::size_of;
use std::time::Instant;

use krummi::query::{
    Aggregate, AggregateFn, ArgRef, Args, ColumnRef, Expr, NameRef, Op, Operator, Origin, Output,
    Pinned, Place, Plan, PrepareLimits, Projected, Query, QueryTx, Range, ResultColumn, Role, Row,
    Scan, ScanDir, SortKey, Statement, TableRef,
};
use krummi::table::collation::fold;
use krummi::table::value::Value;
use krummi::{Detail, DocumentCode, Error, ErrorKind, QueryError, Result};

use crate::bounded::row_text;
use crate::json::Json;
use crate::version::{self, Kind};
use crate::{ExecuteOptions, Prepared, read, values};

thread_local! {
    /// Whether the test hook alters Q on this thread.
    static ALTERED: Cell<bool> = const { Cell::new(false) };
}

/// A test hook, not part of the interface (PE23): runs `f` with every comparison on this thread dropping the last row
/// of Q, the reference query with the plan Krummi chooses, so that Q is not admissible against R.
#[doc(hidden)]
pub fn with_altered_reference<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ALTERED.with(|a| a.set(self.0));
        }
    }
    let _restore = Restore(ALTERED.with(|a| a.replace(true)));
    f()
}

/// Compares, in the snapshot of `tx`, the candidate `candidate`, an `execution/1` or `execution/1.1` document of a
/// query or a plan, with the reference `reference`, an execution document of a query, each with its values and its
/// limits, and writes the `comparison/1` document (PE16): `verdict`, `engine_defect` when Q is not admissible against
/// R, else `not_admissible` or `admissible` for C; `difference`, the first difference of Q or C, missing when C is
/// admissible; and the work of C and of Q in `candidate` and `reference`. `options` gives the batch size and the
/// cancellation token of the three executions, and the budgets that their documents do not give.
///
/// R and Q run with the reference's limits, C with its own; the three results count together in the reference's
/// memory budget, apart from each execution's memory, and passing it fails with limit exceeded, without a path. A
/// failure of the candidate, when preparing or executing it, is the difference `error` with its path under
/// `/candidate`, except the failures of the store (damaged, I/O, disk full, out of memory) and the cancellation, which
/// fail the call; a failure of the reference fails the call with its path under `/reference`, and a reference whose
/// statement is a plan fails with `unsupported_version` at `/reference/statement/krummi`. When the store has an
/// execution sink, each of the three executions gives it a record with the origin `compare` and its role.
pub fn compare(
    tx: &dyn QueryTx,
    candidate: impl AsRef<[u8]>,
    reference: impl AsRef<[u8]>,
    options: &ExecuteOptions,
) -> Result<String> {
    let reference = reference.as_ref();
    reference_is_query(tx, reference)?;
    let q = crate::prepare_execution(tx, reference, options).map_err(|e| under(e, "/reference"))?;
    // The check above found a query; a plan here, which it cannot have missed, fails the same way rather than panic.
    let Some(query) = q.statement.query().cloned() else {
        return Err(plan_reference(&version::written(Kind::Plan, 0)));
    };
    let shape = Shape::of(tx, &query)?;
    let r = Statement::prepare_plan(tx, shape.plan.clone(), "", &PrepareLimits::default())
        .map_err(|e| shape.reference_error(e))?;
    let r_args = copied_args(&r, &q.args)?;
    let keys = Keys::of(&query, &shape);
    let budget = tx.queries().limits().execution(&q.options.limits)?;
    let mut budget = Budget {
        limit: budget.memory_bytes,
        used: 0,
    };
    let role = |role| (role, &keys);
    let (_, r_ran) = run(
        tx,
        &r,
        &r_args,
        &q.options,
        role(Role::Reference),
        &mut budget,
    )?;
    let r_ran = r_ran.map_err(|e| shape.reference_error(e))?;
    let (q_work, q_ran) = run(
        tx,
        &q.statement,
        &q.args,
        &q.options,
        role(Role::Query),
        &mut budget,
    )?;
    let mut q_ran = q_ran.map_err(|e| under(e, "/reference"))?;
    if ALTERED.with(Cell::get) {
        q_ran.rows.pop();
    }
    let window = window(&query, &q.args, r_ran.rows.len());
    let reference = Reference {
        ran: &r_ran,
        width: shape.width,
        window,
    };
    let defect = reference.difference(&q_ran, &mut budget)?;
    let (c_work, c_difference) = match crate::prepare_execution(tx, candidate.as_ref(), options) {
        Err(e) => (Work::default(), Some(candidate_error(e)?)),
        Ok(Prepared {
            statement,
            args,
            options,
        }) => {
            let (work, ran) = run(
                tx,
                &statement,
                &args,
                &options,
                role(Role::Candidate),
                &mut budget,
            )?;
            match ran {
                Ok(ran) => (work, reference.difference(&ran, &mut budget)?),
                Err(e) => (work, Some(candidate_error(e)?)),
            }
        }
    };
    let (verdict, difference) = match (defect, c_difference) {
        (Some(d), _) => ("engine_defect", Some(d)),
        (None, Some(d)) => ("not_admissible", Some(d)),
        (None, None) => ("admissible", None),
    };
    let mut out = format!("{{\"krummi\":\"comparison/1\",\"verdict\":\"{verdict}\"");
    if let Some(difference) = difference {
        out.push_str(",\"difference\":");
        difference.write(&mut out);
    }
    out.push_str(",\"candidate\":");
    c_work.write(&mut out);
    out.push_str(",\"reference\":");
    q_work.write(&mut out);
    out.push('}');
    Ok(out)
}

/// Fails with `unsupported_version` at `/reference/statement/krummi` when the reference's statement is a plan (PE16):
/// the reference is a query. A document that does not parse is left to the reading that reports it.
fn reference_is_query(tx: &dyn QueryTx, document: &[u8]) -> Result<()> {
    let budgets = crate::budgets(tx, &PrepareLimits::default())?;
    let Ok(node) = read::parse(document, &budgets) else {
        return Ok(());
    };
    let member = |node: &crate::json::Node, name: &str| match &node.value {
        Json::Object(members) => (members.iter())
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone()),
        _ => None,
    };
    let named = member(&node, "statement").and_then(|s| member(&s, "krummi"));
    let Some(Json::String(text)) = named.map(|n| n.value) else {
        return Ok(());
    };
    if version::kind_named(&text) != Some(Kind::Plan.name()) {
        return Ok(());
    }
    Err(plan_reference(&text))
}

/// The failure of a reference whose statement is a plan, the `krummi` of which is `found` (PE16).
fn plan_reference(found: &str) -> Error {
    QueryError::document(
        DocumentCode::UnsupportedVersion,
        "/reference/statement/krummi",
        Some(Detail::text(version::expected(Kind::Query))),
        Some(Detail::text(found)),
        "the reference of a comparison is a query, not a plan",
    )
    .into()
}

/// `error` with `prefix` before its path, or `prefix` as its path when it has neither a path nor a position.
fn under(error: Error, prefix: &str) -> Error {
    match error {
        Error::Query(mut q) => {
            q.path = match q.path.take() {
                Some(path) => Some(format!("{prefix}{path}").into()),
                None if q.position.is_none() => Some(prefix.into()),
                None => None,
            };
            Error::Query(q)
        }
        other => other,
    }
}

/// The difference of a candidate that failed, with its path under `/candidate`; a failure of the store or a
/// cancellation fails the call instead (PE16).
fn candidate_error(error: Error) -> Result<Difference> {
    match error.kind() {
        ErrorKind::Damaged
        | ErrorKind::Io
        | ErrorKind::DiskFull
        | ErrorKind::OutOfMemory
        | ErrorKind::Cancelled => Err(error),
        _ => Ok(Difference::Error(under(error, "/candidate"))),
    }
}

/// The reference plan of a query and how it maps to the query: R's operators and the paths of the query's nodes they
/// stand for, how many of R's columns are the query's result (R adds the sort keys the query does not project), and
/// where R's columns have the sort keys.
struct Shape {
    plan: Plan,
    paths: Vec<(String, String)>,
    width: usize,
    /// The positions among R's columns of the query's sort keys, in their order: found where R puts them, not by
    /// their names, which a result column of the query may share.
    sort: Vec<usize>,
}

impl Shape {
    /// The reference plan of `query` in `tx` (PE16): a whole `table_scan` of every column, the query's `filter`, its
    /// `sort` without a limit, and its `project`, with the sort keys it does not project after its columns, or its
    /// `aggregate`.
    fn of(tx: &dyn QueryTx, query: &Query) -> Result<Shape> {
        let schema = tx.table_schema(&query.table)?;
        let nodes = query.chain.paths();
        // The layers above the scan, from the top, with the path of the query's node each stands for.
        let mut layers: Vec<(Op, Option<String>)> = Vec::new();
        let mut width = schema.columns().len();
        let mut sort_at = Vec::new();
        let pending = || Box::new(pending_input());
        match &query.chain.output {
            Output::Aggregate(aggregates) => {
                width = aggregates.len();
                layers.push((aggregate(aggregates), nodes.aggregate.clone()));
            }
            Output::Rows { sort, project, .. } => {
                let keys = sort.as_deref().unwrap_or_default();
                // Rows without `project` project every column, and the extractions they sort by after them.
                let every = || {
                    let place = || Place::new("", 0);
                    (schema.columns().iter())
                        .map(|c| {
                            Projected::column(ColumnRef {
                                name: c.name.clone(),
                                at: place(),
                            })
                        })
                        .collect::<Vec<_>>()
                };
                let extracted = keys.iter().any(|k| k.col.is_extraction());
                if project.is_some() || extracted {
                    let mut columns = project.clone().unwrap_or_else(every);
                    width = columns.len();
                    for (i, key) in keys.iter().enumerate() {
                        let at = key_position(&columns, key).unwrap_or_else(|| {
                            columns.push(match key.col.is_extraction() {
                                true => Projected {
                                    col: key.col.clone(),
                                    alias: Some((sort_key_name(i), key.col.col.at.clone())),
                                },
                                false => Projected::column(key.col.col.clone()),
                            });
                            columns.len() - 1
                        });
                        sort_at.push(at);
                    }
                    let op = Op::Project {
                        columns,
                        input: pending(),
                    };
                    layers.push((op, nodes.project.clone()));
                } else {
                    // R's columns are the table's, and the query's keys are columns of it: binding checked them, so a
                    // key that is not one would misplace every later key.
                    sort_at.extend(keys.iter().map(|k| {
                        (schema.columns().iter())
                            .position(|c| c.name == k.col.col.name)
                            .expect("a sort key of a bound query is a column of its table")
                    }));
                }
                if let Some(keys) = sort {
                    let op = Op::Sort {
                        keys: keys.clone(),
                        input: pending(),
                    };
                    layers.push((op, nodes.sort.clone()));
                }
            }
        }
        if let Some(filter) = &query.chain.filter {
            layers.push((filter_op(&filter.predicate), nodes.filter.clone()));
        }
        let path = |depth: usize| format!("/root{}", "/input".repeat(depth));
        let scan_path = path(layers.len());
        let mut paths = vec![(scan_path.clone(), nodes.scan.clone())];
        // The members of the scan have no node of the query: they are at the scan, so that a failure of one of them
        // names the query's `scan`. The scan and `refs` come from the catalog the transaction sees, so they bind.
        let scan_place = || Place::new(scan_path.as_str(), 0);
        let mut root = Operator {
            op: Op::TableScan(Scan {
                source: NameRef {
                    name: query.table.clone(),
                    at: scan_place(),
                },
                ranges: vec![Range {
                    eq: Vec::new(),
                    lower: Vec::new(),
                    upper: Vec::new(),
                    at: scan_place(),
                }],
                dir: ScanDir::Forward,
                cols: (schema.columns().iter())
                    .map(|c| ColumnRef {
                        name: c.name.clone(),
                        at: scan_place(),
                    })
                    .collect(),
            }),
            at: scan_place(),
        };
        for (depth, (mut op, node)) in layers.into_iter().enumerate().rev() {
            match &mut op {
                Op::Project { input, .. }
                | Op::Sort { input, .. }
                | Op::Filter { input, .. }
                | Op::Aggregate { input, .. } => **input = root,
                _ => unreachable!("only these layers"),
            }
            if let Some(node) = node {
                paths.push((path(depth), node));
            }
            root = Operator {
                op,
                at: Place::new(path(depth), 0),
            };
        }
        let mut columns: Vec<Pinned> = (schema.columns().iter())
            .map(|c| Pinned {
                name: c.name.clone(),
                id: c.id,
                at: Place::default(),
            })
            .collect();
        columns.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        let plan = Plan {
            refs: vec![TableRef {
                table: query.table.clone(),
                id: schema.table_id(),
                schema_state: schema.schema_state(),
                schema_version: u64::from(schema.version()),
                columns,
                indexes: Vec::new(),
                at: Place::new("/refs/0", 0),
            }],
            params: query.params.clone(),
            root,
        };
        Ok(Shape {
            plan,
            paths,
            width,
            sort: sort_at,
        })
    }

    /// A failure of R, with the path of one of R's operators in place of that of the query's node it stands for, under
    /// `/reference/statement`: the paths of the expressions, keys and columns R took from the query are already the
    /// query's.
    fn reference_error(&self, error: Error) -> Error {
        let error = match error {
            Error::Query(mut q) => {
                if let Some(path) = &q.path
                    && let Some((_, node)) = self.paths.iter().find(|(r, _)| **r == **path)
                {
                    q.path = Some(node.as_str().into());
                }
                Error::Query(q)
            }
            other => other,
        };
        under(error, "/reference/statement")
    }
}

/// The input a layer of the reference plan holds until the layer below it, or the scan, is put in its place.
fn pending_input() -> Operator {
    Operator {
        op: Op::KeyUnion { inputs: Vec::new() },
        at: Place::default(),
    }
}

fn aggregate(aggregates: &[Aggregate]) -> Op {
    Op::Aggregate {
        aggregates: aggregates.to_vec(),
        input: Box::new(pending_input()),
    }
}

fn filter_op(predicate: &Expr) -> Op {
    Op::Filter {
        predicate: predicate.clone(),
        input: Box::new(pending_input()),
    }
}

/// The values of `q`, the reference query's, for R, which has the same parameters.
fn copied_args(r: &Statement, q: &Args) -> Result<Args> {
    let mut args = r.args();
    for at in 0..args.len() {
        match q.get(at) {
            Some(ArgRef::Scalar(v)) => args.set(at, v.clone())?,
            Some(ArgRef::List(list)) => args.set_list(at, list.map(<[Value<'static>]>::to_vec))?,
            None => {}
        }
    }
    Ok(args)
}

/// The window of R the result is: the rows from the query's `offset` and as many as its `count`, of the `len` rows of
/// R.
fn window(query: &Query, args: &Args, len: usize) -> std::ops::Range<usize> {
    let value = |p: Option<&krummi::query::ParamRef>| {
        p.and_then(|p| match args.get(p.index) {
            Some(ArgRef::Scalar(v)) => whole(v),
            _ => None,
        })
    };
    let (offset, count) = match &query.chain.output {
        Output::Rows {
            limit: Some(limit), ..
        } => (value(limit.offset.as_ref()), value(limit.count.as_ref())),
        _ => (None, None),
    };
    let start = usize::try_from(offset.unwrap_or(0))
        .unwrap_or(usize::MAX)
        .min(len);
    let end = match count {
        Some(count) => start.saturating_add(usize::try_from(count).unwrap_or(usize::MAX)),
        None => len,
    };
    start..end.min(len)
}

/// A non-negative integer value.
fn whole(value: &Value<'_>) -> Option<u64> {
    match *value {
        Value::U8(v) => Some(u64::from(v)),
        Value::U16(v) => Some(u64::from(v)),
        Value::U32(v) => Some(u64::from(v)),
        Value::U64(v) => Some(v),
        Value::I8(v) => u64::try_from(v).ok(),
        Value::I16(v) => u64::try_from(v).ok(),
        Value::I32(v) => u64::try_from(v).ok(),
        Value::I64(v) => u64::try_from(v).ok(),
        _ => None,
    }
}

/// How the rows are compared (CS7): the values of a row by their written forms and whether they are nulls of the
/// column, `min` and `max` of text by their folded form, and R's sort keys as `sort` compares them.
struct Keys {
    /// For each column of the result, whether it is a `min` or a `max`, compared by its folded form.
    folded: Vec<bool>,
    /// The positions of the sort keys among R's columns.
    sort: Vec<usize>,
    width: usize,
}

/// The position among `columns` of the one `key` sorts by: the same column, or the same extraction.
fn key_position(columns: &[Projected], key: &SortKey) -> Option<usize> {
    columns.iter().position(|p| match &p.alias {
        Some(_) => key.col.is_extraction() && p.col.same(&key.col),
        None => !key.col.is_extraction() && p.col.col.name == key.col.col.name,
    })
}

/// The name of the column the reference plan adds for its sort key `i`, an extraction that the query does not project.
/// It only labels R's column: a result column of the query may have the same name, since any name of 1 to 1,024 bytes
/// is valid, and the comparison finds the key by its position ([`Shape::sort`]). The leading NUL only makes a clash
/// unlikely in R's own output; it guarantees nothing.
fn sort_key_name(i: usize) -> String {
    format!("\0sort key {i}")
}

impl Keys {
    fn of(query: &Query, shape: &Shape) -> Keys {
        let folded = match &query.chain.output {
            Output::Aggregate(aggregates) => (aggregates.iter())
                .map(|a| matches!(a.func, AggregateFn::Min | AggregateFn::Max))
                .collect(),
            Output::Rows { .. } => Vec::new(),
        };
        Keys {
            folded,
            sort: shape.sort.clone(),
            width: shape.width,
        }
    }

    /// The bytes of the values of `row`, of a result with `columns`, that [`keep`](Self::keep) reads, by their lengths
    /// alone: what a run admits before it builds anything from them (CS8).
    fn admitted(&self, row: &Row<'_, '_>, columns: &[ResultColumn], role: Role) -> u64 {
        // Measured without copying: `Row::value` copies a `ci` or `ci_ai` text of an index entry.
        let length = |at: usize| row.value_len(at).expect("a value per column") as u64;
        let all = || (0..columns.len()).map(length).sum::<u64>();
        let reads = match role {
            // Its equality key over its first `width` columns, and its sort keys.
            Role::Reference => {
                let width = self.width.min(columns.len());
                (0..width)
                    .chain(self.sort.iter().copied())
                    .map(length)
                    .sum()
            }
            // Its equality key and its written form, each over every column.
            _ => all().saturating_mul(2),
        };
        (size_of::<Kept>() as u64).saturating_add(reads)
    }

    /// What a run keeps of `row`, of a result with `columns`: its equality key over the result's columns and, for R,
    /// its sort keys, or for Q and C, its written form.
    fn keep(&self, row: &Row<'_, '_>, columns: &[ResultColumn], role: Role) -> Kept {
        let reference = role == Role::Reference;
        let width = if reference { self.width } else { columns.len() };
        let mut key = Vec::new();
        for (at, column) in columns.iter().enumerate().take(width) {
            let value = row.value(at).expect("a value per column");
            let text = match self.folded.get(at) {
                Some(true) => Text::Folded,
                _ => Text::Written,
            };
            push_key(&mut key, &value, column, text);
        }
        let mut group = Vec::new();
        if reference {
            // Sort keys compare as `sort` compares them: a text by its collation (CU8, CU10).
            for &at in &self.sort {
                let value = row.value(at).expect("a value per column");
                push_key(&mut group, &value, &columns[at], Text::Folded);
            }
        }
        let written = (!reference).then(|| row_text(row, columns));
        Kept {
            key,
            group,
            written,
        }
    }
}

/// How a text value of a column goes into a key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    /// By its written form, as every other value.
    Written,
    /// By its form folded with its column's collation.
    Folded,
}

/// Adds `value`, of `column`, to `key`: a null of the column apart from every other value, which goes by its written
/// form (PE17), a text as `form` says.
fn push_key(key: &mut Vec<u8>, value: &Value<'_>, column: &ResultColumn, form: Text) {
    let text = match (value, column.collation) {
        (Value::Null, _) => {
            key.push(0);
            return;
        }
        (Value::String(s), Some(collation)) if form == Text::Folded => {
            fold(collation, s).into_owned()
        }
        _ => values::write_typed(value, &column.ty),
    };
    key.push(1);
    key.extend_from_slice(&(text.len() as u64).to_le_bytes());
    key.extend_from_slice(text.as_bytes());
}

/// What a run keeps of a row.
struct Kept {
    key: Vec<u8>,
    group: Vec<u8>,
    written: Option<String>,
}

impl Kept {
    /// The bytes it holds, for the comparison's memory budget.
    fn bytes(&self) -> u64 {
        let written = self.written.as_ref().map_or(0, String::len);
        (size_of::<Kept>() + self.key.len() + self.group.len() + written) as u64
    }
}

/// The comparison's memory budget, the reference's `memory_bytes`, which the three results count in together.
struct Budget {
    limit: u64,
    used: u64,
}

impl Budget {
    /// Gives back `bytes` that [`take`](Self::take) counted.
    fn give(&mut self, bytes: u64) {
        self.used = self.used.saturating_sub(bytes);
    }

    fn take(&mut self, bytes: u64) -> Result<()> {
        self.used = self.used.saturating_add(bytes);
        if self.used <= self.limit {
            return Ok(());
        }
        Err(QueryError::new(
            ErrorKind::LimitExceeded,
            format!(
                "the results of the comparison used up the reference's budget memory_bytes of {}",
                self.limit
            ),
        )
        .expected(Detail::text(self.limit.to_string()))
        .found(Detail::text("memory_bytes"))
        .into())
    }
}

/// The work of an execution (PE16): as in `execution` of an explanation, until it ended or failed.
#[derive(Debug, Default, Clone, Copy)]
struct Work {
    rows_examined: u64,
    pages: u64,
    duration_us: u64,
}

impl Work {
    fn write(&self, out: &mut String) {
        out.push_str(&format!(
            "{{\"rows_examined\":\"{}\",\"pages\":\"{}\",\"duration_us\":\"{}\"}}",
            self.rows_examined, self.pages, self.duration_us
        ));
    }
}

/// A result read whole: its columns and what was kept of its rows.
struct Ran {
    columns: Vec<ResultColumn>,
    rows: Vec<Kept>,
}

/// Executes `statement` with `args` and `options` in the role `role`, reading every row into what `keys` keeps of it:
/// its work and its result or the failure of the execution. A result past the comparison's `budget` fails the call.
fn run(
    tx: &dyn QueryTx,
    statement: &Statement,
    args: &Args,
    options: &ExecuteOptions,
    (role, keys): (Role, &Keys),
    budget: &mut Budget,
) -> Result<(Work, Result<Ran>)> {
    let pages = krummi::query::thread_pages_read();
    let started = Instant::now();
    let work = |examined| Work {
        rows_examined: examined,
        pages: krummi::query::thread_pages_read().wrapping_sub(pages),
        duration_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
    };
    let mut cursor = match statement.execute_as(tx, args, options, Origin::Compare(role)) {
        Ok(cursor) => cursor,
        Err(error) => return Ok((work(0), Err(error))),
    };
    let columns = cursor.columns().to_vec();
    let mut rows = Vec::new();
    let read = loop {
        match cursor.next() {
            Ok(Some(row)) => {
                // The row's values are admitted by their lengths before they are copied or written (CS8); then what
                // was kept counts in their place.
                let admitted = keys.admitted(&row, &columns, role);
                budget.take(admitted)?;
                let kept = keys.keep(&row, &columns, role);
                budget.give(admitted);
                budget.take(kept.bytes())?;
                rows.push(kept);
            }
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    let work = Work {
        pages: cursor.pages_read(),
        ..work(cursor.rows_examined())
    };
    Ok((work, read.map(|()| Ran { columns, rows })))
}

/// R and its window: what Q and C are compared with.
struct Reference<'r> {
    ran: &'r Ran,
    width: usize,
    window: std::ops::Range<usize>,
}

/// The first difference of a result from R (PE16).
enum Difference {
    Columns,
    Count { expected: u64, found: u64 },
    Order(u64),
    Row(String),
    Error(Error),
}

impl Difference {
    fn write(&self, out: &mut String) {
        match self {
            Difference::Columns => out.push_str("{\"kind\":\"columns\"}"),
            Difference::Count { expected, found } => out.push_str(&format!(
                "{{\"kind\":\"count\",\"expected\":\"{expected}\",\"found\":\"{found}\"}}"
            )),
            Difference::Order(position) => out.push_str(&format!(
                "{{\"kind\":\"order\",\"position\":\"{position}\"}}"
            )),
            Difference::Row(row) => out.push_str(&format!("{{\"kind\":\"row\",\"row\":{row}}}")),
            Difference::Error(error) => out.push_str(&format!(
                "{{\"kind\":\"error\",\"error\":{}}}",
                crate::error_object(error)
            )),
        }
    }
}

/// An upper bound of the bytes the walk of [`Reference::difference`] holds for `rows` rows of R: a group number per
/// row and, in each of its two maps made with room for `rows` entries, at most `3 * rows + 16` slots of an entry and a
/// control byte (a map keeps a power of two of slots, at most 7/8 full, and a group of control bytes more).
fn walk_bytes(rows: usize) -> u64 {
    let slots = 3 * rows as u64 + 16;
    let slot = |entry: usize| slots * (entry as u64 + 1);
    rows as u64 * size_of::<usize>() as u64
        + slot(size_of::<((usize, &[u8]), u64)>())
        + slot(size_of::<(&[u8], u64)>())
}

impl Reference<'_> {
    /// The first difference of `found` from R, in this order: its columns, its number of rows, then, in one walk, a
    /// row out of order or a row R does not have (CS7, PE16). The walk splits R's rows in groups with the same sort keys
    /// and goes through the positions of the result from 0: each takes, among the rows not yet taken of the group of
    /// R's window row at that position, one equal to its own, so each row of R is taken once. The first position that
    /// cannot is `order` when its row is still among R's untaken rows, in another group, and `row` otherwise.
    ///
    /// The walk's own structures count in the comparison's `budget` while it runs (see [`walk_bytes`]).
    fn difference(&self, found: &Ran, budget: &mut Budget) -> Result<Option<Difference>> {
        let columns = &self.ran.columns[..self.width];
        if found.columns != columns {
            return Ok(Some(Difference::Columns));
        }
        let expected = self.window.len();
        if found.rows.len() != expected {
            return Ok(Some(Difference::Count {
                expected: expected as u64,
                found: found.rows.len() as u64,
            }));
        }
        let held = walk_bytes(self.ran.rows.len());
        budget.take(held)?;
        let difference = self.walk(found);
        budget.give(held);
        Ok(difference)
    }

    /// The walk of [`difference`](Self::difference) over every row of R, not only those of its window.
    fn walk(&self, found: &Ran) -> Option<Difference> {
        let rows = self.ran.rows.len();
        let mut groups = Vec::with_capacity(rows);
        let mut untaken: HashMap<(usize, &[u8]), u64> = HashMap::with_capacity(rows);
        let mut total: HashMap<&[u8], u64> = HashMap::with_capacity(rows);
        for (at, row) in self.ran.rows.iter().enumerate() {
            let group = match groups.last() {
                Some(&last) if self.ran.rows[at - 1].group == row.group => last,
                Some(&last) => last + 1,
                None => 0,
            };
            groups.push(group);
            *untaken.entry((group, row.key.as_slice())).or_default() += 1;
            *total.entry(row.key.as_slice()).or_default() += 1;
        }
        for (position, (row, r_at)) in found.rows.iter().zip(self.window.clone()).enumerate() {
            let key = row.key.as_slice();
            match untaken.get_mut(&(groups[r_at], key)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    *total.get_mut(key).expect("counted with its group") -= 1;
                }
                _ if total.get(key).is_some_and(|n| *n > 0) => {
                    return Some(Difference::Order(position as u64));
                }
                _ => {
                    let written = row
                        .written
                        .clone()
                        .expect("Q and C keep their rows written");
                    return Some(Difference::Row(written));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use krummi::query::{Place, PrepareLimits, Query, QueryLimits};
    use krummi::table::value::ColumnType;
    use krummi::{Column, Schema, Store, StoreOptions, TableMode};

    use super::{Budget, Difference, Kept, Ran, Reference, Shape, walk_bytes};
    use crate::read::{parse, places};

    fn query(text: &str) -> Query {
        let budgets = QueryLimits::default()
            .document(&PrepareLimits::default())
            .unwrap();
        crate::read_query(&parse(text.as_bytes(), &budgets).unwrap(), &budgets).unwrap()
    }

    /// Every place of R that a failure may name maps to a place of the query: an operator of R to the node of the query
    /// it stands for (the scan's members to the scan), the expressions, keys and columns R took from the query to
    /// themselves. Only `refs`, which R pins from the catalog the transaction sees, has places of its own.
    #[test]
    fn every_place_of_the_reference_plan_maps_to_the_query() {
        let store = Store::open_temporary(&StoreOptions::default()).unwrap();
        let mut write = store.write().unwrap();
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("n", ColumnType::I32),
                Column::new("name", ColumnType::String),
            ],
            &["id"],
        );
        write
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        write.commit().unwrap();
        let read = store.read().unwrap();
        for text in [
            r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"u64"}],"root":{"op":"project","columns":["name"],"input":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"n"}],"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}}}"#,
            r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"min","col":"name","as":"low"}],"input":{"op":"scan"}}}"#,
            r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
        ] {
            let mut query = query(text);
            let shape = Shape::of(&read, &query).unwrap();
            let mut own = Vec::new();
            places::query(&mut query, &mut |at: &mut Place| own.push(at.path.clone()));
            let mut plan = shape.plan.clone();
            let mut unmapped = Vec::new();
            places::plan(&mut plan, &mut |at: &mut Place| {
                let path = &*at.path;
                let mapped =
                    shape.paths.iter().any(|(r, _)| r == path) || own.iter().any(|p| **p == *path);
                if !mapped {
                    unmapped.push(path.to_owned());
                }
            });
            let pinned = shape.plan.refs[0].columns.len() + shape.plan.refs[0].indexes.len();
            let refs: Vec<String> = std::iter::once("/refs/0".to_owned())
                .chain(std::iter::repeat_n(String::new(), pinned))
                .collect();
            assert_eq!(unmapped, refs, "{text}");
        }
    }

    fn ran(keys: &[&str]) -> Ran {
        Ran {
            columns: Vec::new(),
            rows: (keys.iter())
                .map(|k| Kept {
                    key: k.as_bytes().to_vec(),
                    group: Vec::new(),
                    written: Some((*k).to_owned()),
                })
                .collect(),
        }
    }

    /// The walk's structures count in the comparison's memory budget while it runs, and are given back after it.
    #[test]
    fn the_walk_counts_in_the_memory_budget_while_it_runs() {
        let r = ran(&["a", "b", "c"]);
        let found = ran(&["c", "b", "a"]);
        let reference = Reference {
            ran: &r,
            width: 0,
            window: 0..3,
        };
        let used = 1_000;
        let needed = used + walk_bytes(3);
        let mut budget = Budget {
            limit: needed - 1,
            used,
        };
        let error = reference.difference(&found, &mut budget).err().unwrap();
        assert_eq!(error.kind(), krummi::ErrorKind::LimitExceeded);
        let mut budget = Budget {
            limit: needed,
            used,
        };
        assert!(reference.difference(&found, &mut budget).unwrap().is_none());
        assert_eq!(budget.used, used);
        // A difference found before the walk holds nothing.
        let mut budget = Budget { limit: used, used };
        assert!(matches!(
            reference.difference(&ran(&["a"]), &mut budget),
            Ok(Some(Difference::Count { .. }))
        ));
    }
}
