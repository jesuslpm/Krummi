//! Krummi's queries (module 17; 17.1, the single-table queries PRD): an application describes in a JSON document, or
//! with a fluent Rust API, which rows of one table it wants, filtered, sorted, limited, with some of their columns or
//! with aggregates over all the filtered rows; Krummi validates, plans and executes it, and returns the rows through a
//! cursor.
//!
//! Only this crate depends on `serde` and `serde_json` (CS11 of the queries PRD); the engine's side of the queries is
//! `krummi::query`.

mod json;
mod read;
mod values;
mod version;
mod write;

use krummi::query::{DocumentBudgets, ParamType, QueryTx};
use krummi::{Detail, DocumentCode, Error, ErrorKind, QueryError, Result};

pub use krummi::query::{
    Args, Batch, CancelToken, Cursor, ExecuteOptions, ExecutionLimits, PrepareLimits, Query,
    QueryLimits, ResultColumn, Row, Statement,
};
pub use version::with_reader_version;

use json::{Json, Node};
use read::Reader;
use version::Kind;

/// The budgets of a document for `tx`'s store and `limits`.
fn budgets(tx: &dyn QueryTx, limits: &PrepareLimits) -> Result<DocumentBudgets> {
    tx.queries().limits().document(limits)
}

/// Reads a `query/1` document through its syntax and structure phases.
fn read_query(text: &[u8], budgets: &DocumentBudgets) -> Result<Query> {
    let node = read::parse(text, budgets)?;
    let mut reader = Reader::new(budgets);
    let query = reader.query(&node, "");
    reader.result(query)
}

/// Prepares the `query/1` document `document` in `tx` with the store's budgets (CU13, CU19, CU21): it reads it,
/// validates it against the catalog `tx` sees, normalizes it and plans it.
pub fn prepare(tx: &dyn QueryTx, document: impl AsRef<[u8]>) -> Result<Statement> {
    prepare_with(tx, document, &PrepareLimits::default())
}

/// As [`prepare`], with the budgets of the document and its planning that `limits` gives.
pub fn prepare_with(
    tx: &dyn QueryTx,
    document: impl AsRef<[u8]>,
    limits: &PrepareLimits,
) -> Result<Statement> {
    let budgets = budgets(tx, limits)?;
    let query = read_query(document.as_ref(), &budgets)?;
    Statement::prepare(tx, query, "", limits)
}

/// An `execution/1` document read through its structure phase.
struct ExecutionDoc {
    query: Query,
    args: Vec<Node>,
    limits: Option<Node>,
}

fn read_execution(text: &[u8], budgets: &DocumentBudgets) -> Result<ExecutionDoc> {
    let node = read::parse(text, budgets)?;
    let mut reader = Reader::new(budgets);
    let doc = execution_structure(&mut reader, &node);
    reader.result(doc)
}

fn execution_structure(reader: &mut Reader<'_>, node: &Node) -> Option<ExecutionDoc> {
    let Json::Object(members) = &node.value else {
        return reader_object_error(reader, node);
    };
    let get = |name: &str| members.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    reader.top_object(
        node,
        &["krummi", "statement", "args", "limits"],
        &["krummi", "statement", "args"],
    );
    let kind_ok = reader.kind_of(node, Kind::Execution);
    let query = get("statement").and_then(|s| reader.query(s, "/statement"));
    let args = get("args").and_then(|a| match &a.value {
        Json::Array(items) => Some((a, items.clone())),
        _ => {
            reader.wrong_kind_at(a, "/args", "an array");
            None
        }
    });
    let limits = get("limits").cloned();
    if let Some(limits) = &limits {
        reader.limits_structure(limits);
    }
    let (query, (args_node, args)) = (query?, args?);
    if args.len() != query.params.len() {
        reader.invalid_args(args_node, args.len(), query.params.len());
    }
    kind_ok.then_some(ExecutionDoc {
        query,
        args,
        limits,
    })
}

fn reader_object_error<T>(reader: &mut Reader<'_>, node: &Node) -> Option<T> {
    reader.wrong_kind_at(node, "", "an object");
    None
}

/// The value of the parameter of `ty` in `node`, at `/args/{at}` (CU4, CU6).
fn arg_value(args: &mut Args, at: usize, ty: ParamType, node: &Node) -> Result<()> {
    let invalid = |found: &Node| -> Error {
        QueryError::new(
            ErrorKind::InvalidValue,
            format!("the value of parameter {at} is not a valid {ty}"),
        )
        .at(format!("/args/{at}"))
        .expected(Detail::text(ty.to_string()))
        .found(Detail::Json(json_text(found).into()))
        .into()
    };
    match ty {
        ParamType::Scalar(s) => {
            let value = values::read(s, node).ok_or_else(|| invalid(node))?;
            args.set(at, value).map_err(|_| invalid(node))
        }
        ParamType::List(s) => match &node.value {
            Json::Null => args.set_list(at, None),
            Json::Array(items) => {
                let mut list = Vec::with_capacity(items.len());
                for item in items {
                    match values::read(s, item) {
                        Some(v) if v != krummi::table::value::Value::Null => list.push(v),
                        _ => return Err(invalid(node)),
                    }
                }
                args.set_list(at, Some(list)).map_err(|_| invalid(node))
            }
            _ => Err(invalid(node)),
        },
    }
}

