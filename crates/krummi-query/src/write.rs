//! Krummi's form of documents (*Salida* of the single-table queries PRD): members in the order of CU2 to CU5
//! (`krummi`, `table`, `bind`, `params`, `root`; in each node and expression `op`, its members in the order of CU2 and
//! CU3 and `input` last; in a declaration `type`, its descriptor's members and then `name`), no spaces, and the kind and
//! version as `query/1` for 1.0. A plan's members go in the order of PE2–PE6 of the plans and explain PRD (`krummi`,
//! `refs`, `params`, `root`; in each operator `op`, its members in the order of PE3 and `input` or `inputs` last; in an
//! interval `eq`, `lower`, `upper`, the ones it has), PE22.

use std::fmt::Write as _;

use krummi::query::{
    Aggregate, Chain, ColumnRef, EqValue, Expr, Op, Operator, Output, Param, ParamRef, ParamType,
    Plan, Query, Range, RangeBound, ScalarType, SortKey,
};
use krummi::table::Nulls;

use crate::values::string;
use crate::version::{self, Kind};

/// The release whose versions have every construct of `e` (TJ19).
fn expr_release(e: &Expr) -> usize {
    let own = version::added(e.op());
    match e {
        Expr::And { args, .. } | Expr::Or { args, .. } => {
            args.iter().map(expr_release).fold(own, usize::max)
        }
        Expr::Not { arg, .. } => own.max(expr_release(arg)),
        _ => own,
    }
}

/// The release whose versions have every construct of `query`: Krummi writes it with that release's version.
pub(crate) fn query_release(query: &Query) -> usize {
    (query.chain.filter.as_ref()).map_or(0, |f| expr_release(&f.predicate))
}

/// The release whose versions have every construct of `plan`.
pub(crate) fn plan_release(plan: &Plan) -> usize {
    fn operator(o: &Operator) -> usize {
        let own = match &o.op {
            Op::Filter { predicate, .. } => expr_release(predicate),
            _ => 0,
        };
        o.op.inputs().iter().map(operator).fold(own, usize::max)
    }
    operator(&plan.root)
}

/// `query` in Krummi's form.
pub(crate) fn query(query: &Query) -> String {
    let mut out = String::new();
    write_query(&mut out, query);
    out
}

pub(crate) fn write_query(out: &mut String, query: &Query) {
    let _ = write!(
        out,
        "{{\"krummi\":{},\"table\":{}",
        string(&version::written(Kind::Query, query_release(query))),
        string(&query.table)
    );
    if let Some(bind) = &query.bind {
        let _ = write!(
            out,
            ",\"bind\":{{\"table\":{},\"columns\":{{",
            string(&format!("{:016x}", bind.table))
        );
        for (i, (name, id)) in bind.columns.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}:{}", string(name), string(&format!("{id:016x}")));
        }
        out.push_str("}}");
    }
    params(out, &query.params);
    out.push_str(",\"root\":");
    chain(out, &query.chain);
    out.push('}');
}

/// `,"params":[...]`.
fn params(out: &mut String, params: &[Param]) {
    out.push_str(",\"params\":[");
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        descriptor(out, p.ty, p.name.as_deref());
    }
    out.push(']');
}

fn scalar(out: &mut String, ty: ScalarType) {
    match ty {
        ScalarType::Decimal { precision, scale } => {
            let _ = write!(
                out,
                "{{\"type\":\"decimal\",\"precision\":{precision},\"scale\":{scale}"
            );
        }
        other => {
            let _ = write!(out, "{{\"type\":{}", string(other.name()));
        }
    }
}

fn descriptor(out: &mut String, ty: ParamType, name: Option<&str>) {
    match ty {
        ParamType::Scalar(s) => scalar(out, s),
        ParamType::List(s) => {
            out.push_str("{\"type\":\"list\",\"element\":");
            scalar(out, s);
            out.push('}');
        }
    }
    if let Some(name) = name {
        let _ = write!(out, ",\"name\":{}", string(name));
    }
    out.push('}');
}

fn param_ref(out: &mut String, r: &ParamRef) {
    let _ = write!(out, "{{\"param\":{}}}", r.index);
}

fn col(out: &mut String, c: &ColumnRef) {
    out.push_str(&string(&c.name));
}

