# Condiciones de texto y JSON de las consultas: implementadas y verificadas, con la revisión cruzada de Codex pendiente

Informe de cierre de `queries-text-json` (2026-12-08). Enfoque de ejecución: ODD.
Origen: [queries-text-json.prd.md](../../../docs/prd/krummi/queries/queries-text-json.prd.md) (17.3, v1.0).
Documento de ejecución: [queries-text-json.md](queries-text-json.md).

En la rama `feat/queries-text-json`, desde `main` en `bf84602d`; último commit `397bba7b`. Sin fusionar y sin publicar
(la rama no tiene rama remota). La revisión cruzada de Codex no terminó (L61, L63): OpenAI cortó las dos rondas por
riesgo de ciberseguridad; queda pendiente de una decisión del usuario.

## Resultado

- **Especificación:** S1 a S16 entregados en las tareas T1 a T12 (tabla de tareas del documento de ejecución), con un
  test o una medición para cada criterio AC-TJ1 a AC-TJ17 (tabla siguiente). D1 (S14, TJ24) se construyó porque W37
  costaba 8,3 veces su suelo en Windows, más del doble que lo exige (L46).
- **Checks finales (L59), a `77cec79d`:** `cargo fmt --all --check` limpio, `cargo clippy --workspace --all-targets --
  -D warnings` limpio, `cargo test --workspace` 1.849 pasan, 0 fallan, 38 ignorados, 109 suites. `397bba7b` llegó
  después (las cotas de trabajo de dos tests de daño de D1 y el énfasis anidado de dos anotaciones); sobre él,
  clippy sobre `krummi` limpio (L60) y `cargo test --workspace` 1.849 pasan, 0 fallan, 38 ignorados, 109 suites (L62).
- **Aceptación (AC-TJ15, TJ20):** banco completo de Krummi y Voron en Windows y en Linux, antes y después de D1;
  comparación con SQLite en Linux; coste de escribir y tamaño guardado con `json_measure`; N11 en los dos sistemas.
  Razón de cada carga frente a su operación directa (umbral 0,80) y frente a su suelo de `string`:

  | Sistema | Código | W36 ÷ directa | W36 ÷ suelo | W37 ÷ directa | W37 ÷ suelo | Fuente |
  |---|---|---|---|---|---|---|
  | Linux | `b0303c3b` (`query_overhead --completa`) | 1,05 | 0,82 | 1,02 | 0,63 | L45 |
  | Windows | `2e301fcf`, sin D1 | 0,90 | 0,71 | 0,98 | **0,12** (8,3 veces el suelo) | L46, `work/tj20/banco-windows-pre-d1.md` |
  | Linux | `2e301fcf`, sin D1 | 1,00 | 1,01 | 1,01 | 0,88 | L47, `work/runner/20261208T170430.528Z-2e301fcf25fe-run` |
  | Linux | `1f54e980`, con D1 | 0,97 | 1,04 | 1,01 | 1,07 (0,93 veces el suelo) | L49, `work/runner/20261208T181048.572Z-1f54e980cb77-run` |
  | Windows | `e008abee`, con D1 (informe de referencia) | 0,92 | 0,54 | 0,94 | 0,59 (1,69 veces el suelo) | L54, `work/tj20/banco-windows-d1b.md` |

  Todas llegan a 0,80 frente a su operación directa. Con D1, W37 pasa de 8,3 a 1,69 veces su suelo en Windows y queda
  en 0,93 veces en Linux. Los bancos completos de la tabla cumplieron 35 de 37 umbrales (el de L53, perturbado, 34);
  los dos que fallan, `consulta-lecturas` y `consulta-intervalos`, fallan igual en la base `bf84602d` (L45) y son
  anteriores a esta ejecución.

  - **Coste de escribir y tamaño guardado (L53),** `json_measure` con 5 rondas, medianas en ns por documento, sin D1
    (`2e301fcf`) frente a con D1 (`e008abee`) en Windows: insertar JSON de 200 B 1.578 → 1.685, de 4 KB 21.546 →
    28.312 (+31 %), de 64 KB 305.704 → 406.661 (+33 %); leer la última propiedad de 200 B 882 → 831, de 4 KB 7.282 →
    3.596, de 64 KB 78.403 → 30.247; leer la primera y el documento entero, dentro de 0–13 %. Bytes guardados por
    documento con D1: 200 B, 202,5 de texto y sin índice; 4 KB, 4.108,4 de texto y 409,5 de índice (+10,0 %, los
    100.000 con índice); 64 KB, 65.557,5 y 11.907,6 (+18,2 %, los 10.000 con índice).
  - **SQLite (L49),** `sqlite_compare --completa` de `1f54e980` en Linux (1.000.000 de filas, 1 calentamiento y 3
    medidas, mediana; Krummi ÷ SQLite): `consulta-lecturas` 2,85, `consulta-intervalos` 3,14,
    `consulta-intervalos-de-indice` 3,81, `intervalo-de-n-por-ts-descendente` 27,21, W36 14,18 (2.165.473 frente a
    152.634 filas/s), W37 14,12 (2.158.461 frente a 152.818), `prefijo-de-name-por-ix_name` 3,34 (los dos usan
    `ix_name`), `any-de-lines-por-sku` 4,41 (175.061 frente a 39.696).
  - **N11, sin regresión de 17.3 en ningún sistema.** Linux (L55, L57): una ronda de W1–W35 dentro de 0,980–1,028 de la
    base salvo W18 1,124 y W20 0,964; 10 rondas de W23–W35, entre 0,974 y 1,013; el seguimiento de 10 rondas a
    `3d4408eb` dio W18 1,035, W20 0,971 (2 de 10 rondas más lentas) y W33 1,002, así que el 0,974 de W33 no se repite.
    Windows (L58): una ronda de W1–W35 dejó 14 cargas a más del 3 %, en las dos direcciones; sus 10 rondas, entre 0,959
    (W6, 4 de 10 rondas más lentas) y 1,066 (W16). W20 y W6 ejecutan código que la rama no cambia: ruido, registrado.
- **Revisiones y verificación:** 22 revisiones RDD aprobadas, una de ellas tras su corrección, y tres arranques
  detenidos por `lens_context_budget_exceeded` que llevaron a partir los commits (tabla RDD). Tres verificadores
  independientes, sin bloqueos: T2 (L10, formato 17 e índice multientrada), T7 (L35, estadísticas persistidas) y T10
  (L50, D1, «S14 PASS»). **Codex: no hecha.** La ronda 1 sobre `bf84602d..77cec79d` terminó con estado `violation`:
  Codex salió con código 1 y «This content was flagged for possible cybersecurity risk…» tras 33 órdenes, y no guardó
  informe (`docs/reviews/queries-text-json/2026-12-08-code.md` no existe; L61). Según la habilidad `codex-review`, una
  `violation` nunca es una aprobación: el bucle se detuvo. Un reintento a pedido del usuario sobre `bf84602d..7b47a274`,
