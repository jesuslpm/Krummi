# queries-text-json

Objective: implement the text and JSON conditions PRD of the queries ([queries-text-json.prd.md](../../../docs/prd/krummi/queries/queries-text-json.prd.md), v1.0, 17.3).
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
  Triggered (L46). TJ24 verbatim: «un valor JSON se guarda con su texto normalizado, igual que hoy (JS4), seguido de
  un índice de los contenedores (objetos y arrays) cuyo texto ocupa más de 256 bytes, el umbral que midió el documento
  13 (X4), marcado con el bit reservado de la cabecera; el índice cuenta para el tamaño de la fila (E18); leer una
  propiedad salta por ese índice en lugar de recorrer el texto. El índice no cambia nada de lo que se lee: el texto, la
  navegación, la lectura tipada, la igualdad, la comparación y la salida son los mismos byte a byte, y el máximo de JS2
  sigue siendo el del texto: si el texto con su índice no cabe en la fila, el valor se guarda sin índice. Todo valor que
  escribe el motor lleva su índice cuando tiene algún contenedor por encima del umbral y el texto con su índice cabe en
  la fila; si no cabe, se guarda sin él; no hay valores viejos que reconstruir, porque el formato `17` es nuevo (TJ19).
  El tamaño guardado y el coste de escribir crecen; el informe de cierre los da (TJ20).» TJ22's hook: «uno que dice si
  un valor JSON guardado lleva el índice de D1 (AC-TJ16)». AC-TJ16: «dados los documentos de las pruebas de 7.5 y de
  17.3, con contenedores por encima y por debajo de 256 bytes, cuando se guardan y se leen, navegan, extraen, comparan
  y proyectan, entonces dan los mismos bytes y valores que sin D1; según el gancho de TJ22, llevan el índice los que
  tienen un contenedor de más de 256 bytes y caben en la fila con él, y no los demás; y el valor más grande que cabe en
  una fila (el de las pruebas de 7.5), con un contenedor de más de 256 bytes, se guarda sin índice y se lee igual.»
  TJ20 with D1: «vuelve a medir W36, W37 y sus operaciones directas con él»; the closing report gives «el coste de
  escribir y el tamaño guardado de los documentos de JS13». Design: `docs/design/tables/13-json-column-storage.md`,
  *Index (D1)* (line 704) and X4.
