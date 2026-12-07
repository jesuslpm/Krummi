# Resolutions: PRD review of queries-plans-explain v1.2

Report: [2026-12-07-prd-02.md](2026-12-07-prd-02.md).

## 2026-12-07

Version 1.2 of the PRD renames the `in_list` budget to `max_lookup_points` (PE26). The user asked for it on
2026-12-07: "vaya nombre más malo in_list suena a condición IN". When asked, they chose the name
"max_lookup_points" and "Cambio limpio". Codex reviewed the whole PRD, not only the amendment. It found the rename
consistent ("Other review conclusions", *Budget rename*) and raised one finding that has been in the PRD since v1.0.

Review record: [2026-12-07-prd-02.md](2026-12-07-prd-02.md), wrapper status `findings`, threadId
`01a24feb-1be6-74d1-be4d-2ed2bd0a27dc`.

| Role | Model | Effort |
|---|---|---|
| Coordinator | `gpt-6.1-sol` | `high` |
| Reviewer `krummi-review` | `gpt-6.1-sol` | `high` |
| Reviewer `krummi-review-critical` | `gpt-6-astra` | `xhigh` |

### R1 — major: Generated explanations can exceed the hard JSON nesting ceiling

- **Disposition:** fixed, after a product decision.
- **Evidence the finding holds:**
  - The reader's ceiling is 128 levels counting the innermost value, so at most 127 nested containers
    (`crates/krummi-query/src/json.rs:82`).
  - PRD 17.1 fixes that ceiling as a ceiling, not a budget (`queries-single-table.prd.md:103`).
  - A plan of 127 containers is valid, and `explain/1` nests it one level deeper under `plan`.
- **Decision:** the user was asked which rule should apply, with three options: explaining fails, a lower ceiling for
  plans, or writing the explanation anyway. The user chose "Explicar falla".
- **Fix:**
  - New PE27: explaining fails with `too_deep`, in any of its three ways and without executing anything, when the
    `explain/1` document would pass the JSON nesting ceiling. `path` is the path of the first value of the explanation
    that would pass it.
  - A new row in *Validaciones y mensajes*.
  - AC-PE1 adds the boundary case. A plan of 127 containers (124 operators, with `depth` at 128) is prepared and
    executed, and explaining it fails with `too_deep`. The plan of 126 containers is explained, rewritten with the same
    bytes and converted to text.
  - CS4 is annotated in the root PRD and in the PRD's own list of annotations.
- **Artifact versions** (uncommitted working tree, SHA-256 of the bytes):

  | File | SHA-256 |
  |---|---|
  | `docs/prd/krummi/queries/queries-plans-explain.prd.md` | `f1d65af13d52c85eb384592f60ef6d5dee1fe456aacd550b6f7c5303f2d93eb9` |
  | `docs/prd/krummi/queries/queries.prd.md` | `661feea7781e595c301a7967930e0bc54c45ff018e5c760fd1556112c09b7919` |
  | `docs/prd/krummi/queries/queries-single-table.prd.md` | `e13e54be66dd87ab1a5827bd52b7b10cf5751b3c8b31c1582e442eff295bc1a0` |

- **Status:** claimed fixed, unverified until a follow-up review.

The English translation stays at v1.1 until the PRD is final; that is step 6 of the `prd` skill. Codex recorded this as
pending translation, not as a finding.

## 2026-12-07 (verification)

Review record: [2026-12-07-prd-03.md](2026-12-07-prd-03.md), wrapper status `approved`, threadId
`01a24ffd-0b12-7c70-8af5-ffef088f8ba0`. Telemetry: coordinator `gpt-6.1-sol` with `high` effort, reviewer
`krummi-review` on `gpt-6.1-sol` with `high` effort. Verdict quoted: "Ready for implementation within the requested
follow-up scope."

- R1: "verified resolved at the requirements level".
- No finding open, no open question. The loop ends after two rounds.