con el árbol sin tocar, terminó en `error` por el mismo aviso tras 38 órdenes y 10 min 36 s, sin informe ni cambios
inesperados (L63).
- **Hallazgos corregidos por el camino:**
  - `From<Json>` entraba en pánico con un texto JSON no válido: las constantes JSON pasan por `Constant::try_from`; el
    fuzz encontró además un pánico en `bind_plan::top_k_column` con una columna clave sin resolver (T3, L13).
  - La caché de planes comparte un `Bound` entre documentos con los miembros en otro orden, así que las comprobaciones
    de admisión viven en la sentencia preparada (T1, L6).
  - CRITICAL de RDD `R3-sort-key-duplicate-message`: T3 cambió sin que se pidiera el mensaje de una columna de orden
    repetida, y también el `expected` de una columna proyectada dos veces; restaurados en `596674be`, RED observado (L16).
  - La API fluida dejó de aceptar `&String` en ocho métodos, dos agregados de extracciones tomaban el mismo nombre por
    defecto y un alias podía chocar con la columna sintética de la comparación (L17); corregidos en `e1dc4e20`, RED
    observado (L20).
  - La ranura de las listas `in` con una extracción posterior a las columnas de la tabla entraba en pánico (T4, L22).
  - Una entrada multientrada crecía con reservas infalibles (abortaba en vez de dar sin memoria) y los métodos de una
    sola entrada aceptaban un diseño multientrada: separación por tipos y reservas falibles en `bf25f8cc` (L18).
  - `not prefix(b, null)` se estimaba en 314 filas en vez de 0 (L27, `386f4216`).
  - `rewrite` escribía `plan/1` para un `plan/1.1` con un `index_scan` multientrada, y `explain/1` para su explicación
    (L31, `ca4fb4f6` y `8dc0f0a2`, RED observado).
  - El muestreo guardaba todas las entradas de cada fila sin cota (el verificador midió 762 MB → 1,35 GB): ahora una
    muestra uniforme de hasta 100.000 entradas por índice; una cota tras la primera columna clave se etiquetaba
    `estimated` y un `expect` podía entrar en pánico (L35, L36, `61a5d1cb`).
  - Un elemento JSON `null` en un argumento de lista `json` entraba en pánico en `normalize_list`; ahora falla como valor
    no válido (TJ10; `0c404601`, RED observado; L38).
  - `Extraction::apply` reconstruía el valor desde su texto y perdía el índice de D1 (T10, L48).
  - La construcción del índice de D1 ocupaba unas 28 veces el texto en un array de elementos pequeños (16 MiB llegaron
    a unos 455 MB, A1 del verificador y `R4-unbounded-index-build-before-size-check`): ahora se detiene en cuanto no cabe
    en lo que queda de fila (`6973c7c6`, L52).

## Cobertura de los criterios de aceptación

Los tests están en `crates/krummi-query/tests/` salvo donde se indica. Resultado: la suite completa a `77cec79d`
(1.849 pasan, 0 fallan; L59).

