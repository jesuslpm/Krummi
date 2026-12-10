//! AC-CS3 as a property test (CU23 of the single-table queries PRD, PE23 of the plans and explain PRD): 100,000
//! documents mutated from the reference execution documents of queries, and 100,000 from execution documents of plans
//! (the reference plans of AC-PE1 and the plans Krummi writes when it explains the reference queries), with members
//! removed, unknown or repeated, operations swapped, values of other kinds (types changed), parameters renumbered,
//! elements removed or repeated (intervals among them), and texts cut or with bytes changed, are executed: none panics,
//! each one that fails does with a class of CS8, of CS10 or of the ancestors, an invalid document with its code, and a
//! path, when it has one, that points into the document sent; the others read their cursor to the end.
//!
//! The same with 100,000 documents mutated from execution documents of the text and JSON conditions PRD (TJ22, AC-TJ17):
//! queries with `prefix`, `like`, paths, `read`, `exists`, `json` parameters and quantifiers with `elem`, nested, and
//! plans with intervals of `prefix` and `like_prefix`, a `key_union` of one input and scans of a multi-entry index; the
//! mutations also put paths, `read` descriptors, `elem` operands, quantifiers and prefix intervals in them.
//!
//! The same with 100,000 documents mutated from execution documents of the vectors in queries PRD (VQ17, AC-VQ16):
//! queries with distances of each metric in thresholds, sort keys, projections and aggregates, and `nearest` with and
//! without the permission, over vector columns of each element, and the plans Krummi writes for them (`nearest` with its
//! `index`, `top_k` by a distance); the mutations also put `distance`, `nearest`, vector descriptors and vector values,
//! valid and not, in them.

mod support;

use krummi::table::json::{Json as Document, JsonRead, JsonStep};
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, ElementKey, IndexDefinition, IndexElements, IndexKey, IndexMode, Schema,
    StoreOptions, TableMode, VectorIndexDefinition, VectorIndexState, VectorMetric,
};
use krummi::{ErrorKind, Store};
use krummi_query::{ExecuteOptions, Explain};
use serde_json::Value as Json;
use support::documents::{PLANS, QUERIES, fixture, plan_refs_of, plans_fixture};

const CASES: usize = 100_000;
const SEED: u64 = 17;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The names a mutation puts in documents of one kind: its operations, and the members it adds; and JSON texts of values
/// of that kind that a mutation puts in them too.
struct Vocabulary {
    ops: &'static [&'static str],
    names: &'static [&'static str],
    values: &'static [&'static str],
}

/// The vocabulary of queries: their nodes and expressions.
const QUERY_WORDS: Vocabulary = Vocabulary {
    ops: &[
        "scan",
        "filter",
        "sort",
        "limit",
        "project",
        "aggregate",
        "eq",
        "lt",
        "le",
        "gt",
        "ge",
        "in",
        "is_null",
        "and",
        "or",
        "not",
        "ne",
        "between",
    ],
    names: &[
        "op",
        "input",
        "predicate",
        "args",
        "arg",
        "col",
        "value",
        "values",
        "param",
        "keys",
        "columns",
        "count",
        "offset",
        "type",
    ],
    values: &[],
};

/// The vocabulary of plans: their operators and expressions, a node of the queries and a reserved name of the design,
/// and the members of operators, intervals and `refs`.
const PLAN_WORDS: Vocabulary = Vocabulary {
    ops: &[
        "table_scan",
        "index_scan",
        "key_lookup",
        "filter",
        "project",
        "sort",
        "limit",
        "aggregate",
        "top_k",
        "key_union",
        "key_intersect",
        "eq",
        "lt",
        "ge",
        "in",
        "is_null",
        "and",
        "or",
        "not",
        "scan",
        "hash_join",
    ],
    names: &[
        "op",
        "input",
        "inputs",
        "predicate",
        "col",
        "value",
        "param",
        "keys",
        "columns",
        "count",
        "offset",
        "k",
        "table",
        "index",
        "ranges",
        "dir",
        "cols",
        "eq",
        "lower",
        "upper",
        "inclusive",
        "is_null",
        "refs",
        "schema_version",
        "aggregates",
        "type",
    ],
    values: &[],
};

