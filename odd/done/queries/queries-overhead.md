# Query overhead (W33–W35)

Objective: raise the ratios of W33, W34 and W35 to their direct operations (CU22's threshold of 0.80) without changing
query results. Branch `feat/queries-single-table` (user's choice, L2). Delivery: `ask-on-risk`. Runner: `cargo test
--workspace`; measurements and profiles only on Linux through `scripts/runner/Invoke-Linux.ps1`.

## Specs

- **S1 — Profile.** «sacar el perfil»: a full-size profile (1,000,000 rows) of W33 and W34, and of their direct
  references, on Linux, before step 1, to confirm where the time goes.
- **S2 — Step 1, projection in the plan.** «1», the accepted proposal: «La proyección en `Compiled` (W34, el 44 % del
  tiempo). La sentencia la prepara una sola vez, con las columnas que la consulta usa, y fuera de las plazas de la
  aplicación (CU13).» The rows read stay the same (`semantics.rs`, `random_plans.rs`).
- **S3 — Step 2, no replanning per execution.** «2», the accepted proposal: «Que cada ejecución no rehaga el plan (W33:
  21 % en `choose`, 13 % en `source`, más liberar esas estructuras). Lo que no depende de los valores pasa a
  `Compiled`: los candidatos ya filtrados, las plantillas de los rangos y la descripción de la fuente. Cada ejecución
  solo cambiaría los valores. Cuando el resultado es obvio, como una igualdad sobre toda la clave primaria, el
  planificador no tendría que estimar costos.» When values ask for another plan is left to the implementation
  (`queries.prd.md` § Dejado a la implementación).
- **S4 — Step 3, residual filter.** «3», the accepted proposal: «Quitar el filtro residual cuando el intervalo es
  exacto (W34, el 13 %). […] solo con una prueba de exactitud por cada conversión entre tipos de una familia y para
  los nulos de los índices.» Results stay admissible under every plan (CS7).
- **S5 — Where measurements run.** «Mediciones y perfilado solo en Linux con el runner de Kubuntu.»
- **S6 — Checks.** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`; RDD per slice; Codex cross review of the run's range; closing report.

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T0 | S1, S5 | inline | done | `bf19a8f`; profile L7 |
| T1 | S2, S6 | inline | done | tests 1,492 / 0 / 38 ignored (L6) |
| T2 | S3, S6 | inline | done | `b88fe0b`, `3673fd2`, `778ef5d`, `28f4c23`, `eff542b`, `6e0fdb4`, `fb14c1a` (L9–L16) |
| T3 | S4, S6 | inline | done | `dcebadc`; RDD fixes (L17–L19) |
| T4 | S5, S6 | inline | done | final measurement L20, Codex L25, report |

T4: final Linux measurement, Codex review, closing report and archive. Routes are inline: each step changes shared
code of one engine and depends on the previous one's measurement, so there are no independent parallel units.

## Log

- **L1** — 2026-11-29, the user's request: «Hazlo todo, sacar el perfil y 1, 2 y 3. Mediciones y perfilado solo en
  Linux con el runner de Kubuntu.»
- **L2** — 2026-11-29, where: «Esta misma rama» (the same branch `feat/queries-single-table`, with a new execution
  document, instead of a new worktree copy).
- **L3** — Estimate 5–9 h, given at 07:33:04 UTC; confirmed «Sí»; start 2026-11-29 07:33:29 UTC (`date -u`). No product
  question: when values ask for another plan is left to the implementation (`queries.prd.md:230`).
- **L4** — T0, `bf19a8f`: `query_overhead` takes `--solo <W33|W34|W35>` and `--repeticiones <n>`. The first profile
  (`work/runner/20261129T073501.263Z-bf19a8fddf23-run`) failed: the Linux machine has `kernel.perf_event_paranoid` 4,
  and `perf` needs 1 or lower (`docs/linux-runner.md`); changing it needs `sudo` there, asked of the user. The baseline
  profile runs later on `bf19a8f` itself, so step 1 starts meanwhile.
- **L5** — Baseline, Linux, `bf19a8f`, `query_overhead --completa` (1,000,000 rows,
  `work/runner/20261129T074222.211Z-bf19a8fddf23-run`): W33/W26 0.46, W34/W27 0.26, W35/W32 0.80.
- **L6** — T1 design: `RowColumns` (in `table::projection`) is a projection of every live column in schema order,
  prepared from the first row a compiled statement reads and never kept by the store (CU13); `Compiled.rows` holds it
  and `Columns::Table` carries it, so every table row of every execution is read through the prepared slots instead of
  `Reader::stored_value`, which parses the row's header for each value. A row of another schema falls back to its
  position. The type of a column cannot change (N3 of the tables PRD), so the plan of an older version keeps the
  column's type. New test `a_query_reads_the_rows_of_every_schema_version_as_their_positions` (statements.rs): rows of
  two versions (null, fixed and text defaults, a dropped and a renamed column, a two-column key) read by one statement
  in two transactions equal `get_row`; it passes, and fails when the constant default is read as null (a mutation,
  reverted).
- **L7** — T0 closed. After the user set `perf_event_paranoid` to 1, baseline profile on Linux, `bf19a8f`, frame
  pointers, 1,000,000 rows, `--solo` and 10 repetitions (`work/runner/20261129T075015.499Z-bf19a8fddf23-run`; stacks
  folded in `work/runner/20261129T075154.965Z-bf19a8fddf23-run`). Shares of the query side's samples:
  - W33 (`query_by_key` 13,412 samples, `read_by_key` 6,197): `execute` 40.2 % (`Statement::run` 37.2 %: `choose`
    13.9 %, of which the ranges' `Vec<Vec<Value>>` 3.75 % and `Keyed::clone` 1.5 %; `source` 4.0 %; `run` itself
    4.1 %; `QueryLimits::execution` 2.9 %; moves of large values about 5 %; the arguments' `Vec<Arg>` 1.7 %; the `in`
    lists 1.1 %; `Cursor::new` 1.5 %; `Instant::now` 1.0 %); `next_batch` 44.2 %, about the direct `get_row`;
    `query_checksum` 8.6 % against the direct checksum's 4.2 % of a path half as long.
  - W34 (`query_ranges` 17,259 samples, `read_ranges` 5,146): `Row::value` 44.1 % (7,610 samples against 3,110 for
    the whole direct checksum), the filter `Predicate::eval` 9.2 %, `KeyedScan::next` 25.0 % (the tree's `ReadRows`
    16.0 %).
  The order of the steps holds: step 1 targets W34's value reads, step 2 W33's `execute`, step 3 the filter.
- **L8** — T1 committed (`196f126`). RDD assess of `0e97d87..196f126`: `medium`, `under_budget` (pending, the last
  reviewed boundary stays `0e97d87`). Linux, `query_overhead --completa`
  (`work/runner/20261129T075638.593Z-196f126e5061-run`): W33/W26 0.47, W34/W27 0.31 (from 0.26), W35/W32 0.80. Profile
  of W34 at `196f126` (`work/runner/20261129T075844.447Z-196f126e5061-run`, 14,635 query samples against 4,849
  direct): `Row::value` 39.2 % (`Columns::value` itself 17.8 %, binding the row and choosing the access for each value;
  `key_value` of the ULID key 5.6 %; `from_utf8` 3.7 %, which every `Value::String` needs and a check-free read would
  need `unsafe` code that `krummi` does not allow, D12); the filter 11.5 %, mostly reading `id` again with `key_value`
  (8.2 %), which step 3 removes.
- **L9** — T2, `b88fe0b`: `Chosen` names its candidate by position instead of cloning its `Access`; the index name is
  an `Arc<str>`; when neither the test hook's list nor a forced alternative is asked for and the first keyed candidate
  is certainly the best for the values (no row, one row by its primary key, or the limit's rows in order with nothing
  left to filter), `choose` takes it without the ranges of the others, which is the candidate the full search takes
  first; a single prefix value is pushed in place; the arguments are not collected twice; the clock is read only for a
  deadline; the scan's path is shared; tables open as `Rc`. New hook `Statement::chosen_position`, checked in
  `random_plans.rs` against `considered` for the 10,000 queries; it fails when the fast path takes the first keyed
  candidate even when it is not certain (a mutation, reverted). Tests 1,492 / 0 / 38 ignored. Linux
  (`work/runner/20261129T080510.982Z-b88fe0b87639-run`): W33/W26 0.56 (from 0.47), W34/W27 0.30, W35/W32 0.82. The
  direct operation varies about 4 % between runs of the same code, about ±0.02 in a ratio. Profile of W33 at
  `b88fe0b` (`work/runner/20261129T081657.331Z-b88fe0b87639-run`, 10,252 query samples against 5,896 direct): the
  lookup is the same on both sides; of the rest, the plan (`choose`, mostly `ranges`, and `source`) 9.3 %, the
  execution's machinery about 17 % (`run` itself 5.0 %, `QueryLimits::execution` 3.1 %, `Cursor::new` 2.5 %, the
  arguments' copy 1.9 %, the `in` lists' vector 1.3 %, opening the table 1.0 %), the value reads about 8 % more than
  the direct checksum, the filter and the cursor's batch about 5 %.
- **L10** — 2026-11-29, the user: «Ese costo fijo parte del plan de ejecución? No podría el plan de ejecución estar
  mejor preparado para que ejecutarlo sea más barato?». Within S3 («Lo que no depende de los valores pasa a
  `Compiled`»), so done as T2's second part, `3673fd2`: the store's budgets are resolved once (`QueryShared`), the
  `in` lists' vector is not built without lists, the result's positions are an `Arc<[usize]>` shared by the cursors
  and the sort, and the spill place is built only for an execution that sorts.
- **L11** — `3673fd2`: tests 1,492 / 0 / 38 ignored; Linux (`work/runner/20261129T082015.161Z-3673fd23d56f-run`):
  W33/W26 0.59 (from 0.56), W34/W27 0.30, W35/W32 0.82.
- **L12** — 2026-11-29, the user: «Ya, la cuestión es que el camino óptimo unas veces no depende de los parámetros y otras
  veces sí. Por ejemplo SELECT c1, c2 FROM t WHERE c3 = @c3, si hay un índice con clave en c3 e incluye c1 y c2, siempre
  es mejor usar el índice que un table scan.» Asked to include it, the user: «¿Qué me recomendarías? el coste de crear
  el plan de ejecución subiría apreciablemente? o es barato para el beneficio que aporta»; after the recommendation
  (include it, measured with a covered query in `query_overhead`): «Sí, hazlo así». Done as T2's third part:
  - `778ef5d`: `query_overhead` times `id, n` of the row with each `n` of W26's order, which `ix_n`'s entries cover
    (`--solo cubierta`). Baseline, Linux (`work/runner/20261129T083737.304Z-778ef5df0142-run`): 217,835 rows/s, about
    4.6 µs an execution against W33's 1 µs.
  - `28f4c23`: `Candidates.covered` marks candidates that are only the full scan and an index's entries, with no sort
    and no limit. Then, with one prefix and planning budget left, `choose` takes the entries once the table has more
    than `LOOKUP / (ROW - ENTRY)` = 8 rows, without estimating: they cost `LOOKUP + n * ENTRY` with `n <= rows` against
    the full scan's `rows * ROW`, so the search chooses them for every estimate. With 8 rows or fewer, or without
    budget, the search runs as before. New test `an_equality_that_an_index_covers_reads_its_entries_unless_the_table_is_tiny`
    (planner.rs): 2,000 rows read the entries, 3 rows the full scan, the execution's choice equals the search's and every
    alternative agrees; it fails when the row condition is dropped (a mutation, reverted).
  - Linux, `28f4c23` (`work/runner/20261129T084021.294Z-28f4c23ceac1-run`): the covered query 735,398 rows/s (from
    217,835, 3.4 times; about 1.36 µs an execution instead of 4.6 µs, so the estimate it skips cost about 3.2 µs);
    W33/W26 0.59, W34/W27 0.30, W35/W32 0.83, unchanged within the noise.
- **L13** — 2026-11-29, the user: «Hay otras que tampoco dependen de valores de parámetros, por ejemplo: SELECT * FROM t
  WHERE email = ?, cuando hay un índice único sobre email, o cuando email es muy selectivo en todos los casos.» The
  planner ignores `SchemaIndex::unique`; the selective case depends on the data, not on a constraint, and the
  statistics give one estimate per value (`Estimate { rows, stale, joint }`), so the recommendation was the unique index
  rule and a profile of the estimate. The user: «Sí, hazlo así». Profile of the covered query at `778ef5d`
  (`work/runner/20261129T084509.992Z-778ef5df0142-run`): the estimate is 91.5 % of `execute`; in it
  `seen_statistics` reads and decodes the saved statistic (`stored_at` 37 %), `Shared::seen` 35 %, and freeing the
  decoded `ColumnStats` about 14 %. The user, on whether to do it here: «Aplica lo de las estadísticas también. Hay más,
  hacer un index scan y un predicado sobre un índice de cobertura es más barato que table scan y predicado. por ejemplo
  SELECT c1, c2 FROM t WHERE c3 = @c3 cuando tenemos un índice que c3 no está en la clave pero incluida y c1 y c2 están
  en la clave o incluida. Es más barato porque se tiene que escanear menos páginas siendo el índice más pequeño que la
  tabla (índice agrupado por clave primaria)». The planner already lists a covering index that constrains nothing
  (`plan.rs:417`, «entries (all)»), costed `LOOKUP + rows * ENTRY` without estimating, so it wins past 8 rows; a test
  pins it. The statistics change is mapped by a read-only explorer first (another module, with its own rules).
- **L14** — `28f4c23`: tests 1,493 / 0 / 38 ignored. `eff542b`: `Keyed.unique` and `Ranges.whole`; `is_certain`, which
  the fast path and the search share, counts as a point an equality with parameters on every key column of a unique
  index (at most one row, N7; a null parameter gives no range). New tests in planner.rs:
  `an_equality_on_a_unique_index_reads_it_without_estimating` (the full scan's cost stays unknown for the unique
  `email` and is estimated for the same values in `nick`; it fails without the rule, a mutation, reverted) and
  `a_filter_on_an_included_column_reads_the_covering_index_whole`. Explorer's map of the statistics (spot-checked at
  `estimate.rs:233-235`): each estimate walks the statistics tree, decodes the saved `ColumnStats` (about 110
  allocations) and wraps it in a new `Arc`; on equal counters the saved one is used, and it is freed at the end of the
  estimate. ST1 («each time it uses them it sees those of that moment») forbids caching memory's statistics; the
  saved ones a read sees never change. `fb14c1a`: `ReadTransaction` keeps the decoded saved statistics by table, root,
  emptying and target (`saved_statistics`), failures not kept; `newest` and `Shared::seen` take an `Arc`; the
  comparison with memory, the save request and the stale flag still run at every estimate; writes read as before. New
  test `st1_a_read_estimates_with_the_newest_statistics_at_each_use` (table_statistics/estimate.rs): one read estimates
  4,000 rows of `n = 7`, then those rows are deleted and analysed again, and the same read estimates fewer than 100; it
  fails when `newest` ignores newer statistics of memory (a mutation, reverted). Statistics tests 49 / 0. `6e0fdb4`:
  `query_overhead --solo estimada` times the whole row with each `n`, which `ix_n` does not cover, so its planner
  estimates at every execution.
