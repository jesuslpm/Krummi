//! The structure phase of `query/1` and `execution/1` documents (CU2–CU5 and CU19 of the single-table queries PRD):
//! the kind and version, the members and operations, arity, the chain of nodes, the declarations, the references to
//! parameters, names, `bind` and the budgets of nodes, depth and parameters. The first failure in reading order wins.
//! Plans (`plan/1`) have theirs in [`plan`].

mod explain;
mod plan;

pub(crate) use plan::StatementDoc;
#[cfg(test)]
pub(crate) use plan::places;

use krummi::query::{
    Aggregate, AggregateFn, Bind, Chain, CmpOp, ColumnRef, Distance, DocumentBudgets, Expr, Filter,
    Limit, NameRef, Nearest, Operand, Output, Param, ParamRef, ParamType, Place, Projected,
    Quantifier, Query, ScalarType, SortKey, TextOp,
};
use krummi::table::json::{JsonRead, JsonStep, MAX_PATH_STEPS};
use krummi::table::value::VectorElement;
use krummi::table::{Collation, Nulls, VectorMetric};
use krummi::{Detail, DocumentCode, Error, QueryError};

use crate::json::{self, Json, Node, SyntaxError};
use crate::version::{self, Kind, Version};

/// The most bytes of a table name in UTF-8 (B4), and of a column name (E18).
const MAX_NAME: usize = 1024;

/// The operations of an expression, in the order `unknown_op` names those the document's version has.
const OPERATIONS: [&str; 15] = [
    "eq", "lt", "le", "gt", "ge", "in", "prefix", "like", "is_null", "exists", "any", "all", "and",
    "or", "not",
];

/// An error of the document, with the place in the reading order of the value it is about, which decides which wins.
struct Fault {
    order: u32,
    error: QueryError,
}

/// What reading a document collects: its first failure so far.
pub(crate) struct Reader<'b> {
    first: Option<Fault>,
    budgets: &'b DocumentBudgets,
    nodes: u64,
    /// Whether a node or expression passed the `nodes` budget already, so that it is reported once.
    too_many: bool,
    /// The kind and version of the document being read, whose constructs it may have (TJ19).
    declared: (Kind, Version),
    /// The kind and version of the document that holds the one about to be read, if any: an execution its statement,
    /// an explanation its plan and its query.
    holder: Option<(Kind, Version)>,
    /// Whether the expression being read is inside the `where` of a quantifier, where element operands go (TJ11).
    in_where: bool,
}

/// The syntax error of a document as an invalid document error.
pub(crate) fn syntax_error(error: SyntaxError) -> Error {
    match error {
        SyntaxError::Malformed {
            line,
            column,
            message,
        } => QueryError::malformed(
            line,
            column,
            format!("the document is not well-formed JSON: {message}"),
        )
        .into(),
        SyntaxError::TooDeep { path } => QueryError::document(
            DocumentCode::TooDeep,
            path,
            Some(Detail::text("at most 128 levels of JSON nesting")),
            Some(Detail::text("json nesting")),
            "the document nests JSON values deeper than 128 levels",
        )
        .into(),
        SyntaxError::Duplicate { path, name } => QueryError::document(
            DocumentCode::DuplicateMember,
            path,
            Some(Detail::text("members with different names")),
            Some(Detail::Text(name.as_str().into())),
            format!("the member {name} is repeated"),
        )
        .into(),
    }
}

/// The syntax phase: the size budget, then the JSON tree.
pub(crate) fn parse(text: &[u8], budgets: &DocumentBudgets) -> Result<Node, Error> {
    if text.len() as u64 > budgets.document_bytes {
        return Err(QueryError::document(
            DocumentCode::TooLarge,
            "",
            Some(Detail::text(format!(
                "at most {} bytes",
                budgets.document_bytes
            ))),
            Some(Detail::text(format!("{} bytes", text.len()))),
            format!(
                "the document has {} bytes, more than its budget of {}",
                text.len(),
                budgets.document_bytes
            ),
        )
        .into());
    }
    json::parse(text).map_err(syntax_error)
}

fn text(t: &str) -> Option<Detail> {
    Some(Detail::Text(t.into()))
}

/// The `expected` of an `unknown_op`: `names` as "a, b or c", without `nearest` when the version does not have it
/// (VQ14), so that one list says which operations each version has.
fn operations(names: &[&str], nearest: bool) -> String {
    let names: Vec<&str> = (names.iter().copied())
        .filter(|n| nearest || *n != "nearest")
        .collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// The nodes of a query (CU2, VQ5), in the order `unknown_op` names them.
const NODES: &[&str] = &[
    "scan",
    "filter",
    "aggregate",
    "sort",
    "limit",
    "nearest",
    "project",
];

/// The first `sort`, `limit` or `aggregate` of a query's chain, with where it is, for the `invalid_chain` of a
/// `nearest` in the same chain (VQ5).
struct OrderingNode<'n> {
    order: u32,
    path: String,
    op: &'n str,
}

/// What a vector descriptor must be (VQ2): the `expected` of its `invalid_type`.
const VECTOR_TYPE: &str = "un vector de f32, f16, i8 o bit, de 1 a 4096 dimensiones (múltiplo de 8 en bit), fuera de una lista";

/// The largest dimension of a vector (N4).
const MAX_DIM: u64 = 4096;

/// The members of an object, by name.
struct Members<'n> {
    path: String,
    /// The object's place in the reading order.
    order: u32,
    members: &'n [(String, Node)],
}

impl<'n> Members<'n> {
    fn get(&self, name: &str) -> Option<&'n Node> {
        self.members.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{}", self.path, json::escape(name))
    }
}

