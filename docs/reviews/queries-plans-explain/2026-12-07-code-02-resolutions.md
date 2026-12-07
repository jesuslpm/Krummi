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

## 2026-12-07 (verification, round 2)

Review record: [2026-12-07-code-03.md](2026-12-07-code-03.md), range `1fc880f0..e8f86356`, wrapper status `findings`,
threadId `01a25088-5837-7ca0-898a-44d5b64bd190`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Not approved: R1 remains open (minor); R2 is
verified resolved."

- R2: verified resolved.
- R1: "still open". The five code reports were delivered while the execution was in `odd/tasks/`. The earlier archive
  had rewritten them, and the reopen had restored their delivered text. So restoring them to `849940df` moved them away
  from their delivered bytes. Codex also corrected the causal evidence of code-02.

## 2026-12-07 (round 2 fixes)

### R1 — minor: Delivered review reports rewrite historical verification evidence

- **Disposition:** fixed.
- **Fix:** five reports are back to their delivered blobs:
  - `2026-12-06-code.md`, delivered at `eaa6da8a`;
  - `2026-12-06-code-02.md`, delivered at `cad1047e`;
  - `2026-12-06-code-03.md`, delivered at `ab05443e`;
  - `2026-12-06-code-04.md`, delivered at `1cea3107`;
  - `2026-12-07-code.md`, delivered at `9a94e576`.

  `2026-12-06-prd-resolutions.md`, an append-only file of ours, is back to its `1fc880f0` text.
- **Evidence:** every report of the folder, except the resolutions files, matches the blob of the commit that added it.
  `git rev-parse <commit>:<path>` was compared with `git hash-object <path>` for each one (`2026-12-07-code-03.md` was
  not committed yet).
- **Remaining step:** the closing archive repeats that comparison after `move_docs.py archive`, and restores any report
  the archive rewrote before its commit.
- **Status:** claimed, unverified until a follow-up review.

## 2026-12-07 (verification, round 3)

Review record: [2026-12-07-code-04.md](2026-12-07-code-04.md), range `e8f86356..7754235b`, wrapper status `approved`,
threadId `01a2508c-2f7c-7d63-b494-2ec016baf75d`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Approved: R1 verified resolved; no open findings
or correction-caused regressions found in scope."

- R1: verified resolved.
- No finding open, no open question. The loop ends after three rounds.
