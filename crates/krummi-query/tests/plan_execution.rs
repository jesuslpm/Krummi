//! Executing plans (PE3–PE8, PE23 of the plans and explain PRD): AC-PE3 against a reference interpreter written here,
//! the execution cases of AC-PE5, AC-PE6 but for its allocations (in `allocations.rs`), the first case of AC-PE18, the
//! specialized paths of PE4, and the regressions of T1's review.

mod support;

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::Path;

use krummi::query::{ExecutionLimits, PrepareLimits};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, Detail, DocumentCode as C, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema,
    Store, StoreOptions, TableMode,
};
use krummi_query::ExecuteOptions;
use support::documents::{plan_doc, plans_fixture};
use support::{rows, rows_text, s};

// --- The table ---

/// The columns of the table `c`, in schema order.
const COLS: [&str; 5] = ["id", "country", "status", "created", "name"];

/// The row `id` of [`table`].
fn row(id: i64) -> Vec<Value<'static>> {
    let country = match id % 5 {
        0 => Value::Null,
        1 | 2 => s("ES"),
        3 => s("FR"),
        _ => s("DE"),
    };
    let created = if id % 7 == 0 {
        Value::Null
    } else {
        Value::I64((id * 13) % 40)
    };
    let name = if id % 11 == 0 {
        Value::Null
    } else {
        s(&format!("n{:03}", (id * 17) % 97))
    };
    vec![
        Value::I64(id),
        country,
        s(["A", "B", "C"][(id % 3) as usize]),
        created,
        name,
    ]
}

