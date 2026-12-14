//! The measurement plan (K3, AC-K11): every engine in turn, and within each, its base store and then one worker
//! process per load in table order (W12 and W13 in one). The workers speak the protocol of `crate::protocol`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::Stop;
use super::child::{self, Ended};
use super::cores::{self, Pin};
use crate::cli::Failure;
use crate::measure::{Repetition, load_metric, whole};
use crate::protocol::Line;
use crate::size::folder_size;
use crate::worker::ROLE_VARIABLE;
use crate::workload::{Engine, Load, Scale, Side, Start, expected_operations, released, runs};

/// How the orchestrator starts each worker.
pub struct Workers {
    /// The Rust worker: this executable.
    pub rust: PathBuf,
    /// The Voron program, run with `dotnet`.
    pub voron: PathBuf,
    /// The limit of the engine processes to the performance cores (B4), when there is one.
    pub pin: Option<Pin>,
}

impl Workers {
    pub fn command(&self, engine: Engine) -> Command {
        if engine == Engine::Voron {
            let mut command = Command::new("dotnet");
            command.arg(&self.voron);
            command
        } else {
            let mut command = Command::new(&self.rust);
            command.env(ROLE_VARIABLE, "worker");
            command
        }
    }

    /// The version a worker's `versions` command prints for `component`; `None` if it cannot say.
    pub fn version(&self, engine: Engine, component: &str) -> Result<Option<String>, Stop> {
        match child::run(self.command(engine).arg("versions")) {
            Ended::Interrupted => Err(Stop::Interrupted),
            Ended::Finished(f) if f.code == Some(0) => {
                Ok(f.stdout.lines().find_map(|l| match Line::parse(l) {
                    Some(Line::Version {
                        component: c,
                        version,
                    }) if c == component => Some(version),
                    _ => None,
                }))
            }
            _ => Ok(None),
        }
    }

    /// The classes of the logical cores, from the Voron program's `cores` command; `None` if it cannot say (B4).
    pub fn classes(&self) -> Result<Option<Vec<(usize, u32)>>, Stop> {
        match child::run(self.command(Engine::Voron).arg("cores")) {
            Ended::Interrupted => Err(Stop::Interrupted),
            Ended::Finished(f) if f.code == Some(0) => Ok(cores::parse_classes(&f.stdout)),
            _ => Ok(None),
        }
    }
}

/// What the plan measured: the metric of every load and engine that ran it, the sizes of K9, and Krummi's metric of
/// every measurement beside a JSON path load (TJ20).
#[derive(Default)]
pub struct Measured {
    pub metrics: BTreeMap<(Load, Engine), f64>,
    pub sizes: BTreeMap<(Load, Engine), u64>,
    pub sides: BTreeMap<(Load, Side), f64>,
}

/// Runs the whole plan for `engines` (in the order of K3) with their stores under `sub`, strictly one process at a
/// time.
pub fn run(
    workers: &Workers,
    sub: &Path,
    scale: Scale,
    engines: &[Engine],
) -> Result<Measured, Stop> {
    let mut measured = Measured::default();
    // Krummi runs first and every load: its data digests are the reference of every other engine (AC-K7).
    let mut reference = BTreeMap::new();
    for &engine in engines {
        run_engine(workers, sub, scale, engine, &mut reference, &mut measured)?;
    }
    Ok(measured)
}

