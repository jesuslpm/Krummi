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
   (3) A join on several columns uses an index prefix's statistics when one covers them, and ST18's backoff
   otherwise. (4) Every estimate carries an upper bound, and the planner uses it to avoid plans that collapse when the
   estimate is too low. (5) Later, and only if measurements ask for it, correlated sampling captures the correlation
   between filters and join keys that the first four layers assume away.
4. **Overestimate rather than underestimate.** The user chose overestimation for single-table estimates (PRD 7.3:
   «prefiero sobrestimación») [K]. The same bias applies here, where it matters more: an underestimate picks nested
   loops and small hash builds that explode; an overestimate picks a hash join that is merely slower than ideal.
5. **One estimate per set of tables.** The rows of a set of joined tables are estimated once and reused by every join
   order that builds that set, so the order enumerator compares orders by cost, not by artefacts of the estimator.
6. **Cross-table statistics are considered and dropped for now.** DB2's statistical views and SQL Server's statistics
   on views do exist [L]; they cost maintenance on both tables and need someone to choose the pairs. Correlated
   sampling gives most of their benefit with statistics that stay per table.

## Starting state

| Source | What it fixes | Effect here |
|---|---|---|
| PRD 7.3, ST1 [K] | Per non-vector column: null fraction, large-value fraction, frequent values, histogram; tables up to 30,000 rows read whole, larger ones sampled | The inputs of layers 1 to 4 |
| `crates/krummi/src/table/stats.rs:17-25` [K] | `WHOLE = 30_000`, `FREQUENT = 10`, `BUCKETS = 100` (equi-depth), histogram bounds shortened to 64 bytes | Only 10 frequent values per column: the main source of error for skewed joins (*Risks*) |
| `crates/krummi/src/table/stats.rs:220-228` [K] | Distinct values by Duj1 (Haas and Stokes), clamped to [seen, rows] | The distinct counts the join formula divides by |
| `crates/krummi/src/table/estimate.rs:651-699` [K] | `fraction`: a frequent value's fraction, else `(1 − nulls − large − Σfrequent) / max(distinct − |frequent|, 1)`; ranges from frequent values and buckets | Layer 2 reuses the equality branch for the fraction of a value that is not frequent |
| PRD 7.3, ST2, ST3, ST5 [K] | Estimates never guess: missing statistics sample synchronously, stale ones are used and refreshed in the background | A join estimate never guesses either; it inherits staleness from its inputs |
| PRD 7.3, ST17, ST18 [K] | Per index prefix, distinct and frequent combinations; equalities on several columns combine as `f₁·f₂^(1/4)·f₃^(1/16)·f₄^(1/64)`, with at most 1 row when a whole unique key is given | Layer 3 reuses the prefixes and the backoff; layer 1 reuses the unique-key rule |
| PRD 7.3, user's choice [K] | «prefiero sobrestimación» | Requirement R2 |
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
| Cai, Balazinska and Suciu, "Pessimistic Cardinality Estimation", SIGMOD 2019; SafeBound, SIGMOD 2023 [L] | Compute guaranteed upper bounds from degree statistics (how many rows share a value) instead of estimates | Layer 4: the most frequent value's fraction is a degree statistic Krummi already has |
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

## Notation

For a table `R` with `N_R` rows and a join column `a`:

- `n_R` its null fraction, `l_R` its large-value fraction (ST1), `d_R` its distinct values that are not null.
- `F_R` its frequent values, each `v` with its fraction `f_R(v)` of the table's rows.
- `rest_R = 1 − n_R − l_R − Σ f_R(v)`: the fraction of rows holding a value that is neither null, large nor frequent.
- `o_R = max(d_R − |F_R|, 1)`: the number of values that are not frequent.
- `u_R = rest_R / o_R`: the fraction of one value that is not frequent. This is the equality branch of `fraction`
  (`estimate.rs:651-699`), and the implementation reuses it.

`R'` is `R` after its own filters, with `N_R'` rows from today's estimate. A join's selectivity `sel` is a fraction
of the cross product, so the estimate is `N_R'·N_S'·sel'`, where `sel'` is computed from the statistics of `R'` and `S'`.

## Layer 1: a side covers a unique key

When the join columns of `S` cover the whole primary key of `S` or the whole key of one of its unique indexes, each
row of `R'` matches at most one row of `S` [K: the same rule as ST2's and ST18's unique cap]:

```text
rows = N_R' · (1 − n_R − l_R) · c · s_S
```

