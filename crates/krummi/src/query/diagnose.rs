//! The estimates of an explanation (PE11, PE12 of the plans and explain PRD): for each operator of a bound plan, in
//! preorder, the rows it gives, how much to trust that, and what it costs with its inputs, in the units of the planner's
//! cost model ([`plan`](super::plan)).
//!
//! With values, a scan's intervals are estimated as the planner estimates its paths, from the statistics of 7.3; without
//! them, an equality on the whole primary key or on a unique index of one column gives at most one row, `is_null` the
//! fraction of nulls, any other equality the average frequency of its columns, and an interval or an `in` list the whole
//! table. A scan of a multi-entry index estimates its entries from their statistics in the same way, and a `key_union`
//! of one input gives at most the table's rows with its input's confidence (TJ23 of the text and JSON conditions PRD).
//! A filter is estimated, with values, when the statistics estimate each condition of its predicate (TJ15), and
//! otherwise counts the rows of its input, as one with a condition on a distance always does (VQ10 of the vectors in
//! queries PRD). A `nearest` gives at most its input's rows, and `k` with values, as an upper bound. An operator's
//! confidence is the weakest of its own and its inputs'.

use crate::Result;
use crate::table::TableSchema;
use crate::table::value::Value;
use crate::table::{Condition, EntryCondition};

use super::access::TableAccess;
use super::bind::{Pred, TextTest};
use super::bind_plan::{BoundEq, BoundNode, BoundOp, BoundPlan, BoundRange, BoundScan};
use super::compare::ColumnKind;
use super::exec::{Arg, Control, normalize_list};
use super::lower::{Interval, Slot, filter_slots, inputs, intervals};
use super::plan::{ENTRY, FETCH, LOOKUP, Planning, ROW, SORT, estimate_rows, max_points, ranges};
use super::text::{Rest, literal_prefix};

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

/// The estimate of an operator with its inputs: its rows, how much to trust them, and its cost with its inputs'.
#[derive(Debug, Clone, Copy)]
struct Estimate {
    rows: f64,
    confidence: Confidence,
    cost: f64,
}

/// The estimate of one interval of a scan: its rows, how much to trust them, and what starting it costs, before its
/// rows, which the scan adds at its cost per row.
#[derive(Debug, Clone, Copy)]
struct IntervalEstimate {
    rows: f64,
    confidence: Confidence,
    start_cost: f64,
}

impl IntervalEstimate {
    fn new(rows: f64, confidence: Confidence, start_cost: f64) -> Self {
        IntervalEstimate {
            rows,
            confidence,
            start_cost,
        }
    }
}