/// A list of column names.
fn cols(out: &mut String, cols: &[ColumnRef]) {
    out.push('[');
    for (i, c) in cols.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        col(out, c);
    }
    out.push(']');
}

/// A list of sort keys, each with `desc` and `nulls`.
fn sort_keys(out: &mut String, keys: &[SortKey]) {
    out.push('[');
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"col\":");
        col(out, &k.col);
        let nulls = match k.nulls {
            Nulls::First => "first",
            Nulls::Last => "last",
        };
        let _ = write!(out, ",\"desc\":{},\"nulls\":\"{nulls}\"}}", k.desc);
    }
    out.push(']');
}

fn aggregates(out: &mut String, list: &[Aggregate]) {
    out.push('[');
    for (i, a) in list.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        aggregate(out, a);
    }
    out.push(']');
}

/// The nodes from the root down, each with its input last.
fn chain(out: &mut String, chain: &Chain) {
    let mut closes = 0;
    let mut open = |out: &mut String, op: &str| {
        let _ = write!(out, "{{\"op\":{}", string(op));
        closes += 1;
    };
    match &chain.output {
        Output::Rows {
            sort,
            limit,
            project,
        } => {
            if let Some(columns) = project {
                open(out, "project");
                out.push_str(",\"columns\":");
                cols(out, columns);
                out.push_str(",\"input\":");
            }
            if let Some(limit) = limit {
                open(out, "limit");
                if let Some(c) = &limit.count {
                    out.push_str(",\"count\":");
                    param_ref(out, c);
                }
                if let Some(o) = &limit.offset {
                    out.push_str(",\"offset\":");
                    param_ref(out, o);
                }
                out.push_str(",\"input\":");
            }
            if let Some(keys) = sort {
                open(out, "sort");
                out.push_str(",\"keys\":");
                sort_keys(out, keys);
                out.push_str(",\"input\":");
            }
        }
        Output::Aggregate(aggregates) => {
            open(out, "aggregate");
            out.push_str(",\"aggregates\":");
            self::aggregates(out, aggregates);
            out.push_str(",\"input\":");
        }
    }
    if let Some(filter) = &chain.filter {
        open(out, "filter");
        out.push_str(",\"predicate\":");
        expr(out, &filter.predicate);
        out.push_str(",\"input\":");
    }
    out.push_str("{\"op\":\"scan\"}");
    for _ in 0..closes {
        out.push('}');
    }
}

fn aggregate(out: &mut String, a: &Aggregate) {
    let _ = write!(out, "{{\"fn\":{}", string(a.func.name()));
    if let Some(c) = &a.col {
        out.push_str(",\"col\":");
        col(out, c);
    }
    let _ = write!(out, ",\"as\":{}}}", string(&a.name));
}

pub(crate) fn expr(out: &mut String, e: &Expr) {
    let _ = write!(out, "{{\"op\":{}", string(e.op()));
    match e {
        Expr::Cmp { col: c, value, .. } => {
            out.push_str(",\"col\":");
            col(out, c);
            out.push_str(",\"value\":");
            param_ref(out, value);
        }
        Expr::In { col: c, values, .. } => {
            out.push_str(",\"col\":");
            col(out, c);
            out.push_str(",\"values\":");
            param_ref(out, values);
        }
        Expr::Text { col: c, value, .. } => {
            out.push_str(",\"col\":");
            col(out, c);
            out.push_str(",\"value\":");
            param_ref(out, value);
        }
        Expr::IsNull { col: c, .. } => {
            out.push_str(",\"col\":");
            col(out, c);
        }
        Expr::And { args, .. } | Expr::Or { args, .. } => {
            out.push_str(",\"args\":[");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                expr(out, a);
            }
            out.push(']');
        }
        Expr::Not { arg, .. } => {
            out.push_str(",\"arg\":");
            expr(out, arg);
        }
    }
    out.push('}');
}

/// `plan` in Krummi's form.
pub(crate) fn plan(plan: &Plan) -> String {
    let mut out = String::new();
    write_plan(&mut out, plan);
    out
}

