//! Krummi's form of documents (*Salida* of the single-table queries PRD): members in the order of CU2 to CU5
//! (`krummi`, `table`, `bind`, `params`, `root`; in each node and expression `op`, its members in the order of CU2 and
//! CU3 and `input` last; in a declaration `type`, its descriptor's members and then `name`), no spaces, and the kind and
//! version as `query/1` for 1.0.

use std::fmt::Write as _;

use krummi::query::{
    Aggregate, Chain, ColumnRef, Expr, Output, Param, ParamRef, ParamType, Query, ScalarType,
};
use krummi::table::Nulls;

use crate::values::string;
use crate::version;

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
        string(&version::written("query")),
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
    out.push_str(",\"params\":[");
    for (i, p) in query.params.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        param(out, p);
    }
    out.push_str("],\"root\":");
    chain(out, &query.chain);
    out.push('}');
}

fn param(out: &mut String, p: &Param) {
    descriptor(out, p.ty, p.name.as_deref());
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
                out.push_str(",\"columns\":[");
                for (i, c) in columns.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    col(out, c);
                }
                out.push_str("],\"input\":");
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
                out.push_str(",\"keys\":[");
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
                out.push_str("],\"input\":");
            }
        }
        Output::Aggregate(aggregates) => {
            open(out, "aggregate");
            out.push_str(",\"aggregates\":[");
            for (i, a) in aggregates.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                aggregate(out, a);
            }
            out.push_str("],\"input\":");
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
