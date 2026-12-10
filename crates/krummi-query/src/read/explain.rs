//! The structure phase of `explain/1` documents (PE9, PE11, PE22 of the plans and explain PRD): its plan and its query
//! as their own documents, `args` as an array, and `diagnostics` in its form: the members of the execution in each entry
//! of `nodes` only when `execution` is there, and one entry per operator of the plan, in preorder, with its pointer
//! (`invalid_diagnostics`). The values of `args` are read after the structure, as in an execution document.

use krummi::query::{
    Confidence, NearestPath, NodeDiagnostics, NodeMeasures, Op, Operator, Plan, ScalarType,
};
use krummi::table::value::Value;
use krummi::{Detail, DocumentCode};

use super::{Reader, last_order, text};
use crate::explain::{Execution, ExplainDoc, FAILED, FINISHED};
use crate::json::{Json, Node};
use crate::values;
use crate::version::Kind;

/// The members of an entry of `nodes` of an explanation without execution: its operator and its estimate.
const NODE_ESTIMATED: &[&str] = &["node", "est_rows", "confidence", "cost"];

/// The members of an entry of `nodes` of an explanation with execution: those of [`NODE_ESTIMATED`], then what the
/// operator did.
const NODE_EXECUTED: &[&str] = &[
    "node",
    "est_rows",
    "confidence",
    "cost",
    "rows",
    "completed",
    "time_us",
    "memory_bytes",
    "spill_bytes",
];

/// The members of the entry of a `nearest` of an explanation with execution: those of [`NODE_EXECUTED`], then its
/// `path` (VQ10 of the vectors in queries PRD).
const NODE_NEAREST: &[&str] = &[
    "node",
    "est_rows",
    "confidence",
    "cost",
    "rows",
    "completed",
    "time_us",
    "memory_bytes",
    "spill_bytes",
    "path",
];

// An entry with execution has the members of one without it first, in the same order (PE11), and that of a `nearest`
// those of any entry with execution (VQ10).
const _: () = {
    assert!(starts_with(NODE_EXECUTED, NODE_ESTIMATED));
    assert!(starts_with(NODE_NEAREST, NODE_EXECUTED));
};