- **L15** — Linux, before and after the statistics cache (`work/runner/20261129T085856.745Z-6e0fdb40d7af-run`,
  `work/runner/20261129T090127.670Z-fb14c1a00e8d-run`): the estimated query 215,934 → 486,398 rows/s (2.25 times,
  about 4.6 → 2.1 µs an execution); the covered one 769,496 → 775,753; W33/W26 0.58 → 0.60, W34/W27 0.30 → 0.30,
  W35/W32 0.82 → 0.82, within the noise.
- **L16** — `fb14c1a`: tests 1,496 / 0 / 38 ignored. The user asked why the cache is per transaction and not per store:
  the saved statistics' key cannot tell versions apart across commits (the statistics tree's root rarely changes on a
  save, `statistics.rs:807-811`), so a per-store cache needs a version or the writer's help. The user: «Las
  estadísticas en sí son aproximaciones y además están desfasadas en cuanto se hace una escritura que las afecta, sin
  embargo no se recalculan las estadísticas en cada escritura. Por tanto no tiene mucho sentido forzar aislamiento de
  estadísticas a nivel de transacción. ¿Qué opinas?.»; then «Sería ideal que todo el mundo viera las mismas
  estadísticas. El escritor de estadísticas invalida la caché a nivel de almacén de las estadísticas de la tabla en
  cuestión. Cuando alguien necesita estadísticas y no está en la caché obtiene las últimas estadísticas confirmadas
  aunque la trasacción empezara antes de confirmarse las últimas estadísticas. ¿Qué opinas de este enfoque?»; on the
  fill race: «Lo de la carrera creo que se solucionaría si la invalidas justo después de confirmar.» (it does not: a
  reader that read v1 before the commit can publish it after the invalidation; the writer publishing v2, or a
  tombstone, with readers inserting only into an empty entry closes it). Decision: «Sí, déjalo como cambio aparte y
  sigue con el paso 3» — store-wide statistics (amend ST1 and ST9 of the statistics PRD, Codex review, race tests) is
  a separate change, listed in the closing report.
