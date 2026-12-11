# Harness contrast: testing reviewer changes on historical cases

> Spanish translation: [`harness-contrast.es.md`](harness-contrast.es.md).

A change to the reviewer harness is adopted only when it has been seen to change what the reviewer does, on
Krummi's own history. This document is the design of the first version, limited to review cases. It was agreed on
2026-12-11 between Claude and ChatGPT and approved by the user; the experiments run under it are recorded in
[`harness-experiments.md`](harness-experiments.md).

The idea comes from Harness² ([arXiv 2610.14224](https://arxiv.org/abs/2610.14224)): the paper proposes harness
edits, runs each candidate on the same task, and keeps only the changes that the behavioral contrast between the
runs supports. Its experiments show that editing a harness without seeing the edits run makes it worse. Krummi
already turns repeated review findings into rules (`review-rules.md`), but by frequency alone: nothing checks that a
rule changes what the reviewer does. This design adds that check.

## Scope of the first version

- Only **review cases**: a historical commit range is reviewed again, and the result is compared with what is known
  about that range.
- One reviewer under test: **Codex**, through the `codex-review` wrapper. Its harness (`AGENTS.md`,
  `.agents/skills/review-code/`, `.codex/config.toml`, `CLAUDE.md`, `review-rules.md`) belongs to Krummi, so an
  adopted change ships.
- RDD is a **source** of historical findings, not a reviewer under test: its lens definitions are managed by
  Gentle AI and rewritten on every upgrade, and the lenses receive only a Go-built context, so Krummi has no durable
  place to change them.
- Out of scope for now: writing cases (an agent writes code from a historical base), automated pruning of rules,
  a judge model, and improving how candidates are proposed (the second level of Harness²).

## Cases

A case is a frozen historical range with a known expected result. Each case is one row of
[`review-bench.tsv`](review-bench.tsv): `case_id`, `kind`, `feature` (the slug the wrapper gets), `finding_ref`,
`base` and `head` (full hashes), `paths` (the wrapper's `-Paths`, empty for the whole range), `expected` (what
the adjudicator looks for, with its location and fix) and `forbid` (regular expressions, separated by ` ; `, that
must not be readable in the case).

| Kind | Meaning | What it measures |
|---|---|---|
| `missed` | A real defect introduced in the range, which Codex did not report and someone found later | Improvement |
| `detected` | A defect Codex reported in the range | Regressions |
| `known-fp` | A claim about the range that was refuted with technical evidence, by any reviewer | False alarms |
| `clean` | A range with no known defect after RDD and Codex | Extra noise; not certified defect-free |

Conditions for a `missed` case: the defect existed in the reviewed range and was **introduced** by it (checked on
the range's diff, not only with `git blame`), and it is within the scope of Codex's review protocol. Conditions
for a `known-fp` case: the refutation is technical, it can be checked on the historical code, and the claim is in
Codex's scope; a claim dismissed for scope, priority or cost does not qualify. Codex has almost no dismissed
findings on commit ranges, so `known-fp` cases come mostly from RDD: what is tested is the claim, not who made it.

Avoid cases that the harness cites: `review-rules.md` names real findings as examples, and a case it cites would
hand the reviewer its answer.

## Isolation

The reviewer may read the historical product and the current harness, never the experimental evidence.
`scripts/harness/build_case.py` builds each case as a new repository with two commits, the range's base and head,
and no other history:

- **Evidence removed** from both commits: `docs/reviews/`, `docs/reports/`, `odd/done/`, `.engram/`, the findings
  catalog and this experiment's own files. The execution document left in `odd/tasks/` is the one of the head
  commit, as the reviewer had it; the archived copy in `odd/done/` holds later findings.
- **Harness overlaid** on both commits from one frozen commit (A), plus the candidate patch (B), so the diff shows
  only the product change. The script checks that the rebuilt diff equals the historical one, outside the harness
  and evidence paths, and fails when a `--forbid` term (wording of the expected finding) is readable in the files or in the head
  commit's message.
- The head commit's message joins the messages of the range's commits, which the reviewer would have seen.
- **Codex's global state** is replaced by a clean `CODEX_HOME` outside `/tmp`: the user's `AGENTS.md` and skills
  and the `[agents]` settings, with no plugins, hooks, MCP servers, memories or model instructions file. Without
  this, Codex's Engram plugin would load the `krummi` memories, which describe the cases. `auth.json` is a link to
  the user's own.

Known deviations from production, the same for A and B: the range is one squashed commit; Codex runs on Linux
while most historical reviews ran on Windows; it runs without the user's global model instructions. Isolation is
by construction, not a filesystem sandbox: Codex can read outside the case folder, but nothing in it points to the
source repository.

## Running

Each case is reviewed with A and with B through the unchanged wrapper
(`Invoke-CodexReview.ps1 -Repo <case> -Range <base>..<head> -Feature <real slug> [-Paths …]`), one run at a time,
in a random order, each from a freshly built repository. Model and effort follow `AGENTS.md`, the same for both
variants; the record keeps the ones actually used. Case folders have random names, so neither the reviewer nor the
adjudicator sees the variant.

## Adjudication

The user adjudicates every report blind: reports are renamed with random IDs and stripped of anything that names
the variant. For each report:

- the expected finding: **detected**, **partial** (recorded, not counted as a detection) or **not detected**; a
  match means the same defect, location and causal mechanism, not just the same file and pattern;
- other valid findings, confirmed false positives, and findings left to adjudicate;
- tokens and wall-clock time.

Another legitimate defect found in a `known-fp` range is not a failure.

## Deciding

The unit of analysis is the case: how many runs found the expected result (0/3 to 3/3). B is adopted, provisionally,
when it shows a clear and repeated improvement on `missed` cases, loses nothing on `detected` cases, adds no
confirmed false positive, its new findings have been adjudicated, and its extra cost is reasonable for the benefit.
Ambiguous results make the experiment **inconclusive**, and A stays. There are no universal thresholds yet: they
need the reviewer's natural variability and the real cost, which the first experiments measure.

Evidence grows with the impact of the change: start small, and add cases and repetitions only when the results are
promising or ambiguous. Cases used to design a candidate are kept apart from the cases that validate it, so the
harness is not tuned to pass its own bench.

## The pilot

The first experiment validates the procedure, not a candidate: three cases (one `missed`, one `detected`, one
`known-fp`), one run per variant, six reviews. It succeeds when the six reviews run in comparable conditions, the
cases are isolated, each variant used its intended instructions, the reports are adjudicated blind, the cost is
measured, and the record is enough to repeat the experiment. No candidate is adopted on six results.

## Files

| File | Holds |
|---|---|
| `docs/methodology/harness-contrast.md` | This design |
| `docs/methodology/harness-contrast.es.md` | Its Spanish translation |
| `docs/methodology/review-bench.tsv` | The cases |
| `docs/methodology/harness-experiments.md` | One entry per experiment: inputs, runs, results, adjudication, decision |
| `docs/methodology/harness-candidates/` | Candidate patches against the frozen harness |
| `scripts/harness/build_case.py` | Builds and checks one isolated case (tests: `python -I -m unittest discover -s scripts/harness`) |
