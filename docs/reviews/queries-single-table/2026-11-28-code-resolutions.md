# Single-table queries code review resolutions

Resolutions of [2026-11-28-code.md](2026-11-28-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-28

Review record: [2026-11-28-code.md](2026-11-28-code.md), wrapper status `findings` (R1–R7 open), thread
`01a223a5-494d-7d61-ab72-fa8892019c61`. Telemetry:
- coordinator `gpt-6.1-sol` / `high`;
- reviewer `krummi-review-critical` (Avicenna) `gpt-6-astra` / `xhigh`.

Artifact versions: fix commits `5fdc04f` (R1, R5), `5c843fa` (R4), `f5a8645` (R7) and `06860d6` (R2, R3, R6). Each
fix's test failed before it (RED) and passes after it (GREEN).

### R1 — blocker: implicit projection does not pin the identities of its columns

- Disposition: fixed.
- Fix (`5fdc04f`): rows without `project` use every column of the table, so binding adds each to the used columns
  (`crates/krummi/src/query/bind.rs`), whose identities a statement checks before binding again and `validate` writes
  in `bind`. The document reader cannot know every column at the structure phase, so for such a query it requires that
  `bind.columns` holds the columns the document names, and binding checks the identity of every pinned one
  (`crates/krummi-query/src/read.rs`). A column added later is not a pinned one: per the invalidation table («Otro
  cambio de esquema de N3 de las tablas → Se vuelve a enlazar y a planificar»), the query binds again and returns it.
- Tests: `statements.rs` `ac_cs4_an_implicit_projection_pins_every_column_it_returns` (RED: `bind.columns` was `{}`;
  GREEN: three columns pinned, and after `n` is dropped and added again both the statement and the bound document fail
  with `DifferentSchema`) and `ac_cs4_a_column_added_after_an_implicit_projection_is_bound_again_and_returned`.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — blocker: sort allocates a wide row before checking its memory budget

- Disposition: fixed.
- Fix (`06860d6`): `Sorter::push` measures the row's cost without materializing it (the key's length with
  `KeyColumn::element_len`, the projected values' sizes), spills under the same conditions as before, reserves the cost
  with `reserve_at`, and only then encodes the key into a buffer of its measured length. A `ci` or `ci_ai` text key,
  whose measure folds the text, fails with `memory_bytes` first when it is longer than the budget.
- Test: `allocations.rs`, the case of one row with a 16 MiB `pad` sorted by it in a temporary store with
  `memory_bytes` 1 MiB. RED: `Counted { peak: 50103104, largest: 33554432 }`. GREEN: `LimitExceeded` with found
  `memory_bytes`, measured `peak: 984, largest: 65536`; asserted under 256 KiB each.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: an in-memory sort copies values that must borrow engine memory

- Disposition: fixed.
- Fix (`06860d6`): the sort keeps each row as its raw row (`RawRow<'t>`, which borrows the transaction's pages) with its
  encoded key; projected values are copied only when a run is written to disk, and rows read back from a run are placed
  at their schema positions, so the cursor maps both kinds of row with the projection, as a scan without sort.
- Tests: `sort_rows.rs` `ac_cs10_a_sort_in_memory_hands_out_values_that_borrow_the_pages` and
  `ac_cs10_a_top_k_in_memory_hands_out_values_that_borrow_the_pages` (RED: `row 4321 borrows the page` failed, the
  pointers differed; GREEN: every `pad` pointer equals that of `read.get_row(..).get("pad")`), and
  `ac_cu8_a_sort_that_spills_gives_the_rows_of_its_projection` (store on disk, 256 KiB, projection `["pad","id"]`,
  with and without a limit: the sort spills and gives the right rows).
- Status: claimed fixed, unverified until a follow-up review.

### R4 — major: a non-covering index scan undercounts rows examined

- Disposition: fixed.
- Fix (`5c843fa`): `KeyedScan` scans the rows of an index that does not cover the query as `Current::Through`, and
  each of its rows counts two rows examined, the entry and its row (CU16).
- Test: `planner.rs` `ac_cu12_a_path_through_an_index_counts_its_entries_and_their_rows`: through `index ix_b` the 286
  rows of `b = 3` count 572 (RED: 286) and a budget of 571 fails with `LimitExceeded`; through `index ix_a entries`,
  which covers the query, 40 rows count 40.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — major: replacing a bound table with a tree returns the wrong error class

- Disposition: fixed.
- Fix (`5fdc04f`): `open` (`crates/krummi/src/query/statement.rs`) treats `DifferentTreeType` like `TreeNotFound` for
  a pinned table: its identity is gone, so the error is the different schema of `check_bind`. Unpinned, the name is
  opened as before.
- Test: `statements.rs` `ac_cs4_a_bound_table_replaced_by_a_tree_fails_with_different_schema` (RED:
  `DifferentTreeType`; GREEN: the old statement and the bound document fail with `DifferentSchema`, and the unbound
  document still fails with `DifferentTreeType`).
- Status: claimed fixed, unverified until a follow-up review.

### R6 — major: sorting can move more than 1,024 rows without checking cancellation or time

- Disposition: fixed.
- Fix (`06860d6`): the sort orders runs of 1,024 rows and merges them a row at a time; each row it moves is a unit of
  the periodic checks (`Control::sorted`, which ticks), so a cancellation or a deadline during the sort is noticed
  within 1,024 rows, inside `cut` and the final sort too. A comparator that turns inconsistent after an error was not
  used: since Rust 1.81 the standard sorts may panic on an inconsistent order.
- Test: `sort_rows.rs` `ac_cu12_a_cancellation_while_the_sort_orders_its_rows_fails_the_call` (5,120 rows; the token is
  cancelled when the sort moves its first row, through the hook `krummi::query::testing::with_cancel_at_sorted`). RED:
  the first batch succeeded; GREEN: the call fails with `Cancelled` after the 5,120 rows examined.
- Status: claimed fixed, unverified until a follow-up review.

### R7 — minor: fluent parameter numbering ignores constant construction order

- Disposition: fixed.
- Fix (`f5a8645`): the builder records the order of the calls that give constants (each filter call and its number of
  constants, the latest `limit` and `offset`), and `build` numbers each call's constants after those of the calls
  before it. The document with an aggregate builds its filter's chain with the same numbering. ODD L11 recorded the
  earlier order; it is superseded.
- Test: `documents.rs` `ac_cu1_constants_are_numbered_in_the_order_they_are_given_while_building` (RED: the filter's
  constant took parameter 0 in `table("t").limit(5).filter(...).offset(2)`; GREEN: `u64`, `i32`, `u64`; and a query with
  a limit between two filters gives the same rows as its document executed by hand).
- Status: claimed fixed, unverified until a follow-up review.

Checks after the fixes: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean;
`cargo test -p krummi-query` and `cargo test -p krummi --lib` pass, 0 failed.

Later commits of the same fixes, after the RDD review of `5107813..341a975` (lineage `review-830f1fc443727a5b`):
`afb010d` (R7: the numbered calls tagged with an enum, a debug assertion that every filter constant got its number, and
a test of an aggregate built after a limit), `45c100b` (R2, R3, R6: the kept rows sorted in place with one scratch
buffer, whose slot each row's admitted cost includes, so a spill or a top-k cut never passes the budget; owned rows
always at schema positions and the row of aggregates in a variant of its own) and `a7a6688` (R4: the bench test of W35
counts each `ix_ts` entry with its row). The R3 borrow tests require more than half of the rows to share the address of
`get_row`: a plain scan of a temporary store was observed to hand out whole leaves at other addresses while other tests
run, outside the sort, which stays to investigate (ODD L17, L18).

Checks before the follow-up, at `a7a6688`: `cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets --
-D warnings` clean; `cargo test --workspace --no-fail-fast` 1,488 passed, 0 failed, 38 ignored; the tests of R1–R7
named above pass.
