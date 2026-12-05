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
//! Next to the folder, `cargar` also creates `<folder>.sqlite`: the same table in SQLite (a `WITHOUT ROWID` table, so
//! that its rows live in the primary key's tree as Krummi's do, with the same indexes, `ANALYZE` and the write-ahead log,
//! as in the example `sqlite_compare`). With `--sqlite-ajustado` SQLite is tuned as `krummi_bench::sqlite` describes,
//! which `sqlite_compare --sqlite-ajustado` also uses: the database keeps its pages of 8 KiB, by which `medir` and `una`
//! know it, and `medir` tells which settings it read with.
//!
//! `-- <folder> medir [--repeticiones <n>]` times, with the store in memory, the query of the rows with each of those
//! columns below a value, for several fractions of the table, by the full scan and by the index, whatever the planner
//! chooses, which it also tells, and by its choice; then the same in SQLite (`+column`, `INDEXED BY` and its own
//! plan, which `EXPLAIN QUERY PLAN` tells), when `<folder>.sqlite` exists; and the lookups of as many keys taken at
//! random (`id in ?`), which the engine sorts. Each query reads the primary key and the text of every row, borrowed in
//! both engines. The first reading of each is not timed.
//!
//! `-- <folder> una <column> <per mille> <scan|index|plan|sqlite-scan|sqlite-index|sqlite-plan>` times a single execution
//! of one of those queries in a new process, so that a script can take the files out of the system's memory before it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use krummi::query::{Considered, QueryTx};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions, TableMode,
};
use krummi_bench::{sqlite, table_data};
use krummi_query::{Args, ExecuteOptions, ExecutionLimits, Statement, Text};
use rusqlite::Connection;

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

/// The rows of a table of `rows`: `id`, `seq`, `rnd` and `grp`, in the order of `id`.
fn rows_of(rows: u64) -> impl Iterator<Item = [i64; 4]> {
    let order = table_data::order(table_data::W26, rows);
    (order.into_iter().enumerate()).map(move |(id, rnd)| {
        let id = id as i64;
        [id, id, i64::from(rnd), id % GROUPS * (rows as i64 / GROUPS)]
    })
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
    let name = "n".repeat(text_len);
    let all: Vec<[i64; 4]> = rows_of(rows).collect();
    for batch in all.chunks(10_000) {
        let mut write = store.write().map_err(text)?;
        let table = write
            .open_table_with("t", TableMode::OpenOrCreate(&schema))
            .map_err(text)?;
        for &[id, seq, rnd, grp] in batch {
            let row = [
                ("id", Value::I64(id)),
                ("seq", Value::I64(seq)),
                ("rnd", Value::I64(rnd)),
                ("grp", Value::I64(grp)),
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

/// The database of SQLite next to the store in `folder`, however the folder ends: `work/s` and `work/s/` both name
/// `work/s.sqlite`. Only the separators of the platform count: on Linux a backslash is part of a name.
fn sqlite_path(folder: &str) -> PathBuf {
    let folder = folder.trim_end_matches(std::path::is_separator);
    PathBuf::from(format!("{folder}.sqlite"))
}

/// The same table as [`load`]'s in a new SQLite database at `path`: its rows, then its indexes and `ANALYZE`.
fn sqlite_load(path: &Path, rows: u64, text_len: usize, tuned: bool) -> Result<()> {
    let mut db = Connection::open(path).map_err(text)?;
    if tuned {
        db.execute_batch(&sqlite::tuned_page()).map_err(text)?;
        db.execute_batch(sqlite::TUNED_CONNECTION).map_err(text)?;
    }
    let mode: String = (db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))).map_err(text)?;
    if mode != "wal" {
        return Err(format!("SQLite no pasa al modo WAL: {mode}"));
    }
    db.execute_batch(
        "CREATE TABLE t (id INTEGER NOT NULL PRIMARY KEY, seq INTEGER NOT NULL, rnd INTEGER NOT NULL, \
         grp INTEGER NOT NULL, x REAL, name TEXT) WITHOUT ROWID;",
    )
    .map_err(text)?;
    let name = "n".repeat(text_len);
    let tx = db.transaction().map_err(text)?;
    {
        let mut insert =
            (tx.prepare("INSERT INTO t VALUES (?1, ?2, ?3, ?4, ?5, ?6)")).map_err(text)?;
        for [id, seq, rnd, grp] in rows_of(rows) {
            let values = rusqlite::params![id, seq, rnd, grp, id as f64, name.as_str()];
            insert.execute(values).map_err(text)?;
        }
    }
    tx.commit().map_err(text)?;
    db.execute_batch(
        "CREATE INDEX ix_seq ON t (seq); CREATE INDEX ix_rnd ON t (rnd); CREATE INDEX ix_grp ON t (grp); ANALYZE;",
    )
    .map_err(text)
}

/// Opens the database of SQLite at `path`, which must exist, and whether it is tuned: created with
/// [`sqlite::TUNED_PAGE_SIZE`], whose connections then get [`sqlite::TUNED_CONNECTION`].
fn sqlite_open(path: &Path) -> Result<(Connection, bool)> {
    use rusqlite::OpenFlags;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(text)?;
    let page: i64 = (db.query_row("PRAGMA page_size", [], |r| r.get(0))).map_err(text)?;
    let tuned = page == sqlite::TUNED_PAGE_SIZE;
    if tuned {
        db.execute_batch(sqlite::TUNED_CONNECTION).map_err(text)?;
    }
    Ok((db, tuned))
}

/// SQLite's statement of the rows with `column` below a value, by the full scan (`scan`), by the index (`index`) or by
/// its own plan (`plan`).
fn sqlite_below<'c>(
    db: &'c Connection,
    column: &str,
    access: &str,
) -> Result<rusqlite::Statement<'c>> {
    // `NOT INDEXED` does not keep SQLite from an index of a `WITHOUT ROWID` table; a unary `+` on the column does.
    let (by, plus) = match access {
        "scan" => (String::new(), "+"),
        "index" => (format!("INDEXED BY ix_{column}"), ""),
        "plan" => (String::new(), ""),
        other => return Err(format!("camino desconocido: {other}")),
    };
    db.prepare(&format!(
        "SELECT id, name FROM t {by} WHERE {plus}{column} < ?1"
    ))
    .map_err(text)
}

