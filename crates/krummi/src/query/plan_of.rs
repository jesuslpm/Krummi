//! A query's chosen path written as a plan (PE9 of the plans and explain PRD): the inverse of lowering
//! ([`lower`](super::lower)), so that the plan of an explanation, prepared, takes the route its query takes.
//!
//! The plan has the shape of a query's chain: an optional `project`; then an `aggregate`, or an optional `limit` over
//! an optional `sort`; then an optional `filter`; then the access path. A full scan is a whole `table_scan`; a keyed
//! path of the primary key a `table_scan` with its interval, and one of an index an `index_scan`, under a `key_lookup`
//! when the index does not hold every column the query reads; a union or an intersection is the `key_lookup` of a
//! `key_union` or a `key_intersect` of the scans of its paths. The `filter` keeps the leaves of the predicate's top-level
//! conjunction that the interval does not express: all of them over a union, an intersection, a full scan, or an
//! interval whose values fix fewer columns than its prefix has. A `nearest` is the `key_lookup` of the columns above it
//! over a `nearest` of its filter's rows, which give its vector column and the primary key (VQ8).

use std::collections::{BTreeSet, HashMap};

use crate::table::TableSchema;

use super::bind::{Bound as BoundQuery, Pred};
use super::model::{
    Aggregate, ColumnRef, Distance, Expr, Limit, Nearest, NodePaths, Operand, Output, ParamRef,
    Place, Projected, Query, SortKey,
};
use super::operators::{
    EqValue, NameRef, Op, Operator, Pinned, Plan, Range, RangeBound, Scan, ScanDir, TableRef,
};
use super::plan::{Access, Candidates, Chosen, KeyLookup, Keyed, Point};

/// The path an execution of a query reads, as its explanation writes it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Way {
    /// The table's row count answers its aggregates (PE8): a whole `table_scan` that is not read.
    RowCount,
    /// The candidate at `at`; for each of its keyed paths, the columns of its prefix that the values fix, `None` for all
    /// of them.
    Candidate { at: usize, used: Vec<Option<usize>> },
}

impl Way {
    /// The path a query with values takes: its lookup by the primary key, which needs no choice, or else the path the
    /// planner chose, with the columns of each prefix its values fix.
    pub(crate) fn taken(lookup: Option<&KeyLookup>, chosen: Option<&Chosen>) -> Way {
        match (lookup, chosen) {
            (Some(lookup), _) => Way::Candidate {
                at: lookup.at,
                used: Vec::new(),
            },
            (None, Some(chosen)) => Way::Candidate {
                at: chosen.at,
                used: chosen.ranges.iter().map(|r| r.used()).collect(),
            },
            (None, None) => unreachable!("a query with values takes a lookup or a chosen path"),
        }
    }
}

