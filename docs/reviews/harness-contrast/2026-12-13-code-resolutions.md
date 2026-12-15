# Harness contrast — code review resolutions

Report: [2026-12-13-code.md](2026-12-13-code.md).

## 2026-12-13

Reviewed range: `47d9ca5a..8bfd42d5`, the whole branch `feat/harness-contrast-pilot` (the E1 pilot and the
automation of its procedure). Fix commits: `3062eeda`, `288858ea`, `f978fc2d`, `2be9a784`, and `b44ad5cb` (line wrapping
after the translation).

- Review record: `docs/reviews/harness-contrast/2026-12-13-code.md`, wrapper status `findings`, `threadId`
  `01a26ef3-da2f-76b0-b0c2-b861acecf133`. Telemetry: coordinator `gpt-6.1-sol` / `high`; reviewers `krummi-review`
  `gpt-6.1-sol` / `high` and `krummi-review-critical` `gpt-6-astra` / `xhigh`. The report says these settings are
  requested ones, not independent attestations.

### R1 — Major: unavailable optional telemetry loses a completed review

- Disposition: fixed.
- Fix: `3062eeda`. `reviewer_settings()` reads the model and effort only when the telemetry is a map with a reviewer
  list; the wrapper's string fallback leaves them empty, and the completed review keeps its plan row. Test
  `test_a_review_without_telemetry_is_kept` (RED before the fix: `AttributeError: 'str' object has no attribute
  'get'`).
- Status: claimed, unverified until a follow-up review.

### R2 — Major: resume and packaging silently mix different experiment inputs

- Disposition: fixed.
- Fix: `288858ea`. `prepare` writes `inputs.json` (the harness commit, the candidate's SHA-256 and every case's bench
  fields); `run`, `package`, `discard` and `reveal` refuse with "Las entradas del experimento cambiaron desde
  prepare" when they differ. Only the number of runs may grow. The harness must now be a full 40-hex commit hash, so a
  moving branch name cannot change it either. Skill and design updated. Test
  `test_changed_inputs_stop_a_resume_but_more_runs_do_not` (a changed bench row, harness or candidate each stop both
  `run` and `package`; more runs still run), RED before the fix.
- Status: claimed, unverified until a follow-up review.

### R3 — Major: filesystem sampling can make cancellation wait indefinitely

- Disposition: fixed.
- Fix: `f978fc2d`. The sampler thread takes the last sample itself, and `FreeSpaceWatch.__exit__` joins it for at
  most `WATCH_JOIN_SECONDS` (30 s), with no synchronous sample of its own. A sampler that does not answer marks the
  watch incomplete and counts as a full disk (`lowest = 0`), so a real disk failure is not dropped. Test
  `test_a_stalled_free_space_sample_does_not_block_the_end_of_a_review` holds the sampler's stat call with an event.
- Status: claimed, unverified until a follow-up review.

### R4 — Minor: authored CLI messages violate the Spanish-output contract

- Disposition: fixed.
- Fix: `2be9a784`. Every authored message of `run_experiment.py` and `build_case.py` (errors, progress, status, the
  results table) is in Spanish. Machine values stay as they are: plan and adjudication tokens (`valid`, `detected`,
  `avoided`), column names and the blind-report header. Tests updated to the Spanish messages.
- Status: claimed, unverified until a follow-up review.

Checks before the follow-up: `python3 -I -m unittest discover -s scripts/harness`: 57 tests, OK. No Rust file changed
in the branch (`git diff --name-only 47d9ca5a..HEAD | grep -c '\.rs$'` is 0).

## 2026-12-13 (verification)