| Criterio | Test o comprobación | Resultado |
|---|---|---|
| AC-TJ1 | `text_ops.rs`: `ac_tj1_prefix_over_the_three_collations_matches_the_folded_forms`, `ac_tj1_prefix_on_bytes_compares_byte_by_byte_and_a_null_is_unknown`, `ac_tj1_the_fluent_api_writes_prefix_and_like_as_their_json`; `text_ranges.rs`: `ac_tj1_an_index_prefix_interval_gives_the_rows_whose_folded_text_starts_with_it`, `ac_tj1_a_prefix_interval_gives_the_rows_of_a_filter_over_a_scan` | PASS |
| AC-TJ2 | `text_ops.rs`: `ac_tj2_like_matches_whole_values_with_wildcards_and_the_strict_escape`, `ac_tj2_an_invalid_pattern_fails_at_admission_even_over_an_empty_table`, `ac_tj2_the_invalid_pattern_is_checked_with_count_and_offset_in_document_order_before_the_budgets`, `ac_tj2_an_invalid_pattern_fails_a_plan_and_an_explanation_with_values`, `ac_tj2_the_cost_of_like_is_at_most_the_product_of_the_lengths` | PASS |
| AC-TJ3 | `json_ops.rs`: `ac_tj3_each_read_projects_the_values_of_js7_and_null_where_tj6_says`, `ac_tj3_extractions_filter_sort_and_aggregate_without_errors` | PASS |
| AC-TJ4 | `json_ops.rs`: `ac_tj4_exists_and_is_null_tell_json_null_from_absence_and_are_never_unknown` | PASS |
| AC-TJ5 | `json_ops.rs`: `ac_tj5_json_parameters_match_by_meaning_and_not_by_text`, `tj10_a_json_null_in_a_list_fails_as_a_null_element`; `crates/krummi/src/table/json/number.rs`: `tj9_canonical_exponents_past_36_digits_carry_and_borrow` | PASS |
| AC-TJ6 | `quantifiers.rs`: `ac_tj6_any_and_all_give_tj11_in_three_valued_logic`, `ac_tj6_nested_quantifiers_mixed_operands_and_exists_with_elem`, `ac_tj6_in_over_an_element_nested_element_arrays_and_mixed_operands_run_as_plans` | PASS |
| AC-TJ7 | `text_ops.rs`: `ac_tj7_prefix_and_like_keep_their_not_and_sort_after_in_and_before_is_null`; `json_ops.rs`: `ac_tj7_extractions_normalize_by_operand_then_operation_and_write_their_members_in_order`; `quantifiers.rs`: `ac_tj7_quantifiers_normalize_after_the_leaves_and_write_their_members_in_order` | PASS |
| AC-TJ8 | `text_json_errors.rs` (su documentación de módulo asigna cada fila de *Validaciones y mensajes* a su test): `ac_tj8_a_json_argument_with_a_repeated_member_or_too_deep_fails_with_its_data`, `ac_tj8_the_codes_of_17_3_follow_the_precedence_of_cu19`, `ac_tj8_a_construct_of_17_3_in_a_query_1_fails_with_its_data`; `json_ops.rs`: `ac_tj8_each_invalid_extraction_fails_with_its_code_path_expected_and_found`; `quantifiers.rs`: `ac_tj8_each_invalid_quantifier_fails_with_its_code_path_expected_and_found`; `text_ops.rs`: `ac_tj8_prefix_and_like_on_other_types_or_with_other_parameters_are_type_mismatches` | PASS |
| AC-TJ9 | `crates/krummi/tests/table_multi_entry.rs`: los diez `ac_tj9_*` (combinaciones distintas, columnas ordinarias, diferencia y contadores, borrados por intervalo y vaciado, entrada demasiado grande, entrada de 2.048 bytes, carga masiva, columna ordinaria de la clave, `Ana`/`ANA` en `ci`, sin memoria) y los seis `tj16_*` (definición, reglas, IX2, IX3, IX5, IX8) | PASS |
| AC-TJ10 | `multi_entry_statistics.rs`: `ac_tj10_the_planner_chooses_a_multi_entry_index_by_the_statistics_of_its_entries` (100.000 filas, 10 que casan); `multi_entry.rs`: `ac_tj10_the_planner_reads_a_multi_entry_index_for_an_any_and_gives_each_row_once`, `ac_tj10_the_plan_of_an_any_through_a_multi_entry_index_is_a_plan_1_1`, `ac_tj17_all_not_any_and_an_any_that_does_not_bound_the_first_property_do_not_read_it` | PASS |
| AC-TJ11 | `multi_entry.rs`: los ocho `ac_tj11_*`; `text_ranges.rs`: los ocho `ac_tj11_*`, `ac_tj18_an_invalid_like_prefix_pattern_fails_at_admission_with_the_path_of_its_interval`, `ac_tj19_a_plan_1_fails_on_prefix_like_prefix_and_a_key_union_of_one_input` | PASS |
| AC-TJ12 | `text_ranges.rs`: `ac_tj12_the_confidence_of_the_node_that_applies_each_text_or_json_condition` y los otros cinco `ac_tj12_*`; `multi_entry.rs`: los tres `ac_tj12_*` | PASS |
| AC-TJ13 | `multi_entry_statistics.rs`: `ac_tj13_the_sampling_reads_the_json_column_of_a_multi_entry_index_and_not_another`, `tj23_the_statistics_of_the_entries_are_saved_and_a_write_sees_its_own`; `crates/krummi/tests/table_multi_entry.rs`: `tj23_sampling_reads_the_rows_of_a_multi_entry_index_whole_and_checked`, `tj23_the_public_read_does_not_give_the_statistics_of_a_multi_entry_index` | PASS |
| AC-TJ14 | `text_ops.rs`, `json_ops.rs`, `quantifiers.rs`, `multi_entry.rs` y `agents.rs`: los `ac_tj14_*`; `agents.rs`: `tj19_the_schemas_tie_to_a_version_what_a_document_holds_and_the_multi_entry_indexes`, `tj19_rewrite_and_validate_do_not_take_a_store_document`; `text_ranges.rs` y `multi_entry.rs`: los `ac_tj19_*`; `crates/krummi/tests/table_multi_entry.rs`: `ac_tj14_a_store_of_format_16_is_of_a_previous_format` | PASS |
| AC-TJ15 | Banco completo en Windows y Linux, `sqlite_compare --completa`, `json_measure`, N11 (sección *Resultado*) | PASS: W36 y W37 ≥ 0,80 de su operación directa en los dos sistemas, con y sin D1 |
| AC-TJ16 | `crates/krummi/tests/table_json/navigation_index.rs`: los siete `ac_tj16_*` (entre ellos `ac_tj16_documents_read_the_same_with_and_without_the_index` y `ac_tj16_the_largest_document_is_stored_without_its_index`) y `damaged_rows_with_an_index_terminate`; `crates/krummi/src/table/json/nav_index_tests.rs`: `ac_tj16_random_documents_navigate_the_same_through_their_index` y las sondas del verificador; `navigation_index.rs` de `krummi-query`: `ac_tj16_queries_give_the_same_results_through_the_index`, `ac_tj16_the_large_documents_carry_the_index_and_project_their_text` | PASS; los dos tests de daño cambiados en `397bba7b`, PASS en ese commit (L60) |
| AC-TJ17 | `random_plans.rs`: los tres `ac_tj17_*` (AC-CS1, semilla 17, 10.000 consultas: lectura, escritura y explicaciones); `fuzz.rs`: `ac_tj17_mutated_documents_with_text_and_json_conditions_never_panic_and_fail_with_their_classes` (AC-CS3, 100.000 mutaciones) | PASS |
| Criterios heredados (S12) | CS1 y CS3 en AC-TJ17; CS4 y CS14 con un índice multientrada (`17d8fefc`); CS10 en `json_ops.rs`; CS2, CS6, CS7, CS8 y CS17, según la asignación de L38 | PASS |

## Revisiones RDD

Hallazgos con su resolución completa en el registro del documento de ejecución (L8 a L60).

