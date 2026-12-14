# Vector kernels PRD review resolutions

Resolutions of [2026-12-14-prd.md](2026-12-14-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-14

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/tables/tables-vector-kernels.prd.md`:
  `535edcf457512a8287b3090ec5d30ade14b5ef977a54ee88f9fd0f1c52f23804`

### R1 — minor: NV10 misleadingly suggests that a missed overhead threshold blocks closure

- Disposition: fixed.
- Fix: NV10 now says a confirmed W38 or W39 regression «no impide cerrar el PRD, tampoco si incumple su umbral de
  0,80, que sigue K13 (CS14: se convierte en un cambio aparte)», which keeps the CS14/K13 closure rule.
- Status: claimed fixed, unverified until a follow-up review.

Review record: [2026-12-14-prd.md](2026-12-14-prd.md), wrapper status `findings`, `threadId`
`01a273a9-50cc-7ba3-9009-02ebc29e99f8`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

## 2026-12-14 (verification)

Follow-up [2026-12-14-prd-02.md](2026-12-14-prd-02.md), wrapper status `approved`, verdict "Ready for
implementation within the requested follow-up scope. R1 is verified resolved; no findings remain open.",
`threadId` `01a273ae-53e4-7e41-a8ab-3c6a34466292`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review` `gpt-6.1-sol` / `high`. Outcomes:

- R1: verified resolved.

The loop ends after two rounds with no open finding.
