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
