# Repeated review findings → rules — ODD execution document

Objective: turn review findings that repeat across features into written rules that Claude applies when writing
and Codex when reviewing, and keep that loop running at the close of every run. Tooling and methodology only, no
product change (no PRD). Idea taken from the ASDD learning stage of rsc-harness ("repeated finding → rule").
Branch: `feat/review-rules`, on the Linux machine. Delivery: one commit per task on the branch; no merge, no push.
Test runner: `python3 -m unittest discover -s scripts/docs`.
Estimate: 1 h 30 min – 2 h 30 min. Real start: 2026-12-09 09:34:52 +0000.

## Specs

- **S1** — Scope, chosen by the user: "Análisis + paso fijo (Recommended)": "Clasifico ahora los hallazgos
  históricos, saco los patrones repetidos y propongo reglas. Además, añado un paso al cierre de cada ejecución
  que clasifica los hallazgos nuevos y avisa cuando uno se repite. Es el bucle completo."
- **S2** — Where the rules live, chosen by the user: "Doc compartido (Recommended)": "Un fichero propio, p. ej.
  docs/methodology/review-rules.md, enlazado desde CLAUDE.md y AGENTS.md. Lo ven los dos agentes, CLAUDE.md no
  crece y cada regla lleva su evidencia (qué hallazgos la originaron)."
- **S3** — Machine, chosen by the user: "Aquí, en una rama (Recommended)": "Trabajo en una rama local, por
  ejemplo feat/review-rules, sin fusionar ni hacer push."
- **S4** — Sources (from the proposal the user accepted): the Codex findings in `docs/reviews/` with their
  dispositions in `*-resolutions.md`, and the RDD findings recorded in the execution documents (`odd/done/`) and
  vibe-coding reports (`docs/reports/`).

## Defaults taken

- A pattern counts as repeated when it appears in **3 or more distinct features** (taken before the start and
  told to the user).
- The recurring step lives in the `closing-report` skill, because the close is where every finding of the run
  (RDD and Codex) is already recorded.
- The user approves the rules by reviewing the branch; nothing is merged.
- Catalog: `docs/methodology/review-findings.tsv`, one row per finding, with a canonical `pattern` tag; the script
  `scripts/docs/review_patterns.py` counts distinct features per pattern and marks which ones a rule covers.
- Residual patterns (`misc-<area>`) and findings dismissed with evidence stay in the catalog but do not count
  toward a repeated pattern: neither is a mistake a rule can prevent (L6).
- Several patterns share one rule, so the rules stay few enough to read before every change: 80 repeated
  patterns, 19 rules (L7).

## Tasks

| ID | Specs | Route | Status | Commit |
|---|---|---|---|---|
| T1 | S1, S4 | delegated: 4 parallel read-only extraction workers into scratch (writer reason: parallel independent units, ~860 findings), then one normalization worker | done | `bc35e25` |
| T2 | S1 | inline: `review_patterns.py` + tests | done | `bb58e74`, `99050fc` |
| T3 | S1, S2 | inline: `review-rules.md`, links from `CLAUDE.md` and `AGENTS.md` | done | `6f4e3c7` |
| T4 | S1 | inline: recurring step in the `closing-report` skill | done | `a656e7c` |
| T5 | — | close: checks, RDD, Codex review, closing report, archive | done | `551c3e1`–`2a91a71`, report commit |

## Log

- **L1** (2026-12-09) — User request, verbatim: "empieza por el bucle de hallazgos repetidos → reglas". Answers
  recorded in S1–S3. Estimate given: "Entre 1 h 30 min y 2 h 30 min."; start confirmed: "sí, empieza".
- **L2** (2026-12-09) — The phase log starts at the confirmed start: the exploration before it (reading
  rsc-harness and ASDD, counting the sources) was not marked and is not measured.
- **L3** (2026-12-09) — Source sizes: 244 Codex reports with findings (165 code, 79 PRD), 644 finding anchors
  (427 code, 217 PRD), including follow-up reports; 71 execution documents and 20 `docs/reports/` files for RDD.
  Extraction split into four workers (code reviews in two halves by folder, PRD reviews, RDD) with one shared
  brief and a fixed area list, so their pattern tags can be merged.
