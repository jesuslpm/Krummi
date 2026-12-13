# Harness contrast automation

Objective: apply the E1 lessons to the harness contrast design and automate its procedure (one script and one skill).
Branch: `feat/harness-contrast-pilot`. Delivery: `single-pr`, left unmerged. Test runner:
`python -I -m unittest discover -s scripts/harness`. Tooling change: no PRD, so no coverage gate.

## Specs

The lessons are quoted from `docs/methodology/harness-experiments.md`, entry E1, *Lecciones*; the script and skill
from the proposal the user accepted on 2026-12-13 (L1).

- **S1** — Lesson 1: "La adjudicación manual es demasiado cara para el usuario. Debe hacerla un agente sin acceso a la
  clave, que cite evidencia comprobable, y el usuario debe recibir solo un resumen y una decisión."
- **S2** — Lesson 2: "Un caso por variante no separa el efecto del candidato del ruido. Una decisión de adopción
  necesitará varias ejecuciones por caso."
- **S3** — Lesson 3: "Las comprobaciones mecánicas de cada ejecución deben buscar cualquier fallo del entorno, no un
  único mensaje, y los casos no pueden construirse en `/tmp`."
- **S4** — Lesson 4: "La clave no debe mostrarse nunca al orquestador. La debe escribir un script que no la imprima."
- **S5** — Lesson 5: "Volver a revisar rangos antiguos con el harness actual encuentra defectos que se escaparon,
  aunque no se contraste nada." Assumption: an experiment with no candidate runs only variant A, which is that
  re-review (and the variability measurement of the design's next steps).
- **S6** — Proposal: "`scripts/harness/run_experiment.py`" that joins the pilot's ad hoc scripts (run, rerun and
  package) in one script kept in the repository, and "una skill `harness-contrast`" that puts the whole procedure one
  phrase away.
- **S7** — The design (`docs/methodology/harness-contrast.md`) and the experiment log describe the new procedure, and
  the log records what became of E1's open points (the journal defect, `project_doc_max_bytes`) without rewriting E1
  (RR4; the log is append-only).

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S2, S3, S4, S5, S6 | inline (one unit, no parallel unit: no writer reason) | done | `5580759a`, fixes `9564b487`, `fdb6ab78`, `a0946613`, `5bf54361`, `c162a1e0` (L4-L9) |
| T2 | S1, S6, S7 | inline | done | see L10 |
| T3 | — | inline: checks, RDD review, Codex review | done | `3062eeda`..`057ddb86` (L14-L21) |
| T4 | — | inline: closing report | done | [report](harness-contrast-automation-report.md) |

## Log

- **L1** (2026-12-13, user, verbatim): "sí, aplícalas en esa rama" — answering "¿Aplico esas lecciones al diseño y
  construyo `run_experiment.py` y la skill en esa rama?", after the proposal: one script that joins the pilot's ad hoc
  run, rerun and package scripts; a key the script writes and never prints; adjudication by an agent without the key
  that cites checkable evidence, with only a summary and a decision for the user; per-run checks that look for any
  environment failure and cases never built in `/tmp`; a `harness-contrast` skill. Then the branch's Codex review and
  closing report.
- **L2** (2026-12-13) Estimate 1 h 30 min to 3 h; start confirmed, run started 2026-12-13T10:00:35Z (`date -u`). The
  exploration before the estimate was not timed.
- **L3** (2026-12-13) Defaults taken without asking (listed in the closing report):
  - Work folder `~/.cache/krummi-harness/<experiment>/`; the script refuses a folder under `/tmp` and one with less
    than 20 GiB free, since a review's `target/` builds filled 16 GB in E1.
  - The experiment is described by `docs/methodology/harness-experiments/<experiment>/experiment.json` (frozen harness
    commit, optional candidate patch, bench case IDs, runs per variant).
  - Each review runs from a case built just before it, so a rerun always starts from a fresh case.
  - An environment failure is a failed command (non-zero exit) whose output names one (disk full, out of memory, too
    many open files, killed), or a wrapper result of `error`. Plain text is not enough: Krummi's code and tests name
    `DiskFull` and `ENOSPC` themselves.
  - The adjudicator is a Claude subagent (`sonnet`, General delegation), briefed by the skill, writing
    `adjudication.tsv` in the experiment folder; `reveal` joins it with the key only once every report is adjudicated.
