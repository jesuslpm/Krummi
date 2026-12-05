# queries-planner-io

Objective: the planner and the index scans of the single-table queries account for how rows are spread in the table, their
size and whether their pages are in memory; the index scans ask the system for their next pages ahead. Branch
`feat/queries-single-table` (worktree copy), from `8df1e0a6`. Delivery: `ask-on-risk`. Tests: `cargo test --workspace`.
No PRD: the cost model is left to the implementation (queries-single-table PRD); no observable result changes.

## Specs

- **S1 — Index steps that go forward.** From the conversation of 2026-12-05: the look at an index tells, among the steps
  far from the row before, those that go forward in the table («las que avanzan siempre en el mismo sentido») from those
  that jump at random, and gives them a cost between the near and the far one. Case: the groups index of the measurement
  (1,000 groups that take turns), which pays in memory up to about 8 % of the rows while the planner leaves it near 4 %.
  User: «De acuerdo, empieza con ello junto con lo de mincore».
- **S2 — Whether the pages are in memory.** Linux: `mincore` on a sample of pages, before touching them, so that the
  planner tells pages in memory from pages on disk. Windows: no query (Codex's investigation of 2026-12-05,
  `work/windows-residency-probe/`: `QueryWorkingSetEx` gives the same bits for cold pages and pages in the system cache);
  the planner assumes them in memory, as today. User: «Veamos primero si hay una forma en Windows que merezca la pena»;
  Codex: «En Windows, mantené el modelo de costes en memoria como valor predeterminado».
- **S3 — Row size.** User: «incluye el tamaño de la fila en el análisis y tenlo en cuenta en el planificador.» The planner
  learns it from how many rows the look finds in each leaf of the table.
- **S4 — Pages asked for ahead.** User: «Lo que digo es incluir esta optimización de los hints en las tareas que hemos
  planificado». A scan of rows through an index asks the system for the leaves of its next rows before reading them:
  `madvise(MADV_WILLNEED)` on Linux, `PrefetchVirtualMemory` on Windows, as Voron does. It must not slow down the scans
  whose pages are in memory.
- **S5 — Measurement.** Both machines in parallel (standing rule). Windows with the files out of memory once, at the end,
  before and after S4: the parent gives the user a command that the user runs as administrator with RAMMap (`-Et`). User:
  «Sí, me das el comando y yo lo ejecuto en un prompt como administrador.»

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S4 | inline | done | `df8476f5`, `220fa81a`, `b8ee8961`, `e22a2558`, `3003c752`, `8b74fc9e`, `f5f3042b` |
| T2 | S1, S3 | inline | done | `0d56ebf2` |
| T3 | S2 | inline | done | `fb0cd66e`, `513c7f7d`, `a801bbd1` |
| T4 | S5 | inline | done | `work/windows-cold/`, `work/runner/20261205T142000.248Z-f5f3042b66c4-run` |
| T5 | — | inline | done | RDD `review-5e7c3ea9bd2f95a1`, `review-d71ea660e26aa69e`; Codex approved; report |

Order: S4 first, since asking for the pages ahead lowers the cost of misjudging where they are (S2).

## Log

- **L1** (2026-12-05) User requests, verbatim: «De acuerdo, empieza con ello junto con lo de mincore cuando terminen las
  comprobaciones y hayas hecho la fusión.» «incluye el tamaño de la fila en el análisis y tenlo en cuenta en el
  planificador.» «Lo que digo es incluir esta optimización de los hints en las tareas que hemos planificado» «Sí, me das
  el comando y yo lo ejecuto en un prompt como administrador.» «Sí, empieza».
- **L2** Estimate given before the start: 3 to 5 hours. Start confirmed at 10:31 (phase log).
- **L3** Exploration of the pager, the tree and the index scans delegated to a read-only explorer (mapping trigger: more
  than five sequential lookups across four crates).
- **L4** T1 `df8476f5`: scans through an index time batches of 64 rows and, above 5 µs a row, ask the system for the
  leaves of their next 64 rows (`madvise(MADV_WILLNEED)`, `PrefetchVirtualMemory`). Kubuntu, files out of memory, against
  `8df1e0a6` (`work/runner/20261205T104342.449Z-df8476f50bbd-run`): unordered index, 75-byte rows, 0.1 % 81→19 ms, 1 %
  147→68; 3,500-byte rows 1 % 365→69, 5 % 1,004→158; groups index 0.1 % 97→19 but 5 % 113→125 and 10 % 129→173. In
  memory within noise, perhaps +3-5 % on the ordered index with small rows. A first run failed on an SSH timeout.