/// A value of a document written back as JSON, for `found` in errors.
fn json_text(node: &Node) -> String {
    match &node.value {
        Json::Null => "null".to_owned(),
        Json::Bool(b) => b.to_string(),
        Json::Number(t) => t.clone(),
        Json::String(s) => values::string(s),
        Json::Array(items) => {
            let inner: Vec<String> = items.iter().map(json_text).collect();
            format!("[{}]", inner.join(","))
        }
        Json::Object(members) => {
            let inner: Vec<String> = members
                .iter()
                .map(|(n, v)| format!("{}:{}", values::string(n), json_text(v)))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
    }
}

/// The budgets of an execution document's `limits` (CU4): each one a `u64` in its text form.
fn execution_limits(limits: Option<&Node>) -> Result<ExecutionLimits> {
    let mut out = ExecutionLimits::default();
    let Some(Node {
        value: Json::Object(members),
        ..
    }) = limits
    else {
        return Ok(out);
    };
    for (name, value) in members {
        let parsed = match &value.value {
            Json::String(t) => {
                values::read(krummi::query::ScalarType::U64, value).and_then(|v| match v {
                    krummi::table::value::Value::U64(v) if !t.is_empty() => Some(v),
                    _ => None,
                })
            }
            _ => None,
        };
        let Some(v) = parsed else {
            return Err(QueryError::new(
                ErrorKind::InvalidOptions,
                format!("the budget {name} is not a u64 in its text form"),
            )
            .at(format!("/limits/{}", json::escape(name)))
            .expected(Detail::text("a u64 as a decimal string"))
            .found(Detail::Json(json_text(value).into()))
            .into());
        };
        let slot = match name.as_str() {
            "memory_bytes" => &mut out.memory_bytes,
            "spill_bytes" => &mut out.spill_bytes,
            "rows_examined" => &mut out.rows_examined,
            "deadline_ms" => &mut out.deadline_ms,
            "in_list" => &mut out.in_list,
            _ => unreachable!("the structure phase checked the names"),
        };
        *slot = Some(v);
    }
    Ok(out)
}

/// Executes the `execution/1` document `document` in `tx` (CU4): its statement is prepared with the paths of its errors
/// under `/statement`, its `args` are read after the statement is valid (a value in another form fails with invalid
/// value at `/args/i`), and its `limits` take the store's for the budgets they leave out. `options` gives the batch
/// size and the cancellation token; its limits are replaced by the document's.
pub fn execute<'t>(
    tx: &'t dyn QueryTx,
    document: impl AsRef<[u8]>,
    options: &ExecuteOptions,
) -> Result<Cursor<'t>> {
    let budgets = budgets(tx, &PrepareLimits::default())?;
    let doc = read_execution(document.as_ref(), &budgets)?;
    let statement = Statement::prepare(tx, doc.query, "/statement", &PrepareLimits::default())?;
    let mut args = statement.args();
    for (at, node) in doc.args.iter().enumerate() {
        let ty = args.param_type(at).expect("as many args as params");
        arg_value(&mut args, at, ty, node)?;
    }
    let limits = execution_limits(doc.limits.as_ref())?;
    let options = ExecuteOptions {
        limits,
        ..options.clone()
    };
    statement.execute(tx, &args, &options)
}

/// Sets `args` from a JSON array of values (the form of `args` in `execution/1`), each at `/args/i` in its errors.
pub fn set_args(args: &mut Args, values: impl AsRef<[u8]>) -> Result<()> {
    let budgets = DocumentBudgets {
        document_bytes: u64::MAX,
        depth: 128,
        nodes: u64::MAX,
        params: u64::MAX,
        planning: 0,
    };
    let node = read::parse(values.as_ref(), &budgets)?;
    let Json::Array(items) = &node.value else {
        return Err(QueryError::document(
            DocumentCode::WrongKind,
            "",
            Some(Detail::text("an array")),
            Some(Detail::text(node.value.kind())),
            "the values are not an array",
        )
        .into());
    };
    if items.len() != args.len() {
        return Err(QueryError::document(
            DocumentCode::InvalidArgs,
            "",
            Some(Detail::text(format!("{} values", args.len()))),
            Some(Detail::text(format!("{} values", items.len()))),
            "the values are not as many as the parameters",
        )
        .into());
    }
    for (at, item) in items.iter().enumerate() {
        let ty = args.param_type(at).expect("in range");
        arg_value(args, at, ty, item)?;
    }
    Ok(())
}

