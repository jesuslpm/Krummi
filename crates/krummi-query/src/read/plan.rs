//! The structure phase of `plan/1` documents (PE2–PE6, PE22 and the table of the plans' codes of the plans and explain
//! PRD): `refs` in its form, the operators with their members, the intervals, the budgets of nodes, depth and ranges,
//! and the names of tables, indexes and read columns against `refs`; and the statement of an execution document, a
//! query or, from `execution/1.1` on, a plan. As for queries, the first failure in reading order wins.

use krummi::query::{
    ColumnRef, EqValue, NameRef, Op, Operator, Param, Pinned, Place, Plan, Query, Range,
    RangeBound, Scan, ScanDir, TableRef,
};
use krummi::{Detail, DocumentCode};

use super::{Reader, Refs, operations, text};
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

    /// Takes `base`, the statement's path in its execution document, off the start of every place of the statement,
    /// once its reading succeeded: the engine's places are the statement's own pointers (`/root/...`), and preparing it
    /// with `base` as the prefix of its errors gives them the paths of the document sent (CU19), while its record and
    /// its explanation name its operators by their pointers in the statement (PE11, PE21).
    pub(crate) fn relative_to(&mut self, base: &str) {
        // The reader gave every place of the statement a path under `base`: one that is not, or one the visitor missed,
        // would keep its prefix and double it in an error.
        let mut rebase = |at: &mut Place| {
            let rest = at.path.strip_prefix(base);
            debug_assert!(
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')),
                "a place outside {base}: {}",
                at.path
            );
            if let Some(rest) = rest.filter(|rest| rest.is_empty() || rest.starts_with('/')) {
                at.path = rest.into();
            }
        };
        match self {
            StatementDoc::Query(query) => places::query(query, &mut rebase),
            StatementDoc::Plan(plan) => places::plan(plan, &mut rebase),
        }
    }
}

/// Every place of a query or a plan, given to a function that may change it.
pub(crate) mod places {
    use krummi::query::{
        Aggregate, ColumnRef, EqValue, Expr, Limit, Op, Operand, Operator, Output, Param, ParamRef,
        Place, Plan, Projected, Query, SortKey,
    };

    type Visit<'f> = &'f mut dyn FnMut(&mut Place);

    pub(crate) fn query(query: &mut Query, f: Visit<'_>) {
        if let Some(bind) = &mut query.bind {
            f(&mut bind.at);
        }
        params(&mut query.params, f);
        if let Some(filter) = &mut query.chain.filter {
            expr(&mut filter.predicate, f);
        }
        match &mut query.chain.output {
            Output::Rows {
                sort,
                limit: lim,
                project,
                nearest,
            } => {
                keys(sort.iter_mut().flatten(), f);
                if let Some(l) = lim {
                    limit(l, f);
                }
                projected(project.iter_mut().flatten(), f);
                if let Some(n) = nearest {
                    operand(&mut n.col, f);
                    param_ref(&mut n.k, f);
                }
            }
            Output::Aggregate(list) => aggregates(list, f),
        }
    }

    pub(crate) fn plan(plan: &mut Plan, f: Visit<'_>) {
        for table in &mut plan.refs {
            f(&mut table.at);
            for pinned in table.columns.iter_mut().chain(&mut table.indexes) {
                f(&mut pinned.at);
            }
        }
        params(&mut plan.params, f);
        operator(&mut plan.root, f);
    }