/// The vocabulary of the text and JSON conditions: the operations of queries and plans with `prefix`, `like`, `exists`,
/// `any` and `all`, the members of operands, extractions and intervals, and paths, `read` descriptors, `elem` operands,
/// quantifiers, patterns and prefix intervals, valid and not (TJ5–TJ14, TJ18).
const TEXT_JSON_WORDS: Vocabulary = Vocabulary {
    ops: &[
        "scan",
        "filter",
        "sort",
        "project",
        "aggregate",
        "eq",
        "lt",
        "in",
        "is_null",
        "prefix",
        "like",
        "exists",
        "any",
        "all",
        "and",
        "or",
        "not",
        "table_scan",
        "index_scan",
        "key_lookup",
        "key_union",
        "top_k",
    ],
    names: &[
        "op",
        "input",
        "inputs",
        "predicate",
        "col",
        "path",
        "read",
        "elem",
        "where",
        "value",
        "values",
        "param",
        "keys",
        "columns",
        "as",
        "fn",
        "desc",
        "nulls",
        "collation",
        "precision",
        "scale",
        "ranges",
        "eq",
        "lower",
        "upper",
        "prefix",
        "like_prefix",
        "cols",
        "index",
        "type",
    ],
    values: &[
        r#"["lines",0,"p"]"#,
        r#"["a"]"#,
        "[]",
        "[-1]",
        "[1.0]",
        "[-0]",
        "[4294967295]",
        "[4294967296]",
        r#"["a",true]"#,
        r#"{"type":"string","collation":"ci_ai"}"#,
        r#"{"type":"string","collation":"cs"}"#,
        r#"{"type":"i64"}"#,
        r#"{"type":"json"}"#,
        r#"{"type":"i32"}"#,
        r#"{"type":"decimal","precision":40,"scale":2}"#,
        // Patterns of `like`: one that ends in its escape, and a valid one.
        r#""a\\""#,
        r#""\\%a_%""#,
        r#"{"prefix":{"param":0}}"#,
        r#"{"like_prefix":{"param":0}}"#,
        r#"{"eq":[{"param":0}],"like_prefix":{"param":1}}"#,
        r#"{"prefix":{"param":0},"lower":[{"value":{"param":0},"inclusive":true}]}"#,
        r#"{"op":"exists","elem":["p"]}"#,
        r#"{"op":"exists","col":"doc","elem":[]}"#,
        r#"{"op":"any","col":"doc","path":["lines"],"where":{"op":"is_null","elem":["c"]}}"#,
        r#"{"op":"all","elem":["sub"],"where":{"op":"eq","elem":[],"read":{"type":"i64"},"value":{"param":0}}}"#,
        r#"{"col":"doc","path":["a"],"read":{"type":"f64"},"as":"x"}"#,
    ],
};

/// A random JSON value of any kind.
fn noise(rng: &mut Rng, words: &Vocabulary) -> Json {
    // A vocabulary without values draws as many choices as before there were any, which keeps its sequence.
    let choices = if words.values.is_empty() { 9 } else { 10 };
    match rng.below(choices) {
        0 => Json::Null,
        1 => Json::Bool(rng.below(2) == 0),
        2 => Json::from(rng.next() as i64),
        3 => Json::from(-(rng.below(5) as i64)),
        4 => serde_json::json!(1.5e300),
        5 => Json::String(words.ops[rng.below(words.ops.len())].to_owned()),
        6 => serde_json::json!({"param": rng.below(8)}),
        7 => serde_json::json!([]),
        8 => serde_json::json!({}),
        _ => serde_json::from_str(words.values[rng.below(words.values.len())]).unwrap(),
    }
}

/// Every value of `doc`, by a path of indices, to pick one at random.
fn paths(doc: &Json, here: &mut Vec<PathPart>, out: &mut Vec<Vec<PathPart>>) {
    out.push(here.clone());
    match doc {
        Json::Object(m) => {
            for k in m.keys() {
                here.push(PathPart::Key(k.clone()));
                paths(&m[k], here, out);
                here.pop();
            }
        }
        Json::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                here.push(PathPart::Index(i));
                paths(v, here, out);
                here.pop();
            }
        }
        _ => {}
    }
}

#[derive(Clone)]
enum PathPart {
    Key(String),
    Index(usize),
}

fn at<'d>(doc: &'d mut Json, path: &[PathPart]) -> &'d mut Json {
    path.iter().fold(doc, |node, part| match part {
        PathPart::Key(k) => &mut node[k.as_str()],
        PathPart::Index(i) => &mut node[*i],
    })
}

/// One structural mutation of `doc`, with the names of `words`.
fn mutate(rng: &mut Rng, doc: &mut Json, words: &Vocabulary) {
    let mut all = Vec::new();
    paths(doc, &mut Vec::new(), &mut all);
    let path = all[rng.below(all.len())].clone();
    let node = at(doc, &path);
    match rng.below(6) {
        // Replace the value by another kind.
        0 => *node = noise(rng, words),
        // Remove a member or an element.
        1 => match node {
            Json::Object(m) if !m.is_empty() => {
                let k = m.keys().nth(rng.below(m.len())).unwrap().clone();
                m.remove(&k);
            }
            Json::Array(a) if !a.is_empty() => {
                a.remove(rng.below(a.len()));
            }
            _ => *node = Json::Null,
        },
        // Add a member, known or unknown.
        2 => {
            if let Json::Object(m) = node {
                let name = if rng.below(2) == 0 {
                    words.names[rng.below(words.names.len())].to_owned()
                } else {
                    "unknown".to_owned()
                };
                m.insert(name, noise(rng, words));
            }
        }
        // Swap an operation.
        3 => {
            if let Json::Object(m) = node
                && m.contains_key("op")
            {
                m.insert(
                    "op".into(),
                    Json::String(words.ops[rng.below(words.ops.len())].to_owned()),
                );
            }
        }
        // Renumber a parameter.
        4 => {
            if let Json::Object(m) = node
                && m.contains_key("param")
            {
                m.insert("param".into(), Json::from(rng.below(6)));
            }
        }
        // Duplicate an element of an array.
        _ => {
            if let Json::Array(a) = node
                && !a.is_empty()
            {
                let v = a[rng.below(a.len())].clone();
                a.push(v);
            }
        }
    }
}