- **L5** Cause of the groups loss: the rows are mostly cached after the first passes, but each batch keeps a slow row, so
  the scan keeps asking for pages already in memory, one `madvise` each. Fix `220fa81a`: one `mincore` a batch, asking
  only for pages not in memory (adds `libc` to the pager on Linux, risk item 5: independent verifier at the end); the
  clock and the end are read once a batch.
- **L6** T2 `0d56ebf2`: far steps that go one way (`Order::Forward`, 12.5 a row) and the rows per leaf of the table scale
  the far costs (fit 4.4 %, 7 %, 14-19 %). The unordered column of the internal test was a stride permutation
  (`id * 1777 % n`), which the look rightly calls forward: replaced by a hash shuffle.
- **L7** The Windows in-memory check of `df8476f5` was stopped after one of 16 runs (about an hour left), to measure the
  final code instead.
- **L8** `220fa81a` regressed: `mincore` over spans of up to 128 MiB cost 0.7 ms a call (unordered index at 1 % 67→303 ms).
  `b8ee8961` drops the filter (`mincore` a page at a time, only for the look) and asks for 64 KiB windows when the rows go
  one way, since asking for single leaves kept the system from reading around them.
- **L9** T3 `fb0cd66e`: the look asks `mincore` whether each leaf it reaches is in memory before reading it; with most on
  the disk the planner uses `disk_fetch` (forward 2.77·r^0.85, apart 5.35·r^0.906, r rows a leaf). `513c7f7d`: rows off
  their leaf on the disk count r = 20 when apart; `a801bbd1`: r = 1.5 when they go one way. `e22a2558`: the scan stops
  asking when its rows share leaves (8 or more a leaf). `3003c752`: the page-count test forces its batches quick (it
  failed under suite load).
- **L10** Kubuntu, files out of memory, plan before → after (`work/runner/20261205T112130.855Z-e22a2558661a-run`,
  `work/runner/20261205T114125.755Z-a801bbd1c778-run`): unordered 75 B 1 % 149.5→53.5 ms; groups 75 B 1 % 84.2→48.6;
  groups 6,000 B 10 % 337→155; unordered 3,500 B 1 % 243→72. In memory the choices stay within 1.14 of the best.
- **L11** Windows run by the user as administrator with RAMMap (`work/windows-cold/Run-Cold.ps1`, `cold.tsv`,
  13:01-13:13): with 75-byte rows the new index was 3-8 times slower than the base (groups 10 % 102→814 ms), with
  3,500-byte rows up to 3 times faster. Reproduced without administrator: a fresh copy made with unbuffered I/O
  (`robocopy /J`) is out of the cache; a copy read once by another process is in the system's cache but not mapped. The
  RAMMap run matched the second state (base index 8 ms at 1 ‰, against 101 ms truly cold): the store stayed, or came
  back, in the cache. In that state asking ahead slowed the scan (groups 10 % 96→752 ms): the time of the asks, counted
  in the batch, kept the scan asking. A diagnostic build without the asks (`KRUMMI_NO_HINTS`) matched the base.
- **L12** `8b74fc9e`: the time spent asking is left out of the batch's time, and on Windows a batch is slow from 20 µs a
  row (cached pages mapped for the first time take up to 6 µs a row). 75 B on Windows, cached: at par with the base (rnd
  10 ‰ 47.7→48.9 ms, grp 100 ‰ 94.6→97.0); cold: rnd 1 ‰ 106→34, 10 ‰ 309→202, grp 1 ‰ 132→40, 10 ‰ 139→53, 100 ‰
  239→162; rnd 100 ‰ index 509→639, where the plan reads the table. Full grids at HEAD on both machines running
  (`work/windows-cold/win_*.txt`, Linux `t6.tsv`).
- **L13** Kubuntu at `8b74fc9e` (`work/runner/20261205T141428.395Z-8b74fc9eb862-run`): cached at par with the base where
  `a801bbd1` lost (unordered 75 B 1 % 14.3→9.7 ms, groups 3,500 B 1 % 19.2→9.6), but on the disk the unordered 75 B 1 %
  went 67→90 ms: leaving the look ahead out of the batch made slow batches look quick. `f5f3042b` leaves out only the
  system call. Kubuntu (`work/runner/20261205T142000.248Z-f5f3042b66c4-run`), base → HEAD, index: on the disk
  unordered 75 B 1 ‰ 83→18.5, 1 % 148→73, groups 75 B 1 ‰ 97→31, 1 % 102→38, 10 % 128→84, unordered 3,500 B 1 % 691→113,
  10 % 2,115→424; cached at par except unordered 3,500 B 1 % 17.9→21.9 (as at `a801bbd1`). Windows
  (`work/windows-cold/win_*.txt` at `8b74fc9e`, `v4_*.txt` at `f5f3042b`, at par with it): cached at par everywhere;
  on the disk unordered 75 B 1 ‰ 104→34, 1 % 302→199, groups 1 % 136→54, 10 % 229→161, unordered 3,500 B 1 % 475→145,
  10 % 3,005→850; unordered 75 B 10 % 472→651 (the plan reads the table, 270). On Windows the plan of groups 75 B 10 %
  reads the table where the index is faster (cached 131 against 95 ms), since it assumes the pages in memory.
