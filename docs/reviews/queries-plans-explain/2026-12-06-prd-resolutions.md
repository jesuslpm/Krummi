# Queries plans and explain PRD review resolutions

Resolutions of [2026-12-06-prd.md](2026-12-06-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-06

Review record: [2026-12-06-prd.md](2026-12-06-prd.md), wrapper status `findings` (R1–R4, Q1–Q3), threadId
`01a24a00-239a-7182-9222-182dc70b166c`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort, reviewer `krummi-review-critical` on `gpt-6-astra` with
`xhigh` effort. Verdict quoted: "Not ready for implementation."

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-plans-explain.prd.md`: `2f345a31fb4dd3c25b6ccc44d112411876e415884e5f7d2ad698268e798cc5f6`

### R1 — major: comparison ignores sort keys that are not projected

- Disposition: fixed (consistency with CU9 and CS7 of the parent PRD).
- Fix: PE16 no longer limits the order check to projected columns. The sort keys are compared even when they are
  not projected (CU9), because R has them and C does not need to return them. `{"kind": "order"}` now names the
  first position whose row is none of the rows that can occupy that position of R's window in some order that
  respects R's sort keys, with tied rows in any order. That is CS7's "same sequence of sort-key values as the
  window". AC-PE13 adds the counterexample from the report: sort by `rank`, project `id`, candidate `[2,1]` gives
  `order` at position `"0"`, and swapping two rows with equal `rank` is admissible.
- Answers Q1 without a new product rule: the parent PRD already fixes the semantics.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: comparing by written form conflates a SQL null with a stored JSON null

- Disposition: fixed (consistency with CS7: admissibility compares values, and the two are different values).
- Fix: PE16 compares rows by their typed values. Two values are equal when they have the same written form and are
  both, or neither, column nulls. A column null is therefore not equal to a stored JSON `null`, even though PE17
  writes both as `null`. The output forms of PE17 stay as the user chose them. AC-PE13 adds a candidate that returns
  the stored JSON `null` where the reference returns a column null, which is `not_admissible`.
- Answers Q2 without changing an output form.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: generated names have no catalog identity, and key provenance is unchecked

- Disposition: fixed (consistency with CS6: a plan never gives a wrong result silently, and data damage is only
  reported for damaged data).
- Fix:
  - PE5 `refs` lists only the table columns that its scans and lookups read (their `cols`), plus the keys. The names
    an `aggregate` creates are not table columns and are not in `refs`.
  - Every operator resolves the names it uses against the columns its input gives, not against the catalog. An
    `aggregate`'s `as` is a new column with the type of CU12, even when it has the name of a table column.
  - The primary-key columns that `key_lookup`, `top_k`, `key_union` and `key_intersect` require must come from the
    table, through operators that pass their input's columns on. An `aggregate` column with the key's name and type
    is not the key, and the plan fails with `missing_key`.
  - The `invalid_refs` and `missing_key` rows of the codes table say so. The note after the table separates
    `invalid_refs` (a `cols` name missing from `refs`) from `unavailable_column` (a name the operator's input does
    not give).
  - The validation criterion adds three cases: a `filter` on an `aggregate`'s `as` prepares, also when the name is a
    table column's; and a `key_lookup` over an `aggregate` whose `as` has the primary key's name and type fails with
    `missing_key`.
- Answers Q3 without a new product rule.
- Status: claimed fixed, unverified until a follow-up review.

### R4 — minor: the starting state overstates coverage

- Disposition: fixed.
- Fix: the *Estado de partida* row now says what exists:
  - rewriting accepts queries and executions;
  - validating without executing accepts a query and returns its normalized form with `bind`;
  - there are JSON Schemas for `query/1`, `execution/1` and `store/1`, and `store/1` is only written.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-06 (verification)

Review record: [2026-12-06-prd-02.md](2026-12-06-prd-02.md), wrapper status `findings` (R1 open), threadId
`01a24a09-95e6-7ef3-aea5-586f267bcdf2`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review-critical` on `gpt-6-astra` with `xhigh` effort. Verdict quoted: "Not ready for implementation."

- R1: "still open. The original unique-`id` counterexample is fixed, but the replacement rule leaves an ambiguity
  for repeated projected values."
- R2: "Verified resolved: SQL null versus stored JSON null".
- R3: "Verified resolved: generated names and primary-key provenance".
- R4: "Verified resolved: document-operation starting state".

## 2026-12-06 (round 2 fixes)

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-plans-explain.prd.md`: `ebe2cffece19080b3b4f938c2796043a3d789684ea63fc906a3ef3d172ca2ccb`

### R1 — major: ordering comparison does not preserve multiplicity across positions

- Disposition: fixed (consistency with CS7, which needs the key sequence and the multiplicity together).
- Fix: PE16 now derives `order` and `row` from one joint pass instead of a check per position and a global
  multiplicity check:
  - R's rows are split into groups with equal sort keys. If the statement does not sort, all rows are in one group.
  - The pass goes through the result's positions from 0. Each position takes one equal row from the rows not yet
    taken in the group of R's window row at that same position. Each row of R is therefore taken once.
  - The first position that cannot take a row gives `order` with that position if its row is still among R's
    untaken rows, in another group. Otherwise it gives `row` with that row, because R does not have it or has it
    fewer times.
  - The greedy choice is exact because the positions of one group form a contiguous segment of the window, and any
    row of the group is valid anywhere in that segment.
- AC-PE13 adds the report's reproduction: rows `(1,"a",1)`, `(2,"b",1)`, `(3,"a",2)`; sort by `rank`, take 2,
  project `label`. The candidate `["a","a"]` gives `order` at position `"1"`, because position 0 takes rank 1's
  `"a"` and the remaining `"a"` belongs to rank 2.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-06 (verification, round 3)

Review record: [2026-12-06-prd-03.md](2026-12-06-prd-03.md), wrapper status `findings` (R5 open), threadId
`01a24a0f-8fa0-75e2-8ba8-c09c407d4bd3`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Not ready for implementation."

- R1: "Verified resolved: hidden ordering keys and joint multiplicity".
- R2, R3, R4: "remain **previously verified resolved**".
- R5 (new): "comparison output example contradicts the corrected diagnostic rule".

## 2026-12-06 (round 3 fixes)

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-plans-explain.prd.md`: `96a3dcddf5d5f2a60986620e00c733aa74a818e0f8712ee1d5587da39217dcae`

### R5 — major: comparison output example contradicts the corrected diagnostic rule

- Disposition: fixed.
- Fix: the comparison example in *Salida* now uses a real order-only counterexample.
  - The candidate sorts by `created` ascending.
  - Its row at position 0 is the oldest Spanish customer since the date. R has that row, but in another
    sort-key group than the row at position 0 of R's window, so PE16 gives `order` at `"0"`.
  - The candidate's work now matches that plan: the same index scan and the same rows examined and pages.
  - The prose adds that a candidate that forgot the country filter gives `row` with a French customer R does not
    have, as PE16 and AC-PE13 say.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-06 (verification, round 4)

Review record: [2026-12-06-prd-04.md](2026-12-06-prd-04.md), wrapper status `approved`, threadId
`01a24a13-56ad-7292-8623-e022a2ee0184`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Ready for implementation within the requested
follow-up scope."

- R5: "Verified resolved: comparison output example matches the diagnostic rule".
- No finding open. The loop ends after four rounds.

## 2026-12-07 (amendment after implementation)

The implementation left one product question open (Q1 in the closing report
[queries-plans-explain-report.md](../../../odd/done/queries/queries-plans-explain-report.md)). With `in_list` at 0, a query
and its execution with explanation work, but the plan of that explanation fails to execute. PE8 counted one point for
a range without lists, against its own promise that "el plan de su explicación cabe en sus presupuestos". The user
chose that a range without lists counts no points against `in_list`. The PRD goes to version 1.1:

- PE8 counts only the points of the ranges with lists and quotes the user's decision.
- AC-PE6 adds the case: with `in_list` at 0, the plan of the explanation of a query without lists executes and gives
  the rows of the query.

This is not a finding of a review. It goes through a follow-up so that Codex checks the amendment against the rest of
the PRD.

Artifact versions (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-plans-explain.prd.md`: `e7856ab6a79af80983f85f77d4b9e21f5dca9838705bce1ac1f4cede8eabcb44`
- `docs/prd/krummi/queries/queries-plans-explain.prd.en.md`: `93f23d0324c5b41d0f65e56c1a028cf46dcda58076c464b6723685fcdf7b22fa`

## 2026-12-07 (verification, amendment)

Review record: [2026-12-07-prd.md](2026-12-07-prd.md), wrapper status `approved`, threadId
`01a24ef4-753b-7463-a91d-b5f69ff01def`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Ready for implementation within the requested
follow-up scope."

- No finding open, no open question.