- `c` is the containment, the fraction of `R`'s values that exist in `S`. Without foreign keys it is not known;
  R2 sets it to 1 unless the histograms show disjoint ranges (question 1).
- `s_S` is the fraction of `S`'s rows that pass `S`'s filters, assuming that the filter does not prefer the rows that
  are matched (independence; layer 5 measures it).
- The bound is `N_R'`, and it is exact: no row can produce more than one.

The general formula of layer 2 gives the same result when `S` is unique (`d_S = N_S`, `u_S = 1/N_S`), so layer 1 is
not a special case of the arithmetic: it is a shortcut that skips the frequent values and gives an exact bound. It
covers the most common join of an application, a row joined to the row it refers to, and it needs no foreign key:
the reference ends at a primary key or a unique index.

## Layer 2: a general equijoin on one column

The selectivity of `R.a = S.b` sums four parts:

```text
sel = Σ_{v ∈ F_R ∩ F_S} f_R(v)·f_S(v)        frequent on both sides: exact products
    + Σ_{v ∈ F_R \ F_S} f_R(v)·g_S            frequent only in R, against an ordinary value of S
    + Σ_{v ∈ F_S \ F_R} f_S(v)·g_R            frequent only in S, against an ordinary value of R
    + rest_R·rest_S / max(o_R, o_S)           ordinary values on both sides, under containment
```

- `g_S = min(u_S, min_{w ∈ F_S} f_S(w))` when `F_S` is full (it holds `FREQUENT` values): a value that is not among
  `S`'s frequent values cannot be more frequent than the least frequent of them. When `F_S` is not full, the table
  showed fewer distinct values than the list holds, and `g_S = u_S`.
- The second and third terms assume that a value frequent in one side exists in the other (containment, R2).
- The last term matches `min(o_R, o_S)` ordinary values, each contributing `u_R·u_S`.
- Nulls and large values are left out: nulls never match, and large values are rare by construction (ST1). The bound
  counts large values as matching once each.

On uniform data with no frequent values it reduces to the textbook formula
`(1 − n_R)(1 − n_S) / max(d_R, d_S)` [I]. On a table read whole with no more distinct values than `FREQUENT`, all
values are frequent with exact fractions (`stats.rs:231-238`), the last three terms vanish, and the estimate is exact.
The tests use both facts.

**Values compared in the join's domain.** Matching frequent values compares statistics values, so they must be
compared as the join compares them. Columns of the same type and collation compare their stored forms; a `ci` or
`ci_ai` column keeps folded forms in its statistics (PRD 7.7, IC7, IC8) [K], which match only another column of the
same collation. When the two columns differ in type or collation and 17.9 allows the join at all, the frequent lists
are not matched and the estimate uses only the last term over all non-null values. This is safe, never wrong in
direction: it loses precision, not correctness.

**Filters on the join column.** When `R`'s own filter is on `a` (an equality, a range, an `IN`), `R'`'s statistics of
`a` are cut to the filter: frequent values outside it are removed, `rest` becomes the histogram's fraction inside the
filter minus the frequent values in it, and `d` scales with `rest` [I].

**Filters on other columns.** The distribution of `a` is assumed unchanged (independence), but its distinct count
shrinks. With a filter that keeps a fraction `s` of the rows and `N/d` rows per value, a value survives with
probability `1 − (1 − s)^(N/d)` [I], so:

```text
d' = d · (1 − (1 − s)^(N/d)),   clamped to [1, N·s]
```

PostgreSQL applies a similar correction with Dell'Era's formula [L]. Frequent fractions keep their share of `R'`.

## Layer 3: joins on several columns

`R.a₁ = S.b₁ AND R.a₂ = S.b₂` cannot multiply the per-column selectivities without assuming that `a₁` and `a₂` are
independent, which underestimates the usual case of a compound key [I].

- When a side's join columns are, in some order, a prefix of one of its indexes, that side uses the prefix's distinct
  and frequent combinations (ST17) as if they were one column, and layer 2 runs over combinations.
- Otherwise the columns form groups as in ST18 (largest covering prefix first) and the group selectivities combine
  with ST18's backoff `sel₁·sel₂^(1/4)·sel₃^(1/16)·sel₄^(1/64)`, smallest first. This is the policy the user already
  chose for single tables, and it overestimates by design.
- When the columns of one side cover a whole unique key, layer 1 applies.

## Layer 4: upper bounds and robust choices

Every estimate carries a bound from the largest frequency on each side:

```text
bound = min( N_R'·m_S·N_S , N_S'·m_R·N_R , N_R'·N_S' )
```