- **S15, documentation.** The guides whose behavior changes (queries, errors, JSON, indexes, statistics, format).
- **S16, annotations (PRD *Anotaciones a otros PRD*).** Applied at closing, dated on the closing day, in the
  translations too.

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T1 | S1, S11 (query/1.1 gate), S5 (text ops) | delegated (writer, context backstop) | done | `ddab1941`, see L6 |
| T2 | S8, S11 (format 17, store/1.1) | delegated (writer, context backstop) | done | `90d36078`, `322ceeef`, `18811961`; see L9–L11 |
| T2b | S8 (T2 review and verification findings) | delegated (writer, context backstop) | done | `bf25f8cc`, see L18 |
| T3 | S2, S3, S6, S5 | delegated (writer, context backstop) | done | `82c0fe8b`, `f102db4e`, `596674be` (fix), `e0e94f2a`; see L13, L15–L17 |
| T3b | S3, S6 (T3 review findings) | delegated (writer, context backstop) | done | `e1dc4e20`, see L20 |
| T4 | S4, S5 | delegated (writer, context backstop; T3b's writer continued) | done | ddbcb2e3, 5acf2b2e (T3b review fixes) |
| T4b | S4, S12 (T4 review findings) | inline | done | `5e2461a2`, see L25–L26 |
| T5 | S7, S11 (plan/explain/execution versions) | delegated (writer, context backstop) | done | `81752424`, see L24 |
| T5b | S7 (T5 review findings) | delegated (T5's writer continued, context backstop) | done | `386f4216`, `db231cb9` (L26's `R2-001`), see L27–L28 |
| T6 | S9 | delegated (writer, context backstop) | done | `e07971c6`, see L29 |
| T6b | S9, S11 (T6 review findings, rewrite version) | delegated (fresh writer, context backstop) | done | `39aaf7d9`, `ca4fb4f6`, `8dc0f0a2`; see L30–L32 |
| T7 | S10 | delegated (writer, context backstop) | done | `2abc22a0`, see L33–L35 |
| T7b | S10 (T7 review and verification findings) | delegated (fresh writer, context backstop) | done | `61a5d1cb`, see L36–L37 |
| T8 | S12 | delegated (writer, context backstop) | done | `0c404601`, `4b22e1d9`, `17d8fefc`, `84c24dc7`, `34b91d1f`; see L38–L41 |
| T9 | S13 | inline (runner) plus delegated bench writer | done | `b0303c3b`, `3bb98903`, `2e301fcf`, `e008abee`; measurements L45–L49, L53–L58 |
| T10 | S14 | delegated writer (context backstop; persisted format, risk item 1: independent verifier) | done (verifier PASS, L50) | `1f54e980`, see L46–L50 |
| T10b | S14 (verifier probes, A1) | delegated (T10's writer continued, context backstop) | done | `6973c7c6`, `49aecf95`, `e008abee`; see L51–L52 |
| T11 | S15 | inline | done: guides updated with each task (T1–T8); README bench disk note | 2e301fcf |
| T12 | S16, closing | delegated (writer, context backstop) | done | `77cec79d` |
| T13 | S6, S7 (Codex `code-02#R2`, `code-03#R1`, `code-03#R2`) | delegated writer (parallel units with T14 and T15) | done | `23accce6`; L65 |
| T14 | S8, S10, S14 (Codex `code#R2` residual, `code-04#R1`, `code-04#R2`, `code-06#R1`) | delegated writer (parallel units with T13 and T15; risk item 1: independent verifier) | done (verifier PASS, L65) | `0ffaad5a`, `3c9517e6`; L65 |
| T15 | S1, S12 (Codex `code#R1`) | delegated writer (parallel units with T13 and T14; continued after T13 for `tree.rs`) | done | `f706cf59`; L65 |

## Log

- **L1 (2026-12-08, user, verbatim):** "Implementa el PRD de 17.3 con ODD"
- **L2 (2026-12-08, user, verbatim):** "Sí, usa el runner de Linux"
- **L3 (2026-12-08, user, verbatim):** "Sí, empieza, ya no me hagas más preguntas". From here on no question is asked:
  defaults are recorded in this log and listed in the closing report.
- **L4 (2026-12-08):** Branch `feat/queries-text-json` from `main` at `bf84602d`; phase log
  `odd/done/queries/queries-text-json-phases.tsv` started at 06:29:18 UTC. Route: the run is far beyond the parent context
  (24 decisions, 17 criteria, two crates), so every code task goes to a bounded writer (context backstop). T1 and T2
  were planned in parallel, but both compile in the `krummi` crate (query layer and table layer), so one writer's
  half-done edits would break the other's build: they run one after the other.
- **L5 (2026-12-08):** Exploration map (explorer, opus/medium): each construct touches the engine model
  (`query/model.rs`, `operators.rs`), the `krummi-query` reader, writer, JSON Schema and fluent API, bind, evaluation,
  planner and explain text. Versions: nothing rejects today a construct newer than the declared version; the writers
  hard-code `(1,0)`, so a needed-version walk is new. T1 starts.
- **L6 (2026-12-08):** T1 done in `ddab1941` (27 files, +725/-157, plus `query/text.rs` and `tests/text_ops.rs`).
  Writer evidence: RED 11 runtime tests of `text_ops.rs` failing and the fluent and `like_steps` tests not compiling;
  GREEN all. `cargo fmt --all --check` exit 0; clippy clean; `cargo test -p krummi-query` all pass (264 + 13
  doctests); `cargo test --workspace --no-fail-fast` exit 0, 1708 passed, 0 failed, 38 ignored. The version mechanism
  is `crates/krummi-query/src/version.rs` (`ADDED` table of constructs per release). Defaults: (1) the `expected` of an
  invalid pattern is written in English, `\ followed by %, _ or \`, like every library error text (`read.rs:174`),
  while the PRD quotes it in Spanish; (2) an `explain/1` holding a `plan/1.1` fails with `unsupported_version` at
  `/plan/krummi`, by analogy with executions; (3) explain text `col like $i`, `col prefix $i`; (4) `like_steps()`
  returns the steps of the thread's last comparison; (5) admission checks live in the prepared statement, not in the
  shared `Bound`, because the plan cache shares one `Bound` across documents whose members come in another order (a
  bug the writer found). Writer route: delegated (context backstop). The execution document was committed in its own
  commit so that RDD could assess the range without untracked files.
- **L7 (2026-12-08):** RDD of `bf84602d..` (T1): assessed `high` (`process_boundary` in `tests/support/schema.rs`),
  consent granted (project rule), lenses risk and reliability, lineage `review-3cc473818fe76d34`. T2 launched in
  parallel with the review: the reviewers read an immutable tree.
- **L8 (2026-12-08):** RDD of T1 (`bf84602d..70169045`, `ddab1941` and the execution document commit): lenses risk
  and reliability, result approved, acknowledged, authority burned, lineage `review-3cc473818fe76d34`. Risk: no
  findings (the `like` matcher is bounded by the product of the lengths, no panics, admission before budgets, version
  gating holds). Reliability: one SUGGESTION, `R3-schema-holder-gap` (`crates/krummi-query/src/schema.rs:279-280`): the
  execution schema encodes which statement versions an execution can hold, but the query and explain schemas do not
  reject a `query/1` with `prefix`/`like` or an `explain/1` holding a `plan/1.1`; the reader does. Disposition:
  deferred to T8 (schemas and tests), since TJ19 only requires the schemas of the current versions. Reviewed boundary:
  `70169045`.
- **L9 (2026-12-08):** T2 in `16d15d27` (45 files, +1483/-179, plus `table/json/path.rs` and
  `tests/table_multi_entry.rs`). Writer evidence: RED of the format pin (`format.rs:345`) before the bump; the API tests
  were written with the code, so their RED comes from mutations, each restored (removing `parts.dedup()` fails 3
  tests, counting every entry fails the counters test, disabling the IX8 check, forcing `store/1`, disabling the planner
  and statistics filters each fail their test). GREEN: `table_multi_entry` 13 passed, `table_indexes` 31 passed; fmt,
  clippy, `cargo test -p krummi-pager -p krummi-tx` and `cargo test --workspace` exit 0. Defaults: `JsonRead` is an
  enum (no unwritable read type); the elements rules name the JSON column, `UniqueMultiEntryIndex` and
  `TooManyIndexKeyColumns` name none; `Error::InvalidSize` gains `element: Option<u32>` and its message adds "element N
  of the array of"; `SchemaDifference::IndexElements` ("elements") for create-if-not-exists; a plan naming a
  multi-entry index fails with `invalid_refs` until T6; `index_statistics` gives `None` for it until T7; a `ci` property
  stores the folded form (a plan never outputs properties, TJ14); an entry is rewritten only when its included columns
  change. Left for T6: `scan_index_entries(.., multi_entry: bool)` in `table/index_scan.rs` and the guards in
  `query/plan.rs` (`ordinary_indexes`) and `query/bind_plan.rs`; for T7: the skips at `table/statistics.rs:160`,
  `table/estimate.rs:1381` and `table/filter.rs`. Parent fixed `docs/guides/queries.md` (`store/1.1`). Risk: item 1
  (persisted format and catalog) and item 3 (`store/1.1`, `Error::InvalidSize`): independent verifier launched on an
  export of `16d15d27`, so T3 starts in the working tree meanwhile.
- **L10 (2026-12-08):** Independent verification of T2 (sonnet/high, on an export of `16d15d27`): no blockers; every
  in-scope item passes. Evidence: a model-based fuzz of 1,500 single-operation transactions (insert, update, upsert,
  delete, range delete, emptying; 38 too-large rejections) matched entries and PE18 counters after every operation; the
  spill path of create; a catalog round trip over every read type, 128-step paths and positions up to `u32::MAX`, and
  rejection of damaged flags, collations and shapes; a differential check of ordinary indexes against the parent
  (entry bytes, counters, ten IX2/IX3 variants and their messages, oversized-entry messages, describe) identical; the
  guards keep estimates identical with and without a multi-entry index. Non-blocking notes, queued for T6 as
  regression tests: the 2048/2049-byte boundary with `element: Some(0)`, the `ci` rewrite counting (`Ana`→`ANA` counts
  2 written entries, an identical update 0), a schema decode/corruption unit test; and the doc comment of
  `RowEntries` says fallible reservation while `parts` and the per-element `values` grow infallibly. Probes kept in the
  session scratchpad (`t2_probes/`).
  RDD of `16d15d27` failed at START with `lens_context_budget_exceeded` (terminal for that candidate; no authority
  created). Following its continuation, T2 was split through the index only (the working tree, where T3 writes, was
  not touched) into `90d36078` (format 17 and the tests that pin it), `322ceeef` (the multi-entry index) and `18811961`
  (`store/1.1`); `git diff 16d15d27 18811961` is empty. The assessment reviews from a base to HEAD, so HEAD was moved
  with `reset --soft` to `322ceeef` for the review of `70169045..322ceeef` (escalated to item 1, lenses risk, resilience,
  reliability), and goes back to `18811961` after it.
- **L11 (2026-12-08):** RDD of `70169045..322ceeef` (format 17 and the multi-entry index): escalated to item 1, lenses
  risk, resilience, reliability; approved, acknowledged, authority burned, lineage `review-17bfb9d854bfaa42`. HEAD back
  on `18811961`. Reviewed boundary: `322ceeef`. Findings, all non-blocking:
  - risk: none.
  - resilience, WARNING `R4-parts-unbounded-growth` (`table/index.rs:983-1010`): `parts` grows by infallible `push`
    before deduplication, so a huge array of tiny elements could abort on allocation failure instead of the P13
    out-of-memory error. Disposition: fix in T2b (deduplicate as elements arrive or reserve fallibly).
  - resilience, WARNING `R4-included-copied-per-entry` (`table/index.rs:1346-1360`): each entry copies the included
    value, so including the elements' own JSON column multiplies writes. Disposition: accepted, TJ16 allows the JSON
    column among the included columns; recorded for the closing report.
  - reliability, WARNING `R3-entry-unguarded` (`table/index.rs:809-812`): single-entry `entry()`/`entry_key()` do not
    reject a multi-entry layout, so a write path not converted (bulk load, rebuilds) would build wrong entries.
    Disposition: T2b checks every write path (bulk load included) with a test, and makes the single-entry methods fail
    loudly on a multi-entry layout.
  - reliability, SUGGESTION `R3-difference-prefix-branch-untested` (`table/index.rs:709-715`): no test updates an ordinary
    key column of a multi-entry index. Disposition: T2b adds it with its counters.
- **L12 (2026-12-08):** The split commits build and pass on their own (exports of each, removed after):
  `90d36078` `cargo test -p krummi-pager -p krummi-tx` all ok; `322ceeef` `cargo test -p krummi --test
  table_multi_entry --test table_indexes` 13 and 31 passed, `cargo check --workspace --all-targets` exit 0.
- **L13 (2026-12-08):** T3 in `9805fc35` (35 files, +1751/-389, new `query/extract.rs`, `table/json/meaning.rs`,
  `tests/json_ops.rs` with 12 tests). RED not observed: the writer's context was summarized after the engine was
  written, so the tests came after the code; its first run failed 4 tests, 3 wrong expectations and 1 real defect
  (`From<Json>` panicked on invalid JSON text; JSON constants now go through `Constant::try_from`). The fuzz also found
  a panic in `bind_plan::top_k_column` on an unresolved key column, fixed. The writer was blocked by one path outside
  its surface (`table/projection_tests.rs:67`, the new `Projected` type); the parent applied the one-line fix. Checks:
  `cargo test -p krummi-query` all pass (doctests 14), `cargo test --workspace --exclude krummi` 814 passed,
  `cargo test -p krummi --test '*'` 523 passed (writer); `cargo test -p krummi --lib` 255 passed, `cargo test -p krummi
  --doc` 128 and 22 passed, fmt and clippy exit 0 (parent). Defaults: an invalid `json` param type keeps the old
  `expected` text in old versions; a duplicate sort key on an extraction says "an operand that no other sort key has";
  `as` duplicates are checked against every result column ("a name no other result column has"); `exists` with `read`
  fails with `type_mismatch` in the type phase; a JSON `null` from the fluent API or `Args::set` is the parameter null;
  the fluent `too_deep` path is `/args/i/...`; the comparison's reference plan projects unprojected extraction sort
  keys under a synthetic name; explain text of an operand `col["name"][0]::type`. Risk: item 3 (requested public model
  changes).
  RDD of `322ceeef..9805fc35` failed at START with `lens_context_budget_exceeded`. The `store/1.1` commit alone
  (`322ceeef..18811961`) assessed `medium`, `under_budget`; reviewed on its own anyway, since every commit must go
  through RDD (lenses reliability, readability), with HEAD moved by `reset --soft`. T2b launched meanwhile.
- **L14 (2026-12-08):** RDD of `322ceeef..18811961` (`store/1.1`): approved, acknowledged, authority burned, lineage
  `review-6a55e46ae48db449`; HEAD back on `9805fc35`; reviewed boundary `18811961`. Findings, non-blocking:
  WARNING `R2-001` and `R3-store-schema-version-gate` (`crates/krummi-query/src/schema.rs:317`): the store schema
  accepts any `store/1.N` and does not tie `elements` to 1.1 → T8, with `R3-schema-holder-gap`; WARNING
  `R3-store-kind-registration` (`version.rs:24-25`): no test shows `rewrite`/`validate` unchanged on a `store` document
  → T8 adds it; SUGGESTION `R2-002` (name the first release instead of `0`), `R2-003` (parameter shadows `elements`) →
  T8; SUGGESTION `R3-ordinary-key-order-guard` (pin `store/1` bytes against the refactored key writer) → T8;
  SUGGESTION `R2-004`/`R3-format-version-doc` (the guide states format 17 without code in the candidate): dismissed,
  the bump is in `90d36078`, reviewed with the index in L11; the guide line came with this commit through the split.
- **L15 (2026-12-08):** RDD of T3 alone (`18811961..9805fc35`) also exceeded the reviewer context budget, so T3 was
  split through the index only (T2b writes in the working tree) into `82c0fe8b` (JSON equality by meaning and path step
  conversions), `f102db4e` (the operands in the query layer) and `9ffd173a` (the `json_ops` acceptance tests and the
  guides); `git diff 9805fc35 9ffd173a` is empty. Separating the tests from their code is a concession to the budget;
  the tests commit is reviewed right after. Review of `18811961..f102db4e` started (lenses reliability, risk,
  readability) with HEAD moved by `reset --soft`.
- **L16 (2026-12-08):** The split pieces of T3 build and pass on their own: `82c0fe8b` `cargo test -p krummi --lib json`
  exit 0 (only an unused-function warning until `f102db4e` uses it); `f102db4e` `cargo test -p krummi-query` all ok.
  RDD of `18811961..f102db4e` (lenses reliability, risk, readability; lineage `review-fe264b20ac959b47`) opened one
  bounded correction for a CRITICAL deterministic finding, `R3-sort-key-duplicate-message`
  (`crates/krummi-query/src/read.rs:1258`): T3 changed the message of a repeated plain sort column from "the sort key
  column {name} is repeated" to "the sort key {name} is repeated" without being asked. The parent found the same kind
  of change in the projection (a repeated plain column lost the `expected` "a column not projected before") and fixed
  both in the same correction (plan of 40 lines). RED: `ac_cu9_a_repeated_plain_column_keeps_its_sort_and_projection_texts`
  (`tests/codes.rs`) failed at `codes.rs:390` in an export of `f102db4e` (T2b was writing the `krummi` crate in the
  tree); GREEN: `cargo test -p krummi-query` all ok, fmt and clippy clean. Fix committed as `596674be` on top of
  `f102db4e`, and the tests commit replayed on top as `e0e94f2a` (same tree as `9ffd173a` plus the fix). The review
  recovered to successor lineage `review-4aacee3b153f5be8` (`scope_changed`) and re-runs its three lenses on
  `18811961..596674be`, with HEAD moved there by `reset --soft`.
- **L17 (2026-12-08):** Re-review of `18811961..596674be` (lineage `review-4aacee3b153f5be8`): approved, acknowledged,
  authority burned; HEAD back on `e0e94f2a`; reviewed boundary `596674be`. `e0e94f2a` (tests and guides) assessed
  `medium`, `under_budget`: pending, reviewed with the T3b slice. Non-blocking findings, all to T3b unless noted:
  WARNING `R3-fluent-into-col-drops-ref-string` (`fluent.rs:370`: `asc`, `desc`, `count`, `min`, `max`, `sum`, `avg`,
  `project` no longer accept `&String`, an unrequested source break); WARNING
  `R3-fluent-extraction-aggregate-default-name-collision` (`fluent.rs:415`: `min` of two paths of one JSON column both
  default to `min_doc`); SUGGESTION `R3-reference-sort-key-name-collision` and WARNING `R2-sort-key-name-misleading-doc`
  (`comparison.rs:464-467`: the synthetic reference column name starts with a space, not the NUL its comment claims,
  so a user alias can collide); WARNING `R3-json-column-mismatch-text-changed` (`bind.rs:575-577`: the `expected` of a
  `type_mismatch` on a JSON column changed; the change of CU8 is requested by TJ8, so the new text stays, pinned by a
  test); SUGGESTION `R3-add-small-carry-untested` (`json/number.rs:252-258`); WARNING `R2-operand-leading-comma-slice`
  (`write.rs:214-217`); SUGGESTION `R2-bind-output-duplicated-lookup` (`bind.rs:890-893`); SUGGESTION
  `R2-unexplained-7-5-comment` (`fluent.rs:93`).
- **L18 (2026-12-08):** T2b in `bf25f8cc` (4 files, +649/-131). The audit of every write path (insert, update, upsert,
  delete, range delete, emptying, create, bulk load, column changes) found them all on `entries()`. Fixes:
  `R3-entry-unguarded` by a typed split (`EntryLayout::kind()` gives `Ordinary` with `entry()`/`entry_key()` or
  `MultiEntry` with `entries()`, so a misuse is a compile error); `R4-parts-unbounded-growth` by fallible reservations
  (`parts` doubles from 8, `values` through `krummi_tree::reserve`); `R3-difference-prefix-branch-untested` by
  `ac_tj9_updating_an_ordinary_key_column_replaces_every_entry`. Regression tests from the verifier's probes:
  `ac_tj9_an_entry_of_2048_bytes_is_the_largest`, `ac_tj9_changing_the_case_of_a_ci_column_rewrites_every_entry`,
  `a_multi_entry_index_decodes_as_it_was_encoded_and_its_damage_is_detected`, plus
  `ac_tj9_a_bulk_load_writes_the_entries_of_each_row`. RED: the out-of-memory test failed before the fix (the push did
  not reserve fallibly); a mutation of `RowEntries::difference` failed the ordinary-column test; the other tests pin
  behavior that already held. GREEN: fmt and clippy clean; `cargo test -p krummi --lib` 256 passed;
  `table_multi_entry` 18, `table_indexes` 31, `table_bulk` 15 passed; `cargo test --workspace` exit 0, 1749 passed.
  Risk: none (crate-internal, no format change). `e0e94f2a..bf25f8cc` assessed `medium`, `under_budget`; reviewed
  anyway (lenses reliability, resilience) so that no unreviewed slice piles up. T3b launched (writer to be continued
  with T4).
- **L19 (2026-12-08):** RDD of `596674be..bf25f8cc` (T3 tests and guides, T2b; lenses reliability, resilience):
  approved with no findings, acknowledged, authority burned, lineage `review-038b31d59f46e1fe`. Reviewed boundary
  `bf25f8cc`.
- **L20 (2026-12-08):** T3b in `e1dc4e20` (8 files, +267/-112), every L17 finding addressed:
  `tj1_the_fluent_api_takes_column_names_as_every_text_it_took_before` (a blanket `From<S: Into<String>>` for `Col`
  and `Column`; RED: 13 E0277 errors with the old impls); `tj13_fluent_aggregates_of_extractions_have_distinct_default_names`
  (default `{fn}_{operand}` with explain's operand text, e.g. `min_doc["a"]::i64`; plain columns unchanged; RED: every
  extraction got `min_doc`); `tj14_the_comparison_finds_unprojected_sort_keys_whatever_the_aliases` (the 7.1 rules
  accept any 1-1,024-byte name, NUL included, so no reserved name exists: the comparison now records the positions of
  its reference plan's sort keys; the writer found the same collision for an unprojected plain sort column; RED: both
  aliases gave `admissible`); pinning tests `tj8_a_json_column_fails_lt_and_a_parameter_not_json_with_their_data`,
  `tj9_canonical_exponents_past_36_digits_carry_and_borrow`, `huge_exponents_are_equal_through_a_carry_or_a_borrow`
  (passed before); `operand_members` in `write.rs` (bytes unchanged); `bind.rs` reuses the resolved positions. GREEN:
  fmt and clippy clean, `cargo test -p krummi-query` ok, `cargo test -p krummi --lib` 258 passed, `cargo test
  --workspace` exit 0, 1,755 passed. Defaults: a default extraction name over 1,024 bytes fails `invalid_name` like a
  long plain default; the comparison drops a sort key it cannot find instead of panicking (unreachable for a prepared
  query). Risk: item 3 (requested restoration of the fluent API, new default names). Assessed `medium`, `under_budget`,
  reviewed anyway (lenses reliability, readability). T4 starts with the same writer continued.
- **L21 (2026-12-08):** RDD of `bf25f8cc..e1dc4e20` (T3b; lenses reliability, readability): approved, acknowledged,
  authority burned, lineage `review-5c4a8ee6e452ae16`. Reviewed boundary `e1dc4e20`. Non-blocking findings:
  WARNING `R2-number-doc-misattached` and SUGGESTION `R3-misattached-doc-comment` (`json/number.rs:515`: the new test
  sits between the AC-JS6 doc line and its test) → fix after T4 (inline); WARNING `R2-sort-at-filter-map`
  (`comparison.rs:279-283`: a key not found is dropped silently) → assert the invariant after T4 (inline); SUGGESTION
  `R2-sort-key-name-change` (why the label changed) and `R2-aggregate-name-coupled-to-explain` (document the coupling on
  `explain::operand`) → inline after T4; WARNING `R3-aggregate-name-length` (a long path gives a default name over 1,024
  bytes): accepted, the default recorded in L20 (`invalid_name`, rename with `.named()`), and recorded for the closing
  report.
- **L22 (2026-12-08):** T4 (`ddbcb2e3`, writer report): `any`/`all` over JSON arrays with `elem` operands, nested
  quantifiers, TJ11 three-valued results, TJ12 normalization and written order, new `DocumentCode::MisplacedElem`,
  the `in`-list slot fix in `statement.rs` (`bound.kinds`, an extraction position past the table columns panicked),
  new `crates/krummi-query/tests/quantifiers.rs` (7 tests); 25 files, +900/-138. GREEN: fmt and clippy clean,
  `cargo test -p krummi-query` 294 passed, `cargo test -p krummi --lib` 258 passed, `cargo test --workspace` 1,763
  passed. Risk: item 3. RDD of `e1dc4e20..ddbcb2e3` (lenses reliability, risk, readability): approved, acknowledged,
  authority burned, lineage `review-93cac6d5988b1ab7`. Reviewed boundary `ddbcb2e3`. Findings (none blocking):
  WARNING `R1-001` and SUGGESTION `R3-element-loop-no-budget` (`exec.rs:564-575`: nested quantifiers cost about N^k
  evaluations per row and the element loop checks no cancellation or budget): accepted as a known limit, the PRD sets
  no per-element budget (CU16 checks per row; a row's cost stays bounded by `nodes`, `depth` and the stored size,
  JS2), recorded for the closing report; WARNING `R2-misleading-elem-param` (`read.rs:743`, rename to the minimum
  `elem` steps), SUGGESTION `R2-quantified-col-name` (`model.rs:462`, call the field `array`), SUGGESTION
  `R2-kinds-index-unexplained` (`statement.rs:804`, comment why `bound.kinds`), WARNING `R3-schema-operand-oneof`
  (`schema.rs:52`: the schema accepts an operand with `col`, `elem` and `path` that the reader rejects with
  `misplaced_elem`; same for `exists`) and WARNING `R3-plan-path-coverage` (plans with `in` over an `elem` operand,
  nested quantifiers over an `elem` array and mixed `elem`/`col` clauses are never run as plans) → T4b, inline after
  T5 because T5's writer owns the same files.
- **L23 (2026-12-08):** `5acf2b2e` applies the L21 findings inline: the comparison asserts that every sort key of a
  bound query is a column of its table (`expect`), docs on `sort_key_name` and `explain::operand`, the AC-JS6 doc
  comment back above its test. Checks: the comparison test (10 passed), the `json::number` lib tests (8 passed), fmt
  clean, clippy clean. Its review comes with T5's slice (base `ddbcb2e3`). T5 launched (delegated writer, context
  backstop) while T4's review ran on its immutable tree.
- **L24 (2026-12-08):** T5 in `81752424` (writer report; 27 files, +1201/-274, new `crates/krummi-query/tests/text_ranges.rs`
  with 14 tests): `prefix` and `like_prefix` range members (`table/key.rs` `Span` and `starts_bounds`), a one-input
  `key_union`, planner use of text prefixes (a `like` keeps its filter), TJ15 estimates (`estimate_prefix`, filter
  confidence in `diagnose.rs`), explain text, schemas and versions. RED: the 14 tests failed before (unused params where
  `invalid_range`, `type_mismatch` or `unknown_member` were expected, `upper_bound` for `estimated`, no `invalid_arity`).
  GREEN: fmt clean, clippy clean, `cargo test -p krummi-query` 309 passed, `cargo test -p krummi --lib` 259 passed,
  `cargo test --workspace` 1,779 passed; parent spot check `text_ranges` 14 passed. Defaults: `invalid_range` expected
  "lower and upper, prefix or like_prefix, one of them" with the names found joined by " and "; `type_mismatch` at the
  range's path named `prefix` or `like_prefix`; filter estimates all or nothing (`and` the minimum, `or` the sum capped
  at the table's rows, `not` the table's rows minus its argument's; a leaf with no estimate makes the condition
  `upper_bound`); the planner prefers comparison bounds over a text bound; a null prefix param gives no rows; `Span` is
  `#[doc(hidden)] pub`. Risk: item 3 (requested `plan/1.1` additions; shared scan and estimate signatures refactored,
  existing plans and explains keep their bytes). The T5 implementation time sits under the phase mark `implement T4`
  (no mark was set at its launch). RDD of `ddbcb2e3..81752424` (T5 and `5acf2b2e`; lenses reliability, risk,
  readability): approved, acknowledged, authority burned, lineage `review-8f7b9796059962c4`. Reviewed boundary
  `81752424`. Findings, to T5b unless noted: WARNING `R2-misplaced-check-doc` (`estimate.rs:578`, `check`'s doc sits on
  `value_fault`); WARNING `R2-lower-text-guard` (`lower.rs:227-233`, guard and index disagree); SUGGESTION
  `R2-duplicated-starts-span` (`ranges.rs:689` and `index_key.rs` repeat the prefix interval); WARNING
  `R3-not-null-estimate` (`diagnose.rs:284`: `not prefix(col, null)` estimated as every row with `estimated`, nulls
  never subtracted from a `not`); WARNING `R3-confidence-ignored` (`diagnose.rs:190`: `estimated` whatever the table
  estimate's own confidence, e.g. without statistics); WARNING `R3-like-equality-estimate-errors` (`diagnose.rs:253`: a
  wildcard-free `like` goes through the equality checks of ST12, which can fail an explain that succeeded before);
  WARNING `R3-write-path-untested` (no prefix range or estimate inside a write transaction); SUGGESTION
  `R3-comparison-expect-panic` (`comparison.rs:281`): kept, the `expect` is the invariant L21 asked to assert (a bound
  query's sort keys are columns of its table).
- **L25 (2026-12-08):** T4b inline: `min_elem_steps` in `Reader::operand`; `Expr::Quantified { array }` in the model;
  a comment on `bound.kinds` in `statement.rs`; the operand and `exists` rules of the query schema now reject an
  `elem` next to `col` or `path`, as the reader does (`ac_tj14_the_query_schema_rejects_an_elem_next_to_col_or_path_as_the_reader_does`,
  RED: the first failing assertion was `{"op":"exists","elem":["c"],"col":"doc"}`, accepted by the schema); the tests'
  schema validator ignored `not` and now applies it (every schema test still passes); `ac_tj6_in_over_an_element_nested_element_arrays_and_mixed_operands_run_as_plans`
  runs the three cases of `R3-plan-path-coverage` as plans and compares them (passed at once: coverage).
  GREEN: fmt clean, clippy clean, `cargo test --workspace` 1,781 passed, 0 failed. Committed `5e2461a2`; its RDD
  (`81752424..5e2461a2`, lenses reliability, readability) runs while T5b's writer (T5's continued) fixes L24's findings.
- **L26 (2026-12-08):** RDD of `81752424..5e2461a2` (T4b; lenses reliability, readability): approved, acknowledged,
  authority burned, lineage `review-98c7e02859cdcc06`. Reviewed boundary `5e2461a2`. Findings: SUGGESTION `R2-001`
  (`read.rs:1305`, `fluent.rs` and `Expr::col()`: locals still named `col` for the quantified array) → inline after
  T5b; SUGGESTION `R3-001` (`model.rs:466`, renaming a field of a public variant breaks downstream code): dismissed,
  `Expr::Quantified` was added on this branch in `ddbcb2e3` and was never released.
- **L27 (2026-12-08):** T5b in `386f4216` (writer report): `R2-misplaced-check-doc` fixed (doc back on `check`);
  `R2-lower-text-guard` fixed by stating the invariant with a `debug_assert!` (the guard decides whether the condition
  bounds the interval; binding rejects a bound when `eq` fixes the whole scan key); `R2-duplicated-starts-span` fixed
  (`starts_within` in `table/key.rs`, used by both spans); `R3-not-null-estimate` fixed (a negated leaf gives the
  table's rows minus the column's nulls minus its own rows, a null param gives 0 rows negated or not, `not` moves
  through `and` and `or`; `ac_tj12_a_not_or_an_or_of_text_conditions_is_estimated_with_three_valued_logic`, RED: `not
  prefix(b, null)` estimated 314 rows instead of 0); `R3-confidence-ignored` dismissed with evidence (the 7.3 estimate
  has no confidence and samples statistics when missing, ST3; string and bytes columns always have them, ST1; pinned by
  `ac_tj12_a_filter_estimate_without_statistics_samples_them_and_is_estimated`, passed); `R3-like-equality-estimate-errors`
  not reproduced, dismissed (the equality check of a string only normalizes and encodes; pinned by
  `ac_tj12_an_explain_with_a_like_literal_the_statistics_cannot_check_still_succeeds` with literals of 3,000 and
  100,000 bytes, passed); `R3-write-path-untested` covered by
  `a_write_transaction_scans_and_estimates_the_prefix_of_its_own_rows` (passed). GREEN: fmt clean, clippy clean,
  `cargo test -p krummi-query` 315 passed, `cargo test -p krummi --lib` 259 passed, `cargo test --workspace` 1,785
  passed; parent spot check `text_ranges` 18 passed. Default: under `not`, `and` and `or` keep 17.2's combination (the
  fewest, the sum capped at the table's rows). Risk: item 6 (only the new tests check explain's estimates). `db231cb9`
  renames the quantified array's locals in the reader and the fluent API (L26 `R2-001`); `krummi-query` 315 passed,
  clippy clean. RDD of `5e2461a2..db231cb9` (lenses reliability, readability) runs; T6 launched (fresh writer, context
  backstop: T5's writer context is full).
- **L28 (2026-12-08):** RDD of `5e2461a2..db231cb9` (T5b and the rename; lenses reliability, readability): approved,
  acknowledged, authority burned, lineage `review-2a0dba4d166a5d13`. Reviewed boundary `db231cb9`. Findings, inline
  after T6 (T6's writer owns `diagnose.rs`): WARNING `R3-negated-null-estimate-error` (`diagnose.rs:279`: every negated
  text condition now asks the table estimate for the nulls and propagates its error; check a not-null column and fall
  back to `upper_bound` if it can fail, with a test); SUGGESTION `R3-negated-like-untested` (negated `like` as equality,
  as prefix, and the clamp at 0 have no test); SUGGESTION `R2-001` (`diagnose.rs:229-237`, split the doc of
  `condition_rows` into clauses); SUGGESTION `R2-002` (`text_ranges.rs:1049`, name the PRD behind "7.3").
- **L29 (2026-12-08):** T6 in `e07971c6` (writer report; 23 files, +459/-89, new `crates/krummi-query/tests/multi_entry.rs`
  with 11 tests; T2's guard test replaced by `a_plan_1_does_not_read_a_multi_entry_index`, `unsupported_version` at
  `/krummi`): `index_scan` over a multi-entry index (key: ordinary columns, properties, primary key; `cols` only
  ordinary, included and primary-key columns, else `unavailable_column`; `refs` list the ordinary, JSON and included
  columns); planner candidate for an `any` of the top-level `and` over the same column and path bounding the first
  property, through a one-input `key_union` with the whole condition rechecked; `Plan.multi_entry` (public field);
  `unsupported_version` checked after binding; `validate` prepares the plan. RED: 10 of 11 tests failed before (the
  `all`/`not any` test is a guard, failing under a mutation). GREEN: fmt and clippy clean, `cargo test -p krummi-query`
  ok, `cargo test -p krummi --lib` 259 passed, `cargo test --workspace` 1,796 passed; parent spot check `multi_entry` 11
  and `plans` 15 passed. Defaults: a multi-entry interval is estimated at the table's rows with `upper_bound` until T7,
  so the planner picks it only at cost 0; rows examined count each entry and its row (CU16 of 17.1 counts rows and
  index entries decoded; TJ17's "the entries it reads" are within them); property names in errors `doc elem ["p"]`;
  `is_null` and a `like` without literal part bound the first property; multi-entry candidates go last. Writer's open
  point, decided by the parent (no question, L3): `rewrite` has no catalog and wrote a `plan/1.1` whose only 1.1
  construct is a multi-entry `index_scan` as `plan/1`, which then fails to prepare; default: `rewrite` keeps the
  declared plan version when the plan has an `index_scan` and needs no higher one (T6b). Risk: item 3 (public `Plan`
  field, `validate` path, shared planner signatures). RDD of `db231cb9..e07971c6` (lenses reliability, risk,
  readability): approved, acknowledged, authority burned, lineage `review-89a9ead8b75f1855`. Reviewed boundary
  `e07971c6`. Findings, to T6b: WARNING `R2-construct-literal-duplicated` ("multi-entry index" in three places); WARNING
  `R2-property-sentinel-col` and `R3-property-sentinel-col` (`extract.rs:28`: `usize::MAX` in `col` as a tag; audit
  every consumer: spill, kept and needed columns, remap; test sort and spill over a multi-entry scan); SUGGESTION
  `R2-execution-statement-relookup` (`lib.rs:358`); SUGGESTION `R2-bool-pair-param` (`lower.rs:182`); SUGGESTION
  `R2-option-flatmap-idiom` (`plan_of.rs:612`); WARNING `R3-rewrite-roundtrip` (the open point above); WARNING
  `R3-validate-now-prepares` (`lib.rs:577`: show `validate` output unchanged for existing plans); SUGGESTION
  `R3-write-access-untested` (multi-entry scans in a write transaction); SUGGESTION `R3-fragile-alternative-index`
  (`multi_entry.rs:597`).
- **L30 (2026-12-08):** `39aaf7d9` (inline, L28's findings): `R3-negated-null-estimate-error` not reproduced and
  dismissed (an equality with a null is `Checked::Null` and never fails, `table/estimate.rs:617-619`), pinned on the
  not-null column `name` of `k`; `R3-negated-like-untested` covered by
  `ac_tj12_a_negated_like_is_estimated_as_the_negation_of_its_equality_or_prefix` (equality, final `%`, another pattern
  `upper_bound`, the clamp at 0: an empty prefix was estimated at 2 rows from approximate statistics, the test asserts
  the clamped formula); `R2-001` doc of `condition_rows` split into clauses; `R2-002` the test names the statistics PRD.
  Checks: `text_ranges` 19 passed, fmt and clippy clean. T6b's writer launched for L29's findings.
- **L31 (2026-12-08):** T6b in `ca4fb4f6` (writer report): `R3-rewrite-roundtrip` fixed with the L29 default
  (`write::rewrite_release`; `ac_tj19_rewrite_keeps_the_declared_version_of_a_plan_with_an_index_scan`, RED: `plan/1`
  written instead of `plan/1.1`; two tests that pinned the old output updated); `R2/R3-property-sentinel-col` fixed
  (`Extraction.col` is `Option<usize>`, `None` for a property; every consumer audited, none was wrong;
  `ac_tj11_a_sort_and_a_filter_over_a_multi_entry_index_scan_give_its_rows_also_when_it_spills`, 2,000 rows on disk,
  spilling at 256 KiB, passed at once); `R3-validate-now-prepares` not reproduced, dismissed with evidence (a
  differential check against `bf84602d` over 9,870 plan documents, 292 valid and 9,578 errors of 14 codes: `validate`
  output and errors byte-identical once identities are normalized); `R2-construct-literal-duplicated` fixed
  (`version::MULTI_ENTRY_INDEX`); `R2-execution-statement-relookup` fixed (`ExecutionDoc.declared`); `R2-bool-pair-param`
  fixed (`PathKind`); `R2-option-flatmap-idiom` fixed; `R3-write-access-untested` covered
  (`ac_tj11_an_index_scan_of_a_multi_entry_index_in_a_write_reads_its_own_changes`, passed); `R3-fragile-alternative-index`
  fixed (alternatives found by description). GREEN: fmt and clippy clean, `cargo test -p krummi --lib` 259 passed,
  `cargo test --workspace` 1,800 passed; parent spot check `multi_entry` 14 and `text_ranges` 19 passed. Default: an
  ordinary `index_scan` in a `plan/1.1` also keeps `plan/1.1` on `rewrite` (no catalog). The writer's open point (an
  explanation was still written by `plan_release`, so `rewrite` of an `explain/1.1` reading a multi-entry index gave
  `explain/1` with `plan/1`) is the same defect: fixed inline in `8dc0f0a2` with the same rule
  (`explain::document_at`; `ac_tj19_rewrite_keeps_the_version_of_an_explanation_whose_plan_reads_a_multi_entry_index`,
  RED: `explain/1` written), `cargo test -p krummi-query` 331 passed, clippy clean. The writer's scratch was removed.
  RDD of `e07971c6..8dc0f0a2` (lenses reliability, readability) runs; T7 launched (fresh writer, context backstop).
- **L32 (2026-12-08):** RDD of `e07971c6..8dc0f0a2` (T6b; lenses reliability, readability): approved, acknowledged,
  authority burned, lineage `review-11aea5cf14cdf7b3`. Reviewed boundary `8dc0f0a2`. Findings, inline after T7 (T7's
  writer owns those files): WARNING `R2-tree-property-layout-fallback` (`tree.rs:407`: comment why a property maps to
  its own slot); SUGGESTION `R2-rewrite-explain-declared-lookup` (`lib.rs:516`: the explanation reader should carry
  the plan's declared version as `ExecutionDoc.declared` does); SUGGESTION `R2-construct-alias` (`lib.rs:133`: use
  `version::MULTI_ENTRY_INDEX` directly); SUGGESTION `R3-001` (`multi_entry.rs:916`: count the sort directory's files
  per spilling execution).
- **L33 (2026-12-08):** T7 in `2abc22a0` (writer report; 14 files, +880/-98, new
  `crates/krummi-query/tests/multi_entry_statistics.rs` with 3 tests): entry statistics of multi-entry indexes in the
  sampling (`table/stats.rs` entries trailer and count, `table/statistics.rs` `EntryGathers`, rows read whole and
  checked, `MultiEntry::key_parts` so entries are computed as when writing), `estimate_entries` and the TJ22 hook
  `Store::statistics_columns_read` (`table/estimate.rs`), planner cost from `entries_read` (`query/plan.rs`), estimates
  of multi-entry scans and one-input `key_union` (`query/diagnose.rs`). RED on an export of `8dc0f0a2` with the new
  tests: the hook did not exist (E0599); without it the 3 tests failed (no `index_scan` chosen); the 2 new `ac_tj12`
  tests and the page-count assertion of `tj23_sampling_reads_the_rows_of_a_multi_entry_index_whole_and_checked`
  failed. GREEN: fmt and clippy clean, `cargo test -p krummi --lib` 259 passed, `cargo test -p krummi-query` 335
  passed, `cargo test --workspace` 1,806 passed; parent spot check `multi_entry` 16 and `multi_entry_statistics` 3
  passed. Defaults: a bound or start on a key column after the first does not narrow the estimate (all of the
  prefix's entries); a planning budget exhausted before any prefix is estimated gives the table's rows; a one-input
  `key_union` gives min(entries, table rows) rows and its input's confidence, also over an ordinary scan (changes T5's
  explain output, TJ23); a whole multi-entry scan is `estimated` at all entries; without values, bounds or `in` give
  all entries `upper_bound`, an equality `average`, only `is_null` the null entries `estimated`; a multi-entry
  `index_scan` is not capped at the table's rows; a damaged row found by the sampling fails it with the damage error;
  creating the index asks for statistics as 7.2 does (sampled at the next estimate); a write's own inserts alone do not
  switch it to its own statistics. Persisted format: the statistics tree gains `Prefix(index, k)` entries for
  multi-entry indexes whose values carry an 8-byte entries trailer; columns and ordinary prefixes keep their bytes; a
  value without trailer decodes as `None`; format 17 is new on this branch. Risk: item 1 (persisted statistics) and
  item 3. Assessed with `--escalate-item 1`: `high`, `high_risk`. RDD of `8dc0f0a2..2abc22a0` (lenses risk,
  resilience, reliability) and an independent verifier (sonnet/high, on an export of `2abc22a0`) run.
- **L34 (2026-12-08):** `b34ee441` applies L32's findings inline (the explanation reader carries its plan's declared
  `krummi` in `ExplainDoc.declared_plan`, no re-navigation; `version::MULTI_ENTRY_INDEX` used directly; a comment on the
  property layout in `tree.rs`; the spill test counts the files each execution adds); `cargo test -p krummi-query` 335
  passed, clippy clean. RDD of `8dc0f0a2..2abc22a0` (T7, escalated to item 1; lenses risk, resilience, reliability):
  approved, acknowledged, authority burned, lineage `review-131b24b4e20d92a3`. Reviewed boundary `2abc22a0`. Findings:
  WARNING `R1-001`, `R4-damaged-run-fails-planning` and `R3-checked-run-read-fails-unrelated-estimates` (a damaged value
  run now fails the sample, and so an `analyze` or an estimate that samples): accepted, TJ23 requires those columns to
  be read whole and checked without ST1's exception, and G6 fails an operation that finds damage; recorded for the
  closing report (sampling cost grows with document size). To T7b: WARNING `R4-entry-gather-memory`
  (`statistics.rs:213-231`: the entries of every sampled row are kept, unbounded by the statistics memory budget);
  WARNING `R4-sample-expect-panic` (`estimate.rs:1730-1740`: `expect` on the index prefix of a fresh sample; a
  cancelled build has empty prefixes); WARNING `R3-keyunion-single-input-confidence` (`diagnose.rs:215`: an ordinary
  one-input `key_union` now takes its input's confidence, untested; the one-input `key_union` is new on this branch, T5,
  so no released explain changes); WARNING `R3-no-values-literal-eq-as-null` (`diagnose.rs:414-426`: an `eq` without a
  param estimated as nulls; check whether a range `eq` can hold a literal).
- **L35 (2026-12-08):** Independent verification of T7 (sonnet/high, on an export of `2abc22a0`): no blockers.
  Persisted bytes: column and ordinary prefix statistics byte-identical to `8dc0f0a2` with and without a multi-entry
  index (the only difference, the new `Prefix(m, 1..3)` entries); `ColumnStats::decode` returns `None` (damage, not a
  panic) for every truncated or extended trailer and 2,000 bit flips; no trailer decodes as before. TJ23: entries
  computed by the writer's `key_parts`; the sample reads only the multi-entry JSON column (AC-TJ13); ST17 prefixes used
  (`probe_two_columns`); IC8 folded (`probe_ic8`: every spelling estimates the true 90). Estimates: confidences as
  PE12; the planner picks the index for a selective `any` and a scan for a non-selective one, with identical ids. JS10
  and ST16 hold. Robustness: index created after `analyze`, dropped and recreated, created in a write, deletes: all
  pass. Non-blocking: the sampling's memory grows with the entries (`probe_big_arrays`, 6,000 rows of 1,000 elements:
  working set 762 MB → 1.35 GB, about 100 B per entry; a plain `Vec` push aborts on allocation failure) → T7b with
  `R4-entry-gather-memory`; a bound after the first key column does not narrow (`probe_later_bound`: 5 actual rows,
  every `c0` entry estimated, the planner picks a scan) and the figure is then an upper bound labelled `estimated` → T7b
  labels it `upper_bound`; orphan `Prefix` entries of a dropped index stay in the statistics tree, as for ordinary
  indexes at the base (unchanged `drop_index`, ids not reused): recorded for the closing report. Scratch removed.
