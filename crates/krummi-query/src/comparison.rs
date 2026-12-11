//! The comparison of a candidate statement with a reference query (PE16 of the plans and explain PRD) and its
//! `comparison` document. Krummi executes three times, in this order: the reference query with the reference plan (a
//! whole `table_scan`, `filter`, `sort` without a limit and `project` or `aggregate`), which gives R; the reference
//! query with the plan Krummi chooses, which gives Q; and the candidate, which gives C. Q must be admissible against R
//! (CS7), else the verdict is an engine defect; then C is admissible or not.
//!
//! A reference with a `nearest` (VQ15 of the vectors in queries PRD) has as its reference plan the rows that pass (its
//! filter met and a distance that is not null) sorted by their exact distance, as `sort` compares it (the square in
//! `l2`), and then by the primary key: the order of VQ5, without ties. Without the permission of the approximate path,
//! Q and C are its first `k` rows by CS7; with it, they are judged with the required result of VQ6 by their visible
//! values ([`Reference::pairing`]).

use std::cell::Cell;
use std::collections::HashMap;
use std::mem::size_of;
use std::time::Instant;

use std::cell::RefCell;
use std::rc::Rc;

use krummi::query::{
    Aggregate, AggregateFn, ArgRef, Args, ColumnRef, Expr, NameRef, Nearest, Op, Operand, Operator,
    Origin, Output, Pinned, Place, Plan, PrepareLimits, Projected, Query, QueryTx, Range,
    ResultColumn, Role, Row, Scan, ScanDir, SortKey, Statement, TableRef,
};
use krummi::table::collation::fold;
use krummi::table::value::Value;
use krummi::table::{Nulls, VectorMetric};
use krummi::{Detail, DocumentCode, Error, ErrorKind, QueryError, Result};

use crate::bounded::{comparison_version, values_text};
use crate::json::Json;
use crate::version::{self, Kind};
use crate::{ExecuteOptions, Prepared, read, values};

/// What the test hook of [`with_altered_candidate`] does to C's rows.
type Alteration = Rc<dyn Fn(&mut Vec<Vec<Value<'static>>>)>;

thread_local! {
    /// Whether the test hook alters Q on this thread.
    static ALTERED: Cell<bool> = const { Cell::new(false) };
    /// What the test hook does to C's rows on this thread.
    static CANDIDATE: RefCell<Option<Alteration>> = const { RefCell::new(None) };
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

/// A test hook, not part of the interface (AC-VQ13 of the vectors in queries PRD): runs `f` with every comparison on
/// this thread passing C's rows, read whole with the values of its columns, through `alter` before comparing them, so
/// that a test can remove a row, add one, change a value, repeat a row or swap two. The rows `alter` gives must have
/// C's columns.
#[doc(hidden)]
pub fn with_altered_candidate<R>(
    alter: impl Fn(&mut Vec<Vec<Value<'static>>>) + 'static,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<Alteration>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            CANDIDATE.with(|c| c.replace(previous));
        }
    }
    let _restore = Restore(CANDIDATE.with(|c| c.replace(Some(Rc::new(alter)))));
    f()
}

/// Compares, in the snapshot of `tx`, the candidate `candidate`, an `execution/1` or `execution/1.1` document of a
/// query or a plan, with the reference `reference`, an execution document of a query, each with its values and its
/// limits, and writes the `comparison` document (PE16): `verdict`, `engine_defect` when Q is not admissible against
/// R, else `not_admissible` or `admissible` for C; `difference`, the first difference of Q or C, missing when C is
/// admissible; and the work of C and of Q in `candidate` and `reference`. It is `comparison/1.1` when Q or C has an
/// `i8` vector column, whose values it writes with their scale, and `comparison/1` otherwise (VQ14). `options` gives the batch size and the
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
        return Err(plan_reference(&version::written(
            Kind::Plan,
            version::FIRST,
        )));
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
        by_visible_values: shape.by_visible_values,
    };
    let defect = reference.difference(&q_ran, &mut budget)?;
    let mut c_columns = None;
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
                Ok(ran) => {
                    let difference = reference.difference(&ran, &mut budget)?;
                    c_columns = Some(ran.columns);
                    (work, difference)
                }
                Err(e) => (work, Some(candidate_error(e)?)),
            }
        }
    };
    let (verdict, difference) = match (defect, c_difference) {
        (Some(d), _) => ("engine_defect", Some(d)),
        (None, Some(d)) => ("not_admissible", Some(d)),
        (None, None) => ("admissible", None),
    };
    let results = std::iter::once(q_ran.columns.as_slice()).chain(c_columns.as_deref());
    let mut out = format!(
        "{{\"krummi\":\"{}\",\"verdict\":\"{verdict}\"",
        comparison_version(results)
    );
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
    /// their names, which a result column of the query may share. For a `nearest`, those of its distance and of the
    /// primary key's columns.
    sort: Vec<usize>,
    /// Whether the query has a `nearest` with the permission of the approximate path, whose results are judged with
    /// the required result of VQ6 ([`Reference::pairing`]).
    by_visible_values: bool,
}