- **L17** — `fb79579`: the ST1 test of `fb14c1a` failed `cargo clippy -D warnings` (a needless `drop` of a table
  handle); fixed in its own commit. T3, `dcebadc`: `Ranges.exact` says whether a path's prefix and bounds hold exactly
  the rows its consumed leaves make true for the values: every prefix and bounded column of a type whose key order and
  equality are the filter's (`exact_order`: the integers, the temporal types, `ulid`), the whole prefix used, no bound
  left out for the key size, and a bounded index column without nulls. `Chosen.filter` is false for a keyed path that
  consumes every leaf of the conjunction with exact ranges, and the cursor then skips the predicate. New tests in
  planner.rs: `a_range_on_an_index_column_with_nulls_keeps_the_filter` (four orders of an index on a nullable `i32`,
  bounds within and beyond its type) and `lists_past_the_planners_prefix_limit_keep_the_filter` (two lists of 1,000
  values on a two-column primary key). Mutations, each reverted: dropping the nulls condition fails the first (at first
  it did not: an `i64` column and parameter never drop a bound, so the test moved to an `i32` with bounds beyond it,
  the case `random_plans` found) and `random_plans`; dropping the whole-prefix condition fails the second; counting
  every type as exact fails no test, as a conservative exclusion keeps the filter, which is always correct.