/// The table `c` of [`plans_fixture`], with its two indexes, and the rows 1 to `n` of [`row`]; on disk in `folder`.
fn table(n: i64, folder: Option<&std::path::Path>) -> Store {
    let store = match folder {
        Some(folder) => Store::open(folder, &StoreOptions::default()).unwrap(),
        None => Store::open_temporary(&StoreOptions::default()).unwrap(),
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("country", ColumnType::String),
            Column::new("status", ColumnType::String),
            Column::new("created", ColumnType::I64),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let c = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new(
        "ix_country",
        vec![IndexKey::new("country"), IndexKey::new("status")],
    )
    .with_included(&["created"]);
    write.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    let ix = IndexDefinition::new(
        "ix_created",
        vec![IndexKey::new("created").descending().nulls_last()],
    );
    write.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    for id in 1..=n {
        let values = row(id);
        let named: Vec<(&str, Value<'_>)> = COLS.iter().copied().zip(values).collect();
        write.insert_row(&c, &named).unwrap();
    }
    write.commit().unwrap();
    store
}

// --- Plans and their reference interpreter ---

/// The value of a parameter.
#[derive(Clone, Debug)]
enum L {
    I(Option<i64>),
    S(Option<&'static str>),
    U(Option<u64>),
    Is(Option<Vec<i64>>),
    Ss(Option<Vec<&'static str>>),
}

impl L {
    fn declared(&self) -> &'static str {
        match self {
            L::I(_) => r#"{"type":"i64"}"#,
            L::S(_) => r#"{"type":"string"}"#,
            L::U(_) => r#"{"type":"u64"}"#,
            L::Is(_) => r#"{"type":"list","element":{"type":"i64"}}"#,
            L::Ss(_) => r#"{"type":"list","element":{"type":"string"}}"#,
        }
    }

    fn arg(&self) -> String {
        let list = |items: Vec<String>| format!("[{}]", items.join(","));
        match self {
            L::I(Some(v)) => format!("\"{v}\""),
            L::U(Some(v)) => format!("\"{v}\""),
            L::S(Some(v)) => format!("\"{v}\""),
            L::Is(Some(vs)) => list(vs.iter().map(|v| format!("\"{v}\"")).collect()),
            L::Ss(Some(vs)) => list(vs.iter().map(|v| format!("\"{v}\"")).collect()),
            _ => "null".to_owned(),
        }
    }

    /// Its value, `None` for a null.
    fn value(&self) -> Option<Value<'static>> {
        match self {
            L::I(v) => v.map(Value::I64),
            L::U(v) => v.map(Value::U64),
            L::S(v) => v.map(s),
            _ => unreachable!("a scalar"),
        }
    }

    /// Its values, `None` for a null list.
    fn list(&self) -> Option<Vec<Value<'static>>> {
        match self {
            L::Is(v) => v
                .as_ref()
                .map(|vs| vs.iter().map(|v| Value::I64(*v)).collect()),
            L::Ss(v) => v.as_ref().map(|vs| vs.iter().map(|v| s(v)).collect()),
            _ => unreachable!("a list"),
        }
    }

    fn is_list(&self) -> bool {
        matches!(self, L::Is(_) | L::Ss(_))
    }

    fn count(&self) -> Option<u64> {
        match self {
            L::U(v) => *v,
            _ => unreachable!("a u64"),
        }
    }
}

/// An element of `eq`: what it fixes a key column to.
#[derive(Clone)]
enum Fixed {
    V(L),
    Null,
}

#[derive(Clone, Default)]
struct Rg {
    eq: Vec<Fixed>,
    lower: Vec<(L, bool)>,
    upper: Vec<(L, bool)>,
}

#[derive(Clone)]
enum Pr {
    Cmp(&'static str, &'static str, L),
    In(&'static str, L),
    IsNull(&'static str),
    Not(Box<Pr>),
    And(Vec<Pr>),
    Or(Vec<Pr>),
}

#[derive(Clone, Copy)]
struct Key {
    col: &'static str,
    desc: bool,
    nulls_last: bool,
}

fn key(col: &'static str, desc: bool, nulls_last: bool) -> Key {
    Key {
        col,
        desc,
        nulls_last,
    }
}

#[derive(Clone)]
enum Op {
    Scan {
        index: Option<&'static str>,
        ranges: Vec<Rg>,
        backward: bool,
        cols: Vec<&'static str>,
    },
    Lookup(Vec<&'static str>, Box<Op>),
    Filter(Pr, Box<Op>),
    Project(Vec<&'static str>, Box<Op>),
    Sort(Vec<Key>, Box<Op>),
    Limit(Option<L>, Option<L>, Box<Op>),
    Aggregate(
        Vec<(&'static str, Option<&'static str>, &'static str)>,
        Box<Op>,
    ),
    TopK(Vec<Key>, L, Option<L>, Box<Op>),
    Union(Vec<Op>),
    Intersect(Vec<Op>),
}

fn scan(index: Option<&'static str>, ranges: Vec<Rg>, backward: bool, cols: &[&'static str]) -> Op {
    Op::Scan {
        index,
        ranges,
        backward,
        cols: cols.to_vec(),
    }
}

/// The interval without members: the whole key.
fn all() -> Vec<Rg> {
    vec![Rg::default()]
}

/// What writing a plan collects: its parameters' values and what its `refs` pin.
#[derive(Default)]
struct Doc {
    params: Vec<L>,
    columns: BTreeSet<&'static str>,
    indexes: BTreeSet<&'static str>,
}

impl Doc {
    fn p(&mut self, l: &L) -> String {
        self.params.push(l.clone());
        format!(r#"{{"param":{}}}"#, self.params.len() - 1)
    }

    fn pred(&mut self, p: &Pr) -> String {
        match p {
            Pr::Cmp(op, col, l) => {
                format!(r#"{{"op":"{op}","col":"{col}","value":{}}}"#, self.p(l))
            }
            Pr::In(col, l) => format!(r#"{{"op":"in","col":"{col}","values":{}}}"#, self.p(l)),
            Pr::IsNull(col) => format!(r#"{{"op":"is_null","col":"{col}"}}"#),
            Pr::Not(arg) => format!(r#"{{"op":"not","arg":{}}}"#, self.pred(arg)),
            Pr::And(args) | Pr::Or(args) => {
                let op = if matches!(p, Pr::And(_)) { "and" } else { "or" };
                let args: Vec<String> = args.iter().map(|a| self.pred(a)).collect();
                format!(r#"{{"op":"{op}","args":[{}]}}"#, args.join(","))
            }
        }
    }

    fn keys(keys: &[Key]) -> String {
        let keys: Vec<String> = keys
            .iter()
            .map(|k| {
                let nulls = if k.nulls_last { "last" } else { "first" };
                format!(
                    r#"{{"col":"{}","desc":{},"nulls":"{nulls}"}}"#,
                    k.col, k.desc
                )
            })
            .collect();
        format!("[{}]", keys.join(","))
    }

    fn names(names: &[&str]) -> String {
        let names: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
        format!("[{}]", names.join(","))
    }

    fn op(&mut self, op: &Op) -> String {
        match op {
            Op::Scan {
                index,
                ranges,
                backward,
                cols,
            } => {
                self.columns.extend(cols.iter().copied());
                let source = match index {
                    Some(ix) => {
                        self.indexes.insert(ix);
                        self.columns
                            .extend(index_key(ix).iter().map(|(c, ..)| COLS[*c]));
                        format!(r#""op":"index_scan","index":"{ix}""#)
                    }
                    None => r#""op":"table_scan","table":"c""#.to_owned(),
                };
                let ranges: Vec<String> = ranges
                    .iter()
                    .map(|r| {
                        let mut members = Vec::new();
                        if !r.eq.is_empty() {
                            let eq: Vec<String> = (r.eq.iter())
                                .map(|e| match e {
                                    Fixed::V(l) => self.p(l),
                                    Fixed::Null => r#"{"is_null":true}"#.to_owned(),
                                })
                                .collect();
                            members.push(format!(r#""eq":[{}]"#, eq.join(",")));
                        }
                        for (name, bounds) in [("lower", &r.lower), ("upper", &r.upper)] {
                            if !bounds.is_empty() {
                                let bounds: Vec<String> = (bounds.iter())
                                    .map(|(l, inclusive)| {
                                        format!(
                                            r#"{{"value":{},"inclusive":{inclusive}}}"#,
                                            self.p(l)
                                        )
                                    })
                                    .collect();
                                members.push(format!(r#""{name}":[{}]"#, bounds.join(",")));
                            }
                        }
                        format!("{{{}}}", members.join(","))
                    })
                    .collect();
                let dir = if *backward { "backward" } else { "forward" };
                format!(
                    r#"{{{source},"ranges":[{}],"dir":"{dir}","cols":{}}}"#,
                    ranges.join(","),
                    Doc::names(cols)
                )
            }
            Op::Lookup(cols, input) => {
                self.columns.extend(cols.iter().copied());
                format!(
                    r#"{{"op":"key_lookup","table":"c","cols":{},"input":{}}}"#,
                    Doc::names(cols),
                    self.op(input)
                )
            }
            Op::Filter(p, input) => {
                let p = self.pred(p);
                format!(
                    r#"{{"op":"filter","predicate":{p},"input":{}}}"#,
                    self.op(input)
                )
            }
            Op::Project(cols, input) => format!(
                r#"{{"op":"project","columns":{},"input":{}}}"#,
                Doc::names(cols),
                self.op(input)
            ),
            Op::Sort(keys, input) => format!(
                r#"{{"op":"sort","keys":{},"input":{}}}"#,
                Doc::keys(keys),
                self.op(input)
            ),
            Op::Limit(count, offset, input) => {
                let mut members = String::new();
                if let Some(count) = count {
                    members.push_str(&format!(r#""count":{},"#, self.p(count)));
                }
                if let Some(offset) = offset {
                    members.push_str(&format!(r#""offset":{},"#, self.p(offset)));
                }
                format!(r#"{{"op":"limit",{members}"input":{}}}"#, self.op(input))
            }
            Op::Aggregate(aggregates, input) => {
                let aggregates: Vec<String> = aggregates
                    .iter()
                    .map(|(f, col, name)| match col {
                        Some(col) => format!(r#"{{"fn":"{f}","col":"{col}","as":"{name}"}}"#),
                        None => format!(r#"{{"fn":"{f}","as":"{name}"}}"#),
                    })
                    .collect();
                format!(
                    r#"{{"op":"aggregate","aggregates":[{}],"input":{}}}"#,
                    aggregates.join(","),
                    self.op(input)
                )
            }
            Op::TopK(keys, k, offset, input) => {
                let k = self.p(k);
                let offset = match offset {
                    Some(o) => format!(r#""offset":{},"#, self.p(o)),
                    None => String::new(),
                };
                format!(
                    r#"{{"op":"top_k","keys":{},"k":{k},{offset}"input":{}}}"#,
                    Doc::keys(keys),
                    self.op(input)
                )
            }
            Op::Union(inputs) | Op::Intersect(inputs) => {
                let name = if matches!(op, Op::Union(_)) {
                    "key_union"
                } else {
                    "key_intersect"
                };
                let inputs: Vec<String> = inputs.iter().map(|i| self.op(i)).collect();
                format!(r#"{{"op":"{name}","inputs":[{}]}}"#, inputs.join(","))
            }
        }
    }
}

/// The plan document of `op` over the table of `store`, and the `args` of its execution.
fn plan(store: &Store, op: &Op) -> (String, String) {
    let mut doc = Doc::default();
    let root = doc.op(op);
    doc.columns.insert("id");
    let params: Vec<&str> = doc.params.iter().map(L::declared).collect();
    let args: Vec<String> = doc.params.iter().map(L::arg).collect();
    let columns: Vec<&str> = doc.columns.iter().copied().collect();
    let indexes: Vec<&str> = doc.indexes.iter().copied().collect();
    let text = plan_doc(
        store,
        &columns,
        &indexes,
        &format!("[{}]", params.join(",")),
        &root,
    );
    (text, format!("[{}]", args.join(",")))
}

/// The key of an index's entries: each column's position, whether it is descending and whether its nulls are last,
/// then the primary key.
fn index_key(index: &str) -> Vec<(usize, bool, bool)> {
    match index {
        "ix_country" => vec![(1, false, false), (2, false, false), (0, false, false)],
        "ix_created" => vec![(3, true, true), (0, false, false)],
        _ => unreachable!("an index of the table"),
    }
}

/// The order of two values of a column, neither null.
fn cmp(a: &Value<'_>, b: &Value<'_>) -> Ordering {
    match (a, b) {
        (Value::I64(x), Value::I64(y)) => x.cmp(y),
        (Value::U64(x), Value::U64(y)) => x.cmp(y),
        (Value::String(x), Value::String(y)) => x.as_bytes().cmp(y.as_bytes()),
        _ => unreachable!("values of one type: {a:?} {b:?}"),
    }
}

/// The order of two values of a key column, nulls last or first.
fn key_cmp(a: &Value<'_>, b: &Value<'_>, desc: bool, nulls_last: bool) -> Ordering {
    match (a == &Value::Null, b == &Value::Null) {
        (true, true) => Ordering::Equal,
        (true, false) => {
            if nulls_last {
                Ordering::Greater
            } else {
                Ordering::Less
            }
        }
        (false, true) => {
            if nulls_last {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        }
        (false, false) if desc => cmp(b, a),
        (false, false) => cmp(a, b),
    }
}

/// Columns and rows.
type Rows = (Vec<&'static str>, Vec<Vec<Value<'static>>>);

fn at(names: &[&str], name: &str) -> usize {
    names
        .iter()
        .position(|n| *n == name)
        .expect("a column of the input")
}

/// Whether `r` holds the entry `e`, in the order of `key` (PE6).
fn holds(r: &Rg, e: &[Value<'_>], key: &[(usize, bool, bool)]) -> bool {
    for (i, eq) in r.eq.iter().enumerate() {
        let v = &e[key[i].0];
        let ok = match eq {
            Fixed::Null => v == &Value::Null,
            Fixed::V(l) if l.is_list() => {
                v != &Value::Null
                    && l.list()
                        .is_some_and(|list| list.iter().any(|x| cmp(v, x).is_eq()))
            }
            Fixed::V(l) => v != &Value::Null && l.value().is_some_and(|x| cmp(v, &x).is_eq()),
        };
        if !ok {
            return false;
        }
    }
    if r.lower.is_empty() && r.upper.is_empty() {
        return true;
    }
    let v = &e[key[r.eq.len()].0];
    if v == &Value::Null {
        return false;
    }
    let lower = r.lower.iter().all(|(l, inclusive)| {
        l.value().is_some_and(|x| match cmp(v, &x) {
            Ordering::Greater => true,
            Ordering::Equal => *inclusive,
            Ordering::Less => false,
        })
    });
    let upper = r.upper.iter().all(|(l, inclusive)| {
        l.value().is_some_and(|x| match cmp(v, &x) {
            Ordering::Less => true,
            Ordering::Equal => *inclusive,
            Ordering::Greater => false,
        })
    });
    lower && upper
}

/// The three-valued truth of `p` for `row`, whose columns are `names` (CU8).
fn truth(p: &Pr, names: &[&str], row: &[Value<'_>]) -> Option<bool> {
    match p {
        Pr::Cmp(op, col, l) => {
            let v = &row[at(names, col)];
            let x = l.value()?;
            if v == &Value::Null {
                return None;
            }
            let o = cmp(v, &x);
            Some(match *op {
                "eq" => o.is_eq(),
                "lt" => o.is_lt(),
                "le" => o.is_le(),
                "gt" => o.is_gt(),
                "ge" => o.is_ge(),
                _ => unreachable!("a comparison"),
            })
        }
        Pr::In(col, l) => {
            let list = l.list()?;
            if list.is_empty() {
                return Some(false);
            }
            let v = &row[at(names, col)];
            if v == &Value::Null {
                return None;
            }
            Some(list.iter().any(|x| cmp(v, x).is_eq()))
        }
        Pr::IsNull(col) => Some(row[at(names, col)] == Value::Null),
        Pr::Not(arg) => truth(arg, names, row).map(|b| !b),
        Pr::And(args) => {
            let mut unknown = false;
            for a in args {
                match truth(a, names, row) {
                    Some(false) => return Some(false),
                    None => unknown = true,
                    Some(true) => {}
                }
            }
            (!unknown).then_some(true)
        }
        Pr::Or(args) => {
            let mut unknown = false;
            for a in args {
                match truth(a, names, row) {
                    Some(true) => return Some(true),
                    None => unknown = true,
                    Some(false) => {}
                }
            }
            (!unknown).then_some(false)
        }
    }
}

fn sort_by(names: &[&str], rows: &mut [Vec<Value<'static>>], keys: &[Key]) {
    rows.sort_by(|a, b| {
        for k in keys {
            let i = at(names, k.col);
            // `nulls` says where the nulls go in the result, whatever the direction.
            let o = key_cmp(&a[i], &b[i], k.desc, k.nulls_last);
            if o.is_ne() {
                return o;
            }
        }
        Ordering::Equal
    });
}

fn project(names: &[&'static str], rows: Vec<Vec<Value<'static>>>, cols: &[&'static str]) -> Rows {
    let positions: Vec<usize> = cols.iter().map(|c| at(names, c)).collect();
    let rows = rows
        .into_iter()
        .map(|r| positions.iter().map(|&p| r[p].clone()).collect())
        .collect();
    (cols.to_vec(), rows)
}

/// The rows of `op` over `table`, by PE3–PE6, in their order where the plan fixes one.
fn reference(op: &Op, table: &[Vec<Value<'static>>]) -> Rows {
    match op {
        Op::Scan {
            index,
            ranges,
            backward,
            cols,
        } => {
            let key = index.map_or(vec![(0, false, false)], index_key);
            let mut entries: Vec<Vec<Value<'static>>> = table
                .iter()
                .filter(|e| ranges.iter().any(|r| holds(r, e, &key)))
                .cloned()
                .collect();
            entries.sort_by(|a, b| {
                for &(c, desc, nulls_last) in &key {
                    let o = key_cmp(&a[c], &b[c], desc, nulls_last);
                    if o.is_ne() {
                        return o;
                    }
                }
                Ordering::Equal
            });
            if *backward {
                entries.reverse();
            }
            project(&COLS, entries, cols)
        }
        Op::Lookup(cols, input) => {
            let (names, rows) = reference(input, table);
            let id = at(&names, "id");
            let rows = rows
                .iter()
                .map(|r| {
                    let Value::I64(id) = r[id] else {
                        unreachable!("a key")
                    };
                    table[(id - 1) as usize].clone()
                })
                .collect();
            project(&COLS, rows, cols)
        }
        Op::Filter(p, input) => {
            let (names, rows) = reference(input, table);
            let rows = rows
                .into_iter()
                .filter(|r| truth(p, &names, r) == Some(true))
                .collect();
            (names, rows)
        }
        Op::Project(cols, input) => {
            let (names, rows) = reference(input, table);
            project(&names, rows, cols)
        }
        Op::Sort(keys, input) => {
            let (names, mut rows) = reference(input, table);
            sort_by(&names, &mut rows, keys);
            (names, rows)
        }
        Op::Limit(count, offset, input) => {
            let (names, rows) = reference(input, table);
            let skip = offset.as_ref().map_or(0, admitted);
            let take = count.as_ref().map_or(u64::MAX, admitted);
            let rows = rows
                .into_iter()
                .skip(skip as usize)
                .take(take.min(usize::MAX as u64) as usize)
                .collect();
            (names, rows)
        }
        Op::Aggregate(aggregates, input) => {
            let (names, rows) = reference(input, table);
            let mut out = Vec::new();
            for (f, col, _) in aggregates {
                let values: Vec<&Value<'_>> = match col {
                    Some(c) => rows
                        .iter()
                        .map(|r| &r[at(&names, c)])
                        .filter(|v| **v != Value::Null)
                        .collect(),
                    None => rows.iter().map(|_| &Value::Null).collect(),
                };
                out.push(match *f {
                    "count" => Value::U64(values.len() as u64),
                    "min" => values
                        .iter()
                        .min_by(|a, b| cmp(a, b))
                        .map_or(Value::Null, |v| (*v).clone()),
                    "max" => values
                        .iter()
                        .max_by(|a, b| cmp(a, b))
                        .map_or(Value::Null, |v| (*v).clone()),
                    "sum" if values.is_empty() => Value::Null,
                    "sum" => Value::I64(
                        values
                            .iter()
                            .map(|v| match v {
                                Value::I64(x) => *x,
                                _ => unreachable!("the tests sum i64 columns: {v:?}"),
                            })
                            .sum(),
                    ),
                    _ => unreachable!("an aggregate of the tests"),
                });
            }
            (aggregates.iter().map(|(_, _, n)| *n).collect(), vec![out])
        }
        Op::TopK(keys, k, offset, input) => {
            let (names, mut rows) = reference(input, table);
            let mut all = keys.clone();
            if !keys.iter().any(|k| k.col == "id") {
                all.push(key("id", false, false));
            }
            sort_by(&names, &mut rows, &all);
            let skip = offset.as_ref().map_or(0, admitted);
            let take = admitted(k);
            let rows = rows
                .into_iter()
                .skip(skip.min(usize::MAX as u64) as usize)
                .take(take.min(usize::MAX as u64) as usize)
                .collect();
            let cols: Vec<&'static str> = all.iter().map(|k| k.col).collect();
            project(&names, rows, &cols)
        }
        Op::Union(inputs) | Op::Intersect(inputs) => {
            let sets: Vec<BTreeSet<i64>> = inputs
                .iter()
                .map(|i| {
                    let (names, rows) = reference(i, table);
                    let id = at(&names, "id");
                    rows.iter()
                        .map(|r| match r[id] {
                            Value::I64(v) => v,
                            _ => unreachable!("a key"),
                        })
                        .collect()
                })
                .collect();
            let ids: BTreeSet<i64> = if matches!(op, Op::Union(_)) {
                sets.iter().flatten().copied().collect()
            } else {
                (sets[0].iter())
                    .filter(|id| sets.iter().all(|s| s.contains(id)))
                    .copied()
                    .collect()
            };
            (
                vec!["id"],
                ids.into_iter().map(|id| vec![Value::I64(id)]).collect(),
            )
        }
    }
}

/// The value of a `count`, `offset` or `k` of an execution the reference runs: admission fails a null one (PE8), so
/// the reference never sees it.
fn admitted(l: &L) -> u64 {
    l.count()
        .unwrap_or_else(|| unreachable!("admission fails a null count, offset or k"))
}

/// Whether the plan fixes the order of its rows: a sort by keys that hold the primary key, or an operator whose order
/// PE3 fixes, under operators that keep their input's order.
fn ordered(op: &Op) -> bool {
    match op {
        Op::Scan { .. } | Op::Aggregate(..) | Op::TopK(..) | Op::Union(_) | Op::Intersect(_) => {
            true
        }
        Op::Sort(keys, _) => keys.iter().any(|k| k.col == "id"),
        Op::Lookup(_, input)
        | Op::Filter(_, input)
        | Op::Project(_, input)
        | Op::Limit(_, _, input) => ordered(input),
    }
}

/// Executes `op` over `store`, whose rows are `table`, and compares its rows with the reference's: in order when the
/// plan fixes it, as a multiset otherwise (CS7).
fn check(store: &Store, table: &[Vec<Value<'static>>], op: &Op) {
    let (doc, args) = plan(store, op);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
    let mut values = statement.args();
    krummi_query::set_args(&mut values, &args).unwrap();
    let mut cursor = statement
        .execute(&read, &values, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    let mut got = rows(&mut cursor);
    let (_, mut expected) = reference(op, table);
    if !ordered(op) {
        let key = |r: &Vec<Value<'static>>| rows_text(std::slice::from_ref(r));
        got.sort_by_key(key);
        expected.sort_by_key(key);
    }
    assert_eq!(rows_text(&got), rows_text(&expected), "{doc} with {args}");
}

/// The compositions of AC-PE3 and the forms of their ranges.
fn compositions() -> Vec<Op> {
    use L::*;
    let i = |v: i64| I(Some(v));
    let st = |v: &'static str| S(Some(v));
    let u = |v: u64| U(Some(v));
    let whole = |cols: &[&'static str]| scan(None, all(), false, cols);
    vec![
        // A filter over an aggregate, which keeps or removes its one row.
        Op::Filter(
            Pr::Cmp("ge", "n", u(10)),
            Box::new(Op::Aggregate(
                vec![
                    ("count", None, "n"),
                    ("min", Some("created"), "low"),
                    ("sum", Some("created"), "created"),
                ],
                Box::new(whole(&["id", "created"])),
            )),
        ),
        Op::Filter(
            Pr::Cmp("gt", "n", u(1_000)),
            Box::new(Op::Aggregate(
                vec![("count", None, "n")],
                Box::new(whole(&[])),
            )),
        ),
        // A limit under a sort: the sort orders only the rows the limit let through.
        Op::Sort(
            vec![key("created", true, true), key("id", false, false)],
            Box::new(Op::Limit(
                Some(u(7)),
                None,
                Box::new(scan(Some("ix_created"), all(), false, &["created", "id"])),
            )),
        ),
        // A key_lookup over a top_k.
        Op::Lookup(
            vec!["id", "name", "country"],
            Box::new(Op::TopK(
                vec![key("created", false, false)],
                u(5),
                Some(u(2)),
                Box::new(scan(
                    None,
                    vec![Rg {
                        lower: vec![(i(10), true)],
                        ..Rg::default()
                    }],
                    false,
                    &["id", "created"],
                )),
            )),
        ),
        // A key_intersect of a filter and an index_scan.
        Op::Intersect(vec![
            Op::Filter(
                Pr::Cmp("eq", "status", st("A")),
                Box::new(whole(&["id", "status"])),
            ),
            scan(
                Some("ix_country"),
                vec![Rg {
                    eq: vec![Fixed::V(Ss(Some(vec!["ES", "DE"])))],
                    ..Rg::default()
                }],
                false,
                &["id"],
            ),
        ]),
        // Two limits in a row.
        Op::Limit(
            Some(u(3)),
            Some(u(1)),
            Box::new(Op::Limit(
                Some(u(10)),
                Some(u(5)),
                Box::new(scan(None, all(), true, &["id", "name"])),
            )),
        ),
        // A root without columns.
        Op::Limit(
            Some(u(4)),
            None,
            Box::new(scan(
                Some("ix_country"),
                vec![Rg {
                    eq: vec![Fixed::Null],
                    ..Rg::default()
                }],
                false,
                &[],
            )),
        ),
        // A top_k with k 0.
        Op::TopK(
            vec![key("name", false, false)],
            u(0),
            None,
            Box::new(whole(&["id", "name"])),
        ),
        // Overlapping and unordered ranges over a descending column, with nulls last, backward.
        scan(
            Some("ix_created"),
            vec![
                Rg {
                    lower: vec![(i(30), true)],
                    ..Rg::default()
                },
                Rg {
                    upper: vec![(i(10), false)],
                    ..Rg::default()
                },
                Rg {
                    lower: vec![(i(5), true)],
                    upper: vec![(i(35), false)],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![Fixed::Null],
                    ..Rg::default()
                },
            ],
            true,
            &["created", "id"],
        ),
        // The same, forward.
        scan(
            Some("ix_created"),
            vec![
                Rg {
                    upper: vec![(i(20), true)],
                    ..Rg::default()
                },
                Rg {
                    lower: vec![(i(12), false)],
                    upper: vec![(i(25), true)],
                    ..Rg::default()
                },
            ],
            false,
            &["created", "id"],
        ),
        // Lists, a null one, with repeated values, and overlapping points.
        scan(
            None,
            vec![
                Rg {
                    eq: vec![Fixed::V(Is(None))],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![Fixed::V(Is(Some(vec![30, 3, 1, 3, 500])))],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![Fixed::V(i(30))],
                    ..Rg::default()
                },
            ],
            false,
            &["id", "name"],
        ),
        // A null value, and two lists whose points combine, backward.
        scan(
            Some("ix_country"),
            vec![
                Rg {
                    eq: vec![Fixed::V(S(None))],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![
                        Fixed::V(Ss(Some(vec!["FR", "ES"]))),
                        Fixed::V(Ss(Some(vec!["C", "A"]))),
                    ],
                    ..Rg::default()
                },
            ],
            true,
            &["country", "status", "id"],
        ),
        // A null bound matches nothing; a range by its prefix and bounds.
        scan(
            Some("ix_country"),
            vec![
                Rg {
                    eq: vec![Fixed::V(st("ES"))],
                    lower: vec![(S(None), true)],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![Fixed::V(st("DE"))],
                    lower: vec![(st("B"), true)],
                    ..Rg::default()
                },
            ],
            false,
            &["country", "status", "created", "id"],
        ),
        // Several bounds: the narrowest applies.
        scan(
            None,
            vec![Rg {
                lower: vec![(i(10), true), (i(12), false), (i(5), true)],
                upper: vec![(i(40), false), (i(30), true)],
                ..Rg::default()
            }],
            true,
            &["id"],
        ),
        // Bounds on a column that takes nulls exclude them, forward.
        scan(
            Some("ix_country"),
            vec![Rg {
                upper: vec![(st("F"), false)],
                ..Rg::default()
            }],
            false,
            &["country", "id"],
        ),
        // `eq` past the index's key, on its primary key, and a bound on it.
        scan(
            Some("ix_country"),
            vec![
                Rg {
                    eq: vec![
                        Fixed::V(st("ES")),
                        Fixed::V(st("A")),
                        Fixed::V(Is(Some(vec![1, 7, 10, 22]))),
                    ],
                    ..Rg::default()
                },
                Rg {
                    eq: vec![Fixed::V(st("ES")), Fixed::V(st("B"))],
                    lower: vec![(i(20), true)],
                    ..Rg::default()
                },
            ],
            false,
            &["id"],
        ),
        // A union of three scans, then a key_lookup and a filter with `in`, `not` and `or`.
        Op::Filter(
            Pr::Or(vec![
                Pr::In("status", Ss(Some(vec!["A"]))),
                Pr::Not(Box::new(Pr::IsNull("name"))),
            ]),
            Box::new(Op::Lookup(
                vec!["id", "status", "name"],
                Box::new(Op::Union(vec![
                    scan(
                        Some("ix_country"),
                        vec![Rg {
                            eq: vec![Fixed::V(Ss(Some(vec!["FR", "DE"])))],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    ),
                    scan(
                        Some("ix_created"),
                        vec![Rg {
                            eq: vec![Fixed::Null],
                            ..Rg::default()
                        }],
                        true,
                        &["id"],
                    ),
                    scan(
                        None,
                        vec![Rg {
                            eq: vec![Fixed::V(Is(Some(vec![1, 2, 3])))],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    ),
                ])),
            )),
        ),
        // A limit over the key_lookup of a key_intersect, in the order of the keys, and aggregates over the key_lookup of a
        // key_union: the key sets of a query's intersection and union.
        Op::Limit(
            Some(u(4)),
            Some(u(1)),
            Box::new(Op::Lookup(
                vec!["id", "created"],
                Box::new(Op::Intersect(vec![
                    scan(
                        Some("ix_country"),
                        vec![Rg {
                            eq: vec![Fixed::V(Ss(Some(vec!["ES", "DE"])))],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    ),
                    scan(
                        Some("ix_created"),
                        vec![Rg {
                            lower: vec![(i(10), true)],
                            ..Rg::default()
                        }],
                        true,
                        &["id"],
                    ),
                ])),
            )),
        ),
        Op::Aggregate(
            vec![("count", None, "n"), ("max", Some("name"), "m")],
            Box::new(Op::Lookup(
                vec!["name"],
                Box::new(Op::Union(vec![
                    scan(
                        None,
                        vec![Rg {
                            eq: vec![Fixed::V(Is(Some(vec![3, 5, 7])))],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    ),
                    scan(
                        Some("ix_created"),
                        vec![Rg {
                            eq: vec![Fixed::Null],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    ),
                ])),
            )),
        ),
        // A key_lookup over a top_k whose key is also a sort key: its output is its keys alone (PE5).
        Op::Lookup(
            vec!["name", "id"],
            Box::new(Op::TopK(
                vec![key("id", true, false)],
                u(4),
                Some(u(3)),
                Box::new(scan(Some("ix_country"), all(), false, &["id", "country"])),
            )),
        ),
        // A sort over an aggregate, and a project of its columns.
        Op::Project(
            vec!["m"],
            Box::new(Op::Sort(
                vec![key("m", true, false)],
                Box::new(Op::Aggregate(
                    vec![("max", Some("name"), "m"), ("count", Some("name"), "k")],
                    Box::new(Op::Filter(
                        Pr::Cmp("lt", "id", i(30)),
                        Box::new(whole(&["id", "name"])),
                    )),
                )),
            )),
        ),
        // A top_k over a key_lookup over two intervals, with ties broken by the primary key.
        Op::TopK(
            vec![key("status", true, true)],
            u(6),
            Some(u(3)),
            Box::new(Op::Lookup(
                vec!["id", "status"],
                Box::new(scan(
                    Some("ix_created"),
                    vec![
                        Rg {
                            lower: vec![(i(20), true)],
                            ..Rg::default()
                        },
                        Rg {
                            upper: vec![(i(8), true)],
                            ..Rg::default()
                        },
                    ],
                    false,
                    &["id"],
                )),
            )),
        ),
        // The shapes of a query: a sort and a limit over a key_lookup over an index range, and a filter over a scan.
        Op::Limit(
            Some(u(5)),
            Some(u(2)),
            Box::new(Op::Sort(
                vec![key("name", false, true), key("id", true, false)],
                Box::new(Op::Lookup(
                    vec!["id", "name"],
                    Box::new(scan(
                        Some("ix_country"),
                        vec![Rg {
                            eq: vec![Fixed::V(st("ES"))],
                            lower: vec![(st("A"), false)],
                            ..Rg::default()
                        }],
                        false,
                        &["id"],
                    )),
                )),
            )),
        ),
        Op::Filter(
            Pr::And(vec![
                Pr::Cmp("ge", "created", i(10)),
                Pr::In("country", Ss(Some(vec!["ES", "FR"]))),
            ]),
            Box::new(scan(None, all(), true, &["id", "country", "created"])),
        ),
        Op::Aggregate(
            vec![("count", None, "n"), ("max", Some("created"), "top")],
            Box::new(scan(
                Some("ix_country"),
                vec![Rg {
                    eq: vec![Fixed::V(st("ES"))],
                    ..Rg::default()
                }],
                false,
                &["created"],
            )),
        ),
        key_union_lookup(),
        key_intersect_lookup(),
    ]
}

/// R3-keyset-filter-slots of T2b's review: a filter with `in` lists, sorted and cut, above the `key_lookup` of a key
/// union, which runs on a query's stages (PE4).
fn key_union_lookup() -> Op {
    use L::*;
    let i = |v: i64| I(Some(v));
    let u = |v: u64| U(Some(v));
    Op::Limit(
        Some(u(6)),
        Some(u(1)),
        Box::new(Op::Sort(
            vec![key("name", true, false), key("id", false, false)],
            Box::new(Op::Filter(
                Pr::Or(vec![
                    Pr::In("country", Ss(Some(vec!["DE", "FR"]))),
                    Pr::In("id", Is(Some(vec![2, 6, 41]))),
                ]),
                Box::new(Op::Lookup(
                    vec!["id", "country", "name"],
                    Box::new(Op::Union(vec![
                        scan(
                            Some("ix_created"),
                            vec![Rg {
                                lower: vec![(i(30), true)],
                                ..Rg::default()
                            }],
                            false,
                            &["id"],
                        ),
                        scan(
                            None,
                            vec![Rg {
                                eq: vec![Fixed::V(Is(Some(vec![2, 4, 6, 8, 41])))],
                                ..Rg::default()
                            }],
                            false,
                            &["id"],
                        ),
                    ])),
                )),
            )),
        )),
    )
}

/// R3-keyset-filter-slots of T2b's review: a filter with an `in` list above the `key_lookup` of a key intersection,
/// which runs on a query's stages (PE4).
fn key_intersect_lookup() -> Op {
    use L::*;
    let i = |v: i64| I(Some(v));
    Op::Filter(
        Pr::Not(Box::new(Pr::In("status", Ss(Some(vec!["B"]))))),
        Box::new(Op::Lookup(
            vec!["id", "status", "name"],
            Box::new(Op::Intersect(vec![
                scan(
                    Some("ix_country"),
                    vec![Rg {
                        eq: vec![Fixed::V(Ss(Some(vec!["ES", "DE"])))],
                        ..Rg::default()
                    }],
                    false,
                    &["id"],
                ),
                scan(
                    None,
                    vec![Rg {
                        upper: vec![(i(40), false)],
                        ..Rg::default()
                    }],
                    true,
                    &["id"],
                ),
            ])),
        )),
    )
}

#[test]
fn ac_pe3_each_composition_gives_what_the_reference_interpreter_gives() {
    let store = table(60, None);
    let rows: Vec<Vec<Value<'static>>> = (1..=60).map(row).collect();
    let compositions = compositions();
    for op in &compositions {
        check(&store, &rows, op);
    }
    // A key set's lookup on a query's stages, whose filter reads its `in` lists (PE4).
    assert_eq!(
        route(&store, &key_union_lookup()),
        "stages over key union of index ix_created, primary key"
    );
    assert_eq!(
        route(&store, &key_intersect_lookup()),
        "stages over key intersection of index ix_country and primary key backward"
    );
}

// --- Specialized paths, the count shortcut and the admission ---

/// The route of the plan `op` with its values over `store`, as the test hook of PE4 gives it.
fn route(store: &Store, op: &Op) -> String {
    let (doc, args) = plan(store, op);
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, &args).unwrap();
    statement.plan_route(&values).unwrap()
}

#[test]
fn pe4_a_plan_of_a_querys_shape_takes_that_querys_path() {
    use L::*;
    let store = table(20, None);
    let by_id = |eq: L| {
        scan(
            None,
            vec![Rg {
                eq: vec![Fixed::V(eq)],
                ..Rg::default()
            }],
            false,
            &["id", "name"],
        )
    };
    let es = || {
        vec![Rg {
            eq: vec![Fixed::V(S(Some("ES")))],
            ..Rg::default()
        }]
    };
    let cases = [
        (by_id(I(Some(3))), "lookup"),
        (by_id(Is(Some(vec![3, 1]))), "lookup"),
        (
            Op::Project(
                vec!["name"],
                Box::new(Op::Limit(
                    Some(U(Some(2))),
                    None,
                    Box::new(Op::Sort(
                        vec![key("name", false, false)],
                        Box::new(Op::Filter(
                            Pr::IsNull("country"),
                            Box::new(scan(None, all(), false, &["id", "name", "country"])),
                        )),
                    )),
                )),
            ),
            "stages over full scan",
        ),
        (
            scan(
                None,
                vec![Rg {
                    lower: vec![(I(Some(4)), true)],
                    ..Rg::default()
                }],
                true,
                &["id"],
            ),
            "stages over primary key backward",
        ),
        (
            Op::Lookup(
                vec!["name"],
                Box::new(scan(Some("ix_country"), es(), false, &["id"])),
            ),
            "stages over index ix_country",
        ),
        (
            scan(Some("ix_country"), es(), false, &["status", "id"]),
            "stages over index ix_country entries",
        ),
        (
            Op::Aggregate(
                vec![("count", None, "n")],
                Box::new(scan(None, all(), false, &[])),
            ),
            "row count",
        ),
        (
            Op::Aggregate(
                vec![("count", None, "n")],
                Box::new(scan(Some("ix_created"), all(), false, &[])),
            ),
            "stages over index ix_created entries (all)",
        ),
        // The key sets of a query's union and intersection, under its stages.
        (
            Op::Project(
                vec!["name"],
                Box::new(Op::Lookup(
                    vec!["id", "name"],
                    Box::new(Op::Union(vec![
                        scan(Some("ix_country"), es(), false, &["id"]),
                        scan(Some("ix_created"), all(), true, &["id"]),
                        by_id(I(Some(3))),
                    ])),
                )),
            ),
            "stages over key union of index ix_country, index ix_created backward, primary key",
        ),
        (
            Op::Limit(
                Some(U(Some(2))),
                None,
                Box::new(Op::Sort(
                    vec![key("name", false, false)],
                    Box::new(Op::Lookup(
                        vec!["name"],
                        Box::new(Op::Intersect(vec![
                            scan(Some("ix_country"), es(), false, &["id"]),
                            by_id(Is(Some(vec![1, 2, 6]))),
                        ])),
                    )),
                )),
            ),
            "stages over key intersection of index ix_country and primary key",
        ),
        // Other shapes run in the general executor.
        (
            Op::Lookup(
                vec!["name"],
                Box::new(Op::Intersect(vec![
                    scan(Some("ix_country"), es(), false, &["id"]),
                    by_id(I(Some(1))),
                    by_id(I(Some(2))),
                ])),
            ),
            "general",
        ),
        (
            Op::Lookup(
                vec!["name"],
                Box::new(Op::Union(vec![
                    scan(Some("ix_country"), es(), false, &["id"]),
                    scan(None, vec![Rg::default(), Rg::default()], false, &["id"]),
                ])),
            ),
            "general",
        ),
        (
            Op::Lookup(
                vec!["name"],
                Box::new(Op::Union(vec![
                    scan(Some("ix_country"), es(), false, &["id"]),
                    Op::Filter(Pr::IsNull("name"), Box::new(by_id(I(Some(4))))),
                ])),
            ),
            "general",
        ),
        (
            Op::TopK(
                vec![key("name", false, false)],
                U(Some(2)),
                None,
                Box::new(scan(None, all(), false, &["id", "name"])),
            ),
            "general",
        ),
        (
            Op::Union(vec![by_id(I(Some(1))), by_id(I(Some(2)))]),
            "general",
        ),
        (
            scan(None, vec![Rg::default(), Rg::default()], false, &["id"]),
            "general",
        ),
    ];
    for (op, expected) in cases {
        assert_eq!(route(&store, &op), expected, "{}", plan(&store, &op).0);
    }
}

/// R3-single-input-key-union-reroute of T3's review (PE4): a `key_union` of one scan, which the general executor would
/// run since only those of two or more lower, is not a plan: preparing it fails with `invalid_arity` at its inputs.
#[test]
fn pe4_a_key_union_of_one_scan_is_not_a_plan() {
    let store = table(10, None);
    let es = scan(
        Some("ix_country"),
        vec![Rg {
            eq: vec![Fixed::V(L::S(Some("ES")))],
            ..Rg::default()
        }],
        false,
        &["id"],
    );
    let union = Op::Lookup(vec!["id", "name"], Box::new(Op::Union(vec![es])));
    let (doc, _) = plan(&store, &union);
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &doc).unwrap_err();
    let krummi::Error::Query(error) = error else {
        panic!("{error:?}")
    };
    assert_eq!(error.class, ErrorKind::InvalidDocument);
    assert_eq!(error.code, Some(C::InvalidArity));
    assert_eq!(error.path.as_deref(), Some("/root/input/inputs"));
    assert_eq!(
        error.expected,
        Some(Detail::Text("at least two operators".into()))
    );
    assert_eq!(error.found, Some(Detail::Text("one operator".into())));
}

/// R3-general-route-ordered-flip of T3's review (PE4): a plan whose sort is under an operator a query does not have
/// runs in the general executor, whose stages never sort (the cursor checks that their query has no sort), and gives
/// the rows in the plan's order.
#[test]
fn pe4_a_general_route_keeps_the_plans_order_without_a_sort_of_its_own() {
    use L::*;
    let store = table(30, None);
    let rows: Vec<Vec<Value<'static>>> = (1..=30).map(row).collect();
    let cases = [
        Op::Sort(
            vec![key("created", true, false), key("id", false, false)],
            Box::new(Op::TopK(
                vec![key("created", false, true), key("id", true, false)],
                U(Some(12)),
                Some(U(Some(2))),
                Box::new(scan(None, all(), false, &["id", "created", "name"])),
            )),
        ),
        Op::Project(
            vec!["name", "id"],
            Box::new(Op::Sort(
                vec![key("status", false, false), key("id", true, false)],
                Box::new(Op::Lookup(
                    vec!["id", "status", "name"],
                    Box::new(Op::Union(vec![
                        scan(Some("ix_created"), all(), false, &["id"]),
                        scan(
                            None,
                            vec![
                                Rg {
                                    upper: vec![(I(Some(8)), false)],
                                    ..Rg::default()
                                },
                                Rg {
                                    lower: vec![(I(Some(25)), true)],
                                    ..Rg::default()
                                },
                            ],
                            true,
                            &["id"],
                        ),
                    ])),
                )),
            )),
        ),
    ];
    for op in &cases {
        assert_eq!(route(&store, op), "general", "{}", plan(&store, op).0);
        check(&store, &rows, op);
    }
}

/// The rows examined by the execution of `doc` with `args` over `store`, and its rows.
fn examined(store: &Store, doc: &str, args: &str) -> (u64, String) {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, args).unwrap();
    let mut cursor = statement
        .execute(&read, &values, &ExecuteOptions::default())
        .unwrap();
    let got = rows_text(&rows(&mut cursor));
    (cursor.rows_examined(), got)
}

#[test]
fn ac_pe18_a_count_of_the_whole_table_examines_no_rows() {
    let store = table(20, None);
    let count = Op::Aggregate(
        vec![("count", None, "n"), ("count", None, "m")],
        Box::new(scan(None, all(), false, &[])),
    );
    let (doc, args) = plan(&store, &count);
    assert_eq!(
        examined(&store, &doc, &args),
        (0, r#"[["20","20"]]"#.to_owned())
    );
    // Also when the general executor runs it, under a project.
    let projected = Op::Project(vec!["m"], Box::new(count));
    let (doc, args) = plan(&store, &projected);
    assert_eq!(route(&store, &projected), "general");
    assert_eq!(examined(&store, &doc, &args), (0, r#"[["20"]]"#.to_owned()));
    // A count with a column, or over a range, reads the rows.
    let named = Op::Aggregate(
        vec![("count", Some("name"), "n")],
        Box::new(scan(None, all(), false, &["name"])),
    );
    let (doc, args) = plan(&store, &named);
    assert_eq!(examined(&store, &doc, &args).0, 20);
}

#[test]
fn t1_a_top_k_over_a_scan_without_columns_fails_without_a_panic() {
    let store = plans_fixture();
    let doc = plan_doc(
        &store,
        &["id"],
        &[],
        r#"[{"type":"u64"}]"#,
        r#"{"op":"top_k","keys":[{"col":"created"}],"k":{"param":0},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":[]}}"#,
    );
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidDocument);
}

/// The error of executing `doc` with `args` and `limits` in a read transaction of `store`, with its path.
fn execution_error(store: &Store, doc: &str, args: &str, limits: ExecutionLimits) -> krummi::Error {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, doc).unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, args).unwrap();
    let options = ExecuteOptions {
        limits,
        ..ExecuteOptions::default()
    };
    match statement.execute(&read, &values, &options) {
        Err(error) => error,
        Ok(mut cursor) => loop {
            match cursor.next() {
                Err(error) => break error,
                Ok(Some(_)) => {}
                Ok(None) => panic!("{doc} with {args} succeeded"),
            }
        },
    }
}

fn path(error: &krummi::Error) -> Option<&str> {
    error.query().unwrap().path.as_deref()
}

#[test]
fn ac_pe6_the_budgets_and_the_values_an_execution_admits() {
    use L::*;
    let store = table(20, None);
    // As many ranges as the budget, executed; one more fails in the structure phase.
    let ranges = |n: usize| scan(None, vec![Rg::default(); n], false, &["id"]);
    let read = store.read().unwrap();
    let limits = PrepareLimits {
        ranges: Some(3),
        ..PrepareLimits::default()
    };
    let (doc, _) = plan(&store, &ranges(3));
    let statement = krummi_query::prepare_with(&read, &doc, &limits).unwrap();
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 20);
    drop(cursor);
    let (doc, _) = plan(&store, &ranges(4));
    let error = krummi_query::prepare_with(&read, &doc, &limits)
        .err()
        .unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::TooManyRanges));
    // The hard maximum of `ranges`: 1,000,000 is executed, 1,000,001 is refused.
    let at_max = PrepareLimits {
        ranges: Some(1_000_000),
        ..PrepareLimits::default()
    };
    let statement = krummi_query::prepare_with(&read, &doc, &at_max).unwrap();
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 20);
    let above = PrepareLimits {
        ranges: Some(1_000_001),
        ..PrepareLimits::default()
    };
    let error = krummi_query::prepare_with(&read, &doc, &above)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidOptions);
    drop(cursor);
    drop(read);

    // Two lists whose points, their product, reach `max_lookup_points` (with a repeated value that does not count) and
    // exceed it by one: limit exceeded at the scan, naming `max_lookup_points`. The second range, without lists, counts no
    // points (PRD v1.1; before, it added one, and the budgets were 7 and 9): 2 x 3 = 6 is admitted at 6, and 3 x 3 = 9
    // exceeds 8.
    let points = |countries: Vec<&'static str>| {
        Op::Lookup(
            vec!["name"],
            Box::new(scan(
                Some("ix_country"),
                vec![
                    Rg {
                        eq: vec![
                            Fixed::V(st_list(countries)),
                            Fixed::V(Ss(Some(vec!["A", "B", "C"]))),
                        ],
                        ..Rg::default()
                    },
                    Rg {
                        eq: vec![Fixed::Null],
                        ..Rg::default()
                    },
                ],
                false,
                &["id"],
            )),
        )
    };
    let max_lookup_points = |n| ExecutionLimits {
        max_lookup_points: Some(n),
        ..ExecutionLimits::default()
    };
    let read = store.read().unwrap();
    let (doc, args) = plan(&store, &points(vec!["ES", "FR", "ES"]));
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, &args).unwrap();
    let options = ExecuteOptions {
        limits: max_lookup_points(6),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &values, &options).unwrap();
    // Eight rows of ES, four of FR and four without a country.
    assert_eq!(rows(&mut cursor).len(), 16);
    drop(cursor);
    let (doc, args) = plan(&store, &points(vec!["ES", "FR", "DE"]));
    let error = execution_error(&store, &doc, &args, max_lookup_points(8));
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(path(&error), Some("/root/input"));
    assert_eq!(
        error.query().unwrap().found,
        Some(Detail::text("max_lookup_points"))
    );
    // The query that plan came from looks up by fewer columns and gives the same rows.
    let query = r#"{"krummi":"query/1","table":"c","params":[{"type":"list","element":{"type":"string"}},{"type":"list","element":{"type":"string"}}],"root":{"op":"project","columns":["name"],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"in","col":"country","values":{"param":0}},{"op":"in","col":"status","values":{"param":1}}]},"input":{"op":"scan"}}}}"#;
    let statement = krummi_query::prepare(&read, query).unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, r#"[["ES","FR","DE"],["A","B","C"]]"#).unwrap();
    let options = ExecuteOptions {
        limits: max_lookup_points(8),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &values, &options).unwrap();
    assert_eq!(rows(&mut cursor).len(), 16);
    drop(cursor);
    drop(read);

    // A null `count`, `k` or `offset` fails with invalid value at its operator, the first in the document's order.
    let null_k = Op::Limit(
        Some(U(Some(3))),
        Some(U(None)),
        Box::new(Op::TopK(
            vec![key("id", false, false)],
            U(None),
            Some(U(Some(1))),
            Box::new(scan(None, all(), false, &["id"])),
        )),
    );
    let (doc, args) = plan(&store, &null_k);
    let error = execution_error(&store, &doc, &args, ExecutionLimits::default());
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(path(&error), Some("/root"));
    assert_eq!(error.query().unwrap().found, Some(Detail::Null));
    let null_offset = Op::Limit(
        Some(U(Some(3))),
        None,
        Box::new(Op::TopK(
            vec![key("id", false, false)],
            U(Some(2)),
            Some(U(None)),
            Box::new(scan(None, all(), false, &["id"])),
        )),
    );
    let (doc, args) = plan(&store, &null_offset);
    let error = execution_error(&store, &doc, &args, ExecutionLimits::default());
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(path(&error), Some("/root/input"));

    // A key_lookup whose row the hook of PE23 removed fails with damaged, on both paths.
    let mut write = store.write().unwrap();
    let c = write.open_table("c").unwrap();
    assert!(
        write
            .remove_row_keeping_entries(&c, &[Value::I64(1)])
            .unwrap()
    );
    write.commit().unwrap();
    let lowered = Op::Lookup(
        vec!["name"],
        Box::new(scan(
            Some("ix_country"),
            vec![Rg {
                eq: vec![Fixed::V(S(Some("ES")))],
                ..Rg::default()
            }],
            false,
            &["id"],
        )),
    );
    let general = Op::Lookup(
        vec!["name"],
        Box::new(Op::TopK(
            vec![key("id", false, false)],
            U(Some(3)),
            None,
            Box::new(scan(Some("ix_created"), all(), false, &["id"])),
        )),
    );
    for op in [lowered, general] {
        let (doc, args) = plan(&store, &op);
        let error = execution_error(&store, &doc, &args, ExecutionLimits::default());
        assert_eq!(error.kind(), ErrorKind::Damaged, "{doc}");
        assert_eq!(path(&error), Some("/root"), "{doc}");
    }
}

fn st_list(values: Vec<&'static str>) -> L {
    L::Ss(Some(values))
}

#[test]
fn ac_pe6_a_large_top_k_spills_and_gives_the_rows_of_a_sort_with_limit() {
    use L::*;
    let folder = tempfile::tempdir().unwrap();
    let store = table(6_000, Some(folder.path()));
    let small = ExecutionLimits {
        memory_bytes: Some(128 << 10),
        ..ExecutionLimits::default()
    };
    let run = |op: &Op, limits: ExecutionLimits| {
        let (doc, args) = plan(&store, op);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut values = statement.args();
        krummi_query::set_args(&mut values, &args).unwrap();
        let options = ExecuteOptions {
            limits,
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &values, &options).unwrap();
        rows_text(&rows(&mut cursor))
    };
    let input = || Box::new(scan(None, all(), false, &["id", "name", "status"]));
    let keys = vec![key("name", true, false), key("status", false, true)];
    for (k, offset) in [
        (1_000_000, 1_000_000),
        (1_000_000, 2_000),
        (u64::MAX, 5_990),
        (3, 0),
    ] {
        let top_k = Op::TopK(keys.clone(), U(Some(k)), Some(U(Some(offset))), input());
        let mut sorted = keys.clone();
        sorted.push(key("id", false, false));
        let limit = Op::Project(
            vec!["name", "status", "id"],
            Box::new(Op::Limit(
                Some(U(Some(k))),
                Some(U(Some(offset))),
                Box::new(Op::Sort(sorted, input())),
            )),
        );
        let got = run(&top_k, small);
        assert_eq!(got, run(&limit, small), "k {k} offset {offset}");
        let expected = 6_000u64.saturating_sub(offset).min(k);
        assert_eq!(
            got.matches("],[").count() as u64 + u64::from(expected > 0),
            expected
        );
    }
    // Without a place to spill, the same top_k past its memory fails at its path.
    let store = table(6_000, None);
    let (doc, args) = plan(&store, &Op::TopK(keys, U(Some(1_000_000)), None, input()));
    let error = execution_error(&store, &doc, &args, small);
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(path(&error), Some("/root"));
}

/// The rows of `cursor`, read to its end and dropped, and whether its spill's files were in `folder`'s `krummi.sort`
/// while it was read; none are left after.
fn rows_spilling(
    mut cursor: krummi_query::Cursor<'_>,
    folder: &Path,
) -> (Vec<Vec<Value<'static>>>, bool) {
    let files =
        || std::fs::read_dir(folder.join("krummi.sort")).is_ok_and(|mut d| d.next().is_some());
    let mut out = Vec::new();
    let mut spilled = false;
    while let Some(row) = cursor.next().unwrap() {
        out.push(row.values().into_iter().map(Value::into_owned).collect());
        spilled |= files();
    }
    drop(cursor);
    assert!(!files(), "the files of the spill are removed");
    (out, spilled)
}

#[test]
fn pe3_key_union_and_key_intersect_spill_past_their_memory() {
    let folder = tempfile::tempdir().unwrap();
    let store = table(6_000, Some(folder.path()));
    let table_rows: Vec<Vec<Value<'static>>> = (1..=6_000).map(row).collect();
    let small = ExecutionLimits {
        memory_bytes: Some(64 << 10),
        ..ExecutionLimits::default()
    };
    let union = Op::Union(vec![
        scan(Some("ix_created"), all(), true, &["id"]),
        scan(Some("ix_country"), all(), false, &["id"]),
    ]);
    let intersect = Op::Intersect(vec![
        scan(Some("ix_created"), all(), true, &["id"]),
        scan(Some("ix_country"), all(), false, &["id"]),
    ]);
    // Also the key sets a query's union and intersection read, under a key_lookup on the stages of a query.
    let looked_up = |set: &Op| Op::Lookup(vec!["id", "name"], Box::new(set.clone()));
    let cases = [
        (looked_up(&union), "/root/input", "stages over key union"),
        (
            looked_up(&intersect),
            "/root/input",
            "stages over key intersection",
        ),
        (union, "/root", "general"),
        (intersect, "/root", "general"),
    ];
    for (op, at, route_prefix) in cases {
        assert!(route(&store, &op).starts_with(route_prefix));
        let (doc, args) = plan(&store, &op);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut values = statement.args();
        krummi_query::set_args(&mut values, &args).unwrap();
        let options = ExecuteOptions {
            limits: small,
            ..ExecuteOptions::default()
        };
        let cursor = statement.execute(&read, &values, &options).unwrap();
        let (got, spilled) = rows_spilling(cursor, folder.path());
        assert!(spilled, "{doc}");
        assert_eq!(got.len(), 6_000);
        assert_eq!(rows_text(&got), rows_text(&reference(&op, &table_rows).1));
        // Without a place to spill, they fail at their path.
        let temporary = table(6_000, None);
        let (doc, args) = plan(&temporary, &op);
        let error = execution_error(&temporary, &doc, &args, small);
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
        assert_eq!(
            error.query().unwrap().found,
            Some(Detail::text("memory_bytes"))
        );
        assert_eq!(path(&error), Some(at), "{doc}");
    }
}

// --- The invalidation table ---

#[test]
fn ac_pe5_a_prepared_plan_against_the_invalidation_table() {
    use L::*;
    let store = table(20, None);
    let op = Op::Lookup(
        vec!["name"],
        Box::new(scan(
            Some("ix_country"),
            vec![Rg {
                eq: vec![Fixed::V(S(Some("ES")))],
                ..Rg::default()
            }],
            false,
            &["id"],
        )),
    );
    let (doc, args) = plan(&store, &op);
    let statement = krummi_query::prepare(&store.read().unwrap(), &doc).unwrap();
    let execute = |store: &Store| -> krummi::Result<String> {
        let read = store.read().unwrap();
        let mut values = statement.args();
        krummi_query::set_args(&mut values, &args).unwrap();
        let mut cursor = statement.execute(&read, &values, &ExecuteOptions::default())?;
        Ok(rows_text(&rows(&mut cursor)))
    };
    let expected = execute(&store).unwrap();
    assert_eq!(expected.matches('[').count() - 1, 8);
    let change = |f: &dyn Fn(&mut krummi::WriteTransaction<'_>)| {
        let mut write = store.write().unwrap();
        f(&mut write);
        write.commit().unwrap();
    };
    // An index created later: executed without using it. Rebuilt statistics: executed the same.
    change(&|w| {
        let c = w.open_table("c").unwrap();
        let ix = IndexDefinition::new("ix_status", vec![IndexKey::new("status")]);
        w.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    });
    assert_eq!(execute(&store).unwrap(), expected);
    assert_eq!(
        statement.plan_route(&statement.args()).unwrap(),
        "stages over index ix_country"
    );
    change(&|w| {
        let c = w.open_table("c").unwrap();
        w.analyze(&c, None).unwrap();
    });
    assert_eq!(execute(&store).unwrap(), expected);
    // Changing rows changes no catalog.
    change(&|w| {
        let c = w.open_table("c").unwrap();
        w.delete_row(&c, &[Value::I64(1)]).unwrap();
    });
    assert_eq!(execute(&store).unwrap().matches('[').count() - 1, 7);
    // Inside a write that drops its index, it fails; a read opened before keeps executing it, until the commit.
    let before = store.read().unwrap();
    let mut write = store.write().unwrap();
    let c = write.open_table("c").unwrap();
    write.drop_index(&c, "ix_country").unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, &args).unwrap();
    let error = statement
        .execute(&write, &values, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    assert_eq!(path(&error), Some("/refs/0/indexes/ix_country"));
    let mut cursor = statement
        .execute(&before, &values, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(rows(&mut cursor).len(), 7);
    drop(cursor);
    // Aborted, the index stays.
    drop(write);
    assert_eq!(execute(&store).unwrap().matches('[').count() - 1, 7);
    // Dropped, or created again, or another schema change: different schema.
    change(&|w| {
        let c = w.open_table("c").unwrap();
        w.drop_index(&c, "ix_country").unwrap();
    });
    let error = execute(&store).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    change(&|w| {
        let c = w.open_table("c").unwrap();
        let ix = IndexDefinition::new(
            "ix_country",
            vec![IndexKey::new("country"), IndexKey::new("status")],
        );
        w.create_index(&c, &ix, IndexMode::CreateNew).unwrap();
    });
    let error = execute(&store).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    assert_eq!(path(&error), Some("/refs/0/indexes/ix_country"));
    let fresh = table(20, None);
    let (doc, args) = plan(&fresh, &op);
    let statement = krummi_query::prepare(&fresh.read().unwrap(), &doc).unwrap();
    let mut write = fresh.write().unwrap();
    let c = write.open_table("c").unwrap();
    write
        .add_column(&c, &Column::new("extra", ColumnType::Bool))
        .unwrap();
    write.commit().unwrap();
    let read = fresh.read().unwrap();
    let mut values = statement.args();
    krummi_query::set_args(&mut values, &args).unwrap();
    let error = statement
        .execute(&read, &values, &ExecuteOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::DifferentSchema);
    assert_eq!(path(&error), Some("/refs/0/schema_state"));
}

/// Code review R1 (PE4, CU16): the memory of a sort's rows belongs to them, so an input of a `key_union` that ends and
/// is dropped gives its sort's memory back before the next input is read: the union fits the budget its widest input
/// needs, not the sum of them all. Also for a `top_k`, whose last cut gives back the rows past its `k` (review round 2).
#[test]
fn pe4_a_dropped_input_gives_back_the_memory_of_its_sort() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]);
    let c = write
        .open_table_with("c", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 1..=100 {
        write.insert_row(&c, &[("id", Value::I64(id))]).unwrap();
    }
    write.commit().unwrap();
    let scan = r#"{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}"#;
    let sorted_empty = format!(
        r#"{{"op":"filter","predicate":{{"op":"lt","col":"id","value":{{"param":0}}}},"input":{{"op":"sort","keys":[{{"col":"id"}}],"input":{scan}}}}}"#
    );
    let union = format!(r#"{{"op":"key_union","inputs":[{sorted_empty},{scan}]}}"#);
    let run_with = |root: &str, params: &str, values: &str, memory: u64| {
        let doc = plan_doc(&store, &["id"], &[], params, root);
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let mut args = statement.args();
        krummi_query::set_args(&mut args, values).unwrap();
        let options = ExecuteOptions {
            limits: ExecutionLimits {
                memory_bytes: Some(memory),
                ..ExecutionLimits::default()
            },
            ..ExecuteOptions::default()
        };
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        let mut n = 0;
        loop {
            match cursor.next() {
                Ok(Some(_)) => n += 1,
                Ok(None) => break Ok(n),
                Err(e) => break Err(e.kind()),
            }
        }
    };
    let run = |root: &str, memory: u64| run_with(root, r#"[{"type":"i64"}]"#, r#"["0"]"#, memory);
    // Each input alone fits; so does the union, whose first input ends before the second is read.
    assert_eq!(run(&sorted_empty, 40_000), Ok(0));
    assert_eq!(run(&union, 40_000), Ok(100));
    // A top_k of 60 of the 100 rows: its last cut drops 40 of them, whose memory goes back with the cut.
    let top_k_empty = format!(
        r#"{{"op":"filter","predicate":{{"op":"lt","col":"id","value":{{"param":1}}}},"input":{{"op":"top_k","keys":[{{"col":"id"}}],"k":{{"param":0}},"input":{scan}}}}}"#
    );
    let union = format!(r#"{{"op":"key_union","inputs":[{top_k_empty},{scan}]}}"#);
    let run = |root: &str, memory: u64| {
        let params = r#"[{"type":"u64"},{"type":"i64"}]"#;
        run_with(root, params, r#"["60","0"]"#, memory)
    };
    assert_eq!(run(&top_k_empty, 32_000), Ok(0));
    assert_eq!(run(&union, 40_000), Ok(100));
}

/// T3b of the vectors in queries run (IC3 of the collation PRD, PE3): a `ci` primary key orders as the table orders its
/// rows, by the folded text, in the operators of a plan that order by the primary key: a `key_union` gives its keys in
/// the table's order, and a `top_k` breaks its ties by it, as the query's sort does.
#[test]
fn a_ci_primary_key_orders_as_the_table_in_key_union_and_top_k() {
    // Unfolded, `B` would come before `a` and `D` before `c`.
    let key = [Column::new("k", ColumnType::String)
        .not_null()
        .with_collation(krummi::Collation::Ci)];
    let rows = [
        ("a", None, 1),
        ("B", None, 1),
        ("c", None, 2),
        ("D", None, 2),
    ];
    orders_as_the_table(&key, &rows, &["a", "B", "c", "D"]);
}

/// R3-collation-order-only-ci-single-column of the T3b review: the same with a `ci_ai` primary key, whose folding also
/// drops the accents, and with a composite key whose first column is a `ci` text.
#[test]
fn a_ci_ai_and_a_composite_primary_key_order_as_the_table_in_key_union_and_top_k() {
    // Unfolded, the accented keys, whose first byte is past every ASCII letter, would come last.
    let key = [Column::new("k", ColumnType::String)
        .not_null()
        .with_collation(krummi::Collation::CiAi)];
    let rows = [
        ("Áb", None, 1),
        ("ac", None, 1),
        ("Éd", None, 2),
        ("ef", None, 2),
    ];
    orders_as_the_table(&key, &rows, &["Áb", "ac", "Éd", "ef"]);
    // Unfolded, `B` and `D` would come before `a` and `c`; the second column orders only rows of equal text.
    let key = [
        Column::new("k", ColumnType::String)
            .not_null()
            .with_collation(krummi::Collation::Ci),
        Column::new("j", ColumnType::I32).not_null(),
    ];
    let rows = [
        ("a", Some(2), 1),
        ("B", Some(1), 1),
        ("c", Some(1), 2),
        ("D", Some(2), 2),
    ];
    orders_as_the_table(&key, &rows, &["a", "B", "c", "D"]);
}

/// A table `t` with the primary key `key`, whose first column is the text `k` and whose second, when there is one, is
/// the `i32` `j`, and the column `n` indexed by `by_n`, holding `rows` (`k`, `j`, `n`): a `table_scan`, a `key_union` of
/// two `index_scan`s of `by_n`, a `top_k` by `n` and a query's sort by `n` give the texts `table_order` (IC3, PE3).
fn orders_as_the_table(key: &[Column], rows: &[(&str, Option<i32>, i32)], table_order: &[&str]) {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut columns = key.to_vec();
    columns.push(Column::new("n", ColumnType::I32));
    let key_names = ["k", "j"][..key.len()].to_vec();
    let schema = Schema::new(columns, &key_names);
    let mut write = store.write().unwrap();
    let t = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for &(k, j, n) in rows {
        let mut row = vec![("k", s(k)), ("n", Value::I32(n))];
        row.extend(j.map(|j| ("j", Value::I32(j))));
        write.insert_row(&t, &row).unwrap();
    }
    let by_n = IndexDefinition::new("by_n", vec![IndexKey::new("n")]);
    write.create_index(&t, &by_n, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let mut all = key_names.clone();
    all.push("n");
    let refs = |indexes: &[&str]| support::documents::plan_refs_of(&store, "t", &all, indexes);
    // The keys of the rows of `doc`, a plan or a query, with the arguments `args`: their only text column.
    let keys = |doc: &str, args: &[Value<'static>]| -> Vec<String> {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(&read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
        let mut values = statement.args();
        for (at, value) in args.iter().enumerate() {
            values.set(at, value.clone()).unwrap();
        }
        let mut cursor = statement
            .execute(&read, &values, &ExecuteOptions::default())
            .unwrap();
        (support::rows(&mut cursor).into_iter())
            .map(|r| {
                let k = r.iter().find_map(|v| match v {
                    Value::String(k) => Some(k.to_string()),
                    _ => None,
                });
                k.unwrap_or_else(|| panic!("a key: {r:?}"))
            })
            .collect()
    };
    let plan = |indexes: &[&str], params: &str, root: &str| {
        format!(
            r#"{{"krummi":"plan/1","refs":{},"params":[{params}],"root":{root}}}"#,
            refs(indexes)
        )
    };
    let quoted = |names: &[&str]| -> String {
        let names: Vec<String> = names.iter().map(|n| format!("{n:?}")).collect();
        names.join(",")
    };
    let scan = format!(
        r#"{{"op":"table_scan","table":"t","ranges":[{{}}],"dir":"forward","cols":[{}]}}"#,
        quoted(&all)
    );
    assert_eq!(keys(&plan(&[], "", &scan), &[]), table_order);
    let by = |param: usize| {
        format!(
            r#"{{"op":"index_scan","index":"by_n","ranges":[{{"eq":[{{"param":{param}}}]}}],"dir":"forward","cols":[{}]}}"#,
            quoted(&key_names)
        )
    };
    let union = format!(r#"{{"op":"key_union","inputs":[{},{}]}}"#, by(0), by(1));
    let params = r#"{"type":"i32"},{"type":"i32"}"#;
    let (one, two) = (Value::I32(1), Value::I32(2));
    assert_eq!(
        keys(&plan(&["by_n"], params, &union), &[two, one]),
        table_order
    );
    // The rows of each `n` tie: the primary key decides, in the plan and in the query.
    let top_k = format!(
        r#"{{"op":"top_k","keys":[{{"col":"n","desc":false}}],"k":{{"param":0}},"input":{scan}}}"#
    );
    let k = [Value::U64(rows.len() as u64)];
    assert_eq!(
        keys(&plan(&[], r#"{"type":"u64"}"#, &top_k), &k),
        table_order
    );
    let query = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"sort","keys":[{"col":"n"}],"input":{"op":"scan"}}}}"#;
    assert_eq!(keys(query, &k), table_order);
}
