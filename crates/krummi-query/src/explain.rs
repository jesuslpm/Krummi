//! Explanations as documents (PE9, PE11, PE14 and PE22 of the plans and explain PRD): an `explain/1` written from the
//! explanation of a statement or read back to rewrite it, and its text form for people.

use std::fmt::Write;

use krummi::query::{
    ArgRef, Args, CmpOp, EqValue, Explanation, Expr, NodeDiagnostics, Op, Operand, Operator,
    ParamRef, Plan, Query, Range, SortKey,
};
use krummi::table::Nulls;
use krummi::table::json::{JsonRead, JsonStep};
use krummi::table::value::Value;

use crate::values::{self, string};
use crate::version::{self, Kind};
use crate::write;

/// An `explain/1` document: its plan, its query (none for a plan statement), the texts of its `args` in Krummi's form
/// (none without values) and its diagnostics.
pub(crate) struct ExplainDoc {
    pub plan: Plan,
    /// The `krummi` its plan declares, when it was read from a document; empty for an explanation of a statement.
    pub declared_plan: String,
    pub query: Option<Query>,
    pub args: Option<Vec<String>>,
    pub search_truncated: bool,
    pub nodes: Vec<NodeDiagnostics>,
    pub execution: Option<Execution>,
}

/// The `execution` of an explanation: its error object when it failed, and its counts.
pub(crate) struct Execution {
    pub error: Option<String>,
    pub rows: u64,
    pub rows_examined: u64,
    pub pages: u64,
    pub cpu_us: u64,
    pub duration_us: u64,
    pub memory_bytes: u64,
    pub spill_bytes: u64,
}

/// The `outcome` of an execution that finished, and of one that failed (PE11).
pub(crate) const FINISHED: &str = "finished";
pub(crate) const FAILED: &str = "failed";

impl Execution {
    /// Its `outcome`: [`FAILED`] with an error, else [`FINISHED`].
    pub(crate) fn outcome(&self) -> &'static str {
        if self.error.is_some() {
            FAILED
        } else {
            FINISHED
        }
    }
}

impl ExplainDoc {
    /// The document of `explanation`, explained with `args` when it had values. `args` are those
    /// [`Statement::explain`](krummi::query::Statement::explain) accepted, which fails a call with a parameter without a
    /// value: each of them is set.
    pub(crate) fn of(explanation: Explanation, args: Option<&Args>) -> ExplainDoc {
        let args = args.map(|args| {
            (0..args.len())
                .map(|at| {
                    match args
                        .get(at)
                        .expect("explain accepts no parameter without a value")
                    {
                        ArgRef::Scalar(v) => match args.param_type(at) {
                            Some(ty) => values::write_param(v, ty),
                            None => values::write(v),
                        },
                        ArgRef::List(list) => list_text(list),
                    }
                })
                .collect()
        });
        let d = explanation.diagnostics;
        ExplainDoc {
            plan: explanation.plan,
            declared_plan: String::new(),
            query: explanation.query,
            args,
            search_truncated: d.search_truncated,
            nodes: d.nodes,
            execution: d.execution.map(|e| Execution {
                error: e.error.as_ref().map(crate::error_object),
                rows: e.rows,
                rows_examined: e.rows_examined,
                pages: e.pages,
                cpu_us: e.cpu_us,
                duration_us: e.duration_us,
                memory_bytes: e.memory_bytes,
                spill_bytes: e.spill_bytes,
            }),
        }
    }
}

