# Resolutions: code review of queries-plans-explain v1.2

Report: [2026-12-07-code-02.md](2026-12-07-code-02.md).

## 2026-12-07

Review record: [2026-12-07-code-02.md](2026-12-07-code-02.md), range `849940df..1fc880f0`, wrapper status
`findings`, threadId `01a25083-0680-7200-baa1-899e4609b4ba`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort,
reviewer `krummi-review` on `gpt-6.1-sol` with `high` effort.

### R1 — minor: Delivered review reports rewrite historical verification evidence

- **Disposition:** fixed.
- **Fix:** the seven files under `docs/reviews/queries-plans-explain/` that the reopen in `fa01ad77` changed are back to
  their bytes at `849940df`. `git diff 849940df` on them is empty.
- **Remaining step:** the archive at the end of the run moves the execution back to `odd/done/` and rewrites links to
  it. Its commit keeps every delivered report at its delivered bytes. That includes this review's own report, which
  names `odd/tasks/`.
- **Status:** claimed, unverified until a follow-up review.

### R2 — minor: Public explanation documentation omits the new nesting failure

- **Disposition:** fixed.
- **Fix:** the rustdoc of `krummi_query::explain` and the explanation section of `docs/guides/queries.md` now say:
  - an explanation that would pass the JSON nesting ceiling fails with invalid document and `too_deep`;
  - no budget raises that ceiling;
  - the check runs before anything executes;
  - the path is the first value of the explanation past the ceiling (`/plan/...` or `/query/...`), not a path of the
    statement.

  The guide also says that, like its plan, an explanation may pass the default document budgets that `rewrite` and
  `explain_text` read it with.
- **Regression test:** `pe27_an_explanation_past_the_json_nesting_ceiling_fails_with_too_deep`.
- **Status:** claimed, unverified until a follow-up review.

Checks before the follow-up, at 48cc57e2: fmt and clippy clean; `pe27_an_explanation_past_the_json_nesting_ceiling_fails_with_too_deep` passed; `git diff 849940df` on the restored reports is empty.
