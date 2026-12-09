# Review rules code review resolutions

Resolutions of [2026-12-09-code.md](2026-12-09-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-09

Reviewed range `f69a9ee..2dda820` on `feat/review-rules`. Fix commits: `319a25a` (R2, R3), `7b88209` (R1).

### R1 — major: RR16 overrides an explicit permission for unordered ties

- Disposition: fixed.
- Verification: `docs/prd/krummi/queries/queries-single-table.prd.md:33` says «Las filas empatadas en todas las
  claves salen en un orden no especificado (CS7).», and the catalog row for `queries-single-table`
  `#review-2a388c4a1d420579#7` is `dismissed` for that reason, as the report says.
- Fix: RR16 now says a PRD states the order of every output, ties included, or says explicitly that it is
  unspecified, and that code and tests follow it without inventing a tie-breaker.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — minor: feature aliases hide findings from the prescribed closing report

- Disposition: fixed.
- Verification: reproduced. Before the fix, `report --feature table-row-reads` listed none of
  `starting-state-inaccurate`, `unachievable-guarantee`, `undefined-edge-behavior`. A search of every Codex review
  folder whose name is not an execution slug found four aliases of one execution each:
  `tables-row-reads` (linked from `odd/done/tables/table-row-reads.md`), `tables-collation-followup` (linked from
  `tables-collation.md`), `tables-projection` (linked from `table-projection.md`; the catalog had renamed the RDD
  rows the other way) and `pager-integrity-once` (the PRD that `odd/done/pager/integrity-once.md` implements).
  `tables` stays apart: it is the tables PRD, reviewed across several executions.
- Fix: the catalog's `feature` is now the execution slug (24 rows renamed), and `review-rules.md` defines it so,
  with the mapping rule for review folders named otherwise; the `closing-report` skill's step 4 says the run's
  rows use its execution slug whatever the Codex folder is called. After the fix,
  `report --feature table-row-reads` lists the three patterns (RR18, RR19).
- Status: claimed fixed, unverified until a follow-up review.

### R3 — minor: a follow-up recounts an already pending timeout finding

- Disposition: fixed.
- Verification: `odd/done/trees/trees-fixed-size.md` L22 leaves `R4-ac-x13-timeout-headroom` «pending with the CI
  timing of L20», the same concern L20 recorded.
- Fix: the L22 row (`#review-135e2bafabd287fe#1`) is removed; `ci-check-not-effective` now counts 3 features, 5
  findings. The catalog holds 1281 findings and the rule evidence and snapshot line were regenerated from it.
- Status: claimed fixed, unverified until a follow-up review.

Checks after the fixes: `python3 -m unittest discover -s scripts/docs` OK (42 tests);
`review_patterns.py check` «Catálogo válido: 1281 hallazgos.»; `report` lists 80 repeated patterns, none without
a rule.

Review record: `docs/reviews/review-rules/2026-12-09-code.md`, wrapper status `findings` (R1, R2, R3 open, no open
questions), `threadId` `01a25a42-11a9-7e02-81bc-a086f9542fd8`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.

## 2026-12-09 (verification)

Follow-up [2026-12-09-code-02.md](2026-12-09-code-02.md) over `2dda820..dcdf62c`, verdict quoted: "**Verdict:
Approved.** R1, R2 and R3 are verified resolved. No open findings or correction-caused regressions were found in the
requested scope."

- R1: "verified resolved".
- R2: "verified resolved".
- R3: "verified resolved".

Review record: `docs/reviews/review-rules/2026-12-09-code-02.md`, wrapper status `approved` (no open findings, no
open questions), `threadId` `01a25a4d-12dc-7460-aa1f-00e2122e9b76`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.