/// A list of `args` in Krummi's form: `null` for a null list.
pub(crate) fn list_text(list: Option<&[Value<'_>]>) -> String {
    match list {
        None => "null".to_owned(),
        Some(list) => {
            let parts: Vec<String> = list.iter().map(values::write).collect();
            format!("[{}]", parts.join(","))
        }
    }
}

/// Writes `doc` in Krummi's form: the members in the order of PE9 and PE11, without spaces.
pub(crate) fn document(doc: &ExplainDoc) -> String {
    document_at(doc, write::plan_release(&doc.plan))
}

/// Writes `doc` with its plan at the release `plan_release`, and itself at the lowest release that has its plan's and
/// its query's (TJ19).
pub(crate) fn document_at(doc: &ExplainDoc, plan_release: usize) -> String {
    let query = doc
        .query
        .as_ref()
        .map_or(version::FIRST, write::query_release);
    let mut out = format!(
        "{{\"krummi\":{},\"plan\":",
        string(&version::written(Kind::Explain, plan_release.max(query)))
    );
    write::write_plan(&mut out, &doc.plan, plan_release);
    if let Some(query) = &doc.query {
        out.push_str(",\"query\":");
        write::write_query(&mut out, query);
    }
    if let Some(args) = &doc.args {
        let _ = write!(out, ",\"args\":[{}]", args.join(","));
    }
    let _ = write!(
        out,
        ",\"diagnostics\":{{\"search_truncated\":{},\"nodes\":[",
        doc.search_truncated
    );
    let u64_text = |v: u64| string(&v.to_string());
    let f64_text = |v: f64| values::write(&Value::F64(v));
    for (i, n) in doc.nodes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"node\":{},\"est_rows\":{},\"confidence\":{},\"cost\":{}",
            string(&n.node),
            f64_text(n.est_rows),
            string(n.confidence.name()),
            f64_text(n.cost)
        );
        if let Some(m) = &n.measured {
            let _ = write!(
                out,
                ",\"rows\":{},\"completed\":{},\"time_us\":{},\"memory_bytes\":{},\"spill_bytes\":{}",
                u64_text(m.rows),
                m.completed,
                u64_text(m.time_us),
                u64_text(m.memory_bytes),
                u64_text(m.spill_bytes)
            );
            // Last, only in the entry of a `nearest` (VQ10).
            if let Some(path) = m.path {
                let _ = write!(out, ",\"path\":{}", string(path.name()));
            }
        }
        out.push('}');
    }
    out.push(']');
    if let Some(e) = &doc.execution {
        let _ = write!(out, ",\"execution\":{{\"outcome\":\"{}\"", e.outcome());
        if let Some(error) = &e.error {
            let _ = write!(out, ",\"error\":{error}");
        }
        for (name, v) in [
            ("rows", e.rows),
            ("rows_examined", e.rows_examined),
            ("pages", e.pages),
            ("cpu_us", e.cpu_us),
            ("duration_us", e.duration_us),
            ("memory_bytes", e.memory_bytes),
            ("spill_bytes", e.spill_bytes),
        ] {
            let _ = write!(out, ",\"{name}\":{}", u64_text(v));
        }
        out.push('}');
    }
    out.push_str("}}");
    out
}

/// The text form of `doc` (PE14): a header, then a line per operator in preorder, indented by its depth.
pub(crate) fn text(doc: &ExplainDoc) -> String {
    let table = doc.plan.refs.first().map_or("", |r| r.table.as_str());
    let kind = if doc.query.is_some() { "query" } else { "plan" };
    let mut out = format!("explain {kind} {table}");
    if doc.args.is_some() {
        out.push_str(", with values");
    }
    if doc.search_truncated {
        out.push_str(", search truncated");
    }
    if let Some(e) = &doc.execution {
        let _ = write!(
            out,
            ", executed: {}, {} rows, {} examined, {} pages, cpu {}, {}",
            e.outcome(),
            e.rows,
            e.rows_examined,
            e.pages,
            millis(e.cpu_us),
            millis(e.duration_us)
        );
        if e.memory_bytes > 0 {
            let _ = write!(out, ", mem {}", bytes(e.memory_bytes));
        }
        if e.spill_bytes > 0 {
            let _ = write!(out, ", spill {}", bytes(e.spill_bytes));
        }
        if let Some(error) = &e.error {
            let _ = write!(out, ", error {error}");
        }
    }
    out.push('\n');
    let mut lines = Vec::new();
    operator_lines(doc, &doc.plan.root, 0, &mut lines);
    for ((depth, line), n) in lines.into_iter().zip(&doc.nodes) {
        let _ = write!(
            out,
            "{}{line}  est {} {}",
            "  ".repeat(depth),
            number(n.est_rows),
            n.confidence.name()
        );
        if let Some(m) = &n.measured {
            let star = if m.completed { "" } else { "*" };
            let _ = write!(out, "  act {}{star} {}", m.rows, millis(m.time_us));
            if m.memory_bytes > 0 {
                let _ = write!(out, " mem {}", bytes(m.memory_bytes));
            }
            if m.spill_bytes > 0 {
                let _ = write!(out, " spill {}", bytes(m.spill_bytes));
            }
            if let Some(path) = m.path {
                let _ = write!(out, " path {}", path.name());
            }
        }
        out.push('\n');
    }
    out
}

