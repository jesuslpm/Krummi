//! The planner and the access paths of an execution (CU21 of the single-table queries PRD; document 4 of the table
//! design, *The planner, step by step*, within the bounds of document 11, §2.5).
//!
//! For a bound query and its table's schema, the planner lists once its candidate paths: the full scan; the primary
//! key and each index, each with the prefix of key columns that the top-level conjunction fixes (by `eq`, `in` or
//! `is_null`) and the bounds that it puts on the next one (or, without bounds, the start of its values that a `prefix`
//! or the literal part of a `like` gives, TJ14 of the text and JSON conditions PRD), forward and, when it gives the order asked for, backward;
//! an index whose entries hold every column the query needs is read without its rows; an `or` whose branches all
//! have a keyed path, as their union; and an `and` of two keyed paths among the cheapest, as their intersection.
//!
//! With an execution's values, each candidate gets the values of its prefix and bounds in its columns' types (a value
//! of another type of the family becomes the bound it means; one that no row can equal empties the path) and a cost
//! from the estimates of 7.3 (ST2: missing statistics are sampled and waited for, ST3). Where a path is certainly the
//! best, no estimate is made: an equality on the whole primary key, or a path without a residual condition that gives
//! the order asked for and has a `count`. Every path gives a superset of the rows of the predicate in its order, and
//! the execution filters its rows with the whole predicate, so every candidate gives an admissible result (CS7).

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Bound;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::Result;
use crate::table::key::{KeyColumn, Span};
use crate::table::projection::RowColumns;
use crate::table::value::{ColumnType, Decimal, Value};
use crate::table::{Condition, Direction, EntryCondition, Look, Nulls, Order, TableSchema};

use super::access::{Entries, Rows, TableAccess};
use super::bind::{Bound as BoundQuery, BoundColumn, BoundOutput, Pred, TextTest};
use super::compare::{ColumnKind, compare, integer};
use super::exec::{Arg, Columns, Control, RawRow, kept_bytes};
use super::keyset::{Combine, GIVEN, KeptColumns, KeyOrder, KeyRows, KeySet};
use super::metrics::measured_input;
use super::model::{AggregateFn, CmpOp, ParamType, Quantifier, ScalarType};
use super::sort::SpillPlace;
use super::text::literal_prefix;

/// The most bytes of a key or of a prefix with its bound (E18, IX9).
const MAX_KEY: usize = 2048;
/// The most key tuples a path builds from the `in` lists of its prefix; past it the prefix stops before that column.
const MAX_POINTS: usize = 100_000;

/// Where an execution's rows come from: a superset of the rows its predicate makes true, which the execution filters
/// with the whole predicate.
pub(crate) trait Source<'t> {
    /// The next row, counting what it decodes from the store as examined.
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>>;

    /// The next row, as [`next`](Self::next) gives it, into `slot`, a row the source gave before: a table row takes
    /// the place of the one `slot` holds without building another when it can, so that the cursor's next row moves
    /// no row. `false` at the end, with `slot` unchanged.
    fn next_into(&mut self, control: &mut Control, slot: &mut RawRow<'t>) -> Result<bool> {
        Ok(match self.next(control)? {
            Some(row) => {
                *slot = row;
                true
            }
            None => false,
        })
    }
}

/// The next row of `source` that [`Source::next_into`] gives, for a source that implements it.
fn next_by_slot<'t>(
    source: &mut impl Source<'t>,
    control: &mut Control,
) -> Result<Option<RawRow<'t>>> {
    let mut row = RawRow::Vacant;
    Ok(source.next_into(control, &mut row)?.then_some(row))
}

/// The next row of `rows` into `slot`, in the place of the table row `slot` holds, or as a new one.
#[inline]
fn refill<'t>(rows: &mut Rows<'t>, slot: &mut RawRow<'t>) -> Result<bool> {
    if let RawRow::Table(row) = slot {
        return rows.refill(row);
    }
    Ok(match rows.next() {
        Some(row) => {
            *slot = RawRow::Table(row?);
            true
        }
        None => false,
    })
}

/// What fixes the value of one key column in a path's prefix.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Point {
    /// `eq` with the parameter.
    Param(usize),
    /// `in` with the list of this slot.
    List(usize),
    /// `is_null`.
    Null,
}

/// What bounds the key column after a path's prefix by the start of its values (TJ14 of the text and JSON conditions
/// PRD): a `prefix` parameter, or, when `like`, a pattern whose literal part does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextBound {
    pub(crate) param: usize,
    pub(crate) like: bool,
}

/// A path through the primary key (`index` is `None`) or an index.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Keyed {
    pub(crate) index: Option<usize>,
    /// The index's name, for its scans.
    pub(crate) index_name: Option<Arc<str>>,
    /// The key columns of the path, as their elements are encoded, with their schema positions.
    pub(crate) key: Vec<(usize, KeyColumn)>,
    pub(crate) prefix: Vec<Point>,
    /// The bounds on the key column after the prefix: each a parameter and whether it is included.
    pub(crate) lower: Vec<(usize, bool)>,
    pub(crate) upper: Vec<(usize, bool)>,
    /// Without bounds, the start of the values of the key column after the prefix.
    pub(crate) text: Option<TextBound>,
    pub(crate) reverse: bool,
    /// For an index whose entries hold every column the query needs: the entry's position of each schema position.
    pub(crate) covering: Option<Vec<usize>>,
    /// Whether the path is a unique index's: two of its entries without nulls never have the same key (N7).
    unique: bool,
    /// Whether the path is a multi-entry index's (TJ14, TJ17 of the text and JSON conditions PRD): its key goes on with
    /// the properties of its elements, at positions past the table's columns, and it gives a row for each of its entries.
    pub(crate) multi_entry: bool,
    /// The leaves of the top-level conjunction that the path's prefix and bounds express.
    pub(crate) consumed: Vec<usize>,
}

impl Keyed {
    /// A keyed path as a plan's interval gives it (PE6 of the plans and explain PRD), not as the planner derives it
    /// from a predicate: `index` with its position and name, or `None` for the primary key; `key` its key columns
    /// ([`key_columns`], then a multi-entry index's [`property_columns`] when `multi_entry`); `prefix` and the bounds
    /// what the interval fixes and bounds on them; `consumed` the leaves of the predicate's top-level conjunction that
    /// they express.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        index: Option<(usize, &str)>,
        unique: bool,
        multi_entry: bool,
        key: Vec<(usize, KeyColumn)>,
        prefix: Vec<Point>,
        lower: Vec<(usize, bool)>,
        upper: Vec<(usize, bool)>,
        text: Option<TextBound>,
        reverse: bool,
        covering: Option<Vec<usize>>,
        consumed: Vec<usize>,
    ) -> Keyed {
        Keyed {
            index: index.map(|(at, _)| at),
            index_name: index.map(|(_, name)| name.into()),
            key,
            prefix,
            lower,
            upper,
            text,
            reverse,
            covering,
            unique,
            multi_entry,
            consumed,
        }
    }
}

/// An access path.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Access {
    FullScan {
        reverse: bool,
    },
    Keyed(Keyed),
    /// The rows of any of the paths, each once.
    Union(Vec<Keyed>),
    /// The rows of the second path whose primary key the first path also gives.
    Intersect(Box<Keyed>, Box<Keyed>),
}

impl Access {
    /// A short description, for the test hook of the planner.
    pub(crate) fn describe(&self, schema: &TableSchema) -> String {
        let keyed = |k: &Keyed| {
            let name = match k.index {
                Some(i) => format!("index {}", schema.indexes()[i].name),
                None => "primary key".to_owned(),
            };
            format!(
                "{name}{}{}{}",
                if k.covering.is_some() { " entries" } else { "" },
                if k.prefix.is_empty()
                    && k.lower.is_empty()
                    && k.upper.is_empty()
                    && k.text.is_none()
                {
                    " (all)"
                } else {
                    ""
                },
                if k.reverse { " backward" } else { "" }
            )
        };
        match self {
            Access::FullScan { reverse } => {
                format!("full scan{}", if *reverse { " backward" } else { "" })
            }
            Access::Keyed(k) => keyed(k),
            Access::Union(ks) => format!(
                "union of {}",
                ks.iter().map(keyed).collect::<Vec<_>>().join(", ")
            ),
            Access::Intersect(a, b) => format!("intersection of {} and {}", keyed(a), keyed(b)),
        }
    }
}

/// A candidate of the planner: its path, and whether it gives the order of the sort keys.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub access: Access,
    pub ordered: bool,
}

/// The candidates of a bound query, listed once for its catalog state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidates {
    pub list: Vec<Candidate>,
    /// The description of each candidate, for the test hook of the planner.
    descriptions: Vec<String>,
    /// What unions and intersections keep of a row when they spill: the primary key and the columns the query reads.
    kept: KeptColumns,
    /// The leaves of the predicate's top-level conjunction.
    leaves: usize,
    /// The position of the first keyed candidate, the first one [`choose`] may find certainly the best.
    first_keyed: Option<usize>,
    /// The lookup by the primary key that the query is, if any.
    lookup: Option<KeyLookup>,
    /// Whether the candidates are the full scan and the entries of an index, with nothing to sort and no limit: the
    /// entries then cost less than the full scan for every value once the table has more than a few rows (see
    /// [`choose`]).
    covered: bool,
}

/// A query of rows whose filter is exactly an equality on each column of the primary key, or a list of values of its only
/// column, with parameters of their types: it looks rows up by their keys, with nothing left to filter. Its executions
/// skip the general choice of path, the ranges and the [`Source`] of a keyed path (see [`Candidates::lookup`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyLookup {
    /// The position of its candidate.
    pub at: usize,
    pub keys: LookupKeys,
    /// Whether its candidate gives the order of the sort keys.
    ordered: bool,
}

/// The keys that a [`KeyLookup`] looks up.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LookupKeys {
    /// One: the parameter of each column of the key, in the key's order.
    Params(Arc<[usize]>),
    /// The values of an execution's list at this slot, which are sorted and without repeated ones.
    List(usize),
}

/// Whether the values of a parameter of type `param`, which the column of type `column` takes (CU5), need no conversion:
/// always but for an integer of another width.
fn same_type(param: ParamType, column: &ColumnType) -> bool {
    use ScalarType as S;
    let (ParamType::Scalar(param) | ParamType::List(param)) = param else {
        // A vector parameter is only the query vector of a distance, never a key's value (VQ2).
        return false;
    };
    match column {
        ColumnType::I8 => param == S::I8,
        ColumnType::I16 => param == S::I16,
        ColumnType::I32 => param == S::I32,
        ColumnType::I64 => param == S::I64,
        ColumnType::U8 => param == S::U8,
        ColumnType::U16 => param == S::U16,
        ColumnType::U32 => param == S::U32,
        ColumnType::U64 => param == S::U64,
        _ => true,
    }
}

/// The most bytes that an element of a key takes when [`exact_order`] holds for its type: those of a `ulid`.
const MAX_EXACT_ELEMENT: usize = 17;