- **L18** — Linux, `dcebadc` (`work/runner/20261129T093058.129Z-dcebadcf56dc-run`): W33/W26 0.59, W34/W27 0.32 (from
  0.30; 7.44 → 7.87 M rows/s, 6 %), W35/W32 0.84 (from 0.82); the covered query 818,444 rows/s (from 775,753), the
  estimated one 481,205 (unchanged, it reads rows through a non-unique index and keeps its filter only as the ranges
  require).
- **L19** — RDD of `0e97d87..dcebadc` (1,454 changed lines; lenses risk, resilience, readability, reliability; assess
  `high`, `high_risk`): approved, lineage `review-fdd65b0d073379f1`, acknowledged and burned. Findings and resolutions:
  - R2-doc-comment-reattached (WARNING): the ST1 test sat between AC-ST2's doc comment and its test; moved above it.
  - R2-covered-helper-misnamed (WARNING): `query_overhead`'s helper also runs the estimated query; renamed `by_n`, its
    errors name the load.
  - R2-control-start-invariant (SUGGESTION): `Control::new` took an optional start and `expect`ed it with a deadline;
    it now takes the deadline itself, computed by the caller.
  - R3-exactness-coverage (WARNING): no test showed that dropping the filter is safe for every type it allows; new
    `exact_ranges.rs`: every integer width, the temporal types and `ulid`, as primary key and as an index without
    nulls, `eq`, `ge`, `gt`, `le`, `lt` with parameters inside and outside the type, of another width and null, and an
    `in` list and a null list: every path gives the full scan's rows. It fails when strict bounds include their value
    (a mutation of `ranges`, reverted), an error the filter hid before step 3.
  - R3-covered-fastpath-stale-estimate (SUGGESTION): dismissed with evidence: `estimate_rows` clamps both fractions to
    1 (`plan.rs:965`, `plan.rs:978`), so `n <= rows` for any statistics, and both paths read the same `row_count`.