/// One mutation of the text: a cut, a byte changed, or a member written twice (an `op` of `words`).
fn mutate_text(rng: &mut Rng, text: &mut String, words: &Vocabulary) {
    let mut bytes = std::mem::take(text).into_bytes();
    match rng.below(3) {
        0 => bytes.truncate(rng.below(bytes.len())),
        1 => {
            let i = rng.below(bytes.len());
            let replacements = b"{}[]\":,0x\\ \xff";
            bytes[i] = replacements[rng.below(replacements.len())];
        }
        _ => {
            if let Some(i) = bytes.windows(4).position(|w| w == b"\"op\"") {
                // The first operation of a vocabulary is the one written twice: `scan` for queries, which keeps the
                // query fuzz's sequence as it was before plans.
                let repeated = format!("\"op\":\"{}\",", words.ops[0]);
                bytes.splice(i..i, repeated.into_bytes());
            }
        }
    }
    *text = String::from_utf8_lossy(&bytes).into_owned();
}

/// The classes a mutated document may fail with: those of CS8, of CS10 and of the ancestors.
fn allowed(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::InvalidDocument
            | ErrorKind::InvalidValue
            | ErrorKind::InvalidOptions
            | ErrorKind::LimitExceeded
            | ErrorKind::TreeNotFound
            | ErrorKind::DifferentTreeType
            | ErrorKind::DifferentSchema
            | ErrorKind::InvalidSize
    )
}

/// Executes the mutated document `text` in `read` to the end of its cursor: whether it ran, or its error.
fn execute(
    read: &dyn krummi::query::QueryTx,
    text: &str,
    options: &ExecuteOptions,
) -> krummi::Result<()> {
    let mut cursor = krummi_query::execute(read, text, options)?;
    while cursor.next()?.is_some() {}
    Ok(())
}

/// Checks the outcome of case `case`, the document `text`: no panic, and an error with a class of CS8, of CS10 or of the
/// ancestors; an invalid document with its error object and code; and a path, when it has one, that points into `text`
/// when `text` is JSON. Returns whether it ran to its end, or the class it failed with.
fn check(
    case: usize,
    text: &str,
    outcome: std::thread::Result<krummi::Result<()>>,
) -> Result<(), ErrorKind> {
    let error = match outcome {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) => error,
        Err(_) => panic!("case {case} panicked for {text}"),
    };
    let kind = error.kind();
    assert!(allowed(kind), "case {case}: {error} ({kind:?}) for {text}");
    // A table that does not exist, or that is a tree, fails as the tables do (CU13), without a query's error object.
    let Some(q) = error.query() else {
        assert_ne!(
            kind,
            ErrorKind::InvalidDocument,
            "case {case}: {error} for {text}"
        );
        return Err(kind);
    };
    if kind == ErrorKind::InvalidDocument {
        assert!(
            q.code.is_some(),
            "case {case}: {error} without a code for {text}"
        );
    }
    if let (Some(path), Ok(sent)) = (&q.path, serde_json::from_str::<Json>(text)) {
        assert!(
            sent.pointer(path).is_some(),
            "case {case}: {error} at {path}, not in {text}"
        );
    }
    Err(kind)
}

/// Runs `CASES` mutations of the execution documents `seeds`, each with the store it runs in, with the names of `words`:
/// how many ran to their end.
fn fuzz(seeds: &[(&Store, String)], words: &Vocabulary) -> usize {
    fuzz_classes(seeds, words).0
}

/// [`fuzz`], with how many failed with each class.
fn fuzz_classes(
    seeds: &[(&Store, String)],
    words: &Vocabulary,
) -> (usize, std::collections::BTreeMap<String, usize>) {
    let mut classes = std::collections::BTreeMap::new();
    let reads: Vec<_> = seeds
        .iter()
        .map(|(store, _)| store.read().unwrap())
        .collect();
    let mut rng = Rng(SEED);
    let mut ran = 0;
    let options = ExecuteOptions {
        limits: krummi::query::ExecutionLimits {
            rows_examined: Some(10_000),
            ..Default::default()
        },
        ..ExecuteOptions::default()
    };
    for case in 0..CASES {
        let seed = rng.below(seeds.len());
        let mut doc: Json = serde_json::from_str(&seeds[seed].1).unwrap();
        for _ in 0..1 + rng.below(3) {
            mutate(&mut rng, &mut doc, words);
        }
        let mut text = doc.to_string();
        if rng.below(4) == 0 {
            mutate_text(&mut rng, &mut text, words);
        }
        let read = &reads[seed];
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute(read, &text, &options)
        }));
        match check(case, &text, outcome) {
            Ok(()) => ran += 1,
            Err(kind) => *classes.entry(format!("{kind:?}")).or_default() += 1,
        }
    }
    (ran, classes)
}

#[test]
fn ac_cs3_mutated_documents_never_panic_and_fail_with_their_classes() {
    let store = fixture();
    let seeds: Vec<(&Store, String)> = QUERIES.iter().map(|q| (&store, q.execution())).collect();
    let ran = fuzz(&seeds, &QUERY_WORDS);
    // Some mutations keep a valid document, which runs to the end.
    assert!(ran > CASES / 100, "{ran}");
}

