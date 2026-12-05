# 16 - Join cardinality estimation

Technical design, document 16 of the [tables design set](README.md). Written 2026-12-05 from a discussion with the
user, held between 2026-11-29 and 2026-12-05, in their words:

- "Una cuestión que me ronda la cabeza son las estimaciones de cardinalidad en los JOINS"
- "Alguien ha propuesto alguna vez estatísticas cruzadas entre tablas específicas para los joins?"
- "Háblame del correlated sampling"
- "Escribe un documento de diseño con estas ideas de estimaciones de cardinalidad para joins"

Status: proposal. Nothing here is implemented, built or measured, and no PRD takes it yet. Joins are module 17's
stage 17.9, which has no design ([queries.prd.md](../../prd/krummi/queries/queries.prd.md), 17.9); this document
fixes how 17.9 estimates the rows of a join, not how it enumerates join orders, which document 11 leaves to that PRD.
The product questions at the end stay open until 17.9 is planned.

Evidence labels, as in documents 13 to 15: **[K]** Krummi's own documents and code; **[I]** inference or estimate;
**[L]** from knowledge, not fetched. No external source was fetched for this document: every **[L]** claim must be
checked against its primary source before a PRD relies on it.

## Summary

1. **The error that matters is the join's.** A single-table estimate that is off by 2× costs a little; the same
   error multiplied through four joins can turn a hash join into a nested loop over millions of rows. Leis et al.
   showed that cardinality errors, not the cost model, decide plan quality, and that they grow exponentially with the
   number of joins [L].
2. **No new statistics for the first version.** Krummi already keeps, per column, the null fraction, 10 frequent
   values, a 100-bucket equi-depth histogram and a Duj1 distinct estimate, and, per index prefix, the distinct and
   frequent combinations (PRD 7.3, ST1, ST17) [K]. That is enough for a PostgreSQL-style estimator: the first stage
   changes no format.
3. **Five layers, in order of cost.** (1) A join whose side covers a unique key is estimated almost exactly.
   (2) A general equijoin matches the frequent values of both sides and uses the distinct counts for the rest.
   (3) A join on several columns uses index prefix statistics where both sides have them, and ST18's backoff
   otherwise. (4) Every estimate carries an upper bound built from degrees (the most rows sharing one key value), and
   the planner uses it to avoid plans that collapse when the estimate is too low. (5) Later, and only if measurements
   ask for it, correlated sampling captures the correlation between filters and join keys that the first four layers
   assume away.
4. **Join keys follow CS7: two nulls are equal.** Every layer counts null keys as one more value, as the queries PRD
   fixes for join keys [K].
5. **Overestimate rather than underestimate.** The user chose overestimation for single-table estimates (PRD 7.3:
   «prefiero sobrestimación») [K]. The same bias applies here, where it matters more: an underestimate picks nested
   loops and small hash builds that explode; an overestimate picks a hash join that is merely slower than ideal.
6. **One estimate per set of tables.** The rows of a set of joined tables are estimated once and reused by every join
   order that builds that set, so the order enumerator compares orders by cost, not by artefacts of the estimator.
7. **Cross-table statistics are considered and dropped for now.** DB2's statistical views and SQL Server's statistics
   on views do exist [L]; they cost maintenance on both tables and need someone to choose the pairs. Correlated
   sampling gives most of their benefit with statistics that stay per table.

## Starting state

| Source | What it fixes | Effect here |
|---|---|---|
| PRD 7.3, ST1 [K] | Per non-vector column: null fraction, large-value fraction, frequent values, histogram; tables up to 30,000 rows read whole, larger ones sampled | The inputs of layers 1 to 4 |
| `crates/krummi/src/table/stats.rs:17-25` [K] | `WHOLE = 30_000`, `FREQUENT = 10`, `BUCKETS = 100` (equi-depth), histogram bounds shortened to 64 bytes | Only 10 frequent values per column: the main source of error for skewed joins (*Risks*) |
| `crates/krummi/src/table/stats.rs:220-247` [K] | Distinct values by Duj1 (Haas and Stokes), clamped to [seen, rows]; frequent values by count, ties in value order, a value seen once frequent only on a whole read; the histogram holds only the values that are not frequent | The distinct counts the join formula divides by; on a whole read the frequent list holds the most frequent values exactly |
| `crates/krummi/src/table/estimate.rs:651-699` [K] | `fraction`: a frequent value's fraction, else `(1 − nulls − large − Σfrequent) / max(distinct − |frequent|, 1)`; ranges from large values, frequent values and buckets | Layer 2 reuses the equality branch for the fraction of a value that is not frequent |
| PRD 7.3, ST2, ST3, ST5 [K] | Estimates never guess: missing statistics sample synchronously, stale ones are used and refreshed in the background | A join estimate never guesses either; it inherits staleness from its inputs |
| PRD 7.3, ST4 [K] | The modification counter adds one per row inserted, changed or deleted | Layer 4 bounds the degrees gained since the statistics were built |
| PRD 7.3, ST16, ST17, ST18 [K] | The histogram excludes frequent values; per index prefix, distinct and frequent combinations, a null counting as a value; equalities on several columns combine as `f₁·f₂^(1/4)·f₃^(1/16)·f₄^(1/64)`, with at most 1 row when a whole unique key is given | Layer 3 reuses the prefixes and the backoff; layer 1 reuses the unique-key rule |
| PRD 7.3, user's choice [K] | «prefiero sobrestimación» | Requirement R2 |
| Queries PRD, CS7 (`queries.prd.md:58`) [K] | "las claves de un join comparan los valores como las claves de N5 de las tablas: dos nulos son iguales entre sí, `-0` es `+0`, dos NaN son iguales y el texto `ci` o `ci_ai` se compara por su forma plegada" | Null keys match null keys in every layer; the join's comparison domain |
| Tables PRD, N7, B5, A5 [K] | In a unique index two rows with a null in its columns do not collide; a key over 2,048 bytes is rejected; a table's row count is known at once | Layer 1 holds only for rows whose unique key has no null; a large value is never part of a key; layer 4's row bounds are exact |
| Document 4, step 3 and annotation of 2026-11-19 (`04-query-tree-and-planner.md:163`, `:287`) [K] | Estimate sources, independence replaced by backoff, no default estimates | Layers 2 and 3 follow the same policy |
| Document 11, §2.5 and P4 (`11-query-contract-reconciliation.md:463`, `:484-501`, `:138`) [K] | A budget of 65,536 estimate operations per planning; "Joins and grouping (later) will need a real enumeration budget; their PRD fixes it"; plans re-plan when an estimate leaves the 4× band | Join estimates count against the budget; the 4× band applies to join estimates too |
| Document 8 (`08-execution-plans.md:117-120`) [K] | `HashJoin`, `NestedLoopJoin` (inner side a scan whose ranges refer to outer columns), `MergeJoin`, `TableSpool`, `IndexSpool` reserved | The operators whose costs the estimate feeds |
| Document 15 [K] | Estimate feedback by sampling directives, after module 17 | A later correction path for join estimates that stay wrong |
| `crates/krummi/src/query/plan.rs:1169-1230` [K] | `estimate_rows`: equality prefixes estimated and summed; a range on the next key column multiplies by its fraction | The single-table estimates that become a join's inputs |
| PRD 7 (tables), PRD 17 (queries) [K] | Foreign keys are out of scope | Layer 1 cannot rely on declared foreign keys; it relies on unique keys (question 5) |