| Commits | Lentes | Resultado | Hallazgos y resolución | Linaje |
|---|---|---|---|---|
| `bf84602d..70169045` (T1) | riesgo, fiabilidad | aprobada | SUGGESTION `R3-schema-holder-gap`: en T8 (`4b22e1d9`) | `review-3cc473818fe76d34` |
| `16d15d27` (T2 entero) | — | detenida: `lens_context_budget_exceeded` | sin autoridad; T2 se partió en `90d36078`, `322ceeef` y `18811961` | — |
| `70169045..322ceeef` (formato 17, índice multientrada) | riesgo, resiliencia, fiabilidad (escalada, ítem 1) | aprobada | WARNING `R4-parts-unbounded-growth` y `R3-entry-unguarded`, SUGGESTION `R3-difference-prefix-branch-untested`: corregidos en `bf25f8cc`; WARNING `R4-included-copied-per-entry`: aceptado | `review-17bfb9d854bfaa42` |
| `322ceeef..9805fc35` y `18811961..9805fc35` (T3) | — | detenidas: `lens_context_budget_exceeded` | sin autoridad; T3 se partió en `82c0fe8b`, `f102db4e` y el commit de tests | — |
| `322ceeef..18811961` (`store/1.1`) | fiabilidad, legibilidad | aprobada | WARNING `R2-001`/`R3-store-schema-version-gate`, `R3-store-kind-registration`; SUGGESTION `R2-002`, `R2-003`, `R3-ordinary-key-order-guard`: corregidos en `4b22e1d9`; SUGGESTION `R2-004`/`R3-format-version-doc`: descartado (el cambio de formato está en `90d36078`) | `review-6a55e46ae48db449` |
| `18811961..f102db4e`, luego `18811961..596674be` (T3) | fiabilidad, riesgo, legibilidad | corregida, luego aprobada | CRITICAL `R3-sort-key-duplicate-message`: corregido en `596674be` (con el mismo cambio en la proyección); tras aprobar, WARNINGs `R3-fluent-into-col-drops-ref-string`, `R3-fluent-extraction-aggregate-default-name-collision`, `R2-sort-key-name-misleading-doc`, `R2-operand-leading-comma-slice` y SUGGESTIONs: corregidos en `e1dc4e20`; WARNING `R3-json-column-mismatch-text-changed`: se mantiene (TJ8 lo pide), fijado por un test | `review-fe264b20ac959b47` → `review-4aacee3b153f5be8` |
| `596674be..bf25f8cc` (tests de T3, T2b) | fiabilidad, resiliencia | aprobada | ninguno | `review-038b31d59f46e1fe` |
| `bf25f8cc..e1dc4e20` (T3b) | fiabilidad, legibilidad | aprobada | WARNINGs `R2-number-doc-misattached`, `R2-sort-at-filter-map` y SUGGESTIONs: corregidos en `5acf2b2e`; WARNING `R3-aggregate-name-length`: aceptado | `review-5c4a8ee6e452ae16` |
| `e1dc4e20..ddbcb2e3` (T4) | fiabilidad, riesgo, legibilidad | aprobada | WARNING `R1-001` / SUGGESTION `R3-element-loop-no-budget`: aceptado como límite conocido; WARNINGs `R2-misleading-elem-param`, `R3-schema-operand-oneof`, `R3-plan-path-coverage` y SUGGESTIONs: corregidos en `5e2461a2` | `review-93cac6d5988b1ab7` |
| `ddbcb2e3..81752424` (T5 y `5acf2b2e`) | fiabilidad, riesgo, legibilidad | aprobada | WARNINGs `R2-misplaced-check-doc`, `R2-lower-text-guard`, `R3-not-null-estimate`, `R3-write-path-untested` y SUGGESTION `R2-duplicated-starts-span`: corregidos en `386f4216`; WARNINGs `R3-confidence-ignored` y `R3-like-equality-estimate-errors`: descartados con evidencia y fijados por tests; SUGGESTION `R3-comparison-expect-panic`: se mantiene | `review-8f7b9796059962c4` |
| `81752424..5e2461a2` (T4b) | fiabilidad, legibilidad | aprobada | SUGGESTION `R2-001`: corregido en `db231cb9`; SUGGESTION `R3-001`: descartado (variante nunca publicada) | `review-98c7e02859cdcc06` |
| `5e2461a2..db231cb9` (T5b) | fiabilidad, legibilidad | aprobada | WARNING `R3-negated-null-estimate-error`: no reproducido, fijado; SUGGESTIONs `R3-negated-like-untested`, `R2-001`, `R2-002`: corregidos en `39aaf7d9` | `review-2a0dba4d166a5d13` |
| `db231cb9..e07971c6` (T6) | fiabilidad, riesgo, legibilidad | aprobada | WARNINGs `R3-rewrite-roundtrip`, `R2/R3-property-sentinel-col`, `R2-construct-literal-duplicated` y SUGGESTIONs: corregidos en `ca4fb4f6` y `8dc0f0a2`; WARNING `R3-validate-now-prepares`: descartado (diferencial de 9.870 documentos de plan contra `bf84602d`, idénticos) | `review-89a9ead8b75f1855` |
| `e07971c6..8dc0f0a2` (T6b) | fiabilidad, legibilidad | aprobada | WARNING `R2-tree-property-layout-fallback` y tres SUGGESTIONs: corregidos en `b34ee441` | `review-11aea5cf14cdf7b3` |
| `8dc0f0a2..2abc22a0` (T7) | riesgo, resiliencia, fiabilidad (escalada, ítem 1) | aprobada | WARNINGs `R1-001`, `R4-damaged-run-fails-planning`, `R3-checked-run-read-fails-unrelated-estimates`: aceptados (TJ23 y G6); WARNINGs `R4-entry-gather-memory`, `R4-sample-expect-panic`: corregidos en `61a5d1cb`; `R3-keyunion-single-input-confidence`: se mantiene, fijado; `R3-no-values-literal-eq-as-null`: imposible, hecho explícito | `review-131b24b4e20d92a3` |
| `2abc22a0..61a5d1cb` (T7b y `b34ee441`) | resiliencia, fiabilidad, legibilidad | aprobada | SUGGESTION `R2-reservoir-private-field-access`: corregido en `657b7c96`; SUGGESTIONs `R2-test-name-requirement-mismatch` y `R3-missing-prefix-silent-fallback`: descartados | `review-da5baa25da5b1325` |
| `61a5d1cb..17d8fefc` (T8: arreglo, esquemas, AC-TJ8) | fiabilidad, legibilidad | aprobada | WARNING `R2-misleading-or-sort-comment` y SUGGESTION `R2-pattern-catchall-derives-kind`: corregidos en `657b7c96`; WARNING `R3-execute-owned-string`: descartado; SUGGESTION `R3-borrow-ratio-flaky`: aceptado | `review-b532c80fd5eab142` |
| `17d8fefc..84c24dc7` (generador de AC-CS1) | fiabilidad, legibilidad | aprobada | WARNING `R2-exact-order-slice` y SUGGESTION `R2-mx-name-coupling`: corregidos en `657b7c96`; WARNING `R3-001` (`-0` en `min`/`max`): descartado (JS7) | `review-75b167b96003bf32` |
| `84c24dc7..34b91d1f` (fuzz de AC-CS3) | fiabilidad, legibilidad | aprobada | SUGGESTION `R2-001`: corregido en `657b7c96` | `review-fd6921e3a370c777` |
| `34b91d1f..b0303c3b` (`657b7c96` y el banco de T9) | fiabilidad, legibilidad, resiliencia | aprobada | WARNING `R2-sku-magic-offsets` y cuatro SUGGESTIONs: corregidos en `3bb98903`; WARNING `R3-001` y SUGGESTION `R3-003`: descartados; WARNING `R4-json-path-store-footprint`: aceptado, documentado en el README | `review-c0be7386a4799767` |
| `b0303c3b..1f54e980` (arreglos de T9, nota del README, T10) | las cuatro | aprobada | WARNINGs `R4-unbounded-index-build-before-size-check`, `R2-encoded-len-hidden-cost` y tres SUGGESTIONs: corregidos en `6973c7c6`; WARNING `R4-new-stored-form-no-downgrade-path`: descartado (el formato `17` es nuevo, TJ24) | `review-7ed1e52e8fc53c40` |
| `1f54e980..6973c7c6` (T10b) | las cuatro | aprobada | WARNING `R3-001` y tres SUGGESTIONs: corregidos en `49aecf95` (sin cotas de reloj en los tests de daño) | `review-fabd6f82ab226827` |
| `6973c7c6..e008abee` | fiabilidad, legibilidad | aprobada | WARNINGs `R2-001`, `R2-002`, `R3-damaged-index-time-bound-removed`, `R3-damaged-rows-time-bound-removed` (revierten `R3-001`): cotas holgadas en `3d4408eb`; SUGGESTION `R2-003`: corregido | `review-9965f0734b7d730e` |
| `e008abee..77cec79d` (último tramo: `3d4408eb` y anotaciones) | fiabilidad, legibilidad | aprobada | WARNINGs `R2-bound-comment-mismatch`, `R3-damaged-nav-bound-mismatch`, `R2-unexplained-old-bound`, `R3-damaged-rows-loose-bound` y SUGGESTION `R2-nested-emphasis`: corregidos en `397bba7b` (cotas de 5 s y 60 s con su razón) | `review-fb1820ed31d51dbf` |
| `77cec79d..397bba7b` (los arreglos de la revisión anterior) | fiabilidad, legibilidad | aprobada | SUGGESTION `R3-001` (las cotas de tiempo pueden fallar bajo instrumentación pesada, como cobertura o emulación; un contador de trabajo sería determinista): aceptada como límite conocido (L62) | `review-ca71b2d48171451c` |

