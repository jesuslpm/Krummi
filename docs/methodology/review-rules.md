# Review rules

Rules drawn from review findings that repeated across features. Claude applies them when it writes code or a
PRD; Codex and the RDD reviewers check them when they review. Each rule names the patterns it covers and the
findings it came from, so it can be traced back and dropped when it stops paying off.

The idea comes from the learning stage of ASDD in [rsc-harness](https://github.com/ericrisco/rsc-harness):
"repeated finding → rule". A finding that keeps coming back in review is cheaper to prevent than to fix again.

## Rules

Evidence counts are distinct features and findings in the catalog, without findings dismissed with evidence; the
examples are refs to the findings themselves. The counts are a snapshot of the catalog taken when the rule was
written (RR1–RR19: 2026-12-09, 1281 findings); `review_patterns.py report` gives the current count of each pattern.

### RR1 — A test proves the effect, not that the code ran

- Patterns: `weak-test-assertion`, `test-oracle-too-strict`, `brittle-test-coupling`, `ci-check-not-effective`
- Rule: assert the observable effect (output, persisted data, the error returned) and check the test fails without
  the change. Accept every result the spec allows, derive sizes and positions from the code instead of hardcoding
  them, and make sure a CI step really runs something (no empty filter, no skipped feature).
- Evidence: 40 features, 115 findings. Examples:
  `docs/reviews/tables-statistics-followups/2026-11-20-code.md#R1`;
  `odd/done/journal/journal.md#review-ed0f0e4daf403899#2`.

### RR2 — Every new branch has a test: failure, boundary and concurrency included

- Patterns: `untested-code-path`, `error-path-untested`, `boundary-case-untested`, `concurrency-path-untested`,
  `tests-in-later-slice`, `fix-regresses-adjacent-case`
- Rule: each new or changed branch, guard or option gets a test, and so do its failure paths (damage, out of
  memory, timeout, interrupt), its boundaries (0, 1, max, max + 1) and its concurrent paths. Tests go in the same
  commit as the behavior; a fix re-runs the neighbouring cases.
- Evidence: 50 features, 139 findings. Examples:
  `docs/reviews/trees-node-check-cache/2026-10-30-code.md#R2`;
  `odd/done/pager/fork-safe-lock.md#review-0e52271452c30923#1`.

### RR3 — Tests are deterministic and leave nothing behind

- Patterns: `timing-dependent-test`, `test-state-leak`, `platform-dependent-test`
- Rule: synchronize with handshakes (channels, barriers), never with sleeps, wall-clock time or probability.
  Restore global state (fault hooks, permissions, threads) with a guard that also runs when the test fails. Assume
  no platform, word size, hash variant or interpreter version.
- Evidence: 26 features, 39 findings. Examples:
  `docs/reviews/ci-green/2026-11-27-code.md#R1`;
  `odd/done/transactions/transactions.md#review-8a0f199c928b52a3#1`.

### RR4 — Docs change with the code and claim only what is shown

- Patterns: `stale-doc-after-change`, `doc-claim-unsupported`, `doc-reference-error`, `doc-example-incorrect`,
  `doc-formatting-slip`, `process-log-unclear`
- Rule: in the same commit, update every doc, comment, task table and report that describes what changed. State
  only what the code or a measurement supports; check links, line numbers and IDs; run the example commands. A log
  entry says what happened without needing the conversation.
- Evidence: 38 features, 98 findings. Examples:
  `docs/reviews/trees-multivalue/2026-10-29-prd.md#R2`;
  `odd/done/tooling/github-actions-ci.md#review-ca79ed5edb730044#1`.

### RR5 — Say why, and name what a value means

- Patterns: `undocumented-rationale`, `magic-number-unnamed`
- Rule: a non-obvious value, step or behavior carries a comment saying why. A literal with meaning becomes a named
  constant.
- Evidence: 26 features, 52 findings. Examples:
  `odd/done/trees/trees-multivalue.md#review-65f9aede008e0181#4`.

### RR6 — Names and structure say what the code does

- Patterns: `misleading-name-or-wording`, `anonymous-tuple-or-parameter`, `unclear-code-structure`
- Rule: one meaning per name, and the name matches the behavior (test names included); no shadowing. Use named
  fields instead of tuples or positional indexes, and the plainest construct that does the job.
- Evidence: 28 features, 75 findings. Examples:
  `odd/done/journal/journal-group-commit.md#review-2ef84e644b718821#1`.

### RR7 — One rule lives in one place

- Patterns: `duplicated-logic`, `inconsistent-rule-in-parallel-paths`, `dead-or-unused-code`
- Rule: search before writing a rule, constant or helper, and reuse it. Paths that must agree (comparison,
  classification, failure handling) call the same function. Remove code the change leaves unused.
- Evidence: 21 features, 48 findings. Examples:
  `docs/reviews/tables-collation/2026-11-23-code.md#R1`;
  `odd/done/trees/trees-multivalue.md#review-296029a3f7646019#2`.

### RR8 — Errors are returned with context, never swallowed and never a panic

- Patterns: `error-swallowed-silently`, `panic-on-unexpected-input`, `panic-instead-of-error`,
  `infallible-allocation-abort`, `wrong-error-class-or-message`, `failure-path-not-handled`
- Rule: propagate every error with its context and the right class; never turn it into a default or a success.
  What a caller, a file or the disk provides, extreme or malformed, returns an error, never a panic: no `unwrap`,
  `expect` or `unimplemented!` where such input can reach. A broken internal invariant may still stop with an
  assertion (RR12). In the engine's crates, an allocation sized by input or charged to a memory budget is fallible
  (`try_reserve`); tests and benchmarks are exempt. Every failure (spawn, open, write) has a handling.
- Evidence: 26 features, 63 findings. Examples:
  `docs/reviews/tables-statistics/2026-11-19-code.md#R1`;
  `odd/done/queries/queries-plans-explain.md#review-d1395f41b766f6ba#1`.

### RR9 — Walk the edge values and validate input where the spec says

- Patterns: `boundary-value-mishandled`, `empty-input-mishandled`, `nan-or-infinite-unhandled`,
  `input-validation-gap`, `valid-input-rejected`, `path-or-pattern-edge-case`, `validation-order-differs-from-spec`,
  `operations-in-wrong-order`
- Rule: before finishing, walk empty, zero, one, maximum, off by one, overflow, NaN and infinity, and paths or
  patterns with odd case, brackets or separators. Validate input at the boundary, in the precedence the spec sets,
  and never reject valid input.
- Evidence: 27 features, 52 findings. Examples:
  `docs/reviews/benchmark-krummi-voron/2026-11-12-code.md#R1`;
  `odd/done/trees/trees-keys.md#review-3cec8f5748714163#3`.

### RR10 — Every limit is enforced and every resource is released

- Patterns: `limit-not-enforced`, `unbounded-memory-growth`, `resource-not-released`, `fixed-reservation-too-large`
- Rule: charge memory, rows and reads against the configured budget before using them, on every path. Bound caches
  and buffers in bytes. Release or restore processes, files, reservations and settings on every exit, failures
  included, and size fixed reservations for real machine limits.
- Evidence: 25 features, 53 findings. Examples:
  `docs/reviews/tables-statistics/2026-11-19-code.md#R2`;
  `odd/done/journal/journal.md#review-ed0f0e4daf403899#3`.

### RR11 — A failure leaves the store as it was

- Patterns: `partial-state-after-failure`, `side-effect-before-commit-succeeds`, `durability-ordering-gap`,
  `panic-safety-gap`
- Rule: run side effects (retire, reserve, delete) only after the commit or validation succeeds; order flushes and
  syncs so a crash at any point leaves a valid state; keep cleanup correct under a panic.
- Evidence: 13 features, 23 findings. Examples:
  `docs/reviews/tables-statistics-shared/2026-11-29-code.md#R1`;
  `odd/done/journal/journal.md#review-ed0f0e4daf403899#1`.

### RR12 — Check invariants and damage instead of trusting them

- Patterns: `damage-not-detected`, `unenforced-invariant`, `trust-assumption-unverified`,
  `identity-collision-or-conflation`
- Rule: on-disk data that is inconsistent fails as damage, never as valid data or a panic. An invariant that
  matters is checked in release builds, not only by a debug assertion or a comment, and only input the code itself
  produced can reach that check (RR8); a safety premise (unsafe,
  hashing, external writers) is verified or written down with its proof. Distinct identities are compared in full.
- Evidence: 18 features, 40 findings. Examples:
  `docs/reviews/queries-single-table/2026-11-28-code.md#R1`;
  `odd/done/trees/trees-keys.md#review-3cec8f5748714163#1`.

### RR13 — Shared state is synchronized, bounded in time and kept fresh

- Patterns: `unsynchronized-shared-state`, `hang-or-missing-timeout`, `lock-held-too-long`,
  `stale-cache-not-invalidated`
- Rule: read and publish shared state under the lock or atomic ordering that makes every actor agree. Every wait,
  retry or cancel loop has a deadline or a wake-up that cannot be lost. Hold no lock across I/O when it can be
  avoided. Invalidate cached derived state when its source changes, and only then.
- Evidence: 24 features, 45 findings. Examples:
  `docs/reviews/tables-vector-indexes/2026-11-25-code.md#R1`;
  `odd/done/tables/tables-vector-indexes.md#review-dd7a80cc74645096#1`.

### RR14 — Do work once, when it is needed, with the right structure

- Patterns: `repeated-work-per-row`, `avoidable-allocation-or-copy`, `superlinear-work`, `eager-work-before-need`
- Rule: hoist work that is the same for every row, step or commit; borrow instead of copying on hot paths; avoid
  quadratic or per-lookup linear scans when a better structure exists; build errors and decode values only when
  they are needed.
- Evidence: 19 features, 37 findings. Examples:
  `docs/reviews/integrity-once/2026-11-06-code-02.md#R3`;
  `odd/done/pager/write-optimizations.md#review-6e9928eb4aa5471f#2`.

### RR15 — A measurement is valid before it counts as evidence

- Patterns: `measurement-validity`, `measurement-missing`, `criterion-marked-met-without-evidence`,
  `performance-acceptance-unmet`
- Rule: compare against a matched baseline (same settings, interval and data), take every measurement the
  criterion asks for, and mark a criterion met only with that evidence. A threshold that is not met stays open and
  goes to the closing report.
- Evidence: 20 features, 27 findings. Examples:
  `docs/reviews/commit-copies/2026-11-06-code.md#R1`;
  `odd/done/trees/trees-multivalue.md#review-e827cc5980447c65#3`.

### RR16 — The code does what the spec says

- Patterns: `implementation-differs-from-spec`, `missing-deterministic-order`
- Rule: check defaults, details and order against the PRD before finishing. A PRD states the order of every
  output, ties included, or says explicitly that it is unspecified (as tied query rows are); code and tests follow
  what it says and invent no tie-breaker it does not ask for.
- Evidence: 5 features, 13 findings. Examples:
  `docs/reviews/tables-schema/2026-11-10-prd.md#R4`;
  `odd/done/tables/tables-collation.md#review-5fc999f939b056fe#1`.

### RR17 — The public surface is deliberate

- Patterns: `internal-item-exposed`, `breaking-api-change`, `silently-ignored-option`, `cli-message-wrong`
- Rule: keep items private unless a caller outside needs them; a change of public signature or bound is called out.
  An option that has no effect is an error, not silence. CLI messages are in Spanish and say exactly what
  happened.
- Evidence: 17 features, 26 findings. Examples:
  `docs/reviews/trees-multivalue/2026-10-29-code.md#R1`;
  `odd/done/tooling/codex-review.md#review-f83911e0a6f71a43#1`.

### RR18 — A PRD agrees with itself, with the system and with earlier PRDs

- Patterns: `contradictory-requirements`, `contradicts-inherited-contract`, `cross-document-annotation-gap`,
  `starting-state-inaccurate`
- Rule: check every rule and example against the others and against the contracts inherited from earlier PRDs;
  describe the starting state from the code, not from memory. When a PRD changes an earlier rule, annotate the
  earlier PRD in the same change.
- Evidence: 24 features, 51 findings. Examples:
  `docs/reviews/tables-statistics/2026-11-19-prd.md#R1`;
  `odd/done/tables/tables-json.md#review-1c5b12feaf9b3379#1`.

### RR19 — Every requirement can be built and every criterion can be checked

- Patterns: `underspecified-requirement`, `undefined-edge-behavior`, `unachievable-guarantee`,
  `criterion-unreachable-or-untestable`, `criterion-missing-precondition`, `criterion-contradicts-rule`
- Rule: give each requirement the rule needed to implement it, including degenerate cases (zero reads, empty
  set). Promise only what the mechanism can provide. Each criterion states its preconditions, can be reached and
  observed, and agrees with the rule it checks.
- Evidence: 19 features, 44 findings. Examples:
  `docs/reviews/tables-schema/2026-11-10-prd.md#R1`.

## How this document is kept

### The catalog

[`review-findings.tsv`](review-findings.tsv) holds one row per review finding, Codex and RDD, tab-separated, with
this header:

```text
feature	source	ref	date	severity	area	pattern	disposition	summary
```

- `feature`: the slug of the execution the finding belongs to: the name of its execution document
  (`odd/.../<feature>.md`, or a `docs/reports/` file without its date). A Codex review folder named otherwise takes
  the slug of the execution whose document links it, or whose PRD it reviews (`docs/reviews/tables-row-reads/` →
  `table-row-reads`); a review with no execution keeps its folder name. One feature, one name, so
  `report --feature` sees all its findings.
- `source`: `codex-code`, `codex-prd` or `rdd`.
- `ref`: where the finding is, unique in the catalog. Codex: report path and anchor
  (`docs/reviews/pager-mapping/2026-11-04-code.md#R1`). RDD: execution document path, `#`, the review lineage (or
  the log entry, `L8`, when no lineage was recorded), `#`, the finding's ordinal in that review.
- `date`: `YYYY-MM-DD` of the report or log entry.
- `severity`: as recorded, one of `critical`, `high`, `medium`, `low`, `blocker`, `warning`, `suggestion`,
  `unknown`. Codex's `major` and `minor` are recorded as `high` and `low`; a finding recorded without a severity is
  `unknown`.
- `area`: one of `correctness`, `concurrency`, `durability`, `errors`, `resources`, `performance`, `tests`,
  `spec-conformance`, `prd-clarity`, `docs`, `cli`, `tooling`, `security`, `api`, `other`.
- `pattern`: a kebab-case tag of two to five words naming the general kind of defect, phrased so it fits the same
  mistake in another feature (`unchecked-integer-overflow`, not `pager-length-bug`). Reuse an existing tag when
  one fits; list them with `cut -f7 docs/methodology/review-findings.tsv | sort | uniq -c | sort -rn`.
- `disposition`: from the `*-resolutions.md` file or the log: `fixed`, `dismissed`, `pending`, `accepted`, `other`,
  `unknown`.
- `summary`: one English sentence of at most 160 characters saying what was wrong.

Each finding counts once, where it first appears: a follow-up report adds only the findings that are new in it,
and open product questions are not findings. Findings with their own IDs get a row each, unless the record says
they are the same point (two lenses on one defect, described together): then they share one row, with the higher
severity. A review with no findings adds no rows. A finding that fits no
specific pattern gets the residual tag `misc-<area>` of its own `area` (`misc-correctness`; `check` rejects another); residual tags and findings dismissed
with evidence stay in the catalog but never count toward a repeated pattern.

### From pattern to rule

A pattern found in **three or more distinct features** is repeated. `scripts/docs/review_patterns.py` validates
the catalog and lists the repeated patterns with the rule that covers each one:

```text
python -I scripts/docs/review_patterns.py check
python -I scripts/docs/review_patterns.py report [--feature <feature>] [--threshold N]
```

Each rule has an `RR<n>` heading, never renumbered, and a `- Patterns:` line with the tags it covers in
backticks, which is how the script links patterns to rules. It says what to do, in one or two imperative lines,
and its evidence: the features and some refs it came from. A new rule is proposed at the close of a run (the
`closing-report` skill, step 4) and accepted when the user reviews the branch. A pattern that keeps repeating
after its rule exists is a sign the rule needs rewording, not a second rule.
