//! The Krummi side of the comparison of 17.4 with PostgreSQL and pgvector (VQ16 of the vectors in queries PRD), outside
//! the benchmark and without threshold: the same three queries on the same data, measured here as statements and in
//! PostgreSQL by `scripts/bench/pgvector_compare.py --consultas`, whose report the closing report sets beside this one.
//!
//! `cargo run --release -p krummi-bench --example vector_queries -- <new folder> [--reducida]`
//!
//! It writes, in the new folder, the data of W38 and W39 for the PostgreSQL side ([`krummi_bench::vector_data`]: 100,000
//! rows, or 10,000 with `--reducida`): `vecinos-base.fvecs` (the vectors of the rows, row `k` with key `k` and category
//! `k mod 10`), `vecinos-consultas.fvecs` (the query vectors) and `vecinos.json` (the rows, the dimension, the
//! categories, `k`, the radius, the queries, and the lists and probes of Krummi's vector index, which the PostgreSQL side
//! gives its IVFFlat index); then it builds the store of W38 and W39 in `krummi/` and measures, one thread, each query
//! once to warm up and then [`QUERIES`] times, each execution in a read of its own, with p50 and p95:
//!
//! 1. W38's statement: `nearest` exact, `k` of 10, the filter `cat = i mod 10`.
//! 2. W39's statement: `nearest` with the approximate path allowed, `k` of 10, no filter; recall@10 against the exact
//!    search of 7.6.
//! 3. A distance threshold: the rows whose `l2` distance is below [`vector_data::RADIUS`] (no index serves it).
//!
//! The Markdown section goes to `krummi.md` in the folder and to standard output. Its messages are in Spanish
//! (repository rule).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use krummi::table::DEFAULT_PROBE_SHARE;
use krummi::table::value::Value;
use krummi::{Store, StoreOptions};
use krummi_bench::vector_data::{self, CATEGORIES, DIM, K, RADIUS};
use krummi_bench::worker::vectors::{self, Checksum, NeighbourStatement, Searches};
use krummi_bench::workload::{NEAREST_ROWS, NEAREST_ROWS_REDUCED};

type Result<T> = std::result::Result<T, String>;

/// The executions of each query that are timed, after one warm-up pass, as the PostgreSQL side does.
const QUERIES: u64 = 100;

/// The files of the data, as the PostgreSQL side reads them.
const BASE_FILE: &str = "vecinos-base.fvecs";
const QUERY_FILE: &str = "vecinos-consultas.fvecs";
const PARAMS_FILE: &str = "vecinos.json";
const REPORT_FILE: &str = "krummi.md";

/// Writes `vectors` in the `fvecs` format: each vector as its dimension, a little-endian `i32`, and its elements,
/// little-endian `f32`s.
fn write_fvecs(path: &Path, vectors: &[f32]) -> Result<()> {
    let mut bytes = Vec::with_capacity(vectors.len() / DIM * (4 + 4 * DIM));
    for vector in vectors.as_chunks::<DIM>().0 {
        bytes.extend_from_slice(&(DIM as i32).to_le_bytes());
        bytes.extend_from_slice(&vector_data::vector_bytes(vector));
    }
    fs::write(path, bytes).map_err(|e| format!("no se puede escribir {}: {e}", path.display()))
}

/// The percentile `p` (0 to 100) of `times`, in milliseconds, as the PostgreSQL side computes it.
fn percentile(times: &mut [Duration], p: f64) -> f64 {
    times.sort();
    let at = ((times.len() as f64 - 1.0) * p / 100.0).round() as usize;
    times[at].as_secs_f64() * 1000.0
}

/// What one query gave over its timed executions.
struct Measure {
    rows: u64,
    recall: Option<f64>,
    p50: f64,
    p95: f64,
}