## The problem

A join estimate answers "how many rows does `R ⋈ S` produce" from statistics of `R` and `S` taken separately. The
statistics say nothing about which values of `R.a` exist in `S.b`, nor whether the rows that pass a filter on `S`
have the same key distribution as the whole of `S`. Every estimator fills those gaps with assumptions [I]:

- **Uniformity**: values that are not frequent appear equally often.
- **Containment**: the values of the side with fewer distinct values all appear in the other side.
- **Independence**: a filter on one column does not change the distribution of another column, in particular of the
  join key.

Each assumption fails on real data in a known way. Containment fails for joins between unrelated columns (it
overestimates, which is harmless here). Uniformity fails under skew: a few values beyond the 10 frequent ones hold
much of the table (it underestimates). Independence fails for correlated filters: "customers in Spain" do not order
like the average customer (either way).

In a plan of several joins each join's output is the next join's input, so the q-errors (the factor
`max(estimate/actual, actual/estimate)`) multiply [I]. The design therefore aims for estimates that are good on the
common cases, that lean towards overestimation, and that come with a bound the planner can use when they are wrong.

## What others do

| System | What it does | Lesson |
|---|---|---|
| PostgreSQL, `eqjoinsel` [L] | Matches the most common values of both sides and sums the products of matched frequencies; the remaining rows use `1 / max(nd₁, nd₂)`; corrects distinct counts after filters (`estimate_num_groups` uses Dell'Era's formula); computes a join relation's size once per set of relations | Layer 2 and the per-set estimate come from here |
| SQL Server, cardinality estimator 2014 and later [L] | Aligns the histograms of both sides step by step; its default assumption changed from "simple containment" to "base containment" (assume the join keys are related on the base tables, and filters are independent of them) | Histograms help join estimates only through containment between ranges; joins of filtered tables need the independence assumption anyway |
| SQL Server statistics on indexed views; Bruno and Chaudhuri, SITs, SIGMOD 2002 [L] | Statistics over the result of a query expression (a join), used when the optimizer matches the expression | Cross-table statistics work but need matching and maintenance (*Considered and dropped*) |
| DB2, statistical views [L] | The user defines a view over a join and runs `RUNSTATS` on it; the optimizer uses its statistics when a query matches | The user chooses the pairs; the engine does not guess them |
| Oracle, dynamic sampling and SQL plan directives [L] | Samples at plan time when estimates are doubtful, and remembers misestimates to sample next time | The same idea as document 15's sampling directives |
| DuckDB [L] | Orders joins by cardinality estimates from distinct counts, with few statistics (Ebergen's thesis on join ordering with almost no statistics) | A distinct-count estimator with sensible defaults is enough to get most join orders right |
| Leis et al., "How Good Are Query Optimizers, Really?", VLDB 2015 [L] | On the Join Order Benchmark (IMDB), estimates were often off by orders of magnitude; underestimates caused the worst plans; nested loops without an index were the main disaster | Requirements R2 and R6 |
| Cai, Balazinska and Suciu, "Pessimistic Cardinality Estimation", SIGMOD 2019; SafeBound, SIGMOD 2023 [L] | Compute guaranteed upper bounds from degree statistics (how many rows share a value) and propagate them through joins | Layer 4: the largest frequency is a degree statistic Krummi already has |
| Acharya et al., "Join Synopses for Approximate Query Answering", SIGMOD 1999 [L] | Precomputed samples of the results of foreign-key joins | Needs declared foreign keys, which Krummi does not have |
| Vengerov et al., "Join Size Estimation Subject to Filter Conditions", VLDB 2015 [L] | Correlated sampling: each table keeps the rows whose join key hashes below a threshold; joining the samples estimates the join, filters included | Layer 5 |
| Alon, Gibbons, Matias and Szegedy, "Tracking Join and Self-Join Sizes in Limited Storage", PODS 1999 [L] | Sketches per table that combine to estimate the join size | No support for filters; maintained over every row, not over a sample (*Considered and dropped*) |
| Leis et al., index-based join sampling, CIDR 2017 [L] | Samples the join at plan time by probing indexes | A plan-time cost; kept as an option for later (*Considered and dropped*) |
| Learned estimators, for example NeuroCard (Yang et al., VLDB 2021) [L] | A model trained over the join of all tables | Training cost, nondeterminism, a dependency; out |

## Requirements

- **R1. No regression on single tables.** The filters of each side are estimated exactly as today (ST2, ST18,
  `estimate_rows`); the join estimate starts from those rows.
- **R2. Lean towards overestimation.** Where an assumption must be made, choose the one that gives more rows, as the
  user chose for single tables.
- **R3. Never guess.** A join estimate is built only from statistics; missing statistics sample as ST3 says. There is
  no default join selectivity.
- **R4. Cheap enough for the planning budget.** One join estimate costs a bounded number of operations (layers 1 to 4:
  O(|F_R| + |F_S|) comparisons, at most 20 with `FREQUENT = 10`), and counts against document 11's budget.
- **R5. Deterministic and order-independent.** The same statistics and values give the same estimate, and a set of
  tables gets one estimate whatever order builds it.
- **R6. An estimate comes with an upper bound and a confidence.** The planner uses the bound to avoid fragile plans,
  and explain shows both.
- **R7. No format change in the first stage.** Layers 1 to 4 use the statistics of format 13 (ST13) as they are.
- **R8. The join's semantics.** Keys compare as CS7 says: nulls equal nulls, `-0` equals `+0`, NaN equals NaN, `ci`
  and `ci_ai` text by its folded form.

## Notation

For a table `R` with a join column `a`, statistics built from `N_R` rows (ST1's origin rows):

- `n_R` its null fraction; under CS7 the null rows of the two sides match each other.
- `l_R` its large-value fraction (ST1): values over 2,048 bytes, counted but not kept.
- `d_R` its distinct values that are not null; `F_R` its frequent values, each `v` with its fraction `f_R(v)`;
  `m_R` the largest of them, 0 when `F_R` is empty.
- `rest_R = 1 − n_R − l_R − Σ f_R(v)`: the fraction of rows holding an ordinary value (neither null, large nor
  frequent). The histogram describes exactly this mass (ST16).
- `o_R = d_R − |F_R|`: the number of ordinary values, possibly 0.
- `u_R = rest_R / max(o_R, 1)`: the fraction of one ordinary value. This is the equality branch of `fraction`
  (`estimate.rs:651-699`), and the implementation reuses it.

`R'` is `R` after its own filters, with `N_R'` rows from today's estimate. The estimate of `R' ⋈ S'` is built from the
statistics of `R'` and `S'` (*Statistics of a filtered side*), whose fractions are fractions of `N_R'` and `N_S'`.

## Statistics of a filtered side

Layers 2 and 3 read the statistics of the filtered side. All its fractions are conditional on the filter, so that they
sum to 1 over `R'`:

- **A filter on the join column** (an equality, a range, an `IN`) keeps the fraction `s_a` that ST2 estimates, which
  counts the large values, the frequent values and the histogram's buckets inside it (`fraction`). Split it into
  `l_in` (large), `F_in` (frequent values inside) and `h_in` (the buckets' part). Then:
  - `n' = 0`, since a comparison with a null is not true and the filter rejects it (CS7); a filter `is null` alone
    gives `n' = 1` and nothing else.
  - `f'(v) = f(v) / s_a` for each `v` in `F_in`; the frequent values outside the filter leave the list.
  - `l' = l_in / s_a` and `rest' = h_in / s_a`. No frequent mass is subtracted from the histogram's part, because the
    histogram never held it (ST16).
  - `o' = o · h_in / rest`, the ordinary values in proportion to the ordinary mass kept, and 0 when `rest = 0`.
- **A filter on other columns** keeps the fraction `s_o`. The distribution of `a` is assumed unchanged
  (independence), so `n`, `l`, `f` and `rest` stay as they are, but the ordinary values thin out: an ordinary value
  with `r = rest·N/o` rows survives with probability `1 − (1 − s_o)^r` [I], so
  `o' = o · (1 − (1 − s_o)^r)`. When `o = 0` or `rest = 0` there are no ordinary values to thin and `o' = 0`; the
  formula is evaluated only otherwise. Frequent values, with at least `r` rows each, are assumed to survive.
  PostgreSQL applies a similar correction with Dell'Era's formula [L].
- **Both kinds**: the filter on the join column first, then the others.
- **Empty sides**: when `N_R'` or `N_S'` is 0, or the selectivity is 0, the inner matches `I` are 0 rows and carry
  empty statistics. The rules of each join kind then apply to `I` (*Outer, semi and anti joins*): a `LEFT` or anti join
  of a nonempty `R'` still keeps its rows. A distinct count is clamped to `[min(1, N'), N']`, so it never exceeds the
  rows it describes.

Codex's case (R4 of the review): a table of 50 rows `a` and 50 rows `b` filtered to `a` gives `f'(a) = 0.5 / 0.5 = 1`,
and the join with an equal table filtered the same way gives `50·50·1 = 2,500` rows, which is the actual size.

## Layer 1: a side covers a unique key

When the join columns of `S` include every column of the primary key of `S` or of one of its unique indexes, each
row of `R'` matches at most one row of `S` among those whose key has no null [K: the same rule as ST2's and ST18's
unique cap]. A unique index admits many rows with a null in its columns (N7), and under CS7 a null key matches a null
key, so the rows with nulls get their own term:

```text
rows = N_R' · (1 − n*_R − l_R) · c · s_S  +  Z
```

- `n*_R` is the fraction of `R`'s rows with a null in some join column (`n_R` for one column).
- Large values of `R` match nothing: the key columns of `S` cannot hold a value over 2,048 bytes (B5).
- `c` is the containment, the fraction of `R`'s values that exist in `S`. Without foreign keys it is not known;
  R2 sets it to 1 unless the histograms show disjoint ranges (question 1).
- `s_S` is the fraction of `S`'s rows that pass `S`'s filters, assuming that the filter does not prefer the rows that
  are matched (independence; layer 5 measures it).
- `Z` is the join of the rows with a null key. It is 0 when the key is the primary key (never null) or its columns
  are `NOT NULL`. Otherwise layer 2 estimates it for one column (`N_R'·N_S'·n_R'·n_S'`), and layer 3 for several,
  since ST17 counts a null as a value, as CS7 compares it.
- The bound is `B(R')` (layer 4's row bound of `R'`) only when the key **cannot** hold nulls (primary key or `NOT NULL`
  columns), and it is then exact: no row can produce more than one. When the key is nullable, an estimated `Z` of 0
  proves nothing (the statistics may predate rows that became null), so the shortcut serves only the estimate, and the
  bound is layer 4's general one, whose degree counts nulls and modifications. Codex's case (R1 of the second review):
  `S` analyzed with 100 distinct values, then all set to null, joined to two null rows of `R`: the estimate keeps
  `Z = 0`, but the bound is `min(2·(1 + 100), 100·2, 2·100) = 200`, the actual size.

The general formula of layer 2 gives the same result when `S` is unique (`d_S = N_S`, `u_S = 1/N_S`), so layer 1 is
not a special case of the arithmetic: it is a shortcut that skips the frequent values and gives an exact bound. It
covers the most common join of an application, a row joined to the row it refers to, and it needs no foreign key:
the reference ends at a primary key or a unique index.

## Layer 2: a general equijoin on one column

With every fraction taken from the statistics of `R'` and `S'`:

```text
rows = N_R'·N_S'·sel  +  min(l_R·N_R', l_S·N_S')

sel  = n_R·n_S                                   null keys equal null keys (CS7)
     + Σ_{v ∈ F_R ∩ F_S} f_R(v)·f_S(v)            frequent on both sides: exact products
     + Σ_i w_i·f_R(v_i)·g_S                        A_R = F_R \ F_S, each against one ordinary value of S
     + Σ_j w_j·f_S(v_j)·g_R                        A_S = F_S \ F_R, each against one ordinary value of R
     + rest*_R·rest*_S / max(o*_R, o*_S)           the ordinary values not consumed above, under containment

v_1, v_2, … = the values of A_R by decreasing fraction (ties in value order)
k_R = min(|A_R|, o_S),  a real number, since distinct counts are estimates
w_i = min(max(k_R − (i − 1), 0), 1)     the first ⌊k_R⌋ values whole, the next one by the fractional part
rest*_S = rest_S − k_R·g_S     o*_S = o_S − k_R     (and the same for R with A_S)
```

- `g_S = min(u_S, m⁻_S)` when `F_S` is full (it holds `FREQUENT` values), with `m⁻_S` its smallest fraction: a
  value outside the list is no more frequent than the list's last value. When `F_S` is not full, `g_S = u_S`.
- The third and fourth terms assume that a value frequent in one side exists in the other (containment, R2), and
  each such value **consumes** one ordinary value of the other side with its mass `g`. `S` has only `o_S` ordinary
  values, so at most `o_S` values of `A_R` find one, the largest first (R2); the rest of `A_R` matches nothing. Since
  `g_S ≤ u_S`, the consumed mass `k_R·g_S` never exceeds `rest_S`, and `o*_S ≥ 0`. Distinct counts are real (Duj1,
  and the thinning of filtered sides), so a fractional `k_R` weighs the last value it reaches by its fractional part:
  in Codex's case (R5 of the third review), `o_S = 0.75` gives the largest value of `A_R` a weight of 0.75. The last
  term joins only what is left, and it is 0 when `o*_R = 0` or `o*_S = 0`. Without this, the same ordinary rows would
  be joined twice.
- Codex's case (R5 of the second review): ten frequent values on each side, all different, and one shared ordinary
  value `z` with 90 rows on each side of 1,000. Each side consumes the other's single ordinary value once:
  `2·0.091·0.09·1,000² = 16,380` rows against 8,100 actual, an overestimate by containment within the bound of
  91,000. Without the limit it was 163,800.
- The last term matches `min(o*_R, o*_S)` ordinary values, each contributing `(rest*_R/o*_R)·(rest*_S/o*_S)`.
- Large values are assumed distinct, so that each matches at most one large value of the other side: the second
  addend of `rows`. This is a guess the bound does not trust (layer 4).

Codex's case (R5 of the review): two tables of 1,000 rows read whole, nine common values with 91 rows each, `R` with
`a:91, b:90` and `S` with `a:90, b:91`. The terms give `9·0.091² + 2·0.091·0.09 = 0.090909`, `rest*` is 0 on both
sides, and the estimate is 90,909 rows, the actual size.

On a table read whole whose distinct values all fit in `F` and that has no large values, `rest = 0`, the third to
fifth terms vanish, the null fraction is exact, and the estimate is exact. On two tables read whole with the same
values, each repeated the same number of times, the two lists hold the same values (ties go in value order,
`stats.rs:229-238`) and the uniform rest matches exactly too. The tests use both facts.

**Values compared in the join's domain.** Matching frequent values compares statistics values, so they must be
compared as the join compares them (R8). Columns of the same type and collation compare their stored forms; a `ci` or
`ci_ai` column keeps folded forms in its statistics (PRD 7.7, IC7, IC8) [K], which match only another column of the
same collation. When the two columns differ in type or collation and 17.9 allows the join at all, the frequent lists
are not matched: every non-null, non-large value is treated as ordinary (`rest = 1 − n − l`, `o = d`) and only the
null term and the last term apply. This loses precision, not correctness.

## Layer 3: joins on several columns

`R.a₁ = S.b₁ AND R.a₂ = S.b₂` cannot multiply the per-column selectivities without assuming that `a₁` and `a₂` are
independent, which underestimates the usual case of a compound key [I]. The predicates are grouped **in pairs of
sides**, greedily, largest group first, as ST18 does for one table:

- **A group covered on both sides**: its `R` columns are the columns of a prefix of an index of `R` (in any order),
  and the columns they are equal to are the columns of a prefix of an index of `S`. Layer 2 runs over combinations,
  with each side's prefix statistics (ST17): `d` the distinct combinations, `F` the frequent combinations, a null
  counting as a value (as CS7 compares it, so there is no separate null term), and no large values (index keys cannot
  hold them). Combinations are compared as tuples in the order of the predicates, each value in the join's domain,
  decoded from the stored prefix: never as stored bytes, because each index orders its columns, directions and nulls
  its own way (`estimate.rs:1349-1365`, `statistics.rs:271-280`) [K].
- **A group covered on one side only**: the covered side gives its distinct combinations `d_R(g)`; the other side's
  are unknown, between `max_i d_S,i` and `min(N_S, Π_i d_S,i)`. R2 takes the lower end, which gives more rows:
  `sel(g) = 1 / max(d_R(g), max_i d_S,i)`. Frequent combinations are not matched, since one side has none.
- **The remaining predicates** each get layer 2's selectivity.
- **A total order, without search.** Groups are chosen one at a time, greedily, by this order, which does not depend
  on index names (they are local to each table and can repeat): more predicates first; then the group whose own
  selectivity is larger (it gives more rows, R2); then the group whose set of predicates comes first in the query's
  order of predicates, compared as sorted lists of positions. Two different candidates never tie on the last key,
  since equal sets of predicates are the same group whichever side's index covers it (a group covered on both sides is
  one candidate).
- **Several indexes of one side over the same columns.** Their summaries can differ in two ways. Built together, they
  share the sample (ST17) but not always their frequent combinations: ties at the tenth place go in each index's own
  order (ST16), so an ascending and a descending index can keep different tenth combinations. Built apart, they can
  come from different samples even at the same counter: shared statistics keep each prefix's summary separately, and
  an equal counter leaves an existing one in place while a new index gets one from a newer sample (EC2 of
  [tables-statistics-shared.prd.md](../../prd/krummi/tables/tables-statistics-shared.prd.md)), so an equal counter
  does not prove the same sample. The side's summary for the group is therefore:
  - the **union** of their frequent combinations, decoded into predicate order, when the summaries are compatible:
    the same distinct count, the same fraction for every combination two of them keep, and a union whose fractions
    sum to at most 1. Then `rest = 1 − Σ` over the union, `o = d − |union|`, and `g = min(u, m⁻)` with `m⁻` the
    smallest of the last fractions of the lists that are full;
  - otherwise **one** of them, by a total order that does not depend on the order indexes are listed in: the largest
    frequent mass `Σ f`; then the newest (the larger origin counter); then the most rows read; then the smaller
    distinct count (more rows per value, R2); then the smaller list of
    frequent combinations, compared as decoded tuples in predicate order in the join's domain and then by fractions.
    Two summaries equal on all of these are the same summary.

  The check and the choice are bounded by IX1 (at most 64 lists of `FREQUENT` combinations). Codex's cases: `R` with
  an ascending and a descending index built together, keeping `a` and `b` as their tenth combinations (R8 of the fourth
  review), is compatible, and the union gives 90,211 rows, the actual size, where either list alone gives 90,211 or
  90,125.5; two summaries from samples A and B that disagree on the fractions of `a` and `b` (R8 of the fifth review)
  are not, and the estimate uses the one the order picks, never a mix whose fractions sum past 1. Each step scans the candidates once: at most the prefixes of the indexes of both sides (IX1: 64
  indexes of up to 32 key columns), and there are at most as many steps as predicates. Choices are not compared by
  their final result, which would be a search: in Codex's case of 16 predicates and 120 two-column indexes (R8 of the
  third review) there are 2,027,025 complete choices. The greedy order can therefore miss the choice with the most
  rows: in Codex's case of the second review, `x(a,b)` of `R` and `x(b,c)` of `S` tie in size and selectivity (0.01),
  `x(a,b)` covers the first predicates, and the estimate is 31.6 rows where the other choice gives 56.2.
- The selectivities of the groups and of the remaining predicates combine with ST18's backoff
  `sel₁·sel₂^(1/4)·sel₃^(1/16)·sel₄^(1/64)`, smallest first. This is the policy the user already chose for single
  tables, and it overestimates by design.
- When the columns of one side cover a whole unique key, layer 1 applies.

Exactness is limited to what the prefix statistics hold. When both sides are read whole and every combination is
among the frequent combinations of both, the estimate is exact. Beyond the tenth combination, the tail is assumed
uniform, as for one column: Codex's case (R3 of the review), twelve combinations with multiplicities
`[10×10, 2, 1]`, gives 1,004.5 against 1,005, and two tables with the same summary can have different join sizes.

## Layer 4: upper bounds and robust choices

**Degrees.** The degree of a join column is the most rows of its table that share one key value. From the statistics:

```text
D_S = N_S·max(m_S, l_S, n_S) + |Δ_S|          statistics read whole: a hard bound
D_S = N_S·max(m_S, g_S, l_S, n_S) + |Δ_S|     statistics from a sample: a soft bound
```

- `Δ_S` is the difference between the table's counter in the reader's snapshot and the counter the statistics were
  built at (ST4). The counter never decreases, so `|Δ_S|` is the number of modifications between the two snapshots,
  **in either order**: the statistics may be older than the reader's snapshot (ST2 reuses stale ones) or newer
  (shared statistics, EC1 of [tables-statistics-shared.prd.md](../../prd/krummi/tables/tables-statistics-shared.prd.md)).
  Each counted modification inserts, changes or deletes one row, so between two snapshots it changes the rows of any
  value by at most one in either direction [I]. Codex's case (R2 of the second review): a reader sees 100 rows of
  `x`; a later writer changes 99 of them and analyzes 100 distinct values; the reader using those statistics gets
  `D_S = 100·0.01 + 99 = 100`, and the bound of its join with 100 other rows of `x` is 10,000, the actual size.
- `l_S` counts because all large values could be equal; `n_S` because nulls are one value under CS7.
- On a whole read, `m_S` also covers the ordinary values: a value outside a full list is no more frequent than its last
  value, and a list that is not full holds every value of the table.
- Filters only remove rows, so the degree of `S'` is at most `D_S`.

**Row bounds.** `B(R')` is the number of rows of `R` now, which a table reports at once (A5), unless `R`'s filter is
an index range whose count is exact (document 4's boundary descent, confidence `Exact`), which is then used. `B` is
never the estimate `N_R'`, which may be low.

**The bound of a join.**

```text
bound(R' ⋈ S') = min( B(R')·D_S , B(S')·D_R , B(R')·B(S') )
```

Each row of `R'` matches at most `D_S` rows of `S'` [I]; this is the degree bound of pessimistic estimation [L]. For
several columns, the degree of the group is at most the smallest degree of its columns. The bound is exact for layer 1
and hard whenever both sides' degrees are; with a sampled side it is soft, because the largest frequency itself comes
from a sample, so the code never relies on it for correctness, only for choosing plans.

**Through several joins.** A join result `X` gets `B(X) = bound(X)`, and a further join on a column `c` of `X`:

```text
bound(X ⋈ T) = min( B(X)·D_T , B(T)·D_X(c) , B(X)·B(T) )
D_X(c) = D_R(c) · φ_R(X)
```

`R` is the table `c` comes from, and `φ_R(X)` the most rows of `X` that one row of `R` can produce: the product of the
degrees of the join columns met when the joins of `X` are followed outward from `R` [I]. When `φ` is not computed, the
second term is dropped; the first and third are always valid. Bounds are built only from degrees and row bounds:
the inferred statistics of a join result (*Several joins*) never feed them, because independence can hide fan-out.
Codex's case (R6 of the review): `R` with `(a1, bx)` and `(a2, by)`, `S` with 1,000 rows `a1`, and `T` with 1,000
rows `bx`; the actual size is 1,000,000. `B(R ⋈ S) = min(2·1,000, 1,000·1, 2·1,000) = 1,000`, and
`B(R ⋈ S)·D_T = 1,000·1,000` bounds it, where the inferred frequency of `bx` (0.5) would predict 500,000.

**How the planner uses it** (question 2):

1. Cost every candidate plan at the estimate, as today.
2. Also cost it at the bound.
3. Among the plans whose cost at the bound is within `K×` the best cost at the bound, choose the cheapest at the
   estimate.

This removes the plans whose cost explodes when the estimate is too low: a nested loop whose inner side is a full scan,
or a hash join that builds on the side estimated small. It leaves the choice to the estimate when the bound and the
estimate agree.

The confidence of a join estimate is the weakest of its inputs (document 4: `Exact`, `Histogram`), lowered to the
next level when it used an assumption that the bound does not cover (containment for values frequent on one side
only). Explain shows the estimate, the bound and the confidence for each join (question 6).

## Several joins

**One estimate per set.** The rows of a set of tables `X` are estimated once, when the enumerator first meets `X`, and
memoized for the rest of the planning, as PostgreSQL does for its join relations [L]. To keep the result independent of
the enumeration order (R5), the split used is canonical, fixed by `X` alone: for example, the table of `X` that comes
last in the query joined to the rest. Every order that produces `X` then sees the same rows. Which joins and
expressions this covers is question 7.

**Statistics of a join result.** A join result is the input of the next join, so it needs the statistics layer 2 reads.
They are estimates under independence, never bounds:

- its rows are the estimate;
- the join columns have `d = min(d_R', d_S')`, and frequent values with fractions `f_R(v)·f_S(v) / sel`, computed only
  when `sel > 0`;
- every other column keeps its table's statistics with `o` thinned by the formula of *Statistics of a filtered side*,
  with `s` the result's rows over its table's rows, capped at 1.

**Equivalence classes.** `R.a = S.b AND S.b = T.c` puts `a`, `b`, `c` in one class. Joining a relation to a set `X`
through a class contributes one factor: layer 2 between the new relation's column and the column of the class in `X`
with the smallest distinct count. A predicate between two columns already in `X` (here `R.a = T.c`, once `R`, `S` and
`T` are joined) is redundant and contributes nothing. A class spanning `k` relations thus contributes `k − 1` factors,
whatever predicates the query wrote. Codex's case (R7 of the review): three tables of 100 rows with ten values
repeated ten times give `100³ · (1/10) · (1/10) = 10,000`, the actual size.

**Outer, semi and anti joins**, from the inner estimate `I`:

- `LEFT`: `max(I, N_R')`.
- `FULL`: `I` plus the unmatched rows of each side.
- Semi join (`EXISTS`, `IN`): `N_R' · p`, with `p` the fraction of `R'`'s rows whose value exists in `S'`: the null
  rows when `S'` has nulls (CS7), the frequent values of `R` found in `F_S` or assumed in its ordinary values
  (containment), and `min(1, o_S / o_R)` of the ordinary rest.
- Anti join: `N_R' − semi`. For `NOT IN` with a null in `S` the result is empty, and 17.10 decides those semantics.

**Budget.** One join estimate of layers 1 to 4 counts as one estimate operation of document 11's budget, plus one per
side that needs a filtered distinct count. The enumeration budget is 17.9's to fix; this document only asks that the
estimate's cost stay constant per set of tables, which memoization gives.

## Layer 5, later: correlated sampling

The first four layers assume that filters are independent of join keys. Correlated sampling measures it [L]:

1. A hash function `h` maps each value of the join key to `[0, 1)` uniformly; the same `h` serves every table.
2. A table keeps, for that key column, the rows whose `h(key) < p`. Since every table uses the same `h`, a value is in
   all samples with all its rows, or in none.
3. The estimate is `|R_m ⋈ S_m| / p` after applying each side's filters to its sample. It is unbiased: each value
   contributes `a_v·b_v` with probability `p`.

Independent row samples of rate `p` keep a matching pair with probability `p²`, so the sampled join of a foreign-key
pair is often empty. Correlated samples keep it with probability `p`, and they see the correlation between the filter
and the key directly [I].

Adapted to Krummi:

- **Frequent values apart.** A single huge value is in or out whole, and its variance `(1/p − 1)·Σ a_v²·b_v²`
  dominates. Values in `F` are estimated with layer 2's products and stay out of the sample; their contribution under
  filters keeps the independence assumption.
- **A fixed threshold, rebuilt when it drifts.** The sample holds every row whose `h(key) < p`, with `p` chosen at
  build. Inserting a row below `p` adds it, deleting one removes it, and an update that changes the key does both, so
  the sample stays exactly "every row below `p`" under writes; only its size drifts with the data. A bottom-k sample
  (the `k` keys with the smallest hash) is not used: keeping it under deletes needs the next key, which the sample does
  not hold.
- **Two thresholds.** Samples of two tables with different `p` are joined after cutting both to `min(p_R, p_S)`, which
  is possible because the rule of selection is the same.
- **An expected budget and a hard cap, of rows.** A sampled key brings all its rows, so no threshold can promise an
  exact size. The **budget** is the expected size: `p ≈ budget / (rest·N)`, set from the ordinary rows; the
  statistics thread rebuilds with a new `p` when the size drifts outside `[budget/2, 2·budget]` and a new `p` would
  bring it closer. A key with more rows than a per-key limit (for example `budget/8`) is kept as one **count record**
  (the key and its rows), not as its rows: it counts in the estimate like a frequent value, with its filtered
  contribution under independence. The budget and the cap count **entries**, and a sample row and a count record are
  one entry each. The **cap** `H` (for example `4·budget` entries) is a guarantee for estimating: a sample above `H`
  entries is not used, the join falls back to layers 1 to 4, and a rebuild is queued. A rebuild chooses the largest `p`
  whose selection fits in `H` entries, which always exists (`p = 0`, an empty sample, fits). Each entry has a byte cap,
  so `H` also bounds the bytes read to estimate. Codex's cases: eleven keys of 1,000 rows and a budget of 100 (R10 of
  the second review) leave one ordinary key, one count record; 10,000 ordinary keys of 13 rows each with a per-key
  limit of 12.5 (R10 of the third review) are 10,000 count records, so the rebuild lowers `p` until about 400 of them
  remain, instead of taking `p = 1`.
- **Estimating.** Each sample is filtered, its rows counted per key, and the products of the counts summed: one pass
  over the rows of both samples, without materializing pairs.
- **Canonical hashing.** `h` runs over the value in the join's domain (R8): the folded form for `ci` and `ci_ai`, one
  form for `-0` and `+0` and for every NaN, one numeric form for the numeric types 17.9 allows to join. Two equal
  values with different hashes would bias the estimate silently.
- **What a sample row holds.** The key and the columns that filters use: the indexed columns of the table, within the
  byte cap (question 4).
- **Which columns.** One sample per join key column, chosen in advance: the first column of the primary key and of
  each index, or columns the user declares (question 4).
- **Building.** Selection by hash needs every row, so the first build reads the whole index of the column (keys only)
  or the table, unlike ST1's sample. It runs on the statistics thread like any build.
- **Multi-way joins.** A chain on different keys (`R.a = S.a`, `S.b = T.b`) would need samples correlated on two
  hashes, which shrink to `p₁·p₂`; correlated sampling estimates pairs, and the per-set memo of *Several joins*
  composes them.
- **Format.** A new kind of statistics tree: a format change, as ST13 was.

It comes after layers 1 to 4 and only if the experiments show join estimates under filters off by more than the 4×
band of P4 often enough to change plans.

## Cross-table statistics, considered and dropped

- **Statistics over a join (DB2 statistical views, SQL Server statistics on views, SITs)** [L]. They answer exactly
  the right question, but they go stale when either table changes, they need the join to run to build them, someone
  must choose the pairs, and the planner must match queries against them. Correlated sampling keeps the statistics
  per table and gets the filter correlation. Kept as a fallback if layer 5 is not enough.
- **Join synopses** [L]. Samples of foreign-key join results; Krummi has no foreign keys.
- **Sketches (AMS, count-min)** [L]. Maintained over every row, not over a sample, and without filters; they estimate
  the unfiltered join size, which layer 2 already estimates well enough.
- **Plan-time join sampling through indexes** [L]. Accurate and needs no new statistics, but it costs reads at every
  planning. Kept as an option for the estimate feedback of document 15, which already samples at plan time when a
  directive asks for it.
- **Learned estimators** [L]. Training, nondeterminism (against R5) and a dependency.
- **Independent row samples joined** [I]. The `p²` problem of layer 5.

## Costs

| Layer | Planning cost | Storage | Write cost |
|---|---|---|---|
| 1 | O(1) per pair: a lookup of the unique keys | None | None |
| 2 | O(\|F_R\| + \|F_S\|), at most 20 comparisons, plus the filtered statistics of each side | None | None |
| 3 | As 2, over combinations, plus the greedy choice of groups: one scan of the candidate prefixes per predicate | None | None |
| 4 | Each candidate plan costed twice; `φ` as a product along the joins | None | None |
| 5 | One pass over the entries (rows and count records) of the two samples, grouped by key, at most `H` entries each | About the budget of entries per sampled column, more between a write that exceeds `H` and its rebuild; each entry within its byte cap | A hash per row written to a sampled column; a sample write when it falls below `p`; a rebuild when the size drifts or exceeds `H` |

Layers 1 to 4 are arithmetic over statistics that are already decoded once per read transaction (commit `fb14c1a0`)
[K].

## Risks

- **Only 10 frequent values.** A skewed key (Zipf) has heavy values beyond the tenth, which the uniformity of the rest
  underestimates. The bound covers them through the list's last value on whole reads only. The experiments measure it
  before `FREQUENT` changes (question 3).
- **The soft bound.** For sampled tables the largest frequency comes from a sample; a value much more frequent than
  the sample showed breaks the bound. Correctness never depends on it.
- **Loose bounds.** Row bounds ignore filters unless an index range counts them exactly, and large values or nulls
  raise degrees to their whole mass. The guard then rarely rejects anything: safe, but less useful.
- **Independence between filters and keys.** Not measured by layers 1 to 4, in either direction. Layer 5 exists for
  it.
- **Independence through join results.** The statistics of a join result keep each table's distributions, so a join
  that fans out one value of another column (Codex's R6 case) is underestimated at the next join. The bound covers it;
  the estimate does not.
- **Containment.** Assumed for frequent values present on one side only and for the rest. It overestimates joins
  between unrelated columns, which R2 accepts.
- **Error compounding.** Q-errors multiply across joins; the per-set memo stops estimates from drifting between orders,
  but does not stop them from being wrong. Layer 4's guard is the mitigation.
- **Every `[L]` claim is unverified.** A PRD that relies on a claim about another system checks it first.

## Experiments to run when it is designed in detail

1. **A skewed benchmark.** Generate pairs of tables with a key Zipf-distributed with exponents 0, 0.5, 1 and 1.5, with
   and without filters correlated with the key. Measure the q-error of layers 1 to 4 at each exponent, read whole and
   sampled.
2. **`FREQUENT` 10 against 100** on the same data: q-error and the size of the statistics.
3. **The guard of layer 4.** Plans chosen with and without it on the Join Order Benchmark or a synthetic equivalent;
   the time of the worst queries, and `K` at 3, 10 and 30.
4. **Correlated sampling** (only if 1 shows filtered joins outside the 4× band): q-error against the row budget, build
   time, and the overhead on the insert bench loads of PRD 7.1 with one sampled column.

## Tests and acceptance criteria

Two kinds of test. **Acceptance tests** go through the public interface: tables written, analyzed, and the join's
estimate and bound read from explain. **Algebraic tests** feed synthetic statistics to the estimator, to check a
formula on distributions the builder cannot produce; they are named as such.

- **Layer 1.** Two tables, `S` with a primary key, every value of `R.a` present in `S`, no filters: the estimate equals
  the actual join size within 10⁻⁹ relative, and the bound equals `B(R)`.
- **Layer 1 with nulls.** `S` with a unique index on a nullable column, nulls in both tables: the estimate and the
  bound count the null rows of `R` times the null rows of `S` (CS7), and the actual size never exceeds the bound.
- **Layer 2, exact on few values.** Two tables read whole, each with at most `FREQUENT` distinct values and no large
  values, nulls included: the estimate equals the actual join size within 10⁻⁹ relative.
- **Layer 2, uniform.** Two tables read whole with the same values, more than `FREQUENT` of them, each repeated the
  same number of times: the estimate equals the actual size within 10⁻⁹.
- **Layer 2, mass accounting.** Codex's R5 tables: the estimate is 90,909 rows within 10⁻⁹.
- **Filtered side.** Codex's R4 tables, both filtered to `a`: the estimate is 2,500 rows within 10⁻⁹.
- **Different collations.** A `binary` column joined to a `ci` column does not match frequent lists; the estimate
  equals the null term plus the last term over all other non-large values.
- **Layer 3.** A two-column join whose columns are an index prefix on both sides, perfectly correlated, with at most
  `FREQUENT` combinations, read whole: the estimate equals the actual size, where per-column multiplication would be
  `d` times lower. An algebraic test checks the one-side-covered group's selectivity.
- **Layer 4.** For tables read whole, over the skewed benchmark's tables, with large values and nulls, and after up to
  the stale threshold of updates that concentrate rows on one value: the actual size never exceeds the bound.
- **Bounds through joins.** Codex's R6 tables: the bound of `(R ⋈ S) ⋈ T` is at least the actual 1,000,000.
- **Equivalence classes.** Codex's R7 tables: the estimate of the three-way join is 10,000 within 10⁻⁹, with or
  without the redundant predicate.
- **Order independence.** `(R ⋈ S) ⋈ T` and `R ⋈ (S ⋈ T)` report the same estimate for `{R, S, T}` in explain.
- **Empty sides.** A filter that leaves no rows on `S` gives an inner join of 0 rows without a division by zero, while
  a `LEFT` and an anti join of a nonempty `R` estimate `N_R'` rows.
- **No ordinary values.** A table read whole whose values are all frequent, filtered on another column: `o' = 0`, no
  NaN, and the join estimate comes from the frequent values alone.
- **Nullable unique key, stale statistics.** Codex's R1 case of the second review: the bound is at least the actual
  200 rows.
- **Shared statistics newer than the reader.** Codex's R2 case of the second review: the bound is at least the actual
  10,000 rows.
- **One-sided frequent values.** Codex's R5 case of the second review: the estimate is 16,380 rows within 10⁻⁹.
- **Tied groups.** Codex's R8 case of the second review: the estimate takes `x(a,b)` of `R`, 31.62 rows, and swapping
  the sides of the join or renaming the indexes does not change it.
- **Fractional allocation.** Codex's R5 case of the third review: the estimate is 1.5 rows within 10⁻⁹.
- **Indexes over the same columns.** Codex's R8 case of the fourth review: the estimate is 90,211 rows within 10⁻⁹,
  whichever order the two indexes of `R` were created in.
- **Summaries from different samples.** An algebraic test with Codex's R8 summaries of the fifth review: the estimate
  uses one summary, the same one whichever order the indexes are listed in, and no `rest` is negative. An acceptance
  test: analyze, create an equivalent index, analyze again, and the estimate is the same on every run.
- **Many tied groups.** Codex's R8 case of the third review (16 predicates, 120 two-column indexes): the estimate
  finishes within the planning budget and is the same on every run.
- **Never guess.** A join of a table without statistics samples it (ST3) before estimating; no default appears.

## Requirements for module 17 (17.9)

What 17.9's PRD takes from this document, so that later layers need no redesign:

1. The estimate of a join is memoized per set of tables, from a canonical split.
2. Explain shows, per join, the estimate, the bound and the confidence; 17.9 fixes the schema of that output and the
   confidence levels with their downgrade rules.
3. The join estimate counts against the planning budget as *Several joins* says.
4. The cost model can cost a plan at a given number of rows, not only at the estimate, so that layer 4 costs it at the
   bound.
5. Join columns are compared in one domain (type and collation, R8), which also fixes the canonical form layer 5
   hashes.
6. Zero-row inputs and zero selectivities give zero inner matches with empty statistics, never a division by zero;
   each join kind's rules then apply, so outer and anti joins keep the rows they preserve.

## Review history

- 2026-12-05, Codex, round 1 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd.md),
  [resolutions](../../reviews/join-cardinality-estimation/2026-12-05-prd-resolutions.md)): three blockers and seven
  major findings. Null keys now follow CS7 (R1); bounds include large values, nulls and the modifications since the
  statistics, and are built from row bounds instead of estimates (R2); exactness is limited to what the statistics
  hold (R3); filtered statistics are conditional (R4); frequent values matched on one side consume ordinary mass
  (R5); bounds propagate by degrees (R6); equivalence classes contribute one factor per relation they connect (R7);
  compound joins group predicates in pairs of sides and compare decoded tuples (R8); correlated sampling keeps a
  fixed threshold (R9) and a budget of rows (R10).
- 2026-12-05, Codex, round 2 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd-02.md)): R3, R4, R6,
  R7 and R9 verified; R1, R2, R5, R8 and R10 still open, and two regressions of the fixes (R11, R12). The unique-key
  shortcut no longer bounds nullable keys (R1); `|Δ|` covers statistics newer than the reader (R2); one-sided frequent
  values are limited by the other side's ordinary values (R5); tied groups take the choice with the most rows (R8);
  the sample has an expected budget and a hard cap, with oversized keys kept as counts (R10); `o = 0` is not thinned
  (R11); empty inputs zero only the inner matches (R12).