fn run_engine(
    workers: &Workers,
    sub: &Path,
    scale: Scale,
    engine: Engine,
    reference: &mut BTreeMap<Load, u64>,
    measured: &mut Measured,
) -> Result<(), Stop> {
    let (warmups, repetitions) = scale.repetitions();
    let last = warmups + repetitions - 1;
    let last_store = |store: &Path| store.join(format!("rep-{last}"));
    let loads: Vec<Load> = Load::ALL
        .into_iter()
        .filter(|&l| l.has_process() && runs(engine, l))
        .collect();
    let dir = sub.join(engine.id());
    let base = dir.join("base");

    // A failure preparing the base store is one of the first load that uses it.
    let first_on_base = loads
        .iter()
        .copied()
        .find(|l| l.start() == Start::Base)
        .expect("every engine runs loads on the base store");
    worker(
        workers,
        engine,
        first_on_base,
        &[
            "prepare".into(),
            engine.id().into(),
            scale.id().into(),
            base.clone().into(),
        ],
    )?;
    eprintln!("{}: almacén base preparado", engine.name());

    for (i, &load) in loads.iter().enumerate() {
        let store = dir.join(load.id());
        let mut args: Vec<OsString> = vec![
            "run".into(),
            engine.id().into(),
            load.id().into(),
            scale.id().into(),
            store.clone().into(),
        ];
        match load.start() {
            Start::Empty => {}
            Start::Base => args.push(base.clone().into()),
            Start::After(previous) => args.push(last_store(&dir.join(previous.id())).into()),
        }
        let stdout = worker(workers, engine, load, &args)?;
        let fail = |cause: &str| Stop::Failed(engine_failure(engine, load, cause));
        let results = read_output(&stdout, load, scale).map_err(|c| fail(&c))?;

        let mut progress = Vec::new();
        for (printed, output) in results {
            match reference.get(&printed) {
                None if engine == Engine::Krummi => {
                    reference.insert(printed, output.digest);
                }
                Some(&expected) if expected == output.digest => {}
                _ => return Err(fail("los datos no coinciden con los de Krummi")),
            }
            let metric = load_metric(&output.repetitions, warmups);
            measured.metrics.insert((printed, engine), metric);
            for (side, repetitions) in output.sides {
                let metric = load_metric(&repetitions, warmups);
                measured.sides.insert((printed, side), metric);
            }
            progress.push(progress_line(printed, metric));
        }
        if Load::SIZED.contains(&load) {
            let size = folder_size(&last_store(&store)).map_err(|e| fail(&e.to_string()))?;
            measured.sizes.insert((load, engine), size);
        }
        // A store that other loads start from (W17, W19, W21 and W23) stays until the last of them has run.
        for released in released(&loads, i) {
            remove(&dir.join(released.id())).map_err(|c| fail(&c))?;
        }
        eprintln!("{} {}", engine.name(), progress.join("; "));
    }
    let last_load = *loads.last().expect("every engine runs loads");
    remove(&dir).map_err(|c| Stop::Failed(engine_failure(engine, last_load, &c)))
}

/// Runs one worker process, attributed to `load`, and returns its standard output.
fn worker(
    workers: &Workers,
    engine: Engine,
    load: Load,
    args: &[OsString],
) -> Result<String, Stop> {
    let fail = |cause: &str| Stop::Failed(engine_failure(engine, load, cause));
    match child::run_with(workers.command(engine).args(args), workers.pin.as_ref()) {
        Ended::Interrupted => Err(Stop::Interrupted),
        Ended::NotStarted(e) => Err(fail(&e.to_string())),
        Ended::Finished(f) if f.code == Some(0) => Ok(f.stdout),
        Ended::Finished(f) => {
            let cause = super::one_line(&f.stderr);
            if cause.is_empty() {
                let code = f.code.map_or("desconocido".to_string(), |c| c.to_string());
                Err(fail(&format!(
                    "el proceso terminó con el código {code} sin terminar la carga"
                )))
            } else {
                Err(fail(&cause))
            }
        }
    }
}

/// `El motor <motor> falló en la carga <carga>: <causa>.`
fn engine_failure(engine: Engine, load: Load, cause: &str) -> Failure {
    Failure::new(
        format!(
            "El motor {} falló en la carga {}: {}.",
            engine.name(),
            load.name(),
            super::one_line(cause)
        ),
        1,
    )
}

/// What a process printed for one load: its repetitions, its data digest and the repetitions of every measurement
/// beside it (TJ20).
#[derive(Debug)]
struct Output {
    repetitions: Vec<Repetition>,
    digest: u64,
    sides: BTreeMap<Side, Vec<Repetition>>,
}

