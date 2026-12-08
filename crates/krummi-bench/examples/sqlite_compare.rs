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
//! It also compares the queries of TJ20 of `docs/prd/krummi/queries/queries-text-json.prd.md`, for the same closing
//! report: W36 and W37 (`json_extract`), on the table of JSON documents of `json_data` (SQLite: a rowid table with the
//! document as text), each executed once with [`PATH_VALUE`], with the keys and checksum of `json_data`; a `prefix` over
//! a text index, `ix_name` on `name` of W30's table in both (SQLite: `LIKE` with `case_sensitive_like`, so that it can
//! use its index), with the first two characters of the `name` of the rows that start the fourth query's intervals; and
//! an `any` over the `lines` array of the documents that keeps those with a line of a given `sku` (SQLite: `EXISTS` over
//! `json_each`), executed once with the `sku` of the first line of the first document. Both engines must give the same
//! rows. The metric of the queries that scan the documents is the rows scanned per second, as W36's; the prefix's,
//! the rows read. The output names which engines read the prefix through `ix_name`.
//!
//! Usage: `cargo run --release -p krummi-bench --example sqlite_compare -- <new work folder> [--completa]
//! [--sqlite-ajustado]`. Without
//! `--completa`, the quantities of the reduced run (10,000 rows, 1 measured repetition), a quick check; with it, those
//! of the complete run (1,000,000 rows, 1 warm-up and 3 measured repetitions, the median). Prints a Markdown table.
//! With `--sqlite-ajustado`, in any order with `--completa`, SQLite is tuned as `krummi_bench::sqlite` describes instead
//! of left with its defaults. The first line of the output names the settings.

use std::path::{Path, PathBuf};
use std::time::Instant;

use krummi::table::value::Value;
use krummi::{IndexDefinition, IndexKey, IndexMode, Store, StoreOptions};
use krummi_bench::json_data::{self, PATH_VALUE};
use krummi_bench::measure::{Repetition, load_metric, ratio_text, whole};
use krummi_bench::sqlite;
use krummi_bench::table_data::{self, ID_LEN, KeyKind};
use krummi_bench::worker::{json_paths, tables};
use krummi_bench::workload::{Load, Scale, params};
use rusqlite::Connection;

type Result<T> = std::result::Result<T, String>;

/// The query of the comparison that only it has: an interval of `n`, by `ts` descending, the first `param 2`.
const N_INTERVALS: &str = r#"{"krummi":"query/1","table":"table","params":[{"type":"i64"},{"type":"i64"},{"type":"u64"}],"root":{"op":"limit","count":{"param":2},"input":{"op":"sort","keys":[{"col":"ts","desc":true}],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"ge","col":"n","value":{"param":0}},{"op":"le","col":"n","value":{"param":1}}]},"input":{"op":"scan"}}}}}"#;

/// The rows of the fourth query.
const N_LIMIT: u64 = 20;

/// The index on `name` of the prefix query.
const IX_NAME: &str = "ix_name";

/// The characters of `name` the prefix query looks for.
const PREFIX_LEN: usize = 2;

/// The prefix query: the rows whose `name` starts with the parameter 0.
const NAME_PREFIX: &str = r#"{"krummi":"query/1.1","table":"table","params":[{"type":"string"}],"root":{"op":"filter","predicate":{"op":"prefix","col":"name","value":{"param":0}},"input":{"op":"scan"}}}"#;

/// The `any` query: the `id` of the documents with a line whose `sku` is the parameter 0.
const ANY_SKU: &str = r#"{"krummi":"query/1.1","table":"docs","params":[{"type":"string"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"any","col":"doc","path":["lines"],"where":{"op":"eq","elem":["sku"],"read":{"type":"string","collation":"binary"},"value":{"param":0}}},"input":{"op":"scan"}}}}"#;