/// Executes `statement` with `below` and reads its rows as [`run`] reads Krummi's: the seconds and the rows.
fn sqlite_run(statement: &mut rusqlite::Statement<'_>, below: i64) -> Result<(f64, u64)> {
    let start = Instant::now();
    let mut rows = statement.query([below]).map_err(text)?;
    let (mut count, mut sum) = (0u64, 0i64);
    while let Some(row) = rows.next().map_err(text)? {
        sum = sum.wrapping_add(row.get_ref(0).and_then(|v| Ok(v.as_i64()?)).map_err(text)?);
        let name = row
            .get_ref(1)
            .and_then(|v| Ok(v.as_bytes()?))
            .map_err(text)?;
        sum = sum.wrapping_add(name.len() as i64);
        count += 1;
    }
    std::hint::black_box(sum);
    Ok((start.elapsed().as_secs_f64(), count))
}

/// The median of `runs` timings of [`sqlite_run`] after one that is not timed, in seconds.
fn sqlite_median(statement: &mut rusqlite::Statement<'_>, below: i64, runs: usize) -> Result<f64> {
    let mut seconds = Vec::with_capacity(runs);
    for i in 0..=runs {
        let (s, got) = sqlite_run(statement, below)?;
        if got != below as u64 {
            return Err(format!("SQLite: {got} filas en vez de {below}"));
        }
        if i > 0 {
            seconds.push(s);
        }
    }
    seconds.sort_by(f64::total_cmp);
    Ok(seconds[runs / 2])
}

/// What SQLite's own plan of the rows with `column` below `below` reads: `indice` or `recorrido`.
fn sqlite_chooses(db: &Connection, column: &str, below: i64) -> Result<&'static str> {
    let sql = format!("EXPLAIN QUERY PLAN SELECT id, name FROM t WHERE {column} < ?1");
    let mut plan = db.prepare(&sql).map_err(text)?;
    let details: Vec<String> = (plan.query_map([below], |r| r.get::<_, String>(3)))
        .map_err(text)?
        .collect::<std::result::Result<_, _>>()
        .map_err(text)?;
    Ok(if details.iter().any(|d| d.contains("INDEX ix_")) {
        "indice"
    } else {
        "recorrido"
    })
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

