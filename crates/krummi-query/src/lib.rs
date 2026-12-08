//! Krummi's queries (module 17; 17.1, the single-table queries PRD): an application describes in a JSON document, or
//! with a fluent Rust API, which rows of one table it wants, filtered, sorted, limited, with some of their columns or
//! with aggregates over all the filtered rows; Krummi validates, plans and executes it, and returns the rows through a
//! cursor.
//!
//! Only this crate depends on `serde` and `serde_json` (CS11 of the queries PRD); the engine's side of the queries is
//! `krummi::query`.

mod bounded;
mod comparison;
mod explain;
pub mod fluent;
mod json;

/// The usage guide of the queries, `docs/guides/queries.md`: every Rust example in it runs as a doctest of this crate.
#[cfg(doctest)]
mod guides {
    macro_rules! guide {
        ($name:ident, $file:literal) => {
            #[doc = include_str!(concat!("../../../docs/guides/", $file))]
            struct $name;
        };
    }

    guide!(Queries, "queries.md");
}
mod read;
mod schema;
mod store;
mod values;
mod version;
mod write;

use krummi::query::{DocumentBudgets, EXECUTION_BUDGETS, ParamType, Plan, QueryTx};
use krummi::table::value::Value;
use krummi::{Detail, DocumentCode, Error, ErrorKind, QueryError, Result};

pub use bounded::{MAX_BOUNDED_ROWS, execute_bounded};
pub use comparison::{compare, with_altered_reference};
pub use krummi::query::{
    Args, CancelToken, Confidence, Cursor, ExecuteOptions, ExecutionLimits, ExecutionRecord,
    ExecutionSink, Explain, Origin, Outcome, PrepareLimits, PreparedColumn, Query, QueryLimits,
    RecordNode, RecordedStatement, ResultColumn, Role, Row, Statement,
};
/// The types a column of a row is read as (LT2 of the typed reads PRD), and what a typed read asks for.
pub use krummi::table::projection::{
    ByColumn, Bytes, ColumnIndex, Date, Duration, JsonDocument, Positional, ReadAs, Text,
    TextBytes, Time, Timestamp, Typed, Vector,
};
pub use krummi::{ColumnRead, ids::Ulid, ids::Uuid, table::value::Decimal};
pub use schema::{DocumentKind, json_schema};
pub use store::describe_store;
pub use version::with_reader_version;

use json::{Json, Node};
use read::{Reader, StatementDoc};
use version::Kind;

/// The budgets of a document for `tx`'s store and `limits`.
fn budgets(tx: &dyn QueryTx, limits: &PrepareLimits) -> Result<DocumentBudgets> {
    tx.queries().limits().document(limits)
}

/// Reads the `query/1` document `node` through its structure phase.
fn read_query(node: &Node, budgets: &DocumentBudgets) -> Result<Query> {
    let mut reader = Reader::new(budgets);
    let query = reader.query(node, "");
    reader.result(query)
}

/// Reads the `plan/1` document `node` through its structure phase.
fn read_plan(node: &Node, budgets: &DocumentBudgets) -> Result<Plan> {
    let mut reader = Reader::new(budgets);
    let plan = reader.plan(node, "");
    reader.result(plan)
}

/// The kind the `krummi` member of the document `node` names, when it has one in the form of a kind and a version:
/// what a call that accepts several kinds reads it as. Any other document is read as a query, which reports what is
/// wrong with it.
fn kind_named(node: &Node) -> Option<&str> {
    let Json::Object(members) = &node.value else {
        return None;
    };
    members.iter().find_map(|(n, v)| match &v.value {
        Json::String(t) if n == "krummi" => version::kind_named(t),
        _ => None,
    })
}