/// Executes `statement` once per search, `set` setting its parameters other than the query vector: a warm-up pass,
/// then the timed one, each execution in a read of its own. `truth`, when given, gives the recall@10 of the keys found.
fn measure(
    store: &Store,
    statement: &NeighbourStatement,
    searches: &Searches,
    set: impl Fn(&mut krummi_query::Args, usize) -> Result<()>,
    truth: Option<&[Vec<u64>]>,
) -> Result<Measure> {
    let mut args = statement.statement.args();
    let mut run = |i: usize| -> Result<(Checksum, Vec<u64>, Duration)> {
        set(&mut args, i)?;
        let start = Instant::now();
        let tx = store.read().map_err(|e| e.to_string())?;
        let mut checksum = Checksum::new();
        let mut keys = Vec::new();
        vectors::execute(
            &tx,
            statement,
            &mut args,
            searches.vector(i),
            &mut checksum,
            Some(&mut keys),
        )?;
        drop(tx);
        Ok((checksum, keys, start.elapsed()))
    };
    for i in 0..searches.len() {
        run(i)?;
    }
    let (mut rows, mut hits) = (0u64, 0usize);
    let mut times = Vec::with_capacity(searches.len());
    for i in 0..searches.len() {
        let (checksum, keys, time) = run(i)?;
        rows += checksum.rows;
        if let Some(truth) = truth {
            hits += keys.iter().filter(|k| truth[i].contains(k)).count();
        }
        times.push(time);
    }
    Ok(Measure {
        rows,
        recall: truth.map(|_| hits as f64 / (K as usize * searches.len()) as f64),
        p50: percentile(&mut times, 50.0),
        p95: percentile(&mut times, 95.0),
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or("falta la carpeta")?);
    let mut rows = NEAREST_ROWS;
    for arg in args {
        match arg.as_str() {
            "--reducida" => rows = NEAREST_ROWS_REDUCED,
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    if folder.exists() {
        return Err(format!("la carpeta {} ya existe", folder.display()));
    }
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    write_fvecs(&folder.join(BASE_FILE), &vector_data::row_vectors(rows))?;
    write_fvecs(
        &folder.join(QUERY_FILE),
        &vector_data::query_vectors(QUERIES),
    )?;

    let store =
        Store::open(folder.join("krummi"), &StoreOptions::default()).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let lists = vectors::load(&store, rows)?;
    let load_time = started.elapsed();
    let probes = ((lists as f64 * DEFAULT_PROBE_SHARE).ceil() as u64).max(1);
    let params = format!(
        "{{\"filas\":{rows},\"dimension\":{DIM},\"categorias\":{CATEGORIES},\"k\":{K},\"radio\":{RADIUS},\"consultas\":{QUERIES},\"listas\":{lists},\"sondeos\":{probes}}}\n"
    );
    fs::write(folder.join(PARAMS_FILE), params).map_err(|e| e.to_string())?;

    let searches = Searches::new(QUERIES);
    let exact = vectors::prepare(&store, vectors::EXACT)?;
    let approximate = vectors::prepare(&store, vectors::APPROXIMATE)?;
    let within = vectors::prepare(&store, vectors::WITHIN)?;
    let truth = vectors::exact_truth(&store, &searches)?;
    let k = |args: &mut krummi_query::Args| args.set(1, Value::U64(K)).map_err(|e| e.to_string());
    let w38 = measure(
        &store,
        &exact,
        &searches,
        |args, i| {
            k(args)?;
            args.set(2, Value::U8(searches.category(i)))
                .map_err(|e| e.to_string())
        },
        None,
    )?;
    let w39 = measure(
        &store,
        &approximate,
        &searches,
        |args, _| k(args),
        Some(&truth),
    )?;
    let threshold = measure(
        &store,
        &within,
        &searches,
        |args, _| args.set(1, Value::F64(RADIUS)).map_err(|e| e.to_string()),
        None,
    )?;
    drop((exact, approximate, within));
    store.close().map_err(|e| e.to_string())?;

    let row = |name: &str, m: &Measure| {
        let recall = m.recall.map_or("exacto".to_string(), |r| format!("{r:.4}"));
        format!(
            "| {name} | {:.1} | {recall} | {:.2} | {:.2} |\n",
            m.rows as f64 / QUERIES as f64,
            m.p50,
            m.p95
        )
    };
    let mut text = format!("## Krummi, consultas de 17.4 ({rows} filas de {DIM} dimensiones)\n\n");
    text += &format!(
        "- Sentencias preparadas una vez; cada ejecución en una lectura propia, un hilo, una pasada previa y {QUERIES} medidas por consulta.\n"
    );
    text += &format!(
        "- Índice vectorial `l2` de {lists} listas, {probes} sondeos (los de 7.6); carga e índice listo en {:.1} s.\n\n",
        load_time.as_secs_f64()
    );
    text +=
        "| Consulta | Filas por consulta | recall@10 | p50 ms | p95 ms |\n|---|---|---|---|---|\n";
    text += &row("W38: `nearest` exacto, k = 10, `cat = v`", &w38);
    text += &row("W39: `nearest` con permiso, k = 10, sin filtro", &w39);
    text += &row(&format!("Umbral: distancia `l2` < {RADIUS}"), &threshold);
    text += "\n";
    print!("{text}");
    let mut report = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(REPORT_FILE))
        .map_err(|e| e.to_string())?;
    report.write_all(text.as_bytes()).map_err(|e| e.to_string())
}
