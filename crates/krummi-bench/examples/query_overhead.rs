//! The overhead of the queries against their direct operations (CU22 of the single-table queries PRD), outside the
//! benchmark: W33 against W26, W34 against W27 and W35 against W32, on the same store and data, with the same
//! functions the benchmark's worker runs, the statements prepared before timing. A quick check of the ratios that the
//! benchmark's thresholds compare; the benchmark's report stays the evidence.
//!
//! `cargo run --release -p krummi-bench --example query_overhead -- <new folder> [--completa] [--solo <load>]
//! [--repeticiones <n>]`
//!
//! `--solo W33`, `W34` or `W35` times only that pair, and `--repeticiones` sets how many timings of each side are
//! taken (5 by default), so that a profile of one pair is mostly its own work rather than the loading of the store.
//!
//! It also times, without a direct reference, a query that the entries of `ix_n` cover: `id` and `n` of the row
//! with each `n` of W26's order (`--solo cubierta` for it alone), to compare planner changes on that shape; and the
//! whole row with each `n` (`--solo estimada`), which `ix_n` does not cover, so that its planner estimates the paths
//! at every execution: all the executions in one read, and with a new read for each (`--solo estimada-nueva`), so
//! that each execution's first estimate is that of its transaction (EC9 of the shared statistics PRD).

use std::path::PathBuf;
use std::time::Instant;

use krummi::table::value::Value;
use krummi::{Store, StoreOptions};
use krummi_bench::table_data::{self, ID_LEN, KeyKind};
use krummi_bench::worker::tables;
use krummi_bench::workload::{Load, Scale, params};
use krummi_query::{ExecuteOptions, Statement};

type Result<T> = std::result::Result<T, String>;

fn ulid_keys(rows: Vec<u32>) -> Vec<[u8; ID_LEN]> {
    rows.into_iter()
        .map(|r| table_data::key(u64::from(r), KeyKind::Ulid))
        .collect()
}

/// The query that the entries of `ix_n` cover: `id` and `n` of the rows with the `n` of the parameter 0.
const COVERED: &str = r#"{"krummi":"query/1","table":"table","params":[{"type":"i64"}],"root":{"op":"project","columns":["id","n"],"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}}"#;

/// The query of the whole rows with the `n` of the parameter 0, which `ix_n` does not cover.
const ESTIMATED: &str = r#"{"krummi":"query/1","table":"table","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#;

/// The rows of `statement`, [`COVERED`] or [`ESTIMATED`] (the load `load` of `--solo`), executed with each of
/// `values`, which must give one row each, with that `n` in its column 1: in one read, or with `fresh` in a new read
/// for each.
fn by_n(
    store: &Store,
    load: &str,
    statement: &Statement,
    values: &[i64],
    fresh: bool,
) -> Result<u64> {
    let mut tx = store.read().map_err(|e| e.to_string())?;
    let mut args = statement.args();
    let mut rows = 0;
    for &n in values {
        if fresh {
            drop(tx);
            tx = store.read().map_err(|e| e.to_string())?;
        }
        args.set(0, Value::I64(n)).map_err(|e| e.to_string())?;
        let mut cursor = statement
            .execute(&tx, &args, &ExecuteOptions::default())
            .map_err(|e| e.to_string())?;
        loop {
            let batch = cursor.next_batch().map_err(|e| e.to_string())?;
            if batch.is_empty() {
                break;
            }
            for row in batch.iter() {
                if row.value(1) != Some(Value::I64(n)) {
                    return Err(format!("la consulta {load} no dio la fila de n = {n}"));
                }
                rows += 1;
            }
        }
    }
    if rows != values.len() as u64 {
        return Err(format!("la consulta {load} dio {rows} filas"));
    }
    Ok(rows)
}