/// The same tables in SQLite: W30's, with the columns of the benchmark's in their order, the primary key `id`, its
/// indexes and `ix_name`; and the documents, with their key as the rowid.
const SCHEMA: &str =
    "CREATE TABLE t (id BLOB NOT NULL PRIMARY KEY, n INTEGER NOT NULL, x REAL NOT NULL, \
     ts INTEGER NOT NULL, flag INTEGER NOT NULL, name TEXT NOT NULL) WITHOUT ROWID;
     CREATE INDEX ix_n ON t (n);
     CREATE INDEX ix_ts ON t (ts);
     CREATE INDEX ix_name ON t (name);
     CREATE TABLE docs (id INTEGER PRIMARY KEY, doc TEXT NOT NULL);";

const COLUMNS: &str = "id, n, x, ts, flag, name";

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
    /// The prefix query: the first characters of the `name` of the rows where those intervals start.
    prefixes: Vec<String>,
    /// The `any` query: the `sku` of the first line of the first document.
    sku: String,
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
        let prefixes = lows
            .iter()
            .map(|&r| {
                let row = table_data::Row::new(u64::from(r), KeyKind::Ulid);
                row.name_str()[..PREFIX_LEN].to_string()
            })
            .collect();
        let (_, first) = json_data::path_documents(1).next().expect("one document");
        const SKU: &str = r#""sku":""#;
        let at = first.find(SKU).expect("a line") + SKU.len();
        let len = first[at..].find('"').expect("the sku's closing quote");
        Data {
            prefixes,
            sku: first[at..at + len].to_string(),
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

/// Krummi's store with W30's table, its rows and `ix_name`, and the table of documents, in `folder`.
fn krummi_store(folder: &Path, rows: u64) -> Result<Store> {
    let fail = |e: krummi::Error| e.to_string();
    let store = Store::open(folder, &StoreOptions::default()).map_err(fail)?;
    tables::load_indexed(&store, rows)?;
    let mut tx = store.write().map_err(fail)?;
    let table = tx.open_table("table").map_err(fail)?;
    let index = IndexDefinition::new(IX_NAME, vec![IndexKey::new("name")]);
    tx.create_index(&table, &index, IndexMode::CreateNew)
        .map_err(fail)?;
    tx.commit().map_err(fail)?;
    json_paths::load(&store, rows, false)?;
    Ok(store)
}

/// SQLite's database with the same table, rows and indexes, in write-ahead log mode, in `file`.
fn sqlite_database(file: &Path, rows: u64, tuned: bool) -> Result<Connection> {
    let fail = |e: rusqlite::Error| e.to_string();
    let mut db = Connection::open(file).map_err(fail)?;
    if tuned {
        db.execute_batch(&sqlite::tuned_page()).map_err(fail)?;
        db.execute_batch(sqlite::TUNED_CONNECTION).map_err(fail)?;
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
        let mut insert = tx
            .prepare("INSERT INTO docs VALUES (?1, ?2)")
            .map_err(fail)?;
        for (k, doc) in json_data::path_documents(rows) {
            insert
                .execute(rusqlite::params![k as i64, doc])
                .map_err(fail)?;
        }
    }
    tx.commit().map_err(fail)?;
    db.execute_batch("ANALYZE; PRAGMA case_sensitive_like = ON")
        .map_err(fail)?;
    Ok(db)
}

/// The key of a row of SQLite whose first column is `id`, an integer, as a checksum: the sum of the keys.
fn sqlite_key(row: &rusqlite::Row<'_>) -> rusqlite::Result<u64> {
    Ok(row.get_ref(0)?.as_i64()? as u64)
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
/// each of `values`: [`sqlite_checksum`] of each row.
fn sqlite_rows<P: rusqlite::Params>(
    db: &Connection,
    statement: &mut rusqlite::Statement<'_>,
    values: impl IntoIterator<Item = P>,
) -> Result<(u64, u64)> {
    sqlite_sums(db, statement, values, sqlite_checksum)
}

/// [`sqlite_rows`] with `checksum` of each row.
fn sqlite_sums<P: rusqlite::Params>(
    db: &Connection,
    statement: &mut rusqlite::Statement<'_>,
    values: impl IntoIterator<Item = P>,
    checksum: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<u64>,
) -> Result<(u64, u64)> {
    let fail = |e: rusqlite::Error| e.to_string();
    db.execute_batch("BEGIN").map_err(fail)?;
    let (mut count, mut sum) = (0u64, 0u64);
    for params in values {
        let mut rows = statement.query(params).map_err(fail)?;
        while let Some(row) = rows.next().map_err(fail)? {
            sum = sum.wrapping_add(checksum(row).map_err(fail)?);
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

/// Krummi's prefix query: `statement` ([`NAME_PREFIX`]) executed in one read with each of `prefixes`.
fn krummi_prefixes(
    store: &Store,
    statement: &tables::QueryStatement,
    prefixes: &[String],
) -> Result<(u64, u64)> {
    let fail = |e: krummi::Error| e.to_string();
    let tx = store.read().map_err(fail)?;
    let mut args = statement.statement.args();
    let (mut count, mut sum) = (0u64, 0u64);
    for prefix in prefixes {
        args.set(0, Value::String(prefix.as_str().into()))
            .map_err(fail)?;
        let (read, checksum) = tables::run_query(&tx, statement, &args, |_| Ok(()))?;
        count += read;
        sum = sum.wrapping_add(checksum);
    }
    Ok((count, sum))
}

/// Whether each engine reads the prefix query through `ix_name`: Krummi's plan explained with `prefix`, SQLite's query
/// plan with `pattern`.
fn prefix_uses_index(
    store: &Store,
    statement: &tables::QueryStatement,
    db: &Connection,
    sql: &str,
    prefix: &str,
) -> Result<(bool, bool)> {
    let tx = store.read().map_err(|e| e.to_string())?;
    let mut args = statement.statement.args();
    args.set(0, Value::String(prefix.into()))
        .map_err(|e| e.to_string())?;
    let explained = krummi_query::explain(
        &tx,
        &statement.statement,
        krummi_query::Explain::WithValues(&args),
    )
    .map_err(|e| e.to_string())?;
    let mut plan = db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .map_err(|e| e.to_string())?;
    let details: Vec<String> = plan
        .query_map([format!("{prefix}%")], |r| r.get::<_, String>(3))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?;
    Ok((
        explained.contains(&format!(r#""{IX_NAME}""#)),
        details.iter().any(|d| d.contains(IX_NAME)),
    ))
}

/// The metric of `measure` at `scale`: the median of the rows read per second of its measured repetitions, after its
/// warm-up (K8), or of the rows scanned when `scanned` gives them. Every repetition must read `expected`, or both
/// engines the same when it is `None`.
fn metric(
    scale: Scale,
    expected: &mut Option<(u64, u64)>,
    scanned: Option<u64>,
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
            operations: scanned.unwrap_or(read.0),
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
        let k = metric(scale, &mut expected, None, || {
            let sum = tables::query_by_key(&store, &statement, &data.keys)?;
            Ok((data.keys.len() as u64, sum))
        })?;
        let s = metric(scale, &mut expected, None, || {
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
        let k = metric(scale, &mut expected, None, || {
            tables::query_ranges(&store, &statement, &data.starts, data.range_len)
        })?;
        let s = metric(scale, &mut expected, None, || {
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
        let k = metric(scale, &mut expected, None, || {
            tables::query_index_ranges(&store, &statement, &data.ts_starts, data.range_len)
        })?;
        let s = metric(scale, &mut expected, None, || {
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
        let k = metric(scale, &mut expected, None, || {
            krummi_n_intervals(&store, &statement, &data.intervals)
        })?;
        let limit = N_LIMIT as i64;
        let s = metric(scale, &mut expected, None, || {
            let values = data.intervals.iter();
            let values = values.map(|&(low, high)| (low, high, limit));
            sqlite_rows(&db, &mut select, values)
        })?;
        (k, s)
    };
    let mut paths = Vec::new();
    for load in [Load::W36, Load::W37] {
        // A JSON path of TJ20: every document scanned, the keys of `json_data`.
        let name = json_data::property(load.number());
        let statement = json_paths::prepare(&store, json_paths::statement_of(load))?;
        let filter = format!("SELECT id FROM docs WHERE json_extract(doc, '$.{name}') = ?1");
        let mut select = db.prepare(&filter).map_err(fail)?;
        let mut expected = Some(json_data::expected_keys(name, rows));
        let k = metric(scale, &mut expected, Some(rows), || {
            json_paths::query_keys(&store, &statement, Value::I64(PATH_VALUE))
        })?;
        let s = metric(scale, &mut expected, Some(rows), || {
            sqlite_sums(&db, &mut select, [[PATH_VALUE]], sqlite_key)
        })?;
        paths.push((load.name(), (k, s)));
    }
    let (prefix, prefix_index) = {
        // A prefix of `name` through `ix_name`: both engines must read the same rows.
        let statement = tables::prepare(&store, NAME_PREFIX)?;
        let like = sql("name LIKE ?1");
        let mut select = db.prepare(&like).map_err(fail)?;
        let uses = prefix_uses_index(&store, &statement, &db, &like, &data.prefixes[0])?;
        let mut expected = None;
        let k = metric(scale, &mut expected, None, || {
            krummi_prefixes(&store, &statement, &data.prefixes)
        })?;
        let s = metric(scale, &mut expected, None, || {
            let patterns = data.prefixes.iter().map(|p| [format!("{p}%")]);
            sqlite_rows(&db, &mut select, patterns)
        })?;
        ((k, s), uses)
    };
    let any = {
        // The documents with a line of `sku`: every document scanned, both engines the same rows.
        let statement = json_paths::prepare(&store, ANY_SKU)?;
        let exists = "SELECT id FROM docs WHERE EXISTS (SELECT 1 FROM json_each(doc, '$.lines') \
                      WHERE json_extract(value, '$.sku') = ?1)";
        let mut select = db.prepare(exists).map_err(fail)?;
        let mut expected = None;
        let sku = Value::String(data.sku.as_str().into());
        let k = metric(scale, &mut expected, Some(rows), || {
            json_paths::query_keys(&store, &statement, sku.clone())
        })?;
        let s = metric(scale, &mut expected, Some(rows), || {
            sqlite_sums(&db, &mut select, [[data.sku.as_str()]], sqlite_key)
        })?;
        if expected.is_none_or(|(count, _)| count == 0) {
            return Err(format!("ningún documento tiene una línea de {}", data.sku));
        }
        (k, s)
    };
    let mut results = vec![
        (Load::W33.name(), w33),
        (Load::W34.name(), w34),
        (Load::W35.name(), w35),
        ("intervalo-de-n-por-ts-descendente", by_n),
    ];
    results.extend(paths);
    results.push(("prefijo-de-name-por-ix_name", prefix));
    results.push(("any-de-lines-por-sku", any));

    let (warmups, measured) = scale.repetitions();
    println!("SQLite {}.", sqlite::settings_name(tuned));
    println!(
        "Filas: {rows}; repeticiones: {warmups} previa(s) y {measured} medida(s), mediana; filas leídas por segundo \
         (en las consultas sobre `docs`, filas recorridas).\n"
    );
    let yes = |uses: bool| if uses { "sí" } else { "no" };
    println!(
        "El prefijo usa `{IX_NAME}`: Krummi {}, SQLite {}.\n",
        yes(prefix_index.0),
        yes(prefix_index.1)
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
    for option in args {
        match option.as_str() {
            "--completa" => scale = Scale::Full,
            "--sqlite-ajustado" => tuned = true,
            other => {
                eprintln!("Opción no válida: {other}");
                std::process::exit(2);
            }
        }
    }
    if let Err(e) = run(&folder, scale, tuned) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