impl Estimate {
    fn new(rows: f64, confidence: Confidence, cost: f64) -> Self {
        Estimate {
            rows,
            confidence,
            cost,
        }
    }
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
    /// The comparison kinds of the table's columns, then those of the plan's extractions.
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
        kinds: (plan.columns.iter().map(|c| c.kind))
            .chain(plan.extractions.iter().map(|x| x.kind()))
            .collect(),
        rows: table.row_count()? as f64,
        control,
        max_points: max_points(control.budgets.max_lookup_points),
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
    fn op(&mut self, op: &BoundOp) -> Result<Estimate> {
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
        let weakest = |own: Confidence| {
            (ins.iter())
                .map(|i| i.confidence)
                .fold(own, Confidence::max)
        };
        let costs: f64 = ins.iter().map(|i| i.cost).sum();
        let first = (ins.first().copied()).unwrap_or(Estimate::new(0.0, Confidence::Exact, 0.0));
        let estimate = match &op.node {
            BoundNode::TableScan(scan) => self.scan(scan, None)?,
            BoundNode::IndexScan { index, scan, .. } => {
                let index = (self.schema.indexes().iter()).position(|i| &i.name == index);
                self.scan(scan, index)?
            }
            BoundNode::KeyLookup { .. } => Estimate {
                cost: costs + first.rows * FETCH,
                ..first
            },
            BoundNode::Filter { predicate, input } => {
                match self.condition_rows(predicate, input, false)? {
                    Some(rows) => {
                        Estimate::new(rows.min(first.rows), weakest(Confidence::Estimated), costs)
                    }
                    None => Estimate::new(first.rows, weakest(Confidence::UpperBound), costs),
                }
            }
            BoundNode::Project { .. } => first,
            BoundNode::Sort { .. } => Estimate {
                cost: costs + sorting(first.rows),
                ..first
            },
            BoundNode::Limit { count, offset, .. } => {
                let (rows, own) = self.window(first.rows, *count, *offset);
                Estimate::new(rows, weakest(own), costs)
            }
            BoundNode::TopK { k, offset, .. } => {
                let (rows, own) = self.window(first.rows, Some(*k), *offset);
                Estimate::new(rows, weakest(own), costs + sorting(first.rows))
            }
            // Its input's rows, the fewer of them and `k` with values (VQ10 of the vectors in queries PRD): always an
            // upper bound, since vector columns have no statistics to tell how many of them have a null vector.
            BoundNode::Nearest { k, .. } => {
                let (rows, _) = self.window(first.rows, Some(*k), None);
                Estimate::new(rows, Confidence::UpperBound, costs + sorting(first.rows))
            }
            BoundNode::Aggregate { .. } => Estimate::new(1.0, weakest(Confidence::Exact), costs),
            // One input gives its rows once each (TJ14 of the text and JSON conditions PRD): at most the table's rows,
            // with its confidence (TJ23), the entries of a multi-entry index becoming its rows.
            BoundNode::KeyUnion { .. } if ins.len() == 1 => Estimate::new(
                first.rows.min(self.rows),
                first.confidence,
                costs + sorting(first.rows),
            ),
            BoundNode::KeyUnion { .. } => {
                let rows = ins.iter().map(|i| i.rows).sum::<f64>().min(self.rows);
                Estimate::new(rows, weakest(Confidence::UpperBound), costs + sorting(rows))
            }
            BoundNode::KeyIntersect { .. } => {
                let rows = ins.iter().map(|i| i.rows).fold(f64::INFINITY, f64::min);
                let all = ins.iter().map(|i| i.rows).sum::<f64>();
                Estimate::new(rows, weakest(Confidence::UpperBound), costs + sorting(all))
            }
        };
        let node = &mut self.out[at];
        node.rows = estimate.rows;
        node.confidence = estimate.confidence;
        node.cost = estimate.cost;
        Ok(estimate)
    }