/// The lookup by the primary key that `bound` is, when the first keyed one of its candidates, at `at`, is one that needs
/// no sort, no conversion of its values and no filter. A list competes with the full scan by its cost, so that must be the
/// only other candidate.
/// `list_alone` says whether a list may be looked up: a query's competes with the full scan by its cost, so that must be
/// the only other candidate; a plan's is its own path.
fn key_lookup(
    bound: &BoundQuery,
    candidates: &[Candidate],
    at: usize,
    list_alone: bool,
) -> Option<KeyLookup> {
    let ordered = candidates[at].ordered;
    let Access::Keyed(k) = &candidates[at].access else {
        return None;
    };
    let BoundOutput::Rows { sort, .. } = &bound.output else {
        return None;
    };
    let leaves = conjunction(bound.predicate.as_ref());
    if k.index.is_some()
        || k.prefix.len() != k.key.len()
        || k.consumed.len() != leaves.len()
        || !(sort.is_empty() || ordered)
        // A key past the maximum, which no row has, fails a lookup: the general path leaves its last columns to the filter.
        || k.key.len() * MAX_EXACT_ELEMENT > MAX_KEY
    {
        return None;
    }
    let plain = |p: usize, column: &KeyColumn| {
        exact_order(&column.ty) && same_type(bound.params[p], &column.ty)
    };
    let keys = match (&k.prefix[..], &leaves[..]) {
        ([Point::List(slot)], [Pred::In { param, .. }])
            if plain(*param, &k.key[0].1) && list_alone && !k.reverse =>
        {
            LookupKeys::List(*slot)
        }
        (prefix, _) => {
            let param = |(point, (_, column)): (&Point, &(usize, KeyColumn))| match point {
                Point::Param(p) if plain(*p, column) => Some(*p),
                _ => None,
            };
            LookupKeys::Params(
                prefix
                    .iter()
                    .zip(&k.key)
                    .map(param)
                    .collect::<Option<_>>()?,
            )
        }
    };
    Some(KeyLookup { at, keys, ordered })
}

impl Candidates {
    /// The lookup by the primary key that an execution with these values makes, when the query is one and [`choose`]
    /// would choose it: always for one key at most, or with the rows of a limit in their order; for more, when it costs
    /// less than the full scan, which the `budget` of the planning's work, if it is zero, leaves as the path. It decides as
    /// [`choose`] does, whose rules it has to follow.
    pub(crate) fn lookup(
        &self,
        bound: &BoundQuery,
        table: &dyn TableAccess<'_>,
        args: &[Arg],
        lists: &[Option<Vec<Value<'static>>>],
        budget: u64,
    ) -> Result<Option<&KeyLookup>> {
        let Some(lookup) = &self.lookup else {
            return Ok(None);
        };
        let LookupKeys::List(slot) = lookup.keys else {
            return Ok(Some(lookup));
        };
        let keys = lists[slot].as_ref().map_or(0, Vec::len);
        if keys > MAX_POINTS {
            return Ok(None);
        }
        let limit = row_limit(bound, args);
        if keys <= 1 || (lookup.ordered && limit.is_some()) {
            return Ok(Some(lookup));
        }
        let sorted = matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
        if budget == 0 {
            return Ok(None);
        }
        // `key_lookup` takes a list only against the full scan, the first candidate.
        let rows = table.row_count()? as f64;
        let scan = filtered_total(
            rows * ROW,
            FILTER,
            rows,
            limit,
            sorted,
            self.list[0].ordered,
        );
        let keyed = total_cost(keys as f64 * LOOKUP, limit, sorted, lookup.ordered);
        Ok((keyed < scan).then_some(lookup))
    }
}

impl Candidates {
    /// The one candidate of a plan lowered onto the stages of a query (PE4 of the plans and explain PRD): its `access`,
    /// whether it gives the order of `bound`'s sort keys, and the lookup by the primary key it is, if any, a list too.
    pub(crate) fn lowered(bound: &BoundQuery, schema: &TableSchema, access: Access) -> Candidates {
        let leaves = conjunction(bound.predicate.as_ref());
        let fixed = fixed_columns(&leaves);
        let order = match &access {
            Access::FullScan { reverse } => {
                let mut full = keyed(&[], bound, schema, None);
                full.reverse = *reverse;
                provided(&full, bound, schema)
            }
            Access::Keyed(k) => provided(k, bound, schema),
            Access::Union(_) | Access::Intersect(..) => Vec::new(),
        };
        let ordered = gives_order(&order, bound, &fixed);
        let first_keyed = matches!(access, Access::Keyed(_)).then_some(0);
        let list = vec![Candidate { access, ordered }];
        let lookup = first_keyed.and_then(|at| key_lookup(bound, &list, at, true));
        Candidates {
            descriptions: list.iter().map(|c| c.access.describe(schema)).collect(),
            list,
            kept: kept_columns(bound, schema),
            leaves: leaves.len(),
            first_keyed,
            lookup,
            covered: false,
        }
    }

