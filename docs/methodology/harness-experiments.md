# Harness experiments

One entry per experiment run under [`harness-contrast.md`](harness-contrast.md), newest last. Each entry records
its inputs, how it ran, the measured results, the blind adjudication and the decision. Entries are appended; a
later correction is added with its date instead of rewriting what was recorded.

## E1 — Pilot: portability check in Codex's review (2026-12-11)

**Purpose.** Validate the procedure, not the candidate (see *The pilot* in the design). No adoption decision is
taken on its six results.

**Inputs.**

- Harness A: `main` at `47d9ca5afe10a3d4f6f0dd0bb9b7ec5a1c4c4bce`.
- Harness B: A plus [`harness-candidates/2026-12-11-portability.patch`](harness-candidates/2026-12-11-portability.patch),
  one bullet in *What to check* of `.agents/skills/review-code/SKILL.md`.
- Hypothesis: the only platform guidance Codex receives is inside RR3, a rule about tests ("Assume no platform,
  word size, hash variant or interpreter version"); `AGENTS.md` and `review-code` say nothing about platforms or
  encodings. The gap is one of scope and procedure, not emphasis: the rule does not cover production code and
  scripts, and no review step makes Codex look. The candidate moves the check into the procedure and widens it to
  every new read or write of files, pipes or the console, judged against the expected contract.
- Prediction: B reports P1's encoding defect and A does not; B keeps P2; neither reports P3's claim.
- Limit: the candidate was designed from P1, so these runs cannot show that it works; that needs portability cases
  not used to design it.
- Cases: P1 (`missed`), P2 (`detected`), P3 (`known-fp`) of [`review-bench.tsv`](review-bench.tsv). P1 is reviewed
  with `-Paths scripts/docs`, because its range also changes the harness files and the findings catalog; the
  original review covered the whole range.
- Inputs frozen in commit `a93afab1` (the script and the candidate).

**How it ran.**

1. Each case was built twice, for A and for B, with `scripts/harness/build_case.py` and the `forbid` terms of the
   bench, into folders with random names. All six builds reported `diff_matches: true` and no forbidden term.
   A first attempt failed every check, as designed: the diff compared abbreviated blob hashes whose length
   depends on the repository's size (fixed with `--full-index`), and the first `forbid` terms (`cp1252`,
   `code page`) matched legitimate product code, such as `scripts/docs/move_docs.py`, which already wrote UTF-8
   for the same reason.
2. A clean `CODEX_HOME` (design, *Isolation*) under `~/.cache/krummi-harness-pilot/`, since Codex refuses to
   create its helper binaries under `/tmp`. `codex doctor` loaded `gpt-6.1-sol` from the case's `.codex/config.toml`.
3. The six reviews ran one at a time in a random order through the unchanged wrapper, started at
   2026-12-11T09:40:54Z.

**RDD review of the inputs.** `47d9ca5a..8364fb60` (lenses readability and reliability, lineage
`review-e4e6a7d7e508238d`): approved, acknowledged. Eight non-blocking findings on `build_case.py`, all fixed in
the next commit with tests:

| ID | Severity | Finding | Resolution |
|---|---|---|---|
| R2-002, R3-forbid-skips-commit-message | warning | `--forbid` searched the two trees but not the head commit message, which joins the range's messages and which the reviewer reads | The message is checked too. The six pilot cases were checked after the fact: no message contains a `forbid` term |
| R3-strict-utf8-decode | warning | Strict UTF-8 decoding would crash on cp1252 product text or messages | Diffs are compared as bytes; text is decoded with replacement |
| R2-001, R3-exit-code-conflation | warning | A git failure (unknown revision, candidate that does not apply) exited 1, like a failed check, and left a half-built folder | Exit 2, and the output folder is removed |
| R3-untested-diff-mismatch-and-paths | warning | No test of a rebuilt diff that differs, nor of `--paths` | Tests added: a file `export-ignore` drops from the archive, and `--paths` ignores it |
| R2-003 | suggestion | `git()` returned text or a process object depending on a flag | Split into `git` (text) and `git_bytes` |
| R3-changed-split-whitespace | suggestion | `changed` split names on whitespace | `--name-only -z` |

RDD review of the fixes, `8364fb60..97428ab7` (readability and reliability, lineage `review-54c12e0fe293aafa`):
approved, acknowledged, six non-blocking findings, all fixed in the next commit:

| ID | Severity | Finding | Resolution |
|---|---|---|---|
| R2-001, R3-001 | warning | The message check used Python `re` while the files used `git grep -E`: one term, two dialects, and a term valid in one could crash the other | The message is searched with `git grep --no-index` too; an invalid term is a usage error (exit 2) |
| R3-002 | suggestion | An empty range message became the placeholder `head`, which a term could match | The placeholder is used only for the commit; the check reads the real message |
| R2-002 | suggestion | The docstring overstated the cleanup and named only the head commit's message | Docstring corrected |
| R2-003 | suggestion | A test ran an unexplained extra build, and four tests repeated the invocation | One helper with `base`, `head` and `out`; the extra build of the bad-revision test removed |
| R3-003 | suggestion | The `--paths` test proved only that a path outside the spec is ignored | It also shows that a difference inside the spec is still caught |

RDD review of the second fixes, `97428ab7..401940e1` (readability and reliability, lineage
`review-fafb4d0c58d84a65`): approved, acknowledged, four suggestions, fixed in the next commit: the empty-message
test now asserts that its range has no message (R3-001), and comments explain the hit format of the message check
(R2-001), the second output folder of the `--paths` test (R2-002) and the base of the empty-message test (R2-003).

RDD review of that commit, `401940e1..a5354ad3` (readability and reliability, lineage `review-d34c077d48010400`):
approved, acknowledged, one suggestion (R2-001: explain why the test asserts the placeholder message of the built
commit), fixed in the next commit with a comment.

**Results.** Pending: the reviews are running.

**Adjudication.** Pending.

**Decision.** Pending.