/// What a plan writes over its access path, from its root down.
enum Layer<'q> {
    Project(&'q [Projected]),
    Limit(&'q Limit),
    Sort(&'q [SortKey]),
    Nearest(&'q Nearest),
    Aggregate(&'q [Aggregate]),
    Filter(Box<Expr>),
}

/// The access path a plan writes. Each keyed path comes with the columns of its prefix the values fix, `None` for all
/// of them, as [`Way::Candidate`] gives them.
enum ReadPath<'c> {
    /// A `table_scan` of the whole primary key, backward when `reverse`.
    Whole {
        reverse: bool,
    },
    Keyed(&'c Keyed, Option<usize>),
    Union(Vec<(&'c Keyed, Option<usize>)>),
    Intersect([(&'c Keyed, Option<usize>); 2]),
}

/// Where the operators and expressions of a query's plan are in the query (CU19): for each operator, the path of the
/// query's node it stands for, the access path's for every operator of the access path, and for each aggregate and each
/// expression of a filter, its own path in the query. The plan's paths are relative to its document, the query's to
/// its statement.
#[derive(Debug, Clone, Default)]
pub(crate) struct QueryPaths(Vec<(String, String)>);

impl QueryPaths {
    /// The query's path of the plan's `path`, or of its nearest ancestor that has one; `None` outside the plan's root.
    pub(crate) fn of(&self, path: &str) -> Option<&str> {
        let mut at = path;
        loop {
            if let Some((_, query)) = self.0.iter().find(|(plan, _)| plan == at) {
                return Some(query);
            }
            at = &at[..at.rfind('/')?];
        }
    }
}

struct Writer<'a> {
    query: &'a Query,
    /// The paths of the query's nodes, and where the plan's places are in the query.
    nodes: NodePaths,
    paths: QueryPaths,
    schema: &'a TableSchema,
    /// The table's columns, in schema order.
    names: Vec<&'a str>,
    /// The parameter of each `in`'s list slot.
    lists: HashMap<usize, usize>,
    /// The columns the plan's scans and lookups read, and the indexes it scans.
    read: BTreeSet<String>,
    indexes: BTreeSet<String>,
    /// Whether it scans a multi-entry index.
    multi_entry: bool,
    order: u32,
}

/// `query`, normalized, bound as `bound` to `schema`, with its path `way` among its `candidates`, written as a plan.
pub(crate) fn plan_of(
    query: &Query,
    bound: &BoundQuery,
    schema: &TableSchema,
    candidates: &Candidates,
    way: &Way,
) -> Plan {
    plan_and_paths(query, bound, schema, candidates, way).0
}

/// [`plan_of`], with where its operators and expressions are in `query` ([`QueryPaths`]).
pub(crate) fn plan_and_paths(
    query: &Query,
    bound: &BoundQuery,
    schema: &TableSchema,
    candidates: &Candidates,
    way: &Way,
) -> (Plan, QueryPaths) {
    let mut lists = HashMap::new();
    if let Some(pred) = &bound.predicate {
        in_params(pred, &mut lists);
    }
    let mut writer = Writer {
        query,
        nodes: query.chain.paths(),
        paths: QueryPaths::default(),
        schema,
        names: bound.columns.iter().map(|c| c.name.as_str()).collect(),
        lists,
        read: BTreeSet::new(),
        indexes: BTreeSet::new(),
        multi_entry: false,
        order: 0,
    };
    let refs_at = writer.place("/refs/0".to_owned());
    let access = match way {
        Way::RowCount => ReadPath::Whole { reverse: false },
        Way::Candidate { at, used } => {
            let used = |i: usize| used.get(i).copied().flatten();
            match &candidates.list[*at].access {
                Access::FullScan { reverse } => ReadPath::Whole { reverse: *reverse },
                Access::Keyed(k) => ReadPath::Keyed(k, used(0)),
                Access::Union(ks) => {
                    ReadPath::Union(ks.iter().enumerate().map(|(i, k)| (k, used(i))).collect())
                }
                Access::Intersect(a, b) => ReadPath::Intersect([(a, used(0)), (b, used(1))]),
            }
        }
    };
    let layers = writer.layers(&access);
    let needed = writer.needed(&layers, matches!(way, Way::RowCount));
    let root = writer.op(&layers, &access, &needed, "/root".to_owned());
    for name in schema.primary_key() {
        writer.read.insert((*name).to_owned());
    }
    let mut columns: Vec<Pinned> = (writer.read.iter())
        .map(|name| Pinned {
            id: schema.column(name).expect("a column of the table").id,
            name: name.clone(),
            at: Place::default(),
        })
        .collect();
    columns.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    let mut indexes: Vec<Pinned> = (writer.indexes.iter())
        .map(|name| Pinned {
            id: (schema.index(name).map(|i| i.id))
                .or_else(|| schema.vector_index(name).map(|v| v.id))
                .expect("an index of the table"),
            name: name.clone(),
            at: Place::default(),
        })
        .collect();
    indexes.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    let plan = Plan {
        refs: vec![TableRef {
            table: query.table.clone(),
            id: schema.table_id(),
            schema_state: schema.schema_state(),
            schema_version: u64::from(schema.version()),
            columns,
            indexes,
            at: refs_at,
        }],
        params: query.params.clone(),
        root,
        multi_entry: writer.multi_entry,
    };
    (plan, writer.paths)
}

/// The parameter of each `in`'s list slot in `pred`.
fn in_params(pred: &Pred, out: &mut HashMap<usize, usize>) {
    match pred {
        Pred::In { param, list, .. } => {
            out.insert(*list, *param);
        }
        Pred::Not(arg) | Pred::Quantified { condition: arg, .. } => in_params(arg, out),
        Pred::And(args) | Pred::Or(args) => args.iter().for_each(|a| in_params(a, out)),
        Pred::Cmp { .. } | Pred::Text { .. } | Pred::IsNull { .. } | Pred::Exists { .. } => {}
    }
}

/// The columns an expression reads, by name.
fn expr_columns<'q>(e: &'q Expr, out: &mut BTreeSet<&'q str>) {
    match e {
        Expr::And { args, .. } | Expr::Or { args, .. } => {
            args.iter().for_each(|a| expr_columns(a, out))
        }
        Expr::Not { arg, .. } => expr_columns(arg, out),
        leaf => {
            // An element operand reads the column of its quantifier's array, which is there already.
            out.extend((leaf.operand().filter(|o| !o.elem)).map(|o| o.col.name.as_str()));
            if let Expr::Quantified { condition, .. } = leaf {
                expr_columns(condition, out);
            }
        }
    }
}

impl<'a> Writer<'a> {
    fn place(&mut self, path: String) -> Place {
        self.order += 1;
        Place::new(path, self.order)
    }

    /// Notes that the plan's `path` stands for the query's `query`, unless the query has no place for it.
    fn stands_for(&mut self, path: &str, query: Option<&str>) {
        if let Some(query) = query.filter(|q| !q.is_empty()) {
            (self.paths.0).push((path.to_owned(), query.to_owned()));
        }
    }

    fn column(&mut self, name: &str, path: String) -> ColumnRef {
        ColumnRef {
            name: name.to_owned(),
            at: self.place(path),
        }
    }

    /// `o` with its column at `{path}/col`, or its element at `{path}/elem`.
    fn operand(&mut self, o: &Operand, path: &str) -> Operand {
        let member = if o.elem { "elem" } else { "col" };
        let holder = o.distance.as_ref().map(|_| self.place(path.to_owned()));
        let col = self.column(&o.col.name, format!("{path}/{member}"));
        // A distance after its column, with the places of the plan's document (VQ12).
        let distance = (o.distance.as_ref().zip(holder)).map(|(d, holder)| Distance {
            metric: d.metric,
            metric_at: self.place(format!("{path}/distance/metric")),
            to: self.param(d.to.index, format!("{path}/distance/to")),
            holder,
            key: d.key,
        });
        Operand {
            col,
            distance,
            ..o.clone()
        }
    }

    fn param(&mut self, index: usize, path: String) -> ParamRef {
        ParamRef {
            index,
            at: self.place(path),
        }
    }

    /// The layers of the chain over `access`, from the root down: the filter keeps the leaves the access does not
    /// express.
    fn layers(&self, access: &ReadPath<'_>) -> Vec<Layer<'a>> {
        let chain = &self.query.chain;
        let mut layers = Vec::new();
        match &chain.output {
            Output::Rows {
                sort,
                limit,
                project,
                nearest,
            } => {
                if let Some(columns) = project {
                    layers.push(Layer::Project(columns));
                }
                if let Some(nearest) = nearest {
                    layers.push(Layer::Nearest(nearest));
                }
                if let Some(limit) = limit {
                    layers.push(Layer::Limit(limit));
                }
                if let Some(keys) = sort {
                    layers.push(Layer::Sort(keys));
                }
            }
            Output::Aggregate(aggregates) => layers.push(Layer::Aggregate(aggregates)),
        }
        if let Some(filter) = &chain.filter {
            let consumed: &[usize] = match access {
                ReadPath::Keyed(k, used) if used.is_none_or(|u| u >= k.prefix.len()) => &k.consumed,
                _ => &[],
            };
            let leaves: Vec<&Expr> = match &filter.predicate {
                Expr::And { args, .. } => args.iter().collect(),
                other => vec![other],
            };
            let left: Vec<Expr> = (leaves.into_iter().enumerate())
                .filter(|(i, _)| !consumed.contains(i))
                .map(|(_, e)| e.clone())
                .collect();
            let predicate = match <[Expr; 1]>::try_from(left) {
                Ok([one]) => Some(one),
                Err(left) if left.is_empty() => None,
                Err(args) => Some(Expr::And {
                    args,
                    at: Place::default(),
                }),
            };
            if let Some(predicate) = predicate {
                layers.push(Layer::Filter(Box::new(predicate)));
            }
        }
        layers
    }

    /// The columns the access gives, in schema order: those the layers read, or every column when the rows are the
    /// result without a projection; none for the row count.
    fn needed(&self, layers: &[Layer<'_>], row_count: bool) -> Vec<String> {
        if row_count {
            return Vec::new();
        }
        let mut names: BTreeSet<&str> = BTreeSet::new();
        let mut projected = false;
        let mut aggregated = false;
        for layer in layers {
            match layer {
                Layer::Project(columns) => {
                    projected = true;
                    names.extend(columns.iter().map(|c| c.col.col.name.as_str()));
                }
                Layer::Sort(keys) => names.extend(keys.iter().map(|k| k.col.col.name.as_str())),
                Layer::Nearest(n) => {
                    names.insert(n.col.col.name.as_str());
                }
                Layer::Aggregate(aggregates) => {
                    aggregated = true;
                    names.extend(
                        aggregates
                            .iter()
                            .filter_map(|a| a.col.as_ref())
                            .map(|c| c.col.name.as_str()),
                    );
                }
                Layer::Filter(e) => expr_columns(e, &mut names),
                Layer::Limit(_) => {}
            }
        }
        (self.names.iter())
            .filter(|n| (!projected && !aggregated) || names.contains(**n))
            .map(|n| (*n).to_owned())
            .collect()
    }

    fn op(
        &mut self,
        layers: &[Layer<'_>],
        access: &ReadPath<'_>,
        needed: &[String],
        path: String,
    ) -> Operator {
        let at = self.place(path.clone());
        let Some((layer, rest)) = layers.split_first() else {
            let scan = self.nodes.scan.clone();
            self.stands_for(&path, Some(&scan));
            return self.access(access, needed, path, at);
        };
        let node = match layer {
            Layer::Project(_) => self.nodes.project.clone(),
            Layer::Limit(_) => self.nodes.limit.clone(),
            Layer::Sort(_) => self.nodes.sort.clone(),
            Layer::Nearest(_) => self.nodes.nearest.clone(),
            Layer::Aggregate(_) => self.nodes.aggregate.clone(),
            Layer::Filter(_) => self.nodes.filter.clone(),
        };
        self.stands_for(&path, node.as_deref());
        let op = match layer {
            Layer::Project(columns) => {
                let columns = (columns.iter().enumerate())
                    .map(|(i, c)| match &c.alias {
                        None => Projected::column(
                            self.column(&c.col.col.name, format!("{path}/columns/{i}")),
                        ),
                        Some((name, _)) => {
                            let at = format!("{path}/columns/{i}");
                            Projected {
                                col: self.operand(&c.col, &at),
                                alias: Some((name.clone(), self.place(format!("{at}/as")))),
                            }
                        }
                    })
                    .collect();
                Op::Project {
                    columns,
                    input: Box::new(self.op(rest, access, needed, format!("{path}/input"))),
                }
            }
            Layer::Limit(limit) => {
                let limit = Limit {
                    count: (limit.count.as_ref())
                        .map(|p| self.param(p.index, format!("{path}/count"))),
                    offset: (limit.offset.as_ref())
                        .map(|p| self.param(p.index, format!("{path}/offset"))),
                };
                Op::Limit {
                    limit,
                    input: Box::new(self.op(rest, access, needed, format!("{path}/input"))),
                }
            }
            Layer::Sort(keys) => {
                let keys = (keys.iter().enumerate())
                    .map(|(i, k)| SortKey {
                        col: self.operand(&k.col, &format!("{path}/keys/{i}")),
                        ..k.clone()
                    })
                    .collect();
                Op::Sort {
                    keys,
                    input: Box::new(self.op(rest, access, needed, format!("{path}/input"))),
                }
            }
            Layer::Nearest(n) => {
                // The `key_lookup` of the columns above, then the `nearest` of the rows that pass, which reads its
                // vector column, the primary key and the filter's columns.
                let below = format!("{path}/input");
                let nearest_at = self.place(below.clone());
                self.stands_for(&below, node.as_deref());
                let col = self.operand(&n.col, &below);
                let k = self.param(n.k.index, format!("{below}/k"));
                let mut names: BTreeSet<&str> = self.schema.primary_key().into_iter().collect();
                names.insert(n.col.col.name.as_str());
                for layer in rest {
                    if let Layer::Filter(e) = layer {
                        expr_columns(e, &mut names);
                    }
                }
                let read: Vec<String> = (self.names.iter())
                    .filter(|c| names.contains(**c))
                    .map(|c| (*c).to_owned())
                    .collect();
                let input = self.op(rest, access, &read, format!("{below}/input"));
                // The vector index its search goes through, which `refs` pins (VQ6, VQ8).
                let index = super::bind::nearest_index(self.schema, n).map(|v| {
                    self.indexes.insert(v.name.clone());
                    NameRef {
                        name: v.name.clone(),
                        at: self.place(format!("{below}/index")),
                    }
                });
                let nearest = Operator {
                    op: Op::Nearest {
                        col,
                        k,
                        index,
                        input: Box::new(input),
                    },
                    at: nearest_at,
                };
                let table = NameRef {
                    name: self.query.table.clone(),
                    at: self.place(format!("{path}/table")),
                };
                let cols = (needed.iter().enumerate())
                    .map(|(i, c)| self.column(c, format!("{path}/cols/{i}")))
                    .collect();
                self.read.extend(needed.iter().cloned());
                Op::KeyLookup {
                    table,
                    cols,
                    input: Box::new(nearest),
                }
            }
            Layer::Aggregate(aggregates) => {
                let aggregates = (aggregates.iter().enumerate())
                    .map(|(i, a)| {
                        let base = format!("{path}/aggregates/{i}");
                        self.stands_for(&base, Some(&a.at.path));
                        Aggregate {
                            func: a.func,
                            at: self.place(base.clone()),
                            col: (a.col.as_ref()).map(|c| self.operand(c, &base)),
                            name: a.name.clone(),
                            name_at: self.place(format!("{base}/as")),
                        }
                    })
                    .collect();
                Op::Aggregate {
                    aggregates,
                    input: Box::new(self.op(rest, access, needed, format!("{path}/input"))),
                }
            }
            Layer::Filter(e) => {
                let predicate = self.placed(e, format!("{path}/predicate"));
                Op::Filter {
                    predicate,
                    input: Box::new(self.op(rest, access, needed, format!("{path}/input"))),
                }
            }
        };
        Operator { op, at }
    }

    /// `e` with the places of the plan's document.
    fn placed(&mut self, e: &Expr, path: String) -> Expr {
        let at = self.place(path.clone());
        self.stands_for(&path, Some(&e.at().path));
        match e {
            Expr::Cmp { op, col, value, .. } => Expr::Cmp {
                op: *op,
                col: self.operand(col, &path),
                value: self.param(value.index, format!("{path}/value")),
                at,
            },
            Expr::In { col, values, .. } => Expr::In {
                col: self.operand(col, &path),
                values: self.param(values.index, format!("{path}/values")),
                at,
            },
            Expr::Text { op, col, value, .. } => Expr::Text {
                op: *op,
                col: self.operand(col, &path),
                value: self.param(value.index, format!("{path}/value")),
                at,
            },
            Expr::IsNull { col, .. } => Expr::IsNull {
                col: self.operand(col, &path),
                at,
            },
            Expr::Exists { col, .. } => Expr::Exists {
                col: self.operand(col, &path),
                at,
            },
            Expr::And { args, .. } | Expr::Or { args, .. } => {
                let args = (args.iter().enumerate())
                    .map(|(i, a)| self.placed(a, format!("{path}/args/{i}")))
                    .collect();
                match e {
                    Expr::And { .. } => Expr::And { args, at },
                    _ => Expr::Or { args, at },
                }
            }
            Expr::Not { arg, .. } => Expr::Not {
                arg: Box::new(self.placed(arg, format!("{path}/arg"))),
                at,
            },
            Expr::Quantified {
                quantifier,
                array,
                condition,
                ..
            } => Expr::Quantified {
                quantifier: *quantifier,
                array: self.operand(array, &path),
                condition: Box::new(self.placed(condition, format!("{path}/where"))),
                at,
            },
        }
    }

    /// The access path at `path`, whose operator is at `at`, giving the `needed` columns.
    fn access(
        &mut self,
        access: &ReadPath<'_>,
        needed: &[String],
        path: String,
        at: Place,
    ) -> Operator {
        let primary: Vec<String> = (self.schema.primary_key().iter())
            .map(|name| (*name).to_owned())
            .collect();
        let lookup = |w: &mut Self, input: Operator, path: &str, at: Place| {
            let table = NameRef {
                name: w.query.table.clone(),
                at: w.place(format!("{path}/table")),
            };
            let cols = (needed.iter().enumerate())
                .map(|(i, c)| w.column(c, format!("{path}/cols/{i}")))
                .collect();
            w.read.extend(needed.iter().cloned());
            Operator {
                op: Op::KeyLookup {
                    table,
                    cols,
                    input: Box::new(input),
                },
                at,
            }
        };
        match access {
            ReadPath::Whole { reverse } => {
                let range = Range::whole(self.place(format!("{path}/ranges/0")));
                self.scan(None, vec![range], *reverse, needed, path, at)
            }
            ReadPath::Keyed(k, used) if k.index.is_some() && k.covering.is_none() => {
                let input = format!("{path}/input");
                let input_at = self.place(input.clone());
                let range = self.range(k, *used, format!("{input}/ranges/0"));
                let scan = self.scan(
                    k.index_name.as_deref(),
                    vec![range],
                    k.reverse,
                    &primary,
                    input,
                    input_at,
                );
                lookup(self, scan, &path, at)
            }
            ReadPath::Keyed(k, used) => {
                let range = self.range(k, *used, format!("{path}/ranges/0"));
                self.scan(
                    k.index_name.as_deref(),
                    vec![range],
                    k.reverse,
                    needed,
                    path,
                    at,
                )
            }
            ReadPath::Union(_) | ReadPath::Intersect(_) => {
                let paths: Vec<(&Keyed, Option<usize>)> = match access {
                    ReadPath::Union(paths) => paths.clone(),
                    ReadPath::Intersect(paths) => paths.to_vec(),
                    _ => unreachable!("a key set"),
                };
                let set = format!("{path}/input");
                let set_at = self.place(set.clone());
                let inputs = (paths.iter().enumerate())
                    .map(|(i, (k, used))| {
                        let input = format!("{set}/inputs/{i}");
                        let input_at = self.place(input.clone());
                        let range = self.range(k, *used, format!("{input}/ranges/0"));
                        self.scan(
                            k.index_name.as_deref(),
                            vec![range],
                            k.reverse,
                            &primary,
                            input,
                            input_at,
                        )
                    })
                    .collect();
                let op = match access {
                    ReadPath::Union(_) => Op::KeyUnion { inputs },
                    _ => Op::KeyIntersect { inputs },
                };
                let set = Operator { op, at: set_at };
                lookup(self, set, &path, at)
            }
        }
    }

    /// A `table_scan`, or an `index_scan` of `index`, at `path` with `ranges`, giving `cols`.
    fn scan(
        &mut self,
        index: Option<&str>,
        ranges: Vec<Range>,
        reverse: bool,
        cols: &[String],
        path: String,
        at: Place,
    ) -> Operator {
        let name = match index {
            Some(index) => {
                self.indexes.insert(index.to_owned());
                let definition = self.schema.index(index).expect("an index of the table");
                let mut ids: Vec<_> = definition.key.iter().map(|k| k.id).collect();
                // A multi-entry index's JSON column and included columns are in `refs` too (TJ14).
                if let Some(elements) = &definition.elements {
                    ids.push(elements.id);
                    ids.extend(definition.included.iter().map(|c| c.id));
                    self.multi_entry = true;
                }
                for id in ids {
                    let column = (self.schema.columns().iter())
                        .find(|c| c.id == id)
                        .expect("a column of the index");
                    self.read.insert(column.name.clone());
                }
                index.to_owned()
            }
            None => self.query.table.clone(),
        };
        let source = NameRef {
            name,
            at: self.place(format!(
                "{path}/{}",
                if index.is_some() { "index" } else { "table" }
            )),
        };
        let cols: Vec<ColumnRef> = (cols.iter().enumerate())
            .map(|(i, c)| self.column(c, format!("{path}/cols/{i}")))
            .collect();
        self.read.extend(cols_names(&cols));
        let scan = Scan {
            source,
            ranges,
            dir: if reverse {
                ScanDir::Backward
            } else {
                ScanDir::Forward
            },
            cols,
        };
        let op = match index {
            Some(_) => Op::IndexScan(scan),
            None => Op::TableScan(scan),
        };
        Operator { op, at }
    }

    /// The interval of `k` at `path`: the first `used` columns of its prefix (all, when `None`), and its bounds, or the
    /// value or pattern its next column starts with, when it keeps every column of its prefix.
    fn range(&mut self, k: &Keyed, used: Option<usize>, path: String) -> Range {
        let at = self.place(path.clone());
        let n = used.unwrap_or(k.prefix.len()).min(k.prefix.len());
        let eq = (k.prefix[..n].iter().enumerate())
            .map(|(i, point)| match point {
                Point::Param(p) => EqValue::Param(self.param(*p, format!("{path}/eq/{i}"))),
                Point::List(slot) => {
                    let param = self.lists[slot];
                    EqValue::Param(self.param(param, format!("{path}/eq/{i}")))
                }
                Point::Null => EqValue::IsNull(self.place(format!("{path}/eq/{i}"))),
            })
            .collect();
        let mut bounds = |side: &str, bounds: &[(usize, bool)]| -> Vec<RangeBound> {
            if n < k.prefix.len() {
                return Vec::new();
            }
            (bounds.iter().enumerate())
                .map(|(i, (p, inclusive))| RangeBound {
                    value: self.param(*p, format!("{path}/{side}/{i}/value")),
                    inclusive: *inclusive,
                })
                .collect()
        };
        let lower = bounds("lower", &k.lower);
        let upper = bounds("upper", &k.upper);
        let (mut prefix, mut like_prefix) = (None, None);
        if let Some(text) = k.text.filter(|_| n == k.prefix.len()) {
            let (member, side) = if text.like {
                ("like_prefix", &mut like_prefix)
            } else {
                ("prefix", &mut prefix)
            };
            *side = Some(self.param(text.param, format!("{path}/{member}")));
        }
        Range {
            eq,
            lower,
            upper,
            prefix,
            like_prefix,
            at,
        }
    }
}

fn cols_names(cols: &[ColumnRef]) -> Vec<String> {
    cols.iter().map(|c| c.name.clone()).collect()
}