    /// The lookup by the primary key of a lowered plan, when it is one: always for the parameters of each column, and for
    /// a list with as many keys as a path takes.
    pub(crate) fn plan_lookup(&self, lists: &[Option<Vec<Value<'static>>>]) -> Option<&KeyLookup> {
        let lookup = self.lookup.as_ref()?;
        match lookup.keys {
            LookupKeys::List(slot) if lists[slot].as_ref().map_or(0, Vec::len) > MAX_POINTS => None,
            _ => Some(lookup),
        }
    }

    /// The description of the candidate at `at`, as the test hook of the planner gives it.
    pub(crate) fn description(&self, at: usize) -> &str {
        &self.descriptions[at]
    }
}

/// The most points, key tuples, a path builds from the `in` lists of its prefix with the budget `max_lookup_points`
/// (PE8 of the plans and explain PRD): no more than the budget, so that the plan of its explanation fits it, and at least
/// one, the tuple of a prefix without lists, which counts no points (PRD v1.1). With a budget of 0 a query has no list
/// to build more from: a non-empty `in` list fails its own check first.
pub(crate) fn max_points(max_lookup_points: u64) -> usize {
    usize::try_from(max_lookup_points)
        .unwrap_or(usize::MAX)
        .clamp(1, MAX_POINTS)
}

/// The rows that the limit of `bound` and its offset need, if it has one.
fn row_limit(bound: &BoundQuery, args: &[Arg]) -> Option<u64> {
    let BoundOutput::Rows {
        count: Some(c),
        offset,
        ..
    } = &bound.output
    else {
        return None;
    };
    let value = |p: usize| match &args[p] {
        Arg::Scalar(Value::U64(v)) => *v,
        _ => 0,
    };
    Some(value(*c).saturating_add(offset.map_or(0, value)))
}

/// The cost of a candidate that costs `read` to read whole: less when a limit stops it, and more when its rows have to be
/// `sorted` and it does not give them `ordered`. The rows of the limit cost what those of an index that does not cover the
/// query, so that a path with fewer rows than the limit still wins over reading the table until it is reached.
pub(crate) fn total_cost(read: f64, limit: Option<u64>, sorted: bool, ordered: bool) -> f64 {
    let read = limited(read, limit, sorted, ordered);
    if sorted && !ordered {
        read + read * SORT * read.max(2.0).log2()
    } else {
        read
    }
}

/// What a path that costs `read` reads before a limit stops it, when the limit can stop it: it gives its rows in the
/// order asked for, or no order is asked for.
fn limited(read: f64, limit: Option<u64>, sorted: bool, ordered: bool) -> f64 {
    match limit {
        Some(l) if ordered || !sorted => read.min(l as f64 * (ENTRY + FETCH) + LOOKUP),
        _ => read,
    }
}

/// [`total_cost`] of a path that costs `read` and evaluates the predicate at a cost of `filter` for each of the `rows` it
/// reads, apart from the sort's surcharge: over no more rows than a limit that can stop it asks for, whatever reading
/// them costs, so that two paths that filter the same rows pay the same predicate.
fn filtered_total(
    read: f64,
    filter: f64,
    rows: f64,
    limit: Option<u64>,
    sorted: bool,
    ordered: bool,
) -> f64 {
    let rows = match limit {
        Some(l) if ordered || !sorted => rows.min(l as f64),
        _ => rows,
    };
    total_cost(read, limit, sorted, ordered) + filter * rows
}

/// The leaves of the top-level conjunction of a predicate.
fn conjunction(pred: Option<&Pred>) -> Vec<&Pred> {
    match pred {
        None => Vec::new(),
        Some(Pred::And(args)) => args.iter().collect(),
        Some(other) => vec![other],
    }
}

/// The key columns of the primary key, or of the index at `index`, with their positions in `columns`, the table's. Those
/// of the primary key encode it as the table does, its text folded under its collation (IC3), so that an encoded key is
/// the row's key and keys order as the table orders them.
pub(crate) fn key_columns(
    columns: &[BoundColumn],
    schema: &TableSchema,
    index: Option<usize>,
) -> Vec<(usize, KeyColumn)> {
    let position = |id: u64| {
        columns
            .iter()
            .position(|c| c.id == id)
            .expect("a live column")
    };
    match index {
        None => schema
            .key_ids()
            .iter()
            .map(|id| {
                let at = position(*id);
                let kind = columns[at].kind;
                (at, KeyColumn::primary_with(kind.ty, kind.collation))
            })
            .collect(),
        Some(i) => schema.indexes()[i]
            .key
            .iter()
            .map(|k| {
                let at = position(k.id);
                let c = &columns[at];
                (
                    at,
                    KeyColumn {
                        ty: c.kind.ty,
                        direction: k.direction,
                        nulls: k.nulls,
                        nullable: c.nullable,
                        collation: c.kind.collation,
                    },
                )
            })
            .collect(),
    }
}

/// The key columns of the properties of the elements of the index at `index`, after its ordinary columns, with the
/// positions `at` of their values in the rows, past the table's columns; none for an index that is not multi-entry
/// (TJ14 of the text and JSON conditions PRD).
pub(crate) fn property_columns(
    schema: &TableSchema,
    index: usize,
    at: &[usize],
) -> Vec<(usize, KeyColumn)> {
    let properties = schema.indexes()[index]
        .elements
        .iter()
        .flat_map(|e| &e.keys);
    (at.iter().zip(properties))
        .map(|(&at, key)| (at, KeyColumn::property(key)))
        .collect()
}

/// The schema positions of the columns that the query reads: its predicate's, its sort keys', and those of its result
/// or its aggregates.
fn needed(bound: &BoundQuery) -> HashSet<usize> {
    fn walk(p: &Pred, out: &mut HashSet<usize>) {
        match p {
            Pred::Cmp { col, .. }
            | Pred::In { col, .. }
            | Pred::Text { col, .. }
            | Pred::IsNull { col }
            | Pred::Exists { col, .. } => {
                out.insert(*col);
            }
            Pred::Not(a) => walk(a, out),
            Pred::Quantified {
                array, condition, ..
            } => {
                out.insert(*array);
                walk(condition, out);
            }
            Pred::And(args) | Pred::Or(args) => args.iter().for_each(|a| walk(a, out)),
        }
    }
    let mut out = HashSet::new();
    if let Some(p) = &bound.predicate {
        walk(p, &mut out);
    }
    match &bound.output {
        BoundOutput::Rows { sort, project, .. } => {
            out.extend(sort.iter().map(|k| k.col));
            out.extend(project.iter().copied());
        }
        BoundOutput::Aggregate(aggregates) => out.extend(aggregates.iter().filter_map(|a| a.col)),
    }
    // An extraction reads its JSON column; an element operand, the array of its quantifier, which is there already; a
    // property of a multi-entry index, none.
    let width = bound.columns.len();
    out.into_iter()
        .filter_map(|mut at| {
            while at >= width {
                let x = &bound.extractions[at - width];
                if x.elem {
                    return None;
                }
                at = x.col?;
            }
            Some(at)
        })
        .collect()
}

/// The positions in `columns`, the table's, of the columns of an entry of the index at `index`, in the entry's order:
/// its key columns, its included columns and the primary key's columns that are not in its key.
fn entry_order(columns: &[BoundColumn], schema: &TableSchema, index: usize) -> Vec<usize> {
    let ix = &schema.indexes()[index];
    let position = |id: u64| {
        columns
            .iter()
            .position(|c| c.id == id)
            .expect("a live column")
    };
    let mut order: Vec<usize> = ix.key.iter().map(|k| position(k.id)).collect();
    order.extend(ix.included.iter().map(|c| position(c.id)));
    for id in schema.key_ids() {
        if !ix.key.iter().any(|k| k.id == *id) {
            order.push(position(*id));
        }
    }
    order
}

/// The entry position of each schema position in `order`, an [`entry_order`]; `usize::MAX` for a column the entry
/// does not hold.
fn entry_positions(order: &[usize], columns: usize) -> Vec<usize> {
    let mut map = vec![usize::MAX; columns];
    for (entry_at, col) in order.iter().enumerate() {
        map[*col] = entry_at;
    }
    map
}

/// The entry position of each position of `columns`, the table's, in an entry of the index at `index`; `usize::MAX`
/// for a column the entry does not hold: how a scan of its entries reads them ([`Columns::Entry`]). The values of the
/// properties of a multi-entry index's elements, which its entries hold past their columns, are at the positions
/// `properties` of the rows, in key order (TJ14).
pub(crate) fn entry_map(
    columns: &[BoundColumn],
    schema: &TableSchema,
    index: usize,
    properties: &[usize],
) -> Vec<usize> {
    let order = entry_order(columns, schema, index);
    let mut map = entry_positions(&order, columns.len());
    for (j, &at) in properties.iter().enumerate() {
        if map.len() <= at {
            map.resize(at + 1, usize::MAX);
        }
        map[at] = order.len() + j;
    }
    map
}

/// What a union or an intersection keeps of a row when it spills: the primary key and the columns the query reads.
fn kept_columns(bound: &BoundQuery, schema: &TableSchema) -> KeptColumns {
    let primary = key_columns(&bound.columns, schema, None);
    let mut positions: Vec<usize> = needed(bound).into_iter().collect();
    positions.extend(primary.iter().map(|(at, _)| *at));
    positions.sort_unstable();
    positions.dedup();
    KeptColumns {
        primary,
        positions: positions.into(),
        width: bound.columns.len(),
    }
}

/// The entry position of each schema position for an index whose entries hold every needed column.
fn covering(bound: &BoundQuery, schema: &TableSchema, index: usize) -> Option<Vec<usize>> {
    let order = entry_order(&bound.columns, schema, index);
    let needed = needed(bound);
    if !needed.iter().all(|c| order.contains(c)) {
        return None;
    }
    Some(entry_positions(&order, bound.columns.len()))
}

/// The keyed path of the primary key, or of the index `index`, from the leaves: its key columns and index name, the
/// prefix that they fix and the bounds they put on the next column.
fn keyed(
    leaves: &[&Pred],
    bound: &BoundQuery,
    schema: &TableSchema,
    index: Option<usize>,
) -> Keyed {
    keyed_over(
        leaves,
        key_columns(&bound.columns, schema, index),
        schema,
        index,
    )
}

/// [`keyed`] over `key`, the key columns of the path with their positions in the rows.
fn keyed_over(
    leaves: &[&Pred],
    key: Vec<(usize, KeyColumn)>,
    schema: &TableSchema,
    index: Option<usize>,
) -> Keyed {
    let mut prefix = Vec::new();
    let mut consumed = Vec::new();
    let (mut lower, mut upper) = (Vec::new(), Vec::new());
    let mut text = None;
    for (col, column) in &key {
        let fixed = leaves.iter().enumerate().find_map(|(i, leaf)| match leaf {
            Pred::Cmp {
                op: CmpOp::Eq,
                col: c,
                param,
            } if c == col => Some((i, Point::Param(*param))),
            Pred::In { col: c, list, .. } if c == col => Some((i, Point::List(*list))),
            // Only an index holds nulls; a primary key column has none.
            Pred::IsNull { col: c } if c == col && index.is_some() && column.nullable => {
                Some((i, Point::Null))
            }
            _ => None,
        });
        match fixed {
            Some((i, point)) => {
                consumed.push(i);
                prefix.push(point);
            }
            None => {
                for (i, leaf) in leaves.iter().enumerate() {
                    if let Pred::Cmp { op, col: c, param } = leaf
                        && c == col
                    {
                        match op {
                            CmpOp::Gt => lower.push((*param, false)),
                            CmpOp::Ge => lower.push((*param, true)),
                            CmpOp::Lt => upper.push((*param, false)),
                            CmpOp::Le => upper.push((*param, true)),
                            CmpOp::Eq => continue,
                        }
                        consumed.push(i);
                    }
                }
                if lower.is_empty() && upper.is_empty() {
                    text = text_bound(leaves, *col, &mut consumed);
                }
                break;
            }
        }
    }
    Keyed {
        index,
        index_name: index.map(|i| schema.indexes()[i].name.as_str().into()),
        unique: index.is_some_and(|i| schema.indexes()[i].unique),
        multi_entry: index.is_some_and(|i| schema.indexes()[i].is_multi_entry()),
        key,
        prefix,
        lower,
        upper,
        text,
        reverse: false,
        covering: None,
        consumed,
    }
}

/// The start of the values of the key column `col` that a text leaf gives (TJ14): a `prefix`, which the path then
/// consumes, before the literal part of a `like`, which stays for the filter to recheck.
fn text_bound(leaves: &[&Pred], col: usize, consumed: &mut Vec<usize>) -> Option<TextBound> {
    let (i, op, param) = (leaves.iter().enumerate())
        .filter_map(|(i, leaf)| match leaf {
            Pred::Text { op, col: c, param } if *c == col => Some((i, *op, *param)),
            _ => None,
        })
        .min_by_key(|(_, op, _)| *op == TextTest::Like)?;
    if op != TextTest::Like {
        consumed.push(i);
    }
    Some(TextBound {
        param,
        like: op != TextTest::Prefix,
    })
}

/// The order a path gives: its key columns with their directions and null orders, then for an index the primary key
/// columns not in its key, ascending; all reversed backward. A column the prefix fixes to one value is left out, as it
/// orders nothing.
fn provided(k: &Keyed, bound: &BoundQuery, schema: &TableSchema) -> Vec<(usize, bool, Nulls)> {
    let mut out: Vec<(usize, bool, Nulls)> = Vec::new();
    for (i, (col, column)) in k.key.iter().enumerate() {
        if matches!(k.prefix.get(i), Some(Point::Param(_) | Point::Null)) {
            continue;
        }
        out.push((
            *col,
            column.direction == Direction::Descending,
            column.nulls,
        ));
    }
    if k.index.is_some() {
        for id in schema.key_ids() {
            let col = bound
                .columns
                .iter()
                .position(|c| c.id == *id)
                .expect("a live column");
            if !k.key.iter().any(|(c, _)| *c == col) {
                out.push((col, false, Nulls::First));
            }
        }
    }
    if k.reverse {
        for (_, desc, nulls) in &mut out {
            *desc = !*desc;
            *nulls = match nulls {
                Nulls::First => Nulls::Last,
                Nulls::Last => Nulls::First,
            };
        }
    }
    out
}

/// Whether a path's order gives the sort keys: after leaving out the columns the query fixes to one value, the keys
/// are the first columns of the order, with the same direction and, for a column with nulls, the same null order.
fn gives_order(order: &[(usize, bool, Nulls)], bound: &BoundQuery, fixed: &HashSet<usize>) -> bool {
    let BoundOutput::Rows { sort, .. } = &bound.output else {
        return true;
    };
    let mut order = order.iter().filter(|(c, _, _)| !fixed.contains(c));
    for key in sort.iter().filter(|k| !fixed.contains(&k.col)) {
        let Some((col, desc, nulls)) = order.next() else {
            return false;
        };
        // An extraction is in no index's order.
        let Some(column) = bound.columns.get(key.col) else {
            return false;
        };
        let nullable = column.nullable;
        if *col != key.col || *desc != key.desc || (nullable && *nulls != key.nulls) {
            return false;
        }
    }
    true
}

/// The columns an `eq` or `is_null` of a top-level conjunction fixes: they order nothing.
fn fixed_columns(leaves: &[&Pred]) -> HashSet<usize> {
    leaves
        .iter()
        .filter_map(|l| match l {
            Pred::Cmp {
                op: CmpOp::Eq, col, ..
            }
            | Pred::IsNull { col } => Some(*col),
            _ => None,
        })
        .collect()
}

/// The positions of the indexes of `schema` that are not multi-entry ones, whose entries are not one per row (TJ16): a
/// keyed path reads only those, and [`multi_entry_paths`] the others.
fn ordinary_indexes(schema: &TableSchema) -> impl Iterator<Item = Option<usize>> + '_ {
    (schema.indexes().iter().enumerate())
        .filter(|(_, index)| !index.is_multi_entry())
        .map(|(i, _)| Some(i))
}

/// The paths through the multi-entry indexes of `schema` for each `any` of the top-level conjunction `leaves` over the
/// array of an index (TJ17 of the text and JSON conditions PRD): the same column at the same path, the column itself for
/// an index without a path. Its key is the index's ordinary columns, which the other leaves fix, then the properties of
/// its elements that the elements of the condition read with the same `read`, up to the first one it does not read; its
/// leaves, the other leaves and those of the condition's conjunction. A path that does not bound the first property is
/// none. It gives a row for each of its entries, possibly without an element that makes the condition true: a union
/// reads each row once and the filter checks it again.
fn multi_entry_paths(leaves: &[&Pred], bound: &BoundQuery, schema: &TableSchema) -> Vec<Keyed> {
    let width = bound.columns.len();
    let mut out = Vec::new();
    for (i, index) in schema.indexes().iter().enumerate() {
        let Some(elements) = &index.elements else {
            continue;
        };
        let Some(json) = bound.columns.iter().position(|c| c.id == elements.id) else {
            continue;
        };
        // The array as a quantifier reads it: the column, or its extraction at the path as JSON.
        let array = if elements.path.is_empty() {
            Some(json)
        } else {
            (bound.extractions.iter())
                .position(|x| {
                    !x.elem && x.col == Some(json) && x.read.is_none() && *x.path == *elements.path
                })
                .map(|x| width + x)
        };
        for (q, leaf) in leaves.iter().enumerate() {
            let Pred::Quantified {
                quantifier: Quantifier::Any,
                array: of,
                condition,
            } = leaf
            else {
                continue;
            };
            if Some(*of) != array {
                continue;
            }
            let mut all: Vec<&Pred> = (leaves.iter().enumerate())
                .filter(|(j, _)| *j != q)
                .map(|(_, leaf)| *leaf)
                .collect();
            all.extend(conjunction(Some(condition)));
            let mut key = key_columns(&bound.columns, schema, Some(i));
            let ordinary = key.len();
            for property in &elements.keys {
                let read = (bound.extractions.iter()).position(|x| {
                    x.elem && *x.path == *property.elem && x.read == Some(property.read)
                });
                let Some(x) = read else { break };
                key.push((width + x, KeyColumn::property(property)));
            }
            let k = keyed_over(&all, key, schema, Some(i));
            let bounded = !k.lower.is_empty() || !k.upper.is_empty() || k.text.is_some();
            if k.prefix.len() > ordinary
                || (k.prefix.len() == ordinary && k.key.len() > ordinary && bounded)
            {
                out.push(k);
            }
        }
    }
    out
}

/// The candidates of `bound` over `schema`.
pub(crate) fn candidates(bound: &BoundQuery, schema: &TableSchema) -> Candidates {
    let leaves = conjunction(bound.predicate.as_ref());
    let fixed = fixed_columns(&leaves);
    let sorted = matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
    let mut list = Vec::new();
    let full = keyed(&[], bound, schema, None);
    let full_order = provided(&full, bound, schema);
    list.push(Candidate {
        access: Access::FullScan { reverse: false },
        ordered: gives_order(&full_order, bound, &fixed),
    });
    let mut backward = full.clone();
    backward.reverse = true;
    if sorted && gives_order(&provided(&backward, bound, schema), bound, &fixed) {
        list.push(Candidate {
            access: Access::FullScan { reverse: true },
            ordered: true,
        });
    }
    let mut keyed_paths = Vec::new();
    for index in std::iter::once(None).chain(ordinary_indexes(schema)) {
        let mut k = keyed(&leaves, bound, schema, index);
        if let Some(i) = index {
            k.covering = covering(bound, schema, i);
        }
        let useful = !k.consumed.is_empty() || k.text.is_some();
        for reverse in [false, true] {
            let mut k = k.clone();
            k.reverse = reverse;
            let ordered = gives_order(&provided(&k, bound, schema), bound, &fixed);
            // A path that constrains nothing is a candidate only for the order it gives, or for its entries.
            let worth = useful || (sorted && ordered) || (!reverse && k.covering.is_some());
            if worth && (!reverse || (sorted && ordered)) {
                if useful && !reverse {
                    keyed_paths.push(k.clone());
                }
                list.push(Candidate {
                    access: Access::Keyed(k),
                    ordered,
                });
            }
        }
    }
    // An `or` whose branches all have a keyed path: their union.
    if let Some(Pred::Or(branches)) = bound.predicate.as_ref() {
        let mut paths = Vec::new();
        for branch in branches {
            let leaves = conjunction(Some(branch));
            let best = std::iter::once(None)
                .chain(ordinary_indexes(schema))
                .map(|index| keyed(&leaves, bound, schema, index))
                .filter(|k| !k.consumed.is_empty() || k.text.is_some())
                .max_by_key(|k| (k.prefix.len(), k.consumed.len()));
            match best {
                Some(k) => paths.push(k),
                None => {
                    paths.clear();
                    break;
                }
            }
        }
        if !paths.is_empty() {
            list.push(Candidate {
                access: Access::Union(paths),
                ordered: !sorted,
            });
        }
    }
    // An `and` of two keyed paths that constrain different leaves: their intersection, among the first four.
    let pairs: Vec<&Keyed> = keyed_paths.iter().take(4).collect();
    for (i, a) in pairs.iter().enumerate() {
        for b in &pairs[i + 1..] {
            if a.consumed.iter().any(|c| !b.consumed.contains(c))
                && b.consumed.iter().any(|c| !a.consumed.contains(c))
            {
                let ordered = gives_order(&provided(b, bound, schema), bound, &fixed);
                list.push(Candidate {
                    access: Access::Intersect(Box::new((*a).clone()), Box::new((*b).clone())),
                    ordered,
                });
            }
        }
    }
    // An `any` over the array of a multi-entry index: the union of its one path, which gives each row once.
    for k in multi_entry_paths(&leaves, bound, schema) {
        list.push(Candidate {
            access: Access::Union(vec![k]),
            ordered: !sorted,
        });
    }
    let descriptions = list.iter().map(|c| c.access.describe(schema)).collect();
    let first_keyed = list
        .iter()
        .position(|c| matches!(c.access, Access::Keyed(_)));
    let lookup = first_keyed.and_then(|at| key_lookup(bound, &list, at, list.len() == 2));
    let unlimited = matches!(
        &bound.output,
        BoundOutput::Rows { count: None, .. } | BoundOutput::Aggregate(_)
    );
    let covered = unlimited
        && !sorted
        && matches!(&list[..], [
            Candidate { access: Access::FullScan { .. }, .. },
            Candidate { access: Access::Keyed(k), .. },
        ] if k.index.is_some() && k.covering.is_some());
    Candidates {
        list,
        descriptions,
        kept: kept_columns(bound, schema),
        leaves: leaves.len(),
        first_keyed,
        lookup,
        covered,
    }
}

/// A value of a parameter as a key element of a column, or what it means for the range.
#[derive(Debug, Clone, PartialEq)]
enum Converted {
    /// A value of the column's type.
    Value(Value<'static>),
    /// No value of the column meets it: an `eq` that no row can equal, a bound beyond every value, or a null.
    Empty,
    /// Every value of the column meets it: a bound beyond every value on its other side.
    All,
}

/// The smallest `f32` above `v` and the largest below `v`, for a `v` no `f32` equals.
fn f32_around(v: f64) -> (f32, f32) {
    let f = v as f32;
    let next = |f: f32| {
        f32::from_bits(if f >= 0.0 {
            (f + 0.0).to_bits() + 1
        } else {
            f.to_bits() - 1
        })
    };
    let prev = |f: f32| {
        if f > 0.0 {
            f32::from_bits(f.to_bits() - 1)
        } else if f == 0.0 {
            -f32::from_bits(1)
        } else {
            f32::from_bits(f.to_bits() + 1)
        }
    };
    if f64::from(f) > v {
        (f, prev(f))
    } else {
        (next(f), f)
    }
}

/// The bounds of the integer type `ty`.
fn int_range(ty: &ColumnType) -> (i128, i128) {
    match ty {
        ColumnType::I8 => (i8::MIN.into(), i8::MAX.into()),
        ColumnType::I16 => (i16::MIN.into(), i16::MAX.into()),
        ColumnType::I32 => (i32::MIN.into(), i32::MAX.into()),
        ColumnType::I64 => (i64::MIN.into(), i64::MAX.into()),
        ColumnType::U8 => (0, u8::MAX.into()),
        ColumnType::U16 => (0, u16::MAX.into()),
        ColumnType::U32 => (0, u32::MAX.into()),
        _ => (0, u64::MAX.into()),
    }
}

fn int_value(ty: &ColumnType, v: i128) -> Value<'static> {
    match ty {
        ColumnType::I8 => Value::I8(v as i8),
        ColumnType::I16 => Value::I16(v as i16),
        ColumnType::I32 => Value::I32(v as i32),
        ColumnType::I64 => Value::I64(v as i64),
        ColumnType::U8 => Value::U8(v as u8),
        ColumnType::U16 => Value::U16(v as u16),
        ColumnType::U32 => Value::U32(v as u32),
        _ => Value::U64(v as u64),
    }
}

/// What a value means for a column: `side` is `None` for an `eq`, `Some(true)` for a lower bound and `Some(false)`
/// for an upper one. The exact candidates of a value that no column value equals are the column values around it:
/// the next above it for a lower bound, the next below for an upper one, always included.
fn convert(kind: &ColumnKind, value: &Value<'_>, side: Option<bool>) -> (Converted, bool) {
    let exact = |v: Value<'static>| (Converted::Value(v), false);
    // Between two values of the column: a lower bound becomes the one above, an upper one the one below, included.
    let between = |above: Option<Value<'static>>, below: Option<Value<'static>>| match side {
        None => (Converted::Empty, false),
        Some(true) => (above.map_or(Converted::Empty, Converted::Value), true),
        Some(false) => (below.map_or(Converted::Empty, Converted::Value), true),
    };
    let ty = kind.ty;
    match (ty, value) {
        (_, Value::Null) => (Converted::Empty, false),
        (
            ColumnType::I8
            | ColumnType::I16
            | ColumnType::I32
            | ColumnType::I64
            | ColumnType::U8
            | ColumnType::U16
            | ColumnType::U32
            | ColumnType::U64,
            v,
        ) => {
            let v = integer(v).expect("an integer parameter");
            let (lo, hi) = int_range(&ty);
            if v < lo {
                match side {
                    None => (Converted::Empty, false),
                    Some(true) => (Converted::All, false),
                    Some(false) => (Converted::Empty, false),
                }
            } else if v > hi {
                match side {
                    None => (Converted::Empty, false),
                    Some(true) => (Converted::Empty, false),
                    Some(false) => (Converted::All, false),
                }
            } else {
                exact(int_value(&ty, v))
            }
        }
        (ColumnType::F32, Value::F64(v)) => {
            if v.is_nan() || f64::from(*v as f32) == *v {
                exact(Value::F32(*v as f32))
            } else {
                let (above, below) = f32_around(*v);
                between(Some(Value::F32(above)), Some(Value::F32(below)))
            }
        }
        (ColumnType::F64, Value::F32(v)) => exact(Value::F64(f64::from(*v))),
        (ColumnType::Decimal { precision, scale }, Value::Decimal(d)) => {
            convert_decimal(*d, precision, scale, side)
        }
        (_, v) => exact(v.clone().into_owned()),
    }
}

/// A decimal parameter as a value of a `decimal(precision, scale)` column.
fn convert_decimal(d: Decimal, precision: u8, scale: u8, side: Option<bool>) -> (Converted, bool) {
    let limit = 10i128.pow(u32::from(precision));
    let beyond = |positive: bool| match (side, positive) {
        (None, _) => (Converted::Empty, false),
        (Some(true), true) | (Some(false), false) => (Converted::Empty, false),
        _ => (Converted::All, false),
    };
    let value = |m: i128| Value::Decimal(Decimal { mantissa: m, scale });
    if d.scale <= scale {
        match 10i128
            .checked_pow(u32::from(scale - d.scale))
            .and_then(|f| d.mantissa.checked_mul(f))
        {
            Some(m) if m.abs() < limit => (Converted::Value(value(m)), false),
            _ => beyond(d.mantissa > 0),
        }
    } else {
        let factor = 10i128.pow(u32::from(d.scale - scale));
        let (q, r) = (d.mantissa.div_euclid(factor), d.mantissa.rem_euclid(factor));
        if r == 0 {
            return if q.abs() < limit {
                (Converted::Value(value(q)), false)
            } else {
                beyond(q > 0)
            };
        }
        // Between q and q + 1 at the column's scale.
        let (below, above) = (q, q + 1);
        let fits = |m: i128| (m.abs() < limit).then(|| value(m));
        match side {
            None => (Converted::Empty, false),
            Some(true) => match fits(above) {
                Some(v) => (Converted::Value(v), true),
                None => beyond(above > 0),
            },
            Some(false) => match fits(below) {
                Some(v) => (Converted::Value(v), true),
                None => beyond(below > 0),
            },
        }
    }
}

/// A path's prefix tuples and bounds with an execution's values: `None` when no row can be in it.
#[derive(Debug, Clone)]
pub(crate) struct Ranges {
    /// The prefixes, in the order of the path's key (or the reverse of it backward).
    prefixes: Vec<Vec<Value<'static>>>,
    lower: Bound<Value<'static>>,
    upper: Bound<Value<'static>>,
    /// The value that the values of the column after the prefix start with, instead of bounds (TJ14).
    start: Option<Value<'static>>,
    /// Whether the prefix covers every column of the primary key: lookups by key.
    points: bool,
    /// Whether the prefix covers every column of the path's key.
    whole: bool,
    /// Whether the prefix and the bounds hold exactly the rows that the leaves the path consumes make true, for these
    /// values (see [`exact_order`]): then they need no filter.
    exact: bool,
}

impl Ranges {
    /// Whether the prefixes and bounds hold exactly the rows of the leaves the path consumes, for these values.
    pub(crate) fn exact(&self) -> bool {
        self.exact
    }