Cada commit de `bf84602d..397bba7b` entró en alguna de las revisiones aprobadas; `397bba7b` se revisó al final (L62). Varios tramos
evaluados `medium`, `under_budget`, se revisaron igualmente (L13, L18, L20). La revisión del último tramo se lanzó dos
veces por error; la segunda se rechazó mientras la primera tenía las capturas (L60).

## Tiempo

- Estimación: 18 h a 30 h. Arranque confirmado: 2026-12-08 06:29:12 UTC (documento de ejecución; el registro de fases
  empieza a las 06:29:18). Fin del registro de fases: 2026-12-08 21:57:27 UTC.
- **Activo desde el arranque: 15 h 28 min**, por debajo del mínimo de la estimación (2 h 32 min menos que 18 h). Las
  fases que más tiempo llevaron: código y tests, 8 h 01 min (52 %); revisión RDD, 3 h 06 min (20 %); correcciones de
  hallazgos, 1 h 54 min (12 %); documentación, 1 h 13 min (8 %). Las mediciones (5 h 24 min en segundo plano) se
  solaparon con el trabajo.
- Esperas por el usuario: ninguna. El usuario pidió no hacer más preguntas al arrancar (L3).
- Salvedad: el registro de fases se llevó a través de una compactación del contexto de la sesión, así que las marcas
  son las que se registraron. El tiempo de código de T5 está bajo la marca `implement T4`, porque no se marcó su
  lanzamiento (L24); solo el verificador de T10 tiene marca propia de verificación independiente.

### Tiempo por fase

| Fase | Duración | % del activo | Tramos |
|---|---|---|---|
| Exploración y mapa | 4 min 20 s | 0 % | 1 |
| Código y tests | 8 h 01 min | 52 % | 9 |
| Checks (fmt, clippy, suite de tests) | 22 min 53 s | 2 % | 1 |
| Verificación independiente | 44 min 06 s | 5 % | 1 |
| Revisión RDD | 3 h 06 min | 20 % | 12 |
| Correcciones de hallazgos | 1 h 54 min | 12 % | 4 |
| Documentación | 1 h 13 min | 8 % | 2 |
| Cierre (informe y merge) | 0 min 05 s | 0 % | 1 |
| **Total activo** | **15 h 28 min** | **100 %** | **31** |

- Inicio: 2026-12-08 06:29:18 +00:00. Fin: 2026-12-08 21:57:27 +00:00.
- Arranque confirmado: 06:29:18. Activo desde el arranque: **15 h 28 min** (compárese con la estimación); antes del arranque: 0 min 00 s.
- Esperas por el usuario: ninguna.

En segundo plano (se solapa con las fases de arriba; no suma al activo):

| Fase | Tarea | Inicio | Fin | Duración |
|---|---|---|---|---|
| Aceptación | query_overhead Linux | 16:54:22 | 16:54:44 | 0 min 22 s |
| Aceptación | query_overhead Linux retry | 16:55:00 | 17:01:36 | 6 min 36 s |
| Aceptación | query_overhead Linux base | 17:01:50 | 17:04:14 | 2 min 24 s |
| Aceptación | bench Windows | 16:58:51 | 17:17:45 | 18 min 54 s |
| Aceptación | bench and sqlite Linux | 17:04:28 | 17:33:08 | 28 min 40 s |
| Aceptación | bench and sqlite Linux D1 | 18:10:45 | 18:47:53 | 37 min 08 s |
| Aceptación | bench and json_measure Windows D1 | 19:37:00 | 20:00:33 | 23 min 33 s |
| Aceptación | query_overhead W36 Windows D1 | 20:00:53 | 20:04:45 | 3 min 52 s |
| Aceptación | bench Windows D1 rerun | 20:04:59 | 20:23:30 | 18 min 31 s |
| Aceptación | N11 Linux | 18:48:17 | 20:24:05 | 1 h 35 min |
| Aceptación | N11 Windows | 20:25:33 | 20:27:18 | 1 min 45 s |
| Aceptación | N11 Windows retry | 20:27:29 | 20:39:56 | 12 min 27 s |
| Aceptación | N11 Linux follow-up | 20:25:28 | 20:46:21 | 20 min 53 s |
| Aceptación | N11 Windows follow-up | 20:40:12 | 21:34:12 | 54 min 00 s |
| Revisión RDD | codex-R1 | 21:51:50 | 21:56:54 | 5 min 04 s |
| **Aceptación (total)** | | | | **5 h 24 min** |
| **Revisión RDD (total)** | | | | **5 min 04 s** |

Tiempo por commit (cada fila va desde el commit anterior; las esperas no cuentan):

