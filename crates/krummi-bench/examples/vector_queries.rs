//! The Krummi side of the comparison of 17.4 with PostgreSQL and pgvector (VQ16 of the vectors in queries PRD, NV8 of
//! the vector kernels PRD), outside the benchmark and without threshold: the same three queries on the same data, and
//! three cosine queries on the data of W40 and W41, measured here as statements and in PostgreSQL by
//! `scripts/bench/pgvector_compare.py --consultas`, whose report the closing report sets beside this one.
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
//! Then, always, the same on the data of W40 and W41 ([`vector_data::COSINE`]: normalized vectors of 768 elements, a
//! cosine column and a cosine vector index), in `coseno-base.fvecs`, `coseno-consultas.fvecs`, `coseno.json` and the
//! store `krummi-coseno/`: W40's statement, W41's, and a cosine distance threshold without a filter below
//! [`vector_data::COSINE_RADIUS`].
//!
//! The Markdown sections go to `krummi.md` in the folder and to standard output; the first says, after its line of the
//! vector index, the instruction set of the distance kernels ([`krummi::distance_instructions`], NV5). Its messages are
//! in Spanish (repository rule).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use krummi::table::DEFAULT_PROBE_SHARE;
use krummi::table::value::Value;
use krummi::{Store, StoreOptions};
use krummi_bench::vector_data::{self, CATEGORIES, Data, K};
use krummi_bench::worker::vectors::{self, Checksum, NeighbourStatement, Searches};
use krummi_bench::workload::{NEAREST_ROWS, NEAREST_ROWS_REDUCED};

type Result<T> = std::result::Result<T, String>;

/// The executions of each query that are timed, after one warm-up pass, as the PostgreSQL side does.
const QUERIES: u64 = 100;

/// The file the Markdown sections are appended to.
const REPORT_FILE: &str = "krummi.md";

/// The files of one data set, as the PostgreSQL side reads them (`<prefix>-base.fvecs`, `<prefix>-consultas.fvecs`
/// and `<prefix>.json`), and the folder of its store.
struct Files {
    base: &'static str,
    queries: &'static str,
    params: &'static str,
    store: &'static str,
}

/// The files of the data of W38 and W39.
const L2_FILES: Files = Files {
    base: "vecinos-base.fvecs",
    queries: "vecinos-consultas.fvecs",
    params: "vecinos.json",
    store: "krummi",
};

/// The files of the data of W40 and W41 (NV8).
const COSINE_FILES: Files = Files {
    base: "coseno-base.fvecs",
    queries: "coseno-consultas.fvecs",
    params: "coseno.json",
    store: "krummi-coseno",
};