- **L36 (2026-12-08):** T7b in `61a5d1cb` (writer report; 10 files, +325/-51, new `table/statistics_tests.rs`):
  `R4-entry-gather-memory` fixed: no memory budget of the sampling exists in the statistics PRD or the code (the sample
  size is left to the implementation), so a uniform `Reservoir` keeps at most `stats::ENTRIES` = 100,000 entries per
  multi-entry index, seeded by the index id, reserving through `krummi_tx::try_reserve` (out of memory, not an abort);
  the entry count stays exact (tests `a_reservoir_keeps_a_uniform_sample_of_at_most_its_bound`,
  `a_reservoir_without_memory_fails_with_out_of_memory`, `more_entries_than_kept`; RED: did not compile); later-bound
  label fixed (`ac_tj12_a_bound_after_the_first_key_column_of_a_multi_entry_index_is_an_upper_bound`, RED: `estimated`
  for `upper_bound`); `R4-sample-expect-panic` not reachable (estimate samples never cancel, a full build has every
  prefix) but the `expect` became a match giving the table's rows
  (`an_estimate_of_entries_without_the_prefix_in_its_sample_gives_the_tables_rows`, RED: panic at `estimate.rs:1736`);
  `R3-keyunion-single-input-confidence` kept as TJ23 says and pinned for an ordinary index
  (`ac_tj12_a_key_union_of_one_ordinary_index_scan_has_its_input_s_rows_and_confidence`, passed at once);
  `R3-no-values-literal-eq-as-null` cannot happen (`EqValue`/`BoundEq` hold only `Param` and `IsNull`,
  `bind_plan.rs:788`), made explicit with an exhaustive match. GREEN: fmt and clippy clean, `cargo test -p krummi
  --lib` 263 passed, `cargo test -p krummi-query` 337 passed, `cargo test --workspace` 1,812 passed; parent spot check
  `statistics` lib tests 6 passed. Defaults: a sample of at most 100,000 entries per multi-entry index; past it,
  distinct values are estimated from the sample (Duj1); a bound or start after the first key column gives
  `upper_bound`; a sample without the needed prefix estimates the table's rows. Persisted format unchanged. Risk: none.
  RDD of `2abc22a0..61a5d1cb` (T7b and `b34ee441`; lenses resilience, reliability, readability) runs; T8 launched.
