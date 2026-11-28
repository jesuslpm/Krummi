//! AC-CS3 as a property test (CU23 of the single-table queries PRD): 100,000 documents mutated from the reference
//! execution documents (members removed, unknown or repeated, operations swapped, values of other kinds, parameters
//! renumbered, texts cut or with bytes changed) are executed: none panics, each one that fails does with a class of
//! CS8, of CS10 or of the ancestors, and the others read their cursor to the end.

mod support;

use krummi::ErrorKind;
use krummi_query::ExecuteOptions;
use serde_json::Value as Json;
use support::documents::{QUERIES, fixture};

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

const OPS: [&str; 18] = [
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
];

const NAMES: [&str; 14] = [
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
];

/// A random JSON value of any kind.
fn noise(rng: &mut Rng) -> Json {
    match rng.below(9) {
        0 => Json::Null,
        1 => Json::Bool(rng.below(2) == 0),
        2 => Json::from(rng.next() as i64),
        3 => Json::from(-(rng.below(5) as i64)),
        4 => serde_json::json!(1.5e300),
        5 => Json::String(OPS[rng.below(OPS.len())].to_owned()),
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

/// One structural mutation of `doc`.
fn mutate(rng: &mut Rng, doc: &mut Json) {
    let mut all = Vec::new();
    paths(doc, &mut Vec::new(), &mut all);
    let path = all[rng.below(all.len())].clone();
    let node = at(doc, &path);
    match rng.below(6) {
        // Replace the value by another kind.
        0 => *node = noise(rng),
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
                    NAMES[rng.below(NAMES.len())].to_owned()
                } else {
                    "unknown".to_owned()
                };
                m.insert(name, noise(rng));
            }
        }
        // Swap an operation.
        3 => {
            if let Json::Object(m) = node
                && m.contains_key("op")
            {
                m.insert(
                    "op".into(),
                    Json::String(OPS[rng.below(OPS.len())].to_owned()),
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

/// One mutation of the text: a cut, a byte changed, or a member written twice.
fn mutate_text(rng: &mut Rng, text: &mut String) {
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
                bytes.splice(i..i, b"\"op\":\"scan\",".iter().copied());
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

#[test]
fn ac_cs3_mutated_documents_never_panic_and_fail_with_their_classes() {
    let store = fixture();
    let read = store.read().unwrap();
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
        let reference = &QUERIES[rng.below(QUERIES.len())];
        let mut doc: Json = serde_json::from_str(&reference.execution()).unwrap();
        for _ in 0..1 + rng.below(3) {
            mutate(&mut rng, &mut doc);
        }
        let mut text = doc.to_string();
        if rng.below(4) == 0 {
            mutate_text(&mut rng, &mut text);
        }
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || match krummi_query::execute(&read, &text, &options) {
                    Ok(mut cursor) => loop {
                        match cursor.next_batch() {
                            Ok(b) if b.is_empty() => return Ok(true),
                            Ok(_) => {}
                            Err(e) => return Err(e),
                        }
                    },
                    Err(e) => Err(e),
                },
            ));
        match outcome {
            Ok(Ok(_)) => ran += 1,
            Ok(Err(error)) => assert!(
                allowed(error.kind()),
                "case {case}: {error} ({:?}) for {text}",
                error.kind()
            ),
            Err(_) => panic!("case {case} panicked for {text}"),
        }
    }
    // Some mutations keep a valid document, which runs to the end.
    assert!(ran > CASES / 100, "{ran}");
}
