# Resolutions of the code review of queries-near-leaf

Report: [2026-12-04-code.md](2026-12-04-code.md).

## 2026-12-04

The review approved `1b8ce149..00c1df6a` with no findings, so there is nothing to resolve.

*Review record:* `docs/reviews/queries-near-leaf/2026-12-04-code.md`, wrapper status `approved`, thread
`01a241e3-fd80-7b03-90ce-02d7ec443ee0`, coordinator and reviewer `gpt-6.1-sol` / `high` (telemetry).

### A change after the review: `b1f9b52a`

The scan of the primary key carried the kept leaf, which it never uses. The leaf is now in the locator of the scans
through an index (`Through` in `crates/krummi/src/table/ranges.rs`), and `Locate::locate` takes `&mut self`. The lookups
do not change. Checks on that commit: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D
warnings` clean; `cargo test --workspace`, 1,566 passed, 0 failed and 38 ignored. A follow-up reviews it.