    fn operator(o: &mut Operator, f: Visit<'_>) {
        f(&mut o.at);
        match &mut o.op {
            Op::TableScan(scan) | Op::IndexScan(scan) => {
                f(&mut scan.source.at);
                for range in &mut scan.ranges {
                    f(&mut range.at);
                    for eq in &mut range.eq {
                        match eq {
                            EqValue::Param(p) => param_ref(p, f),
                            EqValue::IsNull(at) => f(at),
                        }
                    }
                    for bound in range.lower.iter_mut().chain(&mut range.upper) {
                        param_ref(&mut bound.value, f);
                    }
                    for p in range.prefix.iter_mut().chain(&mut range.like_prefix) {
                        param_ref(p, f);
                    }
                }
                columns(&mut scan.cols, f);
            }
            Op::KeyLookup { table, cols, input } => {
                f(&mut table.at);
                columns(cols, f);
                operator(input, f);
            }
            Op::Filter { predicate, input } => {
                expr(predicate, f);
                operator(input, f);
            }
            Op::Project {
                columns: list,
                input,
            } => {
                projected(list, f);
                operator(input, f);
            }
            Op::Sort { keys: list, input } => {
                keys(list, f);
                operator(input, f);
            }
            Op::Limit { limit: l, input } => {
                limit(l, f);
                operator(input, f);
            }
            Op::Aggregate {
                aggregates: list,
                input,
            } => {
                aggregates(list, f);
                operator(input, f);
            }
            Op::TopK {
                keys: list,
                k,
                offset,
                input,
            } => {
                keys(list, f);
                param_ref(k, f);
                if let Some(offset) = offset {
                    param_ref(offset, f);
                }
                operator(input, f);
            }
            Op::Nearest {
                col,
                k,
                index,
                input,
            } => {
                operand(col, f);
                param_ref(k, f);
                if let Some(index) = index {
                    f(&mut index.at);
                }
                operator(input, f);
            }
            Op::KeyUnion { inputs } | Op::KeyIntersect { inputs } => {
                inputs.iter_mut().for_each(|i| operator(i, f));
            }
        }
    }

    fn params(list: &mut [Param], f: Visit<'_>) {
        list.iter_mut().for_each(|p| f(&mut p.at));
    }

    fn param_ref(p: &mut ParamRef, f: Visit<'_>) {
        f(&mut p.at);
    }