/// The `execution` document of version `execution_version` of the plan of each query's explanation with its values, the queries
/// given with their `args`: the plans Krummi writes.
fn explained_plans<'q>(
    store: &Store,
    queries: impl IntoIterator<Item = (&'q str, &'q str)>,
    execution_version: &str,
) -> Vec<String> {
    let read = store.read().unwrap();
    queries
        .into_iter()
        .map(|(query, query_args)| {
            let statement = krummi_query::prepare(&read, query).unwrap();
            let mut args = statement.args();
            krummi_query::set_args(&mut args, query_args).unwrap();
            let explained =
                krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
            let explained: Json = serde_json::from_str(&explained).unwrap();
            let mut execution = serde_json::json!({
                "krummi": execution_version,
                "statement": explained["plan"],
                "args": explained["args"],
            });
            if execution["args"].is_null() {
                execution["args"] = serde_json::json!([]);
            }
            execution.to_string()
        })
        .collect()
}

#[test]
fn ac_cs3_mutated_plans_never_panic_and_fail_with_their_classes() {
    let queries = fixture();
    let plans = plans_fixture();
    let mut seeds: Vec<(&Store, String)> = PLANS
        .iter()
        .map(|p| (&plans, p.execution(&plans)))
        .collect();
    let explained = explained_plans(
        &queries,
        QUERIES.iter().map(|q| (q.query, q.args)),
        "execution/1.1",
    );
    seeds.extend(explained.into_iter().map(|e| (&queries, e)));
    // Each seed is a valid execution, which runs to its end.
    for (store, seed) in &seeds {
        let read = store.read().unwrap();
        execute(&read, seed, &ExecuteOptions::default()).unwrap_or_else(|e| panic!("{e}: {seed}"));
    }
    let ran = fuzz(&seeds, &PLAN_WORDS);
    assert!(ran > CASES / 100, "{ran}");
}

/// A row of [`text_json_fixture`]'s table: its `s`, `b` and `doc`, each null when `None`.
type Row = (
    Option<&'static str>,
    Option<&'static [u8]>,
    Option<&'static str>,
);