    /// The rows of the table that `pred` makes true, or false if `negated`, with the values, when the statistics
    /// estimate each of its conditions (TJ15 of the text and JSON conditions PRD). `input` is the filter's.
    ///
    /// - A `prefix` on a column is estimated as the interval of the values that start with it; a `like` without
    ///   unescaped wildcards as an equality, and one whose only unescaped wildcard is a final `%` as a prefix.
    /// - Negated, a condition gives the table's rows minus the column's nulls minus the rows it makes true.
    /// - A null value makes the condition unknown on every row: 0 rows, negated or not.
    /// - An `and` gives the fewest of its arguments and an `or` their sum, capped at the table's rows; a `not` negates
    ///   its argument, and negation swaps `and` and `or` (three-valued logic keeps `not (a and b)` as
    ///   `not a or not b`).
    /// - `None` without values, with any other condition, whose selectivity is not estimated, or with a condition on
    ///   an extraction, the one a `project` gives included.
    fn condition_rows(&self, pred: &Pred, input: &BoundOp, negated: bool) -> Result<Option<f64>> {
        let Some(values) = self.values else {
            return Ok(None);
        };
        Ok(match pred {
            Pred::Text { op, col, param } => {
                // A column of the table: an extraction a `project` gives is past them (TJ14) and has no statistics.
                let column = (input.output.get(*col).and_then(|c| c.table))
                    .and_then(|at| self.plan.columns.get(at));
                let (Some(column), Some(Arg::Scalar(value))) = (column, &values[*param]) else {
                    return Ok(None);
                };
                let column = column.name.as_str();
                let prefix = |start: &Value<'_>| -> Result<Option<f64>> {
                    Ok(Some(self.table.estimate_prefix(column, start)?.rows))
                };
                let rows = match (op, value) {
                    // A null makes the condition unknown on every row, and so its `not`.
                    (_, Value::Null) => return Ok(Some(0.0)),
                    (TextTest::Prefix, start) => prefix(start)?,
                    (_, Value::String(pattern)) => match literal_prefix(pattern) {
                        (literal, Rest::None) if *op == TextTest::Like => {
                            let value = Value::String(literal.into());
                            Some(
                                self.table
                                    .estimate(&Condition::Equal { column, value })?
                                    .rows,
                            )
                        }
                        (literal, Rest::Any) => prefix(&Value::String(literal.into()))?,
                        (literal, _) if *op == TextTest::LikePrefix => {
                            prefix(&Value::String(literal.into()))?
                        }
                        _ => None,
                    },
                    _ => None,
                };
                match rows {
                    // The rows whose value is neither null nor one that makes it true.
                    Some(rows) if negated => {
                        let null = Condition::Equal {
                            column,
                            value: Value::Null,
                        };
                        let nulls = self.table.estimate(&null)?.rows;
                        Some((self.rows - nulls - rows).max(0.0))
                    }
                    rows => rows,
                }
            }
            Pred::And(args) | Pred::Or(args) => {
                let mut all = Vec::with_capacity(args.len());
                for arg in args {
                    match self.condition_rows(arg, input, negated)? {
                        Some(rows) => all.push(rows),
                        None => return Ok(None),
                    }
                }
                // Negated, an `and` is an `or` of the negated arguments, and an `or` an `and`.
                Some(if matches!(pred, Pred::And(_)) != negated {
                    all.into_iter().fold(self.rows, f64::min)
                } else {
                    all.into_iter().sum::<f64>().min(self.rows)
                })
            }
            Pred::Not(arg) => self.condition_rows(arg, input, !negated)?,
            _ => None,
        })
    }

    /// The rows of a `limit` or `top_k` window over `input` rows, and its own confidence: exact with the values of its
    /// `count` and `offset`, which bound the rows; without them, the rows of its input as an upper bound.
    fn window(&self, input: f64, count: Option<usize>, offset: Option<usize>) -> (f64, Confidence) {
        let Some(values) = self.values else {
            return (input, Confidence::UpperBound);
        };
        // `Some(None)` for a parameter whose value is not a `u64`. Admission fails a null `count`, `offset` or `k`, and
        // binding types them `u64`, so it does not happen; if it did, the window would not bound its input.
        let value = |p: Option<usize>| {
            p.map(|p| match &values[p] {
                Some(Arg::Scalar(Value::U64(v))) => Some(*v as f64),
                _ => None,
            })
        };
        let (Some(offset), Some(count)) = (
            value(offset).unwrap_or(Some(0.0)),
            value(count).unwrap_or(Some(f64::INFINITY)),
        ) else {
            return (input, Confidence::UpperBound);
        };
        ((input - offset).max(0.0).min(count), Confidence::Exact)
    }

    /// The rows, confidence and cost of a scan over the primary key or the index at `index`: the sum of its intervals'.
    fn scan(&mut self, scan: &BoundScan, index: Option<usize>) -> Result<Estimate> {
        // The estimates read the keys and prefixes of the intervals, never whether an index scan reads its entries or
        // the rows through them (a `key_lookup` adds its fetches): no entry map is needed.
        let covering = false;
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
        let multi_entry = index.is_some_and(|i| self.schema.indexes()[i].is_multi_entry());
        let mut total = Estimate::new(0.0, Confidence::Exact, 0.0);
        for (interval, range) in found.iter().zip(&scan.ranges) {
            let unbounded = range.is_whole();
            let one = if self.rows == 0.0 || interval.keyed.is_none() {
                IntervalEstimate::new(0.0, Confidence::Exact, LOOKUP)
            } else if multi_entry {
                self.entries(interval, range, index)?
            } else if unbounded {
                IntervalEstimate::new(self.rows, Confidence::Exact, 0.0)
            } else if self.values.is_some() {
                self.with_values(interval)?
            } else {
                self.without_values(interval, range, index)?
            };
            total.rows += one.rows;
            total.confidence = total.confidence.max(one.confidence);
            total.cost += one.start_cost + one.rows * per_row;
        }
        // A multi-entry index gives a row for each of its entries, which may be more than the table's rows.
        if !multi_entry {
            total.rows = total.rows.min(self.rows);
        }
        Ok(total)
    }

    /// The entries of an interval of the multi-entry index at `index` (TJ23 of the text and JSON conditions PRD), with
    /// what starting it costs, from the statistics of its entries as a column's (PE12): every entry for the whole
    /// index; with values, as the planner estimates them, an upper bound when a bound or start is on a key column after
    /// the first, which leaves every entry of the prefix before it; without, an equality by the average entries of its
    /// prefix's values, `is_null` alone by the entries of nulls, and bounds or an `in` list every entry, as an upper
    /// bound.
    fn entries(
        &mut self,
        interval: &Interval,
        range: &BoundRange,
        index: Option<usize>,
    ) -> Result<IntervalEstimate> {
        let name = &self.schema.indexes()[index.expect("an index's scan")].name;
        if range.is_whole() {
            let all = self.table.estimate_entries(name, &EntryCondition::All)?;
            return Ok(IntervalEstimate::new(all.rows, Confidence::Estimated, 0.0));
        }
        let bounded = !range.lower.is_empty() || !range.upper.is_empty() || range.text.is_some();
        if self.values.is_some() {
            let mut estimate = self.with_values(interval)?;
            if bounded && !range.eq.is_empty() && estimate.confidence == Confidence::Estimated {
                estimate.confidence = Confidence::UpperBound;
            }
            return Ok(estimate);
        }
        // A range's `eq` holds parameters and `is_null`, never a literal value: a plan writes none in a range.
        let (mut params, mut lists) = (false, false);
        for eq in &range.eq {
            match eq {
                BoundEq::Param { list, .. } => (params, lists) = (true, lists || *list),
                BoundEq::IsNull => {}
            }
        }
        let (condition, confidence) = if lists || bounded {
            (EntryCondition::All, Confidence::UpperBound)
        } else if params {
            (EntryCondition::Average(range.eq.len()), Confidence::Average)
        } else {
            // Every `eq` is `is_null`: the entries of nulls.
            let nulls = vec![Value::Null; range.eq.len()];
            let condition = EntryCondition::Values {
                prefix: &nulls,
                lower: std::ops::Bound::Unbounded,
                upper: std::ops::Bound::Unbounded,
                start: None,
            };
            let rows = self.table.estimate_entries(name, &condition)?.rows;
            return Ok(IntervalEstimate::new(rows, Confidence::Estimated, LOOKUP));
        };
        let rows = self.table.estimate_entries(name, &condition)?.rows;
        Ok(IntervalEstimate::new(rows, confidence, LOOKUP))
    }

    /// The rows of an interval with the values, as the planner estimates a keyed path; and what starting its prefixes
    /// costs.
    fn with_values(&mut self, interval: &Interval) -> Result<IntervalEstimate> {
        let k = interval.keyed.as_ref().expect("a keyed interval");
        let Some(r) = ranges(k, &self.kinds, &self.scalars, &self.lists, self.max_points) else {
            return Ok(IntervalEstimate::new(0.0, Confidence::Exact, LOOKUP));
        };
        let starts = r.tuples() as f64 * LOOKUP;
        if r.points() {
            return Ok(IntervalEstimate::new(
                r.tuples() as f64,
                Confidence::Estimated,
                starts,
            ));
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
        Ok(IntervalEstimate::new(n, Confidence::Estimated, starts))
    }

    /// The rows of an interval without values (PE12), with what starting it costs.
    fn without_values(
        &mut self,
        interval: &Interval,
        range: &BoundRange,
        index: Option<usize>,
    ) -> Result<IntervalEstimate> {
        let lists = range
            .eq
            .iter()
            .any(|e| matches!(e, BoundEq::Param { list: true, .. }));
        let bounded = !range.lower.is_empty() || !range.upper.is_empty() || range.text.is_some();
        if lists || bounded {
            return Ok(IntervalEstimate::new(
                self.rows,
                Confidence::UpperBound,
                LOOKUP,
            ));
        }
        let k = interval.keyed.as_ref().expect("a keyed interval");
        let columns = &self.plan.columns;
        // At most one row: equalities with values (not `is_null`, which a unique index admits on many rows) on every
        // column of the primary key, or on the one column of a unique index. A `table_scan`'s `eq` has at most the
        // primary key's columns.
        let params_only = range.eq.iter().all(|e| matches!(e, BoundEq::Param { .. }));
        let whole_primary = index.is_none() && range.eq.len() == self.plan.key.len();
        let unique_one = index.is_some_and(|i| {
            let definition = &self.schema.indexes()[i];
            definition.unique && definition.key.len() == 1
        }) && !range.eq.is_empty();
        if params_only && (whole_primary || unique_one) {
            return Ok(IntervalEstimate::new(
                1.0_f64.min(self.rows),
                Confidence::Estimated,
                LOOKUP,
            ));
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
        Ok(IntervalEstimate::new(rows, confidence, LOOKUP))
    }
}
