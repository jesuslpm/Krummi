//! AC-CS1 (CU23 of the single-table queries PRD): 10,000 queries generated with the seed 17 over generated schemas,
//! indexes and rows; each is executed with every path the planner considered (the test hook of AC-CS1), and every
//! result is admissible against the reference path, which reads the whole table, filters, sorts and projects or
//! aggregates. A generated query sorts by the primary key last, so that its result is exact. The cursor lends the rows
//! one at a time, in a read transaction and in a write after it changed the tables (AC-CF1 of the one-row cursor PRD).
//! The plans of their explanations validate unchanged and give admissible results (AC-PE2 of the plans and explain PRD).
//!
//! AC-CS1, AC-CF1 and AC-PE2 run again with the constructs of the text and JSON conditions PRD (TJ22, AC-TJ17): 10,000
//! more queries with the seed 17 over tables of `string` columns of the three collations, `bytes` columns and JSON
//! columns of generated documents (objects, arrays, `null`, numbers in different notations, paths that are not there),
//! with `prefix`, `like`, `path`, `read`, `exists`, `json` parameters, `any` and `all` with `elem` (nested), extraction
//! items in the projection, the sort keys and the aggregates, and multi-entry indexes whose paths the planner considers.
//! Those queries draw from their own stream of the seed 17, so the queries of 17.1 and 17.2 are the ones they were.
//!
//! AC-CS1, AC-CF1 and AC-PE2 run again with the constructs of the vectors in queries PRD (VQ17, AC-VQ16): 10,000 more
//! queries with the seed 17, from their own stream, over tables of vector columns of each element (`f32`, `f16`, `i8`
//! and `bit`, with and without the cosine metric) whose rows repeat a few vectors (ties of distance) and hold nulls, some
//! with a ready vector index, the threshold of VI6 lowered so that the approximate path is taken: distances with each
//! admitted metric in thresholds, sort keys, projections and aggregates, and `nearest` with and without the permission
//! of the approximate path. A query with `nearest` is judged against the reference of VQ5, the rows that pass sorted by
//! the distance and the primary key: without the permission it gives the first `k` of them (CS7, a sort without ties),
//! with it the required result of VQ6 by visible values (VQ15), and the comparison of 17.4 says it is admissible.

mod support;

use std::borrow::Cow;

use krummi::query::QueryTx;
use krummi::table::json::{Json, JsonRead, JsonStep};
use std::collections::BTreeMap;

use krummi::table::value::{ColumnType, Decimal, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, ElementKey, IndexDefinition, IndexElements, IndexKey, IndexMode, Schema,
    Store, StoreOptions, TableMode, VectorIndexDefinition, VectorIndexState, VectorMetric,
};
use krummi_query::{ExecuteOptions, Explain};
use support::{rows, s};

const SEED: u64 = 17;
const QUERIES: usize = 10_000;
const TABLES: usize = 12;

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// The constructs a generator draws: those of 17.1 and 17.2, also those of the text and JSON conditions PRD (17.3), or
/// those of the vectors in queries PRD (17.4). The constructs of 17.3 are drawn only with [`Constructs::TextJson`], and
/// those of 17.4 only with [`Constructs::Vectors`], so that the stream of the seed gives the queries of the others it
/// gave before them.
#[derive(Clone, Copy, PartialEq)]
enum Constructs {
    Base,
    TextJson,
    Vectors,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Big,
    Float,
    Text(Collation),
    Bytes,
    Json,
    Vector(VectorType),
}

struct TableSpec {
    name: String,
    /// Column 0 is the primary key, an `i64`.
    columns: Vec<(String, Kind)>,
    /// What the multi-entry indexes of the table bound with their first property.
    multi_entry: Vec<Bounded>,
    /// The vector column that the table's vector index is over, with its metric (17.4).
    vector_index: Option<(String, VectorMetric)>,
}

/// What a multi-entry index bounds with its first property: an `any` over `column`, at `l` or over the whole column,
/// whose `where` bounds the property `property` read as `ty` (TJ17).
struct Bounded {
    column: String,
    whole: bool,
    property: &'static str,
    ty: Ty,
}

fn column_type(kind: Kind) -> ColumnType {
    match kind {
        Kind::Int => ColumnType::I32,
        Kind::Big => ColumnType::I64,
        Kind::Float => ColumnType::F64,
        Kind::Text(_) => ColumnType::String,
        Kind::Bytes => ColumnType::Bytes,
        Kind::Json => ColumnType::Json,
        Kind::Vector(ty) => ColumnType::Vector(ty),
    }
}

const WORDS: [&str; 8] = ["a", "A", "b", "é", "E", "ab", "z", ""];

const COLLATIONS: [Collation; 3] = [Collation::Binary, Collation::Ci, Collation::CiAi];

/// The texts of 17.3, in `string` columns and in documents: case, accents, `ß`, a decomposed form, and the wildcards and
/// the escape of `like` (TJ2, TJ3).
const TEXTS: [&str; 14] = [
    "Jose", "Josefa", "JOSE", "josé", "JOSÉ", "Straße", "strasse", "STRASSE", "e\u{301}", "é",
    "a%b", "a_b", "a\\b", "",
];

/// The prefixes of `prefix` (TJ2).
const PREFIXES: [&str; 12] = [
    "", "Jo", "jos", "JOSÉ", "José", "stra", "Str", "e", "é", "a%", "a\\", "zz",
];

/// Valid patterns of `like` (TJ3): with `%`, `_`, escapes, several `%` and no wildcard.
const PATTERNS: [&str; 19] = [
    "%", "", "Jo%", "jos_", "%e", "%a%", "_", "stra_e", "stra__e", "a\\%b", "a\\_b", "a\\\\b",
    "%\\%%", "J%s%", "%é%", "_b", "Jose", "%%", "j_s%",
];

/// Numbers of the documents, in different notations: `1`, `1.0`, `1e0` and `10e-1` are one value.
const NUMBERS: [&str; 12] = [
    "1", "1.0", "1e0", "10e-1", "-0", "0", "2", "2.5", "-3", "3e0", "100", "0.5e1",
];

/// Dates of the documents, two of them not in the form a `date` read takes.
const DATES: [&str; 4] = ["2024-05-06", "2024-05-07", "2024-13-01", "2024-5-6"];

const BYTES: [&[u8]; 6] = [&[], &[1], &[1, 2], &[2], &[1, 2, 3], &[255]];

fn value(rng: &mut Rng, kind: Kind, constructs: Constructs) -> Value<'static> {
    match kind {
        Kind::Int => Value::I32(rng.below(12) as i32 - 3),
        Kind::Big => Value::I64(rng.below(12) as i64 - 3),
        Kind::Float => rng
            .pick(&[
                Value::F64(-1.5),
                Value::F64(0.0),
                Value::F64(-0.0),
                Value::F64(2.25),
                Value::F64(f64::INFINITY),
                Value::F64(f64::NAN),
                Value::F64(7.0),
            ])
            .clone(),
        Kind::Text(_) => match constructs {
            Constructs::Base | Constructs::Vectors => s(rng.pick(&WORDS)),
            Constructs::TextJson => s(rng.pick(&TEXTS)),
        },
        Kind::Bytes => Value::Bytes(Cow::Borrowed(rng.pick(&BYTES))),
        Kind::Json => Value::Json(Json::new(document(rng))),
        Kind::Vector(ty) => vector_value(rng, ty, false),
    }
}