- **L20** — `3633da1`: the RDD fixes. Final measurement, Linux, `query_overhead --completa`
  (`work/runner/20261129T094620.159Z-3633da1db08c-run`): W33/W26 0.60 (baseline 0.46), W34/W27 0.31 (0.26), W35/W32
  0.83 (0.80); the covered query 761,471 rows/s (217,835 at `778ef5d`), the estimated one 474,252 (215,934 at
  `6e0fdb4`). The first RDD preflight of `dcebadc..3633da1` timed out (`operation_timeout`, `retry_safe`) while the
  Windows suite ran; retried after it.
- **L21** — RDD of `dcebadc..3633da1` (322 changed lines; lenses resilience, readability, reliability): approved,
  lineage `review-c7c40561d27a9ccf`, acknowledged and burned. Findings, all fixed in the next commit:
  R3-reference-path-not-proved-full-scan (WARNING: the test now asserts that path 0 is the full scan and filters);
  R3-filter-drop-not-asserted (`Considered.filtered`, a test hook field, says whether a path reads without the filter;
  the test requires one such path for every type, and fails when `exact_order` is always false, a mutation, reverted);
  R2-keyed-threshold-unexplained (the threshold replaced by a keyed path for every statement); R2-deadline-shadows-fn
  (`Control::new` computes the deadline from its budgets, so the two cannot drift); R2-case-doc-stale-field (fixed).
