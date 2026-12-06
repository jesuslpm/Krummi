//! The estimates of an explanation (PE11, PE12 of the plans and explain PRD): for each operator of a bound plan, in
//! preorder, the rows it gives, how much to trust that, and what it costs with its inputs, in the units of the planner's
//! cost model ([`plan`](super::plan)).
//!
//! With values, a scan's intervals are estimated as the planner estimates its paths, from the statistics of 7.3; without
//! them, an equality on the whole primary key or on a unique index of one column gives at most one row, `is_null` the
//! fraction of nulls, any other equality the average frequency of its columns, and an interval or an `in` list the whole
//! table. An operator's confidence is the weakest of its own and its inputs'.

use crate::Result;
use crate::table::Condition;
use crate::table::TableSchema;
use crate::table::value::Value;

use super::access::TableAccess;
use super::bind_plan::{BoundEq, BoundNode, BoundOp, BoundPlan, BoundRange, BoundScan};
use super::compare::ColumnKind;
use super::exec::{Arg, Control, normalize_list};
use super::lower::{Interval, Slot, filter_slots, inputs, intervals};
use super::plan::{ENTRY, FETCH, LOOKUP, Planning, ROW, SORT, estimate_rows, max_points, ranges};

/// How much to trust an estimate (PE12), from the strongest to the weakest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    /// Exact by construction: the table's rows, an empty table or interval, the one row of an aggregate.
    Exact,
    /// From the statistics with the values; or, with values or without, `is_null` by its fraction of nulls and an
    /// equality on the whole primary key or a unique index of one column, at most one row.
    Estimated,
    /// Without values, from the average frequency of the columns of an equality.
    Average,
    /// Not estimated: the rows of the input, or the whole table.
    UpperBound,
}

impl Confidence {
    /// Its name in an explanation.
    pub fn name(self) -> &'static str {
        match self {
            Confidence::Exact => "exact",
            Confidence::Estimated => "estimated",
            Confidence::Average => "average",
            Confidence::UpperBound => "upper_bound",
        }
    }
}

/// The estimate of one operator.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeEstimate {
    pub path: Box<str>,
    pub rows: f64,
    pub confidence: Confidence,
    pub cost: f64,
}

/// What the estimates read: the table, the plan's values when it has them, and a planning without a budget.
struct Estimator<'a, 't> {
    plan: &'a BoundPlan,
    schema: &'a TableSchema,
    table: &'a dyn TableAccess<'t>,
    /// The values of the parameters, the lists among them; `None` without values.
    values: Option<&'a [Option<Arg>]>,
    /// The scalars of the parameters, as the ranges read them.
    scalars: Vec<Arg>,
    slots: Vec<Slot>,
    lists: Vec<Option<Vec<Value<'static>>>>,
    /// The comparison kinds of the table's columns.
    kinds: Vec<ColumnKind>,
    rows: f64,
    control: &'a Control,
    max_points: usize,
    out: Vec<NodeEstimate>,
}

/// The estimates of `plan`, bound to `schema`, over `table`, in preorder: with `values`, those of its parameters,
/// else without them. `control` notices a cancellation while an estimate waits for a sample.
pub(crate) fn estimate_plan<'t>(
    plan: &BoundPlan,
    schema: &TableSchema,
    table: &dyn TableAccess<'t>,
    values: Option<&[Option<Arg>]>,
    control: &Control,
) -> Result<Vec<NodeEstimate>> {
    let scalars = match values {
        Some(values) => (values.iter())
            .map(|v| match v {
                Some(Arg::Scalar(value)) => Arg::Scalar(value.clone()),
                _ => Arg::List(None),
            })
            .collect(),
        None => Vec::new(),
    };
    let slots = filter_slots(plan);
    let mut estimator = Estimator {
        plan,
        schema,
        table,
        values,
        scalars,
        lists: vec![None; slots.len()],
        slots,
        kinds: plan.columns.iter().map(|c| c.kind).collect(),
        rows: table.row_count()? as f64,
        control,
        max_points: max_points(control.budgets.in_list),
        out: Vec::new(),
    };
    estimator.op(&plan.root)?;
    Ok(estimator.out)
}

