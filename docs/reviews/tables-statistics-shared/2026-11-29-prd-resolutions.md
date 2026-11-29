# Shared statistics PRD review resolutions

Resolutions of [2026-11-29-prd.md](2026-11-29-prd.md). Append-only: each update is dated and keeps the earlier ones.
A claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-29

Review record: [2026-11-29-prd.md](2026-11-29-prd.md), PRD at `a4255e8`, wrapper status `findings` (R1, R2 open, no open
questions, no unexpected changes), thread `01a2273f-f0de-7f50-9a4e-287d6476327c`. Telemetry:
- coordinator `gpt-6.1-sol` / `high`;
- reviewer `krummi-review-critical` (McClintock) `gpt-6-astra` / `xhigh`.

Verdict, quoted: «Ready for implementation, with two minor documentation corrections pending.»

Artifact version: the fix commit that follows `a4255e8` (consistency and evidence only; no product rule changed).

### R1 — Minor: Record EC5's error-recovery exception in the ancestor annotations

- Disposition: fixed.
- Fix: the context declares an exception to G6 and G12 of the root for the read of the saved statistics; EC5 states
  it, limited to that read (an estimate that samples with success does not fail; a statistics read and a failed
  sampling still fail with their class); the child's annotation list and the root's 2026-11-29 annotation record it;
  the references name G6 and G12.
- Status: claimed, unverified until a follow-up review.

### R2 — Minor: Qualify the starting-state claim about every estimating transaction

- Disposition: fixed.
- Fix: the starting state now says that each transaction with an estimate that needs statistics reads the saved ones
  at least once, and that an estimate on a table the transaction sees without rows gives zero without reading them
  (ST2), as `crates/krummi/src/table/estimate.rs:623` shows.
- Status: claimed, unverified until a follow-up review.

## 2026-11-29 (verification)

Review record: [2026-11-29-prd-02.md](2026-11-29-prd-02.md), follow-up of `a4255e8..83d3e84`, wrapper status `approved`,
thread `01a22745-0e9e-7540-b7b6-79c56543f0ef`. Telemetry:
- coordinator `gpt-6.1-sol` / `high`;
- reviewer `krummi-review` (Dirac) `gpt-6.1-sol` / `high`.

Verdict, quoted: «Ready for implementation; no open findings in the requested follow-up scope.»

- R1: «Verified resolved».
- R2: «Verified resolved».