- **L4** (2026-12-09) — T2 done: `review_patterns.py` with 11 tests, RED (module missing) then GREEN; suite
  `scripts/docs` 36 tests OK (`bb58e74`). T4 done: step 4 in `closing-report`, *Repeated findings* section in
  the template, later steps renumbered and the CLAUDE.md "step 6" reference updated (`a656e7c`).
- **L5** (2026-12-09) — Codex extraction: 264 findings (code A 93, code B 75, PRD 96) out of 644 anchors; the
  rest are follow-up restatements, counted once. Severities `major`/`minor` (Codex's own words, used by the PRD
  worker) mapped to `high`/`low` as the code workers did. 175 distinct tags, mostly single: they need a
  normalization pass into canonical patterns before counting.
- **L6** (2026-12-09) — RDD extraction: 1018 findings from 77 execution documents and reports. Normalization
  (one worker) merged both sources into 1282 rows and 95 tags: 82 specific patterns in 3+ features, 11 residual
  `misc-*` tags (106 rows), 2 below the threshold. One feature rename (RDD `table-projection` → Codex
  `tables-projection`). `misc-correctness` alone reached 23 features, so `report` now skips `misc-*` and
  `dismissed` rows (158 dismissed): test first (RED: listed), then GREEN. With them out, 80 repeated patterns.
- **L7** (2026-12-09) — Rules: 19 (`RR1`–`RR19`), every repeated pattern covered (`report` shows no `—`).
  Writing them exposed a bug: a `- Patterns:` line wrapped onto a second line lost its continuation (20 patterns
  showed `—`). Test first (RED), fixed, GREEN; suite `scripts/docs` 38 tests OK. A draft `RR20` for
  `reviewer-context-gap` was dropped: all its findings were dismissed, so by L6 it has no evidence. Evidence
  lines generated from the catalog by a scratch script (counts without dismissed and residual rows, one Codex
  and one RDD example by severity). Spot check of every example's summary: one misclassified row
  (`fork-safe-lock` "cleanup was tested only through a helper", `duplicated-logic` → `weak-test-assertion`)
  fixed. Summaries of some RDD rows are vague, so a few classifications are approximate; the catalog is meant
  to be corrected as runs add to it.
- **L8** (2026-12-09) — Checks: catalog refs all point to existing files; `move_docs.py check` lists the same 159
  broken links as before the change (pre-existing chicago-crime references), only shifted lines.
- **L9** (2026-12-09) — Checks: `scripts/docs` and `closing-report/scripts` suites OK; `cargo fmt --all --check`
  OK; clippy and `cargo test` not run, no Rust file changed. RDD assessment of `f69a9ee..HEAD`: medium,
  `under_budget`; first blocked by the untracked phase log (no published schema for the selection), so the phase
  log was committed (`551c3e1`). The whole range stopped with `lens_context_budget_exceeded` (lineage
  `review-92fbecfcb3d8395f`, no authority created), so it was reviewed in slices, as in earlier runs:
  - `bc35e25..551c3e1` (rules, links, execution document), lens readability, lineage `review-eb4253749ded3c05`:
    **approved**, acknowledged. R2-001 WARNING the Commit column pointed to L8, which names no commits — fixed;
    R2-002 SUGGESTION the evidence counts do not say which catalog they come from — fixed (snapshot named).
  - `f69a9ee..99050fc` (script, tests, skill step), from a detached checkout of `99050fc`, lenses readability and
    reliability, lineage `review-9213d857976fe63c`: **approved**, acknowledged. Fixed with tests first (4 RED,
    then GREEN, 42 tests): `--feature` with no repeated pattern said the whole catalog had none (R2-001 and
    R3-feature-empty-message); a non-`RR` heading kept the previous rule active (R3-non-rr-heading); a pattern
    named twice showed its rule twice (R3-duplicate-rule-ids); `--threshold` accepted 0 or less
    (R3-threshold-unvalidated). Fixed without tests: docstring said "dismissed with evidence" for the
    `dismissed` disposition (R2-003); test helper renamed `rules_file` (R2-004). Dismissed: step 4 points to a
    catalog and rules that do not exist (R2-002 and R3-missing-catalog-step) — a slicing artifact, both files
    are added in `bc35e25` and `6f4e3c7`, before the branch ends.
  - `bc35e25` alone (the catalog, 262 KB of data) is not reviewed by RDD: it exceeds the budget by itself. It is
    checked by `review_patterns.py check`, the ref check of L8 and the Codex review.
  - `551c3e1..f984a8d` (the fixes above), lenses readability and reliability, lineage `review-ec420ce078c5f9a0`:
    **approved**, acknowledged. R3-threshold-non-integer-untested SUGGESTION no test reached the non-integer
    branch of `--threshold` — fixed with a coverage test (`0`, `-2`, `three`, `2.5`), green on the first run as
    expected: the behavior already existed.
