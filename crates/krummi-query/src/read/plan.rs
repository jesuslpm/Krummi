//! The structure phase of `plan/1` documents (PE2–PE6, PE22 and the table of the plans' codes of the plans and explain
//! PRD): `refs` in its form, the operators with their members, the intervals, the budgets of nodes, depth and ranges,
//! and the names of tables, indexes and read columns against `refs`; and the statement of an execution document, a
//! query or, from `execution/1.1` on, a plan. As for queries, the first failure in reading order wins.

use krummi::query::{
    ColumnRef, EqValue, NameRef, Op, Operator, Param, Pinned, Place, Plan, Query, Range,
    RangeBound, Scan, ScanDir, TableRef,
};
use krummi::{Detail, DocumentCode};

use super::{Reader, Refs, text};
use crate::json::{self, Json, Node};
use crate::version::{self, EXECUTION_OF_PLANS, Kind, Version};

/// The statement of an execution document.
pub(crate) enum StatementDoc {
    Query(Query),
    Plan(Plan),
}

impl StatementDoc {
    /// The declarations of its parameters.
    pub(crate) fn params(&self) -> &[Param] {
        match self {
            StatementDoc::Query(q) => &q.params,
            StatementDoc::Plan(p) => &p.params,
        }
    }
}

/// The members of a `refs` entry, all required, in Krummi's order (PE2).
const REF_MEMBERS: &[&str] = &[
    "table",
    "id",
    "schema_state",
    "schema_version",
    "columns",
    "indexes",
];

/// The names of the operators, for `unknown_op`.
const OPERATORS: &str = "table_scan, index_scan, key_lookup, filter, project, sort, limit, aggregate, top_k, key_union or key_intersect";