/// Fails with `unsupported_version` at `/krummi` when the document `node` names a kind that is not one of `kinds`
/// (PE1, PE22): its other members belong to that kind, so they are not read as one of `kinds`.
fn only_kinds(node: &Node, kinds: &[Kind]) -> Result<()> {
    let Some(named) = kind_named(node) else {
        return Ok(());
    };
    if kinds.iter().any(|k| k.name() == named) {
        return Ok(());
    }
    let expected: Vec<String> = kinds.iter().map(|k| version::expected(*k)).collect();
    let found = krummi_member(node).unwrap_or(named);
    Err(QueryError::document(
        DocumentCode::UnsupportedVersion,
        "/krummi",
        Some(Detail::text(expected.join(" or "))),
        Some(Detail::text(found)),
        format!("this call does not take {found} documents"),
    )
    .into())
}

/// The text of the `krummi` member of the document `node`, when it has one.
fn krummi_member(node: &Node) -> Option<&str> {
    let Json::Object(members) = &node.value else {
        return None;
    };
    members.iter().find_map(|(n, v)| match &v.value {
        Json::String(t) if n == "krummi" => Some(t.as_str()),
        _ => None,
    })
}

/// Prepares `plan`, read from a document whose `krummi` is `found`, with `prefix` before the paths of its errors (PE1,
/// PE22): a plan that reads a multi-entry index, which only the catalog tells, fails with `unsupported_version` at its
/// `krummi` when its version does not have them, as a reader of that version would (TJ14, TJ19).
fn prepare_plan(
    tx: &dyn QueryTx,
    plan: Plan,
    found: &str,
    prefix: &str,
    limits: &PrepareLimits,
) -> Result<Statement> {
    const CONSTRUCT: &str = version::MULTI_ENTRY_INDEX;
    let statement = Statement::prepare_plan(tx, plan, prefix, limits)?;
    let admitted =
        version::check(found, Kind::Plan).is_ok_and(|v| version::has(Kind::Plan, v, CONSTRUCT));
    if statement.plan().is_some_and(|p| p.multi_entry) && !admitted {
        let expected = version::written(Kind::Plan, version::added(CONSTRUCT));
        return Err(QueryError::document(
            DocumentCode::UnsupportedVersion,
            format!("{prefix}/krummi"),
            Some(Detail::text(expected.as_str())),
            Some(Detail::text(found)),
            format!("a {found} document does not read multi-entry indexes, which {expected} added"),
        )
        .into());
    }
    Ok(statement)
}

/// Prepares the `query/1` or `plan/1` document `document` in `tx` with the store's budgets (CU13, CU19, CU21, PE1): it
/// reads it and validates it against the catalog `tx` sees; a query is normalized and planned, a plan compiled as it is,
/// without planning. Another kind of document fails with `unsupported_version`.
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
    let node = read::parse(document.as_ref(), &budgets)?;
    only_kinds(&node, &[Kind::Query, Kind::Plan])?;
    if kind_named(&node) == Some("plan") {
        let found = krummi_member(&node).unwrap_or_default();
        return prepare_plan(tx, read_plan(&node, &budgets)?, found, "", limits);
    }
    let query = read_query(&node, &budgets)?;
    Statement::prepare(tx, query, "", limits)
}

/// An `execution/1` document read through its structure phase.
struct ExecutionDoc {
    statement: StatementDoc,
    /// The `krummi` of its statement.
    declared: String,
    args: Vec<Node>,
    limits: Option<Node>,
}

/// The path of an execution document's statement, before the paths of its errors.
const STATEMENT: &str = "/statement";

/// Reads the execution document `node` through its structure phase; its statement's places are then its own pointers,
/// without [`STATEMENT`] (see [`StatementDoc::relative_to`]).
fn read_execution(node: &Node, budgets: &DocumentBudgets) -> Result<ExecutionDoc> {
    let mut reader = Reader::new(budgets);
    let doc = execution_structure(&mut reader, node);
    let mut doc = reader.result(doc)?;
    doc.statement.relative_to(STATEMENT);
    Ok(doc)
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
    let version = reader.kind_of(node, Kind::Execution);
    let statement = get("statement").and_then(|s| reader.statement(s, STATEMENT, version));
    let declared = get("statement").and_then(krummi_member).unwrap_or_default();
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
    let (statement, (args_node, args)) = (statement?, args?);
    let params = statement.params().len();
    if args.len() != params {
        reader.invalid_args(args_node, args.len(), params);
    }
    version.is_some().then(|| ExecutionDoc {
        statement,
        declared: declared.to_owned(),
        args,
        limits,
    })
}