/// The line of `op` and those of its inputs, in preorder, with their depths.
fn operator_lines(doc: &ExplainDoc, op: &Operator, depth: usize, out: &mut Vec<(usize, String)>) {
    let p = |r: &ParamRef| param(doc, r);
    let names = |cols: &[krummi::query::ColumnRef]| {
        let names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
        format!("({})", names.join(", "))
    };
    let mut line = op.op.name().to_owned();
    match &op.op {
        Op::TableScan(scan) | Op::IndexScan(scan) => {
            let _ = write!(line, " {}", scan.source.name);
            // A range without members is the whole key: the line shows only the narrower ones.
            for r in scan.ranges.iter().filter(|r| !r.is_whole()) {
                let _ = write!(line, " {}", range(doc, r));
            }
            let _ = write!(line, " {} {}", scan.dir.name(), names(&scan.cols));
        }
        Op::KeyLookup { table, cols, .. } => {
            let _ = write!(line, " {} {}", table.name, names(cols));
        }
        Op::Filter { predicate, .. } => {
            let _ = write!(line, " {}", expr(doc, predicate));
        }
        Op::Project { columns, .. } => {
            let list: Vec<String> = (columns.iter())
                .map(|c| match &c.alias {
                    Some((name, _)) => format!("{} as {name}", operand(&c.col)),
                    None => c.col.col.name.clone(),
                })
                .collect();
            let _ = write!(line, " ({})", list.join(", "));
        }
        Op::Sort { keys, .. } => line.push_str(&format!(" by {}", sort_keys(keys))),
        Op::Limit { limit, .. } => {
            if let Some(c) = &limit.count {
                let _ = write!(line, " count={}", p(c));
            }
            if let Some(o) = &limit.offset {
                let _ = write!(line, " offset={}", p(o));
            }
        }
        Op::Aggregate { aggregates, .. } => {
            let list: Vec<String> = (aggregates.iter())
                .map(|a| {
                    let col = a.col.as_ref().map_or("*".to_owned(), operand);
                    format!("{}({col}) as {}", a.func.name(), a.name)
                })
                .collect();
            let _ = write!(line, " {}", list.join(", "));
        }
        Op::TopK {
            keys, k, offset, ..
        } => {
            let _ = write!(line, " k={} by {}", p(k), sort_keys(keys));
            if let Some(o) = offset {
                let _ = write!(line, " offset={}", p(o));
            }
        }
        // Its column, its metric, `k` and its index (VQ10); the query vector, which may be thousands of numbers, is
        // left out.
        Op::Nearest { col, k, index, .. } => {
            let _ = write!(line, " {}", col.col.name);
            if let Some(distance) = &col.distance {
                let _ = write!(line, " {}", distance.metric);
            }
            let _ = write!(line, " k={}", p(k));
            if let Some(index) = index {
                let _ = write!(line, " index {}", index.name);
            }
        }
        Op::KeyUnion { .. } | Op::KeyIntersect { .. } => {}
    }
    out.push((depth, line));
    for input in op.op.inputs() {
        operator_lines(doc, input, depth + 1, out);
    }
}

/// A parameter as the text shows it: its value when explained with values, else its name or `$i`.
fn param(doc: &ExplainDoc, r: &ParamRef) -> String {
    if let Some(value) = doc.args.as_ref().and_then(|a| a.get(r.index)) {
        return value.clone();
    }
    match doc.plan.params.get(r.index).and_then(|p| p.name.as_deref()) {
        Some(name) => name.to_owned(),
        None => format!("${}", r.index),
    }
}

