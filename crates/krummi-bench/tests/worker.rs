//! The Rust worker (task T2): every Rust engine prepares its base store and runs every load it runs at the reduced
//! scale, through the worker protocol, as the orchestrator starts it (`KRUMMI_BENCH_ROLE=worker`).
//!
//! Checks: exit code `0`; the operations of every repetition are those of the *Reducida* column (AC-K5); every engine
//! receives the same data as Krummi, load by load (AC-K7); canopydb and fjall are never asked to run W19–W22 and
//! refuse them (K6), and only Krummi runs the table loads W23–W32 (E21, IX15) and the query loads W33–W35 (CU22), with
//! the data and the checksums of `table_data`, a query load with those of its reference, the JSON path loads W36
//! and W37 (TJ20), with their direct operation and floor beside them, and the nearest neighbour loads W38 and W39
//! (VQ16) and W40 and W41 (NV7), with their direct operation beside them; and every simulated failure ends the worker
//! with its code (AC-K10).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;

use krummi_bench::measure::Repetition;
use krummi_bench::protocol::Line;
use krummi_bench::workload::{self, Engine, Load, Scale, Side, Start};
use krummi_bench::{json_data, table_data, vector_data};

const RUST_ENGINES: [Engine; 5] = [
    Engine::Krummi,
    Engine::Lmdb,
    Engine::Redb,
    Engine::Canopydb,
    Engine::Fjall,
];

