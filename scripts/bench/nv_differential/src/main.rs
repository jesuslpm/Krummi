//! The differential check of AC-NV3 (vector kernels PRD): one build against the run's base commit writes a store with
//! vector columns of every element type and metric, extreme values among them, and a ready index on each; then each
//! build (the base, and the library with each instruction cap) opens its own copy, with the index worker paused, runs
//! the same exact and approximate searches and 17.4 queries with distances, and writes every row, in order, with the
//! bits of its distance. `nv_differential.py` builds it against each side and compares the outputs byte for byte.
//!
//! usage: nv_differential write <store folder>
//!        nv_differential read <store folder> <output file>

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, FilterCondition, IndexMode, Nearest, Schema, Store, StoreOptions, TableMode,
    VectorIndexDefinition, VectorIndexState, VectorMetric,
};

const ROWS: i64 = 12_000;
const DIM: u16 = 16;
const QUERIES: u64 = 6;
const K: usize = 25;

/// The vector columns: name, element, cosine, and the indexes over each with their metrics.
const COLUMNS: [(&str, VectorElement, bool, &[(&str, VectorMetric)]); 6] = [
    ("f", VectorElement::F32, false, &[("f_l2", VectorMetric::L2), ("f_dot", VectorMetric::Dot)]),
    ("c", VectorElement::F32, true, &[("c_cos", VectorMetric::Cosine)]),
    ("h", VectorElement::F16, false, &[("h_l2", VectorMetric::L2), ("h_dot", VectorMetric::Dot)]),
    ("hc", VectorElement::F16, true, &[("hc_cos", VectorMetric::Cosine)]),
    ("q", VectorElement::I8, false, &[("q_l2", VectorMetric::L2), ("q_dot", VectorMetric::Dot)]),
    ("qc", VectorElement::I8, true, &[("qc_cos", VectorMetric::Cosine)]),
];

/// A deterministic generator (splitmix64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

/// The value of a vector of `element` for the seed `seed`: one in 50 rows takes extreme values (the largest and the
/// smallest magnitudes of its type), one in 50 others is zero when the column is not cosine; never zero in a cosine
/// column.
fn value(element: VectorElement, cosine: bool, seed: u64) -> Value<'static> {
    let mut rng = Rng(seed);
    let kind = seed % 50;
    let dim = usize::from(DIM);
    let bytes: Vec<u8> = match element {
        VectorElement::F32 => {
            let v: Vec<f32> = (0..dim)
                .map(|d| match kind {
                    0 => [3.0e38, -1.0e-45, 1.0e-38, -2.5e30][d % 4],
                    1 if !cosine => 0.0,
                    _ => rng.unit() * 10.0 + if d == 0 { 0.5 } else { 0.0 },
                })
                .collect();
            v.iter().flat_map(|x| x.to_le_bytes()).collect()
        }
        VectorElement::F16 => {
            let v: Vec<u16> = (0..dim)
                .map(|d| match kind {
                    // 65504, -2^-24 (the smallest subnormal), 2^-14 (the smallest normal), -1000.
                    0 => [0x7BFF, 0x8001, 0x0400, 0xE3D0][d % 4],
                    1 if !cosine => 0,
                    // A finite half from a small exponent range and a random fraction and sign.
                    _ => {
                        let r = rng.next();
                        let sign = ((r & 1) as u16) << 15;
                        let exponent = (10 + (r >> 1) % 10) as u16;
                        let fraction = ((r >> 8) & 0x3FF) as u16;
                        sign | (exponent << 10) | fraction | u16::from(d == 0)
                    }
                })
                .collect();
            v.iter().flat_map(|x| x.to_le_bytes()).collect()
        }
        VectorElement::I8 => {
            let scale: f32 = match kind {
                0 => 1.0e30,
                2 => 1.0e-30,
                _ => 0.01 + (rng.next() % 100) as f32 / 1000.0,
            };
            let mut v: Vec<u8> = (0..dim)
                .map(|d| match kind {
                    0 | 2 => [127i8, -128, 1, -1][d % 4] as u8,
                    1 if !cosine => 0,
                    _ => (rng.next() % 256) as u8 | u8::from(d == 0),
                })
                .collect();
            v.extend_from_slice(&scale.to_le_bytes());
            v
        }
        VectorElement::Bit => unreachable!("no bit column"),
    };
    Value::Vector(bytes.into())
}