- **L37 (2026-12-08):** RDD of `2abc22a0..61a5d1cb` (T7b and `b34ee441`; lenses resilience, reliability,
  readability): approved, acknowledged, authority burned, lineage `review-da5baa25da5b1325`. Reviewed boundary
  `61a5d1cb`. Findings: SUGGESTION `R2-reservoir-private-field-access` (`statistics.rs:284`, read the kept count through
  the reservoir's interface) → inline after T8; SUGGESTION `R2-test-name-requirement-mismatch` (`ac_tj12_` names whose
  docs cite TJ15/TJ23): dismissed, test names carry the acceptance criterion they prove (AC-TJ12, confidences) and their
  docs the decisions; SUGGESTION `R3-missing-prefix-silent-fallback` (add a `debug_assert!`): dismissed, the
  degradation is pinned by `an_estimate_of_entries_without_the_prefix_in_its_sample_gives_the_tables_rows`, which a
  debug assertion would make panic in test builds.
- **L38 (2026-12-08):** T8 (writer report; 14 files, +1,809/-168, new `crates/krummi-query/tests/text_json_errors.rs`),
  split by part into five commits: `0c404601` (defect: a JSON `null` element of a `json` list argument became the
  parameter null and panicked in `normalize_list` with "no nulls in a list"; `Args::set_list` now fails it as an
  invalid value with `found` "null", TJ10; `json_ops::tj10_a_json_null_in_a_list_fails_as_a_null_element`, RED: `Ok`
  where an error was expected; with the ancestor criteria CS10 and CS14 over extractions), `4b22e1d9` (deferred
  findings: `R3-schema-holder-gap`, the `explain/1` schema holds plan and query 1.0 only, while a `query/1` with
  `prefix` is documented, not gated, since gating needs a second copy of the definitions and the reader rejects it;
  `R2-001`/`R3-store-schema-version-gate`, `elements` needs `store/1.1` or later, later minors pass as for every kind;
  `R3-store-kind-registration` pinned by `agents::tj19_rewrite_and_validate_do_not_take_a_store_document`; `R2-002`
  `version::FIRST`; `R2-003` renamed; `R3-ordinary-key-order-guard` pinned with two ordinary keys of different order;
  removing either gate fails `agents::tj19_the_schemas_tie_to_a_version_...`), `17d8fefc` (AC-TJ8: one invalid document
  per document row in `text_json_errors.rs`, whose module doc maps row → test; CS4 and CS14 with a multi-entry index),
  `84c24dc7` (AC-CS1: 17.3 constructs in `random_plans.rs`, seed 17, 10,000 queries, 3 `ac_tj17_*` tests: read, write,
  explanations), `34b91d1f` (AC-CS3: 100,000 mutations of paths, `read`, `elem`, quantifiers and prefix intervals).
  Criteria → tests: CS2 (plans of explanations validate unchanged, fluent and rewrite tests), CS6 (quantifiers nodes and
  depth; `max_lookup_points` with prefix intervals in `text_ranges`), CS7 (AC-TJ8), CS8 (existing tests), CS17 (T9).
  Suite times: `random_plans` 25.87 s → 40.94 s, `fuzz` 23.85 s → 29.35 s (debug). GREEN: fmt and clippy clean, `cargo
  test -p krummi-query` 351 passed, `cargo test -p krummi --lib` 263 passed, `cargo test --workspace` 1,826 passed;
  parent spot check `text_json_errors` 3, `agents` 19, `json_ops` passed. Defaults: the AC-CS1 reference path is the
  engine's full scan (alternative 0), as CU23 defines it; the 17.3 queries use their own stream of seed 17, so the old
  stream is byte-identical (hash `ec40e261bbdc9152`); CS4 and CS14 use an emptied table or a hand-written plan, since the
  planner does not pick the index on 8 rows; schemas accept any later minor version. Risk: item 3 (a JSON `null` in a
  `json` list now fails; the explain and store schemas are stricter). The writer's scratch was removed. RDD in three
  slices, with HEAD moved by `reset --soft`: `61a5d1cb..17d8fefc` runs first.
