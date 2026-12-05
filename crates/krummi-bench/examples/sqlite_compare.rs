//! The comparison of the single-table queries with SQLite (CU22 of `docs/prd/krummi/queries/queries-single-table.prd.md`,
//! CS14 of the queries PRD), for the closing report and without threshold: the statements of W33, W34 and W35 and a
//! query that filters by an interval of `n`, orders by `ts` descending and limits to 20, each in Krummi with
//! `krummi-query` and in SQLite with the same query in SQL.
//!
//! Both engines hold the same table before anything is measured: W30's, with W23's rows and the indexes on `n` and on
//! `ts` (SQLite: a `WITHOUT ROWID` table, so its rows live in the primary key's tree as Krummi's do, with `ix_n` and
//! `ix_ts`, then `ANALYZE`), SQLite in write-ahead log mode (`journal_mode=WAL`). Each statement is prepared once,
//! outside the measured time; each operation sets its values, executes it and reads every column of every row, with
//! the checksums of the benchmark (`table_data`), which both engines must give. Each measure runs in one read
//! transaction, as the benchmark's loads, and its metric is the rows read per second, the operations of W33–W35;
//! the fourth query does as many executions as W34 has ranges, divided by 100, over intervals of `n` of a hundredth of
//! its domain that start at the `n` of W31's rows.
//!
//! Usage: `cargo run --release -p krummi-bench --example sqlite_compare -- <new work folder> [--completa]
//! [--sqlite-ajustado]`. Without
//! `--completa`, the quantities of the reduced run (10,000 rows, 1 measured repetition), a quick check; with it, those
//! of the complete run (1,000,000 rows, 1 warm-up and 3 measured repetitions, the median). Prints a Markdown table.
//! With `--sqlite-ajustado`, SQLite is tuned instead of left with its defaults: pages of 8 KiB, as Krummi's, the file
//! mapped, as Krummi reads its own, and a page cache that holds the whole database.

use std::path::{Path, PathBuf};
use std::time::Instant;

use krummi::table::value::Value;
use krummi::{Store, StoreOptions};
use krummi_bench::measure::{Repetition, load_metric, ratio_text, whole};
use krummi_bench::table_data::{self, ID_LEN, KeyKind};
use krummi_bench::worker::tables;
use krummi_bench::workload::{Load, Scale, params};
use rusqlite::Connection;

type Result<T> = std::result::Result<T, String>;

/// The query of the comparison that only it has: an interval of `n`, by `ts` descending, the first `param 2`.
const N_INTERVALS: &str = r#"{"krummi":"query/1","table":"table","params":[{"type":"i64"},{"type":"i64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":2},"input":{"op":"sort","keys":[{"col":"ts","desc":true}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"ge","col":"n","value":{"param":0}},{"op":"le","col":"n","value":{"param":1}}]},"input":{"op":"scan"}}}}}"#;

/// The rows of the fourth query.
const N_LIMIT: u64 = 20;

/// The same table in SQLite: the columns of the benchmark's in their order, the primary key `id`.
const SCHEMA: &str =
    "CREATE TABLE t (id BLOB NOT NULL PRIMARY KEY, n INTEGER NOT NULL, x REAL NOT NULL, \
     ts INTEGER NOT NULL, flag INTEGER NOT NULL, name TEXT NOT NULL) WITHOUT ROWID;
     CREATE INDEX ix_n ON t (n);
     CREATE INDEX ix_ts ON t (ts);";

const COLUMNS: &str = "id, n, x, ts, flag, name";

/// The settings of a tuned SQLite (`--sqlite-ajustado`) for each connection: the file mapped, as Krummi reads its own, up
/// to the most that the bundled SQLite maps, and a page cache that holds the whole database, of up to 4 GiB.
const SQLITE_TUNED: &str = "PRAGMA mmap_size = 2147418112; PRAGMA cache_size = -4194304;";

/// The page size of a tuned SQLite, Krummi's, set before anything is written.
const SQLITE_TUNED_PAGE: &str = "PRAGMA page_size = 8192;";