    /// The columns of the path's prefix that these values fix: fewer than the prefix has when a list builds more
    /// tuples than an execution takes or a key would not fit (see [`ranges`]); `None` when no row can be in them.
    pub(crate) fn used(&self) -> Option<usize> {
        self.prefixes.first().map(Vec::len)
    }

    /// How many prefix tuples the values build: each a lookup or the start of a scan.
    pub(crate) fn tuples(&self) -> usize {
        self.prefixes.len()
    }

    /// Whether the prefixes cover the primary key: lookups of at most one row each.
    pub(crate) fn points(&self) -> bool {
        self.points
    }

    /// What the ranges put on the column after each prefix: their bounds, or the start of its values.
    pub(crate) fn span(&self) -> Span<'_, 'static> {
        match &self.start {
            Some(start) => Span::StartsWith(start),
            None => Span::Bounds(self.lower.as_ref(), self.upper.as_ref()),
        }
    }

    /// The ranges of a path that no row can be in.
    fn empty() -> Ranges {
        Ranges {
            prefixes: Vec::new(),
            lower: Bound::Unbounded,
            upper: Bound::Unbounded,
            start: None,
            points: false,
            whole: false,
            exact: false,
        }
    }
}

/// Whether the elements of a key column of type `ty` order and equal exactly as the filter compares its values, so
/// that a prefix or bounds on it hold the rows its leaves make true and no others: the integers, whose parameters of
/// another width convert exactly or fall outside every value, the temporal types and `ulid`. A float, a decimal, a
/// text with its collation and the other types keep the filter.
fn exact_order(ty: &ColumnType) -> bool {
    matches!(
        ty,
        ColumnType::I8
            | ColumnType::I16
            | ColumnType::I32
            | ColumnType::I64
            | ColumnType::U8
            | ColumnType::U16
            | ColumnType::U32
            | ColumnType::U64
            | ColumnType::Date
            | ColumnType::Time
            | ColumnType::Timestamp
            | ColumnType::Duration
            | ColumnType::Ulid
    )
}

/// The tighter of two lower bounds (or, with `upper`, of two upper bounds) of a column.
fn tighter(
    kind: &ColumnKind,
    a: Bound<Value<'static>>,
    b: Bound<Value<'static>>,
    upper: bool,
) -> Bound<Value<'static>> {
    let value = |x: &Bound<Value<'static>>| match x {
        Bound::Included(v) | Bound::Excluded(v) => Some(v.clone()),
        Bound::Unbounded => None,
    };
    match (value(&a), value(&b)) {
        (None, _) => b,
        (_, None) => a,
        (Some(x), Some(y)) => match compare(kind, &x, &y).expect("not null") {
            Ordering::Equal => {
                if matches!(a, Bound::Excluded(_)) {
                    a
                } else {
                    b
                }
            }
            Ordering::Less => {
                if upper {
                    a
                } else {
                    b
                }
            }
            Ordering::Greater => {
                if upper {
                    b
                } else {
                    a
                }
            }
        },
    }
}

