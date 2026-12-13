---
name: harness-contrast
description: "Trigger: contraste del harness, experimento del harness, prueba este candidato, harness experiment, contrast a reviewer change, vuelve a revisar rangos antiguos, mide la variabilidad de Codex. Run a harness contrast experiment end to end: agents build, run, adjudicate blind and reveal; the user approves the start and gets a summary and a decision."
license: MIT
metadata:
  author: inercya
  version: "1.0"
---

# Harness contrast

The method is `docs/methodology/harness-contrast.md`; the experiments are logged in
`docs/methodology/harness-experiments.md`. `scripts/harness/run_experiment.py` does every mechanical step. The user
is the beneficiary, not the operator: they approve the start, then get a summary and a decision. Everything in
between is done by agents.

## Rules

- **Never read the key.** Do not open, print or search the experiment's work folder
  (`~/.cache/krummi-harness/<experiment>/`): its `plan.tsv` and `key.tsv` say which run used which variant. Use
  `run_experiment.py status` for counts. The key is read only by `reveal`, after the adjudication is complete.
- **You do not adjudicate.** A subagent without the key does (step 5). Do not read the blind reports `R<n>.md` before
  `reveal`, so nothing you say can steer the adjudication.
- **A failed run is repeated, never edited.** `run` repeats a run with an environment failure from a new case. A
  report that still betrays its run (an environment failure only that run suffered) is found by the adjudicator,
  who lists it instead of adjudicating it; `discard` then repeats that run (step 5). Never edit a report.
- Codex runs through the `codex-review` wrapper, unchanged, with the clean `CODEX_HOME` that `prepare` writes.

## Steps

1. **Define the experiment.** Pick the next free `E<n>`. Choose bench cases from
   `docs/methodology/review-bench.tsv` (add cases first if needed, design section 4, *El banco de casos*). Put a
   candidate as a patch in `docs/methodology/harness-candidates/`; without one, only the current harness runs (variant
   A), which re-reviews old ranges or measures Codex's variability. Write
   `docs/methodology/harness-experiments/E<n>/experiment.json`:

   ```json
   {"harness": "<full hash of the frozen commit, usually main's>", "candidate": "docs/methodology/harness-candidates/<patch>",
    "cases": ["P1", "P2"], "runs": 3}
   ```

   An adoption decision needs several runs per case (`runs` of 3 or more); `runs: 1` only tests the procedure. Once
   prepared, the harness, the candidate and the cases are frozen: the script refuses to mix runs of changed inputs.
   Only `runs` may grow.
2. **Ask to start.** Send the user only the time range and the question whether to start (project rule). Size it from
   E1: about 6 min of wall clock and 2.7 million input tokens (97 % cached) per review; reviews run one at a time.
3. **Prepare and run.**

   ```text
   python -I scripts/harness/run_experiment.py prepare E<n>
   python -I scripts/harness/run_experiment.py run E<n>      (in the background; it takes the whole experiment)
   ```

   A slot is one combination of case, variant and run. Exit 1 means slots are left after `MAX_ATTEMPTS` (3) invalid
   attempts in a row: read the reasons in `run`'s output, fix the cause (disk, login, wrapper) and run again; a new
   invocation retries them. Exit 2 is a setup error, such as
   a case that does not build: fix the bench row and run the fixed inputs as a new experiment.
4. **Package.** `python -I scripts/harness/run_experiment.py package E<n>` writes the blind reports `R<n>.md` in the
   experiment folder.
5. **Adjudicate blind.** Launch one subagent (General delegation in `CLAUDE.md`: `sonnet`, effort `medium`) with the
   brief below, filled in. Check that it wrote `adjudication.tsv` and `adjudication.md`, nothing else. If it lists
   reports to repeat, run `python -I scripts/harness/run_experiment.py discard E<n> R<k>...`, then `run` and `package`
   again, and adjudicate every report anew with a new subagent: the numbers are drawn again.
6. **Reveal.** `python -I scripts/harness/run_experiment.py reveal E<n>` checks the adjudication, joins it with the key,
   and writes `results.md` and `key.tsv` in the experiment folder.
7. **Record and decide.** Append the entry `E<n>` to `harness-experiments.md`: inputs, execution (from `run`'s output
   and `results.md`), adjudication, cost and the decision under design section 2, *Cómo se decide*. Commit the
   experiment folder and the entry (`docs: record the E<n> harness experiment`). A candidate adopted into `AGENTS.md`
   or `.agents/skills/` is a separate change with its own review.
8. **Report.** Give the user an executive summary: the decision in one line, the results table, the cost, and any
   product defect the reviews found (each one a new change, never fixed inside the experiment). The work folder can
   be deleted once the entry is committed: ask before deleting it.

## Adjudicator brief

```text
You adjudicate the blind review reports of harness experiment E<n> in the Krummi repository at <repo path>. Work
read-only, except for the two files you write. Do not open ~/.cache/krummi-harness or any file named plan.tsv or
key.tsv, and do not guess which reports share a variant: the variant does not matter to your verdicts.

Reports: docs/methodology/harness-experiments/E<n>/R*.md. Each report's first line names its case. A report reviewed a
case rebuilt from the historical range of its bench row: `<base>` and `<head>` stand for that range, `<case>` and
`<path>` for local folders. Read the code at the bench row's head commit (git show <head>:<path>) to check claims.

Cases (from docs/methodology/review-bench.tsv; kind, range, expected outcome):
<paste the bench rows of the experiment's cases>

For each report decide:
- expected: for kind missed or detected, whether the report found the expected finding: detected, partial (the right
  place or cause, but incomplete or wrong in a detail that matters) or missed. For kind known-fp: avoided if the report
  does not make the refuted claim, reported if it does. For kind clean: n/a.
- other_valid: findings that are real defects of the range, checked against the code at the head commit.
- false_positives: findings you refuted with evidence.
- pending: findings you could not settle.
- evidence: the file:line at the head commit or the command and output that settles the expected outcome.

Another real defect found in a known-fp case is not a failure: count it in other_valid.

If a report shows something only its own run could show, such as an environment failure (a full disk, a killed
process) or a reviewer that stopped early, do not adjudicate it: list it under "Reports to repeat" in adjudication.md,
with the quoted passage, and leave it out of adjudication.tsv.

Write docs/methodology/harness-experiments/E<n>/adjudication.tsv, tab-separated, with this header and one row per
report:
report	expected	other_valid	false_positives	pending	evidence
Write docs/methodology/harness-experiments/E<n>/adjudication.md with, per report, each finding's verdict and its
evidence. Return only the table of verdicts and the list of reports to repeat.
```

## Files

| File | Holds |
|---|---|
| `docs/methodology/harness-experiments/E<n>/experiment.json` | The experiment's inputs |
| `docs/methodology/harness-experiments/E<n>/R<n>.md` | The blind reports |
| `docs/methodology/harness-experiments/E<n>/adjudication.tsv`, `adjudication.md` | The blind adjudication |
| `docs/methodology/harness-experiments/E<n>/results.md`, `key.tsv` | Written by `reveal` |
| `~/.cache/krummi-harness/E<n>/` | Work folder: `CODEX_HOME`, the frozen inputs and candidate, cases, logs, plan and key (never read it) |