/// The data of every measure, generated before anything is timed.
struct Data {
    /// W33: the keys W26 reads, in its order.
    keys: Vec<[u8; ID_LEN]>,
    /// W34: the keys where W27's ranges start, and their length.
    starts: Vec<[u8; ID_LEN]>,
    range_len: u64,
    /// W35: the values of `ts` where W32's ranges start.
    ts_starts: Vec<i64>,
    /// The fourth query: its intervals of `n`, both ends included.
    intervals: Vec<(i64, i64)>,
}

impl Data {
    fn new(scale: Scale) -> Data {
        let n = params(Load::W33, scale).entries;
        let ranges = params(Load::W34, scale);
        let ts_ranges = params(Load::W35, scale).ranges;
        // A hundredth of the domain of `n`, which is uniform over every `i64`.
        let width = (u64::MAX / 100) as i64;
        let mut lows = table_data::order(table_data::W31, n);
        lows.truncate((ranges.ranges / 100).max(1) as usize);
        Data {
            keys: ulid_keys(table_data::order(table_data::W26, n)),
            starts: ulid_keys(table_data::range_starts(n, ranges.ranges)),
            range_len: ranges.range_len,
            ts_starts: table_data::index_range_starts(n, ts_ranges)
                .into_iter()
                .map(|r| table_data::ts(u64::from(r)))
                .collect(),
            intervals: lows
                .into_iter()
                .map(|r| {
                    let low = table_data::n(u64::from(r));
                    (low, low.saturating_add(width))
                })
                .collect(),
        }
    }
}

fn ulid_keys(rows: Vec<u32>) -> Vec<[u8; ID_LEN]> {
    rows.into_iter()
        .map(|r| table_data::key(u64::from(r), KeyKind::Ulid))
        .collect()
}

/// Krummi's store with W30's table and its rows, in `folder`.
fn krummi_store(folder: &Path, rows: u64) -> Result<Store> {
    let store = Store::open(folder, &StoreOptions::default()).map_err(|e| e.to_string())?;
    tables::load_indexed(&store, rows)?;
    Ok(store)
}

