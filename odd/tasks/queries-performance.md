# queries-performance

Objective: try the three experiments of the Codex performance analysis of `a3354daa` on W34 and keep only those that pay.
Branch `feat/queries-single-table`, delivery `ask-on-risk`, runner `cargo test --workspace`; measurements on Kubuntu
through `scripts/runner/Invoke-Linux.ps1`. No PRD: optimization with no product change. Estimate 4 to 6 h; start
2026-12-03 17:25:43 UTC.

## Specs

Source: [docs/reviews/queries-performance/2026-12-03-code.md](../../docs/reviews/queries-performance/2026-12-03-code.md).

- **S1 (R1).** "Experiment with a private unit `Vacant` slot initialized directly in the vector, retaining the existing
  in-place refill for occupied slots." "No vacant row may become observable on end, filter rejection, error or
  cancellation. Preserve batch clearing and destruction of previously occupied slots, owned values and mixed-version
  rows."
- **S2 (R2).** "After the first successful row of an exact ordered stream, reserve enough room for the smaller of the
  remaining limit and the batch capacity, capped at a small size for the experiment." "A large requested limit,
  sparse results or an empty range must not trigger proportional speculative allocation."
- **S3 (R3, first variant).** "Select the concrete source outside the row loop and invoke one generic
  `fill_stream<S: Source>` per batch, initially specializing only the keyed stream." "Match once on that handle in the
  `Stage::Stream` arm. Move its existing fill loop unchanged into the generic helper." "Preserve one examined unit per
  W34 row and two per W35 result, deadline/cancellation precedence, the scan's error path, bounds and snapshot
  lifetimes. Retain fallbacks for reverse scans, writes, unions and intersections."
- **S4 (R3, second variant).** "In a **separate** variant, keep the first change and specialize the inner
  `Directed<ReadRows>` forward primary-key scan. Route other types and directions through the current fallback."
- **S5 (measurement).** "Compare isolated builds of the same revision and flags, alternating baseline and variant in
  the same Kubuntu runner session. Use fresh stores, six repetitions, at least three paired rounds of W34, then W35 and
  W33." "Require the total-cycle improvement to repeat beyond paired-run spread. Verify row counts, checksum equality,
  ordering and exact end/error behavior on each build." An experiment that does not pay is reverted.
- **S6 (closing).** Checks of `CLAUDE.md`, RDD on each work-unit commit, Codex cross review of the whole range, closing
  report.

Out of scope: the open product question of the report (a lending or visitor API, CU15), and any change to CU22.

## Tasks

| ID | Specs | Route | Status | Commit / evidence |
|---|---|---|---|---|
| T1 | S1 | inline | pending | |
| T2 | S2 | inline | pending | |
| T3 | S3 | inline | pending | |
| T4 | S4 | inline | pending | |
| T5 | S5 | inline | pending | |
| T6 | S6 | inline | pending | |

Route evidence: each unit is under about 100 changed lines in `crates/krummi/src/query`, and they depend on each
other's measurements, so no writer trigger fires.

## Log

- **L1 (user request, 2026-12-03).** To the proposal «¿Lo commiteo y preparo la corrida ODD con R1, R2 y el experimento
  de R3?», the user answered «Sí»; to the estimate «Entre 4 y 6 horas. ¿Arranco?», «Sí».
- **L2 (plan).** Codex's report committed in `bb9bc640`. Each W34 cursor starts with `rows: Vec::new()`
  (`cursor.rs:192`) and fills one batch of up to 256 rows (`limits.rs:81`) with a limit of 100, so every row takes a
  fresh slot. The three experiments are committed one by one and then measured together in one runner session
  against `bb9bc640`, each commit against its parent; one that does not pay is reverted.
