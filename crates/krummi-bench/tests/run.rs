//! Runs of the whole command, which need the .NET 10 SDK and, but for the build failure, the RavenDB 7.2.7 source in
//! `KRUMMI_BENCH_RAVENDB`. Ignored by default; the CI job `benchmark` runs them with `--include-ignored`.
//!
//! - A reduced run without `--informe`: its summary line and code (AC-K5), its report in the current folder with the
//!   name of K10 and no work subfolder left (AC-K13), the structure of the report (AC-K1), and the progress, which
//!   shows one process per load in the order of K3 (AC-K11).
//! - A Voron build that fails (AC-K9).
//! - Simulated engine failures, for a Rust engine and for Voron (AC-K10).
//!
//! Every run is reduced and builds Voron in its own work subfolder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use krummi_bench::measure::thousands;
use krummi_bench::workload::{Engine, Load, runs};
use tempfile::TempDir;

fn ravendb() -> PathBuf {
    std::env::var_os("KRUMMI_BENCH_RAVENDB")
        .map(PathBuf::from)
        .expect("set KRUMMI_BENCH_RAVENDB to the folder with the RavenDB 7.2.7 source code")
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A reduced run in a fresh current folder (where the default report goes) with a fresh work folder.
struct Bench {
    cwd: TempDir,
    work: TempDir,
}

impl Bench {
    fn new() -> Bench {
        Bench {
            cwd: tempfile::tempdir().unwrap(),
            work: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&self, ravendb: &Path, fail: Option<&str>) -> Output {
        self.run_with(ravendb, fail, &[])
    }

    /// A reduced run with `extra` options too.
    fn run_with(&self, ravendb: &Path, fail: Option<&str>, extra: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_krummi-bench"));
        command
            .args(extra)
            .arg("--ravendb")
            .arg(ravendb)
            .arg("--reducido")
            .arg("--carpeta")
            .arg(self.work.path())
            .current_dir(self.cwd.path())
            .env_remove("KRUMMI_BENCH_ROLE")
            .env_remove("KRUMMI_BENCH_FAIL");
        if let Some(fail) = fail {
            command.env("KRUMMI_BENCH_FAIL", fail);
        }
        command.output().expect("the command starts")
    }

    /// Checks a run that stopped: `message` is the last line of standard error, after the progress, the code is 1,
    /// standard output is empty, there is no report and the work folder is as it was (empty).
    fn stopped(&self, out: &Output, message: &str) {
        let stderr = text(&out.stderr);
        assert_eq!(stderr.lines().last(), Some(message), "stderr: {stderr}");
        assert_eq!(out.status.code(), Some(1), "stderr: {stderr}");
        assert!(out.stdout.is_empty(), "stdout: {}", text(&out.stdout));
        assert_eq!(names(self.cwd.path()), Vec::<String>::new(), "a report");
        assert_eq!(names(self.work.path()), Vec::<String>::new(), "work");
    }
}

/// The rows of the table under `## <heading>`, without its header and separator, split into cells.
fn table(report: &str, heading: &str) -> Vec<Vec<String>> {
    let section = report
        .split(&format!("## {heading}\n"))
        .nth(1)
        .unwrap_or_else(|| panic!("no section {heading}"));
    section
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .skip(2)
        .map(|l| {
            l.trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect()
}

/// Whether `cell` is a whole number written as the report writes it: digits with a dot every three from the right.
fn grouped(cell: &str) -> bool {
    cell.replace('.', "")
        .parse::<u64>()
        .is_ok_and(|n| thousands(n) == cell)
}

/// Checks a table of engines: one row per load of `loads`, in order, with `no aplica` exactly where the engine does
/// not run the load (K6) and elsewhere a whole number with a dot every three digits (annotation of 2026-11-07).
fn check_engine_cells(rows: &[Vec<String>], loads: &[Load]) {
    check_cells_of(rows, loads, &Engine::ALL);
}

/// `check_engine_cells` for the columns of `engines`.
fn check_cells_of(rows: &[Vec<String>], loads: &[Load], engines: &[Engine]) {
    let shown: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    let expected: Vec<&str> = loads.iter().map(|l| l.name()).collect();
    assert_eq!(shown, expected);
    for (row, &load) in rows.iter().zip(loads) {
        for (i, &engine) in engines.iter().enumerate() {
            let cell = &row[1 + i];
            if runs(engine, load) {
                assert!(grouped(cell), "{load:?} {engine:?}: {cell}");
            } else {
                assert_eq!(cell, "no aplica", "{load:?} {engine:?}");
            }
        }
    }
}

/// Whether `cell` is a ratio as the report writes it: two decimals with a comma and the integer part grouped.
fn ratio(cell: &str) -> bool {
    cell.split_once(',').is_some_and(|(units, hundredths)| {
        grouped(units) && hundredths.len() == 2 && hundredths.bytes().all(|b| b.is_ascii_digit())
    })
}

/// AC-TJ15: the section of the JSON path loads has W36 and W37, each with its rate, its direct operation's and its
/// floor's, and its ratios to both.
fn check_json_paths(report: &str) {
    let rows = table(report, "Consultas por rutas JSON");
    let names: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(names, [Load::W36.name(), Load::W37.name()]);
    for row in &rows {
        assert_eq!(row.len(), 6, "{row:?}");
        assert!(row[1..4].iter().all(|c| grouped(c)), "{row:?}");
        assert!(row[4..].iter().all(|c| ratio(c)), "{row:?}");
    }
    check_nearest(report);
}

/// AC-NV6 and *Salida* of tables-vector-kernels.prd.md: right after the *Krummi* line, the instruction set of the
/// distance kernels, the one this test's process, which links the same library on the same machine, uses (NV5).
fn check_instructions(report: &str) {
    let lines: Vec<&str> = report.lines().collect();
    let krummi = lines
        .iter()
        .position(|l| l.starts_with("- Krummi: "))
        .expect("the Krummi line");
    assert_eq!(
        lines[krummi + 1],
        format!(
            "- Instrucciones de las distancias: {}",
            krummi::distance_instructions()
        )
    );
}

/// AC-VQ15 and AC-NV6: the section of the nearest neighbour loads has W38, W39, W40 and W41, each with its rate, its
/// direct operation's and its ratio to it.
fn check_nearest(report: &str) {
    let rows = table(report, "Consultas de vecinos más cercanos");
    let names: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(
        names,
        [
            Load::W38.name(),
            Load::W39.name(),
            Load::W40.name(),
            Load::W41.name()
        ]
    );
    for row in &rows {
        assert_eq!(row.len(), 4, "{row:?}");
        assert!(row[1..3].iter().all(|c| grouped(c)), "{row:?}");
        assert!(ratio(&row[3]), "{row:?}");
    }
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_reduced_run_writes_its_report_and_leaves_no_store() {
    let ravendb = ravendb();
    let bench = Bench::new();
    let out = bench.run(&ravendb, None);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");

    // AC-K5 and AC-K13: the summary names the report, which is in the current folder with the name of K10.
    let stdout = text(&out.stdout);
    let name = stdout
        .strip_prefix("Ejecución reducida, sin umbrales. Informe: ")
        .and_then(|s| s.strip_suffix('\n'))
        .map(|s| s.trim_end_matches('\r'))
        .unwrap_or_else(|| panic!("stdout: {stdout:?}"));
    let stamp = name
        .strip_prefix("banco-")
        .and_then(|s| s.strip_suffix(".md"))
        .unwrap_or_else(|| panic!("name: {name}"));
    assert!(
        stamp.len() == 15
            && stamp.as_bytes()[8] == b'-'
            && stamp.chars().filter(char::is_ascii_digit).count() == 14,
        "name: {name}"
    );
    assert_eq!(names(bench.cwd.path()), [name]);
    assert_eq!(names(bench.work.path()), Vec::<String>::new(), "work");

    // AC-K1's structure: the 41 loads and the 13 sizes, `no aplica` only for canopydb and fjall in W19–W22, for
    // every engine but Krummi and Voron in the table loads W23–W32 (AC16, AC-IX16) and for every engine but Krummi in
    // the query loads W33–W41 (AC-CU16, AC-TJ15, AC-VQ15, AC-NV6).
    let report = fs::read_to_string(bench.cwd.path().join(name)).unwrap();
    assert!(report.starts_with("# Banco comparativo de Krummi\n"));
    assert!(report.contains("\n- Ejecución: reducida\n"));
    assert!(report.contains("\n- Repeticiones: 1 medida\n"));
    assert!(report.contains("\n## Resultado\n\nEjecución reducida, sin umbrales.\n"));
    let engines = report
        .lines()
        .find(|l| l.starts_with("- Motores: "))
        .expect("the engines line");
    assert!(
        engines.starts_with("- Motores: Voron 7.2.7 (.NET 10."),
        "{engines}"
    );
    assert!(!engines.contains("desconocido"), "{engines}");
    check_instructions(&report);
    let rates = table(&report, "Operaciones por segundo");
    check_engine_cells(&rates, &Load::ALL);
    for row in &rates {
        assert_eq!(row.len(), 9, "{row:?}");
        // Two decimals with a comma and the integer part grouped, or `∞` when Voron's metric is 0 and Krummi's is
        // not (W12 when no Voron read ends while its writer writes, R4 of the Codex code review).
        assert!(ratio(&row[7]) || row[7] == "∞", "ratio {row:?}");
        assert_eq!(row[8], "sin evaluar", "{row:?}");
    }
    let sizes = table(&report, "Tamaño del almacén (bytes)");
    check_engine_cells(&sizes, &Load::SIZED);
    assert_eq!(
        report.matches("no aplica").count(),
        4 * 2 + 2 * 2 + 10 * 4 + 9 * 5 + 5 * 4
    );
    check_json_paths(&report);

    // AC-K11: one progress line per process, engines in the order of K3 and loads in table order.
    let expected: Vec<(String, String)> = Engine::ALL
        .into_iter()
        .flat_map(|e| {
            Load::ALL
                .into_iter()
                .filter(move |&l| l.has_process() && runs(e, l))
                .map(move |l| (e.name().to_string(), l.name().to_string()))
        })
        .collect();
    assert_eq!(progress(&stderr), expected, "stderr: {stderr}");
}

#[test]
#[ignore = "needs .NET 10"]
fn a_failed_voron_build_stops_the_run() {
    // A RavenDB folder that passes the checks, whose Voron project cannot be loaded.
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir_all(root.join("src/Voron")).unwrap();
    fs::write(
        root.join("src/Voron/Voron.csproj"),
        "esto no es un proyecto",
    )
    .unwrap();
    fs::write(
        root.join("src/CommonAssemblyInfo.cs"),
        "[assembly: AssemblyInformationalVersion(\"7.2.7\")]",
    )
    .unwrap();
    fs::write(
        root.join("NuGet.Config"),
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<configuration><packageSources><clear />\
         <add key=\"nuget.org\" value=\"https://api.nuget.org/v3/index.json\" /></packageSources></configuration>\n",
    )
    .unwrap();
    let bench = Bench::new();
    let out = bench.run(root, None);
    let stderr = text(&out.stderr);
    let last = stderr.lines().last().unwrap_or_default().to_string();
    assert!(
        last.starts_with("No se pudo compilar Voron: ")
            && last.contains("error")
            && last.ends_with('.')
            && !last.ends_with(".."),
        "stderr: {stderr}"
    );
    bench.stopped(&out, &last);
}

/// The cause of the simulated failure `missing`: the key of index `u64::MAX` is not found.
fn missing_cause() -> String {
    let hex: String = krummi_bench::data::key(u64::MAX)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("no se encuentra la clave {hex}")
}

/// A run with the simulated failure `fail` stops with `El motor <engine> falló en la carga <load>: <cause>.`
fn fails(fail: &str, engine: Engine, load: Load, cause: &str) {
    let ravendb = ravendb();
    let bench = Bench::new();
    let out = bench.run(&ravendb, Some(fail));
    let message = format!(
        "El motor {} falló en la carga {}: {cause}.",
        engine.name(),
        load.name()
    );
    bench.stopped(&out, &message);
}

const CHECKSUM_CAUSE: &str = "la suma de comprobación es 1 y se esperaba 0";
const EXIT_CAUSE: &str = "el proceso terminó con el código 3 sin terminar la carga";

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_rust_engine_that_misses_a_key_stops_the_run() {
    fails(
        "krummi:W7:missing",
        Engine::Krummi,
        Load::W7,
        &missing_cause(),
    );
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_rust_engine_with_a_wrong_sum_stops_the_run_named_by_its_process() {
    // W13 runs in W12's process, which names the failure.
    fails(
        "krummi:W13:checksum",
        Engine::Krummi,
        Load::W12,
        CHECKSUM_CAUSE,
    );
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_rust_engine_that_ends_without_a_message_stops_the_run() {
    fails("krummi:W4:exit", Engine::Krummi, Load::W4, EXIT_CAUSE);
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn voron_missing_a_key_stops_the_run() {
    fails(
        "voron:W7:missing",
        Engine::Voron,
        Load::W7,
        &missing_cause(),
    );
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn voron_with_a_wrong_sum_stops_the_run() {
    fails(
        "voron:W13:checksum",
        Engine::Voron,
        Load::W12,
        CHECKSUM_CAUSE,
    );
}

#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn voron_ending_without_a_message_stops_the_run() {
    fails("voron:W4:exit", Engine::Voron, Load::W4, EXIT_CAUSE);
}

/// The engine and load of every progress line of a process, in order (AC-K11).
fn progress(stderr: &str) -> Vec<(String, String)> {
    stderr
        .lines()
        .filter(|l| l.contains(" op/s"))
        .map(|l| {
            let mut words = l.split_whitespace();
            let engine = words.next().unwrap().to_string();
            let load = words.next().unwrap().trim_end_matches(':').to_string();
            (engine, load)
        })
        .collect()
}

// AC-B1 and AC-B4 (AC-K5 with `--solo-krummi-voron`): a reduced Krummi and Voron only run measures Krummi and then
// Voron, every load, and writes the report of B3 with the line *Núcleos* of B5.
#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_krummi_and_voron_only_run_measures_only_those_two() {
    let ravendb = ravendb();
    let bench = Bench::new();
    let out = bench.run_with(&ravendb, None, &["--solo-krummi-voron"]);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    let stdout = text(&out.stdout);
    assert!(
        stdout.starts_with("Ejecución reducida, sin umbrales. Informe: banco-"),
        "{stdout}"
    );
    let [name] = names(bench.cwd.path()).try_into().unwrap();
    assert_eq!(names(bench.work.path()), Vec::<String>::new(), "work");

    let report = fs::read_to_string(bench.cwd.path().join(name)).unwrap();
    assert!(report.contains(
        "
- Ejecución: reducida, solo Krummi y Voron
"
    ));
    let lines: Vec<&str> = report.lines().collect();
    let cpu = lines
        .iter()
        .position(|l| l.starts_with("- Procesador: "))
        .unwrap();
    let cores = lines[cpu + 1];
    // B5: any of its three lines; `desconocido` when asking for the classes or limiting a process failed (R2 of the
    // Codex code review).
    let performance = cores
        .strip_prefix("- Núcleos: ")
        .and_then(|c| c.strip_suffix(" (los motores se miden en ellos)"))
        .and_then(|c| c.split_once(" lógicos de rendimiento de "))
        .is_some_and(|(n, total)| n.parse::<u32>().is_ok() && total.parse::<u32>().is_ok());
    assert!(
        performance
            || cores == "- Núcleos: sin fijar (el sistema no distingue núcleos de rendimiento)"
            || cores == "- Núcleos: desconocido",
        "{cores}"
    );
    check_instructions(&report);
    let engines = lines.iter().find(|l| l.starts_with("- Motores: ")).unwrap();
    assert!(
        engines.starts_with("- Motores: Voron 7.2.7 (.NET 10."),
        "{engines}"
    );
    assert!(!engines.contains(','), "{engines}");
    let rates = table(&report, "Operaciones por segundo");
    check_cells_of(&rates, &Load::ALL, &Engine::KRUMMI_VORON);
    assert!(rates.iter().all(|r| r.len() == 5 && r[4] == "sin evaluar"));
    let sizes = table(&report, "Tamaño del almacén (bytes)");
    check_cells_of(&sizes, &Load::SIZED, &Engine::KRUMMI_VORON);
    assert!(sizes.iter().all(|r| r.len() == 3));
    // Only Voron in the query loads W33–W41 (AC-CU16, AC-TJ15, AC-VQ15, AC-NV6).
    assert_eq!(report.matches("no aplica").count(), 9);
    check_json_paths(&report);
    assert!(report.ends_with(
        "
## Opciones cambiadas

Ninguna.
"
    ));

    let expected: Vec<(String, String)> = Engine::KRUMMI_VORON
        .into_iter()
        .flat_map(|e| {
            Load::ALL
                .into_iter()
                .filter(move |&l| l.has_process() && runs(e, l))
                .map(move |l| (e.name().to_string(), l.name().to_string()))
        })
        .collect();
    assert_eq!(progress(&stderr), expected, "stderr: {stderr}");
}

// AC-B4 (AC-K9 with `--solo-krummi-voron`): a failure stops a Krummi and Voron only run as any other.
#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_krummi_and_voron_only_run_stops_on_a_failure() {
    let bench = Bench::new();
    let out = bench.run_with(
        &ravendb(),
        Some("voron:W7:missing"),
        &["--solo-krummi-voron"],
    );
    bench.stopped(
        &out,
        &format!(
            "El motor Voron falló en la carga {}: {}.",
            Load::W7.name(),
            missing_cause()
        ),
    );
}

// K10: `--carpeta` may be relative to the current folder. Voron resolves a relative store path against its program's
// folder, so the workers get the stores' absolute paths; with a relative one, Voron's base store went next to its
// program and its first read-only load found it empty.
#[test]
#[ignore = "needs .NET 10 and KRUMMI_BENCH_RAVENDB"]
fn a_relative_work_folder_holds_every_store() {
    let ravendb = std::path::absolute(ravendb()).unwrap();
    let cwd = tempfile::tempdir().unwrap();
    fs::create_dir(cwd.path().join("w")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_krummi-bench"))
        .args([
            "--solo-krummi-voron",
            "--reducido",
            "--carpeta",
            "w",
            "--informe",
            "r.md",
        ])
        .arg("--ravendb")
        .arg(&ravendb)
        .current_dir(cwd.path())
        .env_remove("KRUMMI_BENCH_ROLE")
        .env_remove("KRUMMI_BENCH_FAIL")
        .output()
        .expect("the command starts");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert_eq!(names(&cwd.path().join("w")), Vec::<String>::new(), "work");
    assert!(cwd.path().join("r.md").is_file());
}