- 2026-12-05, Codex, round 3 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd-03.md)): R5, R8 and
  R10 still open. Fractional `k` weighs the last value by its fractional part (R5); groups are chosen greedily by a
  total order without search, giving up the maximum (R8); the sample's budget and cap count entries, count records
  included (R10).
- 2026-12-05, Codex, round 4 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd-04.md)): R8 still
  open. Several indexes of one side over the same columns contribute the union of their frequent combinations (R8).
- 2026-12-05, Codex, round 5 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd-05.md)): R8 still
  open. The union applies only to compatible summaries; summaries from different samples (EC2) give one, chosen by a
  total order (R8).
- 2026-12-05, Codex, round 6 ([report](../../reviews/join-cardinality-estimation/2026-12-05-prd-06.md)): approved,
  all findings R1-R12 verified resolved. The product questions below stay open.

## Product questions

1. **Containment when nothing is declared.** Recommended: assume full containment (overestimates, as R2 says), except
   when the histograms of both sides show disjoint ranges. Alternative: estimate the overlap from the histograms
   always, which is more precise for unrelated columns and underestimates when the histograms are coarse.
2. **Guard by the bound.** Recommended: yes, with `K = 10` until experiment 3 measures it. Alternative: cost by the
   estimate only, as PostgreSQL does, and rely on document 15's feedback for the queries that go wrong.
