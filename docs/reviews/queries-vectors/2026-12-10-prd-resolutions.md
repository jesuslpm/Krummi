# Vectors in queries PRD review resolutions

Resolutions of [2026-12-10-prd.md](2026-12-10-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-10

Review record: [2026-12-10-prd.md](2026-12-10-prd.md), wrapper status `violation` with `unexpectedChanges: ["refs"]`,
`threadId` `01a25f61-af28-7300-944b-ceb1d6f54885`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review` `gpt-6.1-sol` / `high`. The violation came from outside Codex: another session pushed `main` during
the run (`git reflog`: `refs/remotes/origin/main@{2026-12-10 09:58:00 +0000}: update by push`, while the run started at
09:56), and Codex's sandbox keeps `.git` read-only. The working tree had only the PRD and this report folder
untracked; nothing was reverted. The user accepted the round as valid: «Dala por válida y sigue con R1 y R2».

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-vectors.prd.md` (v0.4): `56db34cfe040625e131c390f74628cd07d7e5c2da9f8700eee6313ee50c2eccd`

### R1 — major: Comparison semantics are undefined when projection hides row identity

- Disposition: fixed, after a product decision.
- Decision: the user chose to judge the visible values, as PE16 does: «Los valores visibles (Recomendado)».
- Fix: VQ15 now says a result is admissible when some selection of `min(k, rows that pass)` **distinct** passing rows,
  in VQ5 order, projects one by one and in that order onto its rows, so a repetition or a swap that leaves the
  visible values unchanged is not distinguished from a valid result. It fixes how the first difference is found: a
  greedy pairing from position 0 with the first unpaired passing row later in VQ5 order whose projection is equal;
  `order` at the first unpaired position whose row is the projection of some passing row, else `row`. AC-VQ13 now
  tests the alterations with the key and the distance projected (`count`, `count`, `row`, `order`, `order`) and adds the
  case R1 names: with only an ambiguous column projected, a repetition or a swap is `"admissible"`.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — minor: The new vector-copy exception is missing from the ancestry annotation plan

- Disposition: fixed.
- Fix: *Salida* no longer attributes the copy of the vector column that `nearest` gives to the parent's *Salida*; it
  declares it as a new exception (the candidates are kept while searching, so their vectors cannot be lent from the
  store's pages) to the parent's *Salida* and AC-CS10 and to the root's D11 and AC20. *Anotaciones a otros PRD* now
  lists the parent's *Salida* and AC-CS10 and the root's D11 and AC20.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-10 (verification)

Review record: [2026-12-10-prd-02.md](2026-12-10-prd-02.md), wrapper status `approved`, `threadId`
`01a25f78-6be4-7e60-825f-74050ed117db`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review`
`gpt-6.1-sol` / `high`. Verdict: «Ready for implementation within the reviewed follow-up scope.»

- R1: «Verified resolved».
- R2: «Verified resolved».