    fn columns<'c>(list: impl IntoIterator<Item = &'c mut ColumnRef>, f: Visit<'_>) {
        list.into_iter().for_each(|c| f(&mut c.at));
    }

    fn projected<'c>(list: impl IntoIterator<Item = &'c mut Projected>, f: Visit<'_>) {
        for p in list {
            operand(&mut p.col, f);
            if let Some((_, at)) = &mut p.alias {
                f(at);
            }
        }
    }

    fn keys<'k>(list: impl IntoIterator<Item = &'k mut SortKey>, f: Visit<'_>) {
        list.into_iter().for_each(|k| operand(&mut k.col, f));
    }

    /// The places of an operand: its column, and its distance's.
    fn operand(o: &mut Operand, f: Visit<'_>) {
        f(&mut o.col.at);
        if let Some(d) = &mut o.distance {
            param_ref(&mut d.to, f);
            f(&mut d.metric_at);
            f(&mut d.holder);
        }
    }

    fn limit(l: &mut Limit, f: Visit<'_>) {
        for p in l.count.iter_mut().chain(&mut l.offset) {
            param_ref(p, f);
        }
    }

    fn aggregates(list: &mut [Aggregate], f: Visit<'_>) {
        for a in list {
            f(&mut a.at);
            f(&mut a.name_at);
            if let Some(col) = &mut a.col {
                operand(col, f);
            }
        }
    }

    fn expr(e: &mut Expr, f: Visit<'_>) {
        match e {
            Expr::Cmp { col, value, at, .. }
            | Expr::Text { col, value, at, .. }
            | Expr::In {
                col,
                values: value,
                at,
            } => {
                operand(col, f);
                param_ref(value, f);
                f(at);
            }
            Expr::IsNull { col, at } | Expr::Exists { col, at } => {
                operand(col, f);
                f(at);
            }
            Expr::And { args, at } | Expr::Or { args, at } => {
                args.iter_mut().for_each(|a| expr(a, f));
                f(at);
            }
            Expr::Not { arg, at } => {
                expr(arg, f);
                f(at);
            }
            Expr::Quantified {
                array,
                condition,
                at,
                ..
            } => {
                operand(array, f);
                expr(condition, f);
                f(at);
            }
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

/// The names of the operators, for `unknown_op`; `nearest` only from the version that has it (VQ14).
const OPERATORS: &[&str] = &[
    "table_scan",
    "index_scan",
    "key_lookup",
    "filter",
    "project",
    "sort",
    "limit",
    "aggregate",
    "top_k",
    "nearest",
    "key_union",
    "key_intersect",
];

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
        let holder = version.map(|v| (Kind::Execution, v));
        let Some((t, k)) = plan_kind else {
            let query = self.held(holder, |r| r.query(node, path));
            return query.map(StatementDoc::Query);
        };
        let plan = self.held(holder, |r| r.plan(node, path));
        if let Some(v) = version.filter(|v| *v < EXECUTION_OF_PLANS) {
            let needed = version::written(
                Kind::Execution,
                version::holding(Kind::Plan, version::FIRST),
            );
            // What the reader of that execution's version expects there: a query of its release.
            let query = match version::holds(Kind::Execution, v, Kind::Query) {
                Some(most) => format!("{} at most", version::text(Kind::Query, most)),
                None => version::expected(Kind::Query),
            };
            self.fault(
                k.order,
                DocumentCode::UnsupportedVersion,
                &format!("{path}/krummi"),
                text(&format!("{query}; a plan from {needed} on")),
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
            multi_entry: false,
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

    /// An interval (PE6): `eq`, `lower` and `upper`, each optional and never empty; and, in the versions that have them,
    /// `prefix` and `like_prefix`, each a parameter (TJ14).
    fn range(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Range> {
        let (kind, version) = self.declared;
        let allowed: &[&str] = if version::has(kind, version, "prefix") {
            &["eq", "lower", "upper", "prefix", "like_prefix"]
        } else {
            &["eq", "lower", "upper"]
        };
        let o = self.object(node, path, allowed, &[])?;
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
        let mut param = |member: &str| match o.get(member) {
            None => Some(None),
            Some(n) => self.param_ref(n, &o.at(member), refs).map(Some),
        };
        let (prefix, like_prefix) = (param("prefix"), param("like_prefix"));
        Some(Range {
            eq: eq?,
            lower: lower?,
            upper: upper?,
            prefix: prefix?,
            like_prefix: like_prefix?,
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
        let (kind, version) = self.declared;
        let nearest = version::has(kind, version, "nearest");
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
            "nearest" if nearest => (
                &["op", "col", "distance", "k", "index", "input"],
                &["op", "col", "distance", "k", "input"],
            ),
            "key_union" | "key_intersect" => (&["op", "inputs"], &[]),
            other => {
                self.fault(
                    op_node.order,
                    DocumentCode::UnknownOp,
                    &op_at,
                    text(&operations(OPERATORS, nearest)),
                    Some(Detail::Text(other.into())),
                    format!("unknown operator {other}"),
                );
                return None;
            }
        };
        // Every member is required but the optional ones of `limit`, `top_k` and `nearest`.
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
            "nearest" => {
                // `col` and its `distance`, an operand without `path` nor `read`, whose distance's holder is the
                // `nearest` (VQ13).
                let col = self.operand(&o, refs, None);
                let k = o.get("k").and_then(|k| self.param_ref(k, &o.at("k"), refs));
                let index = o.get("index").map(|n| self.name_ref(n, &o.at("index")));
                // The vector index it searches is one of the indexes that `refs` pins (VQ8).
                if let Some(Some(index)) = &index {
                    refs.indexes.push(index.clone());
                }
                let input = input(self, refs);
                let col = col?;
                col.distance.as_ref()?;
                Op::Nearest {
                    col,
                    k: k?,
                    index: index.map_or(Some(None), |i| i.map(Some))?,
                    input: input?,
                }
            }
            _ => {
                // A `key_union` of one input removes the repeated keys of its input (TJ14).
                let one =
                    name == "key_union" && version::has(kind, version, "key_union of one input");
                let least = if one { 1 } else { 2 };
                let inputs = o
                    .get("inputs")
                    .and_then(|n| self.inputs(n, &o.at("inputs"), least, depth, refs))?;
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
        least: usize,
        depth: u64,
        refs: &mut Refs,
    ) -> Option<Vec<Operator>> {
        let items = self.array(node, path)?;
        if items.len() < least {
            let at_least = if least == 1 {
                "one operator"
            } else {
                "two operators"
            };
            self.fault(
                node.order,
                DocumentCode::InvalidArity,
                path,
                text(&format!("at least {at_least}")),
                text(if items.is_empty() {
                    "no operator"
                } else {
                    "one operator"
                }),
                format!("{path} has fewer than {at_least}"),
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

#[cfg(test)]
mod tests {
    use krummi::query::{PrepareLimits, QueryLimits};

    use crate::read::{StatementDoc, parse};

    /// Reads the execution document of `statement`, with `args` null values, and gives its statement as the engine
    /// receives it.
    fn statement(statement: &str, args: usize) -> String {
        let args = vec!["null"; args].join(",");
        let document =
            format!(r#"{{"krummi":"execution/1.1","statement":{statement},"args":[{args}]}}"#);
        let budgets = QueryLimits::default()
            .document(&PrepareLimits::default())
            .unwrap();
        let node = parse(document.as_bytes(), &budgets).unwrap();
        match crate::read_execution(&node, &budgets).unwrap().statement {
            StatementDoc::Query(query) => format!("{query:?}"),
            StatementDoc::Plan(plan) => format!("{plan:?}"),
        }
    }

    #[test]
    fn every_place_of_an_execution_statement_is_its_own_pointer() {
        let id = "0123456789abcdef";
        let rows = format!(
            r#"{{"krummi":"query/1","table":"t","bind":{{"table":"{id}","columns":{{"a":"{id}","b":"{id}"}}}},"params":[],"root":{{"op":"project","columns":["a"],"input":{{"op":"limit","count":{{"param":0}},"offset":{{"param":1}},"input":{{"op":"sort","keys":[{{"col":"b"}}],"input":{{"op":"filter","predicate":{{"op":"or","args":[{{"op":"and","args":[{{"op":"eq","col":"a","value":{{"param":2}}}},{{"op":"in","col":"b","values":{{"param":3}}}}]}},{{"op":"not","arg":{{"op":"is_null","col":"a"}}}}]}},"input":{{"op":"scan"}}}}}}}}}}}}"#
        );
        let rows = rows.replace(
            r#""params":[]"#,
            r#""params":[{"type":"u64"},{"type":"u64"},{"type":"i64"},{"type":"list","element":{"type":"i64"}}]"#,
        );
        let aggregate = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"},{"fn":"min","col":"a","as":"low"}],"input":{"op":"scan"}}}"#;
        let refs = format!(
            r#"[{{"table":"t","id":"{id}","schema_state":"{id}","schema_version":1,"columns":{{"a":"{id}","b":"{id}"}},"indexes":{{"ix":"{id}"}}}}]"#
        );
        let scan = |table: &str| {
            format!(
                r#"{{"op":"table_scan","table":"{table}","ranges":[{{"eq":[{{"param":0}},{{"is_null":true}}],"lower":[{{"value":{{"param":1}},"inclusive":true}}],"upper":[{{"value":{{"param":1}},"inclusive":false}}]}}],"dir":"forward","cols":["a"]}}"#
            )
        };
        let index =
            r#"{"op":"index_scan","index":"ix","ranges":[{}],"dir":"backward","cols":["a"]}"#;
        let root = format!(
            r#"{{"op":"project","columns":["a"],"input":{{"op":"limit","count":{{"param":2}},"offset":{{"param":2}},"input":{{"op":"sort","keys":[{{"col":"a"}}],"input":{{"op":"filter","predicate":{{"op":"is_null","col":"a"}},"input":{{"op":"aggregate","aggregates":[{{"fn":"max","col":"a","as":"a"}}],"input":{{"op":"top_k","keys":[{{"col":"b"}}],"k":{{"param":2}},"offset":{{"param":2}},"input":{{"op":"key_lookup","table":"t","cols":["b"],"input":{{"op":"key_union","inputs":[{},{{"op":"key_intersect","inputs":[{},{}]}}]}}}}}}}}}}}}}}}}"#,
            scan("t"),
            scan("t"),
            index
        );
        let plan = format!(
            r#"{{"krummi":"plan/1","refs":{refs},"params":[{{"type":"list","element":{{"type":"i64"}}}},{{"type":"i64"}},{{"type":"u64"}}],"root":{root}}}"#
        );
        for (document, args) in [(rows.as_str(), 4), (aggregate, 0), (plan.as_str(), 3)] {
            let read = statement(document, args);
            assert!(read.contains(r#"path: "/root"#), "{read}");
            assert!(!read.contains("/statement"), "{read}");
        }
    }
}