3. **More frequent values for join keys.** Recommended: keep `FREQUENT = 10` until experiment 2 measures the gain.
   Alternative: 100 for the columns of primary keys and indexes, which costs a larger statistics tree.
4. **Correlated sampling.** Recommended: a later stage, only if experiment 1 shows the need; on the first column of the
   primary key and of each index; sample rows holding the indexed columns. Alternative: columns declared by the user,
   as DB2's statistical views, which avoids samples nobody uses.
5. **Informational foreign keys.** Recommended: no; unique keys give layer 1 its exactness, and containment stays an
   assumption. Alternative: foreign keys declared but not enforced (as `NOT ENFORCED` constraints in other systems
   [L]), only as hints that make `c = 1` a fact. They would reopen the exclusion of foreign keys in module 7.
6. **Explain shows the bound.** Recommended: yes, beside the estimate and the actual rows. Alternative: only the
   estimate, which keeps explain smaller and hides why the guard rejected a plan.
7. **What the estimator covers.** Recommended: equijoins (inner, outer, semi, anti) in the first version of 17.9, with
   the memo keyed by the set of tables and the predicates that connect them. Alternative: also joins on ranges or
   expressions, which need their own selectivity rules and a memo keyed by expressions; added from Codex's review.

## Sources

Repository: `docs/prd/krummi/tables/tables-statistics.prd.md` (ST1-ST5, ST13, ST16-ST18);
`docs/prd/krummi/tables/tables.prd.md` (A5, B5, N7; foreign keys out of scope);
`docs/prd/krummi/tables/tables-collation.prd.md` (IC7, IC8); `docs/prd/krummi/queries/queries.prd.md` (CS7, 17.9,
17.10); `04-query-tree-and-planner.md` (estimation steps, annotation of 2026-11-19); `08-execution-plans.md` (join
operators); `11-query-contract-reconciliation.md` (§2.5, P4); `15-query-profile-and-tuning.md` (estimate feedback);
`crates/krummi/src/table/stats.rs`; `crates/krummi/src/table/estimate.rs`; `crates/krummi/src/table/statistics.rs`;
`crates/krummi/src/query/plan.rs`; `docs/reviews/join-cardinality-estimation/2026-12-05-prd.md`.