/// `rows * SORT * log2(rows)`: what sorting `rows` rows, or grouping them by key, costs.
fn sorting(rows: f64) -> f64 {
    rows * SORT * rows.max(2.0).log2()
}

impl Estimator<'_, '_> {
    /// Estimates `op` and its inputs, pushing them in preorder.
    fn op(&mut self, op: &BoundOp) -> Result<(f64, Confidence, f64)> {
        let at = self.out.len();
        self.out.push(NodeEstimate {
            path: op.path.clone(),
            rows: 0.0,
            confidence: Confidence::Exact,
            cost: 0.0,
        });
        let mut ins = Vec::new();
        for input in inputs(op) {
            ins.push(self.op(input)?);
        }
        let weakest = |own: Confidence| ins.iter().map(|i| i.1).fold(own, Confidence::max);
        let costs: f64 = ins.iter().map(|i| i.2).sum();
        let first = ins
            .first()
            .copied()
            .unwrap_or((0.0, Confidence::Exact, 0.0));
        let (rows, confidence, cost) = match &op.node {
            BoundNode::TableScan(scan) => self.scan(scan, None)?,
            BoundNode::IndexScan { index, scan, .. } => {
                let index = (self.schema.indexes().iter()).position(|i| &i.name == index);
                self.scan(scan, index)?
            }
            BoundNode::KeyLookup { .. } => (first.0, first.1, costs + first.0 * FETCH),
            BoundNode::Filter { .. } => (first.0, weakest(Confidence::UpperBound), costs),
            BoundNode::Project { .. } => first,
            BoundNode::Sort { .. } => (first.0, first.1, costs + sorting(first.0)),
            BoundNode::Limit { count, offset, .. } => {
                let (rows, own) = self.window(first.0, *count, *offset);
                (rows, weakest(own), costs)
            }
            BoundNode::TopK { k, offset, .. } => {
                let (rows, own) = self.window(first.0, Some(*k), *offset);
                (rows, weakest(own), costs + sorting(first.0))
            }
            BoundNode::Aggregate { .. } => (1.0, weakest(Confidence::Exact), costs),
            BoundNode::KeyUnion { .. } => {
                let rows = ins.iter().map(|i| i.0).sum::<f64>().min(self.rows);
                (rows, weakest(Confidence::UpperBound), costs + sorting(rows))
            }
            BoundNode::KeyIntersect { .. } => {
                let rows = ins.iter().map(|i| i.0).fold(f64::INFINITY, f64::min);
                let all = ins.iter().map(|i| i.0).sum::<f64>();
                (rows, weakest(Confidence::UpperBound), costs + sorting(all))
            }
        };
        self.out[at].rows = rows;
        self.out[at].confidence = confidence;
        self.out[at].cost = cost;
        Ok((rows, confidence, cost))
    }

    /// The rows of a `limit` or `top_k` window over `input` rows, and its own confidence: exact with the values of its
    /// `count` and `offset`, which bound the rows; without them, the rows of its input as an upper bound.
    fn window(&self, input: f64, count: Option<usize>, offset: Option<usize>) -> (f64, Confidence) {
        let Some(values) = self.values else {
            return (input, Confidence::UpperBound);
        };
        let value = |p: Option<usize>| match p.and_then(|p| values[p].as_ref()) {
            Some(Arg::Scalar(Value::U64(v))) => Some(*v as f64),
            _ => None,
        };
        let skipped = (input - value(offset).unwrap_or(0.0)).max(0.0);
        let rows = match value(count) {
            Some(count) => skipped.min(count),
            None => skipped,
        };
        (rows, Confidence::Exact)
    }