/// Whether `list` starts with the texts of `prefix`, in a constant.
const fn starts_with(list: &[&str], prefix: &[&str]) -> bool {
    if list.len() < prefix.len() {
        return false;
    }
    let mut at = 0;
    while at < prefix.len() {
        if !const_eq(list[at], prefix[at]) {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether two texts are equal, in a constant.
const fn const_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// The members of `execution`, in Krummi's order.
const EXECUTION: &[&str] = &[
    "outcome",
    "error",
    "rows",
    "rows_examined",
    "pages",
    "cpu_us",
    "duration_us",
    "memory_bytes",
    "spill_bytes",
];

const CONFIDENCES: [Confidence; 4] = [
    Confidence::Exact,
    Confidence::Estimated,
    Confidence::Average,
    Confidence::UpperBound,
];

impl Reader<'_> {
    /// Reads an `explain/1` document: the explanation without its `args`, and the nodes of `args` when it has them.
    pub(crate) fn explanation(&mut self, node: &Node) -> Option<(ExplainDoc, Option<Vec<Node>>)> {
        const MEMBERS: &[&str] = &["krummi", "plan", "query", "args", "diagnostics"];
        let top = self.object(node, "", MEMBERS, &["krummi", "plan", "diagnostics"])?;
        let version = self.kind(&top, Kind::Explain);
        let kind_ok = version.is_some();
        let holder = version.map(|v| (Kind::Explain, v));
        let plan = (top.get("plan")).and_then(|n| self.held(holder, |r| r.plan(n, "/plan")));
        // The plan and the query are each a document of their own: each counts its nodes in its budget.
        let query = top.get("query").map(|n| {
            let (nodes, too_many) = (self.nodes, self.too_many);
            (self.nodes, self.too_many) = (0, false);
            let query = self.held(holder, |r| r.query(n, "/query"));
            (self.nodes, self.too_many) = (nodes, too_many || self.too_many);
            query
        });
        let args = top.get("args").map(|a| (a, self.array(a, "/args")));
        let diagnostics = top
            .get("diagnostics")
            .and_then(|d| self.diagnostics(d, plan.as_ref()));
        if let (Some(plan), Some((node, Some(items)))) = (&plan, &args)
            && items.len() != plan.params.len()
        {
            self.invalid_args(node, items.len(), plan.params.len());
        }
        let (truncated, nodes, execution) = diagnostics?;
        let query = match query {
            Some(query) => Some(query?),
            None => None,
        };
        let args = match args {
            Some((_, items)) => Some(items?.to_vec()),
            None => None,
        };
        let plan = plan?;
        let declared_plan = (top.get("plan").and_then(crate::krummi_member))
            .unwrap_or_default()
            .to_owned();
        kind_ok.then_some((
            ExplainDoc {
                plan,
                declared_plan,
                query,
                args: None,
                search_truncated: truncated,
                nodes,
                execution,
            },
            args,
        ))
    }

    #[allow(clippy::type_complexity)]
    fn diagnostics(
        &mut self,
        node: &Node,
        plan: Option<&Plan>,
    ) -> Option<(bool, Vec<NodeDiagnostics>, Option<Execution>)> {
        let top = self.object(
            node,
            "/diagnostics",
            &["search_truncated", "nodes", "execution"],
            &["search_truncated", "nodes"],
        )?;
        let truncated = top
            .get("search_truncated")
            .and_then(|n| self.boolean(n, "/diagnostics/search_truncated"));
        let executed = top.get("execution").is_some();
        let nodes = top
            .get("nodes")
            .and_then(|n| self.entries(n, executed, plan));
        let execution = top.get("execution").map(|n| self.execution(n));
        let execution = match execution {
            Some(execution) => Some(execution?),
            None => None,
        };
        Some((truncated?, nodes?, execution))
    }

    /// `nodes`: its entries, and one per operator of `plan` in preorder with its pointer.
    fn entries(
        &mut self,
        node: &Node,
        executed: bool,
        plan: Option<&Plan>,
    ) -> Option<Vec<NodeDiagnostics>> {
        let items = self.array(node, "/diagnostics/nodes")?;
        let mut pointers = Vec::new();
        if let Some(plan) = plan {
            operator_pointers(&plan.root, "/plan/root".to_owned(), &mut pointers);
        }
        let mut out = Vec::new();
        let mut complete = true;
        for (i, item) in items.iter().enumerate() {
            // Whether the entry's operator is a `nearest`, unknown without a plan or past its operators.
            let nearest = pointers.get(i).map(|(_, nearest)| *nearest);
            match self.entry(item, &format!("/diagnostics/nodes/{i}"), executed, nearest) {
                Some(entry) => out.push(entry),
                None => complete = false,
            }
        }
        plan?;
        for (i, (item, (pointer, _))) in items.iter().zip(&pointers).enumerate() {
            let Json::Object(members) = &item.value else {
                continue;
            };
            let Some(given) = members.iter().find(|(n, _)| n == "node").map(|(_, v)| v) else {
                continue;
            };
            if let Json::String(t) = &given.value
                && t != pointer
            {
                self.fault(
                    given.order,
                    DocumentCode::InvalidDiagnostics,
                    &format!("/diagnostics/nodes/{i}/node"),
                    Some(Detail::Text(pointer.as_str().into())),
                    Some(Detail::Text(t.as_str().into())),
                    format!("the entry {i} of nodes is not of the operator {pointer}"),
                );
            }
        }
        if items.len() != pointers.len() {
            self.fault(
                last_order(node),
                DocumentCode::InvalidDiagnostics,
                "/diagnostics/nodes",
                text(&format!("{} entries, one per operator", pointers.len())),
                text(&format!("{} entries", items.len())),
                format!(
                    "nodes has {} entries for {} operators",
                    items.len(),
                    pointers.len()
                ),
            );
        }
        complete.then_some(out)
    }

    /// An entry of `nodes` with exactly its members: with those of an execution when the explanation was `executed`,
    /// and then `path` when its operator is a `nearest` (VQ10); when that is not known, `path` may be there or not.
    fn entry(
        &mut self,
        node: &Node,
        path: &str,
        executed: bool,
        nearest: Option<bool>,
    ) -> Option<NodeDiagnostics> {
        let (allowed, required) = match (executed, nearest) {
            (false, _) => (NODE_ESTIMATED, NODE_ESTIMATED),
            (true, Some(false)) => (NODE_EXECUTED, NODE_EXECUTED),
            (true, Some(true)) => (NODE_NEAREST, NODE_NEAREST),
            (true, None) => (NODE_NEAREST, NODE_EXECUTED),
        };
        let m = self.object(node, path, allowed, required)?;
        let pointer = m.get("node").and_then(|n| self.string(n, &m.at("node")));
        let est_rows = m
            .get("est_rows")
            .and_then(|n| self.number(n, &m.at("est_rows")));
        let confidence = m
            .get("confidence")
            .and_then(|n| self.confidence(n, &m.at("confidence")));
        let cost = m.get("cost").and_then(|n| self.number(n, &m.at("cost")));
        let measured = if executed {
            let rows = m.get("rows").and_then(|n| self.u64_text(n, &m.at("rows")));
            let completed = m
                .get("completed")
                .and_then(|n| self.boolean(n, &m.at("completed")));
            let time = m
                .get("time_us")
                .and_then(|n| self.u64_text(n, &m.at("time_us")));
            let memory = m
                .get("memory_bytes")
                .and_then(|n| self.u64_text(n, &m.at("memory_bytes")));
            let spill = m
                .get("spill_bytes")
                .and_then(|n| self.u64_text(n, &m.at("spill_bytes")));
            // `None` when its `path` is not one, which faulted; `Some(None)` when it has none.
            let taken = match m.get("path") {
                Some(n) => self.nearest_path(n, &m.at("path")).map(Some),
                None => Some(None),
            };
            Some(Some(NodeMeasures {
                rows: rows?,
                completed: completed?,
                time_us: time?,
                memory_bytes: memory?,
                spill_bytes: spill?,
                path: taken?,
            }))
        } else {
            Some(None)
        };
        Some(NodeDiagnostics {
            node: pointer?.to_owned(),
            est_rows: est_rows?,
            confidence: confidence?,
            cost: cost?,
            measured: measured?,
        })
    }

    /// `execution`: `error` is there only when `outcome` is `failed`.
    fn execution(&mut self, node: &Node) -> Option<Execution> {
        const PATH: &str = "/diagnostics/execution";
        let required: Vec<&str> = EXECUTION
            .iter()
            .copied()
            .filter(|n| *n != "error")
            .collect();
        let m = self.object(node, PATH, EXECUTION, &required)?;
        let outcome = m.get("outcome").and_then(|n| {
            let at = m.at("outcome");
            match self.string(n, &at)? {
                FINISHED => Some(false),
                FAILED => Some(true),
                other => {
                    self.fault(
                        n.order,
                        DocumentCode::InvalidOption,
                        &at,
                        text("finished or failed"),
                        Some(Detail::Text(other.into())),
                        format!("{other} is not an outcome"),
                    );
                    None
                }
            }
        });
        let error = match (outcome, m.get("error")) {
            (Some(false), Some(e)) => {
                self.fault(
                    e.order,
                    DocumentCode::UnknownMember,
                    &m.at("error"),
                    text("no error in a finished execution"),
                    text("error"),
                    "a finished execution has no error",
                );
                None
            }
            (Some(true), None) => {
                self.fault(
                    last_order(node),
                    DocumentCode::MissingMember,
                    PATH,
                    text("error"),
                    text("no member error"),
                    "a failed execution has its error",
                );
                None
            }
            (_, Some(e)) if !matches!(e.value, Json::Object(_)) => {
                self.wrong_kind(e, &m.at("error"), "an object");
                None
            }
            (_, e) => Some(e.map(crate::json_text)),
        };
        let mut count = |name: &str| m.get(name).and_then(|n| self.u64_text(n, &m.at(name)));
        let counts = [
            count("rows"),
            count("rows_examined"),
            count("pages"),
            count("cpu_us"),
            count("duration_us"),
            count("memory_bytes"),
            count("spill_bytes"),
        ];
        outcome?;
        let [
            rows,
            rows_examined,
            pages,
            cpu_us,
            duration_us,
            memory_bytes,
            spill_bytes,
        ] = counts;
        Some(Execution {
            error: error?,
            rows: rows?,
            rows_examined: rows_examined?,
            pages: pages?,
            cpu_us: cpu_us?,
            duration_us: duration_us?,
            memory_bytes: memory_bytes?,
            spill_bytes: spill_bytes?,
        })
    }

    fn boolean(&mut self, node: &Node, path: &str) -> Option<bool> {
        match node.value {
            Json::Bool(b) => Some(b),
            _ => {
                self.wrong_kind(node, path, "a boolean");
                None
            }
        }
    }

    /// A number in the `f64` form of CU6.
    fn number(&mut self, node: &Node, path: &str) -> Option<f64> {
        match values::read(ScalarType::F64, node) {
            Some(Value::F64(v)) => Some(v),
            _ => {
                self.wrong_kind(node, path, "a number");
                None
            }
        }
    }

    /// A `u64` in its text form (CU6).
    fn u64_text(&mut self, node: &Node, path: &str) -> Option<u64> {
        match (&node.value, values::read(ScalarType::U64, node)) {
            (Json::String(_), Some(Value::U64(v))) => Some(v),
            _ => {
                self.wrong_kind(node, path, "a u64 as a decimal string");
                None
            }
        }
    }

    /// The `path` of a `nearest`'s entry: `approximate` or `exact` (VQ10).
    fn nearest_path(&mut self, node: &Node, path: &str) -> Option<NearestPath> {
        let name = self.string(node, path)?;
        let found = [NearestPath::Approximate, NearestPath::Exact]
            .into_iter()
            .find(|p| p.name() == name);
        if found.is_none() {
            self.fault(
                node.order,
                DocumentCode::InvalidOption,
                path,
                text("approximate or exact"),
                Some(Detail::Text(name.into())),
                format!("{name} is not a path of a nearest"),
            );
        }
        found
    }

    fn confidence(&mut self, node: &Node, path: &str) -> Option<Confidence> {
        let name = self.string(node, path)?;
        let found = CONFIDENCES.into_iter().find(|c| c.name() == name);
        if found.is_none() {
            self.fault(
                node.order,
                DocumentCode::InvalidOption,
                path,
                text("exact, estimated, average or upper_bound"),
                Some(Detail::Text(name.into())),
                format!("{name} is not a confidence"),
            );
        }
        found
    }
}

/// The pointers of `op`, at `path`, and of its inputs, in preorder, each with whether its operator is a `nearest`.
fn operator_pointers(op: &Operator, path: String, out: &mut Vec<(String, bool)>) {
    let many = matches!(op.op, Op::KeyUnion { .. } | Op::KeyIntersect { .. });
    out.push((path.clone(), matches!(op.op, Op::Nearest { .. })));
    for (i, input) in op.op.inputs().iter().enumerate() {
        let at = if many {
            format!("{path}/inputs/{i}")
        } else {
            format!("{path}/input")
        };
        operator_pointers(input, at, out);
    }
}