/// Rewrites a `query/1` or `execution/1` document in Krummi's form, without normalizing it (CU20). An execution's
/// values are written in the forms Krummi writes, and its limits as given.
pub fn rewrite(document: impl AsRef<[u8]>) -> Result<String> {
    let budgets = QueryLimits::default().document(&PrepareLimits::default())?;
    let text = document.as_ref();
    let node = read::parse(text, &budgets)?;
    let is_execution = matches!(&node.value, Json::Object(m) if m.iter().any(|(n, v)| n == "krummi"
        && matches!(&v.value, Json::String(s) if s.starts_with("execution/"))));
    if !is_execution {
        return Ok(write::query(&read_query(text, &budgets)?));
    }
    let doc = read_execution(text, &budgets)?;
    let mut out = format!(
        "{{\"krummi\":{},\"statement\":",
        values::string(&version::written("execution"))
    );
    write::write_query(&mut out, &doc.query);
    out.push_str(",\"args\":[");
    for (at, (node, param)) in doc.args.iter().zip(&doc.query.params).enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&canonical_arg(at, param.ty, node)?);
    }
    out.push(']');
    if let Some(limits) = &doc.limits {
        let parsed = execution_limits(Some(limits))?;
        out.push_str(",\"limits\":{");
        let mut first = true;
        for (name, value) in [
            ("memory_bytes", parsed.memory_bytes),
            ("spill_bytes", parsed.spill_bytes),
            ("rows_examined", parsed.rows_examined),
            ("deadline_ms", parsed.deadline_ms),
            ("in_list", parsed.in_list),
        ] {
            if let Some(v) = value {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&format!("\"{name}\":\"{v}\""));
            }
        }
        out.push('}');
    }
    out.push('}');
    Ok(out)
}

/// The value of an argument in Krummi's form.
fn canonical_arg(at: usize, ty: ParamType, node: &Node) -> Result<String> {
    let invalid = || -> Error {
        QueryError::new(
            ErrorKind::InvalidValue,
            format!("the value of parameter {at} is not a valid {ty}"),
        )
        .at(format!("/args/{at}"))
        .expected(Detail::text(ty.to_string()))
        .found(Detail::Json(json_text(node).into()))
        .into()
    };
    match ty {
        ParamType::Scalar(s) => Ok(values::write(&values::read(s, node).ok_or_else(invalid)?)),
        ParamType::List(s) => match &node.value {
            Json::Null => Ok("null".to_owned()),
            Json::Array(items) => {
                let mut parts = Vec::with_capacity(items.len());
                for item in items {
                    match values::read(s, item) {
                        Some(v) if v != krummi::table::value::Value::Null => {
                            parts.push(values::write(&v))
                        }
                        _ => return Err(invalid()),
                    }
                }
                Ok(format!("[{}]", parts.join(",")))
            }
            _ => Err(invalid()),
        },
    }
}

/// Validates the `query/1` document `document` against the catalog `tx` sees, without executing it, and returns its
/// normalized form with its `bind` (CU7, CU20), or the error.
pub fn validate(tx: &dyn QueryTx, document: impl AsRef<[u8]>) -> Result<String> {
    let statement = prepare(tx, document)?;
    let mut query = krummi::query::normalized(statement.query());
    let (table, columns) = statement.bound_identities();
    query.bind = Some(krummi::query::Bind {
        table,
        columns,
        at: krummi::query::Place::default(),
    });
    Ok(write::query(&query))
}

/// Writes a query in Krummi's form.
pub fn write_query(query: &Query) -> String {
    write::query(query)
}

/// The error object of CS10 for `error` (CU19): `class`, `code` (for an invalid document), `path` or `line` and
/// `column`, `expected`, `found` and `message`, in this order, the members it has.
pub fn error_object(error: &Error) -> String {
    let mut out = format!("{{\"class\":{}", values::string(error.kind().class_name()));
    let detail = |d: &Detail| match d {
        Detail::Text(t) => values::string(t),
        Detail::Json(j) => j.to_string(),
        Detail::Null => "null".to_owned(),
    };
    let message = match error.query() {
        Some(q) => {
            if let Some(code) = q.code {
                out.push_str(&format!(",\"code\":{}", values::string(code.name())));
            }
            if let Some(path) = &q.path {
                out.push_str(&format!(",\"path\":{}", values::string(path)));
            }
            if let Some((line, column)) = q.position {
                out.push_str(&format!(",\"line\":{line},\"column\":{column}"));
            }
            if let Some(e) = &q.expected {
                out.push_str(&format!(",\"expected\":{}", detail(e)));
            }
            if let Some(f) = &q.found {
                out.push_str(&format!(",\"found\":{}", detail(f)));
            }
            q.message.to_string()
        }
        None => error.to_string(),
    };
    out.push_str(&format!(",\"message\":{}}}", values::string(&message)));
    out
}