- **L10** (2026-12-09) — Codex round 1 over `f69a9ee..2dda820`
  ([report](../../../docs/reviews/review-rules/2026-12-09-code.md),
  [resolutions](../../../docs/reviews/review-rules/2026-12-09-code-resolutions.md)): `findings`, R1 major (RR16 forced
  tie-breakers a PRD leaves unspecified), R2 minor (feature aliases split a run's findings), R3 minor (a pending
  finding counted twice). All three reproduced and fixed, pending Codex's follow-up: `319a25a` (R2, R3: the catalog's `feature` is the execution
  slug, 24 rows renamed, one row removed, 1281 findings), `7b88209` (R1).
- **L11** (2026-12-09) — RDD of `f984a8d..656cf4d` (coverage test and Codex fixes), lenses readability and
  reliability, lineage `review-8f0edeff46e0accf`: **approved**, acknowledged. R2-001 SUGGESTION L10 said
  "verified" for findings that were only reproduced — fixed (this wording). R3-001 SUGGESTION nothing rejects a
  catalog row that uses a review-folder alias as `feature` — accepted, not changed: telling an alias apart needs
  the execution that owns each review folder, and links do not give it reliably (`tables` is linked from
  `tables-statistics`, a follow-up of another feature); step 4 of `closing-report` names the execution slug.
- **L12** (2026-12-09) — Codex round 2, follow-up over `2dda820..dcdf62c`
  ([report](../../../docs/reviews/review-rules/2026-12-09-code-02.md)): `approved`, R1, R2 and R3 verified resolved.
  The loop ends after two rounds.
- **L13** (2026-12-09) — Close: step 4 of `closing-report` applied to this run: its 15 findings (12 RDD, 3 Codex)
  catalogued under `review-rules` (1296 findings); every repeated pattern of the run already has a rule, so no rule
  is proposed. Closing report: [review-rules-report.md](review-rules-report.md).
- **L14** (2026-12-09) — After the close, `origin/main` brought the `queries-text-json` run (17.3), finished on
  Windows without step 4. User: "sí, haz el merge y cataloga los de 17.3". Merged `origin/main` (`e06c5d76`, no
  conflicts; a merge keeps the commit hashes the Codex reports cite). Catalogued its 132 findings (4 Codex PRD,
  11 Codex code, 117 RDD) in `2ce3885e` (1428 findings); no repeated pattern lacks a rule, so no rule is proposed.
  RDD review of `e06c5d76..2ce3885e` (readability, lineage `review-5a41a08d1d00c939`): approved, one SUGGESTION
  (R2-001: the format 17 compatibility row was tagged `breaking-api-change`), fixed by retagging it
  `persisted-format-incompatible`.
