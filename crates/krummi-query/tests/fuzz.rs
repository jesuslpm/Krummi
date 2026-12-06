//! AC-CS3 as a property test (CU23 of the single-table queries PRD, PE23 of the plans and explain PRD): 100,000
//! documents mutated from the reference execution documents of queries, and 100,000 from execution documents of plans
//! (the reference plans of AC-PE1 and the plans Krummi writes when it explains the reference queries), with members
//! removed, unknown or repeated, operations swapped, values of other kinds (types changed), parameters renumbered,
//! elements removed or repeated (intervals among them), and texts cut or with bytes changed, are executed: none panics,
//! each one that fails does with a class of CS8, of CS10 or of the ancestors, an invalid document with its code, and a
//! path, when it has one, that points into the document sent; the others read their cursor to the end.

mod support;

use krummi::{ErrorKind, Store};
use krummi_query::{ExecuteOptions, Explain};
use serde_json::Value as Json;
use support::documents::{PLANS, QUERIES, fixture, plans_fixture};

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

/// The names a mutation puts in documents of one kind: its operations, and the members it adds.
struct Vocabulary {
    ops: &'static [&'static str],
    names: &'static [&'static str],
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
};

/// A random JSON value of any kind.
fn noise(rng: &mut Rng, words: &Vocabulary) -> Json {
    match rng.below(9) {
        0 => Json::Null,
        1 => Json::Bool(rng.below(2) == 0),
        2 => Json::from(rng.next() as i64),
        3 => Json::from(-(rng.below(5) as i64)),
        4 => serde_json::json!(1.5e300),
        5 => Json::String(words.ops[rng.below(words.ops.len())].to_owned()),
        6 => serde_json::json!({"param": rng.below(8)}),
        7 => serde_json::json!([]),
        _ => serde_json::json!({}),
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
/// when `text` is JSON. Returns whether it ran to its end.
fn check(case: usize, text: &str, outcome: std::thread::Result<krummi::Result<()>>) -> bool {
    let error = match outcome {
        Ok(Ok(())) => return true,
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
        return false;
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
    false
}

/// Runs `CASES` mutations of the execution documents `seeds`, each with the store it runs in, with the names of `words`:
/// how many ran to their end.
fn fuzz(seeds: &[(&Store, String)], words: &Vocabulary) -> usize {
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
        if check(case, &text, outcome) {
            ran += 1;
        }
    }
    ran
}

#[test]
fn ac_cs3_mutated_documents_never_panic_and_fail_with_their_classes() {
    let store = fixture();
    let seeds: Vec<(&Store, String)> = QUERIES.iter().map(|q| (&store, q.execution())).collect();
    let ran = fuzz(&seeds, &QUERY_WORDS);
    // Some mutations keep a valid document, which runs to the end.
    assert!(ran > CASES / 100, "{ran}");
}

/// The execution document of the plan of each reference query's explanation with its values: the plans Krummi writes.
fn explained_plans(store: &Store) -> Vec<String> {
    let read = store.read().unwrap();
    QUERIES
        .iter()
        .map(|q| {
            let statement = krummi_query::prepare(&read, q.query).unwrap();
            let mut args = statement.args();
            krummi_query::set_args(&mut args, q.args).unwrap();
            let explained =
                krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
            let explained: Json = serde_json::from_str(&explained).unwrap();
            let mut execution = serde_json::json!({
                "krummi": "execution/1.1",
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
    seeds.extend(explained_plans(&queries).into_iter().map(|e| (&queries, e)));
    // Each seed is a valid execution, which runs to its end.
    for (store, seed) in &seeds {
        let read = store.read().unwrap();
        execute(&read, seed, &ExecuteOptions::default()).unwrap_or_else(|e| panic!("{e}: {seed}"));
    }
    let ran = fuzz(&seeds, &PLAN_WORDS);
    assert!(ran > CASES / 100, "{ran}");
}