fn reader_object_error<T>(reader: &mut Reader<'_>, node: &Node) -> Option<T> {
    reader.wrong_kind_at(node, "", "an object");
    None
}

/// The value of an argument: a scalar, or the elements of a list (`None` for a null list).
enum ArgValue {
    Scalar(Value<'static>),
    List(Option<Vec<Value<'static>>>),
}

/// The value of the parameter `at`, of type `ty`, that `node` holds (CU4, CU6): in an accepted form of its type, or
/// for a list an array of such values without nulls, or a null list; else invalid value at `/args/{at}`.
fn read_arg(at: usize, ty: ParamType, node: &Node) -> Result<ArgValue> {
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
        ParamType::Scalar(s) => values::read(s, node)
            .map(ArgValue::Scalar)
            .ok_or_else(invalid),
        ParamType::List(s) => match &node.value {
            Json::Null => Ok(ArgValue::List(None)),
            Json::Array(items) => items
                .iter()
                .map(|item| match values::read(s, item) {
                    Some(Value::Null) | None => Err(invalid()),
                    Some(v) => Ok(v),
                })
                .collect::<Result<Vec<_>>>()
                .map(|list| ArgValue::List(Some(list))),
            _ => Err(invalid()),
        },
    }
}

/// Sets the parameter `at` of `args` to the value `node` holds.
fn arg_value(args: &mut Args, at: usize, ty: ParamType, node: &Node) -> Result<()> {
    match read_arg(at, ty, node)? {
        ArgValue::Scalar(v) => args.set(at, v),
        ArgValue::List(list) => args.set_list(at, list),
    }
}

/// A value of a document written back as JSON, for `found` in errors.
pub(crate) fn json_text(node: &Node) -> String {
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

/// The budgets of an execution document's `limits` (CU4): each one a `u64` in its text form, else invalid options.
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
        let parsed = match values::read(krummi::query::ScalarType::U64, value) {
            Some(Value::U64(v)) => Some(v),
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
        let (_, slot) = EXECUTION_BUDGETS
            .iter()
            .find(|(n, _)| n == name)
            .expect("the structure phase checked the names");
        *slot(&mut out) = Some(v);
    }
    Ok(out)
}

/// An execution document prepared: its statement, its values and the options it runs with.
pub(crate) struct Prepared {
    pub statement: Statement,
    pub args: Args,
    pub options: ExecuteOptions,
}

/// Reads the `execution/1` or `execution/1.1` document `document` and prepares it in `tx` (CU4, PE22): its statement,
/// a query or a plan, with the paths of its errors under `/statement`, its `args`, read after the statement is valid (a
/// value in another form fails with invalid value at `/args/i`), and `options` with each budget of its `limits` in
/// place of the one `options` gives.
pub(crate) fn prepare_execution(
    tx: &dyn QueryTx,
    document: &[u8],
    options: &ExecuteOptions,
) -> Result<Prepared> {
    let budgets = budgets(tx, &PrepareLimits::default())?;
    let doc = read_execution(&read::parse(document, &budgets)?, &budgets)?;
    let limits = PrepareLimits::default();
    let statement = match doc.statement {
        StatementDoc::Query(query) => Statement::prepare(tx, query, STATEMENT, &limits)?,
        StatementDoc::Plan(plan) => prepare_plan(tx, plan, &doc.declared, STATEMENT, &limits)?,
    };
    let mut args = statement.args();
    for (at, node) in doc.args.iter().enumerate() {
        let ty = args.param_type(at).expect("as many args as params");
        arg_value(&mut args, at, ty, node)?;
    }
    let document_limits = execution_limits(doc.limits.as_ref())?;
    let mut options = options.clone();
    for (_, slot) in EXECUTION_BUDGETS {
        let mut given = document_limits;
        if let Some(v) = *slot(&mut given) {
            *slot(&mut options.limits) = Some(v);
        }
    }
    Ok(Prepared {
        statement,
        args,
        options,
    })
}

/// Executes the `execution/1`, `execution/1.1` or `execution/1.2` document `document` in `tx` (CU4, PE22, TJ19): its
/// statement, a query or a plan, is prepared with the paths of its errors under `/statement`, its `args` are read after the statement is valid
/// (a value in another form fails with invalid value at `/args/i`), and each budget of its `limits` takes the place of
/// the one `options` gives; a budget that neither gives takes the store's. `options` also gives the batch size and the cancellation token.
pub fn execute<'t>(
    tx: &'t dyn QueryTx,
    document: impl AsRef<[u8]>,
    options: &ExecuteOptions,
) -> Result<Cursor<'t>> {
    let prepared = prepare_execution(tx, document.as_ref(), options)?;
    (prepared.statement).execute(tx, &prepared.args, &prepared.options)
}