fn worker(args: &[&OsStr], fail: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_krummi-bench"));
    command
        .env("KRUMMI_BENCH_ROLE", "worker")
        .env_remove("KRUMMI_BENCH_FAIL")
        .args(args);
    if let Some(fail) = fail {
        command.env("KRUMMI_BENCH_FAIL", fail);
    }
    command.output().expect("the worker starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs the worker and expects exit code `0` and an empty standard error; returns its protocol lines.
fn run_ok(args: &[&OsStr], what: &str) -> Vec<Line> {
    let out = worker(args, None);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{what}: stderr {}",
        text(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "{what}: stderr {}",
        text(&out.stderr)
    );
    text(&out.stdout)
        .lines()
        .map(|l| Line::parse(l).unwrap_or_else(|| panic!("{what}: not a protocol line: {l:?}")))
        .collect()
}

/// What the engine's worker printed for every load: the data digests, the repetitions and those of the measurements
/// beside a load (TJ20).
#[derive(Default)]
struct Results {
    digests: BTreeMap<Load, u64>,
    repetitions: BTreeMap<Load, Vec<Repetition>>,
    sides: BTreeMap<(Load, Side), Vec<Repetition>>,
}

/// Prepares the base store of `engine` and runs every load it runs at the reduced scale.
fn run_engine(engine: Engine) -> Results {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    let scale = Scale::Reduced.id();
    let lines = run_ok(
        &[
            "prepare".as_ref(),
            engine.id().as_ref(),
            scale.as_ref(),
            base.as_os_str(),
        ],
        &format!("{engine:?} prepare"),
    );
    assert!(lines.is_empty(), "prepare prints nothing: {lines:?}");

    let mut results = Results::default();
    let loads: Vec<Load> = Load::ALL
        .into_iter()
        .filter(|&l| l.has_process() && workload::runs(engine, l))
        .collect();
    for (i, &load) in loads.iter().enumerate() {
        let store = dir.path().join(load.id());
        // The reduced run has one repetition, index 0.
        let source = match load.start() {
            Start::Empty => None,
            Start::Base => Some(base.clone()),
            Start::After(previous) => Some(dir.path().join(previous.id()).join("rep-0")),
        };
        let id = load.id();
        let mut args: Vec<&OsStr> = vec![
            "run".as_ref(),
            engine.id().as_ref(),
            id.as_ref(),
            scale.as_ref(),
            store.as_os_str(),
        ];
        if let Some(source) = &source {
            args.push(source.as_os_str());
        }
        for line in run_ok(&args, &format!("{engine:?} {load:?}")) {
            match line {
                Line::Data { load, digest } => {
                    assert!(
                        results.digests.insert(load, digest).is_none(),
                        "{engine:?} {load:?}: two data lines"
                    );
                }
                Line::Rep { load, repetition } => results
                    .repetitions
                    .entry(load)
                    .or_default()
                    .push(repetition),
                Line::Side {
                    load,
                    side,
                    repetition,
                } => results
                    .sides
                    .entry((load, side))
                    .or_default()
                    .push(repetition),
                Line::Version { .. } => panic!("{engine:?} {load:?}: a versions line"),
            }
        }
        // The store of the last repetition stays, closed, until the last load that starts from it has run.
        assert!(store.join("rep-0").is_dir(), "{engine:?} {load:?}");
        for released in workload::released(&loads, i) {
            remove(&dir.path().join(released.id()));
        }
    }
    results
}

fn remove(path: &Path) {
    std::fs::remove_dir_all(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn krummi() -> &'static Results {
    static KRUMMI: OnceLock<Results> = OnceLock::new();
    KRUMMI.get_or_init(|| run_engine(Engine::Krummi))
}

/// The loads `engine` prints lines for: those it runs, W13 in W12's process.
fn printed_loads(engine: Engine) -> Vec<Load> {
    Load::ALL
        .into_iter()
        .filter(|&l| workload::runs(engine, l))
        .collect()
}

fn check_engine(engine: Engine) {
    let reference = krummi();
    let results = if engine == Engine::Krummi {
        reference
    } else {
        &run_engine(engine)
    };
    let loads = printed_loads(engine);
    assert_eq!(
        results.digests.keys().copied().collect::<Vec<_>>(),
        loads,
        "{engine:?}: one data line per load"
    );
    assert_eq!(
        results.repetitions.keys().copied().collect::<Vec<_>>(),
        loads,
        "{engine:?}: repetitions of every load"
    );
    for load in loads {
        // AC-K7: the same bytes, in the same order, as Krummi.
        assert_eq!(
            results.digests[&load], reference.digests[&load],
            "{engine:?} {load:?}: data digest"
        );
        // K11: one measured repetition, without warm-up.
        let reps = &results.repetitions[&load];
        assert_eq!(reps.len(), 1, "{engine:?} {load:?}");
        assert_eq!(reps[0].index, 0, "{engine:?} {load:?}");
        assert!(reps[0].nanos > 0, "{engine:?} {load:?}");
        // AC-K5: the quantities of the reduced column.
        match workload::expected_operations(load, Scale::Reduced) {
            Some(expected) => {
                assert_eq!(reps[0].operations, expected, "{engine:?} {load:?}")
            }
            // W11 reads the same entries in every engine (fixed seed); W12 counts what its readers finished.
            None if load == Load::W11 => assert_eq!(
                reps[0].operations, reference.repetitions[&load][0].operations,
                "{engine:?} {load:?}"
            ),
            // W27 reads the rows its ranges reach, fewer at the end of the table; W32 likewise in its index.
            None if load == Load::W27 => {
                let p = workload::params(load, Scale::Reduced);
                let (rows, _) = table_data::expected_ranges(p.entries, p.ranges, p.range_len);
                assert_eq!(reps[0].operations, rows, "{engine:?} {load:?}");
            }
            None if load == Load::W32 => {
                let p = workload::params(load, Scale::Reduced);
                let (rows, _) = table_data::expected_index_ranges(p.entries, p.ranges, p.range_len);
                assert_eq!(reps[0].operations, rows, "{engine:?} {load:?}");
            }
            // CU22: W34 and W35 read the rows of W27 and W32.
            None if load.is_query() => {
                let reference = load.reference().unwrap();
                assert_eq!(
                    reps[0].operations, results.repetitions[&reference][0].operations,
                    "{engine:?} {load:?}"
                );
            }
            None => {}
        }
    }
}

#[test]
fn krummi_runs_every_load() {
    check_engine(Engine::Krummi);
    // AC-K7 across languages: the digests the Voron program printed for the same loads at the reduced scale.
    let digests = &krummi().digests;
    assert_eq!(digests[&Load::W1], 0x815d_0f5b_abf1_acd0);
    assert_eq!(digests[&Load::W22], 0xec13_19b2_5c52_8055);
    // AC16: the table loads receive the data of `table_data`, whose reduced digests the Voron program's selftest
    // prints too; the digests of W26, W27, W31 and W32 carry the checksums both engines check. A query load W33–W35
    // receives the data of its reference and checks the same checksums (CU22), which it met, as its exit code says.
    for load in &Load::ALL[22..35] {
        let p = workload::params(*load, Scale::Reduced);
        let data = load.reference().unwrap_or(*load);
        let expected = table_data::digest(data.number(), p.entries, p.ranges, p.range_len);
        assert_eq!(digests[load], expected.value(), "{load:?}");
    }
    for load in [Load::W33, Load::W34, Load::W35] {
        assert_eq!(
            digests[&load],
            digests[&load.reference().unwrap()],
            "{load:?}"
        );
    }
}

// TJ20: W36's process builds the table of JSON documents and measures W36 and W37, each scanning every row once with
// its statement and with its direct operation, and the floor; its exit code says the checksums of the statement's keys
// were those of the direct operation's and of `json_data`.
#[test]
fn krummi_runs_the_json_path_loads_with_their_direct_operation_and_floor() {
    let results = krummi();
    let rows = workload::params(Load::W36, Scale::Reduced).entries;
    assert_eq!(rows, 10_000);
    for load in [Load::W36, Load::W37] {
        let expected = json_data::digest(load.number(), rows);
        assert_eq!(results.digests[&load], expected.value(), "{load:?}");
        for side in Side::ALL {
            let reps = &results.sides[&(load, side)];
            assert_eq!(reps.len(), 1, "{load:?} {side:?}");
            assert_eq!(
                (reps[0].index, reps[0].operations),
                (0, rows),
                "{load:?} {side:?}"
            );
            assert!(reps[0].nanos > 0, "{load:?} {side:?}");
        }
    }
    assert_ne!(results.digests[&Load::W36], results.digests[&Load::W37]);
    // Only the JSON path and nearest neighbour loads measure anything beside them.
    let beside: Vec<Load> = results.sides.keys().map(|&(load, _)| load).collect();
    assert_eq!(
        beside,
        [
            Load::W36,
            Load::W36,
            Load::W37,
            Load::W37,
            Load::W38,
            Load::W39,
            Load::W40,
            Load::W41
        ]
    );
}

// VQ16: W38's process builds the table of vectors with its index on `cat` and its ready `l2` vector index, and
// measures W38 and W39, each with its statement and its direct operation, 100 searches of the 10 nearest neighbours on
// 10,000 rows; its exit code says the statement's checksums of keys and distances, and its path, were those of the
// direct operation (W39's exact in the reduced run, where fewer rows pass than VI6's threshold).
#[test]
fn krummi_runs_the_nearest_loads_with_their_direct_operation() {
    let results = krummi();
    let p = workload::params(Load::W38, Scale::Reduced);
    assert_eq!((p.entries, p.searches), (10_000, 100));
    for load in [Load::W38, Load::W39] {
        let expected = vector_data::L2.digest(load.number(), p.entries, p.searches);
        assert_eq!(results.digests[&load], expected.value(), "{load:?}");
        assert_eq!(results.repetitions[&load][0].operations, p.searches);
        let reps = &results.sides[&(load, Side::Direct)];
        assert_eq!(reps.len(), 1, "{load:?}");
        assert_eq!((reps[0].index, reps[0].operations), (0, p.searches));
        assert!(reps[0].nanos > 0, "{load:?}");
        assert!(!results.sides.contains_key(&(load, Side::Floor)));
    }
    // A checksum that differs fails the load (AC-K10's path, through W38's process).
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("W38");
    let args: Vec<&OsStr> = vec![
        "run".as_ref(),
        "krummi".as_ref(),
        "W38".as_ref(),
        "reduced".as_ref(),
        store.as_os_str(),
    ];
    let (code, stderr) = fails(&args, Some("krummi:W39:checksum"));
    assert_eq!(code, Some(1));
    assert_eq!(
        stderr,
        ["la suma de comprobación es 1 y se esperaba 0"],
        "{stderr:?}"
    );
}

// NV7: W40's process builds the table of normalized vectors of 768 elements with its cosine column and its ready cosine
// vector index, and measures W40 and W41 as W38's measures W38 and W39, with the same quantities; its exit code says
// the statement's checksums of keys and distances, and its path, were those of the direct operation (W41's exact in
// the reduced run, as W39's).
#[test]
fn krummi_runs_the_cosine_nearest_loads_with_their_direct_operation() {
    let results = krummi();
    let p = workload::params(Load::W40, Scale::Reduced);
    assert_eq!(p, workload::params(Load::W38, Scale::Reduced));
    for load in [Load::W40, Load::W41] {
        let expected = vector_data::COSINE.digest(load.number(), p.entries, p.searches);
        assert_eq!(results.digests[&load], expected.value(), "{load:?}");
        assert_eq!(results.repetitions[&load][0].operations, p.searches);
        let reps = &results.sides[&(load, Side::Direct)];
        assert_eq!(reps.len(), 1, "{load:?}");
        assert_eq!((reps[0].index, reps[0].operations), (0, p.searches));
        assert!(reps[0].nanos > 0, "{load:?}");
        assert!(!results.sides.contains_key(&(load, Side::Floor)));
    }
    assert_ne!(results.digests[&Load::W40], results.digests[&Load::W38]);
    // A checksum that differs fails the load, through W40's process.
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("W40");
    let args: Vec<&OsStr> = vec![
        "run".as_ref(),
        "krummi".as_ref(),
        "W40".as_ref(),
        "reduced".as_ref(),
        store.as_os_str(),
    ];
    let (code, stderr) = fails(&args, Some("krummi:W41:checksum"));
    assert_eq!(code, Some(1));
    assert_eq!(
        stderr,
        ["la suma de comprobación es 1 y se esperaba 0"],
        "{stderr:?}"
    );
}

// E21: of the Rust engines only Krummi runs the table loads; the others are never asked, and refuse them.
#[test]
fn only_krummi_runs_the_table_loads() {
    let dir = tempfile::tempdir().unwrap();
    for engine in [Engine::Lmdb, Engine::Redb, Engine::Canopydb, Engine::Fjall] {
        for load in &Load::ALL[22..] {
            assert!(!workload::runs(engine, *load));
            let store = dir.path().join(format!("{}-{}", engine.id(), load.id()));
            let id = load.id();
            let mut args: Vec<&OsStr> = vec![
                "run".as_ref(),
                engine.id().as_ref(),
                id.as_ref(),
                "reduced".as_ref(),
                store.as_os_str(),
            ];
            if load.start() != Start::Empty {
                args.push(dir.path().as_os_str());
            }
            let (code, stderr) = fails(&args, None);
            assert_eq!(code, Some(1), "{engine:?} {load:?}");
            assert_eq!(stderr.len(), 1, "{engine:?} {load:?}: {stderr:?}");
            assert!(!store.exists(), "{engine:?} {load:?}");
        }
    }
}

#[test]
fn lmdb_runs_every_load_with_the_data_of_krummi() {
    check_engine(Engine::Lmdb);
}

#[test]
fn redb_runs_every_load_with_the_data_of_krummi() {
    check_engine(Engine::Redb);
}

#[test]
fn canopydb_runs_the_common_loads_with_the_data_of_krummi() {
    check_engine(Engine::Canopydb);
}

#[test]
fn fjall_runs_the_common_loads_with_the_data_of_krummi() {
    check_engine(Engine::Fjall);
}

/// Runs `args` expecting failure: the exit code and the lines of standard error.
fn fails(args: &[&OsStr], fail: Option<&str>) -> (Option<i32>, Vec<String>) {
    let out = worker(args, fail);
    let stderr = text(&out.stderr).lines().map(str::to_string).collect();
    (out.status.code(), stderr)
}

// K6: canopydb and fjall have no multi-value trees or integer keys; the benchmark never asks, and they refuse.
#[test]
fn canopydb_and_fjall_refuse_the_native_loads() {
    let dir = tempfile::tempdir().unwrap();
    for engine in [Engine::Canopydb, Engine::Fjall] {
        for load in [Load::W19, Load::W20, Load::W21, Load::W22] {
            assert!(!workload::runs(engine, load));
            let store = dir.path().join(format!("{}-{}", engine.id(), load.id()));
            let id = load.id();
            let (code, stderr) = fails(
                &[
                    "run".as_ref(),
                    engine.id().as_ref(),
                    id.as_ref(),
                    "reduced".as_ref(),
                    store.as_os_str(),
                    dir.path().as_os_str(),
                ],
                None,
            );
            assert_eq!(code, Some(1), "{engine:?} {load:?}");
            assert_eq!(stderr.len(), 1, "{engine:?} {load:?}: {stderr:?}");
            assert!(!store.exists(), "{engine:?} {load:?}");
        }
    }
}

// AC-K10: a simulated engine error, missing key or wrong sum ends the worker with code 1 and one line on standard
// error; `exit` ends it with code 3 and no message. Only the named engine and load fail.
#[test]
fn simulated_failures_end_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    for engine in RUST_ENGINES {
        for kind in ["error", "missing", "checksum", "exit"] {
            let store = dir.path().join(format!("{}-{kind}", engine.id()));
            let fail = format!("{}:W1:{kind}", engine.id());
            let (code, stderr) = fails(
                &[
                    "run".as_ref(),
                    engine.id().as_ref(),
                    "W1".as_ref(),
                    "reduced".as_ref(),
                    store.as_os_str(),
                ],
                Some(&fail),
            );
            if kind == "exit" {
                assert_eq!(code, Some(3), "{engine:?} {kind}");
                assert!(stderr.is_empty(), "{engine:?} {kind}: {stderr:?}");
            } else {
                assert_eq!(code, Some(1), "{engine:?} {kind}");
                assert_eq!(stderr.len(), 1, "{engine:?} {kind}: {stderr:?}");
            }
        }
    }
    // Another load of the same engine is not affected.
    let store = dir.path().join("other");
    let out = worker(
        &[
            "run".as_ref(),
            "krummi".as_ref(),
            "W2".as_ref(),
            "reduced".as_ref(),
            store.as_os_str(),
        ],
        Some("krummi:W1:error"),
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

#[test]
fn versions_prints_the_lmdb_version() {
    let lines = run_ok(&["versions".as_ref()], "versions");
    let [Line::Version { component, version }] = lines.as_slice() else {
        panic!("{lines:?}");
    };
    assert_eq!(component, "lmdb");
    let parts: Vec<_> = version.split('.').collect();
    assert_eq!(parts.len(), 3, "{version}");
    assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()), "{version}");
}

#[test]
fn bad_arguments_fail_with_one_line() {
    for args in [
        &["bogus"][..],
        &["run", "voron", "W1", "reduced", "x"],
        &["run", "krummi", "W13", "reduced", "x"],
        &["run", "krummi", "W37", "reduced", "x"],
        &["run", "krummi", "W39", "reduced", "x"],
        &["run", "krummi", "W41", "reduced", "x"],
        &["run", "krummi", "W7", "reduced", "x"],
        &["run", "krummi", "W1", "big", "x"],
        &["prepare", "krummi", "reduced"],
    ] {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let (code, stderr) = fails(&args, None);
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(stderr.len(), 1, "{args:?}: {stderr:?}");
    }
}
