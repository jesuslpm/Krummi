# Leaf split after the new entry PRD review resolutions

Resolutions of [2026-11-28-prd.md](2026-11-28-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-28

Review record: [2026-11-28-prd.md](2026-11-28-prd.md), wrapper status `violation` (`unexpectedChanges: ["refs"]`),
`threadId` `01a22354-7a9f-77b1-8bcc-5751b05a6dff`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`. The only changed ref was `refs/heads/feat/queries-single-table`,
moved to `3bbffdcf` at 18:06:11 by another session working on that branch during the run (started 18:04:22);
Codex's sandbox keeps `.git` read-only. The user accepted the round as valid on 2026-11-28.

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/trees/trees-split-after-new-entry.prd.md`: `d70edc23eb86ae4f1bb5d6887e19fcb090866b31e25a6d9442358ba2226eb4c9`
- `docs/prd/krummi/trees/trees.prd.md`: `8331e3e03e329cb3b99a8034c5f1c77bf2b1f8d5b601b95abf3ca31ef66d02a2` (unchanged)

### R1 — minor: Z4 incompletely describes existing merge triggers

- Disposition: fixed.
- Evidence: an insertion or replacement returns `underfull_or_done` (`crates/krummi-tree/src/lib.rs:1271`), and an
  underfull child goes to `merge_child` (`lib.rs:1193`), so merges also follow additions and changes.
- Fix: Z4 now ends "las fusiones siguen siendo las de hoy en cada escritura posterior de la hoja, al añadir,
  cambiar o quitar entradas", instead of restricting them to removals.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-11-28 (verification)

Review record: [2026-11-28-prd-02.md](2026-11-28-prd-02.md), wrapper status `approved`, `threadId`
`01a22399-034a-7c71-9c08-49697c1a509c`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

- R1: "verified resolved". Verdict: "Ready for implementation; no findings remain open in the requested follow-up
  scope."