Follow-up report: [2026-12-13-code-02.md](2026-12-13-code-02.md), wrapper status `findings`, `threadId`
`01a26f01-7e76-72f0-b8b9-ba457ebb858b`. Telemetry: coordinator `gpt-6.1-sol` / `high`; reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`. The report verifies R1 and R3 as closed; R2 and R4 stay open, and
R5 is new.

## 2026-12-13

Fix commit: `639ee54a` (one commit for the three findings, whose changes share `run_experiment.py` and its tests).

### R2 — Major: candidate checks do not bind the bytes consumed by each build

- Disposition: fixed.
- Fix: `prepare` copies the candidate to the work folder (`candidate.patch`), and `check_inputs` returns the
  experiment pointing at that copy after checking it still matches `inputs.json`; every build in `run` reads the copy,
  never the editable original. Test `test_every_build_uses_the_candidate_frozen_at_prepare` edits the original during
  the reviews and checks both B builds read the frozen bytes from the work folder (RED before the fix).
- Status: claimed, unverified until a follow-up review.

### R5 — Major: a late sample erases the timeout sentinel and validates a failed run

- Disposition: fixed.
- Fix: `FreeSpaceWatch` guards `lowest` and `complete` with a lock, and a sample that returns after the end gave up
  (`complete` false) is dropped; `attempt_once` also classifies with 0 free bytes whenever the watch is incomplete.
  Tests: `test_a_stalled_free_space_sample_does_not_block_the_end_of_a_review` now releases the stalled sample and
  checks it does not restore a value (the first version of this assertion passed for the wrong reason: the fixture's
  `disk_free` mock, back in place after the patch ended, reported 0; the patch now stays active); and
  `test_an_incomplete_free_space_watch_keeps_a_disk_full_failure` (RED before the fix).
- Status: claimed, unverified until a follow-up review.

### R4 — Minor: authored help descriptions remain English

- Disposition: fixed.
- Fix: both scripts pass a Spanish `description` to argparse (the module docstrings stay English, as technical
  documentation). Test `test_the_help_is_in_spanish` runs `--help` on both (RED before the fix).
- Status: claimed, unverified until a follow-up review.

Checks before the follow-up: `python3 -I -m unittest discover -s scripts/harness`: 60 tests, OK.

## 2026-12-13 (verification)

Follow-up report: [2026-12-13-code-03.md](2026-12-13-code-03.md), wrapper status `findings`, `threadId`
`01a26f0d-7e04-7c63-9dfc-02fd672b7df4`. Telemetry: coordinator `gpt-6.1-sol` / `high`; reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`. Verdict quoted: "Changes requested — one major
correction-induced regression remains open." R2, R4 and R5 are "Verified resolved"; R6 is new.

## 2026-12-13

Fix commit: `2db949f5`.

### R6 — Major: failed preparation deletes the original candidate when it occupies the frozen-copy path

- Disposition: fixed.
- Fix: before writing anything, `prepare` refuses with an `ExperimentError` naming the path when the work folder
  already holds `plan.tsv`, `candidate.patch` or `inputs.json` (a file or a link), so the cleanup only ever
  removes files this preparation wrote; the cleanup now also removes `inputs.json`, since a partial one would
  otherwise block the next `prepare`. Tests: `test_prepare_refuses_files_it_did_not_write_and_keeps_them` (the
  candidate at `<workdir>/candidate.patch`, and a leftover plan or inputs file: each refused, kept unchanged, no
  `codex-home`; RED before the fix: `SameFileError` and two missing refusals) and a partial `inputs.json` write
  added to `test_a_failed_prepare_leaves_nothing_behind`. Mutation checks: removing the guard or the
  `inputs.json` cleanup each fails a test.
- Status: claimed, unverified until a follow-up review.

Checks before the follow-up: `python3 -I -m unittest discover -s scripts/harness`: 61 tests, OK.

## 2026-12-13 (verification)

Follow-up report: [2026-12-13-code-04.md](2026-12-13-code-04.md), wrapper status `approved`, `threadId`
`01a26f16-99db-7170-acfc-769c6e68d2d6`. Telemetry: coordinator `gpt-6.1-sol` / `high`; reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`. Verdict quoted: "Approved — R6 verified resolved; no open findings
in the requested scope." The chain closes with R1–R6 verified resolved.

## 2026-12-13

Changes after the approval in report 04, from the last-slice RDD review (lineage `review-d9f03a1f78850113`), not from
a Codex finding: `465eeb5f` makes `check_inputs` refuse a damaged work folder (truncated or non-object `inputs.json`,
missing or altered frozen copy, `inputs.json` missing beside `codex-home`) with an `ExperimentError` instead of a raw
exception, shares one `PREPARED` constant between `prepare`'s guard and its cleanup, and compares `build_case`'s whole
Spanish help. Tests: `test_a_damaged_work_folder_is_refused_with_a_diagnostic`, the discard and reveal commands added
to `test_changed_inputs_stop_a_resume_but_more_runs_do_not`, and `test_the_help_is_in_spanish`. Checks:
`python3 -I -m unittest discover -s scripts/harness`: 62 tests, OK.

## 2026-12-13 (verification)

Follow-up report: [2026-12-13-code-05.md](2026-12-13-code-05.md), wrapper status `approved`, `threadId`
`01a26f1f-7674-7f33-b0c0-12f397d4b8dd`. Telemetry: coordinator `gpt-6.1-sol` / `high`; reviewer `krummi-review`
`gpt-6.1-sol` / `high`. Verdict quoted: "Approved — no open findings or correction-induced regressions in the
requested scope."