- **L39 (2026-12-08):** RDD of `61a5d1cb..17d8fefc` (T8's fix, schemas, AC-TJ8 and ancestor criteria; lenses
  reliability, readability): approved, acknowledged, authority burned, lineage `review-b532c80fd5eab142`. Reviewed
  boundary `17d8fefc`. Findings: WARNING `R2-misleading-or-sort-comment` (`json_ops.rs:971`, the comment contradicts the
  asserted order) and SUGGESTION `R2-pattern-catchall-derives-kind` (`support/schema.rs:161`, state the assumption) →
  inline after T9's writer; WARNING `R3-execute-owned-string` (`text_json_errors.rs:107`): dismissed, `execute` takes
  `impl AsRef<[u8]>` and the target compiles and passes (3 tests); SUGGESTION `R3-borrow-ratio-flaky`
  (`json_ops.rs:1083`, AC-CS10 asserts more than half of the rows borrow): accepted as written, the guarantee is about
  the cursor handing out borrowed values when the store allows it, and concurrent tests can force copies; recorded.
  Review of `17d8fefc..84c24dc7` (the AC-CS1 generator) runs with HEAD there.
- **L40 (2026-12-08):** RDD of `17d8fefc..84c24dc7` (the AC-CS1 generator; lenses reliability, readability): approved,
  acknowledged, authority burned, lineage `review-75b167b96003bf32`. Reviewed boundary `84c24dc7`. Findings: WARNING
  `R2-exact-order-slice` (`random_plans.rs:1018`, `&EXACT_ORDER[2..]` drops `Bool` and binary text by position) and
  SUGGESTION `R2-mx-name-coupling` (`random_plans.rs:1267`, a shared prefix constant for the `mx` index names) → inline
  after T9's writer; WARNING `R3-001` (`-0` and `0` in an `f64` `min`/`max` could print differently): dismissed, an
  `f64` read of a JSON number gives `+0` for `-0`, `-0.0e5` and `-1e-400` (JS7; `js7_f64_examples_and_limits`,
  `table/json/number.rs:484-486`, asserts bits 0). HEAD back on `34b91d1f`; review of `84c24dc7..34b91d1f` (the AC-CS3
  fuzz) runs.
- **L41 (2026-12-08):** RDD of `84c24dc7..34b91d1f` (the AC-CS3 fuzz; lenses reliability, readability): approved,
  acknowledged, authority burned, lineage `review-fd6921e3a370c777`. Reviewed boundary `34b91d1f`. Finding: SUGGESTION
  `R2-001` (`fuzz.rs:490`, rename the parameter `krummi` to `execution_version`) → inline with L39 and L40's findings.
- **L42 (2026-12-08):** `657b7c96` applies L37, L39, L40 and L41's accepted findings inline: the reservoir's kept count
  through `into_kept()`; the `or` order comment in `json_ops.rs` (by operand first); the assumption of the `FROM_1_1`
  arm in `support/schema.rs`; `MIN_MAX_READS` (the same five reads in the same order, so the seed-17 stream is
  unchanged) and `MULTI_ENTRY_PREFIX` in `random_plans.rs`; `execution_version` in `fuzz.rs`. Checks: clippy clean on
  both crates; `random_plans` 6 passed (45 s), `fuzz` 3 passed (32 s), `json_ops`, `agents` and the `statistics` lib
  tests passed. Assessed with the T9 slice.