fn vector_type(element: VectorElement, cosine: bool) -> VectorType {
    VectorType {
        element,
        dimension: DIM,
        cosine,
    }
}

fn write(folder: &Path) {
    let store = Store::open(folder, &StoreOptions::default()).unwrap();
    let mut columns = vec![
        Column::new("id", ColumnType::I64).not_null(),
        Column::new("cat", ColumnType::I64),
    ];
    for (name, element, cosine, _) in COLUMNS {
        columns.push(Column::new(name, ColumnType::Vector(vector_type(element, cosine))));
    }
    let schema = Schema::new(columns, &["id"]);
    let ids: Vec<i64> = (0..ROWS).collect();
    for (n, chunk) in ids.chunks(4000).enumerate() {
        let mut write = store.write().unwrap();
        let t = match n {
            0 => write.open_table_with("t", TableMode::CreateNew(&schema)).unwrap(),
            _ => write.open_table("t").unwrap(),
        };
        for &id in chunk {
            let mut row = vec![("id", Value::I64(id)), ("cat", Value::I64(id % 7))];
            for (c, (name, element, cosine, _)) in COLUMNS.iter().enumerate() {
                row.push((name, value(*element, *cosine, id as u64 * 8 + c as u64)));
            }
            write.insert_row(&t, &row).unwrap();
        }
        write.commit().unwrap();
    }
    let mut write = store.write().unwrap();
    let t = write.open_table("t").unwrap();
    for (column, _, _, indexes) in COLUMNS {
        for (index, metric) in indexes {
            let definition = VectorIndexDefinition::new(*index, column, *metric);
            write.create_vector_index(&t, &definition, IndexMode::CreateNew).unwrap();
        }
    }
    write.commit().unwrap();
    let start = Instant::now();
    loop {
        store.wait_vector_idle();
        let read = store.read().unwrap();
        let t = read.open_table("t").unwrap();
        let ready = COLUMNS.iter().flat_map(|c| c.3.iter()).all(|(index, _)| {
            let info = read.vector_index_info(&t, index).unwrap();
            info.state == VectorIndexState::Ready && info.pending == 0
        });
        if ready {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(1800), "the indexes did not become ready");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(store);
    println!("written in {:.1} s", start.elapsed().as_secs_f64());
}

fn neighbours(out: &mut String, label: &str, found: krummi::Result<krummi::Neighbours>) {
    match found {
        Ok(found) => {
            let _ = write!(out, "{label} exact={}:", found.exact);
            for n in &found.rows {
                let _ = write!(out, " {:?}={:016x}", n.key, n.distance.to_bits());
            }
            out.push('\n');
        }
        Err(error) => {
            let _ = writeln!(out, "{label} error {:?}", error.kind());
        }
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

/// The rows of the query `doc` with `args`, each value as its debug text, an `f64` by its bits.
fn query(out: &mut String, read: &krummi::ReadTransaction<'_>, label: &str, doc: &str, args: &[Value<'_>]) {
    let statement = krummi_query::prepare(read, doc).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let mut a = statement.args();
    for (at, v) in args.iter().enumerate() {
        a.set(at, v.clone()).unwrap();
    }
    let _ = write!(out, "{label}:");
    let result = statement.execute(read, &a, &krummi_query::ExecuteOptions::default());
    let mut cursor = match result {
        Ok(cursor) => cursor,
        Err(error) => {
            let _ = writeln!(out, " error {:?}", error.kind());
            return;
        }
    };
    loop {
        match cursor.next() {
            Ok(Some(row)) => {
                out.push_str(" [");
                for at in 0..row.len() {
                    match row.value(at) {
                        Some(Value::F64(x)) => {
                            let _ = write!(out, "{:016x},", x.to_bits());
                        }
                        other => {
                            let _ = write!(out, "{other:?},");
                        }
                    }
                }
                out.push(']');
            }
            Ok(None) => break,
            Err(error) => {
                let _ = write!(out, " error {:?}", error.kind());
                break;
            }
        }
    }
    out.push('\n');
}

fn read(folder: &Path, output: &Path) {
    let store = Store::open(folder, &StoreOptions::default()).unwrap();
    // Nothing changes the copy while the searches run, and the indexes serve them past 100 rows that pass.
    store.pause_vector_work(true);
    store.set_vector_search_threshold(Some(100));
    let read = store.read().unwrap();
    let t = read.open_table("t").unwrap();
    let mut out = String::new();
    for (c, (column, element, cosine, indexes)) in COLUMNS.iter().enumerate() {
        let descriptor = format!(
            r#"{{"type":"vector","element":"{}","dim":{DIM}}}"#,
            element_name(*element)
        );
        for q in 0..QUERIES {
            // Query vectors from other seeds, one of them extreme (seed % 50 == 0).
            let vector = value(*element, true, 1_000_000_000 + q * 50 + u64::from(q != 0) + c as u64 * 7);
            for (index, metric) in indexes.iter() {
                let label = format!("{column} {metric} q{q}");
                let exact = Nearest::new(vector.clone(), K);
                neighbours(&mut out, &format!("{label} exact"), read.nearest_exact(&t, column, *metric, &exact));
                let filtered = Nearest::new(vector.clone(), K).with_filter(vec![FilterCondition::Equal {
                    column: "cat",
                    value: Value::I64(3),
                }]);
                neighbours(
                    &mut out,
                    &format!("{label} exact cat=3"),
                    read.nearest_exact(&t, column, *metric, &filtered),
                );
                for probes in [1, 4] {
                    let through = Nearest::new(vector.clone(), K).with_probes(probes);
                    neighbours(
                        &mut out,
                        &format!("{label} {index} probes={probes}"),
                        read.nearest(&t, index, &through),
                    );
                }
                let distance = format!(r#""distance":{{"metric":"{metric}","to":{{"param":0}}}}"#);
                let doc = |params: &str, root: String| {
                    format!(r#"{{"krummi":"query/1.2","table":"t","params":[{descriptor}{params}],"root":{root}}}"#)
                };
                let projected = doc(
                    r#",{"type":"i64"}"#,
                    format!(
                        r#"{{"op":"project","columns":["id",{{"col":"{column}",{distance},"as":"d"}}],"input":{{"op":"filter","predicate":{{"op":"eq","col":"cat","value":{{"param":1}}}},"input":{{"op":"scan"}}}}}}"#
                    ),
                );
                query(&mut out, &read, &format!("{label} project cat=2"), &projected, &[vector.clone(), Value::I64(2)]);
                for approximate in [false, true] {
                    let nearest = doc(
                        r#",{"type":"u64"}"#,
                        format!(
                            r#"{{"op":"project","columns":["id",{{"col":"{column}",{distance},"as":"d"}}],"input":{{"op":"nearest","col":"{column}",{distance},"k":{{"param":1}},"approximate":{approximate},"input":{{"op":"scan"}}}}}}"#
                        ),
                    );
                    query(
                        &mut out,
                        &read,
                        &format!("{label} nearest approximate={approximate}"),
                        &nearest,
                        &[vector.clone(), Value::U64(K as u64)],
                    );
                }
                // A threshold at the 10th exact distance.
                if let Ok(found) = read.nearest_exact(&t, column, *metric, &Nearest::new(vector.clone(), 10))
                    && let Some(last) = found.rows.last()
                {
                    let threshold = doc(
                        r#",{"type":"f64"}"#,
                        format!(
                            r#"{{"op":"project","columns":["id",{{"col":"{column}",{distance},"as":"d"}}],"input":{{"op":"filter","predicate":{{"op":"lt","col":"{column}",{distance},"value":{{"param":1}}}},"input":{{"op":"scan"}}}}}}"#
                        ),
                    );
                    query(
                        &mut out,
                        &read,
                        &format!("{label} threshold"),
                        &threshold,
                        &[vector.clone(), Value::F64(last.distance)],
                    );
                }
            }
        }
        let _ = cosine;
    }
    std::fs::write(output, out).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("write") => write(Path::new(&args[2])),
        Some("read") => read(Path::new(&args[2]), Path::new(&args[3])),
        _ => {
            eprintln!("usage: nv_differential write <folder> | read <folder> <output>");
            std::process::exit(2);
        }
    }
}