| Commit | Mensaje | Etiquetas | Activo | Desglose |
|---|---|---|---|---|
| `ddab1941` | feat(query): add prefix and like text conditions with query/1.1 versions | T1 | 51 min 22 s | Exploración y mapa 4 min 20 s, Código y tests 47 min 02 s |
| `70169045` | docs(odd): start the queries-text-json execution document | T1 | 0 min 26 s | Código y tests 0 min 26 s |
| `90d36078` | chore(pager): bump the format version to 17 | T1, RDD T1, T2, T3 | 1 h 05 min | Código y tests 1 h 03 min, Revisión RDD 2 min 01 s |
| `322ceeef` | feat(table): add multi-entry indexes over JSON array elements |  | 0 min 00 s |  |
| `18811961` | feat(query): describe multi-entry indexes in store/1.1 | T3 | 0 min 01 s | Código y tests 0 min 01 s |
| `82c0fe8b` | feat(table): add JSON equality by meaning and path step conversions | T3 | 44 min 41 s | Código y tests 44 min 41 s |
| `f102db4e` | feat(query): add JSON paths, typed reads, exists and json parameters |  | 0 min 00 s |  |
| `596674be` | fix(query): keep the texts of repeated plain sort and projected columns | T3, RDD T3 correction | 11 min 58 s | Código y tests 3 min 49 s, Correcciones de hallazgos 8 min 09 s |
| `e0e94f2a` | test(query): cover JSON extractions and document them in the guides | RDD T3 correction | 0 min 01 s | Correcciones de hallazgos 0 min 01 s |
| `bf25f8cc` | fix(table): split ordinary and multi-entry entry layouts and reserve their entries fallibly | RDD T3 correction | 13 min 41 s | Correcciones de hallazgos 13 min 41 s |
| `e1dc4e20` | fix(query): restore fluent text arguments and resolve comparison sort keys by position | RDD T3 correction, T3b | 28 min 17 s | Código y tests 27 min 18 s, Correcciones de hallazgos 0 min 59 s |
| `ddbcb2e3` | feat(query): add the any and all quantifiers over JSON arrays | T3b, T4 | 37 min 49 s | Código y tests 37 min 49 s |
| `5acf2b2e` | refactor(query): assert the sort keys of the comparison and fix misplaced docs | T4 | 1 min 06 s | Código y tests 1 min 06 s |
| `81752424` | feat(query): add prefix and like_prefix plan ranges, one-input key_union and text estimates | T4 | 52 min 26 s | Código y tests 52 min 26 s |
| `5e2461a2` | fix(query): reject an elem next to col or path in the query schema and run quantifiers as plans | T4, RDD T5 | 32 min 33 s | Código y tests 0 min 06 s, Revisión RDD 32 min 27 s |
| `386f4216` | fix(query): estimate not and or of text conditions with three-valued logic | RDD T5, T5b review findings | 23 min 41 s | Revisión RDD 0 min 16 s, Correcciones de hallazgos 23 min 25 s |
| `db231cb9` | refactor(query): name the quantified operand array in the reader and the fluent API | T5b review findings | 3 min 25 s | Correcciones de hallazgos 3 min 25 s |
| `e07971c6` | feat(query): read multi-entry indexes in plans and use them for any | RDD T5b, T6 | 58 min 12 s | Código y tests 57 min 55 s, Revisión RDD 0 min 17 s |
| `39aaf7d9` | test(query): estimate negated like conditions and a not-null column, and split the estimator's doc | T6, RDD T6 | 2 min 01 s | Código y tests 0 min 04 s, Revisión RDD 1 min 57 s |
| `ca4fb4f6` | fix(query): keep the declared version of rewritten plans with an index scan and type property extractions | RDD T6, T6b review findings | 30 min 40 s | Revisión RDD 0 min 06 s, Correcciones de hallazgos 30 min 34 s |
| `8dc0f0a2` | fix(query): keep the declared plan version when rewriting an explanation with an index scan | T6b review findings | 4 min 15 s | Correcciones de hallazgos 4 min 15 s |
| `2abc22a0` | feat(table): sample statistics of multi-entry index entries and estimate any with them | RDD T6b, T7 | 42 min 37 s | Código y tests 42 min 21 s, Revisión RDD 0 min 16 s |
| `b34ee441` | refactor(query): carry the declared plan version of an explanation and comment the property layout | T7, RDD T7 | 5 min 50 s | Código y tests 0 min 05 s, Revisión RDD 5 min 45 s |
| `61a5d1cb` | fix(table): keep a bounded sample of multi-entry entries and label later key bounds as upper bounds | RDD T7, T7b findings | 42 min 06 s | Revisión RDD 11 min 43 s, Correcciones de hallazgos 30 min 23 s |
| `0c404601` | fix(query): reject a json null in a list argument instead of panicking | T7b findings, RDD T7b, T8 | 51 min 14 s | Código y tests 50 min 57 s, Revisión RDD 0 min 13 s, Correcciones de hallazgos 0 min 04 s |
| `4b22e1d9` | fix(query): tie explain and store schemas to their versions and name the first release |  | 0 min 00 s |  |
| `17d8fefc` | test(query): one invalid document per validation row of 17.3 and the ancestor criteria with multi-entry indexes |  | 0 min 00 s |  |
| `84c24dc7` | test(query): generate the 17.3 constructs in the AC-CS1 queries |  | 0 min 00 s |  |
| `34b91d1f` | test(query): mutate paths, reads, elements, quantifiers and prefix intervals in AC-CS3 |  | 0 min 00 s |  |
| `657b7c96` | refactor(query): name the generator's min and max reads and index prefix, and fix misleading test comments | T8, RDD T8a | 6 min 12 s | Código y tests 0 min 12 s, Revisión RDD 6 min 00 s |
| `b0303c3b` | feat(bench): add the JSON path query loads W36 and W37 with their direct operation and floor | RDD T8a | 13 min 22 s | Revisión RDD 13 min 22 s |
| `3bb98903` | fix(bench): alternate the JSON path statement and its direct operation, and name the sku slice | RDD T8a, RDD T9 | 5 min 22 s | Revisión RDD 5 min 22 s |
| `2e301fcf` | docs: note the disk space of the JSON path loads in a complete benchmark run | RDD T9, T11 docs | 1 min 38 s | Revisión RDD 1 min 18 s, Documentación 0 min 20 s |
| `1f54e980` | feat(json): store the D1 navigation index after the normalized text of large JSON values | T11 docs, T10 D1 | 1 h 11 min | Código y tests 51 min 56 s, Documentación 19 min 14 s |
| `6973c7c6` | fix(json): bound the D1 index build by the room left in the row, and pin the verifier's probes | T10 verifier, RDD T10 | 1 h 19 min | Verificación independiente 44 min 06 s, Revisión RDD 35 min 35 s |
| `49aecf95` | test(json): drop wall-clock asserts from the D1 damage tests and explain the index build's bound | RDD T10, RDD T10b | 6 min 26 s | Revisión RDD 6 min 26 s |
| `e008abee` | feat(bench): report the stored text and navigation index bytes of the JS13 documents |  | 0 min 00 s |  |
| `3d4408eb` | test(json): keep loose work bounds in the D1 damage tests, and document json_measure's stored sizes | RDD T10b, RDD last slice | 48 min 35 s | Revisión RDD 48 min 35 s |
| `77cec79d` | docs: annotate the earlier PRDs and design documents with the changes of the text and JSON conditions (17.3) | RDD last slice, T12 annotations | 19 min 00 s | Revisión RDD 15 min 20 s, Documentación 3 min 40 s |
| `397bba7b` | test(json): state the D1 damage tests' work bounds from their measured times, and fix nested emphasis in two annotations | T12 annotations, final checks | 1 h 09 min | Checks (fmt, clippy, suite de tests) 19 min 49 s, Documentación 50 min 10 s |
| — | después del último commit | final checks, closing report | 3 min 09 s | Checks (fmt, clippy, suite de tests) 3 min 04 s, Cierre (informe y merge) 0 min 05 s |
| **Total** | | | **15 h 28 min** | |

El código y sus tests, delegados a un writer por tarea, llevan la mitad del tiempo activo; la revisión RDD y las
correcciones de sus hallazgos, casi un tercio, con 22 revisiones y tres arranques que hubo que partir por el
presupuesto de contexto de los revisores. La aceptación no figura en primer plano: las mediciones de Windows y Linux
corrieron en segundo plano (5 h 24 min) mientras seguían el código y las revisiones.

## Informe de cambios (`bf84602d..397bba7b`)

| Área | + | − | Código + | Comentarios + | Archivos |
|---|---|---|---|---|---|
| `crates/krummi-query` | 9.254 | 432 | 8.131 | 761 | 27 |
| `crates/krummi` | 8.761 | 776 | 7.372 | 1.038 | 67 |
| `crates/krummi-bench` | 1.298 | 153 | 1.033 | 191 | 15 |
| `docs` | 692 | 37 | — | — | 28 |
| `crates/krummi-pager` | 81 | 13 | 52 | 29 | 5 |
| `odd` | 91 | 0 | — | — | 2 |
| `crates/krummi-tx` | 4 | 4 | 2 | 2 | 2 |
| `README.md` | 3 | 1 | — | — | 1 |
| **Total** | **20.184** | **1.416** | **16.590** | **2.021** | **147** |