/// The best of `runs` timings of `f`, in seconds.
fn best(runs: usize, mut f: impl FnMut() -> Result<u64>) -> Result<(f64, u64)> {
    let mut seconds = f64::INFINITY;
    let mut rows = 0;
    for _ in 0..runs {
        let start = Instant::now();
        rows = f()?;
        seconds = seconds.min(start.elapsed().as_secs_f64());
    }
    Ok((seconds, rows))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or("falta la carpeta")?);
    let mut scale = Scale::Reduced;
    let mut only = None;
    let mut runs = 5;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--completa" => scale = Scale::Full,
            "--solo" => {
                let load = args.next().ok_or("falta la carga de --solo")?;
                if ![
                    "W33",
                    "W34",
                    "W35",
                    "cubierta",
                    "estimada",
                    "estimada-nueva",
                ]
                .contains(&load.as_str())
                {
                    return Err(format!("carga desconocida: {load}"));
                }
                only = Some(load);
            }
            "--repeticiones" => {
                runs = args
                    .next()
                    .and_then(|n| n.parse().ok())
                    .filter(|&n: &usize| n > 0)
                    .ok_or("--repeticiones necesita un entero positivo")?;
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    let wanted = |load: &str| only.as_deref().is_none_or(|o| o == load);
    let n = params(Load::W33, scale).entries;
    let ranges = params(Load::W34, scale);
    let ts_ranges = params(Load::W35, scale);
    let store = Store::open(&folder, &StoreOptions::default()).map_err(|e| e.to_string())?;
    tables::load_indexed(&store, n)?;
    let keys = ulid_keys(table_data::order(table_data::W26, n));
    let starts = ulid_keys(table_data::range_starts(n, ranges.ranges));
    let ts_starts: Vec<i64> = table_data::index_range_starts(n, ts_ranges.ranges)
        .into_iter()
        .map(|r| table_data::ts(u64::from(r)))
        .collect();
    let by_key = tables::prepare(&store, tables::READ_BY_KEY)?;
    let by_range = tables::prepare(&store, tables::RANGES)?;
    let by_index = tables::prepare(&store, tables::INDEX_RANGES)?;
    let mut pairs = Vec::new();
    if wanted("W33") {
        pairs.push((
            "W33 / W26",
            best(runs, || {
                tables::read_by_key(&store, &keys, true).map(|_| keys.len() as u64)
            })?,
            best(runs, || {
                tables::query_by_key(&store, &by_key, &keys).map(|_| keys.len() as u64)
            })?,
        ));
    }
    if wanted("W34") {
        pairs.push((
            "W34 / W27",
            best(runs, || {
                tables::read_ranges(&store, &starts, ranges.range_len, true).map(|(c, _)| c)
            })?,
            best(runs, || {
                tables::query_ranges(&store, &by_range, &starts, ranges.range_len).map(|(c, _)| c)
            })?,
        ));
    }
    if wanted("W35") {
        pairs.push((
            "W35 / W32",
            best(runs, || {
                tables::read_index_ranges(&store, &ts_starts, ts_ranges.range_len, true)
                    .map(|(c, _)| c)
            })?,
            best(runs, || {
                tables::query_index_ranges(&store, &by_index, &ts_starts, ts_ranges.range_len)
                    .map(|(c, _)| c)
            })?,
        ));
    }
    if !pairs.is_empty() {
        println!("| Carga | Directa (filas/s) | Consulta (filas/s) | Razón |");
        println!("|---|---:|---:|---:|");
    }
    for (name, (direct_s, direct_rows), (query_s, query_rows)) in pairs {
        let direct = direct_rows as f64 / direct_s;
        let query = query_rows as f64 / query_s;
        println!(
            "| {name} | {direct:.0} | {query:.0} | {:.2} |",
            query / direct
        );
    }
    let values: Vec<i64> = table_data::order(table_data::W26, n)
        .into_iter()
        .map(|r| table_data::n(u64::from(r)))
        .collect();
    for (load, document, fresh, name) in [
        (
            "cubierta",
            COVERED,
            false,
            "Consulta cubierta por `ix_n` (`n = ?`, `id` y `n`)",
        ),
        (
            "estimada",
            ESTIMATED,
            false,
            "Consulta estimada por `ix_n` (`n = ?`, la fila entera)",
        ),
        (
            "estimada-nueva",
            ESTIMATED,
            true,
            "Consulta estimada por `ix_n`, una lectura nueva por ejecución",
        ),
    ] {
        if !wanted(load) {
            continue;
        }
        let tx = store.read().map_err(|e| e.to_string())?;
        let statement = krummi_query::prepare(&tx, document).map_err(|e| e.to_string())?;
        drop(tx);
        let (seconds, rows) = best(runs, || by_n(&store, load, &statement, &values, fresh))?;
        println!();
        println!("{name}: {:.0} filas/s", rows as f64 / seconds);
    }
    drop((by_key, by_range, by_index));
    store.close().map_err(|e| e.to_string())
}
