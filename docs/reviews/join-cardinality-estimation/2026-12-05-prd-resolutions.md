# Join cardinality estimation review resolutions

Resolutions of [2026-12-05-prd.md](2026-12-05-prd.md), the review of design document 16
([16-join-cardinality-estimation.md](../../design/tables/16-join-cardinality-estimation.md)). Append-only: each update
is dated and keeps the earlier ones. A claimed fix stays unverified until a follow-up review confirms it.

The document is a technical design proposal, not a PRD; it went through the wrapper's PRD target because the wrapper
has no design-document target.

## 2026-12-05

Artifact version after the fixes (uncommitted working tree, SHA-256 of the bytes; reviewed version `37a7d92c`):

- `docs/design/tables/16-join-cardinality-estimation.md`: `d4f82af8f4f764628ab6d3ed63b583e4daaa43fa853f9050ad185552af09e9fa`

Review record: report `2026-12-05-prd.md`, wrapper status `findings`, threadId
`01a2479b-e7c2-7721-86b9-ee4913c6e655`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
("Sagan") `gpt-6.1-sol` / `high`.

### R1 — blocker: Null handling contradicts the inherited join contract

- Disposition: fixed.
- Evidence: CS7 (`docs/prd/krummi/queries/queries.prd.md:58`) is decided and reads "las claves de un join comparan
  los valores como las claves de N5 de las tablas: dos nulos son iguales entre sí"; N7
  (`docs/prd/krummi/tables/tables.prd.md:50`) lets a unique index hold many rows with nulls. Since CS7 is already
  decided, this is a consistency fix, not a product question (the report's open question 1).
- Fix: new requirement R8 and summary item 4 (join keys follow CS7). Layer 1 holds only for rows whose unique key has
  no null, with a separate term `Z` for null keys (0 for a primary key or `NOT NULL` columns) and the null rows added
  to the bound. Layer 2 adds the term `n_R·n_S`. Layer 3 relies on ST17 counting a null as a value. Layer 4 counts
  nulls as one value in the degree. The semi join counts null rows when the other side has nulls. New test *Layer 1
  with nulls*.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — blocker: The promised upper bound can be zero for a nonempty join

- Disposition: fixed.
- Fix: Layer 4 rewritten around degrees: `D_S = N_S·max(m_S, l_S, n_S) + Δ_S` for whole reads (hard) and with `g_S`
  for samples (soft). `l_S` covers repeated large values, and `Δ_S` (counter now minus counter at build, ST4) covers the
  modifications since the statistics, stale or not. Row bounds `B` are the table's current rows (A5), or an exact
  index range count, never the estimate. Layer 2 estimates large values as distinct (a separate addend), and the exact
  test excludes large values. New Risk *Loose bounds*; the Layer 4 test adds large values, nulls and updates up to the
  stale threshold.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — blocker: Compound-key exactness exceeds the information retained by ST17

- Disposition: fixed.
- Fix: Layer 3 limits exactness to whole reads where every combination is among the frequent combinations of both
  sides, and cites the report's counterexample (1,004.5 against 1,005). The Layer 3 test is limited to at most
  `FREQUENT` combinations. The uniform Layer 2 test now uses fixtures the public builder produces (the same values
  repeated equally, the lists then hold the same values by `stats.rs:229-238`). Tests are split into acceptance tests
  (public interface) and algebraic tests (synthetic statistics, named as such).
- Status: claimed fixed, unverified until a follow-up review.

### R4 — major: Filtered statistics have undefined normalization and can acquire negative mass

- Disposition: fixed.
- Fix: new section *Statistics of a filtered side*. Fractions are conditional on the filter: `f'(v) = f(v)/s_a`,
  `l' = l_in/s_a`, `rest' = h_in/s_a` with `h_in` the buckets' part (no frequent mass subtracted, ST16), `n' = 0` for
  comparison filters, `o'` proportional to the ordinary mass kept; filters on other columns thin `o` only. Empty sides
  give 0 rows, and distinct counts clamp to `[min(1, N'), N']`. New test *Filtered side* with the report's case
  (2,500 rows).
- Status: claimed fixed, unverified until a follow-up review.

### R5 — major: Asymmetric frequent-value terms spend the residual mass twice

- Disposition: fixed.
- Fix: Layer 2 defines `rest*` and `o*`: each value frequent only on one side consumes one ordinary value and its mass
  `g` from the other side, and the last term joins only what is left (0 when `o* ≤ 0`). Recomputed by hand on the
  report's case: `9·0.091² + 2·0.091·0.09 = 0.090909`, `rest* = 0`, 90,909 rows, the actual size. New test *Layer 2,
  mass accounting*. The justification of `g_S` when the list is not full was also corrected (on a sampled table a list
  that is not full does not mean few distinct values).
- Status: claimed fixed, unverified until a follow-up review.

### R6 — major: Propagated non-join frequencies invalidate subsequent hard bounds

- Disposition: fixed.
- Fix: bounds are built only from degrees and row bounds: `bound(X ⋈ T) = min(B(X)·D_T, B(T)·D_X(c), B(X)·B(T))`
  with `D_X(c) = D_R(c)·φ_R(X)`; the inferred statistics of a join result are estimates and never feed a bound. On the
  report's case, `B(R ⋈ S) = 1,000` and the bound is 1,000,000, the actual size. New Risk *Independence through join
  results* and test *Bounds through joins*.
- Status: claimed fixed, unverified until a follow-up review.

### R7 — major: Equivalence-class estimation does not specify the necessary multiway factors

- Disposition: fixed.
- Fix: joining a relation to a set through a class contributes one factor (layer 2 against the class column in the
  set with the smallest distinct count); redundant predicates contribute nothing; a class over `k` relations gives
  `k − 1` factors. The report's case gives 10,000. New test *Equivalence classes*.
- Status: claimed fixed, unverified until a follow-up review.

### R8 — major: Compound joins lack a common grouping rule for different index coverage

- Disposition: fixed.
- Fix: Layer 3 groups predicates in pairs of sides: groups covered on both sides run layer 2 over combinations
  compared as decoded tuples in predicate order in the join's domain, never as stored bytes (`estimate.rs:1349-1365`,
  `statistics.rs:271-280`); groups covered on one side use `1 / max(d_R(g), max_i d_S,i)` (the lower end of the
  unknown side, R2); the rest use layer 2 per predicate; all combine with ST18's backoff.