- **L22** — RDD of `3633da1..6aa2b31` (71 changed lines; lenses readability, reliability): approved, lineage `review-0297eb13d52c037c`,
  acknowledged and burned. R2-001 and R3-deadline-start-shifted (WARNING): folding the
  deadline into `Control::new` had moved its start after `compiled_for`, which may bind the statement again and read the
  catalog; it now starts right after the budgets resolve (`ExecutionBudgets::deadline`), before the binding, with only
  in-memory checks of the call before it, in AC-CU10's order (store, values, options, then catalog). Fixed in the next
  commit. R2-002 and R3-filtered-first-range-only (SUGGESTION): the execution and `Considered.filtered` now share
  `needs_filter` over a path's ranges, a keyed path's single one.
- **L23** — `957c3a5`: tests 1,499 / 0 / 38 ignored; fmt and clippy clean. RDD of `6aa2b31..957c3a5` (55 changed lines;
  readability, reliability): approved, lineage `review-0332e907d02e2d6f`, acknowledged and burned, suggestions only:
  R2-001 (the deadline and the budgets reach `Control::new` apart): accepted as is, folding them back reads the clock
  after the binding, which R3 of the previous round rejected; the local renamed `deadline`. R3-deadline-start-untested:
  new test `a_far_deadline_does_not_end_the_execution`; a deadline the clock cannot hold does not arise on Windows or
  Linux, whose `Instant` holds `u64::MAX` ms (a mutation to an unchecked add was not caught for that reason), and no
  deterministic test shows that rebinding time counts against the deadline without a waiting hook: left pending.
- **L24** — RDD of `957c3a5..65fee9e` (34 changed lines; readability, reliability): approved, lineage
  `review-98a57ba59d365fec`; two suggestions that the test's comment hid that the overflow branch stays uncovered:
  the comment now says so (`7c79366`). RDD of `65fee9e..7c79366` (5 lines, readability; assess `medium`,
  `under_budget`, reviewed by the closing rule): approved without findings, lineage `review-6a1823a844163019`. Every
  commit of the run has been through RDD.
- **L25** — Codex cross review of `0e97d87..3ee873a`, round 1:
  [2026-11-29-code.md](../../../docs/reviews/queries-overhead/2026-11-29-code.md), wrapper status `approved`, «Approved — no
  findings in the requested scope.»; resolutions in
  [2026-11-29-code-resolutions.md](../../../docs/reviews/queries-overhead/2026-11-29-code-resolutions.md). Its one
  formatting diagnostic, a blank line at the end of this document, is removed.
- **L26** — Closing report: [queries-overhead-report.md](queries-overhead-report.md).
