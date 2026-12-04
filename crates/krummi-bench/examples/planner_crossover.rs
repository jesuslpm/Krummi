//! Where reading the rows of a query through an index that does not cover it stops being faster than reading the whole
//! table, to compare it with the costs of the planner (`ROW`, `ENTRY`, `LOOKUP` and `FETCH`, `NEAR_FETCH` and `FAR_FETCH`
//! of `krummi/src/query/plan.rs`).
//!
//! `cargo run --release -p krummi-bench --example planner_crossover -- <folder> cargar [--filas <n>] [--texto <n>]` creates
//! a store with one table `t`, whose rows have a text of `--texto` bytes (that of the benchmark's by default), with the
//! primary key `id` from 0 on and three more columns with values of the same range, each with an index: `seq`, equal to
//! `id`, so that its index and the table have the same order; `rnd`, a permutation of it, so that its index gives the rows
//! of the table in no order; and `grp`, one of 1,000 groups that take turns, so that its index gives the rows of each
//! group in the order of the table, each far from the one before (`--filas` must be a multiple of 1,000).
//!
//! `-- <folder> medir [--repeticiones <n>]` times, with the store in memory, the query of the rows with each of those
//! columns below a value, for several fractions of the table, by the full scan and by the index, whatever the planner
//! chooses, which it also tells, and by its choice; and the lookups of as many keys taken at random (`id in ?`), which the
//! engine sorts. The first reading of each is not timed.
//!
//! `-- <folder> una <column> <per mille> <scan|index|plan>` times a single execution of one of those queries in a new process,
//! so that a script can take the files out of the system's memory before it.

use std::path::PathBuf;
use std::time::Instant;

use krummi::query::{Considered, QueryTx};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_bench::table_data;
use krummi_query::{Args, ExecuteOptions, ExecutionLimits, Statement, Text};

type Result<T> = std::result::Result<T, String>;

/// The groups of `grp`.
const GROUPS: i64 = 1_000;

/// The fractions of the table, per mille.
const FRACTIONS: [u64; 19] = [
    1, 3, 5, 10, 20, 30, 50, 70, 100, 130, 160, 200, 250, 300, 350, 400, 500, 600, 700,
];

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn load(store: &Store, rows: u64, text_len: usize) -> Result<()> {
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("seq", ColumnType::I64).not_null(),
            Column::new("rnd", ColumnType::I64).not_null(),
            Column::new("grp", ColumnType::I64).not_null(),
            Column::new("x", ColumnType::F64),
            Column::new("name", ColumnType::String),
        ],
        &["id"],
    );
    let order = table_data::order(table_data::W26, rows);
    let name = "n".repeat(text_len);
    for batch in order.chunks(10_000).enumerate() {
        let mut write = store.write().map_err(text)?;
        let table = write
            .open_table_with("t", TableMode::OpenOrCreate(&schema))
            .map_err(text)?;
        for (i, rnd) in batch.1.iter().enumerate() {
            let id = (batch.0 * 10_000 + i) as i64;
            let row = [
                ("id", Value::I64(id)),
                ("seq", Value::I64(id)),
                ("rnd", Value::I64(i64::from(*rnd))),
                ("grp", Value::I64(id % GROUPS * (rows as i64 / GROUPS))),
                ("x", Value::F64(id as f64)),
                ("name", Value::String(name.as_str().into())),
            ];
            write.insert_row(&table, &row).map_err(text)?;
        }
        write.commit().map_err(text)?;
    }
    let mut write = store.write().map_err(text)?;
    let table = write.open_table("t").map_err(text)?;
    for column in ["seq", "rnd", "grp"] {
        let index = IndexDefinition::new(format!("ix_{column}"), vec![IndexKey::new(column)]);
        write
            .create_index(&table, &index, IndexMode::CreateNew)
            .map_err(text)?;
    }
    write.commit().map_err(text)
}

/// The statement of the rows with `column` below a value.
fn below(tx: &dyn QueryTx, column: &str) -> Result<Statement> {
    let doc = format!(
        r#"{{"krummi":"query/1","table":"t","params":[{{"type":"i64"}}],"root":{{"op":"filter","predicate":{{"op":"lt","col":"{column}","value":{{"param":0}}}},"input":{{"op":"scan"}}}}}}"#
    );
    krummi_query::prepare(tx, doc).map_err(text)
}

/// Executes `statement` by the path at `at`, or by the one the planner chooses, and reads a number and the text of every row: the seconds and the rows.
fn run(
    tx: &dyn QueryTx,
    statement: &Statement,
    args: &Args,
    at: Option<usize>,
) -> Result<(f64, u64)> {
    let (id, name) = (
        statement.column::<i64>(0).map_err(text)?,
        statement.column::<Text>(5).map_err(text)?,
    );
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            in_list: Some(1_000_000),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let start = Instant::now();
    let mut cursor = match at {
        Some(at) => statement.execute_alternative(tx, args, &options, at),
        None => statement.execute(tx, args, &options),
    }
    .map_err(text)?;
    let (mut rows, mut sum) = (0u64, 0i64);
    while let Some(row) = cursor.next().map_err(text)? {
        sum = sum.wrapping_add(row.get(&id).unwrap_or(0));
        sum = sum.wrapping_add(row.get(&name).map_or(0, |n| n.len() as i64));
        rows += 1;
    }
    std::hint::black_box(sum);
    Ok((start.elapsed().as_secs_f64(), rows))
}

