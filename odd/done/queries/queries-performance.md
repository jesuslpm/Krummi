# queries-performance

Objective: try the three experiments of the Codex performance analysis of `a3354daa` on W34 and keep only those that pay.
Branch `feat/queries-single-table`, delivery `ask-on-risk`, runner `cargo test --workspace`; measurements on Kubuntu
through `scripts/runner/Invoke-Linux.ps1`. No PRD: optimization with no product change. Estimate 4 to 6 h; start
2026-12-03 17:25:43 UTC.

## Specs

Source: [docs/reviews/queries-performance/2026-12-03-code.md](../../../docs/reviews/queries-performance/2026-12-03-code.md).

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
| T1 | S1 | inline | done | `c6197f26`; W34 −1.6 % (L4, L5) |
| T2 | S2 | inline | done | `d0a46606`, fix `fe59117d`; W34 −3.2 % over T1 (L5) |
| T3 | S3 | inline | dropped | `1f4493cf`, reverted in `505ddae4` (L4) |
| T4 | S4 | inline | dropped | not tried: T3 did not pay (L4) |
| T5 | S5 | inline | done | `work/runner/20261203T181204.709Z-fe59117df2a4-run` (L5) |
| T6 | S6 | inline | done | RDD L6, Codex L7, [closing report](queries-performance-report.md) |

Route evidence: each unit is under about 100 changed lines in `crates/krummi/src/query`, and they depend on each
other's measurements, so no writer trigger fires.

## Log

- **L1 (user request, 2026-12-03).** To the proposal «¿Lo commiteo y preparo la corrida ODD con R1, R2 y el experimento
  de R3?», the user answered «Sí»; to the estimate «Entre 4 y 6 horas. ¿Arranco?», «Sí».
- **L2 (plan).** Codex's report committed in `bb9bc640`. Each W34 cursor starts with `rows: Vec::new()`
  (`cursor.rs:192`) and fills one batch of up to 256 rows (`limits.rs:81`) with a limit of 100, so every row takes a
  fresh slot. The three experiments are committed one by one and then measured together in one runner session
  against `bb9bc640`, each commit against its parent; one that does not pay is reverted.
- **L3 (T1-T3).** T1 `c6197f26`: `RawRow::Vacant`, pushed for a fresh slot and used by `next_by_slot`; `Columns::value`
  has it unreachable; the batch is truncated at the last row filled, so a vacant slot never stays. T2 `d0a46606`: after
  the first row of the cursor's first batch, `reserve` of `min(remaining, batch_rows - 1, 255)`; default taken: a cap
  of 255 (the rest of a default batch, about 24 KB), not 100, so that it is not tuned to W34's limit; the batch's
  capacity is not part of any budget (no `capacity()` in `query/`). No test: the capacity is not observable through the
  public interface. T3 `1f4493cf`: `ExecSource { Keyed(Box<KeyedScan>), Other(Box<dyn Source>) }` from `plan::source`;
  the stream stage matches it once per batch and calls a generic `fill_stream` with the loop unchanged;
  `KeyedScan::next_into` `#[inline]`; sort and aggregate stages take `into_dyn()`. Each: fmt, clippy (own exit status)
  and `krummi-query` 121 passed. RDD assess of `bb9bc640..c6197f26`: medium, `under_budget`. T4 waits for T3's
  measurement: if removing the outer call does not pay, the inner one is not tried.
- **L4 (first measurement).** Kubuntu, `work/runner/20261203T174809.627Z-1f4493cf98f1-run` (two earlier attempts ended
  with status 141: `perf report`'s SIGPIPE under `pipefail`, in the auxiliary top report; tolerated). Query Mcycles,
  variants rotated in each round, six repetitions: W34 base 28,173 / 28,198 / 36,136 (an outlier), T1 28,105 / 27,549 /
  27,746, T2 27,180 / 26,890 / 26,828, T3 27,495 / 27,509 / 27,280; W35 base 187,613 / 187,198, T1 188,707 / 187,545, T2
  186,030 / 185,321, T3 185,912 / 186,473; W33 base 29,727 / 29,826, T1 29,733 / 29,524, T2 31,937 / 32,211, T3 33,189 /
  32,502. Direct sides within 13,364 to 14,316 (W27), 165,219 to 168,169 (W32), 18,453 to 19,025 (W26). T3 is slower
  than T2 in each of the three W34 rounds (1.2 to 2.3 %): reverted in `505ddae4`, and T4 is not tried. T2 made W33
  7.6 % slower: W33 has no limit, so `remaining` is `u64::MAX` and each lookup reserved 255 rows for one; fixed in
  `fe59117d` (reserve only for a cursor with a limit). fmt, clippy and `krummi-query` 121 passed at `fe59117d`; suite
  at `1f4493cf`: 1539 passed, 0 failed, 38 ignored. Re-measuring base, T1 and `fe59117d`.
- **L5 (second measurement).** Kubuntu, `work/runner/20261203T181204.709Z-fe59117df2a4-run`, base `bb9bc640`, T1
  `c6197f26` and `fe59117d` (T1 and the fixed T2), rotated in each round. Query Mcycles: W34 base 28,505 / 27,935 /
  28,291, T1 27,593 / 27,909 / 27,893 (−1.6 %, as in L4), `fe59117d` 26,999 / 26,841 / 26,869 (−4.7 % over the base,
  −3.2 % over T1; each round below the base's fastest); the direct W27 side 13,306 to 14,354 in all builds (same code),
  mean 13,807, so W34 ÷ W27 goes from about 0.49 to 0.51. W35 base 187,570 / 188,344, T1 187,427 / 187,963, `fe59117d`
  188,025 / 187,311: unchanged. W33 base 30,064 / 30,102 / 29,814, T1 29,604 / 29,851 / 30,477, `fe59117d` 29,662 /
  30,421 / 29,995: unchanged, so the fix removed T2's regression. Suite at `fe59117d`: 1539 passed, 0 failed, 38
  ignored. W1–W32 do not use `crate::query`, which is all these commits change (`git diff --stat bb9bc640..fe59117d`),
  so they are not re-measured.
- **L6 (RDD).** Range `bb9bc640..fe59117d` (T1, T2, T3, its revert and T2's fix), lenses resilience and reliability:
  approved, no findings, lineage `review-3bcfbfaad86f0c58`, acknowledged (authority burned).
- **L7 (Codex, code).** [Round 1](../../../docs/reviews/queries-performance/2026-12-03-code-02.md) of `bb9bc640..b870e566`:
  `approved`, no findings, no open questions; thread `01a23d2b-edbe-7620-813f-2402c1fb3a24`, coordinator and reviewer
  `gpt-6.1-sol` / `high`. It reran fmt, clippy and the workspace suite (passed). The loop ends after one round.
- **L8 (close).** Closing report: [queries-performance-report.md](queries-performance-report.md). Active 1 h 18 min
  against 4 to 6 h. Branch left unmerged and unpushed.
