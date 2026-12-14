# Krummi

An embedded, transactional storage engine in Rust, inspired by [Voron](https://github.com/ravendb/ravendb),
the storage engine of RavenDB. The name follows Voron's: *voron* is Russian for raven, and *krummi* is the
Icelandic nickname for the raven.

Implemented so far: module 1, the **Pager** ([PRD](docs/prd/krummi/pager/pager.prd.en.md)), module 2, the
**transactions** ([PRD](docs/prd/krummi/transactions/transactions.prd.en.md)), and module 3, the **journal and recovery**
([PRD](docs/prd/krummi/journal/journal.prd.en.md)), with grouped and direct journal writes
([PRD](docs/prd/krummi/journal/journal-group-commit.prd.en.md)), module 4, **free space**
([PRD](docs/prd/krummi/free-space/free-space.prd.en.md)), and the first five parts of module 5, **trees and key operations**,
**in-order scan and prefix search**, **large values**, **multi-value trees** and **fixed-size trees**
([module PRD](docs/prd/krummi/trees/trees.prd.en.md), [PRD](docs/prd/krummi/trees/trees-keys.prd.en.md),
[PRD](docs/prd/krummi/trees/trees-scan.prd.en.md), [PRD](docs/prd/krummi/trees/trees-large-values.prd.en.md),
[PRD](docs/prd/krummi/trees/trees-multivalue.prd.en.md), [PRD](docs/prd/krummi/trees/trees-fixed-size.prd.en.md)). An
application can create, open, inspect and close stores, on disk
or in memory, and open read transactions from any number of threads and one write transaction at a time, which the
others wait for in order of arrival. A commit that returns survives a crash or a power cut, and opening a store after
a crash recovers it. Inside a transaction it opens named trees and stores, adds, reads and removes entries by key,
with values of up to 256 MiB that reads return as one sequence of bytes without copying them, scans them in key order
from both ends, by interval and by prefix, and removes whole intervals. It also opens multi-value trees, where each
key holds a sorted set of values of up to 2,048 bytes, the empty value included, with their own operations and scans,
and fixed-size trees, whose keys are unsigned 64-bit integers in numeric order and whose values all have the length,
0 to 2,048 bytes, given when the tree is created; asking for a tree's kind by its name gives that length too.
Module 7 has its first part, **tables with schema** ([module PRD](docs/prd/krummi/tables/tables.prd.en.md),
[PRD](docs/prd/krummi/tables/tables-schema.prd.en.md)): named tables of typed columns (integers, floats, `decimal`, text,
bytes, dates and times, `uuid`, `ulid`, vectors and [JSON documents](docs/prd/krummi/tables/tables-json.prd.en.md),
validated when written, read back without a copy, navigated and read as Krummi types) with a primary key, created,
opened, described, renamed, emptied and deleted like trees; rows inserted, updated (only the columns given), read,
deleted and scanned from both ends by ranges of the primary key; schema changes that never rewrite rows; an atomic
bulk load; named sequences; and generators of `ulid`, version 7 `uuid` and SQL Server sequential `uuid` values.
Tables also have secondary indexes, statistics and estimates, and searches of the k nearest rows of a vector, exact or
through approximate IVF-SQ8 [vector indexes](docs/prd/krummi/tables/tables-vector-indexes.prd.en.md) that a background
thread maintains, with relational filters evaluated first.
Queries of one table (module 17, [guide](docs/guides/queries.md)) also filter, sort, project and aggregate by the
distance to a query vector, and ask for the k nearest rows that pass any filter, exactly or, when the query allows it,
through a vector index.
The product and its split into modules are in
the [root PRD](docs/prd/krummi/krummi.prd.en.md).
Every product change starts with a PRD in `docs/prd/krummi/<module>/` (see `CLAUDE.md`).

## Usage guides

Step-by-step guides with every operation and data type, and examples that run as tests
([index](docs/guides/README.md)):

- **Basics:** [Getting started](docs/guides/getting-started.md) · [Stores](docs/guides/stores.md) ·
  [Transactions](docs/guides/transactions.md) · [Errors](docs/guides/errors.md)
- **Trees:** [Trees](docs/guides/trees.md) · [Multi-value trees](docs/guides/multi-value-trees.md) ·
  [Fixed-size trees](docs/guides/fixed-size-trees.md)
- **Tables:** [Tables and schemas](docs/guides/tables.md) · [Rows](docs/guides/rows.md) ·
  [Data types](docs/guides/data-types.md) · [JSON columns](docs/guides/json.md) ·
  [Secondary indexes](docs/guides/indexes.md) · [Sequences and identifiers](docs/guides/sequences-and-ids.md) ·
  [Statistics and estimates](docs/guides/statistics.md) ·
  [Vector search and vector indexes](docs/guides/vector-indexes.md)
- **Queries:** [Queries](docs/guides/queries.md)

## A quick tour

```rust
use std::time::Duration;
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, OpenMode, Schema, Store, StoreOptions, TableMode};

let store = Store::open("data/orders", &StoreOptions::default())?;
println!("{:?}", store.info()); // format version, page size, size, pages, maximum size, temporary, free pages
let read = store.read()?; // a snapshot: sees every write committed before it opened, none after
let write = store.write_with_timeout(Duration::from_secs(5))?; // or store.write() to wait without limit
write.commit()?; // durable when it returns, and visible to the reads opened from now on
store.write()?.commit_deferred()?; // returns at once; durable, and visible to reads, a disk write later
store.make_durable()?; // waits until every commit made so far is durable
let mut write = store.write()?;
let tree = write.open_tree_with("orders", OpenMode::OpenOrCreate)?; // like .NET's FileMode
write.set(&tree, b"order-1", b"two ravens")?; // like a Dictionary: set, try_add, get, remove, len
write.set(&tree, b"order-2", &vec![7u8; 8 << 20])?; // values up to 256 MiB, kept in contiguous pages
let big = write.get(&tree, b"order-2")?.unwrap(); // the whole 8 MiB as one slice, not copied
assert_eq!(big.len(), 8 << 20);
for entry in write.range_prefix(&tree, b"order-", ..)?.rev() { // like BTreeMap::range, from either end
    let (key, value) = entry?; // borrowed from the engine, not copied
    println!("{key:?} {value:?}");
}
write.remove_range(&tree, &b"order-0"[..]..&b"order-5"[..])?; // returns how many entries it removed
let tags = write.open_multi_tree_with("tags", OpenMode::OpenOrCreate)?; // each key holds a sorted set of values
assert!(write.add(&tags, b"order-1", b"urgent")?); // whether it added; contains, value_count, remove_value, remove_key
for value in write.values(&tags, b"order-1", ..)? { // a key's values in order; keys(..) scans keys with their counts
    println!("{:?}", value?);
}
let schema = Schema::new(
    vec![Column::new("id", ColumnType::Ulid).not_null(), Column::new("name", ColumnType::String)],
    &["id"],
);
let people = write.open_table_with("people", TableMode::OpenOrCreate(&schema))?; // a table, with its schema
let id = Value::Ulid(krummi::ids::ulid()?); // increasing in the process, also within one millisecond
write.insert_row(&people, &[("id", id.clone()), ("name", Value::String("Huginn".into()))])?;
let row = write.get_row(&people, &[id])?.unwrap(); // the text borrowed from the engine, not copied
println!("{:?}", row.get("name")); // Some(String("Huginn"))
let projection = write.projection(&people, &["name"])?; // prepared once per schema, kept by the store
let name = projection.column::<krummi::table::projection::Text>(0)?; // its type checked once, not per row
println!("{:?}", projection.bind(&row)?.get(&name)); // Some("Huginn"), as row.text(1) reads it
drop(row); // a borrowed row ends before the commit
write.commit()?;
drop(read);
store.close()?; // moves everything into krummi.data and removes the journal
```

## How it works

A store is a folder with one file, `krummi.data`, made of 8 KiB pages. While it is open, the folder may also hold
the journal files `krummi.journal.<number>`, the `krummi.temp` subfolder and, while an index is created, the
`krummi.sort` subfolder of its sort files; a clean close removes them. Only one
process can have it open at a time. The `krummi` crate is the public API; `krummi-pager`, `krummi-tx` and `krummi-tree` are internal to the engine, and
`krummi-pager` is the only crate allowed to use `unsafe` code (decision D12 of the root PRD).

As in Voron, a write transaction changes copies of its pages and every page keeps its number. A commit enters the
queue of the write-ahead journal (LZ4-compressed records with checksums) and releases the write turn; the journal's
own thread writes every queued commit in one write, directly to the disk when the file system allows it, so commits
from several threads share one wait for the disk (group commit). The next writer sees a queued commit at once; reads
see it once it is durable, which is when a durable commit returns. `cargo run --release -p krummi-tx --example
commit_rate` measures durable commits per second.
The committed version lives in a scratch area, in mapped files of `krummi.temp`, until no open read needs the
version before it; then the store's transfer thread writes it in its place in `krummi.data`. Commits, the end of a
read and the journal making a group durable only wake that thread, which gathers them into one pass at most every
200 ms (at once when the scratch area grew by 32 MiB since the last pass), so a page many commits rewrite is
written once per pass. It flushes `krummi.data` and records in the header how far the journal has been applied only
when that releases a journal file. Opening a store after a crash replays the journal from that point.

Free space is a map of bits, one page of it per region of about 65,400 pages (511 MiB), at a fixed place in the
region, so the map never needs pages reserved through itself. Pages after the frontier were never used; the map
records the free ones before it. A write reserves single pages or exact ranges of up to a region, from the map
first and at the frontier otherwise, and frees pages for the writes that follow its commit: the readers that still
see a freed page keep its earlier version in the scratch area, so a long read never makes `krummi.data` grow. The
map pages travel through the journal like any other page; the engine reads them only when a reservation needs them,
and the store information reports the free pages without reading them. `cargo run --release -p krummi-tx --example
free_space_timing` measures reservations on a store of 1 million pages.

Trees are B+ trees of slotted 8 KiB pages, with keys of 1 to 2,048 bytes in byte order and values of up to 256 MiB.
A value whose entry would not fit twice in a leaf lives off it, in a run of contiguous pages of its own that is never
changed: overwriting it writes a new run and frees the old one, and removing it, or emptying or deleting its tree,
frees the run without reading it, so a damaged value can always be removed. Reads and scans return every value as
one contiguous sequence without copying it, also in a temporary store. A catalog, itself a B+ tree, maps each tree's name to its identity, kind, root page and number of
entries; it takes no page until the first tree is created. A changed node keeps its page number, so a write needs no
path copying, and reads return values without copying them. Opening and creating follow .NET's `FileMode` (open,
create new, open or create, create or empty, empty), and the key operations follow a .NET `Dictionary`. A page whose
layout is inconsistent is reported as damage, never trusted. A read transaction verifies a page's checksum the first
time it reads it from the data file while the store stays open, and again after the engine rewrites it; a write
transaction does the same with the pages it reads from the data file. A node whose layout already passed with that same
checksum is not checked again while the store stays open, as `cargo run --release -p krummi --example node_check_timing`
measures; a node a write transaction changed is checked the first time it reads it after each change. Scans follow Rust's `BTreeMap::range`: two bounds,
each included, excluded or open, and an optional prefix, consumed from the front or the back; a scan keeps the
path from the root at each end and reads no page until it is used, and a range removal frees the subtrees wholly
inside the interval in one descent. `cargo run --release -p krummi --example tree_timing` measures storing, reading
and removing 1 million entries, `--example scan_timing` scanning them and removing them by intervals, and
`--example value_timing` storing and reading values from 1 KiB to 8 MiB and a mixed load.