/// The median of `runs` timings of [`run`] after one that is not timed, in seconds.
fn median(
    tx: &dyn QueryTx,
    statement: &Statement,
    args: &Args,
    at: Option<usize>,
    runs: usize,
    rows: u64,
) -> Result<f64> {
    let mut seconds = Vec::with_capacity(runs);
    for i in 0..=runs {
        let (s, got) = run(tx, statement, args, at)?;
        if got != rows {
            return Err(format!("{got} filas en vez de {rows}"));
        }
        if i > 0 {
            seconds.push(s);
        }
    }
    seconds.sort_by(f64::total_cmp);
    Ok(seconds[runs / 2])
}

/// The position of `path` among the paths the planner considered.
fn position(considered: &[Considered], path: &str) -> Result<usize> {
    (considered.iter().position(|c| c.description == path))
        .ok_or_else(|| format!("el planificador no consideró {path}: {considered:?}"))
}

fn measure(store: &Store, runs: usize) -> Result<()> {
    let tx = store.read().map_err(text)?;
    let table = tx.open_table("t").map_err(text)?;
    let total = tx.row_count(&table).map_err(text)?;
    println!(
        "columna\tpor_mil\tfilas\trecorrido_ms\tindice_ms\tcosto_recorrido\tcosto_indice\telige\tconsulta_ms"
    );
    for column in ["rnd", "seq", "grp"] {
        let statement = below(&tx, column)?;
        for per_mille in FRACTIONS {
            let rows = total * per_mille / 1_000;
            let mut args = statement.args();
            args.set(0, Value::I64(rows as i64)).map_err(text)?;
            let considered = statement.considered(&tx, &args).map_err(text)?;
            let scan = position(&considered, "full scan")?;
            let index = position(&considered, &format!("index ix_{column}"))?;
            println!(
                "{column}\t{per_mille}\t{rows}\t{:.3}\t{:.3}\t{:.0}\t{:.0}\t{}\t{:.3}",
                1e3 * median(&tx, &statement, &args, Some(scan), runs, rows)?,
                1e3 * median(&tx, &statement, &args, Some(index), runs, rows)?,
                considered[scan].cost,
                considered[index].cost,
                if considered[index].chosen {
                    "indice"
                } else {
                    "recorrido"
                },
                1e3 * median(&tx, &statement, &args, None, runs, rows)?,
            );
        }
    }
    // Lookups by the primary key, of keys taken at random, in their order; a list has at most 100,000 keys to be looked up.
    let statement = krummi_query::prepare(
        &tx,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .map_err(text)?;
    // The paths of a statement do not depend on its values.
    let mut args = statement.args();
    args.set_list(0, Some(vec![Value::I64(0)])).map_err(text)?;
    let considered = statement.considered(&tx, &args).map_err(text)?;
    let keys_path = position(&considered, "primary key")?;
    let order = table_data::order(table_data::W26, total);
    for per_mille in FRACTIONS {
        let rows = total * per_mille / 1_000;
        if rows > 100_000 {
            break;
        }
        let keys = order[..rows as usize]
            .iter()
            .map(|id| Value::I64(i64::from(*id)));
        let mut args = statement.args();
        args.set_list(0, Some(keys.collect())).map_err(text)?;
        println!(
            "claves\t{per_mille}\t{rows}\t-\t{:.3}\t-\t-\t-\t-",
            1e3 * median(&tx, &statement, &args, Some(keys_path), runs, rows)?
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let number = |n: &str| {
        n.parse::<u64>()
            .map_err(|_| format!("número no válido: {n}"))
    };
    let [folder, rest @ ..] = &args[..] else {
        return Err("falta la carpeta".into());
    };
    let open = || Store::open(PathBuf::from(folder), &StoreOptions::default()).map_err(text);
    let store = match rest {
        ["cargar", options @ ..] => {
            let (mut rows, mut text_len) = (1_000_000, table_data::NAME_LEN);
            for option in options.chunks(2) {
                match option {
                    ["--filas", n] => rows = number(n)?,
                    ["--texto", n] => text_len = number(n)? as usize,
                    other => return Err(format!("opción desconocida: {}", other.join(" "))),
                }
            }
            open().and_then(|s| load(&s, rows, text_len).map(|()| s))?
        }
        ["medir"] => open().and_then(|s| measure(&s, 5).map(|()| s))?,
        ["medir", "--repeticiones", n] => {
            open().and_then(|s| measure(&s, number(n)?.max(1) as usize).map(|()| s))?
        }
        ["una", column, per_mille, path] => {
            let store = open()?;
            let tx = store.read().map_err(text)?;
            let statement = below(&tx, column)?;
            let table = tx.open_table("t").map_err(text)?;
            let rows = tx.row_count(&table).map_err(text)? * number(per_mille)? / 1_000;
            let mut args = statement.args();
            args.set(0, Value::I64(rows as i64)).map_err(text)?;
            // The full scan is the first path the planner considers, and the only index of the column the second: asking
            // for their list here would read pages to estimate them.
            let at = match *path {
                "scan" => Some(0),
                "index" => Some(1),
                "plan" => None,
                other => return Err(format!("camino desconocido: {other}")),
            };
            let (seconds, got) = run(&tx, &statement, &args, at)?;
            if got != rows {
                return Err(format!("{got} filas en vez de {rows}"));
            }
            println!("{column}\t{per_mille}\t{path}\t{:.3}", 1e3 * seconds);
            drop((args, statement, table, tx));
            store
        }
        _ => return Err("orden desconocida: cargar, medir o una".into()),
    };
    store.close().map_err(text)
}