/// The ranges of `k` with the execution's values, with at most `max_points` prefixes ([`max_points`]); `None` when no row
/// can be in them.
pub(crate) fn ranges(
    k: &Keyed,
    kinds: &[ColumnKind],
    args: &[Arg],
    lists: &[Option<Vec<Value<'static>>>],
    max_points: usize,
) -> Option<Ranges> {
    let mut prefixes: Vec<Vec<Value<'static>>> = vec![Vec::with_capacity(k.prefix.len())];
    let mut size = 0usize;
    let mut used = 0;
    let mut exact = true;
    for (i, point) in k.prefix.iter().enumerate() {
        let (col, column) = &k.key[i];
        let kind = &kinds[*col];
        exact &= exact_order(&column.ty);
        let values: Vec<Value<'static>> = match point {
            Point::Null => vec![Value::Null],
            Point::Param(p) => match &args[*p] {
                Arg::Scalar(v) => match convert(kind, v, None).0 {
                    Converted::Value(v) => vec![v],
                    _ => return None,
                },
                Arg::List(_) => unreachable!("a scalar"),
            },
            Point::List(slot) => {
                let list = lists[*slot].as_ref()?;
                let mut out: Vec<Value<'static>> = list
                    .iter()
                    .filter_map(|v| match convert(kind, v, None).0 {
                        Converted::Value(v) => Some(v),
                        _ => None,
                    })
                    .collect();
                out.sort_by(|a, b| key_order(column, a, b));
                out.dedup_by(|a, b| key_order(column, a, b) == Ordering::Equal);
                if out.is_empty() {
                    return None;
                }
                out
            }
        };
        // A prefix that would not fit the key or that would build too many tuples stops before this column.
        let longest = values
            .iter()
            .map(|v| column.element_len(v))
            .max()
            .unwrap_or(0);
        if size + longest > MAX_KEY || prefixes.len().saturating_mul(values.len()) > max_points {
            break;
        }
        size += longest;
        if let [value] = &values[..] {
            // One value, as an `eq` gives: every prefix takes it.
            for p in &mut prefixes {
                p.push(value.clone());
            }
        } else {
            prefixes = prefixes
                .into_iter()
                .flat_map(|p| {
                    values.iter().map(move |v| {
                        let mut p = p.clone();
                        p.push(v.clone());
                        p
                    })
                })
                .collect();
        }
        used += 1;
    }
    let full_key = k.index.is_none() && used == k.key.len();
    // A prefix that stopped before its last column leaves its leaves, and the bounds, to the filter.
    exact &= used == k.prefix.len();
    let (mut lower, mut upper) = (Bound::Unbounded, Bound::Unbounded);
    let mut start = None;
    if used == k.prefix.len() && used < k.key.len() {
        // The start of the values: a null starts no value; a pattern's literal part, which its admission checked.
        if let Some(text) = k.text {
            start = match &args[text.param] {
                Arg::Scalar(Value::Null) => return None,
                Arg::Scalar(Value::String(pattern)) if text.like => {
                    Some(Value::String(literal_prefix(pattern).0.into()))
                }
                Arg::Scalar(v) => Some(v.clone().into_owned()),
                Arg::List(_) => unreachable!("a scalar"),
            };
        }
        let (col, column) = &k.key[used];
        let kind = &kinds[*col];
        // Bounds hold the rows above or below a value; an index's column that takes nulls holds them past an open side,
        // or anywhere once a bound beyond every value of the column drops out.
        if !k.lower.is_empty() || !k.upper.is_empty() {
            exact &= exact_order(&column.ty) && !column.nullable;
        }
        for (side, bounds) in [(true, &k.lower), (false, &k.upper)] {
            for (p, included) in bounds {
                let Arg::Scalar(v) = &args[*p] else {
                    unreachable!("a scalar")
                };
                let bound = match convert(kind, v, Some(side)) {
                    (Converted::Empty, _) => return None,
                    (Converted::All, _) => continue,
                    (Converted::Value(v), widened) => {
                        // A bound that does not fit with the prefix is left out: the filter applies it.
                        if size + column.element_len(&v) > MAX_KEY {
                            exact = false;
                            continue;
                        }
                        if *included || widened {
                            Bound::Included(v)
                        } else {
                            Bound::Excluded(v)
                        }
                    }
                };
                if side {
                    lower = tighter(kind, lower, bound, false);
                } else {
                    upper = tighter(kind, upper, bound, true);
                }
            }
        }
    }
    if k.reverse {
        prefixes.reverse();
    }
    Some(Ranges {
        prefixes,
        lower,
        upper,
        start,
        points: full_key,
        whole: used == k.key.len(),
        exact,
    })
}

/// The order of two values of a key column, as its index orders them.
fn key_order(column: &KeyColumn, a: &Value<'_>, b: &Value<'_>) -> Ordering {
    let mut x = Vec::new();
    let mut y = Vec::new();
    let _ = column.encode(a, &mut x);
    let _ = column.encode(b, &mut y);
    x.cmp(&y)
}

/// Costs of the planner, in units of a row decoded in sequence (document 4, *Cost model*).
pub(crate) const ROW: f64 = 1.0;
pub(crate) const ENTRY: f64 = 0.5;
pub(crate) const LOOKUP: f64 = 4.0;
/// The row of each entry of an index that does not cover the query, when the planner does not know whether the index
/// follows the order of the table. Measured with the example `planner_crossover` of the benchmark, with the pages in
/// memory: an entry and its row cost about 3 rows read in sequence when the index follows that order, since the scan keeps
/// the last leaf of the table, and about 25 when it does not.
pub(crate) const FETCH: f64 = 13.5;
/// What evaluating a query's predicate costs for each row a path filters, against the [`ROW`] of reading it (R1 of
/// `docs/reviews/queries-vectors-performance/2026-12-12-code.md`): measured on Kubuntu in memory, an equality on a
/// column costs about 12 ns against about 29 ns of reading a row of 530 bytes in sequence. With it, the crossovers that
/// the example `planner_crossover` measures there for rows of 75 to 1,500 bytes, 1.3 to 2 times those of the model
/// without it, lose most of what a wrong choice costs.
const FILTER: f64 = 0.4;
/// As [`FETCH`], of an index whose entries at both ends follow the order of the table ([`Order::Together`]), of one whose
/// rows go one way through the table, each far from the one before ([`Order::Forward`], S1 of queries-planner-io), and of
/// one whose rows jump through it, for rows of about 100 bytes. Measured in memory, the second pays up to about 8 % of the
/// rows, and the last up to about 4 %.
const NEAR_FETCH: f64 = 2.5;
const FORWARD_FETCH: f64 = 12.5;
const FAR_FETCH: f64 = 24.5;