fn range(doc: &ExplainDoc, r: &Range) -> String {
    let mut parts = Vec::new();
    if !r.eq.is_empty() {
        let eq: Vec<String> = (r.eq.iter())
            .map(|e| match e {
                EqValue::Param(p) => param(doc, p),
                EqValue::IsNull(_) => "null".to_owned(),
            })
            .collect();
        parts.push(format!("= {}", eq.join(", ")));
    }
    for (list, inclusive, strict) in [(&r.lower, ">=", ">"), (&r.upper, "<=", "<")] {
        for b in list {
            let op = if b.inclusive { inclusive } else { strict };
            parts.push(format!("{op} {}", param(doc, &b.value)));
        }
    }
    for (name, p) in [("prefix", &r.prefix), ("like_prefix", &r.like_prefix)] {
        if let Some(p) = p {
            parts.push(format!("{name} {}", param(doc, p)));
        }
    }
    format!("[{}]", parts.join(" and "))
}

fn expr(doc: &ExplainDoc, e: &Expr) -> String {
    match e {
        Expr::Cmp { op, col, value, .. } => {
            let sign = match op {
                CmpOp::Eq => "=",
                CmpOp::Lt => "<",
                CmpOp::Le => "<=",
                CmpOp::Gt => ">",
                CmpOp::Ge => ">=",
            };
            format!("{} {sign} {}", operand(col), param(doc, value))
        }
        Expr::In { col, values, .. } => format!("{} in {}", operand(col), param(doc, values)),
        Expr::Text { op, col, value, .. } => {
            format!("{} {} {}", operand(col), op.name(), param(doc, value))
        }
        Expr::IsNull { col, .. } => format!("{} is null", operand(col)),
        Expr::Exists { col, .. } => format!("exists {}", operand(col)),
        Expr::And { args, .. } | Expr::Or { args, .. } => {
            let join = if matches!(e, Expr::And { .. }) {
                " and "
            } else {
                " or "
            };
            let list: Vec<String> = args.iter().map(|a| expr(doc, a)).collect();
            format!("({})", list.join(join))
        }
        Expr::Not { arg, .. } => format!("not {}", expr(doc, arg)),
        Expr::Quantified {
            quantifier,
            array,
            condition,
            ..
        } => format!(
            "{}({}: {})",
            quantifier.name(),
            operand(array),
            expr(doc, condition)
        ),
    }
}

/// An operand as the text shows it: the column, or `elem` for an element operand, then each step of its path in
/// brackets, a name as a JSON string, and `::` and the type of its read, such as `doc["tags"][0]::string(ci)` (TJ14).
/// The fluent API also names the default result column of an aggregate over an extraction with this text, so changing
/// it renames those columns.
pub(crate) fn operand(o: &Operand) -> String {
    let mut out = if o.elem {
        "elem".to_owned()
    } else {
        o.col.name.clone()
    };
    for step in o.path.iter().flatten() {
        match step {
            JsonStep::Name(name) => {
                let _ = write!(out, "[{}]", string(name));
            }
            JsonStep::Position(position) => {
                let _ = write!(out, "[{position}]");
            }
        }
    }
    match o.read {
        Some(JsonRead::String(collation)) => {
            let _ = write!(out, "::string({collation})");
        }
        Some(JsonRead::Decimal { precision, scale }) => {
            let _ = write!(out, "::decimal({precision},{scale})");
        }
        Some(read) => {
            let _ = write!(out, "::{}", read.ty());
        }
        None => {}
    }
    out
}

fn sort_keys(keys: &[SortKey]) -> String {
    let list: Vec<String> = (keys.iter())
        .map(|k| {
            let dir = if k.desc { "desc" } else { "asc" };
            let nulls = if k.nulls == Nulls::First {
                "first"
            } else {
                "last"
            };
            format!("{} {dir} nulls {nulls}", operand(&k.col))
        })
        .collect();
    list.join(", ")
}

/// An estimate of rows: whole when it is, else with one decimal.
fn number(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

fn millis(us: u64) -> String {
    format!("{:.2} ms", us as f64 / 1000.0)
}

fn bytes(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{:.1} KiB", b as f64 / 1024.0),
        _ => format!("{:.1} MiB", b as f64 / 1_048_576.0),
    }
}