- **L43 (2026-12-08):** T9 code `b0303c3b` (delegated bench writer, opus/high; route recorded: the bench is one unit
  with its worker, report and examples, run while the T8 reviews went on). `json_data.rs` holds the JS13 generator,
  moved from `json_measure.rs`, and TJ20's table data: row `k` has key `k` and a class M document of about 4096 bytes
  with `a = k mod 100` first and `z = ⌊k/100⌋ mod 100` last, so each value is 1 % of the rows; the filter value is 42.
  `worker/json_paths.rs` holds the tables `docs(id u64, doc json)` and `texts(id u64, doc string)`, the statements
  (query/1.1, equality on the `i64` read of `a` or `z`, projecting `id`), the direct operation (a 7.1 range scan with
  7.5's `get(name).as_i64()`) and the floor (the scan of the same texts). Loads W36 `consulta-ruta-json-temprana` and
  W37 `consulta-ruta-json-tardia`; one process measures both (`Load::process`). The worker prints a side line
  (`side <i> <load> direct|floor <ops> <ns>`) and the report a section `## Consultas por rutas JSON`; Voron and the
  other engines say `no aplica`. `query_overhead` runs W36 and W37 first (`--solo W36|W37`), with their stores in
  `json/` and `tablas/`; `sqlite_compare` adds W36, W37, a `prefix` over a text index (`LIKE` with
  `case_sensitive_like`) and an `any` over an array (`json_each`). Defaults: the filter value 42 for both loads; both
  loads in one process, because they share the store. Checks: `krummi-bench` 77+6+3+13+11 passed, 13 ignored (.NET).
  Writer notes: `ab_loads.py` knows W1–W35 only, which is what N11 measures (the existing loads); the fourth query of
  `sqlite_compare` shows 0.03 at the reduced scale, also on HEAD before T9. RDD of `34b91d1f..b0303c3b` (with L42) and
  the Linux `query_overhead --completa` run started.
- **L44 (2026-12-08):** RDD of `34b91d1f..b0303c3b` (L42's fixes and T9's code; lenses reliability, readability,
  resilience): approved, acknowledged, authority burned, lineage `review-c0be7386a4799767`. Reviewed boundary
  `b0303c3b`. Findings → `3bb98903` (inline): WARNING `R2-sku-magic-offsets` (`sqlite_compare.rs:110`, the sku sliced
  by `+ 7` and `10`: now the key's length and the closing quote); SUGGESTION `R2-printed-discriminant-coupling`
  (`workload.rs:413`: the table takes `Load::ALL.len()`, a comment states the order, and a test checks that every other
  load prints itself); SUGGESTION `R2-dispatch-guard-order` (`worker.rs:150`: a comment); SUGGESTION `R2-shadowed-first`
  (`json_data.rs:50`: `first_line`); SUGGESTION `R3-002` (`json_paths.rs:208`, the direct operation always ran second,
  on a warmer cache: which side goes first now alternates with the repetition). Dismissed: WARNING `R3-001`
  (`statistics.rs:287`, the kept count read from `into_kept()`): `into_kept` returns the kept vector unchanged
  (`statistics.rs:195-197`); SUGGESTION `R3-003` (`sqlite_compare.rs:107`, a multi-byte or `_`/`%` prefix): names come
  from the 62 ASCII letters and digits of `NAME_ALPHABET` (`table_data.rs:56`, `:94`). Accepted for the closing report:
  WARNING `R4-json-path-store-footprint` (W36's process writes about 8 GB before its first repetition; documented with
  T11). Checks of `3bb98903`: clippy clean, `krummi-bench` lib 77 and `worker` 11 passed; `sqlite_compare` reduced runs
  (the `any` row reads its sku). The Linux runner did not answer (`ssh: connect to host … port 22: Connection timed
  out`, exit 255) at 16:54 UTC; one retry runs since 16:55. Windows: RavenDB 7.2.7 cloned into `work/ravendb-7.2.7` (README) and
  the complete Krummi and Voron benchmark of `3bb98903` started (`work/tj20/banco-windows.md`).
- **L45 (2026-12-08):** Linux `query_overhead --completa` of `b0303c3b`
  (`work/runner/20261208T165503.751Z-b0303c3bef39-run`, 16:55–17:01 UTC): W36 1.05 of its direct operation (134,919
  against 129,010 rows/s) and 0.82 of its floor (164,301); W37 1.02 (103,544 against 101,910) and 0.63 of its floor, so
  W37 costs 1.59 times its floor on Linux, under the 2 that asks for D1. W33/W26 0.72, W34/W27 0.56 and W35/W32 0.93:
  the same at the base `bf84602d` (`work/runner/20261208T170152.760Z-bf84602d4798-run`: 0.71, 0.57, 0.93), and the
  known gaps of earlier closings (W34 ≈ 0.51–0.55, W33 ≈ 0.62), not a regression of 17.3. Next on Linux: the complete
  Krummi and Voron benchmark and `sqlite_compare --completa` of `2e301fcf`, then N11.
- **L46 (2026-12-08):** Windows complete Krummi and Voron benchmark of `2e301fcf` (16:58–17:17 UTC, report kept as
  `work/tj20/banco-windows-pre-d1.md`): 35 of 37 thresholds; misses `consulta-lecturas` 0.61 and `consulta-intervalos`
  0.51, the known gaps (L45). W36 0.90 of its direct operation (1,789,523 against 1,968,914 rows/s) and 0.71 of its
  floor (2,496,856); W37 0.98 (299,670 against 305,096) and **0.12 of its floor: W37 costs 8.3 times its floor on
  Windows, more than twice, so TJ20 builds D1 (TJ24) and T10 starts.** The floor reads `text(1).len()` per row, as
  JS13's floor (`json_measure.rs:126`). The Linux floor (164,301 rows/s in `query_overhead`) is 15 times slower than
  Windows', so on Linux W37 stays under twice its floor; the Linux benchmark runs. T10 route: one delegated writer
  (opus/high; context backstop: the parent context is long and D1 touches the JSON storage and navigation), then an
  independent verifier (sonnet/high; risk item 1, the stored format of a JSON value), then W36, W37 and their direct
  operations measured again on Windows and Linux, and the write cost and stored size of JS13's documents.
- **L47 (2026-12-08):** Linux complete Krummi and Voron benchmark of `2e301fcf`
  (`work/runner/20261208T170430.528Z-2e301fcf25fe-run`, 17:04–17:33 UTC; Ryzen 7 8700G, 31 GiB): 35 of 37 thresholds,
  the same two known misses (`consulta-lecturas` 0.71, `consulta-intervalos` 0.55). W36 1.00 of its direct operation
  (112,832 against 112,027 rows/s) and 1.01 of its floor (110,805); W37 1.01 (98,554 against 97,426) and 0.88 of its
  floor. The benchmark ends with code 1 on missed thresholds, so the chained `sqlite_compare` did not run; it runs after
  D1, whose W36 and W37 it measures. Observation for the closing report: the Linux floor (about 110,000 rows/s of 4 KiB
  texts, about 450 MB/s) is 22 times slower than Windows' (2,496,856), while the other table scans are not; it is
  outside 17.3's scope (the floor is the same `string` scan on both systems) and is recorded, not investigated.
- **L48 (2026-12-08):** T10 `1f54e980` (delegated writer, opus/high; the surface was extended once to
  `crates/krummi/src/query/extract.rs`, because `Extraction::apply` rebuilt the value from its bare text and dropped
  the index). Stored form `0x11`: the u32 LE text length, the normalized text, then the index (`width` 2 or 4, `root`,
  entries children first: `end`, `count`, items; an object item `(name_pos, value_pos, child|0)` sorted by the name's
  normalized bytes, an array item `(value_pos, child|0)`); without an index the form stays `0x01` and the text. A
  container gets an entry when its text is over 256 bytes; the width is 2 when text and index are at most 65,535 bytes.
  `get`, `element`, `pointer` and `at_path` jump and fall back to scanning when a jump's checks fail (bounds, char
  boundaries, `":`, `[`/`,`, the child's brackets, the root's end at the text's length): no panics or loops; an index
  damaged but consistent can give a wrong value, as L2 allows for a damaged text. Hook `Json::has_navigation_index`
  (TJ22). Defaults: (1) the index layout above; (2) with several JSON columns, indexes kept in version order while the
  row fits; (3) values reached through `members()`/`elements()` and JSON extraction results (`extract.rs:70`) carry no
  entry and are scanned (an `elem` path into a large element scans it); (4) the index is rebuilt from the text on every
  write, never copied from storage (I8); (5) included index columns and schema defaults follow the same rule. RED: with
  storing disabled, `ac_tj16_documents_read_the_same_with_and_without_the_index` and
  `ac_tj16_the_largest_document_is_stored_without_its_index` failed on the hook (`left: false, right: true`); without
  the fit rule the second failed with `InvalidSize { received: 268435481, max: 268435456 }`. Checks (writer): fmt,
  clippy clean, `cargo test --workspace` 1,839 passed; parent spot check: `table_json` 16 and `navigation_index` 2
  passed. Reduced `query_overhead` on Windows: W37 0.67–0.68 of its floor (0.12 before D1 in the complete run), W36
  0.68–0.79; the direct operation is noisy at that scale. Independent verifier (sonnet/high, risk item 1) on the export
  `/tmp/tmp.MEFTrikRNH`; Linux complete benchmark and `sqlite_compare` of `1f54e980` started.
- **L49 (2026-12-08):** Linux with D1, `1f54e980` (`work/runner/20261208T181048.572Z-1f54e980cb77-run`, 18:10–18:47
  UTC). Complete benchmark: 35 of 37 thresholds, the same two known misses (`consulta-lecturas` 0.70,
  `consulta-intervalos` 0.57); W36 0.97 of its direct operation (106,336 against 108,995 rows/s) and 1.04 of its floor
  (102,148); W37 1.01 (109,817 against 108,664) and 1.07 of its floor (0.88 before D1, L47). `sqlite_compare --completa`
  (1,000,000 rows, 1 warm-up and 3 measured, median; Krummi / SQLite): `consulta-lecturas` 2.85,
  `consulta-intervalos` 3.14, `consulta-intervalos-de-indice` 3.81, `intervalo-de-n-por-ts-descendente` 27.21, W36
  14.18 (2,165,473 against 152,634 rows/s), W37 14.12 (2,158,461 against 152,818), `prefijo-de-name-por-ix_name`
  3.34 (both use `ix_name`), `any-de-lines-por-sku` 4.41 (175,061 against 39,696). In `sqlite_compare` Krummi scans
  the JSON table at about 2.16 million rows/s on Linux, 20 times the benchmark's W36 and W37 there: the Linux slowness
  of L47 belongs to the benchmark's run of those loads (its store and process), not to the scan; recorded for the
  closing report.
- **L50 (2026-12-08):** Independent verifier of `1f54e980` (sonnet/high, risk item 1; export `/tmp/tmp.MEFTrikRNH`):
  **S14 PASS, no blockers.** Evidence by probe: `probe_random_differential` (4,000 seeded documents, 969 indexed,
  escaped, non-ASCII, prefix and empty names, 128 levels: same text, kind, length and typed reads through the index
  as by scan, and each entry against an independent traversal); `probe_threshold_256_257`; `probe_width_boundary`
  (65,535 and 65,536); `probe_fit_boundary_one_column` (the hook is exact at the index's 25 bytes under the largest
  text); `probe_fit_rule_several_columns` (a greedy model in column order); `probe_write_paths`,
  `probe_merge_drops_and_restores_the_index`, `probe_defaults`; `probe_damage_never_loops` (1,500 trials, 0 panics)
  and `probe_damaged_rows` (13,535 trials, 4,609 rejected as damaged, 0 panics, 236 wrong values, as L2 allows);
  `probe_last_property_is_not_scanned`. Checks in the export: fmt, clippy clean, `cargo test --workspace` 2,005 passed.
  Advisories: A1 the index build holds about 28 times the text for an array of small elements (16 MiB peaked at about
  455 MB) → T10b; A2 a JSON default's index counts in the catalog (`schema.rs:1558`, `:1632`, 15–25 bytes), A3
  `encoded_len` builds the indexes to measure, A4 `Json`'s `Debug` and the size accounting of `cursor.rs:680` and
  `exec.rs:763` ignore the index bytes: accepted (A4's accounting fixed only if it is one line). T10b: T10's writer
  continues, adopting the probes as regression tests and bounding A1.
- **L51 (2026-12-08):** RDD of `b0303c3b..1f54e980` (T9's review fixes, the README note and T10; lenses risk,
  resilience, reliability, readability): approved, acknowledged, authority burned, lineage `review-7ed1e52e8fc53c40`.
  Reviewed boundary `1f54e980`. Findings → T10b (the writer continues): WARNING
  `R4-unbounded-index-build-before-size-check` (`row.rs:319-326`, the same as A1, also in `encoded_len` and before the
  `reserve` guard of included columns); WARNING `R2-encoded-len-hidden-cost` (`row.rs:309`, the doc); SUGGESTION
  `R2-version-order-wording` (`row.rs:306`); SUGGESTION `R2-json-debug-hides-index` (`json/mod.rs:70-76`);
  SUGGESTION `R3-escaped-fast-path` (`normalize.rs:498-506`, one predicate or a test against `push_escaped`).
  Dismissed: WARNING `R4-new-stored-form-no-downgrade-path` (`json/mod.rs:34-37`, a binary before this change reads
  `0x11` as damage): format `17` is new on this unreleased branch (TJ19), and TJ24 says «no hay valores viejos que
  reconstruir, porque el formato `17` es nuevo»; no released binary reads format 17.
- **L52 (2026-12-08):** T10b `6973c7c6` (T10's writer continued): the verifier's probes adopted as regression tests
  (`nav_index_tests.rs`: `ac_tj16_random_documents_navigate_the_same_through_their_index`,
  `only_containers_over_256_bytes_get_an_entry`, `positions_take_4_bytes_when_the_text_or_the_index_passes_65535`,
  `deep_wide_and_prefix_named_documents_navigate_the_same`, `navigation_with_a_damaged_index_terminates`,
  `the_last_property_and_element_are_reached_without_scanning`; `table_json/navigation_index.rs`:
  `…the_index_is_stored_exactly_when_the_row_fits_with_it`, `…several_json_columns_keep_their_indexes_first_come_first_served`,
  `…every_write_path_stores_the_index`, `…an_unchanged_document_loses_and_regains_its_index_with_the_room_of_its_row`,
  `…a_json_default_over_256_bytes_reads_the_same`, `damaged_rows_with_an_index_terminate`), made cheaper (the fit
  boundaries 46 s → 0.7 s, the damage test 28 s → 3.4 s). A1 and `R4-unbounded-index-build-before-size-check`:
  `build(text, max)` stops with no index once the written index plus a lower bound of what it must still write passes
  the room left in the row; items of 12 bytes (u32) written into the index when their container closes; width 2 tried
  first, 4 only with room (test `an_index_over_its_limit_is_not_built`; peak memory not measured: auto mode denied the
  PowerShell working-set probe). RDD findings of L51: `encoded_len`'s doc, «in the order of the row's columns, first
  come first served», `Json`'s `Debug` with `index_len`, one `needs_escape` predicate (test
  `escaped_agrees_with_push_escaped_for_every_class`). A4 unchanged (not a one-line change). Checks (writer): fmt,
  clippy, `cargo test -p krummi` 958 and `cargo test --workspace` 1,849 passed; parent spot check `nav_index` 7 passed.
  RDD of `1f54e980..6973c7c6` (lenses risk, resilience, reliability, readability): approved, acknowledged, authority
  burned, lineage `review-fabd6f82ab226827`; reviewed boundary `6973c7c6`. Findings → `49aecf95` (inline):
  SUGGESTION `R2-pending-bound-unexplained` (`nav_index.rs:151`, a comment on the bound), SUGGESTION
  `R2-dead-binding-in-test-generator` (`nav_index_tests.rs:154`), SUGGESTION `R2-damaged-rows-test-asserts-only-time`
  and WARNING `R3-001` (the wall-clock asserts of the two damage tests removed; termination is what they assert, and
  the counts are informational under L2). `e008abee`: `json_measure` reports the text and D1 index bytes per row of
  JS13's documents through a hidden hook `Json::navigation_index_len` beside TJ22's (a quick run: 4 KB documents
  4,109.6 text and 409.8 index bytes per row, all 1,000 indexed; 64 KB 65,556.9 and 11,907.9; 200 B none). Windows
  complete benchmark with D1 and `json_measure` (5 rounds) at HEAD and at `2e301fcf` (export `/tmp/tmp.QerU6AJq4V`)
  started.
- **L53 (2026-12-08):** Windows with D1. Complete Krummi and Voron benchmark of `e008abee` (19:37 UTC,
  `work/tj20/banco-windows-d1.md`): 34 of 37; W37 0.89 of its direct operation (1,621,296 against 1,811,674 rows/s),
  5.4 times its rate before D1 (299,670), and 3.34 of its floor; W36 0.44 (359,049 against 803,042) with a floor of
  485,203 rows/s, five times under its 2,496,856 before D1 though the floor's scan of `texts` did not change, and every
  other load within a few percent of L46's: a disturbed run. `query_overhead --completa --solo W36` twice: W36
  1,535,311 and 1,542,177 rows/s, floor 2,850,791 and 2,655,643 (0.54 and 0.58), direct 921,232 and 1,744,830 (ratios
  1.67 and 0.88): the query and the floor are steady, the direct operation is not. The complete benchmark runs again.
  `json_measure` (5 rounds, 100,000 documents of 200 B and 4 KB, 10,000 of 64 KB; medians, ns per document) at
  `2e301fcf` (without D1, built from the export `/tmp/tmp.QerU6AJq4V`) and at `e008abee` (with D1):
  insert json 200 B 1,578 → 1,685, 4 KB 21,546 → 28,312 (+31 %), 64 KB 305,704 → 406,661 (+33 %); read last json
  200 B 882 → 831, 4 KB 7,282 → 3,596, 64 KB 78,403 → 30,247; read first and whole within 0–13 %. Stored bytes per
  document with D1: 200 B 202.5 of text and no index; 4 KB 4,108.4 of text and 409.5 of index (+10.0 %, all 100,000
  indexed); 64 KB 65,557.5 and 11,907.6 (+18.2 %, all 10,000 indexed).
- **L54 (2026-12-08):** Windows complete Krummi and Voron benchmark of `e008abee` again (20:05 UTC,
  `work/tj20/banco-windows-d1b.md`, the report of record with D1): 35 of 37 thresholds, the two known misses; W36 0.92
  of its direct operation (1,671,580 against 1,802,930 rows/s) and 0.54 of its floor (3,046,016); W37 0.94 (1,804,829
  against 1,907,185) and 0.59 of its floor: with D1, W37 costs 1.69 times its floor on Windows (8.3 times before, L46)
  and 0.93 on Linux (L49). AC-TJ15's measurements with D1 are complete but N11 (running on Linux).
- **L55 (2026-12-08):** RDD of `6973c7c6..e008abee` (lenses reliability, readability): approved, acknowledged,
  authority burned, lineage `review-9965f0734b7d730e`; reviewed boundary `e008abee`. Its WARNINGs `R2-001`, `R2-002`,
  `R3-damaged-index-time-bound-removed` and `R3-damaged-rows-time-bound-removed` reverse L52's `R3-001`: with no bound
  the damage tests assert nothing but a return. Decision: loose bounds, ten times the old ones (20 s for the slowest
  damaged navigation, 1,200 s for the damaged rows), with their reason in the comment; SUGGESTION `R2-003` (`Stored`'s
  fields documented, `indexed` → `rows_with_index`). Fixed in `3d4408eb`; clippy clean, both tests pass.
  **N11 on Linux** (`work/runner/20261208T184831.510Z-1f54e980cb77-run`, base `bf84602d` built in
  `…20261208T184819.742Z-bf84602d4798-run`, branch `1f54e980`, 18:48–20:24 UTC): one round of W1–W35 (`ab-all.md`):
  every load within 0.980–1.028 of the base except W18 1.124 (faster) and W20 0.964; 10 rounds of W23–W35, the loads
  17.3 names as affected (tables, indexes and queries; `ab-tables.md`): W23 0.997, W24 1.008, W25 1.005, W26 0.999, W27
  0.993, W28 1.013, W29 1.010, W30 1.005, W31 1.003, W32 0.994, W33 0.974 (9 of 10 rounds slower), W34 0.987, W35
  0.987. The follow-up of 10 rounds of W18, W20 and W33 (those over 3 % apart, and W33's steady 2.6 %) runs on Linux
  at `3d4408eb`; one round of every load runs on Windows (base built from the export `/tmp/tmp.f3KC5YJmkk`).
- **L56 (2026-12-08):** T12 `77cec79d` (delegated writer, opus/high; context backstop; the surface was extended once
  to the eight `*.prd.en.md` translations my first glob missed). Annotations dated 2026-12-08, additions only, from
  the PRD's *Anotaciones a otros PRD*: `queries.prd.md` (CS1, CS3, CS4, the *Fija* cell), `queries-single-table` (CU),
  `queries-plans-explain` (PE), `tables` (N7), `tables-indexes` (IX1–IX11), `tables-json` (JS10; JS4 as a fact: W37
  asked for D1 on Windows and D1 was built; *Fuera de alcance*), `tables-statistics` (ST1, ST3, ST17),
  `tables-collation` (*Fuera de alcance*), `krummi.prd.md` (D7), each with its English translation; design documents
  4, 11, 13 (paths, *Index (D1)* built, no default selectivity) and 14 (TJ21's differences). 22 files, 0 lines removed.
- **L57 (2026-12-08):** N11 follow-up on Linux (`work/runner/20261208T202530.911Z-3d4408eb735f-run`, base `bf84602d`,
  branch `3d4408eb`, 10 rounds, 20:25–20:46 UTC): W18 1.035 (0 of 10 rounds slower), W20 0.971 (2 of 10 slower),
  W33 1.002 (0 of 10 slower): W33's 0.974 of L55 does not repeat. W20 (`multivalor-lectura`, a multi-value tree read)
  runs code the branch does not change (`git diff --stat bf84602d..HEAD -- crates/krummi-tree` is empty), and only 2 of
  its 10 rounds are slower: noise, recorded for the closing report.
- **L58 (2026-12-08):** N11 on Windows (`work/tj20/n11/`, base `bf84602d` built from an export, branch `3d4408eb`):
  one round of W1–W35 (`ab-all.md`, 20:27–20:39 local) put 14 loads over 3 % apart in both directions (W1 1.083 …
  W6 0.895, W34 0.936), the single-round noise Windows is known for; 10 rounds of those 14 (`ab-follow.md`,
  20:40–21:34 local): W1 1.010, W2 1.000, W3 1.000, W4 0.998, W6 0.959 (4 of 10 slower), W7 1.001, W10 1.007, W16
  1.066, W17 0.987, W18 0.991, W21 1.004, W32 0.999, W33 0.982, W34 0.977 (1 of 10 slower). W6 (`escrituras-concurrentes-16`,
  a tree load) runs code the branch does not change and only 4 of 10 rounds are slower: noise, recorded. N11 shows no
  regression of 17.3 on either system. T9 done.
- **L59 (2026-12-08):** Final checks at `77cec79d`: `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets -- -D
  warnings` clean, `cargo test --workspace` 1,849 passed, 0 failed, 38 ignored, 109 suites. After the last reviewed
  boundary `e008abee` come `3d4408eb` (the last review's fixes) and `77cec79d` (annotations): assessed medium,
  `under_budget`, so their RDD runs (CLAUDE.md, *Review the last slice*). Codex cross review of `bf84602d..77cec79d` starts.
- **L60 (2026-12-08):** RDD of `e008abee..77cec79d` (the last slice: `3d4408eb` and the annotations; lenses
  reliability, readability; launched twice by mistake, the second refused while the first held the captures):
  approved, acknowledged, authority burned, lineage `review-fb1820ed31d51dbf`; reviewed boundary `77cec79d`. Findings →
  `397bba7b` (inline): WARNINGs `R2-bound-comment-mismatch` and `R3-damaged-nav-bound-mismatch` (`nav_index_tests.rs:604`,
  the comment said ten times 143 ms while the bound was 20 s: now 5 s, 35 times the slowest navigation measured, with
  that reason); WARNINGs `R2-unexplained-old-bound` and `R3-damaged-rows-loose-bound` (`navigation_index.rs:684`, 1,200 s
  against a run of about 0.2 s: now 60 s, with that reason); SUGGESTION `R2-nested-emphasis` (`queries.prd.md:130` and
  `queries.prd.en.md:132`: `*Fija*` and `*Fixes*` inside an italic annotation, now «Fija» and "Fixes"). Both tests pass,
  clippy clean.
- **L61 (2026-12-08):** Codex cross review round 1 of `bf84602d..77cec79d` (`Invoke-CodexReview.ps1 -Range … -Feature
  queries-text-json`, 21:51–21:57 UTC; coordinator gpt-6.1-sol high, reviewer `krummi-review-critical` gpt-6-astra
  xhigh, thread `01a257a4-5b42-7b82-b630-9c6451a3a456`): wrapper status **`violation`**, Codex exit 1 with «This
  content was flagged for possible cybersecurity risk…» after 33 commands; no report was saved
  (`docs/reviews/queries-text-json/2026-12-08-code.md` does not exist); log
  `%TEMP%\codex-review\20261208-215157-queries-text-json-code`. The `unexpectedChanges` (`HEAD`, `refs`,
  `odd/done/queries/queries-text-json.md`) are mine: the last slice's RDD fix `397bba7b` and these Log entries, written while
  Codex ran. Per the `codex-review` skill an `error` or a `violation` is never an approval: the loop stops and is
  reported, not retried. The cross review is **pending a user decision** (retry, possibly with the tree left untouched
  while it runs). The closing report records it.
- **L62 (2026-12-08):** After `397bba7b`: `cargo test --workspace` 1,849 passed, 0 failed, 38 ignored, 109 suites.
  RDD of `77cec79d..397bba7b` (lenses reliability, readability; the untracked closing report was set aside so the
  preflight would not ask for an untracked selection): approved, acknowledged, authority burned, lineage
  `review-ca71b2d48171451c`; reviewed boundary `397bba7b`. Finding: SUGGESTION `R3-001` (the 5 s and 60 s wall-clock
  bounds could fail under heavy instrumentation; a deterministic work counter would not): accepted as a known limit, in
  the closing report. Every commit of the run has been through RDD. Closing report written
  (`queries-text-json-report.md`).
- **L63 (2026-12-09):** User: "Sí, reintentá la revisión de Codex". Codex cross review retried over
  `bf84602d..7b47a274` with the tree untouched (07:17:35–07:28:11 UTC, from `date`; the phase log was left alone so the
  guard would not see a change): status `error`, Codex exit 1, "This content was flagged for possible cybersecurity
  risk…", after 38 commands (the last ones read `crates/krummi/tests/table_json/navigation_index.rs`,
  `crates/krummi/src/query/diagnose.rs`, `crates/krummi-query/src/write.rs` and `crates/krummi/src/query/plan.rs`). No
  report was saved, no unexpected changes; thread `01a259aa-5cdb-74f2-90e4-b4622a702646`, coordinator gpt-6.1-sol/high,
  reviewer krummi-review-critical gpt-6-astra/xhigh; log
  `%TEMP%\codex-review\20261209-071744-queries-text-json-code`. The block comes from OpenAI's content filter, not from
  concurrent writes. Stopped per the skill; pending a user decision.
- **L64 (2026-12-09):** User: "Sí, partila en tramos". Codex review in six slices, run in sequence with the tree
  untouched (08:56:18–12:06:20 UTC, from `date`): every slice passed OpenAI's filter. Reports `2026-12-09-code.md`
  (`bf84602d..18811961`, R1 and R2 major), `-02` (`18811961..e1dc4e20`, R1 and R2 blocker, R3 major), `-03`
  (`e1dc4e20..db231cb9`, R1 blocker, R2 major), `-04` (`db231cb9..17d8fefc`, R1, R2 and R3 major), `-05`
  (`17d8fefc..2e301fcf`, approved) and `-06` (`2e301fcf..b5f9a9ef`, R1 major); committed in `6a50eb79`,
  execution reopened in `0adbbd0d`. Triage against HEAD: `code-02#R1` and `code-02#R3` were already fixed in the branch
  (`ddbcb2e3`, `0c404601`) and verified by the later slices; `code#R2` was partly fixed in `bf25f8cc` (the remaining
  `RowEntries::difference` and `maintain.rs` lists are new in this run). `code-04#R3` (a bound after the first key
  column of a multi-entry index is `upper_bound`, TJ23 says `estimated`): the entry statistics hold no distribution of
  a later column within a prefix, so an `estimated` figure would be a guess; kept as is and left `pending` as a product
  question for the user after the loop. The other eight go to three parallel units with disjoint edit surfaces:
  T13 (query: top-k over a projected extraction, explain of a text filter over a projected extraction, statistical
  prefix bounds without the physical key limit), T14 (storage allocation: multi-entry difference lists, reservoir
  failures through `tx.fail`, fallible prefix copies in `EntryGathers::finish`, fallible D1 build in storage writes)
  and T15 (LIKE scratch charged to the execution's memory budget and released with the cursor).
- **L65 (2026-12-09):** T13–T15 done, each RED then GREEN through the public interface (tests and dispositions in the
  resolutions files next to each Codex report). T13 `23accce6`: top-k output columns chosen with
  `bind_plan::top_k_column`; `condition_rows` treats a projected extraction as having no statistics
  (`upper_bound`, its input's rows); statistical prefix bounds without the key limit for a column in no key (a column
  in a key keeps the limit: its values fit a key, IX10, so 0 is exact; pinned by
  `tj15_an_index_prefix_interval_longer_than_any_key_is_estimated_empty`). T14 `0ffaad5a`: difference lists, reservoir
  failures through `tx.fail`, fallible prefix copies, fallible D1 build (`try_build`, `RowLayout::try_prepare`) for
  index entries and, beyond the report, row inserts and updates (`rows.rs`, surface extended by the parent). T15
  `f706cf59`: T15's writer stopped first because the fix needed `cursor.rs` and `tree.rs` (T13's surface); continued
  after T13 with the surface extended: the thread-local scratch is gone, a pattern is tokenized once per execution,
  charged through `Held`/`Control` at the filter's path and dropped with the cursor; with `memory_bytes = 0` any
  `like` now fails its first read (CU16). Independent verifier on `0ffaad5a` (risk item 1, D1 bytes): PASS, no
  blockers; differential of the old and new D1 builds over 3,000 random documents, threshold, width and row-room cases:
  identical; advisories at the base (`stats.rs` `add_element`, `schema.rs` defaults over 256 bytes, the row buffer).
  Its two suggestions added in `3c9517e6` (`the_fallible_build_stores_the_same_index_as_the_infallible_one`, a final
  successful update in `codex_r2_*`). Verifier scratch removed by the parent.
- **L66 (2026-12-09):** RDD of the commits after `397bba7b`, split because the whole range and the T13 range with the
  docs before it exceeded the lens budget (`lens_context_budget_exceeded`); each slice reviewed with HEAD detached at
  its last commit, then back on the branch:
  - RDD db696d84..37c137b8 readability approved review-1e9aa087a56df158; R2-001 WARNING report status out of date -> rewritten at close; R2-002 SUGGESTION report:59-61 indentation -> fixed at close; db696d84 alone lens_context_budget_exceeded (1178 lines docs), not reviewable.
  - RDD 37c137b8..23accce6 (T13) reliability,risk approved review-8952565b0100ba51; R3-topk-multientry-fallback WARNING inferential: dismissed with evidence, with_extractions (tree.rs:307) maps every extraction number to its own position and top_k_column (bind_plan.rs:447-454) returns col for an extraction without source column, so positions[col] is the property's own position as before; R3-write-prefix-uncovered SUGGESTION: write-transaction estimate path shares check_prefix, accepted as noted.
  - RDD 23accce6..0ffaad5a (T14) risk,resilience,reliability approved review-0b978f10beaf8c30; R3-exact-request-size-coupling SUGGESTION: kept, the exact sizes prove each new reservation is reached; a change of the growth policy updates them.
  - RDD 0ffaad5a..f706cf59 (T15) resilience,reliability approved review-ed50bb886d246060; R4-cursor-retry-after-pattern-budget-error and R3-retry-after-pattern-budget-error WARNING inferential: dismissed with evidence, a failed cursor goes to Stage::Failed (cursor.rs:377-380) and next() then returns Misuse (cursor.rs:355-360), never reaching the like; pinned in like_with_memory (text_ops.rs); R3-expect-invariant-coupling SUGGESTION: Patterns built whenever the cursor evaluates its predicate (self.filter), accepted as noted.
  - RDD f706cf59..42a50b91 reliability,readability approved review-4479a5cc50e9340d; R2-001 and R3-misuse-assertion-scope SUGGESTION: expect_err with the contract's message; R2-002 SUGGESTION: resolutions code-06 and code list the added tests.
  Full checks at `637a7d5a`: fmt and clippy clean; `cargo test --workspace` 109 suites, 1,860 passed, 0 failed, 38
  ignored. Codex follow-ups next, one per report with findings, fix range `b5f9a9ef..HEAD` (every earlier commit was
  reviewed by one of the six slices; the whole branch was refused by OpenAI's filter).
- **L67 (2026-12-09):** Codex follow-ups (13:31:51–13:56:06 UTC), fix range `b5f9a9ef..fd4c8c57`: `code-07`
  (`code#R2` verified, `code#R1` partly open: the patterns list's `push`), `code-08` (`code-02#R2` partly open: two
  aliases of one extraction collapsed), `code-09` (`code-03#R1` verified, `code-03#R2` partly open: multi-entry key
  columns), `code-10` (`code-04#R1`, `#R2` verified, `#R3` still pending), `code-11` (`code-06#R1` verified,
  approved). Fixed inline, test first (RED observed on the previous code for each): `6cecb9c2`, `aeefdccd`,
  `2598fb64`, then the RDD findings in `ddcd28bc` and `0e10bfba`. RDD:
  - RDD 42a50b91..2598fb64 (codex-R2 fixes and docs) reliability,risk approved review-22c7b9d4e35b1ae2; R3-pattern-registry-capacity-accounting WARNING: fixed, the registry is charged by the capacity it grows by; R3-topk-alias-test-ordering-unasserted SUGGESTION: fixed, the test asserts the rows.
  - RDD 2598fb64..ddcd28bc reliability,resilience approved review-731ee21f15c290d3; R4-reserve-order-uncharged-capacity, R3-held-after-alloc and R3-no-accounting-test WARNING: fixed, Patterns::room keeps the room before reserving it, unit test the_patterns_list_keeps_the_room_it_grows_by_before_reserving_it; R3-initial-capacity SUGGESTION: the list starts empty (Patterns::default) and every growth is charged.
  - RDD ddcd28bc..0e10bfba reliability,resilience approved review-7ac1546d902c1a78; R3-charge-assumes-exact-growth WARNING inferential: dismissed with evidence, the_patterns_list_keeps_the_room_it_grows_by_before_reserving_it asserts the capacity equals the charged room at every step, so another growth policy fails it; R3-reserve-fail-leaves-charge SUGGESTION: dismissed, Held gives its bytes back when dropped with the failed execution; R3-add-path-untested SUGGESTION: covered end to end by ac_cs6_an_empty_like_pattern_still_fails_a_zero_memory_budget.
  Full checks at `0e10bfba`: fmt and clippy clean; `cargo test --workspace` 109 suites, 1,864 passed, 0 failed, 38
  ignored. Next: follow-ups of `code`, `code-02` and `code-03` with fix range `fd4c8c57..HEAD`.
- **L68 (2026-12-09):** Codex follow-ups round 3 (14:51:49–15:02:57 UTC), fix range `fd4c8c57..bda19cba`: `code-12`
  (`code#R1`), `code-13` (`code-02#R2`) and `code-14` (`code-03#R2`), all approved. Every Codex finding is verified
  resolved except `code-04#R3`, pending the user's product decision (TJ23, a bound after the first key column of a
  multi-entry index). Three rounds used of ten.
- **L69 (2026-12-09):** Product question of `code-04#R3`, asked after the loop. User: «Anotar TJ23 (Recomendado)».
  TJ23 annotated in the PRD (v1.1, 2026-12-09) and its translation: a bound or prefix on a key column after the first
  keeps every entry of the key prefix before it, with `"upper_bound"`. Code unchanged. The elaboration-time section of
  the PRD is left as it was: `prd_time.py` measures the whole session, which now holds the implementation too, so its
  rerun was reverted.
- **L70 (2026-12-09):** Codex follow-up of `code-04` (17:42:58–17:46:21 UTC), fix range `35522e9a..f447e317`:
  `code-15` approved, `code-04#R3` verified resolved. Every finding of the six slice reports is verified resolved;
  four rounds used of ten.
- **L71 (2026-12-09):** RDD of the last commits:
  - RDD ddcd28bc..0e10bfba reliability,resilience approved review-7ac1546d902c1a78; R3-charge-assumes-exact-growth WARNING inferential: dismissed with evidence, the_patterns_list_keeps_the_room_it_grows_by_before_reserving_it asserts the capacity equals the charged room at every step, so another growth policy fails it; R3-reserve-fail-leaves-charge SUGGESTION: dismissed, Held gives its bytes back when dropped with the failed execution; R3-add-path-untested SUGGESTION: covered end to end by ac_cs6_an_empty_like_pattern_still_fails_a_zero_memory_budget.
  - RDD 0e10bfba..fbf463ce (docs) readability approved review-747acd8a1694f93f; R2-tj23-pronoun-split SUGGESTION: fixed, «sin los valores» / «without the values».
  The pronoun fix is `docs(prd): say which values TJ23's fallback lacks`. Verification ends here; closing next.