- **L14** T5 checks at `f5f3042b`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`
  clean; `cargo test --workspace` 1,575 passed, 0 failed, 38 ignored. The failure of the page-count test seen at 11:18
  predates its fix `3003c752` (11:19). Independent verifier (sonnet, high; risk item 5, `libc`): no defect; `libc` is
  Linux-only and already in the lock file through memmap2, one added line in `Cargo.lock`; unsafe calls sound. Its
  points: the cached loss of L13 (accepted, recorded as a limit); the SAFETY comments overclaimed alignment to system
  pages above 8 KiB, fixed in `7e73ef78`; its probe for the end change of a scan was tried and dropped, since a scan
  that turns to the other end asked no page after the turn even with the switch-off removed (0 pages), so it pinned
  nothing; untested: the planner's disk branch (needs files out of memory) and `Snapshot::in_memory`.
- **L15** `0046087b` commits this document and its phase log, so that the RDD review of `8df1e0a6..HEAD` (committed
  only) has no untracked files to select.
- **L16** RDD review of `8df1e0a6..0046087b` (committed only), lenses risk, resilience, readability, reliability:
  approved, lineage `review-5e7c3ea9bd2f95a1`, acknowledged (authority burned). Advisory findings, none blocking:
  R4 WARNING the look ahead of a write scan runs before it learns that the source cannot ask (`ranges.rs:281-285`);
  R2 WARNING `LOOK_BELOW` (210) is not a bound of `disk_fetch` above about 58 rows a leaf (`plan.rs:1120-1122`), and R3
  WARNING the gate that skips the look can then underestimate a disk (`plan.rs:1465`); R2 SUGGESTION the one-way test is
  written twice (`index_scan.rs:493`, `ranges.rs`); R2 SUGGESTION stale «S4» and `mincore` citations for `libc`
  (`Cargo.toml:33-34`); R2 SUGGESTION the 55 rows a leaf unnamed (`plan.rs:1123-1131`); R3 WARNING plans depend on the
  page cache on Linux, and R3 WARNING the disk cost path has no deterministic test. Handled with the Codex review.
- **L17** Codex review R1 (`docs/reviews/queries-planner-io/2026-12-05-code.md`): `findings`, R1 blocker (look ahead
  hides damage and can fail a write), R2 blocker (look ahead reads entries outside CF3 and the examined budget), R3
  major (cached loss on Linux). R1 for writes fixed in `2cc8285e` (RED 402 against 468 pages, then green); R3 fixed in
  `0ed0aebc` (Linux slow from 15 µs: cached at par with the base and with never asking, ten rounds,
  `work/runner/20261205T145318.808Z-2cc8285e9b01-run`, `20261205T145617.406Z-2cc8285e9b01-run`). R2 and R1 for reads
  went to the user (2026-12-05), who chose «Excepción para pistas (Recomendado)»: the entries read only to ask for
  pages are neither examined nor lent, damage among them is ignored and the execution fails only if it reaches that
  row, and a write looks at nothing ahead. Annotation added to CF3 of the row-cursor PRD (Spanish and English).
- **L18** Codex follow-up (`docs/reviews/queries-planner-io/2026-12-05-code-02.md`): `approved`, R1, R2 and R3 verified
  resolved; resolutions in `docs/reviews/queries-planner-io/2026-12-05-code-resolutions.md`. Full checks before it at
  `6df83509`: fmt and clippy clean, 1,575 passed, 0 failed, 38 ignored.
- **L19** RDD review of the last slice `7d87da89..f8a7623e` (committed only), lenses risk, reliability, readability:
  approved, lineage `review-d71ea660e26aa69e`, acknowledged (authority burned). Advisory findings, none blocking:
  R2 SUGGESTION `will_need(&[])` used as a capability check (`ranges.rs:261-264`); R2 SUGGESTION the resolutions file
  repeats the heading `## 2026-12-05`; R3 WARNING no test pins the CF3 annotation for reads (entries ahead not
  examined, damage among them ignored); R3 SUGGESTION no deterministic test of the 15 µs threshold.
- **L20** Closing report: [queries-planner-io-report.md](queries-planner-io-report.md).

