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
