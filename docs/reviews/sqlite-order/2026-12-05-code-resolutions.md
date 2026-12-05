# Resolutions of the code review of sqlite-order

Report: [2026-12-05-code.md](2026-12-05-code.md).

## 2026-12-05

Artifact version: fix commit `6599cfff`.

### R1 — Minor: trailing folder separators change the SQLite database location

- *Disposition:* fixed.
- *Fix:* `sqlite_path` trims the trailing `/` and `\` of the folder before it derives the sibling database, so that
  `work/s`, `work/s/` and `work\s\` all name `work/s.sqlite` (`crates/krummi-bench/examples/planner_crossover.rs`).
- *Evidence:* before the fix, `planner_crossover work/sq-trail/ cargar --filas 1000` left the database inside the store
  (`work/sq-trail/.sqlite`) and none beside it. After it, the same command leaves `work/sq-trail.sqlite` and nothing inside;
  `medir` on `work/sq-trail` reads it (it prints `SQLite por defecto.`), and `una seq 100 sqlite-plan` on
  `work\sq-trail\` runs. `cargo clippy -p krummi-bench --all-targets -- -D warnings` is clean.
- *Status:* claimed, unverified until a follow-up review.

*Review record:* `docs/reviews/sqlite-order/2026-12-05-code.md`, wrapper status `findings` (R1 open), thread
`01a2456a-9011-7db2-8085-5520710ab42b`, coordinator `gpt-6.1-sol` / `high` (telemetry).

## 2026-12-05 (verification)

Follow-up [2026-12-05-code-02.md](2026-12-05-code-02.md) of `78909b77..06a23275`: "Changes requested: R2 (minor) remains
open; R1 verified resolved."

*Review record:* wrapper status `findings` (R2 open), thread `01a24578-3253-7d13-8016-74b3df961e24`, coordinator
`gpt-6.1-sol` / `high` (telemetry).

## 2026-12-05

Artifact version: fix commit `49e37a04`.

### R2 — Minor: trimming backslashes aliases distinct Unix store names

- *Disposition:* fixed.
- *Fix:* `sqlite_path` trims with `std::path::is_separator`, which is `/` on Linux and `/` or `\` on Windows, so that a
  backslash stays part of a Linux name.
- *Evidence:* on Windows, `planner_crossover work/sq-trail/ cargar --filas 1000` and `planner_crossover 'work\sq-trail\'
  cargar --filas 1000` each leave `work/sq-trail.sqlite` beside the store, as with the previous fix.
  `cargo clippy -p krummi-bench --all-targets -- -D warnings` is clean. Not run on Linux.
- *Status:* claimed, unverified until a follow-up review.

## 2026-12-05 (verification)

Follow-up [2026-12-05-code-03.md](2026-12-05-code-03.md) of `06a23275..1c8be737`: "Approved for the requested follow-up
scope: R2 verified resolved; no open findings."

*Review record:* wrapper status `approved`, thread `01a2457b-deee-7b63-b956-5bafa94b5d24`, coordinator `gpt-6.1-sol` /
`high` (telemetry).

## 2026-12-05 (RDD after the approval)

Artifact version: fix commit `67072f01`, after the RDD review `review-51acbcd31a0b66c8` of `71260f8f..a95f11eb`.

- `sqlite_open` keeps the flags of `Connection::open` but the one that creates a missing database, so that the timed
  connection is opened as the others (`SQLITE_OPEN_NO_MUTEX` and `SQLITE_OPEN_URI` were lost). The tuned measurement of
  the closing report ran at `71260f8f`, before `sqlite_open` changed its flags.
- `sqlite_path` moved to `krummi_bench::sqlite::database_beside`, with the test
  `the_database_is_beside_the_folder` for both platforms; a folder made only of separators keeps them.
- `sqlite_load` states that its database must not exist, and the binding in `cargar` is `sqlite_file`.
- *Status:* claimed, unverified until a follow-up review.

## 2026-12-05 (verification)

Follow-up [2026-12-05-code-04.md](2026-12-05-code-04.md) of `a95f11eb..1149765b`: "Approved for the requested follow-up
scope: no open findings." The test `the_database_is_beside_the_folder` also passed on Linux
(`work/runner/20261205T092003.242Z-1149765b0c1d-run`).

*Review record:* wrapper status `approved`, thread `01a24580-e189-7e90-9cbf-30e4badb5a7d`, coordinator `gpt-6.1-sol` /
`high` (telemetry).
