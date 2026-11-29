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
| T2 | S3, S6 | inline | pending | |
| T3 | S4, S6 | inline | pending | |
| T4 | S5, S6 | inline | pending | |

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