A multi-value tree is a tree whose leaf entries hold each key's values. While a key's values are few, they live
sorted in its entry; when an Add takes the key past a promotion threshold, they move to a tree of their own for that
key, outside the catalog, and they come back to the entry only when removals take it below a lower demotion
threshold, so a key at the edge does not move back and forth. With its values in a tree of their own, a key's empty
value is a flag of its entry, since tree keys are never empty. Emptying, deleting or overwriting the tree, and removing a key, free those trees too.
`cargo run --release -p krummi --example multi_timing` measures them with several pairs of thresholds and loads,
against a normal tree whose keys are the key followed by the value.

A fixed-size tree has nodes of its own, denser than the slotted nodes: a leaf entry is only its 8-byte key, little
endian, and its value, and a branch entry its key and its child, so a leaf holds 1,020 entries of length 0 and 510 of
8 bytes. Its keys are integers, so a scan takes integer bounds and has no prefix. Its handle carries the length of its
values, which its catalog entry keeps.

## Layout

| Path | Contents |
|---|---|
| `crates/krummi/` | Public API of the engine |
| `crates/krummi-query/` | Queries of one table (module 17): the `query/1` and `execution/1` documents, the fluent API, the description of the store and the JSON Schemas; the only crate that depends on `serde` (`krummi::query` holds the engine's side: binding, planning and execution) |
| `crates/krummi-pager/` | The Pager: paged data file, memory mapping, locking, growth, scratch area and snapshots, journal and recovery; the only crate with `unsafe` |
| `crates/krummi-tx/` | Transactions: the write turn and its queue, read and write transactions, the internal page API, free space |
| `crates/krummi-tree/` | B+ trees over the page API: slotted nodes, splits and merges, multi-value trees, fixed-size trees with dense nodes of their own, and the catalog of named trees |
| `crates/krummi-bench/` | The comparative benchmark (module 6): the `krummi-bench` command, its Rust worker and engine adapters, and in `voron/` the .NET program that measures Voron; not part of the engine |
| `docs/benchmark/` | Reports of the complete benchmark runs |
| `docs/performance/` | Performance plan: diagnosis and optimizations to meet the benchmark thresholds |
| `scripts/runner/` | The Linux runner: runs the build, tests, benchmarks and profiling of a commit on a Linux machine (`docs/linux-runner.md`) |
| `odd/tasks/` | ODD executions in progress: execution document, phase log and closing report |
| `odd/done/` | Finished ODD executions, one folder per module |
| `.github/workflows/` | Continuous integration: the engine checks and the reduced benchmark on Linux and Windows |
| `CLAUDE.md` | Agent instructions: workflow, checks, closing and worktree rules |
| `.claude/skills/` | Project skills: `prd`, `vibe-coding`, `closing-report`, `worktree` |
| `.claude/hooks/` | Guard that keeps a worktree session inside its own copy |
| `AGENTS.md` | Instructions for review-only agents such as Codex: their role and a map of how Claude works here |
| `.agents/skills/` | Review skills for those agents: `review-prd`, `review-code` |
| `docs/methodology/` | The working method (PRD, vibe coding, ODD, SDD) and its slides |
| `docs/prd/krummi/` | Product PRDs (Spanish authoritative, `*.prd.en.md` translations): the root PRD, then one folder per module |
| `scripts/docs/` | `move_docs.py`: moves documents and rewrites the links to them (archives and reopens executions) |
| `docs/worktrees.md` | Guide to working on several changes at once in worktree copies |
| `scripts/worktree/` | Scripts behind the `worktree` skill, with their tests |
| `scripts/slides/` | Speaker-notes audio for the methodology slides |

## Comparative benchmark

The benchmark ([PRD](docs/prd/krummi/benchmark/benchmark.prd.md)) measures Krummi against Voron, LMDB (through heed), redb,
canopydb and fjall in 41 loads, every commit durable, and writes a Markdown report in Spanish. In each load Krummi
must reach at least 80% of Voron's operations per second, or, in the query loads W33–W41, which only Krummi runs, 80%
of the same work done with the table API directly; the command ends with code `1` when it misses one. It needs the .NET 10 SDK and a folder with the RavenDB 7.2.7 source code, from which it builds Voron:

```powershell
git clone --depth 1 --branch 7.2.7 https://github.com/ravendb/ravendb.git work/ravendb-7.2.7
cargo run --release -p krummi-bench -- --ravendb work/ravendb-7.2.7 [--carpeta <carpeta>] [--informe <archivo>] [--reducido] [--solo-krummi-voron]
```

`--carpeta` is where it creates the stores (the system's temporary folder by default) and `--informe` the report's
file (`banco-<fecha>-<hora>.md` in the current folder by default). In a complete run the JSON path loads W36 and W37
write two tables of 1,000,000 documents of about 4 KiB each, about 8 GB of documents, before they measure: leave that
much free space in `--carpeta`. The nearest neighbour loads W38 and W39 build a table of 100,000 vectors of 128
dimensions, and W40 and W41 one of 100,000 normalized vectors of 768 dimensions with the cosine metric, and wait until
its vector index is ready before they measure. The report's header says which instruction set (`sse2`, `avx2` or
`avx512`) the distance kernels use. `--reducido` divides the quantities by about 100,
measures once and evaluates no threshold: it checks that the benchmark works, and CI runs it on both systems. A
complete run is meant for the maintainer's machine before a release, with the machine otherwise idle.
`--solo-krummi-voron` measures only Krummi and Voron, which is enough for the thresholds and takes about half an hour
instead of about four hours ([PRD](docs/prd/krummi/benchmark/benchmark-krummi-voron.prd.md)). On a processor whose system tells
performance cores from efficiency cores (Windows on a hybrid Intel processor, for example), every run limits the
engine processes to the performance cores, and the report's *Núcleos* line says where they were measured.

SQLite has no vectors without extensions, so the vector queries of 17.4 are compared, without threshold, with
PostgreSQL and pgvector instead: W38's query, W39's and a distance threshold, on the same data, and W40's, W41's and a
cosine distance threshold on the data of W40 and W41. The example
`vector_queries` writes the data and measures the Krummi side; the script runs PostgreSQL and its client in Docker
containers on the same machine and measures the same queries ([`pgvector_compare.sh`](scripts/bench/pgvector_compare.sh)):

```bash
cargo run --release -p krummi-bench --example vector_queries -- work/vq16 [--reducida]
scripts/bench/pgvector_compare.sh work/vq16 work/vq16/pgvector.md --consultas
```

The distance kernels choose once per process, on x86-64, the widest instruction set the processor has (SSE2, AVX2 or
AVX-512), and give the same bits with any of them ([PRD](docs/prd/krummi/tables/tables-vector-kernels.prd.md));
`krummi::distance_instructions()` names the one in use. The build features `krummi/distance-cap-sse2`,
`distance-cap-avx2` and `distance-cap-avx512` cap it, for tests and measurements; with several, the lowest wins.
Two maintainer scripts use them: [`instruction_ab.py`](scripts/bench/instruction_ab.py) measures the example
`vector_queries` with each cap in alternating rounds, and [`nv_differential.py`](scripts/bench/nv_differential.py)
checks that each cap reads a store written by an earlier commit with the same rows and distance bits as that commit:

```bash
python3 scripts/bench/instruction_ab.py work/ab work/ab-results 20 sse2,avx2,avx512
python3 scripts/bench/nv_differential.py --base <commit> --work work/nv-differential --caps sse2,avx2,avx512
```

## Checks of the engine

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

GitHub Actions runs these checks on Linux and Windows on every push and pull request
([`.github/workflows/ci.yml`](.github/workflows/ci.yml)), and the full acceptance sweeps (AC10 and the tree
sweeps) in a separate job per system, apart from the checks, so the sweeps have their own runner and time budget.

The suite runs a sample of the every-byte damage sweep (AC10), for the Pager's pages and for a store written through
transactions, with and without free space, and for a store with trees. The full sweeps reopen a store 65,536 times each and are an acceptance step that CI runs on both
systems. Locally, an antivirus that scans every modified file can make them impractically slow:

```bash
cargo test -p krummi-pager --test pages -- --ignored ac10
cargo test -p krummi-tx --test commit -- --ignored ac10
cargo test -p krummi-tx --test free_space -- --ignored ac10
cargo test -p krummi --test tree_integrity -- --ignored ac10
```

On Windows, an administrator can exclude one folder from Microsoft Defender while measuring, and point the tests'
temporary folder at it. While the exclusion exists, nothing written to that folder is scanned, so remove it as soon
as the measurement ends. The tests must reach the folder by its long path: `%TEMP%` is often a short (8.3) path, and
the exclusion did not apply to files opened through it.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/antivirus/Add-DefenderExclusion.ps1     # %TEMP%\krummi-av-bench
$oldTmp = $env:TMP; $env:TMP = "$env:LOCALAPPDATA\Temp\krummi-av-bench"
cargo test -p krummi-pager --test pages -- --ignored ac10
$env:TMP = $oldTmp
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/antivirus/Remove-DefenderExclusion.ps1
```

## Tests of the tooling

```powershell
python -m unittest discover -s .claude/hooks -p "test_*.py"
python -m unittest discover -s .claude/skills/closing-report/scripts -p "test_*.py"
python -m unittest discover -s .claude/skills/prd/scripts -p "test_*.py"
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/worktree/tests/Test-Worktree.ps1
```

On Linux, the tests of the [Linux runner](docs/linux-runner.md):

```bash
bash scripts/runner/tests/test_runner.sh
bash scripts/runner/tests/Test-InvokeLinux.sh
```