/// What every load a process printed (`Load::printed`: W12's prints W12 and W13, W36's W36 and W37) gave, checked: one
/// data line per load, repetitions numbered from 0 as the scale says, and the operations of the table (AC-K5), also in
/// each measurement beside the load (`Load::sides`), which has the load's operations.
fn read_output(stdout: &str, load: Load, scale: Scale) -> Result<BTreeMap<Load, Output>, String> {
    let printed = load.printed();
    let mut repetitions: BTreeMap<Load, Vec<Repetition>> = BTreeMap::new();
    let mut sides: BTreeMap<(Load, Side), Vec<Repetition>> = BTreeMap::new();
    let mut digests: BTreeMap<Load, u64> = BTreeMap::new();
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let invalid = || format!("el proceso escribió una línea no válida: {}", line.trim());
        match Line::parse(line).ok_or_else(invalid)? {
            Line::Data { load, digest } if printed.contains(&load) => {
                if digests.insert(load, digest).is_some() {
                    return Err(invalid());
                }
            }
            Line::Rep { load, repetition } if printed.contains(&load) => {
                repetitions.entry(load).or_default().push(repetition);
            }
            Line::Side {
                load,
                side,
                repetition,
            } if printed.contains(&load) && load.sides().contains(&side) => {
                sides.entry((load, side)).or_default().push(repetition);
            }
            _ => return Err(invalid()),
        }
    }
    let (warmups, measured) = scale.repetitions();
    // `of` names what the repetitions measure, after «esperadas».
    let check = |l: Load, reps: &[Repetition], of: &str| {
        if !reps.iter().map(|r| r.index).eq(0..warmups + measured) {
            return Err(format!(
                "el proceso no dio las repeticiones esperadas {of} {}",
                l.name()
            ));
        }
        if let Some(expected) = expected_operations(l, scale)
            && let Some(r) = reps.iter().find(|r| r.operations != expected)
        {
            return Err(format!(
                "el número de operaciones es {} y se esperaba {expected}",
                r.operations
            ));
        }
        Ok(())
    };
    let mut results = BTreeMap::new();
    for &l in printed {
        let reps = repetitions.remove(&l).unwrap_or_default();
        check(l, &reps, "de la carga")?;
        let mut beside = BTreeMap::new();
        for &side in l.sides() {
            let reps = sides.remove(&(l, side)).unwrap_or_default();
            let of = match side {
                Side::Direct => "de la operación directa de la carga",
                Side::Floor => "del suelo de la carga",
            };
            check(l, &reps, of)?;
            beside.insert(side, reps);
        }
        let digest = digests.remove(&l).ok_or_else(|| {
            format!(
                "el proceso no dio la suma de los datos de la carga {}",
                l.name()
            )
        })?;
        results.insert(
            l,
            Output {
                repetitions: reps,
                digest,
                sides: beside,
            },
        );
    }
    Ok(results)
}

/// Removes a store folder and everything in it.
fn remove(path: &Path) -> Result<(), String> {
    fs::remove_dir_all(path).map_err(|e| format!("no se puede borrar {}: {e}", path.display()))
}

