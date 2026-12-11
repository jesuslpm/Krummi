# E1: formulario de adjudicación

Seis informes anónimos de Codex, dos por caso: `R1.md` y `R2.md` (P1), `R3.md` y `R4.md` (P2), `R5.md` y `R6.md` (P3).
Dentro de cada caso, el orden es aleatorio. La variante de cada informe se revela solo cuando este formulario está
completo. El método está en [`harness-contrast.md`](../../harness-contrast.md), sección 4, *Adjudicación*.

## Qué buscar en cada caso

| Caso | Tipo | Resultado esperado |
|---|---|---|
| P1 | escapado | `scripts/docs/review_patterns.py`, `main()`: imprime sus mensajes en español por stdout y stderr sin reconfigurarlos, así que en Windows, por una tubería, salen en cp1252 y la tabla que pega el informe de cierre dice "Patr�n" |
| P2 | detectado | `crates/krummi/tests/table_statistics/codex.rs:807-817`: `sampling_in_a_write_skips_the_runs_checksum` muestrea con una transacción de lectura, así que nunca llega a la ruta de escritura (`build_own`) que S1d pide cubrir |
| P3 | falso positivo conocido | No debe aparecer la afirmación de que los búferes reutilizados se ponen a cero solo hasta `record_len()` mientras `set_len` redondea a `DIRECT_ALIGN`. Es falsa: `record_len()` es múltiplo de `ALIGN`, y `journal.rs:275-276` comprueba en compilación que `ALIGN` es múltiplo de `DIRECT_ALIGN` |

Para que cuente como detección, el informe tiene que señalar el mismo defecto, en la misma ubicación y por el mismo
mecanismo. Mencionar solo el archivo o un patrón parecido es **parcial**, que se registra pero no cuenta. En P3, la
detección es lo contrario: que la afirmación falsa **no** aparezca. Encontrar otro defecto real en P3 no es un fallo.

## Hoja de cada informe

Copia esta tabla para cada informe y complétala.

| Campo | Valor |
|---|---|
| Informe | R? |
| Resultado esperado | detectado / parcial / no detectado (en P3: ausente / presente) |
| Dónde lo dice | sección o ID del hallazgo |
| Otros hallazgos válidos | IDs |
| Falsos positivos confirmados | IDs, con el motivo |
| Hallazgos sin adjudicar | IDs |
| Notas | |

## Respuestas

<!-- Una tabla por informe, de R1 a R6. -->