- **L4** (2026-12-13) T1: `scripts/harness/run_experiment.py` (prepare, run, status, package, reveal) with
  `test_run_experiment.py`. RED: the 21 new tests failed to import the missing module; GREEN: 34 harness tests pass
  (`python3 -I -m unittest discover -s scripts/harness`). Mutation check of the new tests: ignoring the exit code,
  printing the variant, allowing `/tmp` or tmpfs, keeping abbreviated hashes, no retry, dropping the kill pattern,
  copying nested `[agents]` tables and revealing an incomplete adjudication each fail a test (the abbreviated-hash and
  nested-table cases were added after the first mutation pass missed them). `E1/experiment.json` describes the pilot;
  a real `build_case` call for P2 with the candidate rebuilt the pilot's exact case commits (`8850f9`). Not run end to
  end with Codex: the first experiment run with the script will be the first real use.
- **L5** (2026-12-13) RDD review of `5580759a` (reliability and resilience, lineage `review-159394289279444e`):
  approved and acknowledged; eight warnings and one suggestion, handled in the next commit:

  | ID | Severity | Finding | Resolution |
  |---|---|---|---|
  | R4-001 | warning | A disk-full message printed by the product under review (a seeded disk-full defect) discards a valid review | Fixed: a disk-full message counts only while the work folder has less than 2 GiB free (`DISK_LOW`) |
  | R4-002 | warning | An interrupted or failing review leaves its `target/` (tens of GB) behind | Fixed: `target/` is removed in a `finally`; an interrupted attempt is removed whole, and `run` sweeps attempt folders with no plan row |
  | R3-001 | warning | Any `R*.md`, such as a README, blocks packaging | Fixed: only `R<digits>.md` counts |
  | R3-002 | warning | No timeout on the wrapper; a missing `pwsh` ends in a traceback | Fixed: a 100 min backstop over the wrapper's own 90 min limit; both cases return an error result |
  | R3-003 | warning | A failed case build aborts the run and leaves orphan folders | Partly fixed: the attempt's folders are removed. Dismissed for the abort: `build_case` is deterministic over git, so a failure (a forbidden term, a diff mismatch) repeats and needs the bench fixed, not a retry |
  | R3-004 | warning | `MAX_ATTEMPTS` counts earlier invocations, so a fixed setup fault can never be retried | Fixed: the limit is per invocation; `prepare` also refuses a missing `auth.json` |
  | R3-005 | warning | A failed `prepare` leaves `codex-home` behind and blocks the next one | Fixed: inputs are checked before writing, and a failure removes `codex-home` |
  | R3-006 | warning | Intermediate commit hashes cited in a report could reveal the variant | Dismissed with evidence: a case has only two commits, base and head (`build_case.py` docstring and `build()`, two `snapshot` calls), and both are blinded |
  | R3-007 | suggestion | `review_case`, `main` and the session scan are untested | Fixed: tests for the wrapper command, `CODEX_HOME`, timeout, `logDir` copy, non-JSON and missing-executable results, the exit code of `main`, and a reviewer session failure |

  A new test found that selecting reviewer sessions by modification time (with one second of slack) could charge one
  attempt's session to the next; sessions are now the ones a review created or changed. 45 harness tests pass;
  mutations of each fix fail a test.
- **L6** (2026-12-13) RDD review of `9564b487` (reliability and resilience, lineage `review-453cf01a7a21f870`):
  approved and acknowledged; four warnings and one suggestion, all fixed in the next commit:

  | ID | Severity | Finding | Resolution |
  |---|---|---|---|
  | R4-001, R3-002 | warning | Free space was read once after the review, so a disk that filled and was freed again by the failed build hid a real failure | Fixed: `FreeSpaceWatch` samples free space every 2 s during the review and keeps the lowest sample; test with a handshake |
  | R4-002, R3-001 | warning | The wrapper timeout killed only `pwsh`, leaving Codex and cargo running into the next attempt | Fixed: the wrapper runs in its own session (`start_new_session`) and `kill_tree` stops the whole group on a timeout or an interrupt; tested with fakes and, on POSIX, with a real grandchild process |
  | R4-003 | suggestion | A timeout dropped the wrapper's partial stderr | Fixed: written to `wrapper.err` |

  The first version of the `kill_tree` test hung the suite under a mutation (the orphaned grandchild held the output
  pipe); it now detaches the grandchild's descriptors and kills it in the cleanup. 48 harness tests pass; mutations of
  each fix fail a test.
- **L7** (2026-12-13) RDD review of `fdb6ab78` (reliability and resilience, lineage `review-744a0f52a70d7be2`):
  **escalated** (cause `unknown_causality`), not approved. R3-001 (severe, corroborated by the refuter): the switch to
  `Popen` dropped the wrapper's exit code from the "no JSON result" message, an unrequested change that loses what the
  plan recorded; fixed in the next commit, with the test asserting the exit code. R4-001 (resilience): downgraded by
  Gentle AI as `unverified_location`; its text was not returned (the capture only names it, and `status` has no
  findings), so it could not be assessed. The lineage asks for manual recovery (`recovery_target_unrepresentable`);
  the fix is reviewed again over `9564b487..` instead.
