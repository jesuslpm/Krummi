//! AC-CS1 (CU23 of the single-table queries PRD): 10,000 queries generated with the seed 17 over generated schemas,
//! indexes and rows; each is executed with every path the planner considered (the test hook of AC-CS1), and every
//! result is admissible against the reference path, which reads the whole table, filters, sorts and projects or
//! aggregates. A generated query sorts by the primary key last, so that its result is exact. The cursor lends the rows
//! one at a time, in a read transaction and in a write after it changed the tables (AC-CF1 of the one-row cursor PRD).
//! The plans of their explanations validate unchanged and give admissible results (AC-PE2 of the plans and explain PRD).

mod support;

use krummi::query::QueryTx;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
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

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Big,
    Float,
    Text(Collation),
}

struct TableSpec {
    name: String,
    /// Column 0 is the primary key, an `i64`.
    columns: Vec<(String, Kind)>,
}

fn column_type(kind: Kind) -> ColumnType {
    match kind {
        Kind::Int => ColumnType::I32,
        Kind::Big => ColumnType::I64,
        Kind::Float => ColumnType::F64,
        Kind::Text(_) => ColumnType::String,
    }
}

const WORDS: [&str; 8] = ["a", "A", "b", "é", "E", "ab", "z", ""];

fn value(rng: &mut Rng, kind: Kind) -> Value<'static> {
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
        Kind::Text(_) => s(rng.pick(&WORDS)),
    }
}

/// A generated row of a table of `columns`, with the primary key `id`.
fn row<'c>(
    rng: &mut Rng,
    columns: &'c [(String, Kind)],
    id: i64,
) -> Vec<(&'c str, Value<'static>)> {
    let mut row = vec![("id", Value::I64(id))];
    for (name, kind) in &columns[1..] {
        let v = if rng.chance(15) {
            Value::Null
        } else {
            value(rng, *kind)
        };
        row.push((name.as_str(), v));
    }
    row
}

/// A store with the generated tables, their indexes and rows.
fn build(rng: &mut Rng) -> (Store, Vec<TableSpec>) {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let mut specs = Vec::new();
    for t in 0..TABLES {
        let mut columns = vec![("id".to_owned(), Kind::Big)];
        for c in 0..2 + rng.below(4) {
            let kind = *rng.pick(&[
                Kind::Int,
                Kind::Big,
                Kind::Float,
                Kind::Text(Collation::Binary),
                Kind::Text(Collation::Ci),
                Kind::Text(Collation::CiAi),
            ]);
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
            write.insert_row(&table, &row(rng, &columns, id)).unwrap();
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
            let _ = write.create_index(&table, &definition, IndexMode::CreateNew);
        }
        specs.push(TableSpec { name, columns });
    }
    write.commit().unwrap();
    if rng.chance(50) {
        store.analyze(&specs[0].name, None).unwrap();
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
    }
}

/// A generated query: its document and its arguments.
struct Generated {
    doc: String,
    args: Vec<Arg>,
    ordered: bool,
}