- Status: claimed fixed, unverified until a follow-up review.

### R9 — major: The stated maintenance operations do not preserve a bottom-k sample

- Disposition: fixed.
- Fix: Layer 5 keeps a fixed threshold: the invariant "every row below `p`" stays exact under inserts, deletes and key
  updates; the size drifts and a rebuild with a new `p` runs when it leaves `[budget/2, 2·budget]` rows. Bottom-k is
  dropped with its reason. The `min(p_R, p_S)` cut stays valid.
- Status: claimed fixed, unverified until a follow-up review.

### R10 — major: Selecting k keys does not bound the sample to k rows

- Disposition: fixed.
- Fix: the budget is of rows and bytes, not keys: `p ≈ budget / (rest·N)` set from the ordinary rows, kept by the
  rebuild, with a byte cap per row; the estimate counts rows per key and sums products in one pass, without
  materializing pairs. The Costs row and experiment 4 now speak of a row budget.
- Status: claimed fixed, unverified until a follow-up review.

### Open product questions of the report

- Question 1 (CS7 and nulls): not a product question; CS7 is decided, see R1.
- Questions 2 to 7: the document's own questions 1 to 6, kept open for the user.
- Question 8 (non-equijoins, outer/semi/anti coverage and memo identity): added to the document as question 7, open.
- The gap sweep's items (zero rows, confidence levels and downgrade rules, explain schema): zero rows are defined in
  *Statistics of a filtered side* and *Several joins*, and requirement 6 for module 17; confidence levels and the
  explain schema are left to 17.9 (requirement 2 for module 17).

## 2026-12-05 (verification)

Follow-up report [2026-12-05-prd-02.md](2026-12-05-prd-02.md), wrapper status `findings`, threadId
`01a247a6-7942-7090-8e28-48dac111f734`. Verdict, quoted: "Not ready for implementation." Per ID: R3, R4, R6, R7 and
R9 "verified resolved"; R1, R2, R5, R8 and R10 "still open, partially corrected"; R11 and R12 new, "regression
introduced by" the R4 correction and the zero-input clarification.

## 2026-12-05 (round 2 fixes)