impl<'b> Reader<'b> {
    pub(crate) fn new(budgets: &'b DocumentBudgets) -> Reader<'b> {
        Reader {
            first: None,
            budgets,
            nodes: 0,
            too_many: false,
            declared: (Kind::Query, version::reader(Kind::Query)),
            holder: None,
            in_where: false,
        }
    }

    /// Notes a failure at `order`; the first in reading order wins.
    fn fail(&mut self, order: u32, error: QueryError) {
        if self.first.as_ref().is_none_or(|f| order < f.order) {
            self.first = Some(Fault { order, error });
        }
    }

    fn fault(
        &mut self,
        order: u32,
        code: DocumentCode,
        path: &str,
        expected: Option<Detail>,
        found: Option<Detail>,
        message: impl Into<Box<str>>,
    ) {
        self.fail(
            order,
            QueryError::document(code, path, expected, found, message),
        );
    }

    /// The first failure, if any.
    pub(crate) fn result<T>(self, value: Option<T>) -> Result<T, Error> {
        match self.first {
            Some(fault) => Err(fault.error.into()),
            None => Ok(value.expect("a value when nothing failed")),
        }
    }

    fn wrong_kind(&mut self, node: &Node, path: &str, expected: &str) {
        self.fault(
            node.order,
            DocumentCode::WrongKind,
            path,
            text(expected),
            text(node.value.kind()),
            format!("expected {expected} at {path}, found {}", node.value.kind()),
        );
    }

    /// `node` as an object with exactly `allowed` members, of which `required` must be there.
    fn object<'n>(
        &mut self,
        node: &'n Node,
        path: &str,
        allowed: &[&str],
        required: &[&str],
    ) -> Option<Members<'n>> {
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, path, "an object");
            return None;
        };
        let object = Members {
            path: path.to_owned(),
            order: node.order,
            members,
        };
        for (name, value) in members {
            if !allowed.contains(&name.as_str()) {
                let at = object.at(name);
                self.fault(
                    value.order,
                    DocumentCode::UnknownMember,
                    &at,
                    text(&format!("one of {}", allowed.join(", "))),
                    Some(Detail::Text(name.as_str().into())),
                    format!("unknown member {name} at {path}"),
                );
            }
        }
        for name in required {
            if object.get(name).is_none() {
                // A missing member is noted where its object ends: after everything inside it.
                let end = members.last().map_or(node.order, |(_, v)| last_order(v));
                self.fault(
                    end,
                    DocumentCode::MissingMember,
                    path,
                    text(name),
                    text(&format!("no member {name}")),
                    format!("the member {name} is missing at {path}"),
                );
            }
        }
        Some(object)
    }

    fn string<'n>(&mut self, node: &'n Node, path: &str) -> Option<&'n str> {
        match &node.value {
            Json::String(s) => Some(s),
            _ => {
                self.wrong_kind(node, path, "a string");
                None
            }
        }
    }

    fn array<'n>(&mut self, node: &'n Node, path: &str) -> Option<&'n [Node]> {
        match &node.value {
            Json::Array(items) => Some(items),
            _ => {
                self.wrong_kind(node, path, "an array");
                None
            }
        }
    }

    /// A non-empty array, else `invalid_arity`.
    fn list<'n>(&mut self, node: &'n Node, path: &str, what: &str) -> Option<&'n [Node]> {
        let items = self.array(node, path)?;
        if items.is_empty() {
            self.fault(
                node.order,
                DocumentCode::InvalidArity,
                path,
                text(&format!("at least one {what}")),
                text("an empty array"),
                format!("{path} has no {what}"),
            );
        }
        Some(items)
    }

    fn count_node(&mut self, node: &Node) {
        self.nodes += 1;
        if self.nodes > self.budgets.nodes && !self.too_many {
            self.too_many = true;
            self.fault(
                node.order,
                DocumentCode::TooManyNodes,
                "",
                text(&format!(
                    "at most {} nodes and expressions",
                    self.budgets.nodes
                )),
                text(&format!("more than {}", self.budgets.nodes)),
                format!(
                    "the document has more than {} nodes and expressions",
                    self.budgets.nodes
                ),
            );
        }
    }

    fn depth(&mut self, node: &Node, path: &str, depth: u64) -> bool {
        if depth > self.budgets.depth {
            self.fault(
                node.order,
                DocumentCode::TooDeep,
                path,
                text(&format!(
                    "at most {} levels of nodes and expressions",
                    self.budgets.depth
                )),
                text("depth"),
                format!(
                    "{path} is deeper than the depth budget of {}",
                    self.budgets.depth
                ),
            );
            return false;
        }
        true
    }
}

/// The last place in the reading order inside `node`.
fn last_order(node: &Node) -> u32 {
    match &node.value {
        Json::Array(items) => items.last().map_or(node.order, last_order),
        Json::Object(members) => members.last().map_or(node.order, |(_, v)| last_order(v)),
        _ => node.order,
    }
}

/// What the structure phase reads of a query or a plan before its parameters and its `refs` are known.
#[derive(Default)]
struct Refs {
    params: Vec<ParamRef>,
    columns: Vec<ColumnRef>,
    /// A plan's names of tables and of indexes.
    tables: Vec<NameRef>,
    indexes: Vec<NameRef>,
    /// The names of the `cols` of a plan's scans and lookups.
    read: Vec<ColumnRef>,
    /// The entries of a plan's `ranges` so far, and the place of the first past the budget.
    ranges: u64,
    over_ranges: Option<u32>,
}