/// The JSON text of `text`, its characters that are not ASCII sometimes written as escapes.
fn json_string(rng: &mut Rng, text: &str) -> String {
    let escape = rng.chance(30);
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if escape && !c.is_ascii() => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn number(rng: &mut Rng) -> String {
    (*rng.pick(&NUMBERS)).to_owned()
}

fn text(rng: &mut Rng) -> String {
    let t = *rng.pick(&TEXTS);
    json_string(rng, t)
}

/// An object of `members`, in an order rotated at random: the order of its members is not its meaning (TJ9).
fn object(rng: &mut Rng, mut members: Vec<String>) -> String {
    if !members.is_empty() {
        let k = rng.below(members.len());
        members.rotate_left(k);
    }
    format!("{{{}}}", members.join(","))
}

/// An element of a generated array: mostly an object with a text `p`, a number `c` and an array of numbers `t`, each
/// sometimes missing or of another kind; sometimes a number or `null`.
fn element(rng: &mut Rng) -> String {
    match rng.below(10) {
        0 => number(rng),
        1 => "null".to_owned(),
        _ => {
            let mut members = Vec::new();
            if rng.chance(85) {
                let p = if rng.chance(90) {
                    text(rng)
                } else {
                    number(rng)
                };
                members.push(format!(r#""p":{p}"#));
            }
            if rng.chance(80) {
                members.push(format!(r#""c":{}"#, number(rng)));
            }
            if rng.chance(50) {
                let t: Vec<String> = (0..rng.below(4)).map(|_| number(rng)).collect();
                members.push(format!(r#""t":[{}]"#, t.join(",")));
            }
            object(rng, members)
        }
    }
}

fn array(rng: &mut Rng) -> String {
    let elements: Vec<String> = (0..rng.below(5)).map(|_| element(rng)).collect();
    format!("[{}]", elements.join(","))
}

/// A generated document: mostly an object with a number `a`, a text `s`, a boolean `b`, a date `d`, an object `o` and
/// an array `l`, each sometimes missing or of another kind; sometimes an array, a number or `null`.
fn document(rng: &mut Rng) -> String {
    match rng.below(20) {
        0 => "null".to_owned(),
        1 => number(rng),
        2 | 3 => array(rng),
        _ => {
            let mut members = Vec::new();
            if rng.chance(70) {
                let a = if rng.chance(90) {
                    number(rng)
                } else {
                    r#""1""#.to_owned()
                };
                members.push(format!(r#""a":{a}"#));
            }
            if rng.chance(70) {
                let t = if rng.chance(85) {
                    text(rng)
                } else {
                    number(rng)
                };
                members.push(format!(r#""s":{t}"#));
            }
            if rng.chance(50) {
                members.push(format!(r#""b":{}"#, rng.chance(50)));
            }
            if rng.chance(40) {
                members.push(format!(r#""d":"{}""#, rng.pick(&DATES)));
            }
            if rng.chance(50) {
                let o = if rng.chance(80) {
                    let (a, t) = (number(rng), text(rng));
                    object(rng, vec![format!(r#""a":{a}"#), format!(r#""s":{t}"#)])
                } else {
                    "[]".to_owned()
                };
                members.push(format!(r#""o":{o}"#));
            }
            if rng.chance(80) {
                members.push(format!(r#""l":{}"#, array(rng)));
            }
            object(rng, members)
        }
    }
}

/// A value of a `json` parameter: a number, a text, an element or an array of numbers; never JSON's `null`, which is the
/// parameter's null and no element of a list (TJ10).
fn json(rng: &mut Rng) -> Value<'static> {
    let text = match rng.below(5) {
        0 | 1 => number(rng),
        2 => text(rng),
        3 => match element(rng) {
            e if e == "null" => "{}".to_owned(),
            e => e,
        },
        _ => {
            let t: Vec<String> = (0..rng.below(3)).map(|_| number(rng)).collect();
            format!("[{}]", t.join(","))
        }
    };
    Value::Json(Json::new(text))
}

/// The type of an operand of 17.3: a column of that type, or the `read` of an extraction (TJ6), but `bytes`.
#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Text(Collation),
    Bytes,
    Bool,
    I64,
    U64,
    F64,
    Decimal,
    Date,
}

/// The types of a `read`.
const READS: [Ty; 9] = [
    Ty::Text(Collation::Binary),
    Ty::Text(Collation::Ci),
    Ty::Text(Collation::CiAi),
    Ty::Bool,
    Ty::I64,
    Ty::U64,
    Ty::F64,
    Ty::Decimal,
    Ty::Date,
];

/// The types of a `read` whose order ties only equal values, which a sort key of an exact result needs: not `ci` text.
const EXACT_ORDER: [Ty; 7] = [
    Ty::Bool,
    Ty::Text(Collation::Binary),
    Ty::I64,
    Ty::U64,
    Ty::F64,
    Ty::Decimal,
    Ty::Date,
];

/// The reads a `min` or `max` of a JSON extraction is generated with: the numeric and date ones of [`EXACT_ORDER`],
/// without `bool` and text.
const MIN_MAX_READS: [Ty; 5] = [Ty::I64, Ty::U64, Ty::F64, Ty::Decimal, Ty::Date];

/// The prefix of the names of the generated multi-entry indexes, `mx{at}` ([`multi_entry`]), which the coverage
/// counters look for in the planner's descriptions and in the explained plans.
const MULTI_ENTRY_PREFIX: &str = "mx";

fn collation_name(collation: Collation) -> &'static str {
    match collation {
        Collation::Binary => "binary",
        Collation::Ci => "ci",
        Collation::CiAi => "ci_ai",
    }
}

impl Ty {
    /// The `read` descriptor of the type.
    fn read(self) -> String {
        match self {
            Ty::Text(c) => format!(r#"{{"type":"string","collation":"{}"}}"#, collation_name(c)),
            Ty::Decimal => r#"{"type":"decimal","precision":10,"scale":2}"#.to_owned(),
            other => format!(r#"{{"type":"{}"}}"#, other.name()),
        }
    }

    /// The descriptor of a parameter of the type.
    fn param(self) -> String {
        match self {
            Ty::Text(_) => r#"{"type":"string"}"#.to_owned(),
            Ty::Decimal => self.read(),
            other => format!(r#"{{"type":"{}"}}"#, other.name()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Ty::Text(_) => "string",
            Ty::Bytes => "bytes",
            Ty::Bool => "bool",
            Ty::I64 => "i64",
            Ty::U64 => "u64",
            Ty::F64 => "f64",
            Ty::Decimal => "decimal",
            Ty::Date => "date",
        }
    }

    /// A value of the type, among those the documents and the columns hold.
    fn value(self, rng: &mut Rng) -> Value<'static> {
        match self {
            Ty::Text(_) => s(rng.pick(&TEXTS)),
            Ty::Bytes => Value::Bytes(Cow::Borrowed(rng.pick(&BYTES))),
            Ty::Bool => Value::Bool(rng.chance(50)),
            Ty::I64 => Value::I64(*rng.pick(&[-3, 0, 1, 2, 3, 5, 100])),
            Ty::U64 => Value::U64(*rng.pick(&[0, 1, 2, 3, 5, 100])),
            Ty::F64 => Value::F64(*rng.pick(&[-3.0, 0.0, -0.0, 0.5, 1.0, 2.5, 5.0, 100.0])),
            Ty::Decimal => Value::Decimal(Decimal {
                mantissa: *rng.pick(&[-300, 0, 50, 100, 250, 500]),
                scale: 2,
            }),
            // 2024-05-05 to 2024-05-07.
            Ty::Date => Value::Date(*rng.pick(&[19_848, 19_849, 19_850])),
        }
    }
}

/// Paths into the generated documents, each with the type of what is usually there; some are never there, or go through
/// something that is not an object or an array.
const PATHS: [(&str, Ty); 12] = [
    (r#"["a"]"#, Ty::I64),
    (r#"["a"]"#, Ty::F64),
    (r#"["s"]"#, Ty::Text(Collation::Ci)),
    (r#"["b"]"#, Ty::Bool),
    (r#"["d"]"#, Ty::Date),
    (r#"["o","a"]"#, Ty::Decimal),
    (r#"["o","s"]"#, Ty::Text(Collation::Binary)),
    (r#"["l",0,"p"]"#, Ty::Text(Collation::CiAi)),
    (r#"["l",1,"c"]"#, Ty::U64),
    (r#"["x"]"#, Ty::I64),
    (r#"["a","x"]"#, Ty::Text(Collation::Binary)),
    (r#"[0,"c"]"#, Ty::F64),
];

/// A generated row of a table of `columns`, with the primary key `id`.
fn row<'c>(
    rng: &mut Rng,
    columns: &'c [(String, Kind)],
    id: i64,
    constructs: Constructs,
) -> Vec<(&'c str, Value<'static>)> {
    let mut row = vec![("id", Value::I64(id))];
    for (name, kind) in &columns[1..] {
        let v = if rng.chance(15) {
            Value::Null
        } else {
            value(rng, *kind, constructs)
        };
        row.push((name.as_str(), v));
    }
    row
}

fn step(name: &str) -> JsonStep {
    JsonStep::Name(name.to_owned())
}

/// A multi-entry index `mx{at}` of the JSON column `column` of `columns` (TJ16): over the elements of `l`, or of the
/// whole column, keyed by `p` read as a text of a collation or `c` read as a number, sometimes followed by the other,
/// sometimes after an ordinary column, and sometimes including the JSON column; and what it bounds.
fn multi_entry(
    rng: &mut Rng,
    columns: &[(String, Kind)],
    at: usize,
    column: &str,
) -> (IndexDefinition, Bounded) {
    let mut ordinary = Vec::new();
    if rng.chance(30) {
        let (other, kind) = &columns[1 + rng.below(columns.len() - 1)];
        if matches!(kind, Kind::Text(_) | Kind::Big | Kind::Bytes) {
            ordinary.push(IndexKey::new(other.clone()));
        }
    }
    let path = if rng.chance(80) {
        vec![step("l")]
    } else {
        Vec::new()
    };
    let collation = *rng.pick(&COLLATIONS);
    let text = ElementKey::new(vec![step("p")], JsonRead::String(collation));
    let (read, ty) = if rng.chance(70) {
        (JsonRead::I64, Ty::I64)
    } else {
        (JsonRead::F64, Ty::F64)
    };
    let number = ElementKey::new(vec![step("c")], read);
    let whole = path.is_empty();
    let (mut keys, bounded) = if rng.chance(65) {
        let bounded = Bounded {
            column: column.to_owned(),
            whole,
            property: "p",
            ty: Ty::Text(collation),
        };
        (vec![text, number], bounded)
    } else {
        let bounded = Bounded {
            column: column.to_owned(),
            whole,
            property: "c",
            ty,
        };
        (vec![number, text], bounded)
    };
    if rng.chance(50) {
        keys.pop();
    }
    if rng.chance(30) {
        keys[0] = keys[0].clone().descending();
    }
    if rng.chance(30) {
        keys[0] = keys[0].clone().nulls_last();
    }
    let definition = IndexDefinition::new(format!("{MULTI_ENTRY_PREFIX}{at}"), ordinary)
        .with_elements(IndexElements::new(column, path, keys));
    if rng.chance(30) {
        (definition.with_included(&[column]), bounded)
    } else {
        (definition, bounded)
    }
}

/// A store with the generated tables, their indexes and rows.
fn build(rng: &mut Rng, constructs: Constructs) -> (Store, Vec<TableSpec>) {
    if constructs == Constructs::Vectors {
        return build_vectors(rng);
    }
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let mut specs = Vec::new();
    for t in 0..TABLES {
        let mut columns = vec![("id".to_owned(), Kind::Big)];
        for c in 0..2 + rng.below(4) {
            let kind = match constructs {
                Constructs::Base => *rng.pick(&[
                    Kind::Int,
                    Kind::Big,
                    Kind::Float,
                    Kind::Text(Collation::Binary),
                    Kind::Text(Collation::Ci),
                    Kind::Text(Collation::CiAi),
                ]),
                Constructs::Vectors => unreachable!("built by build_vectors"),
                // Every table of 17.3 has a JSON column.
                Constructs::TextJson if c == 0 => Kind::Json,
                Constructs::TextJson => *rng.pick(&[
                    Kind::Big,
                    Kind::Text(Collation::Binary),
                    Kind::Text(Collation::Ci),
                    Kind::Text(Collation::CiAi),
                    Kind::Bytes,
                    Kind::Json,
                ]),
            };
            columns.push((format!("c{c}"), kind));
        }
        let schema = Schema::new(
            columns
                .iter()
                .enumerate()
                .map(|(i, (name, kind))| {
                    let column = Column::new(name.clone(), column_type(*kind));
                    let column = if i == 0 { column.not_null() } else { column };
                    match kind {
                        Kind::Text(c) => column.with_collation(*c),
                        _ => column,
                    }
                })
                .collect(),
            &["id"],
        );
        let name = format!("t{t}");
        let table = write
            .open_table_with(&name, TableMode::CreateNew(&schema))
            .unwrap();
        for id in 0..(20 + rng.below(120)) as i64 {
            write
                .insert_row(&table, &row(rng, &columns, id, constructs))
                .unwrap();
        }
        for i in 0..rng.below(4) {
            let keys = 1 + rng.below(2);
            let mut key = Vec::new();
            for _ in 0..keys {
                let (name, _) = &columns[1 + rng.below(columns.len() - 1)];
                if key.iter().any(|k: &IndexKey| &k.column == name) {
                    continue;
                }
                let mut k = IndexKey::new(name.clone());
                if rng.chance(40) {
                    k = k.descending();
                }
                if rng.chance(40) {
                    k = k.nulls_last();
                }
                key.push(k);
            }
            let mut definition = IndexDefinition::new(format!("ix{i}"), key);
            if rng.chance(40) {
                let (name, _) = &columns[1 + rng.below(columns.len() - 1)];
                if !definition.key.iter().any(|k| &k.column == name) {
                    definition = definition.with_included(&[name]);
                }
            }
            // A repeated key is refused, and so is, in 17.3, a key over a JSON column.
            let _ = write.create_index(&table, &definition, IndexMode::CreateNew);
        }
        let mut bounded = Vec::new();
        if constructs == Constructs::TextJson {
            for (at, (column, kind)) in columns.iter().enumerate() {
                if *kind == Kind::Json && rng.chance(80) {
                    let (definition, bounds) = multi_entry(rng, &columns, at, column);
                    write
                        .create_index(&table, &definition, IndexMode::CreateNew)
                        .unwrap();
                    bounded.push(bounds);
                }
            }
        }
        specs.push(TableSpec {
            name,
            columns,
            multi_entry: bounded,
            vector_index: None,
        });
    }
    write.commit().unwrap();
    match constructs {
        Constructs::Base => {
            if rng.chance(50) {
                store.analyze(&specs[0].name, None).unwrap();
            }
        }
        // The statistics of the entries of the multi-entry indexes, for the planner's costs (TJ23).
        Constructs::TextJson | Constructs::Vectors => {
            for spec in &specs {
                if rng.chance(50) {
                    store.analyze(&spec.name, None).unwrap();
                }
            }
        }
    }
    (store, specs)
}

/// The type descriptor of a parameter for a column, sometimes of another type of its family.
fn param_type(rng: &mut Rng, kind: Kind) -> (&'static str, Kind) {
    match kind {
        Kind::Int | Kind::Big => {
            if rng.chance(50) {
                ("i64", Kind::Big)
            } else {
                ("i32", Kind::Int)
            }
        }
        Kind::Float => ("f64", Kind::Float),
        Kind::Text(c) => ("string", Kind::Text(c)),
        Kind::Bytes => ("bytes", Kind::Bytes),
        Kind::Json => ("json", Kind::Json),
        Kind::Vector(_) => unreachable!("a vector parameter is declared with its descriptor"),
    }
}

/// A generated query: its document and its arguments; for one with `nearest`, how its results are judged; the
/// constructs of 17.4 it has, and the positions of the distances among its result columns.
struct Generated {
    doc: String,
    args: Vec<Arg>,
    ordered: bool,
    nearest: Option<NearestCheck>,
    tags: Vec<&'static str>,
    distances: Vec<usize>,
}

enum Arg {
    Scalar(Value<'static>),
    List(Option<Vec<Value<'static>>>),
}

struct Builder<'r> {
    rng: &'r mut Rng,
    constructs: Constructs,
    params: Vec<String>,
    args: Vec<Arg>,
    /// The constructs of 17.4 the query has, counted by [`Reached`].
    tags: Vec<&'static str>,
}

impl Builder<'_> {
    fn scalar(&mut self, kind: Kind) -> usize {
        let (ty, value_kind) = param_type(self.rng, kind);
        let v = if self.rng.chance(8) {
            Value::Null
        } else {
            match (value_kind, self.rng.chance(10)) {
                // Values beyond the column's: 300 against an i32 is beyond nothing, so take large ones too.
                (Kind::Big, true) => Value::I64(i64::from(i32::MAX) + 1),
                _ => value(self.rng, value_kind, self.constructs),
            }
        };
        let v = match (ty, v) {
            ("i32", Value::I64(x)) => Value::I32(x as i32),
            ("i64", Value::I32(x)) => Value::I64(i64::from(x)),
            (_, v) => v,
        };
        self.params.push(format!(r#"{{"type":"{ty}"}}"#));
        self.args.push(Arg::Scalar(v));
        self.params.len() - 1
    }

    fn list(&mut self, kind: Kind) -> usize {
        let (ty, value_kind) = param_type(self.rng, kind);
        let list = if self.rng.chance(5) {
            None
        } else {
            let n = self.rng.below(5);
            Some(
                (0..n)
                    .map(
                        |_| match (ty, value(self.rng, value_kind, self.constructs)) {
                            ("i32", Value::I64(x)) => Value::I32(x as i32),
                            ("i64", Value::I32(x)) => Value::I64(i64::from(x)),
                            (_, v) => v,
                        },
                    )
                    .collect(),
            )
        };
        self.params
            .push(format!(r#"{{"type":"list","element":{{"type":"{ty}"}}}}"#));
        self.args.push(Arg::List(list));
        self.params.len() - 1
    }

    fn predicate(&mut self, table: &TableSpec, depth: usize) -> String {
        if self.constructs == Constructs::TextJson
            && depth == 0
            && !table.multi_entry.is_empty()
            && self.rng.chance(30)
        {
            return self.bounding(table);
        }
        let r = self.rng.below(10);
        if depth < 3 && r < 3 {
            let op = if r == 0 { "or" } else { "and" };
            let n = 2 + self.rng.below(2);
            let args: Vec<String> = (0..n).map(|_| self.predicate(table, depth + 1)).collect();
            return format!(r#"{{"op":"{op}","args":[{}]}}"#, args.join(","));
        }
        if depth < 3 && r == 3 {
            return format!(
                r#"{{"op":"not","arg":{}}}"#,
                self.predicate(table, depth + 1)
            );
        }
        if self.constructs == Constructs::TextJson {
            return self.row_leaf(table, true);
        }
        let (col, kind) = self.rng.pick(&table.columns).clone();
        self.leaf(&col, kind)
    }

    /// A condition of 17.1 on the column `col` of `kind`.
    fn leaf(&mut self, col: &str, kind: Kind) -> String {
        match self.rng.below(8) {
            0 => format!(r#"{{"op":"is_null","col":"{col}"}}"#),
            1 => {
                let p = self.list(kind);
                format!(r#"{{"op":"in","col":"{col}","values":{{"param":{p}}}}}"#)
            }
            _ => {
                let op = self.rng.pick(&["eq", "lt", "le", "gt", "ge"]);
                let p = self.scalar(kind);
                format!(r#"{{"op":"{op}","col":"{col}","value":{{"param":{p}}}}}"#)
            }
        }
    }

    /// A parameter declared as `descriptor` with the value `v`.
    fn param(&mut self, descriptor: String, v: Value<'static>) -> usize {
        self.params.push(descriptor);
        self.args.push(Arg::Scalar(v));
        self.params.len() - 1
    }

    /// A list parameter of elements declared as `element`, with `n` values of `value`, or null.
    fn list_param(&mut self, element: String, value: impl Fn(&mut Rng) -> Value<'static>) -> usize {
        let list = if self.rng.chance(5) {
            None
        } else {
            let n = self.rng.below(5);
            Some((0..n).map(|_| value(self.rng)).collect())
        };
        self.params
            .push(format!(r#"{{"type":"list","element":{element}}}"#));
        self.args.push(Arg::List(list));
        self.params.len() - 1
    }

    /// A parameter of `ty`, sometimes null.
    fn param_of(&mut self, ty: Ty) -> usize {
        let v = if self.rng.chance(8) {
            Value::Null
        } else {
            ty.value(self.rng)
        };
        self.param(ty.param(), v)
    }

    /// A `string` parameter of one of `texts`, sometimes null; with `long`, sometimes longer than a key (TJ2, IC7).
    fn text_param(&mut self, texts: &[&str], long: bool) -> usize {
        let v = if self.rng.chance(8) {
            Value::Null
        } else if long && self.rng.chance(3) {
            s(&format!("Jos{}", "é".repeat(1_100)))
        } else {
            s(self.rng.pick(texts))
        };
        self.param(Ty::Text(Collation::Binary).param(), v)
    }

    /// An operation on `operand` of `ty`: a comparison, `in` or `is_null`; on a text also `prefix` and `like`, and on
    /// bytes `prefix` (TJ2, TJ3, TJ8).
    fn typed(&mut self, operand: &str, ty: Ty) -> String {
        let choices = match ty {
            Ty::Text(_) => 12,
            Ty::Bytes => 10,
            _ => 8,
        };
        match self.rng.below(choices) {
            0 => format!(r#"{{"op":"is_null",{operand}}}"#),
            1 => {
                let p = self.list_param(ty.param(), move |rng| ty.value(rng));
                format!(r#"{{"op":"in",{operand},"values":{{"param":{p}}}}}"#)
            }
            8 | 9 => {
                let p = match ty {
                    Ty::Bytes => self.param_of(Ty::Bytes),
                    _ => self.text_param(&PREFIXES, true),
                };
                format!(r#"{{"op":"prefix",{operand},"value":{{"param":{p}}}}}"#)
            }
            10 | 11 => {
                let p = self.text_param(&PATTERNS, false);
                format!(r#"{{"op":"like",{operand},"value":{{"param":{p}}}}}"#)
            }
            _ => {
                let op = self.rng.pick(&["eq", "lt", "le", "gt", "ge"]);
                let p = self.param_of(ty);
                format!(r#"{{"op":"{op}",{operand},"value":{{"param":{p}}}}}"#)
            }
        }
    }

    /// `eq` or `in` on the JSON operand `operand`, with `json` parameters (TJ8, TJ9, TJ10).
    fn json_equality(&mut self, operand: &str) -> String {
        if self.rng.chance(30) {
            let p = self.list_param(r#"{"type":"json"}"#.to_owned(), json);
            format!(r#"{{"op":"in",{operand},"values":{{"param":{p}}}}}"#)
        } else {
            let v = if self.rng.chance(8) {
                Value::Null
            } else {
                json(self.rng)
            };
            let p = self.param(r#"{"type":"json"}"#.to_owned(), v);
            format!(r#"{{"op":"eq",{operand},"value":{{"param":{p}}}}}"#)
        }
    }

    /// A typed extraction of the JSON column `col`: a path of [`PATHS`] or none, read as the type usually there or as
    /// another; its operand's members and its type.
    fn extraction(&mut self, col: &str) -> (String, Ty) {
        let (path, usual) = *self.rng.pick(&PATHS);
        let ty = if self.rng.chance(60) {
            usual
        } else {
            *self.rng.pick(&READS)
        };
        let path = if self.rng.chance(85) {
            format!(r#","path":{path}"#)
        } else {
            String::new()
        };
        (format!(r#""col":"{col}"{path},"read":{}"#, ty.read()), ty)
    }

    /// A condition of 17.3 on a column of `table`; with `quantifiers`, also `any` and `all`.
    fn row_leaf(&mut self, table: &TableSpec, quantifiers: bool) -> String {
        let (col, kind) = self.rng.pick(&table.columns).clone();
        let operand = format!(r#""col":"{col}""#);
        match kind {
            Kind::Json => self.json_leaf(table, &col, quantifiers),
            Kind::Big => self.typed(&operand, Ty::I64),
            Kind::Text(c) => self.typed(&operand, Ty::Text(c)),
            Kind::Bytes => self.typed(&operand, Ty::Bytes),
            Kind::Int | Kind::Float => self.leaf(&col, kind),
            Kind::Vector(_) => unreachable!("the tables of 17.3 have no vector columns"),
        }
    }

    /// A condition on the JSON column `col`: `exists`, `is_null`, equality of JSON values, an operation on a typed
    /// extraction, or, with `quantifiers`, `any` or `all`.
    fn json_leaf(&mut self, table: &TableSpec, col: &str, quantifiers: bool) -> String {
        let path = self.rng.pick(&PATHS).0;
        match self.rng.below(if quantifiers { 10 } else { 7 }) {
            0 => format!(r#"{{"op":"exists","col":"{col}","path":{path}}}"#),
            1 => {
                let path = if self.rng.chance(50) {
                    format!(r#","path":{path}"#)
                } else {
                    String::new()
                };
                format!(r#"{{"op":"is_null","col":"{col}"{path}}}"#)
            }
            2 => self.json_equality(&format!(r#""col":"{col}""#)),
            3 => self.json_equality(&format!(r#""col":"{col}","path":{path}"#)),
            4..=6 => {
                let (operand, ty) = self.extraction(col);
                self.typed(&operand, ty)
            }
            _ => self.quantifier(table, col),
        }
    }

    /// An `any` that a multi-entry index of `table` can bound (TJ17): its `where`, or a branch of it, bounds the index's
    /// first property; sometimes with other conditions of the row.
    fn bounding(&mut self, table: &TableSpec) -> String {
        let target = self.rng.pick(&table.multi_entry);
        let (column, ty) = (target.column.clone(), target.ty);
        let path = if target.whole { "" } else { r#","path":["l"]"# };
        let operand = format!(r#""elem":["{}"],"read":{}"#, target.property, ty.read());
        let mut condition = self.typed(&operand, ty);
        if self.rng.chance(40) {
            let other = self.condition(table, 1);
            condition = format!(r#"{{"op":"and","args":[{condition},{other}]}}"#);
        }
        let any = format!(r#"{{"op":"any","col":"{column}"{path},"where":{condition}}}"#);
        if self.rng.chance(40) {
            let other = self.predicate(table, 1);
            format!(r#"{{"op":"and","args":[{any},{other}]}}"#)
        } else {
            any
        }
    }

    /// `any` or `all` over an array of the JSON column `col` (TJ11): mostly `l`; sometimes the whole column, something
    /// that is not an array, a path that is not there, or the numbers of an element.
    fn quantifier(&mut self, table: &TableSpec, col: &str) -> String {
        let op = if self.rng.chance(60) { "any" } else { "all" };
        let path = match self.rng.below(20) {
            0..=13 => r#","path":["l"]"#,
            14..=16 => "",
            17 => r#","path":["o"]"#,
            18 => r#","path":["x"]"#,
            _ => r#","path":["l",0,"t"]"#,
        };
        let condition = self.condition(table, 0);
        format!(r#"{{"op":"{op}","col":"{col}"{path},"where":{condition}}}"#)
    }

    /// The `where` of a quantifier (TJ11): conditions on the properties of its element with `elem`, on the element
    /// itself, a nested quantifier over the element's `t`, and conditions of the row.
    fn condition(&mut self, table: &TableSpec, depth: usize) -> String {
        let r = self.rng.below(10);
        if depth < 2 && r < 2 {
            let op = if r == 0 { "or" } else { "and" };
            let args: Vec<String> = (0..2).map(|_| self.condition(table, depth + 1)).collect();
            return format!(r#"{{"op":"{op}","args":[{}]}}"#, args.join(","));
        }
        if depth < 2 && r == 2 {
            return format!(
                r#"{{"op":"not","arg":{}}}"#,
                self.condition(table, depth + 1)
            );
        }
        match self.rng.below(9) {
            0 | 1 => {
                let ty = Ty::Text(*self.rng.pick(&COLLATIONS));
                self.typed(&format!(r#""elem":["p"],"read":{}"#, ty.read()), ty)
            }
            2 | 3 => {
                let ty = if self.rng.chance(70) {
                    Ty::I64
                } else {
                    Ty::F64
                };
                self.typed(&format!(r#""elem":["c"],"read":{}"#, ty.read()), ty)
            }
            4 => {
                let elem = self.rng.pick(&[r#"["p"]"#, r#"["c"]"#, r#"["t"]"#, "[0]"]);
                format!(r#"{{"op":"exists","elem":{elem}}}"#)
            }
            5 => self.typed(&format!(r#""elem":[],"read":{}"#, Ty::I64.read()), Ty::I64),
            6 => {
                let elem = self.rng.pick(&[r#"["p"]"#, "[]"]);
                self.json_equality(&format!(r#""elem":{elem}"#))
            }
            7 if depth < 2 => {
                let op = if self.rng.chance(50) { "any" } else { "all" };
                let number = format!(r#""elem":[],"read":{}"#, Ty::I64.read());
                let inner = self.typed(&number, Ty::I64);
                format!(r#"{{"op":"{op}","elem":["t"],"where":{inner}}}"#)
            }
            _ => self.row_leaf(table, false),
        }
    }

    /// The members of an extraction of the JSON column `col` for the projection, a sort key or an aggregate (TJ13): a
    /// path of [`PATHS`] and a `read` of `reads` (none when `reads` is empty), or only the `read`.
    fn item(&mut self, col: &str, reads: &[Ty]) -> String {
        let (path, _) = *self.rng.pick(&PATHS);
        if reads.is_empty() {
            return format!(r#""col":"{col}","path":{path}"#);
        }
        let read = self.rng.pick(reads).read();
        if self.rng.chance(85) {
            format!(r#""col":"{col}","path":{path},"read":{read}"#)
        } else {
            format!(r#""col":"{col}","read":{read}"#)
        }
    }

    /// `"desc"` and `"nulls"` of a sort key.
    fn order(&mut self) -> String {
        let desc = self.rng.chance(50);
        let nulls = if self.rng.chance(50) { "first" } else { "last" };
        format!(r#""desc":{desc},"nulls":"{nulls}""#)
    }
}

fn generate(rng: &mut Rng, table: &TableSpec, constructs: Constructs) -> Generated {
    if constructs == Constructs::Vectors {
        return generate_vectors(rng, table);
    }
    let mut b = Builder {
        rng,
        constructs,
        params: Vec::new(),
        args: Vec::new(),
        tags: Vec::new(),
    };
    let mut node = r#"{"op":"scan"}"#.to_owned();
    if b.rng.chance(85) {
        let predicate = b.predicate(table, 0);
        node = format!(r#"{{"op":"filter","predicate":{predicate},"input":{node}}}"#);
    }
    let mut ordered = false;
    if b.rng.chance(20) {
        let mut aggregates = vec![r#"{"fn":"count","as":"n"}"#.to_owned()];
        for (i, (col, kind)) in table.columns.iter().enumerate() {
            if !b.rng.chance(50) {
                continue;
            }
            if *kind == Kind::Json {
                // count of any extraction, min and max of an exactly ordered read, sum and avg of a numeric one.
                let f = *b.rng.pick(&["count", "min", "max", "sum", "avg"]);
                let reads: &[Ty] = match f {
                    "count" if b.rng.chance(30) => &[],
                    "count" => &READS,
                    "min" | "max" => &MIN_MAX_READS,
                    _ => &[Ty::I64, Ty::F64, Ty::Decimal],
                };
                let item = b.item(col, reads);
                aggregates.push(format!(r#"{{"fn":"{f}",{item},"as":"a{i}"}}"#));
                continue;
            }
            let f = match kind {
                Kind::Text(_) | Kind::Bytes => *b.rng.pick(&["count", "min", "max"]),
                _ => *b.rng.pick(&["count", "min", "max", "sum", "avg"]),
            };
            // min and max of ci text give any row's text with the extreme folded form: compare counts only.
            let f = if matches!(kind, Kind::Text(Collation::Ci | Collation::CiAi)) {
                "count"
            } else {
                f
            };
            aggregates.push(format!(r#"{{"fn":"{f}","col":"{col}","as":"a{i}"}}"#));
        }
        node = format!(
            r#"{{"op":"aggregate","aggregates":[{}],"input":{node}}}"#,
            aggregates.join(",")
        );
    } else {
        if b.rng.chance(60) {
            ordered = true;
            let mut keys = Vec::new();
            for (col, kind) in &table.columns[1..] {
                if !b.rng.chance(40) {
                    continue;
                }
                match kind {
                    // ci text sorts by its folded form: ties between texts of one form come back in any order.
                    Kind::Text(Collation::Ci | Collation::CiAi) => {}
                    Kind::Json => {
                        let item = b.item(col, &EXACT_ORDER);
                        let order = b.order();
                        keys.push(format!("{{{item},{order}}}"));
                    }
                    _ => {
                        let order = b.order();
                        keys.push(format!(r#"{{"col":"{col}",{order}}}"#));
                    }
                }
            }
            let desc = b.rng.chance(30);
            keys.push(format!(r#"{{"col":"id","desc":{desc}}}"#));
            node = format!(
                r#"{{"op":"sort","keys":[{}],"input":{node}}}"#,
                keys.join(",")
            );
        }
        if b.rng.chance(40) {
            let count = b.params.len();
            b.params.push(r#"{"type":"u64"}"#.to_owned());
            b.args.push(Arg::Scalar(Value::U64(b.rng.below(30) as u64)));
            let offset = if b.rng.chance(50) {
                let p = b.params.len();
                b.params.push(r#"{"type":"u64"}"#.to_owned());
                b.args.push(Arg::Scalar(Value::U64(b.rng.below(10) as u64)));
                format!(r#","offset":{{"param":{p}}}"#)
            } else {
                String::new()
            };
            // A limit without a sort keeps any rows of the result: compare it only when sorted.
            if ordered {
                node = format!(
                    r#"{{"op":"limit","count":{{"param":{count}}}{offset},"input":{node}}}"#
                );
            } else {
                b.params.truncate(count);
                b.args.truncate(count);
            }
        }
        if b.rng.chance(50) {
            let mut cols = Vec::new();
            for (i, (col, kind)) in table.columns.iter().enumerate() {
                if !b.rng.chance(60) {
                    continue;
                }
                if *kind == Kind::Json && b.rng.chance(60) {
                    let reads: &[Ty] = if b.rng.chance(30) { &[] } else { &READS };
                    let item = b.item(col, reads);
                    cols.push(format!(r#"{{{item},"as":"x{i}"}}"#));
                } else {
                    cols.push(format!(r#""{col}""#));
                }
            }
            if cols.is_empty() {
                cols.push(r#""id""#.to_owned());
            }
            node = format!(
                r#"{{"op":"project","columns":[{}],"input":{node}}}"#,
                cols.join(",")
            );
        }
    }
    let version = match constructs {
        Constructs::Base => "query/1",
        Constructs::TextJson => "query/1.1",
        Constructs::Vectors => "query/1.2",
    };
    Generated {
        doc: format!(
            r#"{{"krummi":"{version}","table":"{}","params":[{}],"root":{node}}}"#,
            table.name,
            b.params.join(",")
        ),
        args: b.args,
        ordered,
        nearest: None,
        tags: Vec::new(),
        distances: Vec::new(),
    }
}

/// Values compared as results: floats by their bits after `-0` and NaN are made one.
fn canonical(rows: Vec<Vec<Value<'static>>>) -> Vec<String> {
    rows.into_iter()
        .map(|r| {
            r.into_iter()
                .map(|v| match v {
                    Value::F64(f) if f.is_nan() => "NaN".to_owned(),
                    Value::F64(f) => format!("{:?}", f + 0.0),
                    v => format!("{v:?}"),
                })
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect()
}

/// What the comparisons of [`QUERIES`] generated queries reached.
#[derive(Debug, Default)]
struct Reached {
    /// The paths compared with the reference path.
    alternatives: usize,
    /// The queries for which the planner chose a keyed path.
    chosen_keyed: usize,
    /// The queries for which the planner considered a multi-entry index, and those for which it chose one.
    multi_entry_considered: usize,
    multi_entry_chosen: usize,
    /// The constructs of 17.4 the queries had, by their tags (see [`generate_vectors`]).
    tags: BTreeMap<&'static str, usize>,
    /// The executions of a `nearest` that took the approximate path, as their cursors said (VQ11).
    approximate: usize,
    /// The distances of the reference paths' rows that were null, and the rows whose distance ties with the one before.
    null_distances: usize,
    ties: usize,
    /// The comparisons of 17.4 that found a query with a permitted `nearest` admissible (VQ15).
    admissible: usize,
}

impl Reached {
    /// The generator reaches the keyed paths: most queries have alternatives, and the planner chooses some.
    fn assert_keyed(&self) {
        assert!(self.alternatives > QUERIES / 2, "{self:?}");
        assert!(self.chosen_keyed > QUERIES / 20, "{self:?}");
    }

    /// The generator of 17.3 also reaches the multi-entry indexes, and the planner chooses some (TJ17).
    fn assert_multi_entry(&self) {
        assert!(self.multi_entry_considered > QUERIES / 20, "{self:?}");
        assert!(self.multi_entry_chosen > QUERIES / 50, "{self:?}");
    }

    /// The generator of 17.4 reaches each of its constructs (VQ17): distances with each metric, over columns of each
    /// element, with and without the cosine metric, in thresholds, sort keys, projections and aggregates; `nearest`
    /// with and without the permission, the approximate path, null distances and ties; and the comparison of 17.4
    /// judged the queries with a permitted `nearest`.
    fn assert_vectors(&self) {
        for tag in [
            "l2",
            "dot",
            "cosine",
            "hamming",
            "f32",
            "f16",
            "i8",
            "bit",
            "cosine_column",
            "threshold",
            "sort_key",
            "projection",
            "aggregate",
            "nearest_exact",
            "nearest_permitted",
            "null_query_vector",
        ] {
            let n = self.tags.get(tag).copied().unwrap_or(0);
            assert!(n > QUERIES / 100, "{tag}: {self:?}");
        }
        assert!(self.approximate > QUERIES / 50, "{self:?}");
        assert!(self.null_distances > QUERIES / 100, "{self:?}");
        assert!(self.ties > QUERIES / 100, "{self:?}");
        assert_eq!(self.admissible, self.tags["nearest_permitted"], "{self:?}");
        assert!(self.alternatives > QUERIES / 10, "{self:?}");
        assert!(self.chosen_keyed > QUERIES / 100, "{self:?}");
    }

    /// Counts the null distances and the ties of distance among `rows`, at the result positions `distances`.
    fn distance_rows(&mut self, rows: &[Vec<Value<'static>>], distances: &[usize]) {
        for &at in distances {
            self.null_distances += rows.iter().filter(|r| r[at] == Value::Null).count();
            self.ties += (rows.windows(2))
                .filter(|w| w[0][at] != Value::Null && w[0][at] == w[1][at])
                .count();
        }
    }
}

#[test]
fn ac_cs1_every_alternative_of_generated_queries_is_admissible() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng, Constructs::Base);
    let read = store.read().unwrap();
    compare(&mut rng, &specs, &read, Constructs::Base).assert_keyed();
}

/// AC-CS1 with the constructs of 17.3 (TJ22, AC-TJ17).
#[test]
fn ac_tj17_every_alternative_of_generated_queries_with_text_and_json_conditions_is_admissible() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng, Constructs::TextJson);
    let read = store.read().unwrap();
    let reached = compare(&mut rng, &specs, &read, Constructs::TextJson);
    reached.assert_keyed();
    reached.assert_multi_entry();
}

/// The comparisons of [`compare`] in a write that deleted, replaced and added rows of every table.
fn compare_after_changes(constructs: Constructs) -> Reached {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng, constructs);
    let mut write = store.write().unwrap();
    for spec in &specs {
        let table = write.open_table(&spec.name).unwrap();
        for id in 0..180i64 {
            if rng.chance(20) {
                write.delete_row(&table, &[Value::I64(id)]).unwrap();
            } else if rng.chance(30) {
                let row = row(&mut rng, &spec.columns, id, constructs);
                write.upsert_row(&table, &row).unwrap();
            }
        }
    }
    compare(&mut rng, &specs, &write, constructs)
}

/// AC-CF1 of the one-row cursor PRD: the same in a write that deleted, replaced and added rows of every table.
#[test]
fn ac_cf1_every_alternative_of_generated_queries_is_admissible_in_a_write_after_its_changes() {
    compare_after_changes(Constructs::Base).assert_keyed();
}

/// AC-CF1 with the constructs of 17.3: the multi-entry indexes the plans read hold the entries of the write's own rows
/// (TJ16, AC-TJ17).
#[test]
fn ac_tj17_every_alternative_of_generated_queries_with_text_and_json_conditions_is_admissible_in_a_write()
 {
    let reached = compare_after_changes(Constructs::TextJson);
    reached.assert_keyed();
    reached.assert_multi_entry();
}

/// Compares, in `tx`, every alternative of [`QUERIES`] generated queries of `constructs` with their reference path.
fn compare(
    rng: &mut Rng,
    specs: &[TableSpec],
    tx: &dyn QueryTx,
    constructs: Constructs,
) -> Reached {
    let mut reached = Reached::default();
    let mut generated = 0;
    while generated < QUERIES {
        let table = &specs[rng.below(specs.len())];
        let g = generate(rng, table, constructs);
        let statement = match krummi_query::prepare(tx, &g.doc) {
            Ok(statement) => statement,
            // A parameter declared and not used, when a limit was dropped, is not a query to compare.
            Err(error)
                if error
                    .query()
                    .is_some_and(|q| q.code == Some(krummi::DocumentCode::UnusedParam)) =>
            {
                continue;
            }
            Err(error) => panic!("{error}: {}", g.doc),
        };
        generated += 1;
        let mut args = statement.args();
        set(&mut args, &g.args);
        let considered = statement.considered(tx, &args).unwrap();
        // An execution chooses the path the test hook's planning does, also when it skips the other candidates.
        assert_eq!(
            statement.chosen_position(tx, &args).unwrap(),
            considered.iter().position(|c| c.chosen),
            "{}",
            g.doc
        );
        if considered
            .iter()
            .any(|c| c.chosen && c.description != "full scan")
        {
            reached.chosen_keyed += 1;
        }
        let multi_entry = |c: &&krummi::query::Considered| {
            c.description
                .contains(&format!("index {MULTI_ENTRY_PREFIX}"))
        };
        if considered.iter().any(|c| multi_entry(&c)) {
            reached.multi_entry_considered += 1;
        }
        if considered.iter().any(|c| c.chosen && multi_entry(&c)) {
            reached.multi_entry_chosen += 1;
        }
        for tag in &g.tags {
            *reached.tags.entry(tag).or_default() += 1;
        }
        // The rows of an alternative, and whether its result was exact (VQ11).
        let run = |i: usize| {
            let mut cursor = statement
                .execute_alternative(tx, &args, &ExecuteOptions::default(), i)
                .unwrap_or_else(|e| panic!("{e}: alternative {i} of {}", g.doc));
            let raw = rows(&mut cursor);
            (raw, cursor.exact())
        };
        let ordered_rows = |raw| {
            let mut got = canonical(raw);
            if !g.ordered {
                got.sort();
            }
            got
        };
        let Some(nearest) = &g.nearest else {
            let (raw, _) = run(0);
            reached.distance_rows(&raw, &g.distances);
            let reference = ordered_rows(raw);
            for (i, c) in considered.iter().enumerate().skip(1) {
                reached.alternatives += 1;
                assert_eq!(
                    ordered_rows(run(i).0),
                    reference,
                    "alternative {i} ({}) of {}",
                    c.description,
                    g.doc
                );
            }
            continue;
        };
        // A `nearest` is judged on every path against the reference of VQ5, with the rule its permission gives.
        let expected = nearest.reference(tx, &g.args);
        for (i, c) in considered.iter().enumerate() {
            let (raw, exact) = run(i);
            if i == 0 {
                reached.distance_rows(&raw, &g.distances);
            } else {
                reached.alternatives += 1;
            }
            if exact == Some(false) {
                reached.approximate += 1;
            }
            nearest
                .judge(&expected, &g.args, &canonical(raw))
                .unwrap_or_else(|e| {
                    panic!("{e}: alternative {i} ({}) of {}", c.description, g.doc)
                });
        }
        if nearest.permitted {
            compared_admissible(tx, &statement, &args, &g.doc);
            reached.admissible += 1;
        }
    }
    reached
}

/// The comparison of 17.4 (PE16, VQ15) of the query `doc`, prepared as `statement`, with itself, both executed with
/// `args`: admissible, so the query, Q, gives the required result of VQ6 against the reference R, and so does C.
fn compared_admissible(
    tx: &dyn QueryTx,
    statement: &krummi_query::Statement,
    args: &krummi_query::Args,
    doc: &str,
) {
    let explained = krummi_query::explain(tx, statement, Explain::WithValues(args))
        .unwrap_or_else(|e| panic!("{e}: {doc}"));
    let values = support::member(&explained, "args").unwrap_or("[]");
    let execution = format!(r#"{{"krummi":"execution/1.3","statement":{doc},"args":{values}}}"#);
    let comparison = krummi_query::compare(tx, &execution, &execution, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{e}: {execution}"));
    assert!(
        comparison.contains(r#""verdict":"admissible""#),
        "{comparison}: {execution}"
    );
}

/// Sets `values` as the arguments `args`.
fn set(args: &mut krummi_query::Args, values: &[Arg]) {
    for (i, a) in values.iter().enumerate() {
        match a {
            Arg::Scalar(v) => args.set(i, v.clone()).unwrap(),
            Arg::List(l) => args.set_list(i, l.clone()).unwrap(),
        }
    }
}

/// Values of the same types as `args`, drawn again: nulls stay nulls, and lists keep being lists. A text of 17.3 is a
/// valid pattern of `like`, which is also a text to compare and a prefix.
fn other_values(rng: &mut Rng, args: &[Arg], constructs: Constructs) -> Vec<Arg> {
    let mut other = |v: &Value<'static>| match v {
        Value::I32(_) => value(rng, Kind::Int, constructs),
        Value::I64(_) => value(rng, Kind::Big, constructs),
        Value::F64(_) => value(rng, Kind::Float, constructs),
        Value::String(_) => match constructs {
            Constructs::Base | Constructs::Vectors => {
                value(rng, Kind::Text(Collation::Binary), constructs)
            }
            Constructs::TextJson => s(rng.pick(&PATTERNS)),
        },
        Value::U64(_) => Value::U64(rng.below(30) as u64),
        Value::Bytes(_) => Ty::Bytes.value(rng),
        Value::Bool(_) => Ty::Bool.value(rng),
        Value::Decimal(_) => Ty::Decimal.value(rng),
        Value::Date(_) => Ty::Date.value(rng),
        Value::Json(_) => json(rng),
        v => v.clone(),
    };
    args.iter()
        .map(|a| match a {
            Arg::Scalar(v) => Arg::Scalar(other(v)),
            Arg::List(l) => Arg::List(l.as_ref().map(|l| l.iter().map(&mut other).collect())),
        })
        .collect()
}

/// What the explanations of [`QUERIES`] generated queries reached.
#[derive(Debug, Default)]
struct Explained {
    /// The plans with an `index_scan`.
    keyed: usize,
    /// The executions with other values that the reference path admits, which are compared.
    others: usize,
    /// The plans with an interval of `prefix` or `like_prefix`, and those that read a multi-entry index.
    text_ranges: usize,
    multi_entry: usize,
    /// The plans with a `nearest`, and those whose `nearest` goes through a vector index (VQ8).
    nearest: usize,
    vector_index: usize,
}

/// AC-PE2 over the queries of `constructs`: what their explanations reached.
fn explanations(constructs: Constructs) -> Explained {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng, constructs);
    let read = store.read().unwrap();
    let tx: &dyn QueryTx = &read;
    let canonical_rows = |cursor: krummi::Result<krummi_query::Cursor<'_>>, ordered: bool| {
        cursor.map(|mut cursor| {
            let mut got = canonical(rows(&mut cursor));
            if !ordered {
                got.sort();
            }
            got
        })
    };
    let options = ExecuteOptions::default();
    let mut generated = 0;
    let mut reached = Explained::default();
    while generated < QUERIES {
        let table = &specs[rng.below(specs.len())];
        let g = generate(&mut rng, table, constructs);
        let statement = match krummi_query::prepare(tx, &g.doc) {
            Ok(statement) => statement,
            Err(error)
                if error
                    .query()
                    .is_some_and(|q| q.code == Some(krummi::DocumentCode::UnusedParam)) =>
            {
                continue;
            }
            Err(error) => panic!("{error}: {}", g.doc),
        };
        generated += 1;
        let mut args = statement.args();
        set(&mut args, &g.args);
        let reference = |args: &krummi_query::Args| {
            canonical_rows(
                statement.execute_alternative(tx, args, &options, 0),
                g.ordered,
            )
        };
        // What the rows of a plan must be with the values `values`, set in `query_args`: those of the reference path, or
        // for a `nearest` those its judgment admits; the reference path's failure when it fails with them.
        let expected = |values: &[Arg], query_args: &krummi_query::Args| match &g.nearest {
            None => reference(query_args).map(Expected::Rows),
            Some(n) => n.try_reference(tx, values).map(Expected::Nearest),
        };
        let check = |expected: &Expected, values: &[Arg], got: Vec<String>| match expected {
            Expected::Rows(rows) => {
                if got == *rows {
                    Ok(())
                } else {
                    Err(format!("{got:?} instead of {rows:?}"))
                }
            }
            Expected::Nearest(rows) => g.nearest.as_ref().unwrap().judge(rows, values, &got),
        };
        let first = expected(&g.args, &args).unwrap_or_else(|e| panic!("{e}: {}", g.doc));
        for how in [Explain::WithoutValues, Explain::WithValues(&args)] {
            let doc = krummi_query::explain(tx, &statement, how)
                .unwrap_or_else(|e| panic!("{e}: {}", g.doc));
            let plan = support::member(&doc, "plan").unwrap();
            assert_eq!(
                krummi_query::validate(tx, plan).unwrap_or_else(|e| panic!("{e}: {doc}")),
                plan
            );
            if plan.contains("index_scan") {
                reached.keyed += 1;
            }
            if plan.contains(r#""prefix":{"param""#) || plan.contains(r#""like_prefix":{"param""#) {
                reached.text_ranges += 1;
            }
            if plan.contains(&format!(r#""index":"{MULTI_ENTRY_PREFIX}"#)) {
                reached.multi_entry += 1;
            }
            if plan.contains(r#""op":"nearest""#) {
                reached.nearest += 1;
            }
            if plan.contains(&format!(r#""index":"{VECTOR_INDEX}""#)) {
                reached.vector_index += 1;
            }
            let prepared = krummi_query::prepare(tx, plan).unwrap();
            let mut plan_args = prepared.args();
            set(&mut plan_args, &g.args);
            let got = canonical_rows(prepared.execute(tx, &plan_args, &options), g.ordered)
                .unwrap_or_else(|e| panic!("{e}: {doc}"));
            check(&first, &g.args, got).unwrap_or_else(|e| panic!("{e}: {doc}"));
            if matches!(how, Explain::WithoutValues) {
                let other = other_values(&mut rng, &g.args, constructs);
                let (mut query_args, mut plan_args) = (statement.args(), prepared.args());
                set(&mut query_args, &other);
                set(&mut plan_args, &other);
                if let Ok(expected) = expected(&other, &query_args) {
                    reached.others += 1;
                    let got = canonical_rows(prepared.execute(tx, &plan_args, &options), g.ordered)
                        .unwrap_or_else(|e| panic!("{e}: {doc}"));
                    check(&expected, &other, got)
                        .unwrap_or_else(|e| panic!("{e}: other values of {doc}"));
                }
            }
        }
    }
    reached
}

/// AC-PE2 (PE9 of the plans and explain PRD): the queries of AC-CS1, explained without values and with them; the plan
/// of each explanation, prepared in the same transaction, validates unchanged and, executed with the values it was
/// explained with, gives the rows of the reference path; that of the explanation without values, also with other
/// values.
#[test]
fn ac_pe2_the_plans_of_explanations_validate_unchanged_and_give_admissible_results() {
    let reached = explanations(Constructs::Base);
    // The explanations reach the indexes.
    assert!(reached.keyed > QUERIES / 20, "{reached:?}");
    // Nearly every query admits its other values (all of them with this seed): a failure that skipped them all would
    // show here.
    assert!(reached.others > QUERIES * 9 / 10, "{reached:?}");
}

/// AC-PE2 and AC-CS2 with the constructs of 17.3 (TJ14, TJ22): the plans Krummi writes for them, with intervals of
/// `prefix` and `like_prefix` and scans of multi-entry indexes, validate unchanged and give admissible results.
#[test]
fn ac_tj17_the_plans_of_explanations_of_text_and_json_conditions_validate_unchanged_and_give_admissible_results()
 {
    let reached = explanations(Constructs::TextJson);
    assert!(reached.keyed > QUERIES / 20, "{reached:?}");
    assert!(reached.text_ranges > QUERIES / 100, "{reached:?}");
    assert!(reached.multi_entry > QUERIES / 50, "{reached:?}");
    assert!(reached.others > QUERIES * 9 / 10, "{reached:?}");
}

/// The name of the vector index of a generated table of 17.4.
const VECTOR_INDEX: &str = "vx";

/// The threshold of VI6 of the store of 17.4, lowered from the measured one so that a search through a vector index of
/// the small generated tables takes the approximate path when more rows than this pass (AC-VI6's hook).
const VECTOR_THRESHOLD: u64 = 5;

/// The types of the vector columns of 17.4: each element, `f32` also with the cosine metric (N4); `bit` of 16 bits.
const VECTOR_TYPES: [VectorType; 5] = [
    VectorType {
        element: VectorElement::F32,
        dimension: 4,
        cosine: false,
    },
    VectorType {
        element: VectorElement::F32,
        dimension: 4,
        cosine: true,
    },
    VectorType {
        element: VectorElement::F16,
        dimension: 4,
        cosine: false,
    },
    VectorType {
        element: VectorElement::I8,
        dimension: 4,
        cosine: false,
    },
    VectorType {
        element: VectorElement::Bit,
        dimension: 16,
        cosine: false,
    },
];

/// The vectors of the `f32` columns: six, none zero, so that the rows of a table repeat them and their distances tie.
const F32_VECTORS: [[f32; 4]; 6] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0, 0.0],
    [2.0, 0.0, 1.0, 0.0],
    [-1.0, 0.5, 0.0, 2.0],
    [0.25, -3.0, 1.0, 1.0],
];

/// The vectors of the `f16` columns, by the bits of their elements (1, -0.5, 0, 2, 0.25, -3 and 1.5).
const F16_VECTORS: [[u16; 4]; 6] = [
    [0x3C00, 0, 0, 0],
    [0, 0x3C00, 0, 0],
    [0x3C00, 0x3C00, 0, 0],
    [0x4000, 0, 0x3C00, 0],
    [0xB800, 0x3400, 0, 0x4000],
    [0x3E00, 0xC200, 0x3C00, 0x3C00],
];

/// The vectors of the `i8` columns: their elements and their scale (VQ2).
const I8_VECTORS: [([i8; 4], f32); 6] = [
    ([1, 2, 3, 4], 0.5),
    ([-1, 0, 1, 2], 0.25),
    ([127, -128, 0, 1], 1.0),
    ([1, 2, 3, 4], 0.25),
    ([0, 0, 5, -5], 2.0),
    ([10, 20, -30, 40], 0.125),
];

/// The vectors of the `bit` columns, 16 bits each, the zero vector among them.
const BIT_VECTORS: [[u8; 2]; 6] = [
    [0x0F, 0xF0],
    [0xFF, 0x00],
    [0x01, 0x80],
    [0xAA, 0x55],
    [0x00, 0x00],
    [0xF0, 0x0F],
];

/// Thresholds of distances: zero, which equal vectors meet, values between the distances, and a negative one.
const THRESHOLDS: [f64; 9] = [0.0, 0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 10.0, -1.0];

/// A vector of `ty`, one of those of its element; with `query`, sometimes the zero vector, but for a column with the
/// cosine metric, whose query vector cannot be zero (VQ13).
fn vector_value(rng: &mut Rng, ty: VectorType, query: bool) -> Value<'static> {
    let zero = query && !ty.cosine && rng.chance(10);
    let bytes: Vec<u8> = match ty.element {
        VectorElement::F32 if zero => vec![0; 16],
        VectorElement::F32 => (rng.pick(&F32_VECTORS).iter())
            .flat_map(|x| x.to_le_bytes())
            .collect(),
        VectorElement::F16 if zero => vec![0; 8],
        VectorElement::F16 => (rng.pick(&F16_VECTORS).iter())
            .flat_map(|x| x.to_le_bytes())
            .collect(),
        VectorElement::I8 => {
            let (elements, scale) = match zero {
                true => ([0; 4], 1.0),
                false => *rng.pick(&I8_VECTORS),
            };
            let mut bytes: Vec<u8> = elements.iter().map(|e| *e as u8).collect();
            bytes.extend_from_slice(&scale.to_le_bytes());
            bytes
        }
        VectorElement::Bit => rng.pick(&BIT_VECTORS).to_vec(),
    };
    Value::Vector(bytes.into())
}

/// The metrics a column of `ty` admits (VQ3).
fn metrics(ty: VectorType) -> &'static [&'static str] {
    match (ty.element, ty.cosine) {
        (VectorElement::Bit, _) => &["hamming"],
        (_, true) => &["cosine"],
        _ => &["l2", "dot"],
    }
}

fn element_name(element: VectorElement) -> &'static str {
    match element {
        VectorElement::F32 => "f32",
        VectorElement::F16 => "f16",
        VectorElement::I8 => "i8",
        VectorElement::Bit => "bit",
    }
}

/// The metrics' names, as a query writes them.
const METRIC_NAMES: [&str; 4] = ["l2", "dot", "cosine", "hamming"];

/// The metric of a name of [`METRIC_NAMES`], as Krummi reads it.
fn metric_of(name: &str) -> VectorMetric {
    VectorMetric::from_name(name).expect("a metric's name")
}

/// The name of `metric`, as Krummi writes it.
fn metric_name(metric: VectorMetric) -> &'static str {
    (METRIC_NAMES.into_iter())
        .find(|name| *name == metric.to_string())
        .expect("a metric's name")
}

/// A store with the generated tables of 17.4 (VQ17): each with one or two vector columns of [`VECTOR_TYPES`], one or two
/// columns of `i64` or binary text, rows that repeat a few vectors and hold nulls, sometimes a 7.2 index over a column
/// that is not a vector and, over its first vector column when it is not `bit`, sometimes a ready vector index with a
/// metric of the column. The threshold of VI6 is [`VECTOR_THRESHOLD`], and a training counts the rows it needs.
fn build_vectors(rng: &mut Rng) -> (Store, Vec<TableSpec>) {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    store.set_vector_search_threshold(Some(VECTOR_THRESHOLD));
    store.set_vector_training_rows(Some(10_000));
    let mut write = store.write().unwrap();
    let mut specs = Vec::new();
    for t in 0..TABLES {
        let mut columns = vec![("id".to_owned(), Kind::Big)];
        for v in 0..1 + rng.below(2) {
            columns.push((format!("v{v}"), Kind::Vector(*rng.pick(&VECTOR_TYPES))));
        }
        for c in 0..1 + rng.below(2) {
            let kind = *rng.pick(&[Kind::Big, Kind::Text(Collation::Binary)]);
            columns.push((format!("c{c}"), kind));
        }
        let schema = Schema::new(
            columns
                .iter()
                .enumerate()
                .map(|(i, (name, kind))| {
                    let column = Column::new(name.clone(), column_type(*kind));
                    if i == 0 { column.not_null() } else { column }
                })
                .collect(),
            &["id"],
        );
        let name = format!("t{t}");
        let table = write
            .open_table_with(&name, TableMode::CreateNew(&schema))
            .unwrap();
        for id in 0..(20 + rng.below(120)) as i64 {
            write
                .insert_row(&table, &row(rng, &columns, id, Constructs::Vectors))
                .unwrap();
        }
        if rng.chance(60) {
            let (scalar, _) = (columns.iter())
                .rfind(|(_, kind)| !matches!(kind, Kind::Vector(_)))
                .unwrap();
            let definition = IndexDefinition::new("ix0", vec![IndexKey::new(scalar.clone())]);
            write
                .create_index(&table, &definition, IndexMode::CreateNew)
                .unwrap();
        }
        let vector_index = match &columns[1] {
            (col, Kind::Vector(ty)) if ty.element != VectorElement::Bit && rng.chance(70) => {
                Some((col.clone(), metric_of(rng.pick(metrics(*ty)))))
            }
            _ => None,
        };
        specs.push(TableSpec {
            name,
            columns,
            multi_entry: Vec::new(),
            vector_index,
        });
    }
    write.commit().unwrap();
    let mut write = store.write().unwrap();
    for spec in &specs {
        if let Some((col, metric)) = &spec.vector_index {
            let table = write.open_table(&spec.name).unwrap();
            let definition = VectorIndexDefinition::new(VECTOR_INDEX, col, *metric);
            write
                .create_vector_index(&table, &definition, IndexMode::CreateNew)
                .unwrap();
        }
    }
    write.commit().unwrap();
    // The worker trains and builds every index before the queries; each is then ready, without pending rows.
    store.wait_vector_idle();
    {
        let read = store.read().unwrap();
        for spec in specs.iter().filter(|s| s.vector_index.is_some()) {
            let table = read.open_table(&spec.name).unwrap();
            let info = read.vector_index_info(&table, VECTOR_INDEX).unwrap();
            assert_eq!(
                (info.state, info.pending),
                (VectorIndexState::Ready, 0),
                "{}",
                spec.name
            );
        }
    }
    for spec in &specs {
        if rng.chance(50) {
            store.analyze(&spec.name, None).unwrap();
        }
    }
    (store, specs)
}

impl Builder<'_> {
    /// A vector parameter of the element and dimension of `ty`, sometimes null (VQ2).
    fn vector_param(&mut self, ty: VectorType) -> usize {
        let v = if self.rng.chance(8) {
            self.tags.push("null_query_vector");
            Value::Null
        } else {
            vector_value(self.rng, ty, true)
        };
        let descriptor = format!(
            r#"{{"type":"vector","element":"{}","dim":{}}}"#,
            element_name(ty.element),
            ty.dimension
        );
        self.param(descriptor, v)
    }

    /// The members of a distance operand of the vector column `col` of `ty`, with `metric` or else a metric it admits,
    /// to a new vector parameter (VQ3); tagged with the metric, the element and the cosine metric of the column.
    fn distance(&mut self, col: &str, ty: VectorType, metric: Option<&'static str>) -> String {
        let metric = metric.unwrap_or_else(|| *self.rng.pick(metrics(ty)));
        let p = self.vector_param(ty);
        self.tags.push(metric);
        self.tags.push(element_name(ty.element));
        if ty.cosine {
            self.tags.push("cosine_column");
        }
        format!(r#""col":"{col}","distance":{{"metric":"{metric}","to":{{"param":{p}}}}}"#)
    }

    /// A distance operand of a vector column of `table`.
    fn any_distance(&mut self, table: &TableSpec) -> String {
        let vectors: Vec<(String, VectorType)> = vector_columns(table);
        let (col, ty) = self.rng.pick(&vectors).clone();
        self.distance(&col, ty, None)
    }

    /// A condition on a distance (VQ4): a comparison or `in` with `f64` parameters, or `is_null`.
    fn threshold(&mut self, table: &TableSpec) -> String {
        let operand = self.any_distance(table);
        self.tags.push("threshold");
        let f64_value = |rng: &mut Rng| Value::F64(*rng.pick(&THRESHOLDS));
        match self.rng.below(8) {
            0 => format!(r#"{{"op":"is_null",{operand}}}"#),
            1 => {
                let p = self.list_param(r#"{"type":"f64"}"#.to_owned(), f64_value);
                format!(r#"{{"op":"in",{operand},"values":{{"param":{p}}}}}"#)
            }
            _ => {
                let op = self.rng.pick(&["eq", "lt", "le", "gt", "ge"]);
                let v = if self.rng.chance(8) {
                    Value::Null
                } else {
                    f64_value(self.rng)
                };
                let p = self.param(r#"{"type":"f64"}"#.to_owned(), v);
                format!(r#"{{"op":"{op}",{operand},"value":{{"param":{p}}}}}"#)
            }
        }
    }

    /// A predicate of 17.4: `and`, `or` and `not` of thresholds of distances and conditions of 17.1 on the columns that
    /// are not vectors.
    fn vector_predicate(&mut self, table: &TableSpec, depth: usize) -> String {
        let r = self.rng.below(10);
        if depth < 3 && r < 3 {
            let op = if r == 0 { "or" } else { "and" };
            let n = 2 + self.rng.below(2);
            let args: Vec<String> = (0..n)
                .map(|_| self.vector_predicate(table, depth + 1))
                .collect();
            return format!(r#"{{"op":"{op}","args":[{}]}}"#, args.join(","));
        }
        if depth < 3 && r == 3 {
            let arg = self.vector_predicate(table, depth + 1);
            return format!(r#"{{"op":"not","arg":{arg}}}"#);
        }
        if self.rng.chance(50) {
            return self.threshold(table);
        }
        let scalars: Vec<&(String, Kind)> = (table.columns.iter())
            .filter(|(_, kind)| !matches!(kind, Kind::Vector(_)))
            .collect();
        let (col, kind) = (*self.rng.pick(&scalars)).clone();
        self.leaf(&col, kind)
    }

    /// The columns of a projection of `table`: some of its columns and distances, with `own` maybe also the distance of
    /// a `nearest`, and `id` alone when it would project nothing else. Each distance's position among the columns goes
    /// to `distances`.
    fn projection(
        &mut self,
        table: &TableSpec,
        own: Option<(&str, &str)>,
        distances: &mut Vec<usize>,
    ) -> Vec<String> {
        let mut cols = Vec::new();
        for (col, _) in &table.columns {
            if self.rng.chance(60) {
                cols.push(format!(r#""{col}""#));
            }
        }
        if let Some((col, distance)) = own
            && self.rng.chance(60)
        {
            distances.push(cols.len());
            cols.push(format!(r#"{{"col":"{col}",{distance},"as":"dn"}}"#));
        }
        for i in 0..self.rng.below(3) {
            let operand = self.any_distance(table);
            distances.push(cols.len());
            cols.push(format!(r#"{{{operand},"as":"d{i}"}}"#));
        }
        if distances.is_empty() && cols.is_empty() {
            cols.push(r#""id""#.to_owned());
        }
        if !distances.is_empty() {
            self.tags.push("projection");
        }
        cols
    }
}

/// The vector columns of `table`, with their types.
fn vector_columns(table: &TableSpec) -> Vec<(String, VectorType)> {
    (table.columns.iter())
        .filter_map(|(col, kind)| match kind {
            Kind::Vector(ty) => Some((col.clone(), *ty)),
            _ => None,
        })
        .collect()
}

/// A query of 17.4 over `table` (VQ17), tagged with its constructs: a filter of thresholds of distances and conditions
/// of 17.1, then either a `nearest` of a vector column, with or without the permission of the approximate path and a
/// projection of columns and distances; or rows sorted by distances, columns and the primary key last, with a limit and
/// a projection of distances; or aggregates of distances. A `nearest`'s `k` is the last parameter, so that the reference
/// of its judgment ([`NearestCheck`]) has the query's other parameters at the same numbers.
fn generate_vectors(rng: &mut Rng, table: &TableSpec) -> Generated {
    let mut b = Builder {
        rng,
        constructs: Constructs::Vectors,
        params: Vec::new(),
        args: Vec::new(),
        tags: Vec::new(),
    };
    let predicate = b.rng.chance(70).then(|| b.vector_predicate(table, 0));
    let filtered = |predicate: Option<&str>| match predicate {
        Some(p) => format!(r#"{{"op":"filter","predicate":{p},"input":{{"op":"scan"}}}}"#),
        None => r#"{"op":"scan"}"#.to_owned(),
    };
    let mut distances = Vec::new();
    let query = |params: &[String], root: &str| {
        format!(
            r#"{{"krummi":"query/1.2","table":"{}","params":[{}],"root":{root}}}"#,
            table.name,
            params.join(",")
        )
    };
    if b.rng.chance(40) {
        let vectors = vector_columns(table);
        let permitted = b.rng.chance(50);
        // With the permission, mostly the column and the metric of the table's vector index, so that the search goes
        // through it (VQ6).
        let ((col, ty), metric) = match &table.vector_index {
            Some((col, metric)) if permitted && b.rng.chance(80) => {
                let at = vectors.iter().position(|(c, _)| c == col).unwrap();
                (vectors[at].clone(), Some(metric_name(*metric)))
            }
            _ => (b.rng.pick(&vectors).clone(), None),
        };
        let operand = b.distance(&col, ty, metric);
        let distance = &operand[operand.find(r#""distance""#).unwrap()..];
        b.tags.push(if permitted {
            "nearest_permitted"
        } else {
            "nearest_exact"
        });
        // Without `project`, the distances are not among the columns.
        let project = b
            .rng
            .chance(60)
            .then(|| b.projection(table, Some((&col, distance)), &mut distances));
        let projected = |input: String| match &project {
            Some(cols) => format!(
                r#"{{"op":"project","columns":[{}],"input":{input}}}"#,
                cols.join(",")
            ),
            None => input,
        };
        let k = b.params.len();
        b.params.push(r#"{"type":"u64"}"#.to_owned());
        b.args.push(Arg::Scalar(Value::U64(b.rng.below(30) as u64)));
        let nearest = format!(
            r#"{{"op":"nearest",{operand},"k":{{"param":{k}}},"approximate":{permitted},"input":{}}}"#,
            filtered(predicate.as_deref())
        );
        // The reference of VQ5: the rows that pass, those that meet the filter and whose distance is not null, sorted by
        // the distance and the primary key.
        let passes = format!(r#"{{"op":"not","arg":{{"op":"is_null",{operand}}}}}"#);
        let passes = match &predicate {
            Some(p) => format!(r#"{{"op":"and","args":[{p},{passes}]}}"#),
            None => passes,
        };
        let sorted = format!(
            r#"{{"op":"sort","keys":[{{{operand}}},{{"col":"id"}}],"input":{}}}"#,
            filtered(Some(&passes))
        );
        return Generated {
            doc: query(&b.params, &projected(nearest)),
            args: b.args,
            ordered: true,
            nearest: Some(NearestCheck {
                reference: query(&b.params[..k], &projected(sorted)),
                permitted,
            }),
            tags: b.tags,
            distances,
        };
    }
    let mut node = filtered(predicate.as_deref());
    let mut ordered = false;
    if b.rng.chance(15) {
        let mut aggregates = vec![r#"{"fn":"count","as":"n"}"#.to_owned()];
        for (i, (col, kind)) in table.columns.iter().enumerate() {
            if !b.rng.chance(50) {
                continue;
            }
            // The sums of distances depend on the order of the rows, which the paths do not keep: count, min and max.
            let f = *b.rng.pick(&["count", "min", "max"]);
            let item = match kind {
                Kind::Vector(ty) => {
                    b.tags.push("aggregate");
                    b.distance(col, *ty, None)
                }
                _ => format!(r#""col":"{col}""#),
            };
            aggregates.push(format!(r#"{{"fn":"{f}",{item},"as":"a{i}"}}"#));
        }
        node = format!(
            r#"{{"op":"aggregate","aggregates":[{}],"input":{node}}}"#,
            aggregates.join(",")
        );
    } else {
        if b.rng.chance(60) {
            ordered = true;
            let mut keys = Vec::new();
            for (col, kind) in &table.columns[1..] {
                if !b.rng.chance(50) {
                    continue;
                }
                let order = b.order();
                match kind {
                    Kind::Vector(ty) => {
                        b.tags.push("sort_key");
                        let operand = b.distance(col, *ty, None);
                        keys.push(format!("{{{operand},{order}}}"));
                    }
                    _ => keys.push(format!(r#"{{"col":"{col}",{order}}}"#)),
                }
            }
            let desc = b.rng.chance(30);
            keys.push(format!(r#"{{"col":"id","desc":{desc}}}"#));
            node = format!(
                r#"{{"op":"sort","keys":[{}],"input":{node}}}"#,
                keys.join(",")
            );
            if b.rng.chance(40) {
                let p = b.params.len();
                b.params.push(r#"{"type":"u64"}"#.to_owned());
                b.args.push(Arg::Scalar(Value::U64(b.rng.below(30) as u64)));
                node = format!(r#"{{"op":"limit","count":{{"param":{p}}},"input":{node}}}"#);
            }
        }
        if b.rng.chance(50) {
            let cols = b.projection(table, None, &mut distances);
            node = format!(
                r#"{{"op":"project","columns":[{}],"input":{node}}}"#,
                cols.join(",")
            );
        }
    }
    Generated {
        doc: query(&b.params, &node),
        args: b.args,
        ordered,
        nearest: None,
        tags: b.tags,
        distances,
    }
}

/// How the results of a query with `nearest` are judged (AC-CS1 with 17.4, VQ6, VQ15): against the reference of VQ5,
/// the query `reference`, which gives the rows that pass sorted by the distance and the primary key, projected as the
/// query; without the permission, the first `k` of them (CS7: a sort without ties), with it the required result of VQ6.
struct NearestCheck {
    /// The reference query, whose parameters are those of the query but `k`, its last.
    reference: String,
    permitted: bool,
}

impl NearestCheck {
    /// The rows of the reference with the query's `values`, or its failure.
    fn try_reference(&self, tx: &dyn QueryTx, values: &[Arg]) -> krummi::Result<Vec<String>> {
        let statement = krummi_query::prepare(tx, &self.reference)
            .unwrap_or_else(|e| panic!("{e}: {}", self.reference));
        let mut args = statement.args();
        set(&mut args, &values[..values.len() - 1]);
        let mut cursor = statement.execute(tx, &args, &ExecuteOptions::default())?;
        Ok(canonical(rows(&mut cursor)))
    }

    fn reference(&self, tx: &dyn QueryTx, values: &[Arg]) -> Vec<String> {
        (self.try_reference(tx, values)).unwrap_or_else(|e| panic!("{e}: {}", self.reference))
    }

    /// Whether `got`, the rows of the query with `values`, is admissible against `reference`, the rows of the reference
    /// with them.
    fn judge(&self, reference: &[String], values: &[Arg], got: &[String]) -> Result<(), String> {
        let k = match values.last() {
            Some(Arg::Scalar(Value::U64(k))) => *k as usize,
            other => panic!("k is the last argument: {:?}", other.is_some()),
        };
        nearest_verdict(reference, k, self.permitted, got)
    }
}

/// What the rows of a plan of an explanation are judged against: the rows of the reference path, or the reference of a
/// `nearest` ([`NearestCheck`]).
enum Expected {
    Rows(Vec<String>),
    Nearest(Vec<String>),
}

/// The verdict on `got`, the rows of a `nearest` with `k`, against `reference`, the rows that pass in the order of VQ5,
/// projected as the query: `min(k, rows that pass)` rows; without the permission, the first of the reference; with it,
/// a selection of that many distinct rows of the reference in its order, by visible values (VQ6, VQ15): each row pairs
/// with the first equal row of the reference after the one paired before, which finds a selection whenever there is
/// one.
fn nearest_verdict(
    reference: &[String],
    k: usize,
    permitted: bool,
    got: &[String],
) -> Result<(), String> {
    let want = k.min(reference.len());
    if got.len() != want {
        return Err(format!("{} rows instead of {want}", got.len()));
    }
    if !permitted {
        return match got == &reference[..want] {
            true => Ok(()),
            false => Err(format!("{got:?} instead of {:?}", &reference[..want])),
        };
    }
    let mut from = 0;
    for (at, row) in got.iter().enumerate() {
        match reference[from..].iter().position(|r| r == row) {
            Some(p) => from += p + 1,
            None => {
                return Err(format!(
                    "row {at}, {row}, is not a row that passes after the row paired before it in {reference:?}"
                ));
            }
        }
    }
    Ok(())
}

/// AC-CS1 with the constructs of 17.4 (VQ17, AC-VQ16).
#[test]
fn ac_vq16_every_alternative_of_generated_queries_with_vectors_is_admissible() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng, Constructs::Vectors);
    let read = store.read().unwrap();
    compare(&mut rng, &specs, &read, Constructs::Vectors).assert_vectors();
}

/// AC-CF1 with the constructs of 17.4: in a write that deleted, replaced and added rows, the vector indexes have rows
/// pending, which the searches through them evaluate exactly (VQ6).
#[test]
fn ac_vq16_every_alternative_of_generated_queries_with_vectors_is_admissible_in_a_write() {
    compare_after_changes(Constructs::Vectors).assert_vectors();
}

/// AC-PE2 and AC-CS2 with the constructs of 17.4 (VQ8, VQ12): the plans Krummi writes for them, with `nearest`, its
/// `index` and the distance operand in their operators, validate unchanged and give admissible results, also with
/// other values.
#[test]
fn ac_vq16_the_plans_of_explanations_with_vectors_validate_unchanged_and_give_admissible_results() {
    let reached = explanations(Constructs::Vectors);
    assert!(reached.nearest > QUERIES / 10, "{reached:?}");
    assert!(reached.vector_index > QUERIES / 50, "{reached:?}");
    assert!(reached.others > QUERIES * 9 / 10, "{reached:?}");
}

/// RR1 for the judgment of AC-VQ16: a result of a `nearest` that is not admissible fails it. The reference's rows `a`,
/// `b`, `b`, `c`, `d` are the rows that pass in the order of VQ5, here only by visible values.
#[test]
fn vq6_the_judgment_of_a_nearest_finds_the_results_that_are_not_admissible() {
    let reference: Vec<String> = ["a", "b", "b", "c", "d"].map(str::to_owned).to_vec();
    let verdict = |k: usize, permitted: bool, got: &[&str]| {
        let got: Vec<String> = got.iter().map(|r| (*r).to_owned()).collect();
        nearest_verdict(&reference, k, permitted, &got).is_ok()
    };
    // The first `k`, or all of them when fewer pass; none for a `k` of 0.
    assert!(verdict(3, false, &["a", "b", "b"]));
    assert!(verdict(9, false, &["a", "b", "b", "c", "d"]));
    assert!(verdict(0, false, &[]));
    // Without the permission, a row missing, one more, another row or a swap.
    assert!(!verdict(3, false, &["a", "b"]));
    assert!(!verdict(3, false, &["a", "b", "b", "c"]));
    assert!(!verdict(3, false, &["a", "b", "c"]));
    assert!(!verdict(3, false, &["b", "a", "b"]));
    // With it, any selection of distinct rows that pass in their order, but not a repetition past the equal rows, a
    // swap or a row that does not pass.
    assert!(verdict(3, true, &["a", "b", "b"]));
    assert!(verdict(3, true, &["a", "c", "d"]));
    assert!(verdict(2, true, &["b", "b"]));
    assert!(!verdict(3, true, &["b", "b", "b"]));
    assert!(!verdict(3, true, &["a", "d", "c"]));
    assert!(!verdict(3, true, &["a", "b", "e"]));
    assert!(!verdict(3, true, &["a", "b"]));
}
