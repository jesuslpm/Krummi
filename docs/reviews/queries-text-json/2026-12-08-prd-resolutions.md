# Queries text and JSON PRD review resolutions

Resolutions of [2026-12-08-prd.md](2026-12-08-prd.md). Append-only: each update is dated and keeps the earlier
ones. A claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-08

Artifact versions after the fixes (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-text-json.prd.md`: `d9a02e7744e260fe5558c646e43dc1b685302a9dc95d0fd7469e0a2f9ea9ea23`

### R1 — blocker: LIKE confidence without values has incompatible requirements

- Disposition: fixed.
- Fix: AC-TJ12 no longer asks for `"average"` on a `like` without wildcards explained without values. Every `like`
  explained without values is `"upper_bound"`, because its pattern is not known, as TJ15 already said.
- Status: claimed fixed, unverified until a follow-up review.

### R2 — blocker: mandatory D1 presence contradicts the row-size fallback

- Disposition: fixed.
- Fix: TJ24 now says a value carries its index when it has a container over the threshold **and** the text with
  its index fits the row; otherwise it is stored without it. AC-TJ16 carries the same exception and adds the
  boundary case: the largest value that fits a row (the 7.5 test) has a container over 256 bytes, is stored without
  the index and reads the same.
- Status: claimed fixed, unverified until a follow-up review.

### R3 — major: multientry key equality and redundancy are not defined

- Disposition: pending.
- Reason: it is a product decision (which schemas can be created and which errors they get). It goes to the user.
- Status: pending.

### R4 — minor: exists reports an expected range that includes its rejected input

- Disposition: fixed.
- Fix: TJ18 gives `expected` «de 1 a 128 pasos» for every `path` and for the `elem` of an `exists`, and «de 0 a 128
  pasos» only for an `elem` that is not of an `exists`.
- Status: claimed fixed, unverified until a follow-up review.

Review record: [2026-12-08-prd.md](2026-12-08-prd.md), wrapper status `findings`, threadId
`01a2543e-8a18-7a63-8e51-4b89e6eb4c2d`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`.

## 2026-12-08 (user decision on R3)

Artifact versions after the change (uncommitted working tree, SHA-256 of the bytes):

- `docs/prd/krummi/queries/queries-text-json.prd.md`: `9cab93a754290f018e14db481e49150f40bd9c51940e9b07e3f803c89bd0d537`

### R3 — major: multientry key equality and redundancy are not defined

- Disposition: fixed, after the user's decision «Clave completa (Recomendado)».
- Fix: TJ16 says that, for IX3's duplicate-key and redundancy rules, a multi-entry index's key is the complete key:
  its ordinary columns and its whole `elements` part (column, path, and each property with its `read`, direction
  and nulls). Two indexes have the same key only when all of that matches, and the second fails with IX3's error for
  a key equal to another index's. A multi-entry index is never redundant with the primary key or one of its
  prefixes. The IX3 annotation says the same.
- Status: claimed fixed, unverified until a follow-up review.

## 2026-12-08 (verification)

Follow-up report: [2026-12-08-prd-02.md](2026-12-08-prd-02.md), wrapper status `approved`, threadId
`01a25447-de7c-7943-8f36-507a6cc2fbaf`; telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer
`krummi-review-critical` `gpt-6-astra` / `xhigh`. Reviewed bytes: SHA-256
`9cab93a754290f018e14db481e49150f40bd9c51940e9b07e3f803c89bd0d537`.

- R1: «Verified resolved (original severity: blocker)».
- R2: «Verified resolved (original severity: blocker, conditional on D1)».
- R3: «Verified resolved (original severity: major)».
- R4: «Verified resolved (original severity: minor)».

Verdict, quoted: «Ready for implementation within the requested follow-up scope: R1–R4 are verified resolved.»