`m_S` is the largest fraction of one value of `S.b`: the first frequent value's fraction, or `g_S` when `F_S` is empty.
Each row of `R'` matches at most `m_S·N_S` rows of `S` [I]; this is the degree bound of pessimistic estimation [L],
from a statistic Krummi already keeps.

The bound is exact for layer 1 and for tables read whole. For sampled tables it is a soft bound, because the largest
frequency itself comes from a sample, so the code never relies on it for correctness, only for choosing plans.

How the planner uses it (question 2):

1. Cost every candidate plan at the estimate, as today.
2. Also cost it at the bound.
3. Among the plans whose cost at the bound is within `K×` the best cost at the bound, choose the cheapest at the
   estimate.

This removes the plans whose cost explodes when the estimate is too low: a nested loop whose inner side is a full scan,
or a hash join that builds on the side estimated small. It leaves the choice to the estimate when the bound and the
estimate agree. The bound of a join result feeds the next join's bound, so the guard keeps working across several
joins.

The confidence of a join estimate is the weakest of its inputs (document 4: `Exact`, `Histogram`), lowered to the
next level when it used an assumption that the bound does not cover (containment for values frequent on one side
only). Explain shows the estimate, the bound and the confidence for each join (question 6).

## Several joins

**One estimate per set.** The rows of a set of tables `X` are estimated once, when the enumerator first meets `X`, and
memoized for the rest of the planning, as PostgreSQL does for its join relations [L]. To keep the result independent of
the enumeration order (R5), the split used is canonical, fixed by `X` alone: for example, the table of `X` that comes
last in the query joined to the rest. Every order that produces `X` then sees the same rows.

**Statistics of a join result.** A join result is the input of the next join, so it needs the statistics layer 2 reads:

- its rows are the estimate;
- the join columns have `d = min(d_R', d_S')`, and frequent values with fractions `f_R(v)·f_S(v) / sel`;
- every other column keeps its table's statistics with `d` clamped to the new rows by the formula of layer 2.

**Equivalence classes.** `R.a = S.b AND S.b = T.c` puts `a`, `b`, `c` in one class. The estimate of `{R, S, T}` uses
the class once, with the smallest distinct count among its columns, not one selectivity per predicate. Otherwise the
transitive predicate counts twice and underestimates [I].

**Outer, semi and anti joins**, from the inner estimate `I`:

- `LEFT`: `max(I, N_R')`.
- `FULL`: `I` plus the unmatched rows of each side.
- Semi join (`EXISTS`, `IN`): `N_R' · (1 − n_R) · p`, with `p` the fraction of `R`'s values that exist in `S`. That is
  1 for frequent values of `R` found in `F_S`, `min(1, o_S / o_R)` for the rest (containment).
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
  dominates. Values in `F` are estimated exactly with layer 2's products; the sample covers the rest.
- **Bottom-k instead of a fixed `p`.** Each sample keeps the rows of the `k` values with the smallest hash, and its own
  `p` is the `k`-th hash. Two samples are joined after cutting both to `min(p_R, p_S)`, which is possible because the
  rule of selection is the same.
- **Maintenance without resampling.** On insert, a row enters the sample when `h(key)` is below `p`; on delete, it
  leaves. The sample stays exact under writes, unlike a random sample. The cost is one hash and, rarely, one write per
  row written.
- **Canonical hashing.** `h` runs over the value in the join's domain: the folded form for `ci` and `ci_ai`, one
  numeric form for numeric types that 17.9 allows to join. Two equal values with different hashes would bias the
  estimate silently.
- **What a sample row holds.** The key and the columns that filters use. To bound its size, it holds the indexed
  columns of the table and caps its bytes per row (question 4).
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
| 2 | O(\|F_R\| + \|F_S\|), at most 20 comparisons, plus a distinct correction per filtered side | None | None |
| 3 | As 2, over combinations | None | None |
| 4 | Each candidate plan costed twice | None | None |
| 5 | One join of two samples, O(k) rows | `k` rows per sampled column, with their filter columns | A hash per row written to a sampled column; a sample write when it falls below `p` |

Layers 1 to 4 are arithmetic over statistics that are already decoded once per read transaction (commit `fb14c1a0`)
[K].

## Risks

- **Only 10 frequent values.** A skewed key (Zipf) has heavy values beyond the tenth, which the uniformity of the rest
  underestimates. The bound covers them only through the least frequent value of the list. The experiments measure it
  before `FREQUENT` changes (question 3).
- **The soft bound.** For sampled tables the largest frequency comes from a sample; a value much more frequent than
  the sample showed breaks the bound. Correctness never depends on it.
