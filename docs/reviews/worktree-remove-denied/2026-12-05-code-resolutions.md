# Resolutions of the code review of worktree-remove-denied

Report: [2026-12-05-code.md](2026-12-05-code.md).

## 2026-12-05

Artifact versions: fix commit `3856ba9e`.

### R1 — Major: rehearsal discard still reads the removed error property

- *Disposition:* fixed.
- *Fix:* `Remove-Rehearsal.ps1` exits with `$failure.Blocked`, the message `Remove-CopyFolder` now returns, as
  `Remove-Worktree.ps1` already did (commit `3856ba9e`). No other script reads `.InUse`: `grep -rn "\.InUse\b"
  scripts/worktree/` finds nothing.
- *Evidence:* new test `rehearsal discard: a file in use stops it with its name, without closing anything`
  (`scripts/worktree/tests/Test-Worktree.ps1`) holds `README.md` of a rehearsal copy open and discards the rehearsal.
  Before the fix it failed with `PropertyNotFoundStrict` in the output; after it, the script prints the in-use
  message with the file and exits 1, and the next test (`rehearsal discard: no copy, branch, exp/ tag, ...`)
  completes the discard. `Test-Worktree.ps1`: 44 passed, 0 failed. The ordinary step-error branch (`Blocked =
  $null`, then `Stop-Discard`) reads only properties that exist now; no test forces a git failure there.
- *Status:* claimed, unverified until a follow-up review.

Review record: `docs/reviews/worktree-remove-denied/2026-12-05-code.md`, wrapper status `findings`, `threadId`
`01a247fc-e281-7c50-9d87-1b0121acbf68`; coordinator `gpt-6.1-sol` (high), reviewer `krummi-review` `gpt-6.1-sol`
(high).

## 2026-12-05 (verification)

Report: [2026-12-05-code-02.md](2026-12-05-code-02.md), wrapper status `approved`, `threadId`
`01a24802-bd54-7493-8b12-5847aa79ea2b`; coordinator `gpt-6.1-sol` (high), reviewer `krummi-review` `gpt-6.1-sol`
(high).

- R1: «Verified resolved». Verdict: «Approved: R1 verified resolved; no open findings in the follow-up scope.»