/// A store with the table `o (id i64 key, s string ci, b bytes, doc json, n i64)`, the index `by_s` over `s` and the
/// multi-entry index `by_line` over the elements of `doc` at `lines`, keyed by `p` read as a `ci` string and `c` read as
/// an `i64`, including `n`; and six rows with texts of the three forms of `ci`, documents with arrays, nested arrays,
/// numbers in other notations, JSON's `null` and paths that are not there, and nulls.
fn text_json_fixture() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("s", ColumnType::String).with_collation(Collation::Ci),
            Column::new("b", ColumnType::Bytes),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I64),
        ],
        &["id"],
    );
    let o = write
        .open_table_with("o", TableMode::CreateNew(&schema))
        .unwrap();
    let step = |name: &str| JsonStep::Name(name.to_owned());
    let by_line = IndexDefinition::new("by_line", Vec::new())
        .with_elements(IndexElements::new(
            "doc",
            vec![step("lines")],
            vec![
                ElementKey::new(vec![step("p")], JsonRead::String(Collation::Ci)),
                ElementKey::new(vec![step("c")], JsonRead::I64),
            ],
        ))
        .with_included(&["n"]);
    let by_s = IndexDefinition::new("by_s", vec![IndexKey::new("s")]);
    for index in [by_s, by_line] {
        write
            .create_index(&o, &index, IndexMode::CreateNew)
            .unwrap();
    }
    let rows: [Row; 6] = [
        (
            Some("Jose"),
            Some(&[1, 2]),
            Some(
                r#"{"a":1,"s":"Ana","lines":[{"p":"A","c":2,"sub":[1,2]},{"p":"b","c":9}],"z":null}"#,
            ),
        ),
        (
            Some("josefa"),
            Some(&[1]),
            Some(r#"{"a":1.0,"lines":[{"p":"a","c":3,"sub":[]}]}"#),
        ),
        (Some("Straße"), Some(&[]), Some(r#"{"a":"1","lines":[]}"#)),
        (None, None, None),
        (Some("é"), Some(&[2]), Some("[1,2]")),
        (
            Some("e\u{301}"),
            Some(&[2, 1]),
            Some(r#"{"a":10e-1,"lines":"no"}"#),
        ),
    ];
    for (id, (s, b, doc)) in rows.into_iter().enumerate() {
        let row = [
            ("id", Value::I64(id as i64)),
            ("s", s.map_or(Value::Null, |s| Value::String(s.into()))),
            ("b", b.map_or(Value::Null, |b| Value::Bytes(b.into()))),
            (
                "doc",
                doc.map_or(Value::Null, |d| Value::Json(Document::new(d))),
            ),
            ("n", Value::I64(id as i64 * 10)),
        ];
        write.insert_row(&o, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// The queries of the text and JSON conditions over [`text_json_fixture`], with their `args`.
fn text_json_queries() -> Vec<(String, String)> {
    let query = |params: &str, root: &str| {
        format!(r#"{{"krummi":"query/1.1","table":"o","params":[{params}],"root":{root}}}"#)
    };
    let filtered = |params: &str, predicate: &str| {
        query(
            params,
            &format!(
                r#"{{"op":"project","columns":["id","s"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
            ),
        )
    };
    let bytes = krummi_query::value_text(&Value::Bytes(vec![1].into()));
    vec![
        (
            filtered(
                r#"{"type":"string"}"#,
                r#"{"op":"prefix","col":"s","value":{"param":0}}"#,
            ),
            r#"["jos"]"#.to_owned(),
        ),
        (
            filtered(
                r#"{"type":"string"}"#,
                r#"{"op":"like","col":"s","value":{"param":0}}"#,
            ),
            r#"["j_s%"]"#.to_owned(),
        ),
        (
            filtered(
                r#"{"type":"bytes"},{"type":"string"}"#,
                r#"{"op":"and","args":[{"op":"prefix","col":"b","value":{"param":0}},{"op":"not","arg":{"op":"like","col":"s","value":{"param":1}}}]}"#,
            ),
            // A pattern that ends in an escaped `%`, which no text has.
            format!(r#"[{bytes},"%\\%"]"#),
        ),
        (
            query(
                r#"{"type":"i64"}"#,
                r#"{"op":"project","columns":["id",{"col":"doc","path":["a"],"read":{"type":"f64"},"as":"a"},{"col":"doc","path":["lines",0],"as":"first"}],"input":{"op":"sort","keys":[{"col":"doc","path":["s"],"read":{"type":"string","collation":"binary"},"desc":true,"nulls":"last"},{"col":"id"}],"input":{"op":"filter","predicate":{"op":"le","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}},"input":{"op":"scan"}}}}"#,
            ),
            r#"["1"]"#.to_owned(),
        ),
        (
            filtered(
                "",
                r#"{"op":"or","args":[{"op":"exists","col":"doc","path":["z"]},{"op":"is_null","col":"doc","path":["lines",0,"c"],"read":{"type":"u64"}}]}"#,
            ),
            "[]".to_owned(),
        ),
        (
            filtered(
                r#"{"type":"json"},{"type":"list","element":{"type":"json"}}"#,
                r#"{"op":"or","args":[{"op":"eq","col":"doc","path":["a"],"value":{"param":0}},{"op":"in","col":"doc","path":["lines",0],"values":{"param":1}}]}"#,
            ),
            r#"[1e0,[{"sub":[1,2],"c":2,"p":"A"},[1,2]]]"#.to_owned(),
        ),
        (
            filtered(
                r#"{"type":"string"},{"type":"i64"}"#,
                r#"{"op":"any","col":"doc","path":["lines"],"where":{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string","collation":"ci"},"value":{"param":0}},{"op":"not","arg":{"op":"all","elem":["sub"],"where":{"op":"gt","elem":[],"read":{"type":"i64"},"value":{"param":1}}}}]}}"#,
            ),
            r#"["a","1"]"#.to_owned(),
        ),
        (
            query(
                "",
                r#"{"op":"aggregate","aggregates":[{"fn":"count","col":"doc","path":["a"],"as":"n"},{"fn":"sum","col":"doc","path":["a"],"read":{"type":"decimal","precision":10,"scale":2},"as":"s"},{"fn":"min","col":"doc","path":["lines",0,"p"],"read":{"type":"string","collation":"binary"},"as":"m"}],"input":{"op":"scan"}}"#,
            ),
            "[]".to_owned(),
        ),
    ]
}

/// The plans of the text and JSON conditions over `store`, a [`text_json_fixture`], as `execution/1.2` documents: prefix
/// intervals of an index, a `like_prefix` under its `like`, scans of the multi-entry index, and a `key_union` of one
/// input under a quantifier.
fn text_json_plans(store: &Store) -> Vec<String> {
    let plan = |columns: &[&str], indexes: &[&str], params: &str, root: &str, args: &str| {
        let statement = format!(
            r#"{{"krummi":"plan/1.1","refs":{},"params":[{params}],"root":{root}}}"#,
            plan_refs_of(store, "o", columns, indexes)
        );
        format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
    };
    let by_s = |ranges: &str| {
        format!(
            r#"{{"op":"index_scan","index":"by_s","ranges":{ranges},"dir":"forward","cols":["id","s"]}}"#
        )
    };
    let by_line = |ranges: &str| {
        format!(
            r#"{{"op":"index_scan","index":"by_line","ranges":{ranges},"dir":"backward","cols":["id","n"]}}"#
        )
    };
    vec![
        plan(
            &["id", "s"],
            &["by_s"],
            r#"{"type":"string"}"#,
            &by_s(r#"[{"prefix":{"param":0}}]"#),
            r#"["JOS"]"#,
        ),
        plan(
            &["id", "s"],
            &["by_s"],
            r#"{"type":"string"}"#,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"like","col":"s","value":{{"param":0}}}},"input":{}}}"#,
                by_s(r#"[{"like_prefix":{"param":0}}]"#)
            ),
            r#"["jos_%"]"#,
        ),
        plan(
            &["doc", "id", "n"],
            &["by_line"],
            r#"{"type":"string"},{"type":"i64"}"#,
            &by_line(
                r#"[{"eq":[{"param":0}],"lower":[{"value":{"param":1},"inclusive":true}]},{"eq":[{"is_null":true}]}]"#,
            ),
            r#"["a","2"]"#,
        ),
        plan(
            &["doc", "id", "n"],
            &["by_line"],
            r#"{"type":"string"}"#,
            &format!(
                r#"{{"op":"filter","predicate":{{"op":"any","col":"doc","path":["lines"],"where":{{"op":"prefix","elem":["p"],"read":{{"type":"string","collation":"ci"}},"value":{{"param":0}}}}}},"input":{{"op":"key_lookup","table":"o","cols":["doc","id"],"input":{{"op":"key_union","inputs":[{}]}}}}}}"#,
                by_line(r#"[{"prefix":{"param":0}}]"#)
            ),
            r#"["A"]"#,
        ),
    ]
}

/// AC-CS3 with the constructs of the text and JSON conditions (TJ22, AC-TJ17): 100,000 documents mutated from their
/// queries, the plans Krummi writes for them, and the plans of [`text_json_plans`].
#[test]
fn ac_tj17_mutated_documents_with_text_and_json_conditions_never_panic_and_fail_with_their_classes()
{
    let store = text_json_fixture();
    let queries = text_json_queries();
    let mut seeds: Vec<(&Store, String)> = queries
        .iter()
        .map(|(query, args)| {
            let execution =
                format!(r#"{{"krummi":"execution/1.2","statement":{query},"args":{args}}}"#);
            (&store, execution)
        })
        .collect();
    let written = queries.iter().map(|(q, a)| (q.as_str(), a.as_str()));
    seeds.extend(
        explained_plans(&store, written, "execution/1.2")
            .into_iter()
            .chain(text_json_plans(&store))
            .map(|e| (&store, e)),
    );
    // Each seed is a valid execution, which runs to its end and gives rows.
    for (store, seed) in &seeds {
        let read = store.read().unwrap();
        let mut cursor = krummi_query::execute(&read, seed, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}: {seed}"));
        assert!(cursor.next().unwrap().is_some(), "{seed}");
    }
    let ran = fuzz(&seeds, &TEXT_JSON_WORDS);
    assert!(ran > CASES / 100, "{ran}");
}

/// The vocabulary of the vectors in queries: the operations of queries and plans with `nearest`, the members of the
/// distance operand, of `nearest` and of vector descriptors, and distances, descriptors, vector values (of each element,
/// with too few elements, out of range, zero, an `i8` with and without its scale) and `k` values, valid and not (VQ2–VQ8,
/// VQ13).
const VECTOR_WORDS: Vocabulary = Vocabulary {
    ops: &[
        "scan",
        "filter",
        "sort",
        "limit",
        "project",
        "aggregate",
        "nearest",
        "eq",
        "lt",
        "ge",
        "in",
        "is_null",
        "and",
        "or",
        "not",
        "table_scan",
        "index_scan",
        "key_lookup",
        "top_k",
    ],
    names: &[
        "op",
        "input",
        "predicate",
        "col",
        "distance",
        "metric",
        "to",
        "param",
        "k",
        "approximate",
        "index",
        "value",
        "values",
        "keys",
        "columns",
        "as",
        "fn",
        "desc",
        "nulls",
        "type",
        "element",
        "dim",
        "scale",
        "elements",
        "cols",
        "count",
    ],
    values: &[
        r#"{"metric":"l2","to":{"param":0}}"#,
        r#"{"metric":"dot","to":{"param":1}}"#,
        r#"{"metric":"cosine","to":{"param":0}}"#,
        r#"{"metric":"hamming","to":{"param":2}}"#,
        r#"{"metric":"manhattan","to":{"param":0}}"#,
        r#"{"metric":"l2"}"#,
        r#"{"type":"vector","element":"f32","dim":4}"#,
        r#"{"type":"vector","element":"f16","dim":4}"#,
        r#"{"type":"vector","element":"i8","dim":4}"#,
        r#"{"type":"vector","element":"bit","dim":16}"#,
        r#"{"type":"vector","element":"bit","dim":12}"#,
        r#"{"type":"vector","element":"f32","dim":4097}"#,
        r#"{"type":"vector","element":"f64","dim":4}"#,
        r#"{"type":"list","element":{"type":"vector","element":"f32","dim":4}}"#,
        "[1,2,3,4]",
        "[1,2,3]",
        "[1e39,0,0,0]",
        "[0,0,0,0]",
        "[-0,0.1,65504,-1e-8]",
        "[1,0,1,1,0,0,0,0,1,1,1,1,0,0,0,0]",
        "[1,0,2,1,0,0,0,0,1,1,1,1,0,0,0,0]",
        r#"{"scale":0.5,"elements":[1,2,3,4]}"#,
        r#"{"scale":0,"elements":[127,-128,0,1]}"#,
        r#"{"scale":-0,"elements":[1,2,3,128]}"#,
        r#"{"elements":[1,2,3,4]}"#,
        r#""0""#,
        r#""10000""#,
        r#""10001""#,
        r#"{"op":"nearest","col":"f","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"approximate":true,"input":{"op":"scan"}}"#,
        r#"{"col":"q","distance":{"metric":"dot","to":{"param":0}},"as":"d"}"#,
        r#"{"op":"lt","col":"c","distance":{"metric":"cosine","to":{"param":0}},"value":{"param":1}}"#,
    ],
};

/// A store with the table `w (id i64 key, f vector f32 4, c vector f32 4 cosine, h vector f16 4, q vector i8 4, b vector
/// bit 16, n i64)`, the index `by_n` over `n` and the ready vector index `near` over `f` with `l2`, and 40 rows that
/// repeat a few vectors and hold nulls; the threshold of VI6 is 5, so that a search through `near` takes the approximate
/// path.
fn vectors_fixture() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    store.set_vector_search_threshold(Some(5));
    store.set_vector_training_rows(Some(10_000));
    let vector = |element, dimension, cosine| {
        ColumnType::Vector(VectorType {
            element,
            dimension,
            cosine,
        })
    };
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("f", vector(VectorElement::F32, 4, false)),
            Column::new("c", vector(VectorElement::F32, 4, true)),
            Column::new("h", vector(VectorElement::F16, 4, false)),
            Column::new("q", vector(VectorElement::I8, 4, false)),
            Column::new("b", vector(VectorElement::Bit, 16, false)),
            Column::new("n", ColumnType::I64),
        ],
        &["id"],
    );
    let w = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    let f32s = |v: [f32; 4]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    for id in 0..40i64 {
        let k = (id % 5) as f32;
        let null = |column: i64| (id + column) % 9 == 0;
        let value = |column: i64, bytes: Vec<u8>| match null(column) {
            true => Value::Null,
            false => Value::Vector(bytes.into()),
        };
        let mut i8s: Vec<u8> = [1, 2, 3, (id % 7) as i8].iter().map(|e| *e as u8).collect();
        i8s.extend_from_slice(&0.5f32.to_le_bytes());
        let row = [
            ("id", Value::I64(id)),
            ("f", value(1, f32s([k, 1.0, 0.0, -k]))),
            ("c", value(2, f32s([1.0, k, 2.0, 0.5]))),
            // 1 and 2, as `f16`.
            (
                "h",
                value(
                    3,
                    [0x3C00u16, 0x4000, 0, 0x3C00]
                        .iter()
                        .flat_map(|x| x.to_le_bytes())
                        .collect(),
                ),
            ),
            ("q", value(4, i8s)),
            ("b", value(5, vec![(id % 4) as u8, 0xF0])),
            ("n", Value::I64(id % 10)),
        ];
        write.insert_row(&w, &row).unwrap();
    }
    let by_n = IndexDefinition::new("by_n", vec![IndexKey::new("n")]);
    write.create_index(&w, &by_n, IndexMode::CreateNew).unwrap();
    write.commit().unwrap();
    let mut write = store.write().unwrap();
    let w = write.open_table("w").unwrap();
    let near = VectorIndexDefinition::new("near", "f", VectorMetric::L2);
    write
        .create_vector_index(&w, &near, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    store.wait_vector_idle();
    let read = store.read().unwrap();
    let w = read.open_table("w").unwrap();
    let info = read.vector_index_info(&w, "near").unwrap();
    assert_eq!((info.state, info.pending), (VectorIndexState::Ready, 0));
    drop(read);
    store
}

/// The queries of the vectors in queries over [`vectors_fixture`], with their `args`: distances of each metric and
/// element in thresholds (with `in` and `not`), sort keys with a limit, projections and aggregates, and `nearest` with
/// and without the permission, over a filter or the scan.
fn vectors_queries() -> Vec<(String, String)> {
    let query = |params: &str, root: &str| {
        format!(r#"{{"krummi":"query/1.2","table":"w","params":[{params}],"root":{root}}}"#)
    };
    let vector = |element: &str, dim: u16| {
        format!(r#"{{"type":"vector","element":"{element}","dim":{dim}}}"#)
    };
    let (f32_4, f16_4, i8_4, bit_16) = (
        vector("f32", 4),
        vector("f16", 4),
        vector("i8", 4),
        vector("bit", 16),
    );
    vec![
        (
            query(
                &format!(r#"{f32_4},{{"type":"f64"}}"#),
                r#"{"op":"project","columns":["id",{"col":"f","distance":{"metric":"l2","to":{"param":0}},"as":"d"}],"input":{"op":"filter","predicate":{"op":"not","arg":{"op":"ge","col":"f","distance":{"metric":"l2","to":{"param":0}},"value":{"param":1}}},"input":{"op":"scan"}}}"#,
            ),
            "[[1,1,0,-1],2.5]".to_owned(),
        ),
        (
            query(
                &format!(r#"{f16_4},{{"type":"u64"}}"#),
                r#"{"op":"project","columns":["id","h",{"col":"h","distance":{"metric":"dot","to":{"param":0}},"as":"d"}],"input":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"h","distance":{"metric":"dot","to":{"param":0}},"desc":true,"nulls":"last"},{"col":"id"}],"input":{"op":"scan"}}}}"#,
            ),
            r#"[[1,0.5,0,2],"7"]"#.to_owned(),
        ),
        (
            query(
                &i8_4,
                r#"{"op":"aggregate","aggregates":[{"fn":"count","col":"q","distance":{"metric":"l2","to":{"param":0}},"as":"n"},{"fn":"min","col":"q","distance":{"metric":"dot","to":{"param":0}},"as":"low"},{"fn":"avg","col":"q","distance":{"metric":"l2","to":{"param":0}},"as":"mean"}],"input":{"op":"scan"}}"#,
            ),
            r#"[{"scale":0.25,"elements":[4,-3,2,1]}]"#.to_owned(),
        ),
        (
            query(
                &format!(r#"{bit_16},{{"type":"u64"}},{{"type":"i64"}}"#),
                r#"{"op":"nearest","col":"b","distance":{"metric":"hamming","to":{"param":0}},"k":{"param":1},"input":{"op":"filter","predicate":{"op":"lt","col":"n","value":{"param":2}},"input":{"op":"scan"}}}"#,
            ),
            r#"[[1,0,0,0,0,0,0,0,0,0,0,0,1,1,1,1],"5","6"]"#.to_owned(),
        ),
        (
            query(
                &format!(r#"{f32_4},{{"type":"u64"}}"#),
                r#"{"op":"project","columns":["id","f",{"col":"f","distance":{"metric":"l2","to":{"param":0}},"as":"d"}],"input":{"op":"nearest","col":"f","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"approximate":true,"input":{"op":"scan"}}}"#,
            ),
            r#"[[2,1,0,-2],"8"]"#.to_owned(),
        ),
        (
            query(
                &format!(
                    r#"{f32_4},{{"type":"list","element":{{"type":"f64"}}}},{{"type":"u64"}}"#
                ),
                r#"{"op":"project","columns":["id"],"input":{"op":"nearest","col":"c","distance":{"metric":"cosine","to":{"param":0}},"k":{"param":2},"approximate":true,"input":{"op":"filter","predicate":{"op":"or","args":[{"op":"in","col":"c","distance":{"metric":"cosine","to":{"param":0}},"values":{"param":1}},{"op":"is_null","col":"c","distance":{"metric":"cosine","to":{"param":0}}}]},"input":{"op":"scan"}}}}"#,
            ),
            "[[1,1,2,0.5],[0,0.5,1],\"4\"]".to_owned(),
        ),
    ]
}

/// AC-CS3 with the constructs of the vectors in queries (VQ17, AC-VQ16): 100,000 documents mutated from their queries
/// and the plans Krummi writes for them.
#[test]
fn ac_vq16_mutated_documents_with_vectors_never_panic_and_fail_with_their_classes() {
    let store = vectors_fixture();
    let queries = vectors_queries();
    let mut seeds: Vec<(&Store, String)> = queries
        .iter()
        .map(|(query, args)| {
            let execution =
                format!(r#"{{"krummi":"execution/1.3","statement":{query},"args":{args}}}"#);
            (&store, execution)
        })
        .collect();
    let written = queries.iter().map(|(q, a)| (q.as_str(), a.as_str()));
    let plans = explained_plans(&store, written, "execution/1.3");
    // The plans have a `nearest` through the vector index.
    assert!(
        plans.iter().any(|p| p.contains(r#""index":"near""#)),
        "{plans:?}"
    );
    seeds.extend(plans.into_iter().map(|e| (&store, e)));
    // A `top_k` by a distance, which gives the vector column and the key, under a `key_lookup` (VQ8).
    let top_k = format!(
        r#"{{"krummi":"plan/1.2","refs":{},"params":[{{"type":"vector","element":"i8","dim":4}},{{"type":"u64"}}],"root":{{"op":"key_lookup","table":"w","cols":["id","n","q"],"input":{{"op":"top_k","keys":[{{"col":"q","distance":{{"metric":"l2","to":{{"param":0}}}},"nulls":"last"}},{{"col":"id","desc":true}}],"k":{{"param":1}},"input":{{"op":"table_scan","table":"w","ranges":[{{}}],"dir":"forward","cols":["id","q"]}}}}}}}}"#,
        plan_refs_of(&store, "w", &["id", "n", "q"], &[])
    );
    let args = r#"[{"scale":0.5,"elements":[1,2,3,4]},"6"]"#;
    seeds.push((
        &store,
        format!(r#"{{"krummi":"execution/1.3","statement":{top_k},"args":{args}}}"#),
    ));
    // Each seed is a valid execution, which runs to its end and gives rows.
    for (store, seed) in &seeds {
        let read = store.read().unwrap();
        let mut cursor = krummi_query::execute(&read, seed, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}: {seed}"));
        assert!(cursor.next().unwrap().is_some(), "{seed}");
    }
    let (ran, classes) = fuzz_classes(&seeds, &VECTOR_WORDS);
    assert!(ran > CASES / 100, "{ran}");
    // The mutated vector values, `k`s and documents fail as invalid values and invalid documents.
    for class in ["InvalidValue", "InvalidDocument"] {
        assert!(
            classes.get(class).is_some_and(|n| *n > CASES / 100),
            "{classes:?}"
        );
    }
}