Artifact version after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/design/tables/16-join-cardinality-estimation.md`: `fbf170873c250552a7378205084bd7c7974393e823f753256d26817cb1e4f5d1`

### R1 — blocker: Nullable uniqueness still treats an estimated zero as a hard guarantee

- Disposition: fixed.
- Fix: Layer 1's exact bound `B(R')` applies only when the key cannot hold nulls (primary key or `NOT NULL`
  columns). For a nullable key the shortcut serves only the estimate, and the bound is layer 4's general one, whose
  degree counts nulls and `|Δ|`. The report's case gives `min(2·(1 + 100), 100·2, 2·100) = 200`, the actual size. New
  test *Nullable unique key, stale statistics*.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — blocker: Future shared statistics invalidate the new modification-adjusted bound

- Disposition: fixed.
- Fix: the degree uses `|Δ_S|`, the modifications between the reader's snapshot and the statistics' snapshot in
  either order, citing EC1 of `tables-statistics-shared.prd.md`; the counter never decreases (ST4), and each
  modification changes any value's rows by at most one in either direction. The report's case gives
  `D_S = 100·0.01 + 99 = 100` and a bound of 10,000, the actual size. New test *Shared statistics newer than the
  reader*.
- Status: claimed fixed, unverified until a follow-up review.

### R5 — major: Asymmetric matches still allocate the same residual mass repeatedly

- Disposition: fixed.
- Fix: only `k_R = min(|A_R|, o_S)` values of `A_R`, the largest first, consume an ordinary value of `S`; the rest
  match nothing. With `g_S ≤ u_S`, the consumed mass `k_R·g_S` never exceeds `rest_S`. The report's case gives 16,380
  rows (actual 8,100, bound 91,000), an overestimate by containment with each ordinary value used once. New test
  *One-sided frequent values*.
- Status: claimed fixed, unverified until a follow-up review.

### R8 — major: Paired compound groups still lack a total selection order

- Disposition: fixed.
- Fix: among overlapping candidate groups of the same size, from either side, every choice is evaluated and the one
  giving the most rows is kept (R2), so the result is unique without relying on index names. The report's case gives
  56.23 rows. New test *Tied groups*.
- Status: claimed fixed, unverified until a follow-up review.

### R10 — major: Rebuilding a key-threshold sample cannot guarantee its row budget

- Disposition: fixed.
- Fix: the budget is an expected size, rebuilt toward when it drifts; the hard cap `H` guarantees only what the
  estimator uses: a sample above `H` is not used (fallback to layers 1 to 4) and a rebuild is queued, choosing the
  largest `p` whose selection fits (`p = 0` always does). Keys above a per-key limit are kept as counts. The Costs row
  states the storage between a write over `H` and its rebuild.
- Status: claimed fixed, unverified until a follow-up review.

### R11 — major: The new filtered-distinct formula divides by zero on all-frequent columns

- Disposition: fixed.
- Fix: when `o = 0` or `rest = 0`, `o' = 0` and the thinning formula is not evaluated; the join-result statistics reuse
  the same rule. New test *No ordinary values*.
- Status: claimed fixed, unverified until a follow-up review.

### R12 — major: The new empty-input rule contradicts preserved outer and anti joins

- Disposition: fixed.
- Fix: empty inputs and zero selectivity zero only the inner matches `I`; each join kind's rules then apply, so `LEFT`
  and anti joins of a nonempty `R'` keep `N_R'` rows. *Empty sides*, the test of the same name and requirement 6 for
  module 17 now say so.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-05 (verification, round 3)

Follow-up report [2026-12-05-prd-03.md](2026-12-05-prd-03.md), wrapper status `findings`, threadId
`01a247ad-f523-7dd2-8258-57c5f8a0df6e`. Open per the report: R5, R8 and R10, each "still open, partially corrected";
the other findings are listed under "Verified resolved findings".

## 2026-12-05 (round 3 fixes)