/// SQLite's database with the same table, rows and indexes, in write-ahead log mode, in `file`.
fn sqlite_database(file: &Path, rows: u64, tuned: bool) -> Result<Connection> {
    let fail = |e: rusqlite::Error| e.to_string();
    let mut db = Connection::open(file).map_err(fail)?;
    if tuned {
        db.execute_batch(SQLITE_TUNED_PAGE).map_err(fail)?;
        db.execute_batch(SQLITE_TUNED).map_err(fail)?;
    }
    let mode: String = db
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .map_err(fail)?;
    if mode != "wal" {
        return Err(format!("SQLite no pasa al modo WAL: {mode}"));
    }
    db.execute_batch(SCHEMA).map_err(fail)?;
    let tx = db.transaction().map_err(fail)?;
    {
        let mut insert = tx
            .prepare("INSERT INTO t VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
            .map_err(fail)?;
        for row in table_data::rows(rows, KeyKind::Ulid) {
            insert
                .execute(rusqlite::params![
                    &row.id[..],
                    row.n,
                    row.x,
                    row.ts,
                    row.flag,
                    row.name_str()
                ])
                .map_err(fail)?;
        }
    }
    tx.commit().map_err(fail)?;
    db.execute_batch("ANALYZE").map_err(fail)?;
    Ok(db)
}

/// The checksum of a row of SQLite with the columns of [`COLUMNS`], as the benchmark's of the same row.
fn sqlite_checksum(row: &rusqlite::Row<'_>) -> rusqlite::Result<u64> {
    let id = row.get_ref(0)?.as_blob()?;
    let n = row.get_ref(1)?.as_i64()?;
    let x = row.get_ref(2)?.as_f64()?;
    let ts = row.get_ref(3)?.as_i64()?;
    let flag = row.get_ref(4)?.as_i64()? != 0;
    let name = row.get_ref(5)?.as_bytes()?;
    Ok(table_data::checksum(id, n, x, ts, flag, name))
}

/// The number of rows and the sum of their checksums of `statement` executed, in one read transaction of `db`, with
/// each of `values`.
fn sqlite_rows<P: rusqlite::Params>(
    db: &Connection,
    statement: &mut rusqlite::Statement<'_>,
    values: impl IntoIterator<Item = P>,
) -> Result<(u64, u64)> {
    let fail = |e: rusqlite::Error| e.to_string();
    db.execute_batch("BEGIN").map_err(fail)?;
    let (mut count, mut sum) = (0u64, 0u64);
    for params in values {
        let mut rows = statement.query(params).map_err(fail)?;
        while let Some(row) = rows.next().map_err(fail)? {
            sum = sum.wrapping_add(sqlite_checksum(row).map_err(fail)?);
            count += 1;
        }
    }
    db.execute_batch("COMMIT").map_err(fail)?;
    Ok((count, sum))
}

/// Krummi's fourth query: `statement` ([`N_INTERVALS`]) executed in one read with each of `intervals`.
fn krummi_n_intervals(
    store: &Store,
    statement: &tables::QueryStatement,
    intervals: &[(i64, i64)],
) -> Result<(u64, u64)> {
    let fail = |e: krummi::Error| e.to_string();
    let tx = store.read().map_err(fail)?;
    let mut args = statement.statement.args();
    let (mut count, mut sum) = (0u64, 0u64);
    for &(low, high) in intervals {
        args.set(0, Value::I64(low)).map_err(fail)?;
        args.set(1, Value::I64(high)).map_err(fail)?;
        args.set(2, Value::U64(N_LIMIT)).map_err(fail)?;
        let (read, checksum) = tables::run_query(&tx, statement, &args, |_| Ok(()))?;
        count += read;
        sum = sum.wrapping_add(checksum);
    }
    Ok((count, sum))
}

/// The metric of `measure` at `scale`: the median of the rows read per second of its measured repetitions, after its
/// warm-up (K8). Every repetition must read `expected`, or both engines the same when it is `None`.
fn metric(
    scale: Scale,
    expected: &mut Option<(u64, u64)>,
    mut measure: impl FnMut() -> Result<(u64, u64)>,
) -> Result<f64> {
    let (warmups, measured) = scale.repetitions();
    let mut repetitions = Vec::new();
    for index in 0..warmups + measured {
        let start = Instant::now();
        let read = measure()?;
        let nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        match *expected {
            Some(rows) if rows != read => {
                return Err(format!(
                    "se leyeron {} filas con suma {} y se esperaban {} con suma {}",
                    read.0, read.1, rows.0, rows.1
                ));
            }
            Some(_) => {}
            None => *expected = Some(read),
        }
        repetitions.push(Repetition {
            index,
            operations: read.0,
            nanos,
        });
    }
    Ok(load_metric(&repetitions, warmups))
}

fn run(folder: &Path, scale: Scale, tuned: bool) -> Result<()> {
    std::fs::create_dir(folder)
        .map_err(|e| format!("no se puede crear la carpeta {}: {e}", folder.display()))?;
    let rows = params(Load::W33, scale).entries;
    let data = Data::new(scale);
    eprintln!("Cargando {rows} filas en Krummi y en SQLite…");
    let store = krummi_store(&folder.join("krummi"), rows)?;
    let db = sqlite_database(&folder.join("sqlite.db"), rows, tuned)?;
    let fail = |e: rusqlite::Error| e.to_string();
    let sql = |filter: &str| format!("SELECT {COLUMNS} FROM t WHERE {filter}");

    let len = data.range_len as i64;
    // Each measure in a block of its own: a statement must be gone before Krummi's store closes.
    let w33 = {
        // By the primary key, the checksum of every row.
        let statement = tables::prepare(&store, tables::READ_BY_KEY)?;
        let mut select = db.prepare(&sql("id = ?1")).map_err(fail)?;
        let mut expected = Some((rows, table_data::expected_read_sum(rows)));
        let k = metric(scale, &mut expected, || {
            let sum = tables::query_by_key(&store, &statement, &data.keys)?;
            Ok((data.keys.len() as u64, sum))
        })?;
        let s = metric(scale, &mut expected, || {
            sqlite_rows(&db, &mut select, data.keys.iter().map(|k| [&k[..]]))
        })?;
        (k, s)
    };
    let w34 = {
        // Ranges of the primary key.
        let p = params(Load::W34, scale);
        let statement = tables::prepare(&store, tables::RANGES)?;
        let mut select = (db.prepare(&sql("id >= ?1 ORDER BY id LIMIT ?2"))).map_err(fail)?;
        let mut expected = Some(table_data::expected_ranges(rows, p.ranges, p.range_len));
        let k = metric(scale, &mut expected, || {
            tables::query_ranges(&store, &statement, &data.starts, data.range_len)
        })?;
        let s = metric(scale, &mut expected, || {
            let values = data.starts.iter().map(|k| (&k[..], len));
            sqlite_rows(&db, &mut select, values)
        })?;
        (k, s)
    };
    let w35 = {
        // Ranges of `ix_ts`.
        let p = params(Load::W35, scale);
        let statement = tables::prepare(&store, tables::INDEX_RANGES)?;
        let mut select = (db.prepare(&sql("ts >= ?1 ORDER BY ts, id LIMIT ?2"))).map_err(fail)?;
        let rows_read = table_data::expected_index_ranges(rows, p.ranges, p.range_len);
        let mut expected = Some(rows_read);
        let k = metric(scale, &mut expected, || {
            tables::query_index_ranges(&store, &statement, &data.ts_starts, data.range_len)
        })?;
        let s = metric(scale, &mut expected, || {
            let values = data.ts_starts.iter().map(|&ts| (ts, len));
            sqlite_rows(&db, &mut select, values)
        })?;
        (k, s)
    };
    let by_n = {
        // The interval of `n` by `ts` descending: both engines must read the same rows.
        let statement = tables::prepare(&store, N_INTERVALS)?;
        let order = "n BETWEEN ?1 AND ?2 ORDER BY ts DESC LIMIT ?3";
        let mut select = db.prepare(&sql(order)).map_err(fail)?;
        let mut expected = None;
        let k = metric(scale, &mut expected, || {
            krummi_n_intervals(&store, &statement, &data.intervals)
        })?;
        let limit = N_LIMIT as i64;
        let s = metric(scale, &mut expected, || {
            let values = data.intervals.iter();
            let values = values.map(|&(low, high)| (low, high, limit));
            sqlite_rows(&db, &mut select, values)
        })?;
        (k, s)
    };
    let results = [
        (Load::W33.name(), w33),
        (Load::W34.name(), w34),
        (Load::W35.name(), w35),
        ("intervalo-de-n-por-ts-descendente", by_n),
    ];

    let (warmups, measured) = scale.repetitions();
    let config = if tuned { "ajustado" } else { "por defecto" };
    println!("SQLite {config}.");
    println!(
        "Filas: {rows}; repeticiones: {warmups} previa(s) y {measured} medida(s), mediana; filas leídas por segundo.\n"
    );
    println!("| Consulta | Krummi | SQLite | Krummi / SQLite |");
    println!("|---|---|---|---|");
    for (name, (k, s)) in results {
        println!(
            "| {name} | {} | {} | {} |",
            whole(k),
            whole(s),
            ratio_text(k, s)
        );
    }
    drop(db);
    store.close().map_err(|e| e.to_string())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(folder) = args.next().map(PathBuf::from) else {
        eprintln!(
            "Uso: sqlite_compare <carpeta de trabajo nueva> [--completa] [--sqlite-ajustado]"
        );
        std::process::exit(2);
    };
    let (mut scale, mut tuned) = (Scale::Reduced, false);
    let mut options = args.peekable();
    if options.peek().map(String::as_str) == Some("--completa") {
        (scale, _) = (Scale::Full, options.next());
    }
    if options.peek().map(String::as_str) == Some("--sqlite-ajustado") {
        (tuned, _) = (true, options.next());
    }
    if let Some(extra) = options.next() {
        eprintln!("Opción no válida: {extra}");
        std::process::exit(2);
    }
    if let Err(e) = run(&folder, scale, tuned) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