/// Sets `args` from a JSON array of values (the form of `args` in `execution/1`), each at `/args/i` in its errors.
pub fn set_args(args: &mut Args, values: impl AsRef<[u8]>) -> Result<()> {
    // The values are no query document: no budget of a document applies to them (a list for `in` may be long; the
    // caller already holds their bytes), their nesting has only the JSON ceiling of the reader, and reading values
    // plans nothing, so its planning budget is zero.
    let budgets = DocumentBudgets {
        document_bytes: u64::MAX,
        depth: u64::MAX,
        nodes: u64::MAX,
        params: u64::MAX,
        planning: 0,
        ranges: u64::MAX,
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

/// Explains `statement` in `tx` (PE9–PE13) and writes its `explain/1` document in Krummi's form: the plan Krummi
/// chooses, without values or with them, the normalized query of a query statement, the values in `args` when it was
/// explained with them, and the diagnostics, with what the execution did when it was explained with execution. A
/// failure of the checks before explaining, or of the wait for a sample of an execution (PE10), fails the call; a
/// failure of the execution once it started is in the document. An explanation that would pass the JSON nesting
/// ceiling, which no budget raises, fails with invalid document and `too_deep` before anything executes, at the path of
/// its first value past the ceiling (`/plan/...` or `/query/...`), not a path of the statement (PE27).
pub fn explain(tx: &dyn QueryTx, statement: &Statement, how: Explain<'_>) -> Result<String> {
    let explanation = statement.explain_checked(tx, how, &within_the_nesting_ceiling)?;
    Ok(explain::document(&explain::ExplainDoc::of(
        explanation,
        how.args(),
    )))
}

/// Krummi writes no explanation it could not read back (PE27): the plan and the normalized query, in the places they
/// take in an `explain/1` document, may not pass the JSON nesting ceiling, or explaining fails with `too_deep` at the
/// first value past it, before anything executes. The reader that [`rewrite`] uses decides it, on the members of
/// `explain/1` that [`explain::document`] writes first, in its order: `krummi`, `plan` and `query`. The rest of the
/// document, `args` and `diagnostics`, nests only a few levels.
fn within_the_nesting_ceiling(plan: &Plan, query: Option<&krummi::query::Query>) -> Result<()> {
    let mut skeleton = format!(r#"{{"krummi":"explain/1","plan":{}"#, write::plan(plan));
    if let Some(query) = query {
        skeleton.push_str(&format!(r#","query":{}"#, write::query(query)));
    }
    skeleton.push('}');
    match json::parse(skeleton.as_bytes()) {
        Err(too_deep @ json::SyntaxError::TooDeep { .. }) => Err(read::syntax_error(too_deep)),
        // Krummi writes well-formed JSON without repeated members: the ceiling is the only way it can fail.
        Err(_) | Ok(_) => Ok(()),
    }
}

/// The text form of the `explain/1` document `document` for people (PE14): a header, then one line per operator in
/// preorder, indented by its depth. It takes the explanations that [`rewrite`] takes; another kind of document fails
/// with `unsupported_version`. Krummi does not read this text, and its layout is not a contract.
pub fn explain_text(document: impl AsRef<[u8]>) -> Result<String> {
    let budgets = QueryLimits::default().document(&PrepareLimits::default())?;
    let node = read::parse(document.as_ref(), &budgets)?;
    only_kinds(&node, &[Kind::Explain])?;
    Ok(explain::text(&read_explanation(&node, &budgets)?))
}

/// Reads the `explain/1` document `node`: its structure, then the values of its `args` for its plan's parameters.
fn read_explanation(node: &Node, budgets: &DocumentBudgets) -> Result<explain::ExplainDoc> {
    let mut reader = Reader::new(budgets);
    let read = reader.explanation(node);
    let (mut doc, args) = reader.result(read)?;
    if let Some(args) = args {
        let texts = (args.iter().zip(&doc.plan.params).enumerate())
            .map(|(at, (node, param))| canonical_arg(at, param.ty, node))
            .collect::<Result<Vec<_>>>()?;
        doc.args = Some(texts);
    }
    Ok(doc)
}

/// Rewrites a `query/1`, `plan/1`, `execution/1` or `explain/1` document in Krummi's form, without normalizing it (CU20,
/// PE22, TJ19). Each document is written with the lowest version of its kind that has its constructs: a query or a plan
/// with `prefix` or `like` as `query/1.1` or `plan/1.1`, an execution as `execution/1.2` when its statement is of those
/// versions, else as `execution/1.1` when its statement is a plan, the lowest version that has one, and as
/// `execution/1` otherwise. A plan with an `index_scan`, alone, as an execution's statement or in an explanation,
/// keeps its declared version when its constructs need no later one: `rewrite` has no catalog to tell whether it reads
/// a multi-entry index, which needs `plan/1.1` (TJ14). An execution's values are written in the forms Krummi writes,
/// and its limits as given. An explanation's `nodes` must have one entry per operator of its plan, in preorder and with its pointer,
/// with the members of the execution only when it has `execution` (`invalid_diagnostics` and the codes of the
/// structure).
pub fn rewrite(document: impl AsRef<[u8]>) -> Result<String> {
    let budgets = QueryLimits::default().document(&PrepareLimits::default())?;
    let text = document.as_ref();
    let node = read::parse(text, &budgets)?;
    only_kinds(
        &node,
        &[Kind::Query, Kind::Plan, Kind::Execution, Kind::Explain],
    )?;
    match kind_named(&node) {
        Some("execution") => {}
        Some("explain") => {
            let doc = read_explanation(&node, &budgets)?;
            let Json::Object(members) = &node.value else {
                unreachable!("an explanation that was read is an object")
            };
            let declared = (members.iter().find(|(n, _)| n == "plan"))
                .and_then(|(_, plan)| krummi_member(plan))
                .unwrap_or_default();
            let release = write::rewrite_release(&doc.plan, declared);
            return Ok(explain::document_at(&doc, release));
        }
        Some("plan") => {
            let plan = read_plan(&node, &budgets)?;
            let release = write::rewrite_release(&plan, krummi_member(&node).unwrap_or_default());
            let mut out = String::new();
            write::write_plan(&mut out, &plan, release);
            return Ok(out);
        }
        _ => return Ok(write::query(&read_query(&node, &budgets)?)),
    }
    let doc = read_execution(&node, &budgets)?;
    let mut statement = String::new();
    let release = match &doc.statement {
        StatementDoc::Plan(plan) => {
            let release = write::rewrite_release(plan, &doc.declared);
            write::write_plan(&mut statement, plan, release);
            version::holding(Kind::Plan, release)
        }
        StatementDoc::Query(query) => {
            write::write_query(&mut statement, query);
            version::holding(Kind::Query, write::query_release(query))
        }
    };
    let mut out = format!(
        "{{\"krummi\":{},\"statement\":{statement}",
        values::string(&version::written(Kind::Execution, release))
    );
    out.push_str(",\"args\":[");
    for (at, (node, param)) in doc.args.iter().zip(doc.statement.params()).enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&canonical_arg(at, param.ty, node)?);
    }
    out.push(']');
    if let Some(limits) = &doc.limits {
        let mut parsed = execution_limits(Some(limits))?;
        out.push_str(",\"limits\":{");
        let mut first = true;
        for (name, slot) in EXECUTION_BUDGETS {
            if let Some(v) = *slot(&mut parsed) {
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
    Ok(match read_arg(at, ty, node)? {
        ArgValue::Scalar(v) => values::write(&v),
        ArgValue::List(list) => explain::list_text(list.as_deref()),
    })
}

/// Validates the `query/1` or `plan/1` document `document` against the catalog `tx` sees, without executing it (CU7,
/// CU20, PE22): a query returns its normalized form with its `bind`, a plan itself in Krummi's form, not normalized; or
/// the error. Another kind of document fails with `unsupported_version`.
pub fn validate(tx: &dyn QueryTx, document: impl AsRef<[u8]>) -> Result<String> {
    let budgets = budgets(tx, &PrepareLimits::default())?;
    let node = read::parse(document.as_ref(), &budgets)?;
    only_kinds(&node, &[Kind::Query, Kind::Plan])?;
    if kind_named(&node) == Some("plan") {
        let plan = read_plan(&node, &budgets)?;
        let limits = PrepareLimits::default();
        let found = krummi_member(&node).unwrap_or_default();
        let statement = prepare_plan(tx, plan, found, "", &limits)?;
        return Ok(write::plan(statement.plan().expect("a plan statement")));
    }
    let query = read_query(&node, &budgets)?;
    let statement = Statement::prepare(tx, query, "", &PrepareLimits::default())?;
    let mut query = krummi::query::normalized(statement.query().expect("a query statement"));
    let (table, columns) = statement.bound_identities();
    query.bind = Some(krummi::query::Bind {
        table,
        columns,
        at: krummi::query::Place::default(),
    });
    Ok(write::query(&query))
}

/// A value in the form Krummi writes it in documents (the table of value forms of the single-table queries PRD):
/// the canonical output to compare results, for tests and tools.
pub fn value_text(value: &Value<'_>) -> String {
    values::write(value)
}

/// The value of type `ty` that the JSON text `json` holds, in an accepted form of the table of value forms (CU6), or
/// `None` when it holds none: the reading of a value of `args`, for tests and tools.
pub fn read_value(ty: krummi::query::ScalarType, json: &str) -> Option<Value<'static>> {
    // A value is read with the default size budget of a document; the JSON nesting ceiling bounds its depth, and the
    // nodes, parameters and planning budgets do not apply to the syntax phase.
    let budgets = DocumentBudgets {
        document_bytes: krummi::query::QueryLimits::default()
            .document(&krummi::query::PrepareLimits::default())
            .expect("the defaults are within their maxima")
            .document_bytes,
        depth: u64::MAX,
        nodes: u64::MAX,
        params: u64::MAX,
        planning: 0,
        ranges: u64::MAX,
    };
    let node = read::parse(json.as_bytes(), &budgets).ok()?;
    values::read(ty, &node)
}

/// Writes a query in Krummi's form.
pub fn write_query(query: &Query) -> String {
    write::query(query)
}

/// Writes a plan in Krummi's form, its `plan/1` document: for example the plan of an execution's record (PE21).
pub fn write_plan(plan: &Plan) -> String {
    write::plan(plan)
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
