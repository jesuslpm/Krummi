# Resolutions of the code review of queries-planner-io

Report: [2026-12-05-code.md](2026-12-05-code.md).

## 2026-12-05

Artifact versions: fix commits `2cc8285e`, `0ed0aebc`.

### R1 — Blocker: speculative scan errors are hidden and can silently invalidate a write

- *Disposition:* fixed for write transactions; `pending` for read transactions (product decision, tied to R2).
- *Fix:* `Ahead::ask` asks the source whether it can ask (`will_need(&[])`) before it looks at any entry ahead, so a
  write transaction, whose source cannot ask, reads no index entry or branch beyond the rows the scan reaches
  (`crates/krummi/src/table/ranges.rs`, commit `2cc8285e`).
- *Evidence:* new assertion in `a_slow_scan_through_an_index_asks_ahead_and_gives_the_same_rows`
  (`crates/krummi/src/table/index_tests.rs`): the first 200 rows of a write through `ix_rnd` read the same pages with
  every batch forced slow as forced quick. Before the fix it failed with `left: 402`, `right: 468`; after it, it passes.
  `cargo test -p krummi --lib`: 239 passed, 0 failed, 5 ignored.
- *Read transactions:* a read that looks ahead and meets a damaged page discards the error, and the scan meets it
  itself only if it reaches that row. Whether a hint may read entries the consumer never reaches, and what such a read
  does with damage, is the product question of R2.
- *Status:* claimed, unverified until a follow-up review.

### R2 — Blocker: look-ahead examines future index entries outside the cursor's budget

- *Disposition:* `pending` (product decision).
- *Evidence:* confirmed. To know which leaves of the table its next rows live in, the look-ahead reads up to 64 index
  entries past the current row, which the cursor's examined count does not include. CF3 of the row-cursor PRD reads
  «para prestar una fila, la ejecución examina solo las filas y las entradas que necesita para llegar a ella». S4 asks
  for hints for the next rows, and declares no override of CF3. The hints cannot be had without those entries, so
  either the contract makes room for them (and states how they count and what damage met among them does), or the
  index scans give up the hints.
- *Status:* pending; the question goes to the user.

### R3 — Major: recorded resident-page scans regress despite S4's acceptance condition

- *Disposition:* fixed.
- *Fix:* on Linux a batch is slow from 15 µs a row instead of 5 µs (`Ahead::SLOW`,
  `crates/krummi/src/table/ranges.rs`, commit `0ed0aebc`); Windows keeps 20 µs (`8b74fc9e`).
- *Evidence:* Kubuntu, ten rounds each, medians in ms, the store in the page cache and each query in a new process:

  | Case | Base | 5 µs | 15 µs | Asking never |
  |---|---:|---:|---:|---:|
  | Unordered, 3,500 B, 1 % | 17.3 | 21.5 | 17.7 | — |
  | Unordered, 3,500 B, 1 % (second run) | 20.0 | 24.0 | 19.8 | 19.8 |
  | Unordered, 3,500 B, 10 % (second run) | 112.5 | 128.0 | 112.1 | 112.1 |

  On the disk, 15 µs keeps the gains: unordered 75 B 1 ‰ 82.6 → 18.9 ms, 1 % 150.5 → 82.1, groups 75 B 1 % 98.3 →
  36.9, unordered 3,500 B 1 % 726.4 → 124.6, groups 3,500 B 1 % 152.4 → 109.5 (5 µs: 99.4). Runs:
  `work/runner/20261205T145318.808Z-2cc8285e9b01-run` (`t8.tsv`, base, 5, 10 and 15 µs) and
  `work/runner/20261205T145617.406Z-2cc8285e9b01-run` (`t9.tsv`, base, 5 and 15 µs, asking never). Groups 75 B at
  10 % stays 4-5 % slower than the base also when it never asks (31.7 against 32.9 ms), so that rest is not the hints.
- *Status:* claimed, unverified until a follow-up review.

*Review record:* `docs/reviews/queries-planner-io/2026-12-05-code.md`, wrapper status `findings` (R1, R2, R3 open),
thread `01a246a4-6f2b-71a2-953d-40c38132aad8`, coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review-critical`
`gpt-6-astra` / `xhigh` (telemetry).

## 2026-12-05

Artifact version: the annotation to CF3 in `docs/prd/krummi/queries/queries-row-cursor.prd.md` (and `.prd.en.md`) and
the comment of `Ahead` in `crates/krummi/src/table/ranges.rs`, in the commit that adds this entry.

### R2 — Blocker: look-ahead examines future index entries outside the cursor's budget

- *Disposition:* fixed by a product decision. The user, asked on 2026-12-05 with the three options (an exception for
  hints, counting the entries in the budget, or no hints in index scans), chose «Excepción para pistas (Recomendado)».
- *Fix:* annotation of 2026-12-05 to CF3 of the row-cursor PRD: a slow scan through an index may read up to 64 entries
  ahead of its row only to ask the system for the pages of its next rows; those entries do not count among the
  examined ones (CU16) and are not lent; damage among them is ignored, and the execution fails only if it reaches that
  row; a write looks at nothing ahead. The doc of `Ahead` cites it. The budget of AC-CF4 (2·k) is unchanged.
- *Status:* claimed, unverified until a follow-up review.

### R1 — Blocker: speculative scan errors are hidden (read transactions)

- *Disposition:* fixed by the same decision: damage met only by the look ahead is ignored, and the execution fails when
  it reaches that row, as before; writes look at nothing ahead (`2cc8285e`).
- *Status:* claimed, unverified until a follow-up review.

Checks before the follow-up, at `6df83509`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D
warnings` clean; `cargo test --workspace` 1,575 passed, 0 failed, 38 ignored, including the regression assertion of R1
in `a_slow_scan_through_an_index_asks_ahead_and_gives_the_same_rows`.

## 2026-12-05 (verification)

Follow-up [2026-12-05-code-02.md](2026-12-05-code-02.md) of `7d87da89..` the commit of the checks record: "Approved:
R1, R2 and R3 are verified resolved; no findings remain open in the requested follow-up scope." R1 verified resolved;
R2 verified resolved (against the CF3 annotation chosen by the user); R3 verified resolved.

*Review record:* wrapper status `approved`, thread `01a24770-c4fa-7b73-abf5-66da59ceed52`, coordinator `gpt-6.1-sol` /
`high`, reviewer `krummi-review-critical` `gpt-6-astra` / `xhigh` (telemetry).

