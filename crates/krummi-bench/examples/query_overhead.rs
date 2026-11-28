//! The overhead of the queries against their direct operations (CU22 of the single-table queries PRD), outside the
//! benchmark: W33 against W26, W34 against W27 and W35 against W32, on the same store and data, with the same
//! functions the benchmark's worker runs, the statements prepared before timing. A quick check of the ratios that the
//! benchmark's thresholds compare; the benchmark's report stays the evidence.
//!
//! `cargo run --release -p krummi-bench --example query_overhead -- <new folder> [--completa]`

use std::path::PathBuf;
use std::time::Instant;

use krummi::{Store, StoreOptions};
use krummi_bench::table_data::{self, ID_LEN, KeyKind};
use krummi_bench::worker::tables;
use krummi_bench::workload::{Load, Scale, params};

type Result<T> = std::result::Result<T, String>;

fn ulid_keys(rows: Vec<u32>) -> Vec<[u8; ID_LEN]> {
    rows.into_iter()
        .map(|r| table_data::key(u64::from(r), KeyKind::Ulid))
        .collect()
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
    let scale = if args.next().as_deref() == Some("--completa") {
        Scale::Full
    } else {
        Scale::Reduced
    };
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
    let runs = 5;
    let pairs = [
        (
            "W33 / W26",
            best(runs, || {
                tables::read_by_key(&store, &keys, true).map(|_| keys.len() as u64)
            })?,
            best(runs, || {
                tables::query_by_key(&store, &by_key, &keys).map(|_| keys.len() as u64)
            })?,
        ),
        (
            "W34 / W27",
            best(runs, || {
                tables::read_ranges(&store, &starts, ranges.range_len, true).map(|(c, _)| c)
            })?,
            best(runs, || {
                tables::query_ranges(&store, &by_range, &starts, ranges.range_len).map(|(c, _)| c)
            })?,
        ),
        (
            "W35 / W32",
            best(runs, || {
                tables::read_index_ranges(&store, &ts_starts, ts_ranges.range_len, true)
                    .map(|(c, _)| c)
            })?,
            best(runs, || {
                tables::query_index_ranges(&store, &by_index, &ts_starts, ts_ranges.range_len)
                    .map(|(c, _)| c)
            })?,
        ),
    ];
    println!("| Carga | Directa (filas/s) | Consulta (filas/s) | Razón |");
    println!("|---|---:|---:|---:|");
    for (name, (direct_s, direct_rows), (query_s, query_rows)) in pairs {
        let direct = direct_rows as f64 / direct_s;
        let query = query_rows as f64 / query_s;
        println!(
            "| {name} | {direct:.0} | {query:.0} | {:.2} |",
            query / direct
        );
    }
    drop((by_key, by_range, by_index));
    store.close().map_err(|e| e.to_string())
}