/// The progress line of one load's metric, after the engine's name. Its format is left to the implementation by the
/// benchmark PRD; it writes the rate as the report does (annotation of 2026-11-07), so the two read alike.
fn progress_line(load: Load, metric: f64) -> String {
    format!("{}: {} op/s", load.name(), whole(metric))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The progress rate is grouped and rounded like the report's (ties up), not with `{:.0}`'s ties to even.
    #[test]
    fn a_progress_line_writes_the_rate_as_the_report_does() {
        assert_eq!(
            progress_line(Load::W1, 812_345.4),
            "carga-en-orden: 812.345 op/s"
        );
        assert_eq!(progress_line(Load::W4, 86.0), "escrituras-sueltas: 86 op/s");
        assert_eq!(progress_line(Load::W16, 2.5), "apertura: 3 op/s");
    }

    #[test]
    fn the_output_of_a_process_is_checked() {
        let ok = "data W12 00ff\nrep 0 W12 7 10\nrep 0 W13 1000 10\ndata W13 01\n";
        let results = read_output(ok, Load::W12, Scale::Reduced).unwrap();
        assert_eq!(results[&Load::W12].digest, 0xff);
        assert_eq!(results[&Load::W13].repetitions[0].operations, 1_000);
        assert!(results[&Load::W12].sides.is_empty());

        let fails = |out: &str| read_output(out, Load::W4, Scale::Reduced).unwrap_err();
        assert_eq!(
            fails("data W4 1\nrep 0 W4 159 10\n"),
            "el número de operaciones es 159 y se esperaba 160"
        );
        assert_eq!(
            fails("data W4 1\nrep 1 W4 160 10\n"),
            "el proceso no dio las repeticiones esperadas de la carga escrituras-sueltas"
        );
        assert_eq!(
            fails("rep 0 W4 160 10\n"),
            "el proceso no dio la suma de los datos de la carga escrituras-sueltas"
        );
        assert_eq!(
            fails("data W5 1\n"),
            "el proceso escribió una línea no válida: data W5 1"
        );
        assert_eq!(
            fails("hola\n"),
            "el proceso escribió una línea no válida: hola"
        );
        // A load without measurements beside it prints none.
        assert_eq!(
            fails("data W4 1\nrep 0 W4 160 10\nside 0 W4 direct 160 10\n"),
            "el proceso escribió una línea no válida: side 0 W4 direct 160 10"
        );
        // Full scale: the warm-up and three measured repetitions.
        let full =
            "data W4 1\nrep 0 W4 10000 1\nrep 1 W4 10000 1\nrep 2 W4 10000 1\nrep 3 W4 10000 1\n";
        assert!(read_output(full, Load::W4, Scale::Full).is_ok());
    }

    // TJ20: W36's process prints W36 and W37, each with its direct operation and its floor, every one with the rows of
    // the table as its operations.
    #[test]
    fn a_json_path_process_prints_its_measurements_beside_each_load() {
        let mut ok = String::new();
        for load in ["W36", "W37"] {
            ok.push_str(&format!("data {load} 0a\nrep 0 {load} 10000 30\n"));
            ok.push_str(&format!(
                "side 0 {load} direct 10000 20\nside 0 {load} floor 10000 10\n"
            ));
        }
        let results = read_output(&ok, Load::W36, Scale::Reduced).unwrap();
        assert_eq!(
            results.keys().copied().collect::<Vec<_>>(),
            [Load::W36, Load::W37]
        );
        let w37 = &results[&Load::W37];
        assert_eq!(w37.repetitions[0].nanos, 30);
        assert_eq!(w37.sides[&Side::Direct][0].nanos, 20);
        assert_eq!(w37.sides[&Side::Floor][0].nanos, 10);

        let without_floor = ok.replace("side 0 W37 floor 10000 10\n", "");
        assert_eq!(
            read_output(&without_floor, Load::W36, Scale::Reduced).unwrap_err(),
            "el proceso no dio las repeticiones esperadas del suelo de la carga consulta-ruta-json-tardia"
        );
        let short = ok.replace("side 0 W36 direct 10000", "side 0 W36 direct 9999");
        assert_eq!(
            read_output(&short, Load::W36, Scale::Reduced).unwrap_err(),
            "el número de operaciones es 9999 y se esperaba 10000"
        );
    }

    // VQ16: W38's process prints W38 and W39, each with its direct operation and no floor, every one with its searches
    // as its operations; NV7: W40's prints W40 and W41 likewise.
    #[test]
    fn a_nearest_process_prints_its_direct_operation_beside_each_load() {
        for (first, second, name) in [
            (Load::W38, Load::W39, "consulta-vecinos-aproximados"),
            (Load::W40, Load::W41, "consulta-vecinos-coseno-aproximados"),
        ] {
            let (a, b) = (first.id(), second.id());
            let mut ok = String::new();
            for load in [&a, &b] {
                ok.push_str(&format!(
                    "data {load} 0a\nrep 0 {load} 100 30\nside 0 {load} direct 100 20\n"
                ));
            }
            let results = read_output(&ok, first, Scale::Reduced).unwrap();
            assert_eq!(results.keys().copied().collect::<Vec<_>>(), [first, second]);
            let printed = &results[&second];
            assert_eq!(printed.repetitions[0].nanos, 30);
            assert_eq!(printed.sides[&Side::Direct][0].nanos, 20);
            assert!(!printed.sides.contains_key(&Side::Floor));

            let with_floor = format!("{ok}side 0 {b} floor 100 10\n");
            assert_eq!(
                read_output(&with_floor, first, Scale::Reduced).unwrap_err(),
                format!("el proceso escribió una línea no válida: side 0 {b} floor 100 10")
            );
            let without_direct = ok.replace(&format!("side 0 {b} direct 100 20\n"), "");
            assert_eq!(
                read_output(&without_direct, first, Scale::Reduced).unwrap_err(),
                format!(
                    "el proceso no dio las repeticiones esperadas de la operación directa de la carga {name}"
                )
            );
            let short = ok.replace(&format!("rep 0 {a} 100"), &format!("rep 0 {a} 10000"));
            assert_eq!(
                read_output(&short, first, Scale::Reduced).unwrap_err(),
                "el número de operaciones es 10000 y se esperaba 100"
            );
        }
    }
}