pub(crate) fn write_plan(out: &mut String, plan: &Plan) {
    let _ = write!(
        out,
        "{{\"krummi\":{},\"refs\":[",
        string(&version::written(Kind::Plan, plan_release(plan)))
    );
    let id = |v: u64| string(&format!("{v:016x}"));
    for (i, r) in plan.refs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"table\":{},\"id\":{},\"schema_state\":{},\"schema_version\":{}",
            string(&r.table),
            id(r.id),
            id(r.schema_state),
            r.schema_version
        );
        for (member, pinned) in [("columns", &r.columns), ("indexes", &r.indexes)] {
            let _ = write!(out, ",\"{member}\":{{");
            for (j, p) in pinned.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}:{}", string(&p.name), id(p.id));
            }
            out.push('}');
        }
        out.push('}');
    }
    out.push(']');
    params(out, &plan.params);
    out.push_str(",\"root\":");
    operator(out, &plan.root);
    out.push('}');
}

fn operator(out: &mut String, o: &Operator) {
    let _ = write!(out, "{{\"op\":{}", string(o.op.name()));
    match &o.op {
        Op::TableScan(scan) | Op::IndexScan(scan) => {
            let member = if matches!(o.op, Op::TableScan(_)) {
                "table"
            } else {
                "index"
            };
            let _ = write!(
                out,
                ",\"{member}\":{},\"ranges\":[",
                string(&scan.source.name)
            );
            for (i, r) in scan.ranges.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                range(out, r);
            }
            let _ = write!(out, "],\"dir\":{},\"cols\":", string(scan.dir.name()));
            cols(out, &scan.cols);
        }
        Op::KeyLookup { table, cols: c, .. } => {
            let _ = write!(out, ",\"table\":{},\"cols\":", string(&table.name));
            cols(out, c);
        }
        Op::Filter { predicate, .. } => {
            out.push_str(",\"predicate\":");
            expr(out, predicate);
        }
        Op::Project { columns, .. } => {
            out.push_str(",\"columns\":");
            cols(out, columns);
        }
        Op::Sort { keys, .. } => {
            out.push_str(",\"keys\":");
            sort_keys(out, keys);
        }
        Op::Limit { limit, .. } => {
            if let Some(c) = &limit.count {
                out.push_str(",\"count\":");
                param_ref(out, c);
            }
            if let Some(o) = &limit.offset {
                out.push_str(",\"offset\":");
                param_ref(out, o);
            }
        }
        Op::Aggregate {
            aggregates: list, ..
        } => {
            out.push_str(",\"aggregates\":");
            aggregates(out, list);
        }
        Op::TopK {
            keys, k, offset, ..
        } => {
            out.push_str(",\"keys\":");
            sort_keys(out, keys);
            out.push_str(",\"k\":");
            param_ref(out, k);
            if let Some(o) = offset {
                out.push_str(",\"offset\":");
                param_ref(out, o);
            }
        }
        Op::KeyUnion { .. } | Op::KeyIntersect { .. } => {}
    }
    match &o.op {
        Op::KeyUnion { inputs } | Op::KeyIntersect { inputs } => {
            out.push_str(",\"inputs\":[");
            for (i, input) in inputs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                operator(out, input);
            }
            out.push(']');
        }
        other => {
            if let [input] = other.inputs() {
                out.push_str(",\"input\":");
                operator(out, input);
            }
        }
    }
    out.push('}');
}

/// An interval with the members it has, in the order `eq`, `lower`, `upper`.
fn range(out: &mut String, r: &Range) {
    out.push('{');
    let mut first = true;
    let mut member = |out: &mut String, name: &str| {
        if !first {
            out.push(',');
        }
        first = false;
        let _ = write!(out, "\"{name}\":[");
    };
    if !r.eq.is_empty() {
        member(out, "eq");
        for (i, e) in r.eq.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match e {
                EqValue::Param(p) => param_ref(out, p),
                EqValue::IsNull(_) => out.push_str("{\"is_null\":true}"),
            }
        }
        out.push(']');
    }
    for (name, list) in [("lower", &r.lower), ("upper", &r.upper)] {
        if !list.is_empty() {
            member(out, name);
            bounds(out, list);
            out.push(']');
        }
    }
    out.push('}');
}

fn bounds(out: &mut String, list: &[RangeBound]) {
    for (i, b) in list.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"value\":");
        param_ref(out, &b.value);
        let _ = write!(out, ",\"inclusive\":{}}}", b.inclusive);
    }
}