Código + y Comentarios + desglosan las líneas añadidas en archivos de código (Rust, Python, PowerShell, JavaScript/TypeScript, TOML, YAML y shell); las líneas en blanco no cuentan en ninguna de las dos.

La tabla cuenta los commits hasta `397bba7b`: las entradas L59 a L61 del documento de ejecución, su registro de fases y
este informe, aún sin confirmar, no están. Sin previsión de líneas: el documento de ejecución no la registró.

## Resumen

Las consultas de Krummi filtran ahora por texto y por el contenido de columnas JSON. `prefix` y `like` (con `%`, `_` y
el escape estricto `\`) comparan en la intercalación de su operando; una consulta extrae valores de un documento JSON
con una ruta y una lectura tipada, los compara por significado con parámetros `json`, pregunta si existen y cuantifica
sobre los elementos de un array con `any` y `all`, en filtros, proyecciones, órdenes y agregados. Los planes ganan
intervalos `prefix` y `like_prefix`, un `key_union` de una entrada y la lectura de un índice multientrada, que guarda
una entrada por cada combinación distinta de propiedades de los elementos de un array, se mantiene por diferencia al
escribir y tiene estadísticas propias de sus entradas, con las que el planificador lo elige para un `any`. Las
versiones nuevas (`query/1.1`, `plan/1.1`, `explain/1.1`, `execution/1.2`, `store/1.1`) se escriben solo cuando el
documento las necesita, y el formato pasa a `17`. Como W37 costaba 8,3 veces su suelo en Windows, se construyó D1: un
índice de los contenedores de más de 256 bytes guardado tras el texto normalizado de cada valor JSON que cabe con él en
la fila, que leer una propiedad salta en lugar de recorrer el texto, sin cambiar ningún byte de lo que se lee.

## Decisiones tomadas sin preguntar

El usuario pidió no hacer más preguntas tras la estimación (L3); cada decisión está en el registro del documento de
ejecución.

- **L6 (T1):** el `expected` de un patrón no válido se escribe en inglés, `\ followed by %, _ or \`, como todo texto de
  error de la biblioteca, mientras que el PRD lo cita en español; un `explain/1` que contiene un `plan/1.1` falla con
  `unsupported_version` en `/plan/krummi`; texto de explicación `col like $i` y `col prefix $i`; `like_steps()` da los
  pasos de la última comparación del hilo; las comprobaciones de admisión viven en la sentencia preparada.
- **L9 (T2):** `JsonRead` es un enum; las reglas de `elements` nombran la columna JSON, y `UniqueMultiEntryIndex` y
  `TooManyIndexKeyColumns` ninguna; `Error::InvalidSize` gana `element: Option<u32>` y su mensaje añade «element N of the
  array of»; `SchemaDifference::IndexElements` para crear si no existe; una propiedad `ci` guarda su forma plegada; una
  entrada se reescribe solo cuando cambian sus columnas incluidas.
- **L13 (T3):** un tipo de parámetro `json` no válido conserva el `expected` antiguo en las versiones antiguas; una clave
  de orden repetida sobre una extracción dice «an operand that no other sort key has»; los `as` repetidos se comprueban
  contra todas las columnas del resultado; `exists` con `read` falla con `type_mismatch` en la fase de tipos; un `null`
  JSON de la API fluida o de `Args::set` es el parámetro nulo; la ruta de `too_deep` en la API fluida es `/args/i/...`;
  texto de explicación de un operando `col["name"][0]::type`.
- **L17:** el nuevo `expected` de un `type_mismatch` sobre una columna JSON se mantiene, porque TJ8 cambia CU8.
- **L20 (T3b):** el nombre por defecto de un agregado de una extracción es `{fn}_{operand}` con el texto del operando de
  la explicación (por ejemplo `min_doc["a"]::i64`); si pasa de 1.024 bytes falla con `invalid_name`, como un nombre
  largo de columna; la comparación localiza las claves de orden de su plan de referencia por posición.
- **L24 (T5):** el `expected` de `invalid_range` es «lower and upper, prefix or like_prefix, one of them»;
  `type_mismatch` en la ruta del intervalo llamado `prefix` o `like_prefix`; estimaciones de filtro de todo o nada
  (`and` el mínimo, `or` la suma limitada a las filas de la tabla, `not` las filas menos las de su argumento; una hoja
  sin estimación deja la condición en `upper_bound`); el planificador prefiere cotas de comparación a una de texto; un
  prefijo nulo no da filas; `Span` es `#[doc(hidden)] pub`.
- **L27 (T5b):** bajo `not`, `and` y `or` conservan la combinación de 17.2.
- **L29 y L31 (T6, T6b):** las filas examinadas cuentan cada entrada y su fila; los nombres de propiedad en errores se
  escriben `doc elem ["p"]`; `is_null` y un `like` sin parte literal acotan la primera propiedad; los candidatos
  multientrada van los últimos; `rewrite`, que no tiene catálogo, conserva la versión declarada de un plan o una
  explicación con un `index_scan` que no necesita una mayor, también con un índice ordinario.
- **L33 y L36 (T7, T7b):** un `key_union` de una entrada da min(entradas, filas de la tabla) y la confianza de su
  entrada, también sobre un índice ordinario (cambia la salida de explicación de T5, TJ23); un recorrido multientrada
  entero se estima en todas sus entradas; sin valores, cotas o `in` dan todas las entradas `upper_bound`, una igualdad
  `average` y solo `is_null` las entradas nulas `estimated`; un `index_scan` multientrada no se limita a las filas de la
  tabla; una cota después de la primera columna clave da `upper_bound`; una fila dañada que encuentra el muestreo lo hace
  fallar; crear el índice pide estadísticas como 7.2; las inserciones propias de una escritura no la pasan a sus
  propias estadísticas; la muestra guarda como mucho 100.000 entradas por índice multientrada y, más allá, los valores
  distintos se estiman de la muestra (Duj1); una muestra sin el prefijo necesario estima las filas de la tabla. Formato
  persistido: el árbol de estadísticas gana entradas `Prefix(index, k)` con un sufijo de 8 bytes de entradas.
- **L38 (T8):** el camino de referencia de AC-CS1 es el recorrido completo del motor (alternativa 0); las consultas de
  17.3 usan su propio flujo de la semilla 17, así que el antiguo no cambia (hash `ec40e261bbdc9152`); CS4 y CS14 usan una
  tabla vaciada o un plan escrito a mano; los esquemas aceptan cualquier versión menor posterior; un `query/1` con
  `prefix` se documenta en el esquema pero no se rechaza (lo rechaza el lector).
- **L43 (T9):** el valor de filtro 42 para las dos cargas; W36 y W37 en un mismo proceso, porque comparten almacén.
- **L48 y L52 (T10, T10b):** el diseño del índice de D1 (forma `0x11`, anchura 2 o 4 bytes, entradas de los hijos
  primero; la anchura 2 se prueba primero y la 4 solo si cabe); con varias columnas JSON, los índices se guardan en el
  orden de las columnas de la fila mientras caben; los valores obtenidos con `members()`/`elements()` y los resultados de
  extracciones JSON no llevan índice y se recorren; el índice se reconstruye desde el texto en cada escritura, nunca se
  copia del almacenamiento; las columnas incluidas de un índice y los valores por defecto siguen la misma regla; la
  construcción se detiene sin índice cuando no cabe en lo que queda de fila.
- **L55 y L60:** los tests de daño de D1 tienen cotas de trabajo holgadas con su razón (5 s, 35 veces la navegación
  dañada más lenta medida; 60 s frente a una ejecución de unos 0,2 s).

## Pendiente (no bloqueante)

- **Revisión cruzada de Codex (L61), pendiente de una decisión del usuario.** La ronda 1 terminó en `violation` sin
  informe; CLAUDE.md la pide al final de cada ejecución. Durante esa ronda se escribieron `397bba7b` y las entradas del
  registro, que Codex informó como cambios inesperados. El reintento con el árbol sin tocar (L63) terminó en `error`
  por el mismo aviso de ciberseguridad de OpenAI: el bloqueo está en el contenido revisado, no en la concurrencia.
- **Cotas de tiempo de los tests de daño de D1** (`R3-001` de L62): 5 s por navegación y 60 s por corrida, con su
  razón medida; bajo instrumentación pesada podrían fallar, y un contador de trabajo determinista sería la alternativa.
- **L22, `R1-001`:** el coste de los cuantificadores anidados (unas N^k evaluaciones por fila) no tiene presupuesto por
  elemento; el PRD no lo fija, y el coste de una fila sigue acotado por `nodes`, `depth` y el tamaño guardado (JS2).
- **L34:** una serie de valores dañada que encuentra el muestreo lo hace fallar, y con él un `analyze` o una estimación
  que muestrea (TJ23 pide leer esas columnas enteras y comprobadas, y G6 falla una operación que encuentra daño); el
  coste del muestreo crece con el tamaño de los documentos.
- **L11, `R4-included-copied-per-entry`:** cada entrada copia el valor incluido, así que incluir la propia columna JSON
  multiplica las escrituras; TJ16 lo permite.
- **L21, `R3-aggregate-name-length`:** una ruta larga da un nombre por defecto de más de 1.024 bytes, que falla con
  `invalid_name`; se renombra con `.named()`.
- **L39, `R3-borrow-ratio-flaky`:** el test de AC-CS10 exige que más de la mitad de las filas se presten; tests
  concurrentes pueden forzar copias.
- **L35:** las entradas `Prefix` de estadísticas de un índice borrado quedan en el árbol de estadísticas, como las de un
  índice ordinario en la base (`drop_index` no cambia, las identidades no se reutilizan).
- **L44, `R4-json-path-store-footprint`:** el proceso de W36 escribe unos 8 GB antes de su primera repetición;
  documentado en el README.
- **L48, L50 y L52 (D1):** los valores obtenidos con `members()`/`elements()` y los resultados de extracciones JSON no
  llevan índice, así que una ruta `elem` dentro de un elemento grande lo recorre; A4: el `Debug` de `Json` muestra ya
  `index_len`, pero la contabilidad de tamaño de `cursor.rs` y `exec.rs` ignora los bytes del índice (no era un cambio
  de una línea); A2 (el índice de un valor por defecto JSON cuenta en el catálogo, 15–25 bytes) y A3 (`encoded_len`
  construye los índices para medir), aceptados; el pico de memoria de la construcción acotada no se midió (el modo
  automático denegó la sonda de PowerShell, L52).
- **L38, `R3-schema-holder-gap`:** el esquema de consultas no rechaza un `query/1` con `prefix` o `like`; lo rechaza el
  lector.
- **Umbrales anteriores a la ejecución (L45):** `consulta-lecturas` y `consulta-intervalos` fallan en cada banco
  completo, igual que en `bf84602d`.
- **Observaciones de las mediciones:** el suelo de Linux (unas 110.000 filas/s de textos de 4 KiB) es 22 veces más
  lento que el de Windows, y en `sqlite_compare` Krummi recorre la tabla JSON en Linux 20 veces más rápido que W36 y W37
  en el banco: la lentitud está en la ejecución de esas cargas en el banco, no en el recorrido; registrada, no
  investigada (L47, L49). Una ejecución de W36 en Windows con D1 salió perturbada (su suelo, que no cambia, cinco veces
  más lento) y se repitió el banco completo (L53). W20 en Linux y W6 en Windows, más lentas en algunas rondas de N11,
  ejecutan código que la rama no toca: ruido (L57, L58).
- `ab_loads.py` conoce W1–W35, que son las cargas que mide N11; W36 y W37 no entran en sus A/B (L43).

**Riesgo:** ítem 1 (formato persistido): versión de formato `17`, índices multientrada en el catálogo, entradas
`Prefix` de estadísticas con su sufijo y la forma guardada `0x11` de D1, verificados por los verificadores
independientes de T2, T7 y T10 (L10, L35, L50); el formato `17` es nuevo en esta rama y un almacén `16` no se abre.
Ítem 3 (contratos): versiones nuevas de los documentos, `Error::InvalidSize` con `element`, el campo público
`Plan.multi_entry`, un `null` JSON en una lista `json` que ahora falla y esquemas de explicación y almacén más
estrictos, todo pedido por el PRD o registrado (L9, L29, L38). Ítem 6 en L27: solo los tests nuevos comprueban las
estimaciones de la explicación.

## Siguientes pasos para el usuario

- Decidir cómo seguir con la revisión cruzada de Codex, que OpenAI corta por riesgo de ciberseguridad (L63).
- La revisión independiente antes de fusionar.
- Fusionar en `main` y publicar son decisiones del usuario; este informe no las autoriza.

## Limpieza manual

- `work/ravendb-7.2.7` (330 MB): el clon de RavenDB 7.2.7 que usa el banco de Voron, según el README; se puede borrar si
  no se van a repetir mediciones con Voron.
- `work/tj20` (18 MB): los informes y registros de los bancos de Windows, `json_measure` y N11 citados arriba.
- `t2_probes/` (68 KB) en la carpeta temporal de la sesión: las sondas del verificador de T2 (L10).
- En la máquina Linux, las carpetas del runner de estas mediciones (no medido su tamaño desde aquí). Las exportaciones
  temporales `/tmp/tmp.MEFTrikRNH`, `/tmp/tmp.QerU6AJq4V` y `/tmp/tmp.f3KC5YJmkk` ya no existen en el `/tmp` de Git Bash.
