# queries-text-json

Objective: implement the text and JSON conditions PRD of the queries ([queries-text-json.prd.md](../../docs/prd/krummi/queries/queries-text-json.prd.md), v1.0, 17.3).
Branch `feat/queries-text-json`, delivery `ask-on-risk`, runner `cargo test --workspace`; measurements on Linux
(`scripts/runner/Invoke-Linux.ps1`, authorized by the user on 2026-12-08) and Windows. Estimate 18 to 30 h; start
2026-12-08 06:29:12 UTC.

## Specs

Each spec cites its PRD decisions and criteria by ID. The PRD's text is the authority: read it until *Referencias*,
with *Validaciones y mensajes*, *Salida*, *Fuera de alcance* and *Dejado a la implementación*. Every criterion below is
quoted by ID; its PRD wording is the acceptance test. The PRD inherits every rule of 17.1 (queries-single-table) and
17.2 (queries-plans-explain); the codes, phases and error object of CU19 and PE7 apply unchanged.

- **S1, text operations (TJ2, TJ3, TJ4, TJ12, TJ18; AC-TJ1, AC-TJ2).** `prefix` on `string`, `bytes` and string
  extractions; `like` with `%`, `_` and the fixed strict escape `\`; folded forms with the operand's collation; cost of
  `like` bounded by the product of the lengths; an invalid pattern fails with invalid value at admission, with
  `expected` «`\` seguido de `%`, `_` o `\`», also when explaining with values; the `like` step test hook (TJ22).
- **S2, JSON operands (TJ5, TJ6, TJ7, TJ8, TJ18; AC-TJ3, AC-TJ4).** `path` (1 to 128 steps, names or positions 0 to
  4294967295), `read` descriptors, extraction semantics (null, never an error), `exists`, the operations each extraction
  admits, `invalid_path`, `type_mismatch`, `unknown_member`, `missing_member`, `invalid_type`, `invalid_option`.
- **S3, JSON parameters and equality (TJ9, TJ10, TJ8; AC-TJ5).** `{"type":"json"}` params and `in` elements, embedded
  values, written in the JS4 normalized text; `null` is the parameter null; `eq` and `in` on `json` by meaning; `in`
  removes repeated `json` values by TJ9 equality; a fluent JSON constant is a `json` param and fails with `too_deep`
  at preparation when its embedded form would pass the ceiling.
- **S4, quantifiers (TJ11, TJ12, TJ18; AC-TJ6).** `any` and `all` with `where`, `elem` (0 to 128 steps), nested
  quantifiers, three-valued logic, `misplaced_elem`, `not` never rewritten.
- **S5, normalization and written form (TJ12; AC-TJ7).** Argument order, member order, deduplication of equal
  arguments, `read` member order.
- **S6, projection, sort and aggregates (TJ13; AC-TJ3).** Extraction items in `columns`, sort keys and aggregates;
  `as` rules, `duplicate_name`, the cursor and typed reads; zero-copy rules of *Salida* (AC-CS10).
- **S7, plans and explain (TJ14, TJ15, TJ18; AC-TJ11, AC-TJ12).** `prefix` and `like_prefix` range members,
  `invalid_range`, counters, `key_union` with one input, `top_k` with extraction keys, explain text, estimates and
  confidence of TJ15, comparison of `json` values by stored bytes.
- **S8, multi-entry index (TJ16; AC-TJ9).** Definition (`elements`), validation, catalog, entries per distinct
  combination, null rules, entry size failure with IX10 data plus the array position, synchronous maintenance by
  difference, PE18 counters of changed entries, not unique, IX2/IX3 (complete key)/IX5/IX6, IX8 refusal with the rule
  «índice multientrada», `store/1.1` description.
- **S9, use of the multi-entry index (TJ14, TJ17; AC-TJ10, AC-TJ11).** `index_scan` over it in plans (`plan/1.1`,
  `unavailable_column`, `unsupported_version`), planner use for `any`, deduplication and recheck, examined rows.
- **S10, multi-entry statistics (TJ23, TJ15; AC-TJ10, AC-TJ13).** Entry statistics in the same sampling, sampling
  reads only the JSON columns of multi-entry indexes, whole and checked; the sampling column test hook (TJ22);
  JSON columns still without their own statistics (JS10).
- **S11, versions and format (TJ19; AC-TJ14).** `query/1.1`, `plan/1.1`, `explain/1.1`, `execution/1.2`, `store/1.1`;
  lowest version written; older versions fail with the codes of TJ19; JSON Schemas; format version `17`, a `16` store
  is not opened.
- **S12, tests (TJ22; AC-TJ17, AC-TJ8).** AC-CS1 with seed 17 and 10,000 queries over the 17.3 constructs; AC-CS3
  with 100,000 mutated documents; one invalid document per document row of *Validaciones y mensajes*; the repeated
  ancestor criteria AC-CS1, CS2, CS3, CS4, CS6, CS7, CS8, CS10, CS14, CS17 with the 17.3 constructs.
- **S13, measurement (TJ20; AC-TJ15).** W36 `consulta-ruta-json-temprana` and W37 `consulta-ruta-json-tardia`,
  threshold 0.80 against the direct operation, the `string` floor, reduced run with 10,000 rows, Voron and the other
  engines `no aplica`; SQLite comparison in the closing report; N11 before and after.
- **S14, D1 navigation index (TJ24; AC-TJ16), only if W37 costs more than twice its floor on Windows or Linux.**
- **S15, documentation.** The guides whose behavior changes (queries, errors, JSON, indexes, statistics, format).
- **S16, annotations (PRD *Anotaciones a otros PRD*).** Applied at closing, dated on the closing day, in the
  translations too.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S11 (query/1.1 gate), S5 (text ops) | delegated (writer, context backstop) | in progress | |
| T2 | S8, S11 (format 17, store/1.1) | delegated (writer, context backstop) | pending | |
| T3 | S2, S3, S6, S5 | delegated (writer, context backstop) | pending | |
| T4 | S4, S5 | delegated (writer, context backstop) | pending | |
| T5 | S7, S11 (plan/explain/execution versions) | delegated (writer, context backstop) | pending | |
| T6 | S9 | delegated (writer, context backstop) | pending | |
| T7 | S10 | delegated (writer, context backstop) | pending | |
| T8 | S12 | delegated (writer, context backstop) | pending | |
| T9 | S13 | inline (runner) plus delegated bench writer | pending | |
| T10 | S14 | conditional on T9 | pending | |
| T11 | S15 | inline | pending | |
| T12 | S16, closing | inline | pending | |

## Log

- **L1 (2026-12-08, user, verbatim):** "Implementa el PRD de 17.3 con ODD"
- **L2 (2026-12-08, user, verbatim):** "Sí, usa el runner de Linux"
- **L3 (2026-12-08, user, verbatim):** "Sí, empieza, ya no me hagas más preguntas". From here on no question is asked:
  defaults are recorded in this log and listed in the closing report.
- **L4 (2026-12-08):** Branch `feat/queries-text-json` from `main` at `bf84602d`; phase log
  `odd/tasks/queries-text-json-phases.tsv` started at 06:29:18 UTC. Route: the run is far beyond the parent context
  (24 decisions, 17 criteria, two crates), so every code task goes to a bounded writer (context backstop). T1 and T2
  were planned in parallel, but both compile in the `krummi` crate (query layer and table layer), so one writer's
  half-done edits would break the other's build: they run one after the other.
- **L5 (2026-12-08):** Exploration map (explorer, opus/medium): each construct touches the engine model
  (`query/model.rs`, `operators.rs`), the `krummi-query` reader, writer, JSON Schema and fluent API, bind, evaluation,
  planner and explain text. Versions: nothing rejects today a construct newer than the declared version; the writers
  hard-code `(1,0)`, so a needed-version walk is new. T1 starts.
