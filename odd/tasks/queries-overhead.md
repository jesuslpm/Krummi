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
| T0 | S1, S5 | inline | pending | |
| T1 | S2, S6 | inline | pending | |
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