/// What the row of an entry far from the one before costs when the leaves of the table are on the disk, in a table whose
/// leaves hold `rows` rows (S2 of queries-planner-io), for rows that jump through the table and for rows that go one way.
/// Measured on Kubuntu with the files out of memory, the scan asking the system ahead for its next pages (S4): an index in
/// another order than the table stops paying near 0.5 % of rows of 75 bytes and near 10 % of rows of 3,500, and one of
/// groups near 1.2 % and 20 %; fitted as powers of `rows`. Rows off their leaf read their run too: with rows of 6,000
/// bytes, the index that jumps through the table stops paying near 1.2 %, as if 20 rows were in a leaf, since nothing asks
/// for its runs ahead, and the index of groups near 25 %, as if one and a half were, since its runs come in the order the
/// system reads ahead. A row together with the one before costs as in memory.
fn disk_fetch(rows: f64, off_leaf: bool) -> (f64, f64) {
    let (forward, apart) = if off_leaf { (1.5, 20.0) } else { (rows, rows) };
    (2.77 * forward.powf(0.85), 5.35 * apart.powf(0.906))
}

/// The cost of a row far from the one before above which an index is worth no look, whatever the disk and the size of its
/// rows: [`disk_fetch`] of rows of about 100 bytes.
const LOOK_BELOW: f64 = 210.0;

/// What the row of an entry far from the one before costs, against [`FAR_FETCH`] or [`FORWARD_FETCH`], in a table whose
/// leaves hold `rows` rows (S3 of queries-planner-io): reading the whole table costs more for each row when they are
/// larger, while looking a row up costs about the same. Fitted to the crossovers measured with rows of about 100 bytes
/// (some 55 in a leaf, 4.4 %), 1,500 (five, 7 %) and 3,500 (two, 14 to 19 %); never more than for the first ones.
fn far_scale(rows: f64) -> f64 {
    let share = |rows: f64| rows / (rows + 6.5);
    (share(rows) / share(55.0)).min(1.0)
}
/// The cost from which a query is worth a [`Look`] at each end of its index, to tell [`NEAR_FETCH`] from [`FAR_FETCH`]:
/// 20 times that of their rows in memory.
const LOOK_FROM: f64 = 20.0 * 2.0 * Look::STEPS as f64 * (ENTRY + FAR_FETCH);
pub(crate) const SORT: f64 = 0.05;

/// What the planner chose and what it considered, for the test hook (AC-CS1, AC-CU15).
#[derive(Debug, Clone, PartialEq)]
pub struct Considered {
    pub description: String,
    pub cost: f64,
    /// Whether it gives the order asked for, so that no sort runs.
    pub ordered: bool,
    /// Whether an execution through it filters its rows with the predicate: not when its ranges hold exactly them.
    pub filtered: bool,
    pub chosen: bool,
}

/// The work of a planning (CU16): estimates made, each one unit, against its budget; and the execution's control, so
/// that a cancellation or a deadline is noticed between estimates, which may wait for a sample (ST3).
pub(crate) struct Planning<'c> {
    pub work: u64,
    pub budget: u64,
    pub control: &'c Control,
    /// Whether the budget left an estimate unmade, so that the planning kept the best plan it had found (CS8): an
    /// explanation's `search_truncated` (PE11 of the plans and explain PRD).
    pub truncated: bool,
}