impl Shape {
    /// The reference plan of `query` in `tx` (PE16): a whole `table_scan` of every column, the query's `filter`, its
    /// `sort` without a limit, and its `project`, with the sort keys it does not project after its columns, or its
    /// `aggregate`. A `nearest` (VQ15) stands as a `sort` by its distance and then by the primary key, over the rows that
    /// pass: its `filter` with the condition that the distance is not null.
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
            Output::Rows {
                sort,
                project,
                nearest,
                ..
            } => {
                let ordered = match nearest {
                    Some(n) => Some((nearest_keys(n, &schema), nodes.nearest.clone())),
                    None => sort.clone().map(|keys| (keys, nodes.sort.clone())),
                };
                let keys = ordered
                    .as_ref()
                    .map_or(&[][..], |(keys, _)| keys.as_slice());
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
                let extracted = keys.iter().any(|k| k.col.is_computed());
                if project.is_some() || extracted {
                    let mut columns = project.clone().unwrap_or_else(every);
                    width = columns.len();
                    for (i, key) in keys.iter().enumerate() {
                        // An `l2` key sorts by the square of the distance, which R adds as a column of its own rather
                        // than reuse the projected distance: two rows whose distances only round to the same `f64` do
                        // not tie (VQ4).
                        let squared = squared(&key.col);
                        let found = match squared {
                            Some(_) => None,
                            None => key_position(&columns, key),
                        };
                        let at = found.unwrap_or_else(|| {
                            columns.push(match (squared, key.col.is_computed()) {
                                (Some(col), _) => Projected {
                                    col,
                                    alias: Some((sort_key_name(i), key.col.col.at.clone())),
                                },
                                (None, true) => Projected {
                                    col: key.col.clone(),
                                    alias: Some((sort_key_name(i), key.col.col.at.clone())),
                                },
                                (None, false) => Projected::column(key.col.col.clone()),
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
                if let Some((keys, node)) = ordered {
                    let op = Op::Sort {
                        keys,
                        input: pending(),
                    };
                    layers.push((op, node));
                }
            }
        }
        // Without a filter, the one that keeps the rows with a distance stands for the `nearest`.
        if let Some(predicate) = &passing(query) {
            let node = nodes.filter.clone().or_else(|| nodes.nearest.clone());
            layers.push((filter_op(predicate), node));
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
                ranges: vec![Range::whole(scan_place())],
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
            multi_entry: false,
        };
        let by_visible_values = matches!(
            &query.chain.output,
            Output::Rows { nearest: Some(n), .. } if n.approximate
        );
        Ok(Shape {
            plan,
            paths,
            width,
            sort: sort_at,
            by_visible_values,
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

/// The sort keys that stand for `nearest` in the reference plan (VQ5): its distance, ascending, as `sort` compares it
/// (the square in `l2`, VQ4), then the columns of the primary key of `schema`, ascending, which break its ties. Each is
/// at the `nearest`'s column, so that a failure names a place of the query.
fn nearest_keys(nearest: &Nearest, schema: &krummi::table::TableSchema) -> Vec<SortKey> {
    let at = &nearest.col.col.at;
    let distance = SortKey {
        col: nearest.col.clone(),
        desc: false,
        nulls: Nulls::Last,
    };
    let names = schema.primary_key();
    let primary = names.iter().map(|name| SortKey {
        col: Operand::column(ColumnRef {
            name: (*name).to_owned(),
            at: at.clone(),
        }),
        desc: false,
        nulls: Nulls::First,
    });
    std::iter::once(distance).chain(primary).collect()
}

/// The predicate of the rows that pass the query: its filter's and, with a `nearest`, the condition that its distance
/// is not null (VQ5: a row without a distance is never a neighbour), at the `nearest`'s column; `None` when every row
/// passes.
fn passing(query: &Query) -> Option<Expr> {
    let filter = query.chain.filter.as_ref().map(|f| f.predicate.clone());
    let Output::Rows {
        nearest: Some(nearest),
        ..
    } = &query.chain.output
    else {
        return filter;
    };
    let at = &nearest.col.col.at;
    let distance = Expr::Not {
        arg: Box::new(Expr::IsNull {
            col: nearest.col.clone(),
            at: at.clone(),
        }),
        at: at.clone(),
    };
    Some(match filter {
        Some(predicate) => Expr::And {
            at: predicate.at().clone(),
            args: vec![predicate, distance],
        },
        None => distance,
    })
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

/// The window of R the result is: the rows from the query's `offset` and as many as its `count`, or the first `k` of a
/// `nearest`, of the `len` rows of R.
fn window(query: &Query, args: &Args, len: usize) -> std::ops::Range<usize> {
    let value = |p: Option<&krummi::query::ParamRef>| {
        p.and_then(|p| match args.get(p.index) {
            Some(ArgRef::Scalar(v)) => whole(v),
            _ => None,
        })
    };
    let (offset, count) = match &query.chain.output {
        Output::Rows {
            nearest: Some(nearest),
            ..
        } => (None, value(Some(&nearest.k))),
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

/// The position among `columns` of the one `key` sorts by: the same column, or the same extraction or distance.
fn key_position(columns: &[Projected], key: &SortKey) -> Option<usize> {
    columns.iter().position(|p| match &p.alias {
        Some(_) => key.col.is_computed() && p.col.same(&key.col),
        None => !key.col.is_computed() && p.col.col.name == key.col.col.name,
    })
}

/// The operand of the key an `l2` distance `operand` sorts by, the square of the distance (VQ4); `None` for any other
/// operand, whose value is the key it sorts by.
fn squared(operand: &Operand) -> Option<Operand> {
    let d = operand.distance.as_ref()?;
    if d.metric != VectorMetric::L2 {
        return None;
    }
    let mut squared = operand.clone();
    if let Some(d) = &mut squared.distance {
        d.key = true;
    }
    Some(squared)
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

    /// What a run keeps of a row of a result with `columns`, whose value at each position `value` gives: its equality
    /// key over the result's columns and, for R, its sort keys, or for Q and C, its written form.
    fn keep<'v>(
        &self,
        value: impl Fn(usize) -> Value<'v>,
        columns: &[ResultColumn],
        role: Role,
    ) -> Kept {
        let reference = role == Role::Reference;
        let width = if reference { self.width } else { columns.len() };
        let mut key = Vec::new();
        for (at, column) in columns.iter().enumerate().take(width) {
            let value = value(at);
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
                push_key(&mut group, &value(at), &columns[at], Text::Folded);
            }
        }
        let written = (!reference).then(|| values_text(&value, columns));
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
    let alter = match role {
        Role::Candidate => CANDIDATE.with(|c| c.borrow().clone()),
        _ => None,
    };
    let mut rows = Vec::new();
    let mut whole = Vec::new();
    // The bytes admitted for the rows of `whole`, the test hook's copies, which count until they are kept.
    let mut whole_bytes = 0;
    let read = loop {
        match cursor.next() {
            Ok(Some(row)) => {
                // The row's values are admitted by their lengths before they are copied or written (CS8); then what
                // was kept counts in their place.
                let admitted = keys.admitted(&row, &columns, role);
                budget.take(admitted)?;
                if alter.is_some() {
                    // The test hook's copy of the row counts in the budget until its rows are kept, below.
                    let value = |at| row.value(at).expect("a value per column").into_owned();
                    whole.push((0..columns.len()).map(value).collect::<Vec<_>>());
                    whole_bytes += admitted;
                    continue;
                }
                let kept = keys.keep(
                    |at| row.value(at).expect("a value per column"),
                    &columns,
                    role,
                );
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
    // What is kept counts in the place of the copies, as for the rows kept as they are read: each altered row gives back
    // what its copy counts, as its row would have been admitted, before what is kept of it counts, so that the budget
    // never counts the rows kept and all the copies at once. The hook may add rows, which give back nothing past the
    // copies that were counted.
    let mut counted = whole_bytes;
    if let Some(alter) = alter
        && read.is_ok()
    {
        alter(&mut whole);
        for values in std::mem::take(&mut whole) {
            let kept = keys.keep(|at| values[at].reborrow(), &columns, role);
            let back = copy_bytes(&values).min(counted);
            drop(values);
            counted -= back;
            budget.give(back);
            budget.take(kept.bytes())?;
            rows.push(kept);
        }
    }
    drop(whole);
    budget.give(counted);
    Ok((work, read.map(|()| Ran { columns, rows })))
}

/// What the test hook's copy of a row of a candidate's result with the values `values` counts: what
/// [`Keys::admitted`] admits for that row, measured on its values.
fn copy_bytes(values: &[Value<'_>]) -> u64 {
    let length = |value: &Value<'_>| match value {
        Value::String(s) => s.len(),
        Value::Bytes(b) | Value::Vector(b) => b.len(),
        Value::Json(j) => j.as_bytes().len(),
        _ => 0,
    } as u64;
    let lengths: u64 = values.iter().map(length).sum();
    (size_of::<Kept>() as u64).saturating_add(lengths.saturating_mul(2))
}

/// R and its window: what Q and C are compared with.
struct Reference<'r> {
    ran: &'r Ran,
    width: usize,
    window: std::ops::Range<usize>,
    /// Whether they are judged with the required result of VQ6 ([`Reference::pairing`]) rather than by CS7.
    by_visible_values: bool,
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

/// An upper bound of the bytes the walk of [`Reference::pairing`] holds for `rows` rows of R: a position per row.
fn pairing_bytes(rows: usize) -> u64 {
    rows as u64 * size_of::<usize>() as u64
}

impl Reference<'_> {
    /// The first difference of `found` from R, in this order: its columns, its number of rows, then, in one walk, a
    /// row out of order or a row R does not have (CS7, PE16). The walk splits R's rows in groups with the same sort keys
    /// and goes through the positions of the result from 0: each takes, among the rows not yet taken of the group of
    /// R's window row at that position, one equal to its own, so each row of R is taken once. The first position that
    /// cannot is `order` when its row is still among R's untaken rows, in another group, and `row` otherwise. With
    /// `by_visible_values`, the walk is [`pairing`](Self::pairing), that of VQ15.
    ///
    /// The walk's own structures count in the comparison's `budget` while it runs (see [`walk_bytes`] and
    /// [`pairing_bytes`]).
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
        if self.by_visible_values {
            let held = pairing_bytes(self.ran.rows.len());
            budget.take(held)?;
            let difference = self.pairing(found);
            budget.give(held);
            return difference;
        }
        let held = walk_bytes(self.ran.rows.len());
        budget.take(held)?;
        let difference = self.walk(found);
        budget.give(held);
        Ok(difference)
    }

    /// The walk of VQ15 over the result `found`, which has as many rows as the window, `min(k, rows that pass)`: R's
    /// rows are the rows that pass in the order of VQ5, and `found` is admissible when a selection of that many
    /// distinct ones, in that order, projects one by one to its rows. Going through its rows from position 0, each
    /// pairs with the first of R's rows, after the one paired before, whose visible values are equal to its own; the
    /// first position without one gives `order` when its row is the projection of some row that passes, and `row`
    /// otherwise. Pairing the first such row leaves the most rows for the later positions, so the walk finds a selection
    /// whenever there is one.
    ///
    /// R's rows are ranked by their visible values, then by their position, so that each pairing is a binary search.
    fn pairing(&self, found: &Ran) -> Result<Option<Difference>> {
        let rows = &self.ran.rows;
        let mut ranked = Vec::new();
        ranked
            .try_reserve_exact(rows.len())
            .map_err(|_| Error::OutOfMemory {
                requested: pairing_bytes(rows.len()),
            })?;
        ranked.extend(0..rows.len());
        ranked.sort_unstable_by(|&a, &b| rows[a].key.cmp(&rows[b].key).then(a.cmp(&b)));
        // The first of R's rows, at `from` or after it, whose visible values are `key`.
        let first = |key: &[u8], from: usize| {
            let at = ranked.partition_point(|&r| (rows[r].key.as_slice(), r) < (key, from));
            (ranked.get(at)).filter(|&&r| rows[r].key == key).copied()
        };
        let mut from = 0;
        for (position, row) in found.rows.iter().enumerate() {
            let key = row.key.as_slice();
            match first(key, from) {
                Some(paired) => from = paired + 1,
                None if first(key, 0).is_some() => {
                    return Ok(Some(Difference::Order(position as u64)));
                }
                None => {
                    let written = row.written.clone();
                    return Ok(Some(Difference::Row(
                        written.expect("Q and C keep their rows written"),
                    )));
                }
            }
        }
        Ok(None)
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
    use krummi::table::value::{ColumnType, VectorElement, VectorType};
    use krummi::{Column, Schema, Store, StoreOptions, TableMode};

    use super::{
        Budget, Difference, Kept, Keys, Ran, Reference, Role, Shape, pairing_bytes, walk_bytes,
    };
    use crate::ExecuteOptions;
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
                Column::new(
                    "v",
                    ColumnType::Vector(VectorType {
                        element: VectorElement::F32,
                        dimension: 2,
                        cosine: false,
                    }),
                ),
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
            r#"{"krummi":"query/1.2","table":"t","params":[{"type":"i32"},{"type":"vector","element":"f32","dim":2},{"type":"u64"}],"root":{"op":"project","columns":["name"],"input":{"op":"nearest","col":"v","distance":{"metric":"l2","to":{"param":1}},"k":{"param":2},"approximate":true,"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}}"#,
            r#"{"krummi":"query/1.2","table":"t","params":[{"type":"vector","element":"f32","dim":2},{"type":"u64"}],"root":{"op":"project","columns":["id",{"col":"v","distance":{"metric":"l2","to":{"param":0}},"as":"d"}],"input":{"op":"nearest","col":"v","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"input":{"op":"scan"}}}}"#,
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

    /// A candidate read through the test hook counts in the comparison's budget what it keeps, as one read without it
    /// does: the hook's copies of its rows count only until they are kept, also when the hook changes no row.
    #[test]
    fn the_rows_of_an_altered_candidate_count_once_in_the_budget() {
        let store = Store::open_temporary(&StoreOptions::default()).unwrap();
        let mut write = store.write().unwrap();
        let schema = Schema::new(
            vec![
                Column::new("id", ColumnType::I64).not_null(),
                Column::new("name", ColumnType::String),
            ],
            &["id"],
        );
        let t = write
            .open_table_with("t", TableMode::CreateNew(&schema))
            .unwrap();
        for id in 0..50 {
            let name = krummi::table::value::Value::String(format!("name {id}").into());
            write
                .insert_row(
                    &t,
                    &[("id", krummi::table::value::Value::I64(id)), ("name", name)],
                )
                .unwrap();
        }
        write.commit().unwrap();
        let read = store.read().unwrap();
        let text = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
        let query = query(text);
        let shape = Shape::of(&read, &query).unwrap();
        let keys = Keys::of(&query, &shape);
        let statement = crate::prepare(&read, text).unwrap();
        let args = statement.args();
        let within = |limit: u64| {
            let mut budget = Budget { limit, used: 0 };
            let role = (Role::Candidate, &keys);
            let (_, ran) = super::run(
                &read,
                &statement,
                &args,
                &ExecuteOptions::default(),
                role,
                &mut budget,
            )?;
            Ok::<_, krummi::Error>((budget.used, ran.unwrap().rows.len()))
        };
        let used = || within(u64::MAX).unwrap();
        let plain = used();
        assert_eq!(plain.1, 50);
        assert!(plain.0 > 0);
        assert_eq!(crate::with_altered_candidate(|_| {}, used), plain);
        // R3-peak-budget-altered-candidate of the T6 review: while the hook's rows are kept, each gives back what its
        // copy counted, so the budget never counts the rows kept and all the copies at once. The least budget of the
        // read without the hook is its peak; with the hook, which holds every copy, half the rows kept more is enough
        // (counting both, it needed about twice the rows kept).
        let (mut low, mut high) = (0, 4 * plain.0);
        while low < high {
            let mid = low + (high - low) / 2;
            match within(mid) {
                Ok(_) => high = mid,
                Err(_) => low = mid + 1,
            }
        }
        let limit = low + plain.0 / 2;
        let altered = crate::with_altered_candidate(|_| {}, || within(limit));
        assert_eq!(altered.unwrap(), plain, "peak {low}, limit {limit}");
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
            by_visible_values: false,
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

    /// The walk of VQ15: each row of the result pairs with the first row of R, after the one paired before, with its
    /// visible values; a repeated or swapped row whose values another row of R also has pairs with that one; the first
    /// row without a pair is `order` when R has its values and `row` when it does not. The walk counts in the budget.
    #[test]
    fn the_walk_of_vq15_pairs_each_row_with_the_first_equal_one_after_the_last() {
        let r = ran(&["a", "b", "a", "c", "b"]);
        let difference = |found: &[&str]| {
            let reference = Reference {
                ran: &r,
                width: 0,
                window: 0..found.len(),
                by_visible_values: true,
            };
            let mut budget = Budget {
                limit: pairing_bytes(5),
                used: 0,
            };
            let difference = reference.difference(&ran(found), &mut budget).unwrap();
            assert_eq!(budget.used, 0);
            match difference {
                None => "admissible".to_owned(),
                Some(Difference::Order(at)) => format!("order {at}"),
                Some(Difference::Row(row)) => format!("row {row}"),
                Some(_) => "other".to_owned(),
            }
        };
        // R's first rows, a selection that skips some, a repetition and a swap of equal values.
        assert_eq!(difference(&["a", "b", "a"]), "admissible");
        assert_eq!(difference(&["b", "c", "b"]), "admissible");
        assert_eq!(difference(&["a", "a", "b"]), "admissible");
        assert_eq!(difference(&["b", "a", "b"]), "admissible");
        // A third `a` or a second `c` has no row left; a `c` before `a` leaves none after it.
        assert_eq!(difference(&["a", "a", "a"]), "order 2");
        assert_eq!(difference(&["c", "c", "a"]), "order 1");
        assert_eq!(difference(&["c", "a", "b"]), "order 1");
        assert_eq!(difference(&["a", "d", "b"]), "row d");
        // Past the budget, the walk fails before it starts.
        let reference = Reference {
            ran: &r,
            width: 0,
            window: 0..1,
            by_visible_values: true,
        };
        let mut budget = Budget {
            limit: pairing_bytes(5) - 1,
            used: 0,
        };
        let error = reference
            .difference(&ran(&["a"]), &mut budget)
            .err()
            .unwrap();
        assert_eq!(error.kind(), krummi::ErrorKind::LimitExceeded);
    }
}
