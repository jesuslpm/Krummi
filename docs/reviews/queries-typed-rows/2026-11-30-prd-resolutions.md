# Typed reads PRD review resolutions

Resolutions of [2026-11-30-prd.md](2026-11-30-prd.md). Append-only: each update is dated and keeps the earlier ones. A
claimed fix stays unverified until a follow-up review confirms it.

## 2026-11-30

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-typed-rows.prd.md`: `af293edee9d3ca2ae687f8b3eaed0170b8bb8b92c30c5ab8733eeebe13c15e3d`
- `docs/prd/krummi/tables/tables-projection.prd.md`: `586d12986835267e12be7fcd7c0fe6f182d936603b873a8d928e8f8ad4082f41`
- `docs/prd/krummi/tables/tables-projection.prd.en.md`: `5cddf789950b485d8c681dc4bbf51435a82ff4b1a34efc007d8000a47b4737f4`
- `docs/prd/krummi/queries/queries-single-table.prd.md`: `77b8b36c0479ea56601b9f20e00164863cd16776111d1bf673482d3ccc594c6a`
- `docs/prd/krummi/queries/queries-single-table.prd.en.md`: `fa9d7e4db0edf953c8d372993c29b9711209dd26b6698c47f94f5a30c36e990f`
- `docs/prd/krummi/benchmark/benchmark.prd.md`: `7a886900f33164c8e1d0ef1747d9253f47b985c4103d20001d89d3363fb6efa3`
- `docs/prd/krummi/benchmark/benchmark.prd.en.md`: `60bf5d5dae9f04cdf47db4b12ecec78f7fb877d20450a29f2e53840fbddc4de3`
- `docs/prd/krummi/trees/trees.prd.md`: `69eee13d0a9585897375246f8e0c8185e8eff07d410192ad4ecb873a0f74e2d3`
- `docs/prd/krummi/trees/trees.prd.en.md`: `c7e1d228266102f161cd918f2ef056cd759c206ab82c47e4812d8cbc51f5fe57`
- `docs/prd/krummi/transactions/transactions.prd.md`: `e4df664b8a14dec4c3172e7d602067b569b39b966b8fd4ae58d6117dc8b97ff7`
- `docs/prd/krummi/transactions/transactions.prd.en.md`: `4fa949c9adefd5d3d7abc20007cb7ffeca8baeb4375f29e03feb0413b0e34f64`

### R1 — blocker: AC-LT1 requires a schema that cannot be created

- Disposition: fixed.
- Fix: AC-LT1 now asks for "una columna fuera de la clave de cada tipo de LT2, una que admite nulos y otra que no de
  cada uno, y una clave con columnas de los tipos que la clave admite (E5, JS1)", so the key has only non-nullable
  columns of orderable types; E5 and JS1 are added to *Referencias*.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — major: AC-LT3 applies pointer equality to independently copied index keys

- Disposition: fixed.
- Fix: AC-LT3 now asserts memory identity only for "el texto y los bytes de la fila de la tabla y de las columnas
  incluidas de la entrada", and for the key of the entry, an aggregate and what was spilled only that they "son iguales
  a los del valor dinámico y no señalan la página".
- Status: claimed fixed, unverified until a follow-up review.

### R3 — minor: The declared annotations have not been added to the affected PRDs

- Disposition: fixed.
- Fix: annotations of 2026-11-30 added, before the heading that follows each decision table, to the projections (PY2,
  PY3, *Validaciones y mensajes*, *Fuera de alcance*, PY7), single-table queries (CU9, CU15, *Salida*, *Validaciones y
  mensajes*, CU22), benchmark (K7), trees (B7) and transactions (T11) PRDs, and to each one's English translation,
  marked Spanish authoritative.
- Status: claimed fixed, unverified until a follow-up review.

Review record: [2026-11-30-prd.md](2026-11-30-prd.md), wrapper status `findings`, thread
`01a22c37-a7d8-7b41-a585-6a3055a6c7ff`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

## 2026-11-30 (verification)

- Review record: [2026-11-30-prd-02.md](2026-11-30-prd-02.md), follow-up, wrapper status `approved`, thread
  `01a22c3d-f063-7e72-a098-a088d408a710`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
  `krummi-review-critical` `gpt-6-astra` / `xhigh`.
- Outcome quoted from the wrapper's verdict: "Ready for implementation within this follow-up scope. R1, R2 and R3 are
  verified resolved; no open findings remain."