impl<'c> Planning<'c> {
    /// A planning with a budget of `budget` estimates and the execution's `control`, which has made none yet.
    pub(crate) fn new(budget: u64, control: &'c Control) -> Planning<'c> {
        Planning {
            work: 0,
            budget,
            control,
            truncated: false,
        }
    }

    /// Counts one estimate: whether the budget allows it, after checking the cancellation.
    fn allow(&mut self) -> Result<bool> {
        self.control.check_cancel()?;
        if self.work >= self.budget {
            self.truncated = true;
            return Ok(false);
        }
        self.work += 1;
        Ok(true)
    }
}

/// The rows a keyed path reads, from the estimates of 7.3. Past the planning budget, the prefixes not estimated count
/// as the average of those that were.
pub(crate) fn estimate_rows(
    k: &Keyed,
    ranges: &Ranges,
    table: &dyn TableAccess<'_>,
    columns: &[super::bind::BoundColumn],
    rows: f64,
    planning: &mut Planning<'_>,
) -> Result<f64> {
    if rows == 0.0 {
        return Ok(rows);
    }
    if k.multi_entry {
        return entries_read(k, ranges, table, rows, planning);
    }
    let mut fraction = 1.0;
    let used = ranges.prefixes.first().map_or(0, Vec::len);
    if used > 0 {
        let mut total = 0.0;
        let mut estimated = 0usize;
        for prefix in &ranges.prefixes {
            if !planning.allow()? {
                break;
            }
            estimated += 1;
            let pairs: Vec<(&str, Value<'_>)> = prefix
                .iter()
                .enumerate()
                .map(|(i, v)| (columns[k.key[i].0].name.as_str(), v.reborrow()))
                .collect();
            let condition = if pairs.len() == 1 {
                let (column, value) = pairs.into_iter().next().expect("one");
                Condition::Equal { column, value }
            } else {
                Condition::EqualColumns(pairs)
            };
            total += table.estimate(&condition)?.rows;
        }
        // Without any estimate, the planning budget spent, the path counts as reading the whole table.
        fraction = if estimated == 0 {
            1.0
        } else {
            (total / estimated as f64 * ranges.prefixes.len() as f64 / rows).min(1.0)
        };
    }
    if used < k.key.len()
        && (!matches!(ranges.lower, Bound::Unbounded) || !matches!(ranges.upper, Bound::Unbounded))
        && planning.allow()?
    {
        let column = columns[k.key[used].0].name.as_str();
        let range = table.estimate(&Condition::Range {
            column,
            lower: ranges.lower.clone(),
            upper: ranges.upper.clone(),
        })?;
        fraction *= (range.rows / rows).min(1.0);
    } else if let Some(start) = &ranges.start
        && used < k.key.len()
        && planning.allow()?
    {
        let column = columns[k.key[used].0].name.as_str();
        fraction *= (table.estimate_prefix(column, start)?.rows / rows).min(1.0);
    }
    Ok(fraction * rows)
}

/// The entries a keyed path through a multi-entry index reads (TJ23 of the text and JSON conditions PRD), from the
/// statistics of its entries, as [`estimate_rows`] estimates the rows of another path: each prefix with the bounds or
/// the start of the values of the key column after it, those not estimated past the planning budget counting as the
/// average of those that were. Without any estimate, the planning budget spent, every row of the table.
fn entries_read(
    k: &Keyed,
    ranges: &Ranges,
    table: &dyn TableAccess<'_>,
    rows: f64,
    planning: &mut Planning<'_>,
) -> Result<f64> {
    let index = k.index_name.as_deref().expect("the path of an index");
    let used = ranges.prefixes.first().map_or(0, Vec::len);
    let (lower, upper, start) = if used < k.key.len() {
        (
            ranges.lower.clone(),
            ranges.upper.clone(),
            ranges.start.clone(),
        )
    } else {
        (Bound::Unbounded, Bound::Unbounded, None)
    };
    let mut total = 0.0;
    let mut estimated = 0usize;
    for prefix in &ranges.prefixes {
        if !planning.allow()? {
            break;
        }
        estimated += 1;
        let condition = EntryCondition::Values {
            prefix,
            lower: lower.clone(),
            upper: upper.clone(),
            start: start.clone(),
        };
        total += table.estimate_entries(index, &condition)?.rows;
    }
    Ok(match estimated {
        0 if !ranges.prefixes.is_empty() => rows,
        0 => 0.0,
        _ => total / estimated as f64 * ranges.prefixes.len() as f64,
    })
}

/// The chosen access path of an execution, with its values.
pub(crate) struct Chosen {
    /// The candidate chosen, by its position in the [`Candidates`].
    pub at: usize,
    pub ranges: Vec<Ranges>,
    pub ordered: bool,
    /// Whether the execution filters the rows: unless the path is keyed, consumes every leaf of the predicate's
    /// top-level conjunction and its ranges are exact (step 3 of the query overhead work).
    pub filter: bool,
    pub considered: Vec<Considered>,
}

/// Plans an execution: the values of every candidate, then the cheapest, or the one `forced` names (the test hook
/// that runs every alternative, AC-CS1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn choose(
    candidates: &Candidates,
    bound: &BoundQuery,
    table: &dyn TableAccess<'_>,
    args: &[Arg],
    lists: &[Option<Vec<Value<'static>>>],
    planning: &mut Planning<'_>,
    forced: Option<usize>,
    explain: bool,
) -> Result<Chosen> {
    let kinds = &bound.kinds;
    let max_points = max_points(planning.control.budgets.max_lookup_points);
    let limit = row_limit(bound, args);
    let sorted = matches!(&bound.output, BoundOutput::Rows { sort, .. } if !sort.is_empty());
    // `Candidates::lookup` repeats the rules below for a lookup by the primary key: change them together.
    // Whether the keyed candidate `c`, with these ranges, is certainly the best: no row, one row by its primary key or
    // at most one by a unique index's key that parameters fix (a null one gives no range), or the rows of the limit
    // in the order asked for with nothing left to filter.
    let is_certain = |c: &Candidate, k: &Keyed, r: &Ranges, empty: bool| {
        let unique_point = k.unique
            && r.whole
            && r.prefixes.len() == 1
            && k.prefix.iter().all(|p| matches!(p, Point::Param(_)));
        let one_point = (r.points && r.prefixes.len() == 1) || unique_point;
        let bounded = k.consumed.len() == candidates.leaves && c.ordered && limit.is_some();
        empty || one_point || bounded
    };
    // The search below takes the first keyed candidate that is certainly the best; when the first keyed candidate is,
    // it is chosen without the values of the others, which an execution outside the test hooks does not show.
    if forced.is_none()
        && !explain
        && let Some(at) = candidates.first_keyed
    {
        let c = &candidates.list[at];
        let Access::Keyed(k) = &c.access else {
            unreachable!("a keyed candidate")
        };
        let (r, empty) = match ranges(k, kinds, args, lists, max_points) {
            Some(r) => (r, false),
            None => (Ranges::empty(), true),
        };
        // The entries of an index against the full scan, the only other candidate: with one prefix they cost a lookup
        // and an entry for each of at most every row, `LOOKUP + n * ENTRY` with `n <= rows`, against `rows * ROW`, so
        // past `LOOKUP / (ROW - ENTRY)` rows the search below chooses them whatever its estimate of `n`, which this
        // skips. It estimates only while its planning budget allows it.
        let cheaper = |table: &dyn TableAccess<'_>| -> Result<bool> {
            let rows = table.row_count()? as f64;
            Ok(rows * ROW > LOOKUP + rows * ENTRY)
        };
        let take = is_certain(c, k, &r, empty)
            || (candidates.covered
                && r.prefixes.len() == 1
                && planning.work < planning.budget
                && cheaper(table)?);
        if take {
            return Ok(Chosen {
                at,
                filter: needs_filter(candidates, at, std::slice::from_ref(&r)),
                ranges: vec![r],
                ordered: c.ordered,
                considered: Vec::new(),
            });
        }
    }
    let mut options: Vec<(Option<f64>, Vec<Ranges>, bool, bool)> =
        Vec::with_capacity(candidates.list.len());
    // First the values of each candidate, and whether one is certainly the best.
    let mut certain = None;
    for (i, c) in candidates.list.iter().enumerate() {
        let paths: Vec<&Keyed> = match &c.access {
            Access::FullScan { .. } => Vec::new(),
            Access::Keyed(k) => vec![k],
            Access::Union(ks) => ks.iter().collect(),
            Access::Intersect(a, b) => vec![a, b],
        };
        let mut all = Vec::with_capacity(paths.len());
        let mut empty = false;
        for k in &paths {
            match ranges(k, kinds, args, lists, max_points) {
                Some(r) => all.push(r),
                None => {
                    empty = true;
                    all.push(Ranges::empty());
                }
            }
        }
        let empty = match &c.access {
            Access::Union(_) => all.iter().all(|r| r.prefixes.is_empty()),
            _ => empty,
        };
        if certain.is_none()
            && let Access::Keyed(k) = &c.access
            && is_certain(c, k, &all[0], empty)
        {
            certain = Some(i);
        }
        options.push((if empty { Some(0.0) } else { None }, all, c.ordered, empty));
    }
    if candidates.list.len() == 1 {
        certain = Some(0);
    }
    let chosen = match forced {
        Some(i) => i.min(candidates.list.len() - 1),
        None => match certain {
            Some(i) => i,
            None => {
                // The costs, from the estimates.
                let rows = table.row_count()? as f64;
                let mut best = (0, f64::INFINITY);
                for (i, c) in candidates.list.iter().enumerate() {
                    let cost = match options[i].0 {
                        Some(cost) => cost,
                        None if planning.work >= planning.budget && i > 0 => {
                            planning.truncated = true;
                            continue;
                        }
                        None => {
                            let columns = &bound.columns;
                            let r = &options[i].1;
                            // The predicate's cost over the rows the path reads, when it filters them.
                            let filter =
                                if bound.predicate.is_some() && needs_filter(candidates, i, r) {
                                    FILTER
                                } else {
                                    0.0
                                };
                            let total = |read, input: f64| {
                                filtered_total(read, filter, input, limit, sorted, c.ordered)
                            };
                            let mut cost =
                                |k, r| keyed_cost(k, r, table, columns, rows, &mut *planning);
                            match &c.access {
                                Access::FullScan { .. } => total(rows * ROW, rows),
                                Access::Keyed(k) => {
                                    let (read, fetched, input) = cost(k, &r[0])?;
                                    let at = |read| total(read, input);
                                    let read = looked_cost(
                                        k,
                                        &r[0],
                                        table,
                                        (read, fetched),
                                        best.1,
                                        at,
                                        planning,
                                    )?;
                                    total(read, input)
                                }
                                Access::Union(ks) => {
                                    let (mut sum, mut input) = (0.0, 0.0);
                                    for (k, r) in ks.iter().zip(r) {
                                        let (read, _, rows) = cost(k, r)?;
                                        sum += read;
                                        input += rows;
                                    }
                                    total(sum, input)
                                }
                                Access::Intersect(a, b) => {
                                    let (read_a, _, rows_a) = cost(a, &r[0])?;
                                    let (read_b, _, rows_b) = cost(b, &r[1])?;
                                    total(read_a + read_b, rows_a.min(rows_b))
                                }
                            }
                        }
                    };
                    options[i].0 = Some(cost);
                    if cost < best.1 {
                        best = (i, cost);
                    }
                }
                best.0
            }
        },
    };
    // The considered paths are written only for the test hook, not at every execution.
    let considered = if explain {
        candidates
            .list
            .iter()
            .enumerate()
            .map(|(i, c)| Considered {
                description: candidates.descriptions[i].clone(),
                cost: options[i].0.unwrap_or(f64::NAN),
                ordered: c.ordered,
                filtered: needs_filter(candidates, i, &options[i].1),
                chosen: i == chosen,
            })
            .collect()
    } else {
        Vec::new()
    };
    let (_, ranges, ordered, _) = options.swap_remove(chosen);
    Ok(Chosen {
        at: chosen,
        filter: needs_filter(candidates, chosen, &ranges),
        ranges,
        ordered,
        considered,
    })
}

/// Whether an execution of the candidate at `at`, with `ranges`, filters its rows: unless it is keyed, it consumes every
/// leaf of the predicate's top-level conjunction and its ranges, the only ones a keyed path has, are exact. The
/// execution and the test hook's list both answer with it.
fn needs_filter(candidates: &Candidates, at: usize, ranges: &[Ranges]) -> bool {
    match (&candidates.list[at].access, ranges) {
        (Access::Keyed(k), [r]) => !(k.consumed.len() == candidates.leaves && r.exact),
        _ => true,
    }
}

/// The cost of reading a keyed path: its lookups or its rows, and for an index the row of each entry unless it covers;
/// how many of those rows it counts, each at [`FETCH`]; and how many rows it reads, which a filter evaluates.
fn keyed_cost(
    k: &Keyed,
    r: &Ranges,
    table: &dyn TableAccess<'_>,
    columns: &[super::bind::BoundColumn],
    rows: f64,
    planning: &mut Planning<'_>,
) -> Result<(f64, f64, f64)> {
    let starts = r.prefixes.len() as f64 * LOOKUP;
    if r.prefixes.is_empty() || r.points {
        return Ok((starts, 0.0, r.prefixes.len() as f64));
    }
    let n = estimate_rows(k, r, table, columns, rows, planning)?;
    Ok(match (k.index, &k.covering) {
        (None, _) => (starts + n * ROW, 0.0, n),
        (Some(_), Some(_)) => (starts + n * ENTRY, 0.0, n),
        (Some(_), None) => (starts + n * (ENTRY + FETCH), n, n),
    })
}

/// `read`, the cost that [`keyed_cost`] gave for a keyed path that fetches `fetched` rows, with what their fetches cost as
/// the entries at both ends of its index tell it, when that decides whether its `total` is less than `best`, the cheapest
/// before it: with about 4 % to a third of the rows against the full scan. Otherwise it looks at nothing. Both ends,
/// because an index may follow the order of the table only in a part, as that of the date of the last change does in the
/// rows that never changed.
fn looked_cost(
    k: &Keyed,
    r: &Ranges,
    table: &dyn TableAccess<'_>,
    (read, fetched): (f64, f64),
    best: f64,
    total: impl Fn(f64) -> f64,
    planning: &mut Planning<'_>,
) -> Result<f64> {
    let Some(index) = &k.index_name else {
        return Ok(read);
    };
    let with = |fetch: f64| read + fetched * (fetch - FETCH);
    // An index that pays even with its rows on the disk, or not even with them together, is worth no look.
    let (near, far) = (with(NEAR_FETCH), with(LOOK_BELOW * (1.0 + FILTER)));
    if best < LOOK_FROM || total(near) >= best || total(far) < best || !planning.allow()? {
        return Ok(read);
    }
    let (mut order, mut rows, mut disk, mut off_leaf) =
        (Order::Together, Vec::new(), (0, 0), false);
    for end in [false, true] {
        let mut look = Look::default();
        for at in 0..r.prefixes.len().min(Look::STEPS) {
            let at = if end { r.prefixes.len() - 1 - at } else { at };
            let reverse = k.reverse != end;
            table.look_at_index(index, &r.prefixes[at], r.span(), reverse, &mut look)?;
            if look.is_over() {
                break;
            }
        }
        // The worse end decides.
        match look.order() {
            None => return Ok(read),
            Some(Order::Together) => {}
            Some(Order::Forward) if order == Order::Together => order = Order::Forward,
            Some(Order::Forward) => {}
            Some(Order::Apart) => order = Order::Apart,
        }
        rows.extend(look.rows_per_leaf());
        off_leaf |= look.off_leaf();
        match look.on_disk() {
            Some(true) => disk.0 += 1,
            Some(false) => disk.1 += 1,
            None => {}
        }
    }
    let rows = match rows.as_slice() {
        [] => None,
        rows => Some(rows.iter().sum::<f64>() / rows.len() as f64),
    };
    let (forward, apart) = if disk.0 > disk.1 {
        // Measured against a full scan that filtered its rows, which now pays [`FILTER`] for each: so that the
        // crossovers on the disk stay those measured.
        let (forward, apart) = disk_fetch(rows.unwrap_or(55.0), off_leaf);
        (forward * (1.0 + FILTER), apart * (1.0 + FILTER))
    } else {
        let scale = rows.map_or(1.0, far_scale);
        (FORWARD_FETCH * scale, FAR_FETCH * scale)
    };
    Ok(match order {
        Order::Together => near,
        Order::Forward => with(forward),
        Order::Apart => with(apart),
    })
}

// --- Sources ---

/// The rows of the whole table.
struct FullScan<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    reverse: bool,
    rows: Option<Rows<'t>>,
}

impl<'t> Source<'t> for FullScan<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        next_by_slot(self, control)
    }

    fn next_into(&mut self, control: &mut Control, slot: &mut RawRow<'t>) -> Result<bool> {
        let rows = match &mut self.rows {
            Some(rows) => rows,
            None => {
                let rows = self
                    .table
                    .range(
                        &[],
                        Span::Bounds(Bound::Unbounded, Bound::Unbounded),
                        self.reverse,
                    )
                    .map_err(|e| control.store_error(e))?;
                self.rows.insert(rows)
            }
        };
        match refill(rows, slot) {
            Ok(true) => {
                control.examine()?;
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(error) => Err(control.store_error(error)),
        }
    }
}

/// What a keyed path is scanning now.
enum Current<'t> {
    None,
    Rows(Rows<'t>),
    /// The rows of an index that does not cover the query: each is an entry and its row, two decoded (CU16).
    Through(Rows<'t>),
    Entries(Entries<'t>),
}

/// The rows of a keyed path: its lookups by key, or its ranges one after another.
struct KeyedScan<'t> {
    table: Rc<dyn TableAccess<'t> + 't>,
    index: Option<Arc<str>>,
    covering: bool,
    reverse: bool,
    ranges: Ranges,
    next: usize,
    current: Current<'t>,
}

impl<'t> Source<'t> for KeyedScan<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        next_by_slot(self, control)
    }

    fn next_into(&mut self, control: &mut Control, slot: &mut RawRow<'t>) -> Result<bool> {
        loop {
            let found = match &mut self.current {
                Current::Rows(rows) | Current::Through(rows) => refill(rows, slot),
                Current::Entries(entries) => match entries.next() {
                    Some(Ok(entry)) => {
                        *slot = RawRow::Entry(entry);
                        Ok(true)
                    }
                    Some(Err(error)) => Err(error),
                    None => Ok(false),
                },
                Current::None => Ok(false),
            };
            match found {
                Ok(true) => {
                    if matches!(self.current, Current::Through(_)) {
                        control.examine()?;
                    }
                    control.examine()?;
                    return Ok(true);
                }
                Err(error) => return Err(control.store_error(error)),
                Ok(false) => {}
            }
            let Some(prefix) = self.ranges.prefixes.get(self.next) else {
                return Ok(false);
            };
            self.next += 1;
            control.tick()?;
            if self.ranges.points {
                self.current = Current::None;
                match self.table.get(prefix).map_err(|e| control.store_error(e))? {
                    Some(row) => {
                        control.examine()?;
                        *slot = RawRow::Table(row);
                        return Ok(true);
                    }
                    None => continue,
                }
            }
            let span = self.ranges.span();
            self.current = match &self.index {
                None => Current::Rows(
                    self.table
                        .range(prefix, span, self.reverse)
                        .map_err(|e| control.store_error(e))?,
                ),
                Some(index) if self.covering => Current::Entries(
                    self.table
                        .index_entries(index, prefix, span, self.reverse)
                        .map_err(|e| control.store_error(e))?,
                ),
                Some(index) => Current::Through(
                    self.table
                        .index_rows(index, prefix, span, self.reverse)
                        .map_err(|e| control.store_error(e))?,
                ),
            };
        }
    }
}