impl Reader<'_> {
    /// Checks the members of a document's top object.
    pub(crate) fn top_object(&mut self, node: &Node, allowed: &[&str], required: &[&str]) {
        self.object(node, "", allowed, required);
    }

    /// The `krummi` member of the top object `node`: its version, when it is of the kind `accepted` and the reader
    /// knows it.
    pub(crate) fn kind_of(&mut self, node: &Node, accepted: Kind) -> Option<Version> {
        let Json::Object(members) = &node.value else {
            return None;
        };
        let top = Members {
            path: String::new(),
            order: node.order,
            members,
        };
        self.kind(&top, accepted)
    }

    pub(crate) fn wrong_kind_at(&mut self, node: &Node, path: &str, expected: &str) {
        self.wrong_kind(node, path, expected);
    }

    /// The members of an execution's `limits`: an object of the budgets of an execution, by name.
    pub(crate) fn limits_structure(&mut self, node: &Node) {
        let names: Vec<&str> = krummi::query::EXECUTION_BUDGETS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        self.object(node, "/limits", &names, &[]);
    }

    /// `args` of another length than `params`.
    pub(crate) fn invalid_args(&mut self, node: &Node, found: usize, expected: usize) {
        self.fault(
            node.order,
            DocumentCode::InvalidArgs,
            "/args",
            text(&format!("{expected} values, one per declaration")),
            text(&format!("{found} values")),
            format!("args has {found} values for {expected} parameters"),
        );
    }

    /// The `krummi` member of a document: its kind, accepted here, and a version the reader knows, which it gives. The
    /// constructs the rest of the document may have are those of that version, or of the reader's when it has none.
    /// A version later than its holder's release holds fails as a reader of that release would (TJ19).
    fn kind(&mut self, top: &Members<'_>, accepted: Kind) -> Option<Version> {
        self.declared = (accepted, version::reader(accepted));
        let node = top.get("krummi")?;
        let path = top.at("krummi");
        let t = self.string(node, &path)?;
        match version::check(t, accepted) {
            Ok(version) => {
                self.declared = (accepted, version);
                let most = (self.holder).and_then(|(outer, v)| version::holds(outer, v, accepted));
                if let Some(most) = most.filter(|most| version > *most) {
                    let (outer, _) = self.holder.expect("a holder");
                    self.fault(
                        node.order,
                        DocumentCode::UnsupportedVersion,
                        &path,
                        text(&format!("{} at most", version::text(accepted, most))),
                        Some(Detail::Text(t.into())),
                        format!("this {} document cannot hold a {t} document", outer.name()),
                    );
                    return None;
                }
                Some(version)
            }
            Err(why) => {
                self.fault(
                    node.order,
                    DocumentCode::UnsupportedVersion,
                    &path,
                    text(&version::expected(accepted)),
                    Some(Detail::Text(t.into())),
                    format!("unsupported document kind or version {t}: {why}"),
                );
                None
            }
        }
    }

    /// Reads a document with `f` as one that the document of `holder` holds.
    pub(crate) fn held<T>(
        &mut self,
        holder: Option<(Kind, Version)>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = std::mem::replace(&mut self.holder, holder);
        let read = f(self);
        self.holder = outer;
        read
    }

    /// The operations the document being read may have, as `unknown_op` names them.
    fn operations(&self) -> String {
        let (kind, version) = self.declared;
        let known: Vec<&str> = (OPERATIONS.iter().copied())
            .filter(|op| version::has(kind, version, op))
            .collect();
        let (last, rest) = known.split_last().expect("operations");
        format!("{} or {last}", rest.join(", "))
    }

    /// A construct that a version of the reader removed (CU23's hook).
    fn removed(&mut self, node: &Node, path: &str, construct: &str) {
        if let Some(version) = version::removed(construct) {
            self.fault(
                node.order,
                DocumentCode::RemovedConstruct,
                path,
                text("a construct of the reader's version"),
                text(&format!("{construct} (removed in {version})")),
                format!("{construct} was removed in {version}"),
            );
        }
    }

    /// Reads a `query/1` document's object at `path` (`""` or `/statement`).
    pub(crate) fn query(&mut self, node: &Node, path: &str) -> Option<Query> {
        let top = self.object(
            node,
            path,
            &["krummi", "table", "bind", "params", "root"],
            &["krummi", "table", "params", "root"],
        )?;
        let kind_ok = self.kind(&top, Kind::Query).is_some();
        let table = top
            .get("table")
            .and_then(|n| self.table_name(n, &top.at("table")));
        let params = top
            .get("params")
            .and_then(|n| self.params(n, &top.at("params")));
        let mut refs = Refs::default();
        let chain = top
            .get("root")
            .and_then(|n| self.chain(n, &top.at("root"), &mut refs));
        let bind = top.get("bind").and_then(|n| self.bind(n, &top.at("bind")));
        let params = params?;
        // A chain that failed did not collect all its references: its failure is the document's.
        chain.as_ref()?;
        self.param_uses(&params, &refs, "query");
        if let (Some(bind), Some(chain_cols)) = (&bind, Some(&refs.columns)) {
            let mut used: Vec<&str> = chain_cols.iter().map(|c| c.name.as_str()).collect();
            used.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            used.dedup();
            let pinned: Vec<&str> = bind.columns.iter().map(|(n, _)| n.as_str()).collect();
            // Rows without `project` use every column of the table, which only the catalog knows: the structure phase
            // requires the columns the document names, and binding checks the identity of every pinned one (CS5).
            let every = chain
                .as_ref()
                .is_some_and(|c| matches!(c.output, Output::Rows { project: None, .. }));
            let fits = if every {
                used.iter().all(|u| pinned.contains(u))
            } else {
                used == pinned
            };
            if !fits {
                self.fault(
                    bind.at.order,
                    DocumentCode::InvalidBind,
                    &format!("{}/columns", bind.at.path),
                    text(&format!("exactly the columns {}", used.join(", "))),
                    text(&pinned.join(", ")),
                    "bind does not have exactly the columns the query uses",
                );
            }
        }
        if !kind_ok {
            return None;
        }
        Some(Query {
            table: table?,
            bind,
            params,
            chain: chain?,
        })
    }

    /// The references to parameters and the declarations, now that both are known: a reference to one that is not
    /// declared, and a declared one that the document of kind `what` does not use.
    fn param_uses(&mut self, params: &[Param], refs: &Refs, what: &str) {
        let mut used = vec![false; params.len()];
        for r in &refs.params {
            match used.get_mut(r.index) {
                Some(u) => *u = true,
                None => self.fault(
                    r.at.order,
                    DocumentCode::InvalidParamRef,
                    &r.at.path,
                    text(&format!("a parameter below {}", params.len())),
                    text(&r.index.to_string()),
                    format!("parameter {} is not declared", r.index),
                ),
            }
        }
        for (i, p) in params.iter().enumerate() {
            if !used[i] {
                self.fault(
                    p.at.order,
                    DocumentCode::UnusedParam,
                    &p.at.path,
                    text(&format!("a parameter that the {what} uses")),
                    text(&format!("parameter {i}")),
                    format!("parameter {i} is declared and not used"),
                );
            }
        }
    }

    /// A table's name: 1 to 1,024 bytes, else `invalid_name`.
    fn table_name(&mut self, node: &Node, path: &str) -> Option<String> {
        let t = self.string(node, path)?;
        if t.is_empty() || t.len() > MAX_NAME {
            self.fault(
                node.order,
                DocumentCode::InvalidName,
                path,
                text("a table name of 1 to 1,024 bytes"),
                Some(Detail::Text(t.into())),
                "the table name is empty or longer than 1,024 bytes",
            );
        }
        Some(t.to_owned())
    }

    fn params(&mut self, node: &Node, path: &str) -> Option<Vec<Param>> {
        let items = self.array(node, path)?;
        if items.len() as u64 > self.budgets.params {
            let over = &items[self.budgets.params as usize];
            self.fault(
                over.order,
                DocumentCode::TooManyParams,
                path,
                text(&format!("at most {} parameters", self.budgets.params)),
                text(&format!("{} parameters", items.len())),
                format!(
                    "the document declares {} parameters, more than its budget of {}",
                    items.len(),
                    self.budgets.params
                ),
            );
        }
        let mut out = Vec::with_capacity(items.len());
        let mut names: Vec<String> = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}/{i}");
            let decl = self.declaration(item, &at, true);
            let name = match &item.value {
                Json::Object(m) => m.iter().find(|(n, _)| n == "name").map(|(_, v)| v),
                _ => None,
            };
            let name = name.and_then(|n| {
                let name_at = format!("{at}/name");
                let s = self.string(n, &name_at)?;
                if names.iter().any(|x| x == s) {
                    self.fault(
                        n.order,
                        DocumentCode::DuplicateName,
                        &name_at,
                        text("a name no other parameter has"),
                        Some(Detail::Text(s.into())),
                        format!("the parameter name {s} is repeated"),
                    );
                }
                names.push(s.to_owned());
                Some(s.to_owned())
            });
            match decl {
                Some(ty) => out.push(Param {
                    ty,
                    name,
                    at: Place::new(at, item.order),
                }),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// A type descriptor; `name` allows the `name` member of a declaration.
    fn declaration(&mut self, node: &Node, path: &str, named: bool) -> Option<ParamType> {
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, path, "a type descriptor");
            return None;
        };
        let ty_name = members.iter().find(|(n, _)| n == "type").map(|(_, v)| v);
        let ty_name = match ty_name {
            Some(n) => self.string(n, &format!("{path}/type"))?,
            None => {
                self.object(node, path, &["type"], &["type"]);
                return None;
            }
        };
        let with = |extra: &[&'static str]| {
            let mut allowed = vec!["type"];
            allowed.extend_from_slice(extra);
            if named {
                allowed.push("name");
            }
            allowed
        };
        // `json` parameters are of the versions that have them (TJ10, TJ19).
        let (kind, version) = self.declared;
        let json = version::has(kind, version, "json");
        let vectors = version::has(kind, version, "vector");
        let invalid = |this: &mut Self, why: &str| {
            let expected = if vectors {
                "a type of a parameter: those of the columns, or a list of those but vectors"
            } else if json {
                "a type of a parameter: those of the columns but vectors, or a list of them"
            } else {
                "a type of a parameter: those of the columns but vectors and JSON, or a list of them"
            };
            this.fault(
                node.order,
                DocumentCode::InvalidType,
                path,
                text(expected),
                text(why),
                format!("invalid type descriptor at {path}: {why}"),
            );
            None
        };
        match ty_name {
            "decimal" => {
                let o = self.object(
                    node,
                    path,
                    &with(&["precision", "scale"]),
                    &["precision", "scale"],
                )?;
                let p = self.integer(o.get("precision")?, &o.at("precision"))?;
                let s = self.integer(o.get("scale")?, &o.at("scale"))?;
                if !(1..=38).contains(&p) || s > p {
                    return invalid(self, &format!("decimal({p}, {s})"));
                }
                Some(ParamType::Scalar(ScalarType::Decimal {
                    precision: p as u8,
                    scale: s as u8,
                }))
            }
            "list" if named => {
                let o = self.object(node, path, &with(&["element"]), &["element"])?;
                let element_at = o.at("element");
                let element = o.get("element")?;
                let element_type = |name: &str| match &element.value {
                    Json::Object(m) => m
                        .iter()
                        .any(|(n, v)| n == "type" && v.value == Json::String(name.into())),
                    _ => false,
                };
                if element_type("list") {
                    return invalid(self, "a list of lists");
                }
                // A list of vectors, at the list's descriptor (VQ2).
                if vectors && element_type("vector") {
                    return self.invalid_vector(node, path);
                }
                match self.declaration(element, &element_at, false)? {
                    ParamType::Scalar(ty) => Some(ParamType::List(ty)),
                    ParamType::List(_) => invalid(self, "a list of lists"),
                    // The check above finds a list of vectors first; this is the same rule (VQ2).
                    ParamType::Vector(_) => self.invalid_vector(node, path),
                }
            }
            "vector" if vectors => {
                let o = self.object(node, path, &with(&["element", "dim"]), &["element", "dim"])?;
                let element = match &o.get("element")?.value {
                    Json::String(name) => VectorElement::from_name(name),
                    _ => None,
                };
                let dim = match &o.get("dim")?.value {
                    Json::Number(t) if t.bytes().all(|b| b.is_ascii_digit()) => t.parse().ok(),
                    _ => None,
                };
                match (element, dim) {
                    (Some(element), Some(dim @ 1..=MAX_DIM))
                        if element != VectorElement::Bit || dim % 8 == 0 =>
                    {
                        Some(ParamType::vector(element, dim as u16))
                    }
                    _ => self.invalid_vector(node, path),
                }
            }
            name => {
                let simple = ScalarType::simple(name).filter(|t| json || *t != ScalarType::Json);
                let Some(ty) = simple else {
                    let why = match name {
                        "vector" | "json" => format!("{name} parameters do not exist"),
                        "list" => "a list of lists".to_owned(),
                        other => format!("unknown type {other}"),
                    };
                    return invalid(self, &why);
                };
                self.object(node, path, &with(&[]), &[])?;
                Some(ParamType::Scalar(ty))
            }
        }
    }

    /// An `invalid_type` at the vector descriptor `node`, or at a list of vectors (VQ2): `found` is the descriptor.
    fn invalid_vector<T>(&mut self, node: &Node, path: &str) -> Option<T> {
        let found = crate::json_text(node);
        self.fault(
            node.order,
            DocumentCode::InvalidType,
            path,
            text(VECTOR_TYPE),
            Some(Detail::Json(found.as_str().into())),
            format!("invalid vector descriptor at {path}: {found}"),
        );
        None
    }

    fn integer(&mut self, node: &Node, path: &str) -> Option<u64> {
        match &node.value {
            Json::Number(t) if !t.contains(['.', 'e', 'E', '-']) => match t.parse() {
                Ok(v) => Some(v),
                Err(_) => {
                    self.wrong_kind(node, path, "a small non-negative integer");
                    None
                }
            },
            _ => {
                self.wrong_kind(node, path, "a non-negative integer");
                None
            }
        }
    }

    fn param_ref(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<ParamRef> {
        let o = self.object(node, path, &["param"], &["param"])?;
        let index = self.integer(o.get("param")?, &o.at("param"))?;
        let r = ParamRef {
            index: usize::try_from(index).unwrap_or(usize::MAX),
            at: Place::new(path, node.order),
        };
        refs.params.push(r.clone());
        Some(r)
    }

    fn column(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<ColumnRef> {
        let name = self.string(node, path)?;
        let col = ColumnRef {
            name: name.to_owned(),
            at: Place::new(path, node.order),
        };
        refs.columns.push(col.clone());
        Some(col)
    }

    /// The operand of `o`: its `col`, and its `path` and `read` when it has them (TJ5, TJ6); or, where
    /// `min_elem_steps` is `Some` (inside a quantifier's `where`, with the least number of steps an `elem` may have
    /// there), its `elem` and `read` (TJ11). Where it is `None`, an `elem` is an unknown member, which `o`'s check of
    /// its members notes.
    fn operand(
        &mut self,
        o: &Members<'_>,
        refs: &mut Refs,
        min_elem_steps: Option<usize>,
    ) -> Option<Operand> {
        let read = o.get("read").map(|r| self.read(r, &o.at("read")));
        if let (Some(min_elem), Some(elem)) = (min_elem_steps, o.get("elem")) {
            let operand = self.element(o, elem, min_elem);
            // A distance of an element fails its type check (VQ3).
            let distance = self.distance(o, refs);
            return Some(Operand {
                read: read.map_or(Some(None), |r| r.map(Some))?,
                distance: distance?,
                ..operand?
            });
        }
        let col = o
            .get("col")
            .and_then(|c| self.column(c, &o.at("col"), refs));
        let path = o.get("path").map(|p| self.path(p, &o.at("path"), 1));
        let distance = self.distance(o, refs);
        Some(Operand {
            col: col?,
            path: path.map_or(Some(None), |p| p.map(Some))?,
            read: read.map_or(Some(None), |r| r.map(Some))?,
            elem: false,
            distance: distance?,
        })
    }

    /// The `distance` of the operand `o`, if it has one (VQ3): its `metric`, one of `l2`, `dot`, `cosine` and
    /// `hamming`, else `invalid_option`, and its `to`, a reference to a parameter. Its holder is `o`. `None` when it
    /// failed.
    fn distance(&mut self, o: &Members<'_>, refs: &mut Refs) -> Option<Option<Distance>> {
        let Some(node) = o.get("distance") else {
            return Some(None);
        };
        let d = self.object(
            node,
            &o.at("distance"),
            &["metric", "to"],
            &["metric", "to"],
        )?;
        let metric = d.get("metric").and_then(|m| {
            let at = d.at("metric");
            let name = self.string(m, &at)?;
            let Some(metric) = VectorMetric::from_name(name) else {
                self.fault(
                    m.order,
                    DocumentCode::InvalidOption,
                    &at,
                    text("l2, dot, cosine o hamming"),
                    Some(Detail::Text(name.into())),
                    format!("unknown metric {name}"),
                );
                return None;
            };
            Some((metric, Place::new(at, m.order)))
        });
        let to = (d.get("to")).and_then(|t| self.param_ref(t, &d.at("to"), refs));
        let ((metric, metric_at), to) = (metric?, to?);
        Some(Some(Distance {
            metric,
            to,
            metric_at,
            holder: Place::new(o.path.clone(), o.order),
            key: false,
        }))
    }

    /// The element operand of `o`, whose `elem` is `node`, without its read: only inside a quantifier's `where`, and
    /// without `col` and `path`, else `misplaced_elem` (TJ11, TJ18).
    fn element(&mut self, o: &Members<'_>, node: &Node, min: usize) -> Option<Operand> {
        let at = o.at("elem");
        let mut placed = true;
        if !self.in_where {
            self.misplaced(node.order, &at, "col", "elem");
            placed = false;
        }
        for member in ["col", "path"] {
            if let Some(next) = o.get(member) {
                self.misplaced(next.order, &o.at(member), "elem", member);
                placed = false;
            }
        }
        let steps = self.path(node, &at, min)?;
        placed.then(|| Operand {
            col: ColumnRef {
                name: String::new(),
                at: Place::new(at, node.order),
            },
            path: Some(steps),
            read: None,
            elem: true,
            distance: None,
        })
    }

    /// A `misplaced_elem` at `path`: the member `expected` belongs there, not `found` (TJ18).
    fn misplaced(&mut self, order: u32, path: &str, expected: &str, found: &str) {
        self.fault(
            order,
            DocumentCode::MisplacedElem,
            path,
            text(expected),
            text(found),
            format!("{found} is misplaced at {path}, where {expected} goes"),
        );
    }

    /// A `path` or an `elem`: a list of `min` to 128 steps, each a name or a position from 0 to 4294967295 (TJ5,
    /// TJ11).
    fn path(&mut self, node: &Node, path: &str, min: usize) -> Option<Vec<JsonStep>> {
        let items = self.array(node, path)?;
        if items.len() < min || items.len() > MAX_PATH_STEPS {
            self.fault(
                node.order,
                DocumentCode::InvalidPath,
                path,
                text(&format!("{min} to {MAX_PATH_STEPS} steps")),
                text(&format!("{} steps", items.len())),
                format!("the path at {path} has {} steps", items.len()),
            );
        }
        let mut steps = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let step = match &item.value {
                Json::String(name) => Some(JsonStep::Name(name.clone())),
                Json::Number(t) if t.bytes().all(|b| b.is_ascii_digit()) => {
                    t.parse().ok().map(JsonStep::Position)
                }
                _ => None,
            };
            match step {
                Some(step) => steps.push(step),
                None => {
                    let found = crate::json_text(item);
                    self.fault(
                        item.order,
                        DocumentCode::InvalidPath,
                        &format!("{path}/{i}"),
                        text("a name or a position from 0 to 4294967295"),
                        Some(Detail::Text(found.as_str().into())),
                        format!(
                            "the step {found} of the path at {path} is not a name or a position"
                        ),
                    );
                }
            }
        }
        (steps.len() == items.len()).then_some(steps)
    }

    /// A `read`: the descriptor of a type of TJ6, with the collation of a text, `binary` when it has none.
    fn read(&mut self, node: &Node, path: &str) -> Option<JsonRead> {
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, path, "a type descriptor");
            return None;
        };
        let ty = members.iter().find(|(n, _)| n == "type").map(|(_, v)| v);
        let ty = match ty {
            Some(t) => self.string(t, &format!("{path}/type"))?,
            None => {
                self.object(node, path, &["type"], &["type"]);
                return None;
            }
        };
        let invalid = |this: &mut Self, why: &str| {
            this.fault(
                node.order,
                DocumentCode::InvalidType,
                path,
                text("a type of a read: string, bool, i64, u64, f64, decimal, date or timestamp"),
                text(why),
                format!("invalid read at {path}: {why}"),
            );
            None
        };
        match ty {
            "string" => {
                let o = self.object(node, path, &["type", "collation"], &["type"])?;
                let Some(c) = o.get("collation") else {
                    return Some(JsonRead::String(Collation::Binary));
                };
                let c_at = o.at("collation");
                let collation = match self.string(c, &c_at)? {
                    "binary" => Collation::Binary,
                    "ci" => Collation::Ci,
                    "ci_ai" => Collation::CiAi,
                    other => {
                        self.fault(
                            c.order,
                            DocumentCode::InvalidOption,
                            &c_at,
                            text("binary, ci or ci_ai"),
                            Some(Detail::Text(other.into())),
                            format!("unknown collation {other}"),
                        );
                        return None;
                    }
                };
                Some(JsonRead::String(collation))
            }
            "decimal" => {
                let o = self.object(
                    node,
                    path,
                    &["type", "precision", "scale"],
                    &["type", "precision", "scale"],
                )?;
                let p = self.integer(o.get("precision")?, &o.at("precision"))?;
                let s = self.integer(o.get("scale")?, &o.at("scale"))?;
                if !(1..=38).contains(&p) || s > p {
                    return invalid(self, &format!("decimal({p}, {s})"));
                }
                Some(JsonRead::Decimal {
                    precision: p as u8,
                    scale: s as u8,
                })
            }
            name => {
                let read = match name {
                    "bool" => JsonRead::Bool,
                    "i64" => JsonRead::I64,
                    "u64" => JsonRead::U64,
                    "f64" => JsonRead::F64,
                    "date" => JsonRead::Date,
                    "timestamp" => JsonRead::Timestamp,
                    other => return invalid(self, &format!("{other} is not a type of a read")),
                };
                self.object(node, path, &["type"], &["type"])?;
                Some(read)
            }
        }
    }

    fn bind(&mut self, node: &Node, path: &str) -> Option<Bind> {
        let o = self.object(node, path, &["table", "columns"], &["table", "columns"])?;
        let table = self.identity(o.get("table")?, &o.at("table"));
        let columns_node = o.get("columns")?;
        let columns_at = o.at("columns");
        let Json::Object(members) = &columns_node.value else {
            self.wrong_kind(columns_node, &columns_at, "an object");
            return None;
        };
        let mut columns = Vec::new();
        for (name, value) in members {
            if let Some(id) = self.identity(value, &format!("{columns_at}/{}", json::escape(name)))
            {
                columns.push((name.clone(), id));
            }
        }
        columns.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        Some(Bind {
            table: table?,
            columns,
            at: Place::new(path, node.order),
        })
    }

    fn identity(&mut self, node: &Node, path: &str) -> Option<u64> {
        let s = self.string(node, path)?;
        let ok = s.len() == 16
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !ok {
            self.fault(
                node.order,
                DocumentCode::InvalidBind,
                path,
                text("16 lowercase hexadecimal digits"),
                Some(Detail::Text(s.into())),
                format!("{s} is not an identity of 16 lowercase hexadecimal digits"),
            );
            return None;
        }
        u64::from_str_radix(s, 16).ok()
    }

    /// The chain of nodes from the root (CU2): `invalid_chain` at the first node, from the root, out of its place.
    fn chain(&mut self, root: &Node, path: &str, refs: &mut Refs) -> Option<Chain> {
        // The ranks of CU2 from the top: project 5, limit 4, nearest 4, sort 3, aggregate 3, filter 2, scan 1.
        let mut rank = u8::MAX;
        let mut aggregate_seen = false;
        let (mut filter, mut sort, mut limit, mut project, mut aggregates, mut nearest) =
            (None, None, None, None, None, None);
        let has_nearest = version::has(self.declared.0, self.declared.1, "nearest");
        // The first `sort`, `limit` or `aggregate` read, and whether a `nearest` was (VQ5).
        let mut ordering: Option<OrderingNode<'_>> = None;
        let mut nearest_seen = false;
        let mut node = root;
        let mut at = path.to_owned();
        let mut depth = 1u64;
        let mut ok = true;
        loop {
            self.count_node(node);
            if !self.depth(node, &at, depth) {
                return None;
            }
            let Json::Object(members) = &node.value else {
                self.wrong_kind(node, &at, "a node");
                return None;
            };
            let Some(op_node) = members.iter().find(|(n, _)| n == "op").map(|(_, v)| v) else {
                self.object(node, &at, &["op"], &["op"]);
                return None;
            };
            let op_at = format!("{at}/op");
            let op = self.string(op_node, &op_at)?;
            let (this_rank, allowed, required): (u8, &[&str], &[&str]) = match op {
                "scan" => (1, &["op"], &["op"]),
                "filter" => (
                    2,
                    &["op", "predicate", "input"],
                    &["op", "predicate", "input"],
                ),
                "aggregate" => (
                    3,
                    &["op", "aggregates", "input"],
                    &["op", "aggregates", "input"],
                ),
                "sort" => (3, &["op", "keys", "input"], &["op", "keys", "input"]),
                "limit" => (4, &["op", "count", "offset", "input"], &["op", "input"]),
                "project" => (5, &["op", "columns", "input"], &["op", "columns", "input"]),
                "nearest" if has_nearest => (
                    4,
                    &["op", "col", "distance", "k", "approximate", "input"],
                    &["op", "col", "distance", "k", "input"],
                ),
                other => {
                    self.fault(
                        op_node.order,
                        DocumentCode::UnknownOp,
                        &op_at,
                        text(&operations(NODES, has_nearest)),
                        Some(Detail::Text(other.into())),
                        format!("unknown operation {other}"),
                    );
                    return None;
                }
            };
            self.removed(op_node, &op_at, op);
            // A `nearest` with a `sort`, a `limit` or an `aggregate` in the same chain: at the first of those (VQ5).
            let orders = matches!(op, "sort" | "limit" | "aggregate");
            let conflict = match (op, &ordering) {
                ("nearest", Some(first)) => Some(OrderingNode {
                    path: first.path.clone(),
                    ..*first
                }),
                _ if orders && nearest_seen => Some(OrderingNode {
                    order: node.order,
                    path: at.clone(),
                    op,
                }),
                _ => None,
            };
            if let Some(conflict) = conflict {
                self.fault(
                    conflict.order,
                    DocumentCode::InvalidChain,
                    &conflict.path,
                    text("nearest sin sort, limit ni aggregate"),
                    Some(Detail::Text(conflict.op.into())),
                    format!(
                        "the node {} at {} is in a chain with a nearest",
                        conflict.op, conflict.path
                    ),
                );
                return None;
            }
            if orders && ordering.is_none() {
                ordering = Some(OrderingNode {
                    order: node.order,
                    path: at.clone(),
                    op,
                });
            }
            nearest_seen |= op == "nearest";
            // Out of place: not below the node above it, a repeated rank, or sort, limit or project with an aggregate.
            let misplaced = this_rank >= rank
                || (aggregate_seen && this_rank >= 3)
                || (op == "aggregate" && rank <= 5 && rank != u8::MAX);
            if misplaced {
                self.fault(
                    node.order,
                    DocumentCode::InvalidChain,
                    &at,
                    text("project, limit, sort or aggregate, filter and scan, in this order, each at most once"),
                    Some(Detail::Text(op.into())),
                    format!("the node {op} at {at} is out of the order of the chain"),
                );
                return None;
            }
            rank = this_rank;
            aggregate_seen |= op == "aggregate";
            let o = self.object(node, &at, allowed, required)?;
            match op {
                "scan" => break,
                "filter" => {
                    let p = o.get("predicate");
                    filter = p.and_then(|p| self.expr(p, &o.at("predicate"), depth + 1, refs));
                    ok &= filter.is_some();
                }
                "aggregate" => {
                    aggregates = o
                        .get("aggregates")
                        .and_then(|a| self.aggregates(a, &o.at("aggregates"), refs));
                    ok &= aggregates.is_some();
                }
                "sort" => {
                    sort = o
                        .get("keys")
                        .and_then(|k| self.keys(k, &o.at("keys"), refs));
                    ok &= sort.is_some();
                }
                "limit" => {
                    limit = self.limit(&o, node, &at, refs);
                    ok &= limit.is_some();
                }
                "nearest" => {
                    nearest = self.nearest(&o, refs).map(Box::new);
                    ok &= nearest.is_some();
                }
                "project" => {
                    project = o
                        .get("columns")
                        .and_then(|c| self.columns(c, &o.at("columns"), refs));
                    ok &= project.is_some();
                }
                _ => unreachable!("a known operation"),
            }
            let input = o.get("input")?;
            at = o.at("input");
            node = input;
            depth += 1;
        }
        if !ok {
            return None;
        }
        let output = match aggregates {
            Some(aggregates) => Output::Aggregate(aggregates),
            None => Output::Rows {
                sort,
                limit,
                project,
                nearest,
            },
        };
        Some(Chain {
            filter: filter.map(|predicate| Filter { predicate }),
            output,
        })
    }

    /// The members of a `nearest` node `o` (VQ5): its operand, a distance, its `k` and its `approximate`, `false` when
    /// it is missing. The holder of its distance is the node (VQ13).
    fn nearest(&mut self, o: &Members<'_>, refs: &mut Refs) -> Option<Nearest> {
        let col = self.operand(o, refs, None);
        let k = o.get("k").and_then(|k| self.param_ref(k, &o.at("k"), refs));
        let approximate = match o.get("approximate") {
            None => Some(false),
            Some(Node {
                value: Json::Bool(b),
                ..
            }) => Some(*b),
            Some(other) => {
                self.wrong_kind(other, &o.at("approximate"), "a boolean");
                None
            }
        };
        Some(Nearest {
            col: col?,
            k: k?,
            approximate: approximate?,
        })
    }

    /// The members of a `limit` node or operator `node` at `at`: `count`, `offset` or both.
    fn limit(&mut self, o: &Members<'_>, node: &Node, at: &str, refs: &mut Refs) -> Option<Limit> {
        let count = o
            .get("count")
            .and_then(|c| self.param_ref(c, &o.at("count"), refs));
        let offset = o
            .get("offset")
            .and_then(|c| self.param_ref(c, &o.at("offset"), refs));
        if o.get("count").is_none() && o.get("offset").is_none() {
            self.fault(
                last_order(node),
                DocumentCode::MissingMember,
                at,
                text("count or offset"),
                text("neither"),
                format!("the limit at {at} has neither count nor offset"),
            );
        }
        let ok = o.get("count").is_none_or(|_| count.is_some())
            && o.get("offset").is_none_or(|_| offset.is_some());
        ok.then_some(Limit { count, offset })
    }

    fn expr(&mut self, node: &Node, path: &str, depth: u64, refs: &mut Refs) -> Option<Expr> {
        self.count_node(node);
        if !self.depth(node, path, depth) {
            return None;
        }
        let Json::Object(members) = &node.value else {
            self.wrong_kind(node, path, "an expression");
            return None;
        };
        let Some(op_node) = members.iter().find(|(n, _)| n == "op").map(|(_, v)| v) else {
            self.object(node, path, &["op"], &["op"]);
            return None;
        };
        let op_at = format!("{path}/op");
        let op = self.string(op_node, &op_at)?;
        let at = Place::new(path, node.order);
        let cmp = CmpOp::from_name(op);
        let (kind, version) = self.declared;
        let text_op = TextOp::from_name(op).filter(|_| version::has(kind, version, op));
        let quantifier = Quantifier::from_name(op).filter(|_| version::has(kind, version, op));
        // The members `path` and `read` of an operand, `elem`, and `exists`, are of the versions that have them (TJ19).
        let extractions = version::has(kind, version, "path");
        let elems = version::has(kind, version, "elem");
        let distances = version::has(kind, version, "distance");
        // An operand with `elem` has no `col` to require, nor a `path` for `exists` (TJ11); one with neither is
        // missing `elem` inside a quantifier's `where` when it is a quantifier, else `col`.
        let element = elems && members.iter().any(|(n, _)| n == "elem");
        let col = match (element, self.in_where && quantifier.is_some()) {
            (true, _) => None,
            (false, true) => Some("elem"),
            (false, false) => Some("col"),
        };
        let leaf = |members: &[&'static str]| -> Vec<&'static str> {
            let mut out = vec!["op", "col"];
            if elems {
                out.push("elem");
            }
            if extractions {
                out.extend(["path", "read"]);
            }
            if distances {
                out.push("distance");
            }
            out.extend_from_slice(members);
            out
        };
        let required = |members: &[&'static str]| -> Vec<&'static str> {
            let mut out = vec!["op"];
            out.extend(col);
            out.extend(members.iter().filter(|m| !(element && **m == "path")));
            out
        };
        let (allowed, required): (Vec<&str>, Vec<&str>) = match op {
            _ if cmp.is_some() || text_op.is_some() => (leaf(&["value"]), required(&["value"])),
            "in" => (leaf(&["values"]), required(&["values"])),
            "is_null" => (leaf(&[]), required(&[])),
            "exists" if version::has(kind, version, "exists") => (leaf(&[]), required(&["path"])),
            _ if quantifier.is_some() => (
                vec!["op", "col", "elem", "path", "where"],
                required(&["where"]),
            ),
            "and" | "or" => (vec!["op", "args"], vec!["op", "args"]),
            "not" => (vec!["op", "arg"], vec!["op", "arg"]),
            other => {
                let operations = self.operations();
                self.fault(
                    op_node.order,
                    DocumentCode::UnknownOp,
                    &op_at,
                    text(&operations),
                    Some(Detail::Text(other.into())),
                    format!("unknown operation {other}"),
                );
                return None;
            }
        };
        self.removed(op_node, &op_at, op);
        let o = self.object(node, path, &allowed, &required)?;
        if let Some(quantifier) = quantifier {
            return self.quantified(quantifier, &o, at, depth, refs);
        }
        Some(match op {
            "and" | "or" => {
                let args_at = o.at("args");
                let args_node = o.get("args")?;
                let items = self.array(args_node, &args_at)?;
                if items.len() < 2 {
                    self.fault(
                        args_node.order,
                        DocumentCode::InvalidArity,
                        &args_at,
                        text("at least two expressions"),
                        text(&format!("{} expressions", items.len())),
                        format!("{op} needs at least two arguments"),
                    );
                }
                let mut args = Vec::with_capacity(items.len());
                let mut ok = true;
                for (i, item) in items.iter().enumerate() {
                    match self.expr(item, &format!("{args_at}/{i}"), depth + 1, refs) {
                        Some(e) => args.push(e),
                        None => ok = false,
                    }
                }
                if !ok {
                    return None;
                }
                if op == "and" {
                    Expr::And { args, at }
                } else {
                    Expr::Or { args, at }
                }
            }
            "not" => {
                let arg = self.expr(o.get("arg")?, &o.at("arg"), depth + 1, refs)?;
                Expr::Not {
                    arg: Box::new(arg),
                    at,
                }
            }
            _ => {
                // An `elem` of an `exists` has at least one step (TJ7).
                let min_elem = usize::from(op == "exists");
                let col = self.operand(&o, refs, elems.then_some(min_elem));
                match op {
                    "is_null" => Expr::IsNull { col: col?, at },
                    "exists" => Expr::Exists { col: col?, at },
                    "in" => {
                        let values = o
                            .get("values")
                            .and_then(|v| self.param_ref(v, &o.at("values"), refs));
                        Expr::In {
                            col: col?,
                            values: values?,
                            at,
                        }
                    }
                    _ => {
                        let value = o
                            .get("value")
                            .and_then(|v| self.param_ref(v, &o.at("value"), refs));
                        let (col, value) = (col?, value?);
                        match text_op {
                            Some(op) => Expr::Text { op, col, value, at },
                            None => Expr::Cmp {
                                op: cmp.expect("a comparison"),
                                col,
                                value,
                                at,
                            },
                        }
                    }
                }
            }
        })
    }

    /// An `any` or an `all` (TJ11): its array, a `col` with an optional `path` or, inside another quantifier's
    /// `where`, an `elem`; and its `where`, inside which element operands go.
    fn quantified(
        &mut self,
        quantifier: Quantifier,
        o: &Members<'_>,
        at: Place,
        depth: u64,
        refs: &mut Refs,
    ) -> Option<Expr> {
        let array = match (self.in_where, o.get("col")) {
            (true, Some(c)) => {
                self.misplaced(c.order, &o.at("col"), "elem", "col");
                None
            }
            _ => self.operand(o, refs, Some(0)),
        };
        let outer = std::mem::replace(&mut self.in_where, true);
        let condition =
            (o.get("where")).and_then(|w| self.expr(w, &o.at("where"), depth + 1, refs));
        self.in_where = outer;
        Some(Expr::Quantified {
            quantifier,
            array: array?,
            condition: Box::new(condition?),
            at,
        })
    }

    /// `members` and the members of an operand that the version being read has: `path` and `read` (TJ13) and
    /// `distance` (VQ3).
    fn operand_members(&self, members: &[&'static str]) -> Vec<&'static str> {
        let (kind, version) = self.declared;
        let mut out = members.to_vec();
        if version::has(kind, version, "path") {
            out.extend(["path", "read"]);
        }
        if version::has(kind, version, "distance") {
            out.push("distance");
        }
        out
    }

    fn keys(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<SortKey>> {
        let items = self.list(node, path, "sort key")?;
        let mut out = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}/{i}");
            let allowed = self.operand_members(&["col", "desc", "nulls"]);
            let Some(o) = self.object(item, &at, &allowed, &["col"]) else {
                ok = false;
                continue;
            };
            let col = self.operand(&o, refs, None);
            let desc = match o.get("desc") {
                None => Some(false),
                Some(Node {
                    value: Json::Bool(b),
                    ..
                }) => Some(*b),
                Some(other) => {
                    self.wrong_kind(other, &o.at("desc"), "a boolean");
                    None
                }
            };
            let nulls = match o.get("nulls") {
                None => Some(Nulls::First),
                Some(n) => match self.string(n, &o.at("nulls")) {
                    Some("first") => Some(Nulls::First),
                    Some("last") => Some(Nulls::Last),
                    Some(other) => {
                        self.fault(
                            n.order,
                            DocumentCode::InvalidOption,
                            &o.at("nulls"),
                            text("first or last"),
                            Some(Detail::Text(other.into())),
                            format!("nulls cannot be {other}"),
                        );
                        None
                    }
                    None => None,
                },
            };
            match (col, desc, nulls) {
                (Some(col), Some(desc), Some(nulls)) => {
                    // Two keys with the same distance are a `duplicate_name` of the type phase (VQ4).
                    if col.distance.is_none() && out.iter().any(|k: &SortKey| k.col.same(&col)) {
                        let (what, key) = if col.is_extraction() {
                            ("an operand", "sort key")
                        } else {
                            ("a column", "sort key column")
                        };
                        let name = &col.col;
                        self.fault(
                            name.at.order,
                            DocumentCode::DuplicateName,
                            &name.at.path,
                            text(&format!("{what} that no other sort key has")),
                            Some(Detail::Text(name.name.as_str().into())),
                            format!("the {key} {} is repeated", name.name),
                        );
                    }
                    out.push(SortKey { col, desc, nulls });
                }
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// The `columns` of a projection (CU9, TJ13): names of columns, and in the versions with extractions also objects
    /// `{"col", "path", "read", "as"}` with `path`, `read` or both, each result column with a name of its own.
    fn columns(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<Projected>> {
        let (kind, version) = self.declared;
        if !version::has(kind, version, "path") {
            let names = self.names(node, path, refs, false, "projected")?;
            return Some(names.into_iter().map(Projected::column).collect());
        }
        let items = self.list(node, path, "column")?;
        let mut out: Vec<Projected> = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}/{i}");
            let projected = match &item.value {
                Json::String(_) => self.column(item, &at, refs).map(Projected::column),
                Json::Object(_) => self.extraction_item(item, &at, refs),
                _ => {
                    self.wrong_kind(item, &at, "a column name or an object");
                    None
                }
            };
            let Some(projected) = projected else {
                ok = false;
                continue;
            };
            let name = projected.name();
            if out.iter().any(|p| p.name() == name) {
                let place = projected
                    .alias
                    .as_ref()
                    .map_or(&projected.col.col.at, |(_, p)| p);
                let (expected, what) = match &projected.alias {
                    Some(_) => (
                        "a name no other result column has",
                        format!("the result column {name} is repeated"),
                    ),
                    None => (
                        "a column not projected before",
                        format!("the column {name} is projected twice"),
                    ),
                };
                self.fault(
                    place.order,
                    DocumentCode::DuplicateName,
                    &place.path,
                    text(expected),
                    Some(Detail::Text(name.into())),
                    what,
                );
            }
            out.push(projected);
        }
        ok.then_some(out)
    }

    /// An object of `columns`: an operand with `path`, `read`, `distance` or more of them, and the name of its result
    /// column, `as`.
    fn extraction_item(&mut self, item: &Node, at: &str, refs: &mut Refs) -> Option<Projected> {
        let allowed = self.operand_members(&["col", "as"]);
        let o = self.object(item, at, &allowed, &["col", "as"])?;
        let computed = ["path", "read", "distance"].map(|m| o.get(m).is_some());
        if !computed.contains(&true) {
            let (expected, found) = match allowed.contains(&"distance") {
                true => ("path, read or distance", "none of them"),
                false => ("path or read", "neither"),
            };
            self.fault(
                last_order(item),
                DocumentCode::MissingMember,
                at,
                text(expected),
                text(found),
                format!("the column at {at} has no {expected}"),
            );
        }
        let col = self.operand(&o, refs, None);
        let alias = (o.get("as")).and_then(|n| self.result_name(n, &o.at("as"), "a result column"));
        let (col, alias) = (col?, alias?);
        col.is_computed().then_some(Projected {
            col,
            alias: Some(alias),
        })
    }

    /// The name `as` of a result column at `path`: 1 to 1,024 bytes, else `invalid_name`.
    fn result_name(&mut self, node: &Node, path: &str, what: &str) -> Option<(String, Place)> {
        let s = self.string(node, path)?;
        if s.is_empty() || s.len() > MAX_NAME {
            self.fault(
                node.order,
                DocumentCode::InvalidName,
                path,
                text("a column name of 1 to 1,024 bytes"),
                Some(Detail::Text(s.into())),
                format!("the name of {what} is empty or longer than 1,024 bytes"),
            );
        }
        Some((s.to_owned(), Place::new(path, node.order)))
    }

    /// A list of distinct column names; `empty` allows none, and `verb` says what a repeated name is
    /// (`projected` in a query's `columns`).
    fn names(
        &mut self,
        node: &Node,
        path: &str,
        refs: &mut Refs,
        empty: bool,
        verb: &str,
    ) -> Option<Vec<ColumnRef>> {
        let items = if empty {
            self.array(node, path)?
        } else {
            self.list(node, path, "column")?
        };
        let mut out: Vec<ColumnRef> = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            match self.column(item, &format!("{path}/{i}"), refs) {
                Some(col) => {
                    if out.iter().any(|c| c.name == col.name) {
                        self.fault(
                            col.at.order,
                            DocumentCode::DuplicateName,
                            &col.at.path,
                            text(&format!("a column not {verb} before")),
                            Some(Detail::Text(col.name.as_str().into())),
                            format!("the column {} is {verb} twice", col.name),
                        );
                    }
                    out.push(col);
                }
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    fn aggregates(&mut self, node: &Node, path: &str, refs: &mut Refs) -> Option<Vec<Aggregate>> {
        let items = self.list(node, path, "aggregate")?;
        let mut out: Vec<Aggregate> = Vec::new();
        let mut ok = true;
        for (i, item) in items.iter().enumerate() {
            let at = format!("{path}/{i}");
            let allowed = self.operand_members(&["fn", "col", "as"]);
            let Some(o) = self.object(item, &at, &allowed, &["fn", "as"]) else {
                ok = false;
                continue;
            };
            let func = o.get("fn").and_then(|f| {
                let f_at = o.at("fn");
                let name = self.string(f, &f_at)?;
                let func = AggregateFn::from_name(name);
                if func.is_none() {
                    self.fault(
                        f.order,
                        DocumentCode::InvalidOption,
                        &f_at,
                        text("count, min, max, sum or avg"),
                        Some(Detail::Text(name.into())),
                        format!("unknown aggregate function {name}"),
                    );
                }
                func
            });
            let col = (o.get("col")).and_then(|_| self.operand(&o, refs, None));
            let extraction = ["path", "read", "distance"]
                .iter()
                .any(|m| o.get(m).is_some());
            if (extraction || func.is_some_and(|f| f != AggregateFn::Count))
                && o.get("col").is_none()
            {
                self.fault(
                    last_order(item),
                    DocumentCode::MissingMember,
                    &at,
                    text("col"),
                    text("no member col"),
                    format!("the aggregate at {at} needs a column"),
                );
            }
            let name_node = o.get("as");
            let name = name_node.and_then(|n| {
                let as_at = o.at("as");
                let (s, place) = self.result_name(n, &as_at, "an aggregate")?;
                if !s.is_empty() && s.len() <= MAX_NAME && out.iter().any(|a| a.name == s) {
                    self.fault(
                        n.order,
                        DocumentCode::DuplicateName,
                        &as_at,
                        text("a name no other aggregate has"),
                        Some(Detail::Text(s.as_str().into())),
                        format!("the aggregate name {s} is repeated"),
                    );
                }
                Some((s, place))
            });
            match (func, name) {
                (Some(func), Some((name, name_at)))
                    if o.get("col").is_none_or(|_| col.is_some()) =>
                {
                    out.push(Aggregate {
                        func,
                        col,
                        name,
                        at: Place::new(at, item.order),
                        name_at,
                    })
                }
                _ => ok = false,
            }
        }
        ok.then_some(out)
    }
}