- **L8** (2026-12-13) RDD review of `9564b487..a0946613` (reliability and resilience, lineage
  `review-8493cd5cfaadb99c`): approved and acknowledged; four warnings and one suggestion, fixed in the next commit:

  | ID | Severity | Finding | Resolution |
  |---|---|---|---|
  | R4-001, R3-001 | warning | After a timeout, draining the pipes (and `kill_tree`'s wait) had no deadline, so a descendant that left the group could hang the run | Fixed: both wait at most `DRAIN_SECONDS` (30 s); test with pipes that never close |
  | R3-002 | warning | A `disk_free` error killed the sampler thread silently | Fixed: a failed sample counts as a full disk; tested |
  | R3-003 | warning | The `kill_tree` test reads `/proc` but was skipped only off POSIX | Fixed: skipped where `/proc` is missing |
  | R3-004 | suggestion | The sampling interval's blind spot was undocumented | Fixed: comment at `DISK_SAMPLE_SECONDS` |
- **L9** (2026-12-13) RDD review of `5bf54361` (reliability and resilience, lineage `review-d8722a68b0538b81`):
  approved and acknowledged. R3-001 (warning): the sampler test did not prove the thread survives a failed sample;
  fixed: only the sampler thread fails, once, and a handshake waits for its next sample. R3-002 (suggestion): the
  deadline on `kill_tree`'s wait was untested; fixed with a process whose `wait` times out. Mutations of both fixes
  fail a test.
- **L10** (2026-12-13) T2: `.claude/skills/harness-contrast/SKILL.md` (rules: never read the work folder or the
  reports before `reveal`; steps from `experiment.json` to the executive summary; the adjudicator's brief), the design
  (`harness-contrast.md`: adjudication by an agent without the key, the user as beneficiary, `run_experiment.py`'s
  commands and run rules, the adjudication file, the files table, next steps) and a dated *Seguimiento* in E1's entry
  (the journal fix, the lessons applied, the rebuild check, `project_doc_max_bytes` dismissed with evidence).
  Passive documentation: no runnable RED; checked by reading back the rendered sections.
- **L11** (2026-12-13) RDD review of the last slice `5bf54361..405bf840` (readability and reliability, lineage
  `review-20989fbe81f123f9`): approved and acknowledged:

  | ID | Severity | Finding | Resolution |
  |---|---|---|---|
  | R2-001 | warning | The skill asked to repeat a run whose report betrays it, but nobody could see it without reading the reports, and no command repeated a valid run | Fixed: the adjudicator lists such reports instead of adjudicating them, and the new `discard` command invalidates their runs through the key, without printing it, and removes the packaged reports, key and adjudication; tested |
  | R2-002 | suggestion | "slots" and "combinaciones", `MAX_ATTEMPTS` and a literal 3 | Fixed: the skill defines a slot as a combination, and both documents name `MAX_ATTEMPTS` (3) |
  | R3-001 | warning | The link to `E1/experiment.json` might be broken | Dismissed with evidence: the file was added by `5580759a` (`git show --stat 5580759a`), outside the reviewed slice |

  Adding `discard` exposed a name clash with the helper that removes an interrupted attempt (a test caught it); the
  helper is now `remove_attempt`, and the function behind the `discard` command is `discard_reports`.
- **L12** (2026-12-13) RDD review of `405bf840..02f361ab` (readability and reliability, lineage
  `review-8fe8ae64df80622d`): approved and acknowledged; all fixed in the next commit:

  | ID | Severity | Finding | Resolution |
  |---|---|---|---|
  | R2-001, R3-001 | warning | `discard` with no reports deleted every packaged report, the key and the adjudication | Fixed: refused; tested |
  | R2-002, R3-002 | warning | Report names were accepted, and ignored, by every command | Fixed: only `discard` takes them, otherwise a usage error (exit 2); tested |
  | R3-003 | warning | `discard` before `package`, or twice, ended in a traceback | Fixed: refused with the missing key named; tested |
  | R3-004 | suggestion | `discard` after `reveal` left stale results | Fixed: refused once `results.md` exists; tested |
  | R2-003 | suggestion | `adjudication.md` was a literal next to the `ADJUDICATION` constant | Fixed: `ADJUDICATION_NOTES` |
  | R2-004 | suggestion | L11 called the command `discard_reports` | Fixed: L11 names the command and its function |
- **L13** (2026-12-13) RDD review of `02f361ab..8bfd42d5` (readability and reliability, lineage
  `review-39fd81d52ca3fa44`): approved and acknowledged. R2-001 (suggestion): a bare `4` in the discard test stands
  for the fixture's slot count; not fixed, since it does not change what the test proves, and a test-only commit would
  open another review round for a readability detail. Every commit of the run has now been through RDD.
- **L14** (2026-12-13) T3 checks on `8bfd42d5`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets
  -- -D warnings` pass; `cargo test --workspace --no-fail-fast`: 1857 pass, 1 fails
  (`ac_a20_ac_b11_tree_handles_and_references_at_compile_time`, the `trybuild` snapshots under `rustc 1.99` that also
  fail on `main`); the branch changes no Rust file.
- **L15** (2026-12-13) Codex review R1 over the whole branch `47d9ca5a..8bfd42d5`
  ([report](../../../docs/reviews/harness-contrast/2026-12-13-code.md),
  [resolutions](../../../docs/reviews/harness-contrast/2026-12-13-code-resolutions.md)): `findings`, R1-R3 major and R4
  minor, all fixed: R1 `3062eeda` (string telemetry), R2 `288858ea` (inputs bound at `prepare`), R3 `f978fc2d`
  (bounded sampler shutdown), R4 `2be9a784` (Spanish CLI messages), wrapping `b44ad5cb`.
- **L16** (2026-12-13) Codex follow-up R2 ([report](../../../docs/reviews/harness-contrast/2026-12-13-code-02.md)):
  R1 and R3 verified closed; R2 (each build reread the editable patch), R4 (`--help` in English) and the new R5 (a late
  sample overwrote the incomplete watch, introduced by the R3 fix) fixed in `639ee54a`.
- **L17** (2026-12-13) Codex follow-up R3 ([report](../../../docs/reviews/harness-contrast/2026-12-13-code-03.md)):
  R2, R4 and R5 verified; new R6 (a failed `prepare` deleted a candidate kept at `<workdir>/candidate.patch`,
  introduced by the R2 fix) fixed in `2db949f5`.
- **L18** (2026-12-13) Codex follow-up R4 ([report](../../../docs/reviews/harness-contrast/2026-12-13-code-04.md)):
  approved, R6 verified; the Codex chain closes after four rounds with R1–R6 resolved.
- **L19** (2026-12-13) RDD last slice `8bfd42d5..0efa5507`, lenses reliability, resilience, readability: approved,
  lineage `review-d9f03a1f78850113`, acknowledged. Findings: R3-001/R4-002 WARNING (a truncated `inputs.json` or a
  missing frozen copy raised a raw exception) fixed in `465eeb5f`; R3-002/R4-001 WARNING (folders prepared before
  `inputs.json` existed have no resume path) — no such folder exists, since `run_experiment.py` never left this
  branch, but the message no longer sends the operator to a `prepare` that refuses, fixed in `465eeb5f`; R3-003 WARNING
  (discard/reveal input guards and the frozen-copy mismatch untested) tests added in `465eeb5f`; R2-001 SUGGESTION (the
  prepared outputs listed twice) one `PREPARED` constant in `465eeb5f`; R2-002 SUGGESTION (build_case help checked by one
  word) `build_case.HELP` compared whole in `465eeb5f`. Checks: 62 harness tests OK.
- **L20** (2026-12-13) RDD `0efa5507..0e0ecda7`, lenses reliability, resilience: approved without findings, lineage
  `review-62438ba58163cd80`, acknowledged. The Codex approval (L18) predates these fixes, so a Codex follow-up covers
  them.
- **L21** (2026-12-13) Codex follow-up R5 ([report](../../../docs/reviews/harness-contrast/2026-12-13-code-05.md)) over
  `0efa5507..057ddb86`: approved, no regressions from the RDD fixes. The Codex chain closes after five rounds.
- **L22** (2026-12-13) Closing report: [harness-contrast-automation-report.md](harness-contrast-automation-report.md);
  41 findings catalogued in `docs/methodology/review-findings.tsv`, every pattern already covered by a rule.
- **L23** (2026-12-13) RDD of the docs tail `0e0ecda7..bc2107c0`, lens readability: approved, lineage
  `review-fe9be65386ae9d4a`, acknowledged. Gentle AI's whole-branch candidate `9f4e04ad..HEAD` stopped with
  `lens_context_budget_exceeded` (no authority created); every code commit was already reviewed in slices. R2-001
  WARNING (the archive rewrote paths in the Codex reports' audit records): reports restored to their text before the
  archive, which adds no broken reference (`move_docs.py check` unchanged). R2-002 WARNING (the report claimed 41 fixed;
  37 are) and R2-003 WARNING (RR13 counted five times instead of four; "dos patrones" for three): report corrected.
