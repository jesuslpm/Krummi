# Review rules post-close code review resolutions

Resolutions of [2026-12-09-code-03.md](2026-12-09-code-03.md). Append-only: each update is dated and keeps the
earlier ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-09

Reviewed range `e06c5d76..436928a2` on `feat/review-rules`. Fix commits: `1cfc0f3a` (R1); the record commit that
adds this file (R2).

### R1 — minor: BOM shifts the reported line of an invalid UTF-8 byte

- Disposition: fixed.
- Verification: reproduced. `test_catalog_with_a_bom_names_the_line_of_its_bad_byte` (a BOM, the header, LF and
  `0xFF` on line 2) failed before the fix with `línea 1: no está en UTF-8.` instead of `línea 2`.
- Fix: `read_text` removes the BOM from the bytes and decodes them as `utf-8`, so the error offset and the line
  count share one buffer (`scripts/docs/review_patterns.py`). Checks: `python -m unittest discover -s scripts/docs`
  50 tests OK; `python -I scripts/docs/review_patterns.py check` valid.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — minor: closing report still lists delivered fixes as pending

- Disposition: fixed.
- Verification: `odd/done/tooling/review-rules-report.md` listed the catalog tags, shared rows and script edge
  cases as «no corregidos» after `f4bda95e`, `035140cd` and `34a4e8f0` delivered them, and gave 1435 findings,
  18 script tests and 43 suite tests as current.
- Fix: the report's catalog total, test counts, acceptance line, review summary, RDD table and pending list are
  brought up to date (catalog 1444, script 25 tests, suite 50 tests), the resolved items leave *Pendiente*, and
  the execution document's L17 records the delivered changes.
- Status: claimed fixed, unverified until a follow-up review.

Review record: `docs/reviews/review-rules/2026-12-09-code-03.md`, wrapper status `findings` (R1, R2 open; no open
questions), `threadId` `01a25c3d-1e40-7863-aa3f-6cce8a778978`. Telemetry: coordinator `gpt-6.1-sol` / `high`;
reviewer `krummi-review` `gpt-6.1-sol` / `high`.