impl Reader<'_> {
    /// The statement of an execution document of `version` (`None` when its own `krummi` failed) at `path`: a plan
    /// when its `krummi` names one, which needs `execution/1.1` (PE22), else a query.
    pub(crate) fn statement(
        &mut self,
        node: &Node,
        path: &str,
        version: Option<Version>,
    ) -> Option<StatementDoc> {
        let krummi = match &node.value {
            Json::Object(members) => members.iter().find(|(n, _)| n == "krummi").map(|(_, v)| v),
            _ => None,
        };
        let plan_kind = krummi.and_then(|k| match &k.value {
            Json::String(t) if version::kind_named(t) == Some(Kind::Plan.name()) => Some((t, k)),
            _ => None,
        });
        let Some((t, k)) = plan_kind else {
            return self.query(node, path).map(StatementDoc::Query);
        };
        let plan = self.plan(node, path);
        if version.is_some_and(|v| v < EXECUTION_OF_PLANS) {
            let needed = version::written(Kind::Execution, EXECUTION_OF_PLANS);
            self.fault(
                k.order,
                DocumentCode::UnsupportedVersion,
                &format!("{path}/krummi"),
                text(&format!(
                    "{}; a plan from {needed} on",
                    version::expected(Kind::Query)
                )),
                Some(Detail::Text(t.as_str().into())),
                format!("a {t} statement needs {needed}"),
            );
            return None;
        }
        plan.map(StatementDoc::Plan)
    }

    /// Reads a `plan/1` document's object at `path` (`""` or `/statement`).
    pub(crate) fn plan(&mut self, node: &Node, path: &str) -> Option<Plan> {
        const MEMBERS: &[&str] = &["krummi", "refs", "params", "root"];
        let top = self.object(node, path, MEMBERS, MEMBERS)?;
        let kind_ok = self.kind(&top, Kind::Plan).is_some();
        let table_refs = top
            .get("refs")
            .and_then(|n| self.table_refs(n, &top.at("refs")));
        let params = top
            .get("params")
            .and_then(|n| self.params(n, &top.at("params")));
        let mut refs = Refs::default();
        let root = top
            .get("root")
            .and_then(|n| self.operator(n, &top.at("root"), 1, &mut refs));
        if let Some(order) = refs.over_ranges {
            let budget = self.budgets.ranges;
            self.fault(
                order,
                DocumentCode::TooManyRanges,
                "",
                text(&format!("at most {budget} entries in ranges")),
                text(&format!("{} entries", refs.ranges)),
                format!(
                    "the plan has {} entries in its ranges, more than its budget of {budget}",
                    refs.ranges
                ),
            );
        }
        let params = params?;
        // A tree that failed did not collect all its references: its failure is the document's.
        let root = root?;
        self.param_uses(&params, &refs, "plan");
        if let Some([table]) = table_refs.as_deref() {
            self.check_names(table, &refs);
        }
        if !kind_ok {
            return None;
        }
        Some(Plan {
            refs: table_refs?,
            params,
            root,
        })
    }

    /// `refs`: exactly one table in 17.2.
    fn table_refs(&mut self, node: &Node, path: &str) -> Option<Vec<TableRef>> {
        let items = self.array(node, path)?;
        if items.len() != 1 {
            let order = items.get(1).map_or(node.order, |i| i.order);
            self.fault(
                order,
                DocumentCode::InvalidRefs,
                path,
                text("exactly one table"),
                text(&format!("{} tables", items.len())),
                format!("refs has {} tables, not one", items.len()),
            );
        }
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            match self.table_ref(item, &format!("{path}/{i}")) {
                Some(r) => out.push(r),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    fn table_ref(&mut self, node: &Node, path: &str) -> Option<TableRef> {
        let o = self.object(node, path, REF_MEMBERS, REF_MEMBERS)?;
        let table = o
            .get("table")
            .and_then(|n| self.table_name(n, &o.at("table")));
        let id = o.get("id").and_then(|n| self.refs_identity(n, &o.at("id")));
        let schema_state = o
            .get("schema_state")
            .and_then(|n| self.refs_identity(n, &o.at("schema_state")));
        let schema_version = o
            .get("schema_version")
            .and_then(|n| self.schema_version(n, &o.at("schema_version")));
        let columns = o
            .get("columns")
            .and_then(|n| self.pinned(n, &o.at("columns")));
        let indexes = o
            .get("indexes")
            .and_then(|n| self.pinned(n, &o.at("indexes")));
        Some(TableRef {
            table: table?,
            id: id?,
            schema_state: schema_state?,
            schema_version: schema_version?,
            columns: columns?,
            indexes: indexes?,
            at: Place::new(path, node.order),
        })
    }

    /// An identity or a state of `refs`: 16 lowercase hexadecimal digits (CU5), else `invalid_refs`.
    fn refs_identity(&mut self, node: &Node, path: &str) -> Option<u64> {
        let parsed = match &node.value {
            Json::String(s)
                if s.len() == 16
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                u64::from_str_radix(s, 16).ok()
            }
            _ => None,
        };
        if parsed.is_none() {
            let found = match &node.value {
                Json::String(s) => Detail::Text(s.as_str().into()),
                _ => Detail::Json(crate::json_text(node).into()),
            };
            self.fault(
                node.order,
                DocumentCode::InvalidRefs,
                path,
                text("16 lowercase hexadecimal digits"),
                Some(found),
                format!("{path} is not an identity of 16 lowercase hexadecimal digits"),
            );
        }
        parsed
    }

    /// A `schema_version`: a non-negative integer, else `invalid_refs`.
    fn schema_version(&mut self, node: &Node, path: &str) -> Option<u64> {
        let parsed = match &node.value {
            Json::Number(t) if !t.contains(['.', 'e', 'E', '-']) => t.parse().ok(),
            _ => None,
        };
        if parsed.is_none() {
            self.fault(
                node.order,
                DocumentCode::InvalidRefs,
                path,
                text("a non-negative integer"),
                Some(Detail::Json(crate::json_text(node).into())),
                format!("{path} is not a non-negative integer"),
            );
        }
        parsed
    }

    /// The `columns` or `indexes` of a `refs` entry: an object of identities by name, kept in the order of the names'
    /// bytes.
    fn pinned(&mut self, node: &Node, path: &str) -> Option<Vec<Pinned>> {
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, path, "an object");
            return None;
        };
        let mut out = Vec::with_capacity(members.len());
        let mut ok = true;
        for (name, value) in members {
            let at = format!("{path}/{}", json::escape(name));
            match self.refs_identity(value, &at) {
                Some(id) => out.push(Pinned {
                    name: name.clone(),
                    id,
                    at: Place::new(at, value.order),
                }),
                None => ok = false,
            }
        }
        out.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        ok.then_some(out)
    }

    /// The names that the operators use against `refs` (PE2, `invalid_refs`): each `table` is its table, each
    /// `index` one of its indexes and each name of `cols` one of its columns, and each of its indexes is used. Whether it
    /// has exactly the columns of PE2 needs the catalog, which says which columns are the keys': the binding checks it.
    fn check_names(&mut self, table: &TableRef, refs: &Refs) {
        let fault = |this: &mut Self, at: &Place, expected: String, found: &str| {
            this.fault(
                at.order,
                DocumentCode::InvalidRefs,
                &at.path,
                Some(Detail::Text(expected.into())),
                Some(Detail::Text(found.into())),
                format!("{found} at {} is not in refs", at.path),
            );
        };
        for t in &refs.tables {
            if t.name != table.table {
                fault(
                    self,
                    &t.at,
                    format!("the table of refs, {}", table.table),
                    &t.name,
                );
            }
        }
        let indexes: Vec<&str> = table.indexes.iter().map(|p| p.name.as_str()).collect();
        for i in &refs.indexes {
            if !indexes.contains(&i.name.as_str()) {
                let expected = format!("an index of refs: {}", indexes.join(", "));
                fault(self, &i.at, expected, &i.name);
            }
        }
        for p in &table.indexes {
            if !refs.indexes.iter().any(|i| i.name == p.name) {
                self.fault(
                    p.at.order,
                    DocumentCode::InvalidRefs,
                    &p.at.path,
                    text("an index that the plan uses"),
                    Some(Detail::Text(p.name.as_str().into())),
                    format!(
                        "refs pins the index {}, which the plan does not use",
                        p.name
                    ),
                );
            }
        }
        let columns: Vec<&str> = table.columns.iter().map(|p| p.name.as_str()).collect();
        for c in &refs.read {
            if !columns.contains(&c.name.as_str()) {
                let expected = format!("a column of refs: {}", columns.join(", "));
                fault(self, &c.at, expected, &c.name);
            }
        }
    }

    /// A name of a table or an index.
    fn name_ref(&mut self, node: &Node, path: &str) -> Option<NameRef> {
        let name = self.string(node, path)?;
        Some(NameRef {
            name: name.to_owned(),
            at: Place::new(path, node.order),
        })
    }

    /// The `cols` of a scan, which may be empty, or of a lookup, which may not.
    fn read_cols(
        &mut self,
        node: &Node,
        path: &str,
        refs: &mut Refs,
        empty: bool,
    ) -> Option<Vec<ColumnRef>> {
        let cols = self.names(node, path, refs, empty, "named")?;
        refs.read.extend(cols.iter().cloned());
        Some(cols)
    }

    fn dir(&mut self, node: &Node, path: &str) -> Option<ScanDir> {
        match self.string(node, path)? {
            "forward" => Some(ScanDir::Forward),
            "backward" => Some(ScanDir::Backward),
            other => {
                self.fault(
                    node.order,
                    DocumentCode::InvalidOption,
                    path,
                    text("forward or backward"),
                    Some(Detail::Text(other.into())),
                    format!("dir cannot be {other}"),
                );
                None
            }
        }
    }

    /// The `ranges` of a scan: a non-empty list of intervals, each counted in the `ranges` budget.
    fn ranges(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<Range>> {
        let items = self.list(node, path, "interval")?;
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            refs.ranges += 1;
            if refs.ranges > self.budgets.ranges && refs.over_ranges.is_none() {
                refs.over_ranges = Some(item.order);
            }
            match self.range(item, &format!("{path}/{i}"), refs) {
                Some(r) => out.push(r),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// An interval (PE6): `eq`, `lower` and `upper`, each optional and never empty.
    fn range(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Range> {
        let o = self.object(node, path, &["eq", "lower", "upper"], &[])?;
        let eq = match o.get("eq") {
            None => Some(Vec::new()),
            Some(n) => self.eq_values(n, &o.at("eq"), refs),
        };
        let lower = match o.get("lower") {
            None => Some(Vec::new()),
            Some(n) => self.bounds(n, &o.at("lower"), refs),
        };
        let upper = match o.get("upper") {
            None => Some(Vec::new()),
            Some(n) => self.bounds(n, &o.at("upper"), refs),
        };
        Some(Range {
            eq: eq?,
            lower: lower?,
            upper: upper?,
            at: Place::new(path, node.order),
        })
    }

    fn eq_values(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<EqValue>> {
        let items = self.list(node, path, "value")?;
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            match self.eq_value(item, &format!("{path}/{i}"), refs) {
                Some(v) => out.push(v),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// An element of `eq`: `{"param": i}`, or `{"is_null": true}`, whose member is `true` or `invalid_option`.
    fn eq_value(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<EqValue> {
        let is_null = match &node.value {
            Json::Object(members) => members.iter().any(|(n, _)| n == "is_null"),
            _ => false,
        };
        if !is_null {
            return self.param_ref(node, path, refs).map(EqValue::Param);
        }
        let o = self.object(node, path, &["is_null"], &["is_null"])?;
        let value = o.get("is_null")?;
        if value.value == Json::Bool(true) {
            return Some(EqValue::IsNull(Place::new(path, node.order)));
        }
        self.fault(
            value.order,
            DocumentCode::InvalidOption,
            &o.at("is_null"),
            text("true"),
            Some(Detail::Json(crate::json_text(value).into())),
            "is_null can only be true",
        );
        None
    }

    /// The `lower` or `upper` of an interval: a non-empty list of `{"value": {"param": i}, "inclusive": bool}`.
    fn bounds(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<RangeBound>> {
        let items = self.list(node, path, "bound")?;
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}/{i}");
            let Some(o) = self.object(item, &at, &["value", "inclusive"], &["value", "inclusive"])
            else {
                ok = false;
                continue;
            };
            let value = o
                .get("value")
                .and_then(|v| self.param_ref(v, &o.at("value"), refs));
            let inclusive = match o.get("inclusive") {
                None => None,
                Some(Node {
                    value: Json::Bool(b),
                    ..
                }) => Some(*b),
                Some(other) => {
                    self.wrong_kind(other, &o.at("inclusive"), "a boolean");
                    None
                }
            };
            match (value, inclusive) {
                (Some(value), Some(inclusive)) => out.push(RangeBound { value, inclusive }),
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// An operator at `at` with its inputs (PE3); `depth` counts its nesting with the expressions for the `depth`
    /// budget, and each operator and expression counts in the `nodes` budget.
    fn operator(&mut self, node: &Node, at: &str, depth: u64, refs: &mut Refs) -> Option<Operator> {
        self.count_node(node);
        if !self.depth(node, at, depth) {
            return None;
        }
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, at, "an operator");
            return None;
        };
        let Some(op_node) = members.iter().find(|(n, _)| n == "op").map(|(_, v)| v) else {
            self.object(node, at, &["op"], &["op"]);
            return None;
        };
        let op_at = format!("{at}/op");
        let name = self.string(op_node, &op_at)?;
        let (allowed, required): (&[&str], &[&str]) = match name {
            "table_scan" => (&["op", "table", "ranges", "dir", "cols"], &[]),
            "index_scan" => (&["op", "index", "ranges", "dir", "cols"], &[]),
            "key_lookup" => (&["op", "table", "cols", "input"], &[]),
            "filter" => (&["op", "predicate", "input"], &[]),
            "project" => (&["op", "columns", "input"], &[]),
            "sort" => (&["op", "keys", "input"], &[]),
            "limit" => (&["op", "count", "offset", "input"], &["op", "input"]),
            "aggregate" => (&["op", "aggregates", "input"], &[]),
            "top_k" => (
                &["op", "keys", "k", "offset", "input"],
                &["op", "keys", "k", "input"],
            ),
            "key_union" | "key_intersect" => (&["op", "inputs"], &[]),
            other => {
                self.fault(
                    op_node.order,
                    DocumentCode::UnknownOp,
                    &op_at,
                    text(OPERATORS),
                    Some(Detail::Text(other.into())),
                    format!("unknown operator {other}"),
                );
                return None;
            }
        };
        // Every member is required but the optional ones of `limit` and `top_k`.
        let required = if required.is_empty() {
            allowed
        } else {
            required
        };
        self.removed(op_node, &op_at, name);
        let o = self.object(node, at, allowed, required)?;
        let input = |this: &mut Self, refs: &mut Refs| {
            o.get("input")
                .and_then(|n| this.operator(n, &o.at("input"), depth + 1, refs))
                .map(Box::new)
        };
        let op = match name {
            "table_scan" | "index_scan" => {
                let member = if name == "table_scan" {
                    "table"
                } else {
                    "index"
                };
                let source = o.get(member).and_then(|n| self.name_ref(n, &o.at(member)));
                if let Some(source) = &source {
                    let names = if name == "table_scan" {
                        &mut refs.tables
                    } else {
                        &mut refs.indexes
                    };
                    names.push(source.clone());
                }
                let ranges = o
                    .get("ranges")
                    .and_then(|n| self.ranges(n, &o.at("ranges"), refs));
                let dir = o.get("dir").and_then(|n| self.dir(n, &o.at("dir")));
                let cols = o
                    .get("cols")
                    .and_then(|n| self.read_cols(n, &o.at("cols"), refs, true));
                let scan = Scan {
                    source: source?,
                    ranges: ranges?,
                    dir: dir?,
                    cols: cols?,
                };
                if name == "table_scan" {
                    Op::TableScan(scan)
                } else {
                    Op::IndexScan(scan)
                }
            }
            "key_lookup" => {
                let table = o
                    .get("table")
                    .and_then(|n| self.name_ref(n, &o.at("table")));
                if let Some(table) = &table {
                    refs.tables.push(table.clone());
                }
                let cols = o
                    .get("cols")
                    .and_then(|n| self.read_cols(n, &o.at("cols"), refs, false));
                let input = input(self, refs);
                Op::KeyLookup {
                    table: table?,
                    cols: cols?,
                    input: input?,
                }
            }
            "filter" => {
                let predicate = o
                    .get("predicate")
                    .and_then(|p| self.expr(p, &o.at("predicate"), depth + 1, refs));
                let input = input(self, refs);
                Op::Filter {
                    predicate: predicate?,
                    input: input?,
                }
            }
            "project" => {
                let columns = o
                    .get("columns")
                    .and_then(|c| self.columns(c, &o.at("columns"), refs));
                let input = input(self, refs);
                Op::Project {
                    columns: columns?,
                    input: input?,
                }
            }
            "sort" => {
                let keys = o
                    .get("keys")
                    .and_then(|k| self.keys(k, &o.at("keys"), refs));
                let input = input(self, refs);
                Op::Sort {
                    keys: keys?,
                    input: input?,
                }
            }
            "limit" => {
                let limit = self.limit(&o, node, at, refs);
                let input = input(self, refs);
                Op::Limit {
                    limit: limit?,
                    input: input?,
                }
            }
            "aggregate" => {
                let aggregates = o
                    .get("aggregates")
                    .and_then(|a| self.aggregates(a, &o.at("aggregates"), refs));
                let input = input(self, refs);
                Op::Aggregate {
                    aggregates: aggregates?,
                    input: input?,
                }
            }
            "top_k" => {
                let keys = o
                    .get("keys")
                    .and_then(|k| self.keys(k, &o.at("keys"), refs));
                let k = o.get("k").and_then(|k| self.param_ref(k, &o.at("k"), refs));
                let offset = o
                    .get("offset")
                    .map(|n| self.param_ref(n, &o.at("offset"), refs));
                let input = input(self, refs);
                Op::TopK {
                    keys: keys?,
                    k: k?,
                    offset: offset.map_or(Some(None), |r| r.map(Some))?,
                    input: input?,
                }
            }
            _ => {
                let inputs = o
                    .get("inputs")
                    .and_then(|n| self.inputs(n, &o.at("inputs"), depth, refs))?;
                if name == "key_union" {
                    Op::KeyUnion { inputs }
                } else {
                    Op::KeyIntersect { inputs }
                }
            }
        };
        Some(Operator {
            op,
            at: Place::new(at, node.order),
        })
    }

    /// The `inputs` of a `key_union` or `key_intersect` at `depth`: two or more operators.
    fn inputs(
        &mut self,
        node: &Node,
        path: &str,
        depth: u64,
        refs: &mut Refs,
    ) -> Option<Vec<Operator>> {
        let items = self.array(node, path)?;
        if items.len() < 2 {
            self.fault(
                node.order,
                DocumentCode::InvalidArity,
                path,
                text("at least two operators"),
                text(if items.is_empty() {
                    "no operator"
                } else {
                    "one operator"
                }),
                format!("{path} has fewer than two operators"),
            );
        }
        let mut out = Vec::with_capacity(items.len());
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            match self.operator(item, &format!("{path}/{i}"), depth + 1, refs) {
                Some(op) => out.push(op),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }
}