- **L15** (2026-12-09) — Independent review of the branch on Windows, before merging. User: "Corrige los puntos 1, 2, 3
  y 4 en la rama". Both suites pass on Windows (43 and 62 tests); CRLF copies of the catalog and the rules give the
  same result. Fixes: (1) `review_patterns.py` printed cp1252 through a Windows pipe, so the table pasted by step 4
  read `Patr�n`; it now writes stdout and stderr in UTF-8, as `move_docs.py` does (`25dd88d2`, RED on Windows, then
  made portable in `8a464262`: the test opens the streams as cp1252 on every platform). (2) The catalog's
  `severity` says how Codex's `major` and `minor` are recorded (`high`, `low`), which `check` alone did not tell.
  (4) RR8 no longer forbids every panic: input from a caller, a file or the disk returns an error, a broken internal
  invariant may still assert (RR12, which now says only the code's own data reaches that check), and fallible
  allocation applies to the engine's crates, not to tests or benchmarks (`771f3a5f`). (3) The closing report is
  updated with L14 and this entry. RDD of `2ce3885e..771f3a5f` (L14's retag and fixes 1, 2 and 4; assessed `medium`,
  `under_budget`, reviewed as the last slice; lenses readability and reliability), lineage
  `review-037429abe0952e6a`: **approved**, acknowledged. R2-001 WARNING this log did not record the rule rewrites
  and the encoding fix — fixed (this entry); R3-001 SUGGESTION the UTF-8 test failed without the fix only on
  Windows — fixed in `8a464262`. Catalogued with L14's RDD finding: 1431 findings. Codex did not review the range
  after the close (`e06c5d76..16e14b60`).
- **L16** (2026-12-09) — RDD of the last slice, `771f3a5f..2050d0ef` (the cp1252 test and the records of L15;
  assessed `medium`, `under_budget`; lenses readability and reliability), lineage `review-8b3f958d778e0a75`:
  **approved**, acknowledged. R2-001 SUGGESTION the range Codex did not review ended at `HEAD`, which moves after the
  merge — fixed, it names the last reviewed commit. R3-001 SUGGESTION the in-process UTF-8 test no longer went through the script's
  entry point and a real pipe — fixed: the test runs the script with `PYTHONIOENCODING=cp1252`, which fails without
  the fix on every platform (RED against `2ce3885e`'s script, GREEN now), committed as `b1b73789`. RDD of
  `2050d0ef..b1b73789` (reliability), lineage `review-aabe0a7afc5f32d2`: **approved**, acknowledged. R3-001
  SUGGESTION the subprocess had no timeout; R3-002 SUGGESTION `strip()` hid extra output — both fixed in `16e14b60`
  (`timeout=60`, the output compared exactly after turning CRLF into LF). RDD of `b1b73789..16e14b60` (reliability),
  lineage `review-e4119e40dceff52f`: **approved**, no findings, acknowledged. Every commit of the branch has been
  through RDD except the record commits. Catalogued: 1435 findings. Checks on Windows: both suites OK (43 and 62
  tests), `check` and `report` with no pattern lacking a rule, `move_docs.py check` lists the same 157 links broken
  on `main`.
- **L17** (2026-12-09) — User: "Haz lo pendiente." The two items left pending in L15 and L16, both done:
  - Points 5 and 6 of the Windows review. Catalog (`f4bda95e`): `margin`'s unconditional decrement is no
    concurrency defect, retagged as residual; `transfer-pacing`'s stale `kept` during a pass is
    `stale-cache-not-invalidated`; `tables-schema`'s `review-b92e1a87e7a74c7a#2`, two findings with their own IDs,
    is split into `#2` and `#3` (the dismissed one becomes `#4`, with a summary of what was claimed), and
    `review-rules.md` says when findings share a row: when the record calls them the same point, with the higher
    severity (`queries-text-json`'s `review-4aacee3b153f5be8#3` is such a row). Script (`035140cd`): a BOM is
    accepted, a file that is not UTF-8 fails naming the line of its first bad byte, and `report --feature` fails
    for a feature with no findings, so a misspelt slug no longer reads as a run without repeats; step 4 of
    `closing-report` says to skip `report` when a run has no findings. A differential run of the previous script
    against the new one over the real catalog (`check`, `report`, `report --feature`, `--threshold`) printed the
    same output and exit codes.
  - RDD of `16e14b60..035140cd` (readability, reliability), lineage `review-b0b8658ed91c1b0d`: **approved**,
    acknowledged. R2-001 WARNING the report still gave 1435 findings and R2-002 WARNING the log did not record
    points 5 and 6 — fixed in these records; R3-001 WARNING the `margin` row read `misc-correctness` with area
    `concurrency`, and nothing checked it — fixed in `34a4e8f0`: `check` requires `misc-<area>` of the row's own
    area, which found four more mismatched rows (two `linux-runner`, one `tables-statistics`, one
    `queries-text-json` whose area is now `api`); R3-002 SUGGESTION no test of a rules file with a BOM — added in
    `34a4e8f0`. RDD of `035140cd..34a4e8f0` (readability, reliability), lineage `review-7db44149487297bd`:
    **approved**, acknowledged; two SUGGESTIONs that the rules BOM test was unexplained and outside the commit's
    stated scope: it is R3-002 above, and a comment says why it starts at the RR1 heading (`436928a2`).
  - Codex code review of the post-close range `e06c5d76..436928a2`
    ([report](../../../docs/reviews/review-rules/2026-12-09-code-03.md),
    [resolutions](../../../docs/reviews/review-rules/2026-12-09-code-03-resolutions.md)): `findings`, R1 minor (a BOM
    shifted the reported line of a bad byte) reproduced with a test and fixed in `1cfc0f3a`; R2 minor (the closing
    report listed delivered fixes as pending, with stale totals) fixed in these records. Catalogued: 1444 findings.
    Next: RDD of the fix and the records, then Codex's follow-up.
- **L18** (2026-12-09) — RDD of `436928a2..45e75297` (R1's fix and L17's records; readability, reliability),
  lineage `review-ef3f82a5649c361e`: **approved**, acknowledged; SUGGESTION the new BOM test compared
  `err.strip()` — the five new error tests compare the exact stderr in `73c36821`. RDD of `45e75297..73c36821`
  (reliability), lineage `review-93b66731eeb346b0`: **approved**, no findings, acknowledged. Codex follow-up over
  `436928a2..73c36821` ([report](../../../docs/reviews/review-rules/2026-12-09-code-04.md)): `findings`, R1
  verified resolved; R2 still open: the report's *Resumen* still said 1435 findings — fixed (1444) in this entry's
  record commit, with the two RDD reviews above added to the report. Next: Codex's second follow-up.
- **L19** (2026-12-09) — Codex's second follow-up over `73c36821..b9305b08`
  ([report](../../../docs/reviews/review-rules/2026-12-09-code-05.md)): `approved`, R2 verified resolved; the loop
  ends after three rounds. Both RDD chains and the Codex chain of the post-close range are closed; the branch stays
  unmerged and unpushed for the user's review.
- **L20** (2026-12-09) — User, after a question on reviewing with Codex by slices: "Sí, implementa el parámetro
  -Paths". `Invoke-CodexReview.ps1` takes `-Paths` with `-Range`: comma-separated Git pathspecs, each inside the
  repository and matching a change in the range, added to the request as «Revisa solo los cambios en estas rutas,
  con el resto del código como contexto: …»; a follow-up refuses it, its scope being its chain. The `codex-review`
  skill (1.1) says to review the whole range in one pass and to split only when that does not go through, by area of
  the final code with one shared range, never by commits: `queries-text-json`'s six commit slices (L64 of its
  execution document) reviewed early heads and reported defects later commits had already fixed. Commits
  `c7d13170`, `b7b312e4`, `97419d52`, `0bb9db59`, `783216aa`; Pester 24 passed. RDD: five reviews, all approved and
  acknowledged — `review-ae84679027976590` (2 WARNING, 2 SUGGESTION, fixed in `b7b312e4`),
  `review-50cfbe5e5a6e8bdd` (two lenses on one point about the empty-list test's range, fixed in `97419d52`; a
  follow-up `-Paths` "accepted silently" dismissed: PowerShell's parameter binding refuses it, now pinned by a
  test), `review-0dc535bcb55d813e` (the refusal test matched the binder's English text — fixed in `0bb9db59`),
  `review-976d23825f08d598` (the fixture-free test no longer isolated binding — fixtures restored in `783216aa`; a
  mutation that lets a follow-up bind `-Paths` makes the test fail) and `review-346d1f2e8800a81b` (two SUGGESTIONs
  dismissed: `Invoke-Review` sets `FAKE_CODEX_MODE` on every call, `New-TestRepo` creates `docs/reviews/feat`).
  Codex code review of `9ef2ea78..783216aa` ([report](../../../docs/reviews/review-rules/2026-12-09-code-06.md),
  [resolutions](../../../docs/reviews/review-rules/2026-12-09-code-06-resolutions.md)): `findings`, R1 minor (an
  empty `-Paths ''` widened the review to the whole range) and R2 minor (splitting on every comma broke pathspec
  magic) reproduced with tests and fixed in `26816100`; R3 minor (the new messages are English, against the CLI
  language rule) pending for the user, since every other message of the wrapper is English. Catalogued: 1458.
- **L21** (2026-12-09) — RDD of `783216aa..c1084880` (the `-Paths` fixes and their records), readability and
  reliability: approved and acknowledged, `review-7b07c00a86bbff80`, two SUGGESTIONs on one point (readability
  R2-001, reliability R3): the split regex `,(?![^(]*\))` kept a comma whenever a `)` followed later in the same
  element, as in `docs,x)y`, and neither the comment nor a test said so. Fixed in `37e1ae16`: the split skips only a
  comma after an open `:(` (`(?<!:\([^)]*),`), with a test RED before the fix; Pester 24 passed. Its assessment:
  `medium`, `under_budget`, left for the last slice. Codex follow-up over `783216aa..37e1ae16`
  ([report](../../../docs/reviews/review-rules/2026-12-09-code-07.md)): `findings`, R1 and R2 verified resolved, no
  new regressions; R3 still open, Codex holding that translating the three new messages needs no product decision.
  It stays pending for the user. Catalogued: 1459.
- **L22** (2026-12-09) — User, on Codex R3: "Pasa todos los mensajes del wrapper a español". `1591738e` translates
  every message of `Invoke-CodexReview.ps1` (errors, problems, the `approved` and `findings` messages and the
  telemetry fallback); the JSON `status` values stay as they are. The Pester helper reads the wrapper's stdout as
  UTF-8, which the wrapper sets, instead of the console code page. RED: 9 tests failed with the Spanish expectations;
  GREEN: 24 passed. RDD of the last slice `c1084880..1591738e`, readability and reliability:
  approved and acknowledged, `review-df3d7e305c3bbba9`, six informational findings on four points. R2-001 and R3-002:
  the records still called R3 pending, being written after the decision: fixed by these records. R3-001: translating
  the old messages too could break a consumer matching the English text: dismissed, none does (the skill reads
  `status`; a search for the old texts finds only test names and archived records), and the `approved` and
  `findings` messages are now pinned. R2-002 and R3-004: the parenthesis case checked only the message: it now
  checks the error status and that Codex never ran (`1f4916b0`). R3-003: the helper hides the caller's code page:
  dismissed, the wrapper sets UTF-8 output itself (lines 52–54), and the skill now says so. Catalogued: 1463 (R3 of
  `code-06` now `fixed`).
- **L23** (2026-12-09) — Codex follow-up over `37e1ae16..8779fcce`
  ([report](../../../docs/reviews/review-rules/2026-12-09-code-08.md)): `approved`, R3 verified resolved, no
  regressions; chain `code-06` closed. Its JSON `message`, `Ningún hallazgo abierto en el alcance.`, reached the
  caller as valid UTF-8.
- **L24** (2026-12-09) — RDD of the last slice `1591738e..9325d842` (the `1f4916b0` assertions, the SKILL.md line
  on the UTF-8 Spanish result and the records of L22–L23), readability and reliability: approved and acknowledged
  with no findings, `review-cfb190ef0e489cdd`.