fn measure(store: &Store, db: Option<&Connection>, runs: usize) -> Result<()> {
    let tx = store.read().map_err(text)?;
    let table = tx.open_table("t").map_err(text)?;
    let total = tx.row_count(&table).map_err(text)?;
    println!(
        "columna\tpor_mil\tfilas\trecorrido_ms\tindice_ms\tcosto_recorrido\tcosto_indice\telige\tconsulta_ms\t\
         sqlite_recorrido_ms\tsqlite_indice_ms\tsqlite_elige\tsqlite_consulta_ms"
    );
    // SQLite reads in one transaction too, begun outside the measured time.
    if let Some(db) = db {
        db.execute_batch("BEGIN").map_err(text)?;
    }
    for column in ["rnd", "seq", "grp"] {
        let statement = below(&tx, column)?;
        for per_mille in FRACTIONS {
            let rows = total * per_mille / 1_000;
            let mut args = statement.args();
            args.set(0, Value::I64(rows as i64)).map_err(text)?;
            let considered = statement.considered(&tx, &args).map_err(text)?;
            let scan = position(&considered, "full scan")?;
            let index = position(&considered, &format!("index ix_{column}"))?;
            let sqlite = match db {
                Some(db) => {
                    let mut times = Vec::new();
                    for access in ["scan", "index", "plan"] {
                        let mut statement = sqlite_below(db, column, access)?;
                        times.push(1e3 * sqlite_median(&mut statement, rows as i64, runs)?);
                    }
                    let chooses = sqlite_chooses(db, column, rows as i64)?;
                    format!(
                        "{:.3}\t{:.3}\t{chooses}\t{:.3}",
                        times[0], times[1], times[2]
                    )
                }
                None => "-\t-\t-\t-".to_owned(),
            };
            println!(
                "{column}\t{per_mille}\t{rows}\t{:.3}\t{:.3}\t{:.0}\t{:.0}\t{}\t{:.3}\t{sqlite}",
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
            "claves\t{per_mille}\t{rows}\t-\t{:.3}\t-\t-\t-\t-\t-\t-\t-\t-",
            1e3 * median(&tx, &statement, &args, Some(keys_path), runs, rows)?
        );
    }
    if let Some(db) = db {
        db.execute_batch("COMMIT").map_err(text)?;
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
            let (mut rows, mut text_len, mut tuned) = (1_000_000, table_data::NAME_LEN, false);
            let mut options = options.iter();
            while let Some(option) = options.next() {
                let mut value = || options.next().ok_or(format!("falta el valor de {option}"));
                match *option {
                    "--filas" => rows = number(value()?)?,
                    "--texto" => text_len = number(value()?)? as usize,
                    "--sqlite-ajustado" => tuned = true,
                    other => return Err(format!("opción desconocida: {other}")),
                }
            }
            let sqlite = sqlite_path(folder);
            if sqlite.exists() {
                return Err(format!("ya existe {}", sqlite.display()));
            }
            let store = open().and_then(|s| load(&s, rows, text_len).map(|()| s))?;
            sqlite_load(&sqlite, rows, text_len, tuned)?;
            store
        }
        ["medir", options @ ..] => {
            let runs = match options {
                [] => 5,
                ["--repeticiones", n] => number(n)?.max(1) as usize,
                other => return Err(format!("opción desconocida: {}", other.join(" "))),
            };
            let path = sqlite_path(folder);
            let db = match path.exists() {
                true => {
                    let (db, tuned) = sqlite_open(&path)?;
                    eprintln!("SQLite {}.", sqlite::settings_name(tuned));
                    Some(db)
                }
                false => None,
            };
            open().and_then(|s| measure(&s, db.as_ref(), runs).map(|()| s))?
        }
        ["una", column, per_mille, access] if access.starts_with("sqlite-") => {
            // The rows of Krummi's table, which has the same: counting SQLite's would read it.
            let store = open()?;
            let total = {
                let tx = store.read().map_err(text)?;
                let table = tx.open_table("t").map_err(text)?;
                tx.row_count(&table).map_err(text)?
            };
            store.close().map_err(text)?;
            let rows = (total * number(per_mille)? / 1_000) as i64;
            let (db, _) = sqlite_open(&sqlite_path(folder))?;
            let mut statement = sqlite_below(&db, column, &access["sqlite-".len()..])?;
            let (seconds, got) = sqlite_run(&mut statement, rows)?;
            if got != rows as u64 {
                return Err(format!("SQLite: {got} filas en vez de {rows}"));
            }
            println!("{column}\t{per_mille}\t{access}\t{:.3}", 1e3 * seconds);
            return Ok(());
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