/// The bytes a union or an intersection keeps in memory for each key beyond its encoded bytes.
const KEY_OVERHEAD: u64 = 32;

/// Where a union or an intersection goes past the memory budget: with a place to spill, a key set ([`KeySet`]) takes
/// over its rows; without one, it fails with limit exceeded (CU17).
struct Overflow {
    kept: KeptColumns,
    spill: Option<SpillPlace>,
}

impl Overflow {
    /// Whether keeping `bytes` more would pass the budget of `control` with a place to spill: then the key set takes
    /// over, else the bytes are reserved, which fails past the budget.
    fn spills(&self, bytes: u64, control: &Control) -> bool {
        self.spill.is_some()
            && control.memory().saturating_add(bytes) > control.budgets.memory_bytes
    }

    /// The memory reserved for the keys a union or an intersection keeps in memory: given back when a key set takes
    /// them over, before it reserves its own for them, so that the two never count at once and the key set can spill
    /// as soon as it passes the budget.
    fn reserved_for(keys: &HashSet<Vec<u8>>) -> u64 {
        keys.iter().map(|key| key.len() as u64 + KEY_OVERHEAD).sum()
    }

    /// A key set that gives its rows in the order they come, failing at the path of the scan as the sets in memory do.
    fn key_set<'t>(&self, combine: Combine, control: &Control) -> KeySet<'t> {
        KeySet::new(
            combine,
            KeyOrder::Arrival,
            self.kept.clone(),
            control.budgets,
            self.spill.clone(),
            control.scan_path.as_ref().into(),
        )
    }
}

/// The rows of several paths, each row once: in memory, the first time each key comes; past the memory budget, the rest
/// through a key set that gives them in the same order (CU17).
struct Union<'t> {
    sources: Vec<(Box<dyn Source<'t> + 't>, Columns)>,
    at: usize,
    seen: HashSet<Vec<u8>>,
    overflow: Overflow,
    /// The rows of the key set that took over, once it did.
    spilled: Option<KeyRows<'t>>,
}

impl<'t> Union<'t> {
    /// Hands the keys given so far, `row` of the current path, whose key is new, and the rows of the paths left to a key
    /// set, and reads its first row. A failure leaves the union half handed over: its cursor fails every later read
    /// with misuse, so that nothing reads it again.
    fn spill(&mut self, row: RawRow<'t>, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let mut set = self.overflow.key_set(Combine::Union, control);
        let seen = std::mem::take(&mut self.seen);
        control.release(Overflow::reserved_for(&seen));
        for key in seen {
            set.push_key(GIVEN, &key, control)?;
        }
        let (_, columns) = &self.sources[self.at];
        set.push(self.at, columns, &row, control)?;
        drop(row);
        for (input, (source, columns)) in self.sources.iter_mut().enumerate().skip(self.at) {
            while let Some(row) = source.next(control)? {
                set.push(input, columns, &row, control)?;
            }
        }
        self.at = self.sources.len();
        self.sources.clear();
        self.spilled.insert(set.finish(control)?).next(control)
    }
}

impl<'t> Source<'t> for Union<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if let Some(rows) = &mut self.spilled {
            return rows.next(control);
        }
        while let Some((source, columns)) = self.sources.get_mut(self.at) {
            match source.next(control)? {
                Some(row) => {
                    let mut key = Vec::new();
                    self.overflow.kept.encode(columns, &row, &mut key);
                    // Only the keys it keeps use memory: a row seen before costs nothing more.
                    if !self.seen.contains(&key) {
                        let bytes = key.len() as u64 + KEY_OVERHEAD;
                        if self.overflow.spills(bytes, control) {
                            return self.spill(row, control);
                        }
                        control.reserve(bytes)?;
                        self.seen.insert(key);
                        return Ok(Some(owned_row(row, columns)));
                    }
                }
                None => self.at += 1,
            }
        }
        Ok(None)
    }
}

/// A row of a union as table rows or owned values in the order of the schema, so that every row of a union reads the
/// same way; an entry's copy keeps the stored bytes of its included cosine vectors, with their stored norms
/// ([`kept_bytes`], NV6 of the vector kernels PRD).
fn owned_row<'t>(row: RawRow<'t>, columns: &Columns) -> RawRow<'t> {
    match (row, columns) {
        (RawRow::Entry(entry), Columns::Entry(map)) => {
            let mut kept = Vec::new();
            let values = (map.iter().enumerate())
                .map(|(position, &at)| {
                    if at == usize::MAX {
                        return Value::Null;
                    }
                    let value = entry.value(at).expect("a column of the entry").into_owned();
                    if let Some(stored) = kept_bytes(&value, entry.stored_bytes(at)) {
                        kept.push((position, stored.into()));
                    }
                    value
                })
                .collect();
            RawRow::Owned(values, kept)
        }
        (row, _) => row,
    }
}

/// The rows of the second path whose primary key the first one gives too, in the second path's order: the first path's
/// keys in memory, or past the memory budget both paths through a key set that keeps that order (CU17).
struct Intersect<'t> {
    first: Option<(Box<dyn Source<'t> + 't>, Columns)>,
    second: Box<dyn Source<'t> + 't>,
    second_columns: Columns,
    keys: HashSet<Vec<u8>>,
    overflow: Overflow,
    /// The rows of the key set that took over, once it did.
    spilled: Option<KeyRows<'t>>,
}

impl<'t> Intersect<'t> {
    /// Hands the first path's keys so far, `row` and the rest of the first path, and the second path to a key set. A
    /// failure leaves the intersection half handed over: its cursor fails every later read with misuse, so that nothing
    /// reads it again.
    fn spill(
        &mut self,
        first: &mut (Box<dyn Source<'t> + 't>, Columns),
        row: RawRow<'t>,
        control: &mut Control,
    ) -> Result<()> {
        let mut set = self
            .overflow
            .key_set(Combine::Intersect { inputs: 2 }, control);
        let keys = std::mem::take(&mut self.keys);
        control.release(Overflow::reserved_for(&keys));
        for key in keys {
            set.push_key(0, &key, control)?;
        }
        let (source, columns) = first;
        set.push(0, columns, &row, control)?;
        drop(row);
        while let Some(row) = source.next(control)? {
            set.push(0, columns, &row, control)?;
        }
        while let Some(row) = self.second.next(control)? {
            set.push(1, &self.second_columns, &row, control)?;
        }
        self.spilled = Some(set.finish(control)?);
        Ok(())
    }
}

impl<'t> Source<'t> for Intersect<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        if let Some(mut first) = self.first.take() {
            let mut key = Vec::new();
            while let Some(row) = first.0.next(control)? {
                self.overflow.kept.encode(&first.1, &row, &mut key);
                let bytes = key.len() as u64 + KEY_OVERHEAD;
                if self.overflow.spills(bytes, control) {
                    self.spill(&mut first, row, control)?;
                    break;
                }
                control.reserve(bytes)?;
                self.keys.insert(std::mem::take(&mut key));
            }
        }
        if let Some(rows) = &mut self.spilled {
            return rows.next(control);
        }
        let mut key = Vec::new();
        while let Some(row) = self.second.next(control)? {
            self.overflow
                .kept
                .encode(&self.second_columns, &row, &mut key);
            if self.keys.contains(&key) {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }
}

/// The source of a keyed path and how its rows hold the columns.
pub(crate) fn keyed_source<'t>(
    k: &Keyed,
    ranges: Ranges,
    table: &Rc<dyn TableAccess<'t> + 't>,
    rows: &Arc<RowColumns>,
) -> (Box<dyn Source<'t> + 't>, Columns) {
    let columns = match &k.covering {
        Some(map) => Columns::Entry(map.clone()),
        None => Columns::Table(Arc::clone(rows)),
    };
    let source = KeyedScan {
        table: Rc::clone(table),
        index: k.index_name.clone(),
        covering: k.covering.is_some(),
        reverse: k.reverse,
        ranges,
        next: 0,
        current: Current::None,
    };
    (Box::new(source), columns)
}

/// The source of the chosen path over `table`, and how its rows hold the columns, table rows read with `rows`; a union
/// or an intersection spills to `folder`, the store's, when it has one.
pub(crate) fn source<'t>(
    chosen: Chosen,
    candidates: &Candidates,
    table: Rc<dyn TableAccess<'t> + 't>,
    rows: &Arc<RowColumns>,
    folder: Option<&Path>,
    control: &mut Control,
) -> (Box<dyn Source<'t> + 't>, Columns) {
    let mut ranges = chosen.ranges.into_iter();
    let overflow = || Overflow {
        kept: candidates.kept.clone(),
        spill: folder.map(|folder| SpillPlace {
            folder: folder.to_path_buf(),
        }),
    };
    match &candidates.list[chosen.at].access {
        Access::FullScan { reverse } => (
            Box::new(FullScan {
                table,
                reverse: *reverse,
                rows: None,
            }),
            Columns::Table(Arc::clone(rows)),
        ),
        Access::Keyed(k) => keyed_source(k, ranges.next().expect("its ranges"), &table, rows),
        Access::Union(ks) => {
            let sources = (ks.iter().enumerate())
                .map(|(at, k)| {
                    let (source, columns) =
                        keyed_source(k, ranges.next().expect("its ranges"), &table, rows);
                    (measured_input(source, control, at), columns)
                })
                .collect();
            (
                Box::new(Union {
                    sources,
                    at: 0,
                    seen: HashSet::new(),
                    overflow: overflow(),
                    spilled: None,
                }),
                Columns::Table(Arc::clone(rows)),
            )
        }
        Access::Intersect(a, b) => {
            let (first, first_columns) =
                keyed_source(a, ranges.next().expect("its ranges"), &table, rows);
            let first = (measured_input(first, control, 0), first_columns);
            let (second, second_columns) =
                keyed_source(b, ranges.next().expect("its ranges"), &table, rows);
            let second = measured_input(second, control, 1);
            (
                Box::new(Intersect {
                    first: Some(first),
                    second,
                    second_columns: second_columns.clone(),
                    keys: HashSet::new(),
                    overflow: overflow(),
                    spilled: None,
                }),
                second_columns,
            )
        }
    }
}

/// Whether the aggregates are all `count(*)` without a filter, which the table's row count answers.
pub(crate) fn counts_rows(bound: &BoundQuery) -> bool {
    matches!(&bound.output, BoundOutput::Aggregate(aggregates)
        if bound.predicate.is_none()
            && aggregates.iter().all(|a| a.func == AggregateFn::Count && a.col.is_none()))
}