- **Independence between filters and keys.** Not measured by layers 1 to 4, in either direction. Layer 5 exists for
  it.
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
4. **Correlated sampling** (only if 1 shows filtered joins outside the 4× band): q-error against `k`, build time, and
   the overhead on the insert bench loads of PRD 7.1 with one sampled column.

## Tests and acceptance criteria

- **Layer 1.** Two tables, `S` with a primary key, every value of `R.a` present in `S`, no filters: the estimate equals
  the actual join size within 10⁻⁹ relative, and the bound equals `N_R`.
- **Layer 2, exact on few values.** Two tables read whole, each with at most `FREQUENT` distinct values: the estimate
  equals the actual join size within 10⁻⁹ relative.
- **Layer 2, uniform.** Two tables read whole with uniform keys and no frequent values: the estimate equals
  `N_R·N_S·(1 − n_R)(1 − n_S) / max(d_R, d_S)` within 10⁻⁹.
- **Different collations.** A `binary` column joined to a `ci` column does not match frequent lists; the estimate
  equals the last term over all non-null values.
- **Layer 3.** A two-column join whose columns are an index prefix uses the prefix's distinct combinations: for keys
  perfectly correlated, the estimate equals the actual size, where per-column multiplication would be `d` times lower.
- **Layer 4.** For tables read whole, the actual size never exceeds the bound, over the skewed benchmark's tables.
- **Order independence.** `(R ⋈ S) ⋈ T` and `R ⋈ (S ⋈ T)` report the same estimate for `{R, S, T}` in explain.
- **Never guess.** A join of a table without statistics samples it (ST3) before estimating; no default appears.

## Requirements for module 17 (17.9)

What 17.9's PRD takes from this document, so that later layers need no redesign:

1. The estimate of a join is memoized per set of tables, from a canonical split.
2. Explain shows, per join, the estimate, the bound and the confidence.
3. The join estimate counts against the planning budget as *Several joins* says.
4. The cost model can cost a plan at a given number of rows, not only at the estimate, so that layer 4 costs it at the
   bound.
5. Join columns are compared in one domain (type and collation), which also fixes the canonical form layer 5 hashes.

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

## Sources

Repository: `docs/prd/krummi/tables/tables-statistics.prd.md` (ST1-ST5, ST13, ST17, ST18);
`docs/prd/krummi/tables/tables-collation.prd.md` (IC7, IC8); `docs/prd/krummi/queries/queries.prd.md` (17.9, 17.10);
`docs/prd/krummi/tables/tables.prd.md` (foreign keys out of scope); `04-query-tree-and-planner.md` (estimation steps,
annotation of 2026-11-19); `08-execution-plans.md` (join operators); `11-query-contract-reconciliation.md` (§2.5, P4);
`15-query-profile-and-tuning.md` (estimate feedback); `crates/krummi/src/table/stats.rs`;
`crates/krummi/src/table/estimate.rs`; `crates/krummi/src/query/plan.rs`.

External, from knowledge, not fetched: PostgreSQL `src/backend/utils/adt/selfuncs.c` (`eqjoinsel`,
`estimate_num_groups`) ; Microsoft, "Cardinality Estimation (SQL Server)" ; Bruno and Chaudhuri, "Exploiting
Statistics on Query Expressions for Optimization", SIGMOD 2002 ; IBM DB2, "Statistical views" ; Oracle, "Dynamic
Statistics" and "SQL Plan Directives" ; Ebergen, "Join Order Optimization with (Almost) No Statistics", CWI, 2022 ;
Leis et al., "How Good Are Query Optimizers, Really?", VLDB 2015 ; Leis et al., "Cardinality Estimation Done Right:
Index-Based Join Sampling", CIDR 2017 ; Cai, Balazinska and Suciu, "Pessimistic Cardinality Estimation: Tighter Upper
Bounds for Intermediate Join Cardinalities", SIGMOD 2019 ; Deeds, Suciu and Balazinska, "SafeBound: A Practical System
for Generating Cardinality Bounds", SIGMOD 2023 ; Acharya, Gibbons, Poosala and Ramaswamy, "Join Synopses for
Approximate Query Answering", SIGMOD 1999 ; Vengerov, Menck, Zaït and Chakkappen, "Join Size Estimation Subject to
Filter Conditions", VLDB 2015 ; Alon, Gibbons, Matias and Szegedy, "Tracking Join and Self-Join Sizes in Limited
Storage", PODS 1999 ; Yang et al., "NeuroCard: One Cardinality Estimator for All Tables", VLDB 2021.