Artifact version after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/design/tables/16-join-cardinality-estimation.md`: `a14c29aa78eebd682ee298781e3727f1e04fa35d1bcc956c1f920d41138215cd`

### R5 — major: Asymmetric allocation requires selecting a fractional number of values

- Disposition: fixed.
- Fix: `k_R = min(|A_R|, o_S)` is real; the values of `A_R` by decreasing fraction (ties in value order) get weights
  `w_i = min(max(k_R − (i − 1), 0), 1)`, so the first `⌊k_R⌋` count whole and the next by the fractional part;
  `rest*` and `o*` subtract `k_R` and stay non-negative. The report's case gives 1.5 rows. New test *Fractional
  allocation*.
- Status: claimed fixed, unverified until a follow-up review.

### R8 — major: Exhaustive tie selection bypasses the bounded planning-work contract

- Disposition: fixed.
- Fix: the exhaustive maximum is removed. Groups are chosen greedily by a total order independent of index names:
  more predicates, then larger own selectivity (R2), then the predicate set that comes first in the query's order;
  equal predicate sets are one candidate with the same statistics (ST17). Each step scans the candidates once, at most
  one step per predicate, bounded by IX1. The document states that the greedy order can miss the choice with the most
  rows (the second review's case now gives 31.62, not 56.23). Costs row 3 and new tests *Tied groups* and *Many tied
  groups* updated.
- Status: claimed fixed, unverified until a follow-up review.

### R10 — major: Promoted key counts escape the sample resource budget

- Disposition: fixed.
- Fix: the budget and the cap `H` count entries, a sample row and a count record one entry each, each within a byte
  cap; a rebuild chooses the largest `p` whose selection fits in `H` entries. The report's 10,000-key case now lowers
  `p` to about 400 count records instead of `p = 1`. Costs row 5 counts entries.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-05 (verification, round 4)

Follow-up report [2026-12-05-prd-04.md](2026-12-05-prd-04.md), wrapper status `findings`, threadId
`01a247b4-5927-7291-8fb8-6738e8805523`. Open per the report: R8, "still open, partially corrected; regression in the
new candidate-deduplication rule"; the other findings are listed under "Verified resolved findings".

## 2026-12-05 (round 4 fixes)

Artifact version after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/design/tables/16-join-cardinality-estimation.md`: `0241a0e9065f6b79765273f4d33025866df8ca6f2c9b8041b88f46543fee43ee`

### R8 — major: Equivalent predicate groups can retain different frequent summaries

- Disposition: fixed.
- Evidence: confirmed; ST16 orders tied combinations in each index's order, and `stats.rs:205-238` keeps ten, so two
  indexes over the same columns can keep different tenth combinations.
- Fix: the false premise ("the same prefix statistics") is removed. A side's summary for a group is the union of the
  frequent combinations of all its indexes covering it, decoded into predicate order; fractions from one sample agree,
  so the union is consistent; `rest`, `o` and `g` are recomputed from the union (`g` bounded by the last fraction of
  each full list). Bounded by IX1, no choice involved. The report's case gives 90,211 rows, the actual size. New test
  *Indexes over the same columns*.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-05 (verification, round 5)

Follow-up report [2026-12-05-prd-05.md](2026-12-05-prd-05.md), wrapper status `findings`, threadId
`01a247b8-0884-7cc1-ae1f-3b465048d3ef`. Open per the report: R8, "still open, partially corrected"; "R1–R7 and
R9–R12: retain their previously verified resolved status."

## 2026-12-05 (round 5 fixes)

Artifact version after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/design/tables/16-join-cardinality-estimation.md`: `ab0aa7e3f7901e3ba397436d395ff10a86f3aee92a65b96b2ce229e7fd37cec8`

### R8 — major: Equivalent indexes can expose different samples, making their union undefined

- Disposition: fixed.
- Evidence: confirmed; EC2 (`tables-statistics-shared.prd.md:35`) keeps an existing prefix summary at an equal
  counter while a new index gets one from a newer sample, so an equal counter does not prove the same sample.
- Fix: the claim that duplicates always agree is removed. The union applies only when the summaries are compatible
  (same distinct count, equal fractions for every shared combination, union fractions summing to at most 1);
  otherwise one summary is used, chosen by a total order independent of index listing order: largest frequent mass,
  newest origin counter, most rows read, smaller distinct count, then the decoded list of combinations and fractions.
  The fourth review's case stays exact (90,211); the fifth review's A/B case uses one summary, never a mix past 1. New
  test *Summaries from different samples* (algebraic and acceptance).
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-05 (verification, round 6)

Follow-up report [2026-12-05-prd-06.md](2026-12-05-prd-06.md), wrapper status `approved`, threadId
`01a247bc-2aaf-7111-b131-000302332c0c`. Open findings, quoted: "**None.**" Verdict, quoted: "Ready within the
requested follow-up scope; all findings are verified resolved." The seven product questions of the design stay open
for the user.