/// Writes `vectors` in the `fvecs` format: each vector as its dimension, a little-endian `i32`, and its elements,
/// little-endian `f32`s.
fn write_fvecs(path: &Path, vectors: impl Iterator<Item = Vec<f32>>) -> Result<()> {
    let mut bytes = Vec::new();
    for vector in vectors {
        bytes.extend_from_slice(&(vector.len() as i32).to_le_bytes());
        bytes.extend_from_slice(&vector_data::vector_bytes(&vector));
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

/// What the three queries on one data set gave, with the lists and probes of its vector index and the time to load the
/// rows and have the index ready.
struct Comparison {
    lists: u64,
    probes: u64,
    load_time: Duration,
    exact: Measure,
    approximate: Measure,
    threshold: Measure,
}

/// Writes the files of `data` with `rows` rows for the PostgreSQL side, builds its store and measures its three
/// queries: the exact `nearest` with the filter `cat = i mod 10`, the one with the approximate path allowed without a
/// filter (with its recall@10 against the exact search of 7.6), and the distance threshold below `data`'s radius.
fn compare(folder: &Path, data: Data, rows: u64, files: &Files) -> Result<Comparison> {
    write_fvecs(&folder.join(files.base), data.rows(rows))?;
    write_fvecs(&folder.join(files.queries), data.queries(QUERIES))?;

    let store = Store::open(folder.join(files.store), &StoreOptions::default())
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    let lists = vectors::load(&store, data, rows)?;
    let load_time = started.elapsed();
    let probes = ((lists as f64 * DEFAULT_PROBE_SHARE).ceil() as u64).max(1);
    let (dim, radius) = (data.dim, data.radius());
    let params = format!(
        "{{\"filas\":{rows},\"dimension\":{dim},\"categorias\":{CATEGORIES},\"k\":{K},\"radio\":{radius},\"consultas\":{QUERIES},\"listas\":{lists},\"sondeos\":{probes}}}\n"
    );
    fs::write(folder.join(files.params), params).map_err(|e| e.to_string())?;

    let searches = Searches::new(data, QUERIES);
    let exact = vectors::prepare(&store, &vectors::exact_statement(data))?;
    let approximate = vectors::prepare(&store, &vectors::approximate_statement(data))?;
    let within = vectors::prepare(&store, &vectors::within_statement(data))?;
    let truth = vectors::exact_truth(&store, &searches)?;
    let k = |args: &mut krummi_query::Args| args.set(1, Value::U64(K)).map_err(|e| e.to_string());
    let exact_measure = measure(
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
    let approximate_measure = measure(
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
        |args, _| args.set(1, Value::F64(radius)).map_err(|e| e.to_string()),
        None,
    )?;
    drop((exact, approximate, within));
    store.close().map_err(|e| e.to_string())?;
    Ok(Comparison {
        lists,
        probes,
        load_time,
        exact: exact_measure,
        approximate: approximate_measure,
        threshold,
    })
}

/// The header and the separator line of a table of queries; [`row`] writes its rows.
const TABLE_HEAD: &str =
    "| Consulta | Filas por consulta | recall@10 | p50 ms | p95 ms |\n|---|---|---|---|---|\n";

/// A row of a table of queries.
fn row(name: &str, m: &Measure) -> String {
    let recall = m.recall.map_or("exacto".to_string(), |r| format!("{r:.4}"));
    format!(
        "| {name} | {:.1} | {recall} | {:.2} | {:.2} |\n",
        m.rows as f64 / QUERIES as f64,
        m.p50,
        m.p95
    )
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
    let l2 = compare(&folder, vector_data::L2, rows, &L2_FILES)?;
    let cosine = compare(&folder, vector_data::COSINE, rows, &COSINE_FILES)?;

    let (dim, radius) = (vector_data::L2.dim, vector_data::L2.radius());
    let mut text = format!("## Krummi, consultas de 17.4 ({rows} filas de {dim} dimensiones)\n\n");
    text += &format!(
        "- Sentencias preparadas una vez; cada ejecución en una lectura propia, un hilo, una pasada previa y {QUERIES} medidas por consulta.\n"
    );
    text += &format!(
        "- Índice vectorial `l2` de {} listas, {} sondeos (los de 7.6); carga e índice listo en {:.1} s.\n",
        l2.lists,
        l2.probes,
        l2.load_time.as_secs_f64()
    );
    text += &format!(
        "- Instrucciones de las distancias: {}\n\n",
        krummi::distance_instructions()
    );
    text += TABLE_HEAD;
    text += &row("W38: `nearest` exacto, k = 10, `cat = v`", &l2.exact);
    text += &row(
        "W39: `nearest` con permiso, k = 10, sin filtro",
        &l2.approximate,
    );
    text += &row(&format!("Umbral: distancia `l2` < {radius}"), &l2.threshold);
    let (dim, radius) = (vector_data::COSINE.dim, vector_data::COSINE.radius());
    text += &format!("\n## Krummi, consultas de coseno ({rows} filas de {dim} dimensiones)\n\n");
    text += TABLE_HEAD;
    text += &row(
        "W40: `nearest` exacto con coseno, k = 10, `cat = v`",
        &cosine.exact,
    );
    text += &row(
        "W41: `nearest` con permiso con coseno, k = 10, sin filtro",
        &cosine.approximate,
    );
    text += &row(
        &format!("Umbral: distancia `cosine` < {radius}"),
        &cosine.threshold,
    );
    text += "\n";
    print!("{text}");
    let mut report = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(REPORT_FILE))
        .map_err(|e| e.to_string())?;
    report.write_all(text.as_bytes()).map_err(|e| e.to_string())
}