    /// The rows, confidence and cost of a scan over the primary key or the index at `index`: the sum of its intervals'.
    fn scan(&mut self, scan: &BoundScan, index: Option<usize>) -> Result<(f64, Confidence, f64)> {
        let covering = true;
        let first = self.slots.len();
        let found = intervals(
            scan,
            index,
            &self.plan.columns,
            self.schema,
            covering,
            &mut self.slots,
        );
        if let Some(values) = self.values {
            self.lists.resize(self.slots.len(), None);
            for slot in first..self.slots.len() {
                let Slot { param, kind } = &self.slots[slot];
                if let Some(Arg::List(Some(list))) = &values[*param] {
                    self.lists[slot] = Some(normalize_list(kind, list.clone()));
                }
            }
        }
        let per_row = if index.is_some() { ENTRY } else { ROW };
        let (mut rows, mut confidence, mut cost) = (0.0, Confidence::Exact, 0.0);
        for (interval, range) in found.iter().zip(&scan.ranges) {
            let unbounded = range.eq.is_empty() && range.lower.is_empty() && range.upper.is_empty();
            let (n, c, starts) = if self.rows == 0.0 || interval.keyed.is_none() {
                (0.0, Confidence::Exact, LOOKUP)
            } else if unbounded {
                (self.rows, Confidence::Exact, 0.0)
            } else if self.values.is_some() {
                self.with_values(interval)?
            } else {
                self.without_values(interval, range, index)?
            };
            rows += n;
            confidence = confidence.max(c);
            cost += starts + n * per_row;
        }
        Ok((rows.min(self.rows), confidence, cost))
    }

    /// The rows of an interval with the values, as the planner estimates a keyed path; and what starting its prefixes
    /// costs.
    fn with_values(&mut self, interval: &Interval) -> Result<(f64, Confidence, f64)> {
        let k = interval.keyed.as_ref().expect("a keyed interval");
        let Some(r) = ranges(k, &self.kinds, &self.scalars, &self.lists, self.max_points) else {
            return Ok((0.0, Confidence::Exact, LOOKUP));
        };
        let starts = r.tuples() as f64 * LOOKUP;
        if r.points() {
            return Ok((r.tuples() as f64, Confidence::Estimated, starts));
        }
        let mut planning = Planning::new(u64::MAX, self.control);
        let n = estimate_rows(
            k,
            &r,
            self.table,
            &self.plan.columns,
            self.rows,
            &mut planning,
        )?;
        Ok((n, Confidence::Estimated, starts))
    }

    /// The rows of an interval without values (PE12).
    fn without_values(
        &mut self,
        interval: &Interval,
        range: &BoundRange,
        index: Option<usize>,
    ) -> Result<(f64, Confidence, f64)> {
        let lists = range
            .eq
            .iter()
            .any(|e| matches!(e, BoundEq::Param { list: true, .. }));
        let bounded = !range.lower.is_empty() || !range.upper.is_empty();
        if lists || bounded {
            return Ok((self.rows, Confidence::UpperBound, LOOKUP));
        }
        let k = interval.keyed.as_ref().expect("a keyed interval");
        let columns = &self.plan.columns;
        let params_only = range.eq.iter().all(|e| matches!(e, BoundEq::Param { .. }));
        let whole_primary = index.is_none() && range.eq.len() >= self.plan.key.len();
        let unique_one = index.is_some_and(|i| {
            let definition = &self.schema.indexes()[i];
            definition.unique && definition.key.len() == 1
        }) && params_only
            && !range.eq.is_empty();
        if whole_primary || unique_one {
            return Ok((1.0_f64.min(self.rows), Confidence::Estimated, LOOKUP));
        }
        let mut rows = self.rows;
        let mut confidence = Confidence::Estimated;
        for (eq, (col, _)) in range.eq.iter().zip(&k.key) {
            let name = columns[*col].name.as_str();
            let n = match eq {
                BoundEq::IsNull => {
                    let condition = Condition::Equal {
                        column: name,
                        value: Value::Null,
                    };
                    self.table.estimate(&condition)?.rows
                }
                BoundEq::Param { .. } => {
                    confidence = Confidence::Average;
                    self.table.average_rows(name)?
                }
            };
            rows = rows.min(n);
        }
        Ok((rows, confidence, LOOKUP))
    }
}