enum Arg {
    Scalar(Value<'static>),
    List(Option<Vec<Value<'static>>>),
}

struct Builder<'r> {
    rng: &'r mut Rng,
    params: Vec<String>,
    args: Vec<Arg>,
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
                _ => value(self.rng, value_kind),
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
                    .map(|_| match (ty, value(self.rng, value_kind)) {
                        ("i32", Value::I64(x)) => Value::I32(x as i32),
                        ("i64", Value::I32(x)) => Value::I64(i64::from(x)),
                        (_, v) => v,
                    })
                    .collect(),
            )
        };
        self.params
            .push(format!(r#"{{"type":"list","element":{{"type":"{ty}"}}}}"#));
        self.args.push(Arg::List(list));
        self.params.len() - 1
    }

    fn predicate(&mut self, table: &TableSpec, depth: usize) -> String {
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
        let (col, kind) = self.rng.pick(&table.columns).clone();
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
}

fn generate(rng: &mut Rng, table: &TableSpec) -> Generated {
    let mut b = Builder {
        rng,
        params: Vec::new(),
        args: Vec::new(),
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
            if b.rng.chance(50) {
                let f = match kind {
                    Kind::Text(_) => *b.rng.pick(&["count", "min", "max"]),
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
                // ci text sorts by its folded form: ties between texts of one form come back in any order.
                if b.rng.chance(40) && !matches!(kind, Kind::Text(Collation::Ci | Collation::CiAi))
                {
                    let desc = b.rng.chance(50);
                    let nulls = if b.rng.chance(50) { "first" } else { "last" };
                    keys.push(format!(
                        r#"{{"col":"{col}","desc":{desc},"nulls":"{nulls}"}}"#
                    ));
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
            let mut cols: Vec<String> = table
                .columns
                .iter()
                .filter(|_| b.rng.chance(60))
                .map(|(c, _)| format!(r#""{c}""#))
                .collect();
            if cols.is_empty() {
                cols.push(r#""id""#.to_owned());
            }
            node = format!(
                r#"{{"op":"project","columns":[{}],"input":{node}}}"#,
                cols.join(",")
            );
        }
    }
    Generated {
        doc: format!(
            r#"{{"krummi":"query/1","table":"{}","params":[{}],"root":{node}}}"#,
            table.name,
            b.params.join(",")
        ),
        args: b.args,
        ordered,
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

#[test]
fn ac_cs1_every_alternative_of_generated_queries_is_admissible() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng);
    compare(&mut rng, &specs, &store.read().unwrap());
}

/// AC-CF1 of the one-row cursor PRD: the same in a write that deleted, replaced and added rows of every table.
#[test]
fn ac_cf1_every_alternative_of_generated_queries_is_admissible_in_a_write_after_its_changes() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng);
    let mut write = store.write().unwrap();
    for spec in &specs {
        let table = write.open_table(&spec.name).unwrap();
        for id in 0..180i64 {
            if rng.chance(20) {
                write.delete_row(&table, &[Value::I64(id)]).unwrap();
            } else if rng.chance(30) {
                let row = row(&mut rng, &spec.columns, id);
                write.upsert_row(&table, &row).unwrap();
            }
        }
    }
    compare(&mut rng, &specs, &write);
}

/// Compares, in `tx`, every alternative of [`QUERIES`] generated queries with their reference path.
fn compare(rng: &mut Rng, specs: &[TableSpec], tx: &dyn QueryTx) {
    let mut alternatives = 0;
    let mut chosen_keyed = 0;
    let mut generated = 0;
    while generated < QUERIES {
        let table = &specs[rng.below(specs.len())];
        let g = generate(rng, table);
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
        for (i, a) in g.args.iter().enumerate() {
            match a {
                Arg::Scalar(v) => args.set(i, v.clone()).unwrap(),
                Arg::List(l) => args.set_list(i, l.clone()).unwrap(),
            }
        }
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
            chosen_keyed += 1;
        }
        let run = |i: usize| {
            let mut cursor = statement
                .execute_alternative(tx, &args, &ExecuteOptions::default(), i)
                .unwrap_or_else(|e| panic!("{e}: alternative {i} of {}", g.doc));
            let mut got = canonical(rows(&mut cursor));
            if !g.ordered {
                got.sort();
            }
            got
        };
        let reference = run(0);
        for (i, c) in considered.iter().enumerate().skip(1) {
            alternatives += 1;
            assert_eq!(
                run(i),
                reference,
                "alternative {i} ({}) of {}",
                c.description,
                g.doc
            );
        }
    }
    // The generator reaches the keyed paths: most queries have alternatives, and the planner chooses some.
    assert!(alternatives > QUERIES / 2, "{alternatives}");
    assert!(chosen_keyed > QUERIES / 20, "{chosen_keyed}");
}

/// Values of the same types as `args`, drawn again: nulls stay nulls, and lists keep being lists.
fn other_values(rng: &mut Rng, args: &[Arg]) -> Vec<Arg> {
    let mut other = |v: &Value<'static>| match v {
        Value::I32(_) => value(rng, Kind::Int),
        Value::I64(_) => value(rng, Kind::Big),
        Value::F64(_) => value(rng, Kind::Float),
        Value::String(_) => value(rng, Kind::Text(Collation::Binary)),
        Value::U64(_) => Value::U64(rng.below(30) as u64),
        v => v.clone(),
    };
    args.iter()
        .map(|a| match a {
            Arg::Scalar(v) => Arg::Scalar(other(v)),
            Arg::List(l) => Arg::List(l.as_ref().map(|l| l.iter().map(&mut other).collect())),
        })
        .collect()
}

/// AC-PE2 (PE9 of the plans and explain PRD): the queries of AC-CS1, explained without values and with them; the plan
/// of each explanation, prepared in the same transaction, validates unchanged and, executed with the values it was
/// explained with, gives the rows of the reference path; that of the explanation without values, also with other
/// values.
#[test]
fn ac_pe2_the_plans_of_explanations_validate_unchanged_and_give_admissible_results() {
    let mut rng = Rng(SEED);
    let (store, specs) = build(&mut rng);
    let read = store.read().unwrap();
    let tx: &dyn QueryTx = &read;
    let set = |args: &mut krummi_query::Args, values: &[Arg]| {
        for (i, a) in values.iter().enumerate() {
            match a {
                Arg::Scalar(v) => args.set(i, v.clone()).unwrap(),
                Arg::List(l) => args.set_list(i, l.clone()).unwrap(),
            }
        }
    };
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
    let mut keyed = 0;
    // The executions with other values that the reference path admits, which are compared.
    let mut others = 0;
    while generated < QUERIES {
        let table = &specs[rng.below(specs.len())];
        let g = generate(&mut rng, table);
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
        let expected = reference(&args).unwrap_or_else(|e| panic!("{e}: {}", g.doc));
        for how in [Explain::WithoutValues, Explain::WithValues(&args)] {
            let doc = krummi_query::explain(tx, &statement, how)
                .unwrap_or_else(|e| panic!("{e}: {}", g.doc));
            let plan = support::member(&doc, "plan").unwrap();
            assert_eq!(
                krummi_query::validate(tx, plan).unwrap_or_else(|e| panic!("{e}: {doc}")),
                plan
            );
            if plan.contains("index_scan") {
                keyed += 1;
            }
            let prepared = krummi_query::prepare(tx, plan).unwrap();
            let mut plan_args = prepared.args();
            set(&mut plan_args, &g.args);
            let got = canonical_rows(prepared.execute(tx, &plan_args, &options), g.ordered)
                .unwrap_or_else(|e| panic!("{e}: {doc}"));
            assert_eq!(got, expected, "{doc}");
            if matches!(how, Explain::WithoutValues) {
                let other = other_values(&mut rng, &g.args);
                let (mut query_args, mut plan_args) = (statement.args(), prepared.args());
                set(&mut query_args, &other);
                set(&mut plan_args, &other);
                if let Ok(expected) = reference(&query_args) {
                    others += 1;
                    let got = canonical_rows(prepared.execute(tx, &plan_args, &options), g.ordered)
                        .unwrap_or_else(|e| panic!("{e}: {doc}"));
                    assert_eq!(got, expected, "other values of {doc}");
                }
            }
        }
    }
    // The explanations reach the indexes.
    assert!(keyed > QUERIES / 20, "{keyed}");
    // Nearly every query admits its other values (all of them with this seed): a failure that skipped them all would
    // show here.
    assert!(others > QUERIES * 9 / 10, "{others}");
}