External, from knowledge, not fetched: PostgreSQL `src/backend/utils/adt/selfuncs.c` (`eqjoinsel`,
`estimate_num_groups`) ; Microsoft, "Cardinality Estimation (SQL Server)" ; Bruno and Chaudhuri, "Exploiting
Statistics on Query Expressions for Optimization", SIGMOD 2002 ; IBM DB2, "Statistical views" ; Oracle, "Dynamic
Statistics" and "SQL Plan Directives" ; Ebergen, "Join Order Optimization with (Almost) No Statistics", CWI, 2022 ;
Leis et al., "How Good Are Query Optimizers, Really?", VLDB 2015 ; Leis et al., "Cardinality Estimation Done Right:
Index-Based Join Sampling", CIDR 2017 ; Cai, Balazinska and Suciu, "Pessimistic Cardinality Estimation: Tighter Upper
Bounds for Intermediate Join Cardinalities", SIGMOD 2019 ; Deeds, Suciu and Balazinska, "SafeBound: A Practical System
for Generating Cardinality Bounds", SIGMOD 2023 ; Acharya, Gibbons, Poosala and Ramaswamy, "Join Synopses for
Approximate Query Answering", SIGMOD 1999 ; Alon, Gibbons, Matias and Szegedy, "Tracking Join and Self-Join Sizes in
Limited Storage", PODS 1999 ; Yang et al., "NeuroCard: One Cardinality Estimator for All Tables", VLDB 2021.

External, fetched by Codex's review on 2026-12-05: Vengerov, Menck, Zaït and Chakkappen, "Join Size Estimation
Subject to Filter Conditions", VLDB 2015, https://www.vldb.org/pvldb/vol8/p1530-vengerov.pdf ; Cohen and Kaplan,
bottom-k estimation, VLDB 2008, https://www.vldb.org/pvldb/vol1/1453884.pdf.
