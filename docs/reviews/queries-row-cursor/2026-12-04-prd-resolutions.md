# One-row cursor PRD review resolutions

Resolutions of [2026-12-04-prd.md](2026-12-04-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-04

Review record: [2026-12-04-prd.md](2026-12-04-prd.md), wrapper status `findings` (R1–R5 open, one open question),
thread `01a23fb6-6bf3-7b62-9294-7e4178557b0d`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review` `gpt-6.1-sol` / `high`.

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-row-cursor.prd.md`: `731adf5bc5d84a76788274c9644eecc3db1127ce61833f711ca1b209cea3e89a`
- `docs/prd/krummi/queries/queries-single-table.prd.md`: `8a95749495be46a5b4b80b10f3dd699a0d8052bf9a088624b37e32f85c29c091`
- `docs/prd/krummi/queries/queries-single-table.prd.en.md`: `515cf571e4a1d19491227854c6da613f4c32773d0ed8abec0f30e5dfd159f467`
- `docs/prd/krummi/queries/queries.prd.md`: `704e2c3bef1f4184e7dc7725c27280054e2045523cdddd39834923c68843b6b8`
- `docs/prd/krummi/queries/queries.prd.en.md`: `c20020077c85edc2a7be8cd5eefba8050a189e2bd534b947ded0e2882a57cdd8`
- `docs/prd/krummi/queries/queries-typed-rows.prd.md`: `2231c900b36a172fb812f0b0a5faa263a935b2d9ec5a475cee582ddc34e1b45a`
- `docs/prd/krummi/queries/queries-typed-rows.prd.en.md`: `8ee8124dc57ceaa80ef2c6a09b79ee3988dadda562f47861cf2395a55337cb33`

### R1 — blocker: universal value invalidation conflicts with preserved scalar return types

- Disposition: fixed.
- Evidence: the finding is correct: typed reads of fixed-width types return the application's own copies (D11 of the
  root PRD and its annotation), which no borrow ties to the row.
- Fix: CF6 defines a **valor prestado** as exactly the values that today live as long as their batch (the dynamic
  value of a column and all the values of the row, of any column, also of an aggregate or a spill; and, in the typed
  read, text, bytes, vectors and JSON, which are not copied), and says the other typed values are the application's
  copies, as today. CF1, AC-CF2, *Validaciones y mensajes* and *Salida* speak of borrowed values; AC-CF2 also checks
  that a number read with the typed read is usable after advancing and after dropping the cursor. The open question
  («¿La prohibición ... alcanza solo a los préstamos o también pretende cambiar los escalares propios ...?») is
  answered by CF6's «como hoy»: only borrows; no product decision was needed.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: AC-CF1 requires exact results where the inherited oracle permits admissible alternatives

- Disposition: fixed.
- Fix: AC-CF1 requires admissibility against the reference with the rule of AC-CS1 and CS7, and exact rows, order and
  values only for queries whose result is determined (a total order).
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: CF4 conflates periodic clock checks with strict budget enforcement

- Disposition: fixed.
- Evidence: `crates/krummi/src/query/exec.rs` `Control::examine` fails the row-examined budget on the row that passes
  it, after checking cancellation and the deadline; memory is checked on each reservation; only cancellation and the
  deadline are periodic (`work`, every 1,024 units).
- Fix: CF4 now checks cancellation on every read before the end, the time on the first read and every 1,024 units, and
  keeps the budgets as they are (row-examined budget on the row that passes it, memory and spill on the reservation
  that would pass them, the sort spilling before passing memory), with CU16's precedence when one fails. AC-CF3 uses a
  row-examined budget of k as a deterministic failure on read k+1, a spill budget a sort cannot respect, and bounds
  the deadline case by 1,024 examined rows.
- Status: claimed fixed, unverified until a follow-up review.

### R4 — minor: claimed predecessor annotations are absent

- Disposition: fixed.
- Fix: dated annotations of 2026-12-04 added to `queries-single-table.prd.md` (before *Formas de los valores*),
  `queries.prd.md` (before *Estado de partida*) and `queries-typed-rows.prd.md` (before *Estado de partida*), and to
  their English translations, without rewriting the earlier rules.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — minor: AC-CF4 omits the precondition needed for its exact final count

- Disposition: fixed.
- Fix: AC-CF4 now requires an interval with at least n rows, no `offset`, and 1 ≤ k ≤ n.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-04 (verification)

Review record: [2026-12-04-prd-02.md](2026-12-04-prd-02.md), follow-up, wrapper status `findings` (R6 open), thread
`01a23fbc-e1dd-7062-ba3a-aeff086ccab6`; telemetry: coordinator `gpt-6.1-sol` / `high`. Verdict, quoted: "Not ready for
implementation: AC-CF3 needs its fixture precondition."

- R1, R2, R4, R5: "verified resolved". R3: "verified resolved; related new regression is R6".

Artifact version after the fix (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-row-cursor.prd.md`: `b97a48faaeedeb24edacfd502094f090281b2df130a1be94f3305fb6e566084d`

### R6 — minor: AC-CF3 does not ensure a row exists beyond the examined-row budget

- Disposition: fixed.
- Evidence: the finding is correct: reaching the budget does not fail (CU16), so an interval with k rows ends instead of
  failing on read k+1.
- Fix: AC-CF3's fixture is an interval with at least k+1 rows, without residual filter, `limit` or `offset`.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-04 (verification, round 3)

Review record: [2026-12-04-prd-03.md](2026-12-04-prd-03.md), follow-up, wrapper status `approved`, thread
`01a23fc0-e332-72b0-b15c-e7dafa3c825b`. Verdict, quoted: "Ready for implementation within the requested follow-up
scope." The loop ends after three rounds.
