//! What the orchestrator and the workers say to each other (design D4). The Rust worker and the .NET program for
//! Voron print the same lines.
//!
//! A worker is started as `<worker> <command> <arguments>` (the Rust worker is `krummi-bench` with
//! `KRUMMI_BENCH_ROLE=worker`; the Voron one is the .NET program):
//!
//! - `run <engine> <load> <scale> <store> [<source>]`: runs a load. `<store>` is a folder that does not exist yet,
//!   which the worker creates; repetition `i` uses the store `<store>/rep-<i>`. `<source>` is the closed store the
//!   load starts from: the base store, or the store of the last measured repetition of W17, W19 or W21. The worker
//!   never modifies `<source>`: it copies it (not measured) into `<store>/rep-<i>` for every repetition of a
//!   modifying load, and once into `<store>/rep-0` for a read-only load, whose repetitions all use that store
//!   opened once (K4). It leaves the store of its last repetition closed, for the size of K9 and for the loads
//!   that start from it; it may delete the stores of earlier repetitions.
//! - `prepare <engine> <scale> <store>`: builds the base store (W2's data, not measured) and closes it.
//! - `versions`: prints the `versions` lines of the components it knows (`lmdb` for the Rust worker, `dotnet` for
//!   the Voron program).
//! - `cores` (Voron program only): prints one `core <id> <class>` line per logical core, or none when the system gives
//!   no class (`crate::orchestrator` limits the engine processes with them, B4 of the Krummi and Voron only PRD).
//!
//! A JSON path load's process (W36, which measures W37 too) and a nearest neighbour load's (W38, which measures W39
//! too, and W40, which measures W41 too) also print, for each repetition of each load, one `side` line per measurement
//! taken beside it (`Load::sides`, TJ20 of queries-text-json.prd.md, VQ16 of queries-vectors.prd.md, NV7 of
//! tables-vector-kernels.prd.md); only Krummi runs them, so the Voron program never prints one.
//!
//! On success it prints only protocol lines on standard output and exits with `0`. On failure it prints one line
//! with the cause on standard error and exits with `1`; anything it printed before is ignored.

use crate::data::Digest;
use crate::measure::Repetition;
use crate::workload::{Load, Side};

/// One line of a worker's standard output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// `data <load> <digest>`: the digest of the data the load received (AC-K7), once per load and process.
    Data { load: Load, digest: u64 },
    /// `rep <index> <load> <operations> <nanoseconds>`: a repetition. W12's process prints W12 and W13 lines.
    Rep { load: Load, repetition: Repetition },
    /// `side <index> <load> <side> <operations> <nanoseconds>`: a repetition of a measurement beside a load: its
    /// direct operation or its floor (TJ20).
    Side {
        load: Load,
        side: Side,
        repetition: Repetition,
    },
    /// `versions <dotnet or lmdb> <version>`: a version for the report.
    Version { component: String, version: String },
}

impl Line {
    pub fn data(load: Load, digest: Digest) -> String {
        format!("data {} {}", load.id(), digest.hex())
    }

    pub fn rep(load: Load, index: u32, operations: u64, nanos: u64) -> String {
        format!("rep {index} {} {operations} {nanos}", load.id())
    }

    pub fn side(load: Load, side: Side, index: u32, operations: u64, nanos: u64) -> String {
        format!(
            "side {index} {} {} {operations} {nanos}",
            load.id(),
            side.id()
        )
    }

    pub fn parse(line: &str) -> Option<Line> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["data", load, digest] => Some(Line::Data {
                load: Load::from_id(load)?,
                digest: u64::from_str_radix(digest, 16).ok()?,
            }),
            ["rep", index, load, operations, nanos] => Some(Line::Rep {
                load: Load::from_id(load)?,
                repetition: Repetition {
                    index: index.parse().ok()?,
                    operations: operations.parse().ok()?,
                    nanos: nanos.parse().ok()?,
                },
            }),
            ["side", index, load, side, operations, nanos] => Some(Line::Side {
                load: Load::from_id(load)?,
                side: Side::from_id(side)?,
                repetition: Repetition {
                    index: index.parse().ok()?,
                    operations: operations.parse().ok()?,
                    nanos: nanos.parse().ok()?,
                },
            }),
            ["versions", component, version] => Some(Line::Version {
                component: component.to_string(),
                version: version.to_string(),
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let mut d = Digest::default();
        d.feed(b"k");
        assert_eq!(
            Line::parse(&Line::data(Load::W7, d)),
            Some(Line::Data {
                load: Load::W7,
                digest: d.value()
            })
        );
        assert_eq!(Line::rep(Load::W13, 2, 100_000, 5), "rep 2 W13 100000 5");
        assert_eq!(
            Line::parse("rep 2 W13 100000 5"),
            Some(Line::Rep {
                load: Load::W13,
                repetition: Repetition {
                    index: 2,
                    operations: 100_000,
                    nanos: 5
                }
            })
        );
        assert_eq!(
            Line::parse("versions lmdb 0.9.70"),
            Some(Line::Version {
                component: "lmdb".into(),
                version: "0.9.70".into()
            })
        );
        assert_eq!(
            Line::side(Load::W37, Side::Floor, 1, 10_000, 7),
            "side 1 W37 floor 10000 7"
        );
        assert_eq!(
            Line::parse("side 1 W37 floor 10000 7"),
            Some(Line::Side {
                load: Load::W37,
                side: Side::Floor,
                repetition: Repetition {
                    index: 1,
                    operations: 10_000,
                    nanos: 7
                }
            })
        );
        assert_eq!(Line::parse("side 1 W37 suelo 10000 7"), None);
        assert_eq!(Line::parse("rep x W1 1 1"), None);
        assert_eq!(Line::parse("hello"), None);
    }
}
