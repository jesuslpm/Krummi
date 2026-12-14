# AC-J9 flaky test code review resolutions

Resolutions of [2026-12-10-code.md](2026-12-10-code.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-10

Artifact versions: reviewed range `94e2ad9c..5502813f`; follow-up commit `be88e841`.

The review approved the range with no findings. Its first *Verification limits* item says the resume guard does
not cover every early committer panic. If "a" was already transferred and the commit panics before publishing
"b", resuming the passes gives no pass a version to take, and the main thread can still wait at
`released.wait()`. It also says the guard's comment should be read within that limitation. That comment claimed
more than the guard does ("so the hook still releases this thread"). Commit `be88e841` rewords it to state the
condition: a pass reaches the hook if there is a version to transfer ("a", or "b" once published). The code is
unchanged. `cargo fmt --all --check` passes and AC-J9 passes.

The second item (`empty.commit()` is not ordered after the transfer failure) describes coverage that the base
already had. This range does not change it, so it is left as it is.

Status: claimed, unverified until a follow-up review.

Review record: [2026-12-10-code.md](2026-12-10-code.md), wrapper status `approved`, `threadId`
`01a25f98-d518-7862-ae5f-5e006589573a`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

## 2026-12-10 (verification)

Follow-up [2026-12-10-code-02.md](2026-12-10-code-02.md) over `5502813f..2594d1ad`: the report's verdict is
"Approved for the requested follow-up scope; no findings remain open." For the comment it says "**Comment
correction verified.**", and for the empty-commit ordering "**Inherited limitation confirmed; unchanged.**". The
wrapper status is `violation`, with `unexpectedChanges: ['refs']`, which is never an approval. The changed ref
was `refs/heads/feat/queries-vectors`. Another session committed `1fb84fa1` on it at 11:03:06 +0000, during the
run, from the worktree copy `krummi-queries-vectors`, which shares refs with this repository. The branch's
reflog shows the commit. Codex made no change besides its report, and nothing was reverted. `threadId`
`01a25f9d-2bd6-7f92-90ee-fd5e907087c4`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`.

## 2026-12-10 (verification, repeated)

The follow-up was repeated over the same range, `5502813f..2594d1ad`, after the fix was merged into `main`
(`679c3f91`). No other session committed during the run. [2026-12-10-code-03.md](2026-12-10-code-03.md): wrapper
status `approved`, verdict "Approved for the requested follow-up scope; no findings remain open." For the comment
it says "**Verified resolved as a wording correction.**", and for the empty-commit ordering "**Disposition
confirmed.**". `threadId` `01a25fc6-f4a0-73b3-b14f-8f630bb8c61b`; telemetry: coordinator `gpt-6.1-sol` / `high`,
reviewer `krummi-review` `gpt-6.1-sol` / `high`.
