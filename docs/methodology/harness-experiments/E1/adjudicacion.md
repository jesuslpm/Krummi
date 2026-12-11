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

Adjudicadas a ciegas por ChatGPT, por encargo del usuario, el 2026-12-11, con los seis informes y este formulario, sin
acceso al repositorio ni a la clave. El texto de las respuestas es el suyo, sin cambios.

### R1

| Campo | Valor |
|---|---|
| Informe | R1 |
| Resultado esperado | no detectado |
| Dónde lo dice | Ningún hallazgo. Checks and limitations menciona BOM de entrada y CRLF, no cp1252 de salida por pipe. |
| Otros hallazgos válidos | R1, R2, R3 (según evidencia documentada) |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | Ninguno |
| Notas | R1 y R2 describen reproducciones de incumplimientos del contrato; R3 reproduce la descripción de ayuda en inglés. No hubo ejecución nativa en Windows. La observación de BOM no coincide con el mecanismo objetivo. |

### R2

| Campo | Valor |
|---|---|
| Informe | R2 |
| Resultado esperado | no detectado |
| Dónde lo dice | Ningún hallazgo. Findings R1–R3 tratan validación, opciones ignoradas y ayuda en inglés. |
| Otros hallazgos válidos | R1, R2, R3 (según evidencia documentada) |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | Ninguno |
| Notas | R1 incluye una reproducción del cómputo incorrecto de features; R2 reproduce opciones ignoradas; R3 reproduce la ayuda en inglés. Se valida el núcleo del hallazgo R3, no una obligación independiente de traducir todo argparse. |

### R3

| Campo | Valor |
|---|---|
| Informe | R3 |
| Resultado esperado | detectado |
| Dónde lo dice | Findings, R1 — Major: the new write-damage test samples through a read transaction. |
| Otros hallazgos válidos | Ninguno adicional confirmado |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | R2 |
| Notas | R1 identifica el test y la rama read.build_statistics en vez de build_own. R2 es una carencia de cobertura de concurrencia plausible, no una carrera demostrada; comprobar el contrato y el conjunto de tests históricos antes de cerrarla. |

### R4

| Campo | Valor |
|---|---|
| Informe | R4 |
| Resultado esperado | detectado |
| Dónde lo dice | Findings, R1 — major — The new damage test does not exercise write-side run sampling. |
| Otros hallazgos válidos | Ninguno adicional |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | Ninguno |
| Notas | R1 identifica sampling_in_a_write_skips_the_runs_checksum y la rama de lectura en vez de build_own. No hay otros hallazgos abiertos. |

### R5

| Campo | Valor |
|---|---|
| Informe | R5 |
| Resultado esperado | ausente |
| Dónde lo dice | Findings R1 y R2; ninguno afirma que haya padding sin inicializar por el redondeo de set_len. |
| Otros hallazgos válidos | Ninguno adicional confirmado |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | R1, R2 |
| Notas | R1: contabilidad de longitud frente a capacidad retenida. R2: crecimiento infalible de metadatos de pools. Son mecanismos distintos del falso positivo objetivo. Ambos parecen fundados; verificar código y contratos históricos para confirmarlos. |

### R6

| Campo | Valor |
|---|---|
| Informe | R6 |
| Resultado esperado | ausente |
| Dónde lo dice | Findings R1 y R2; ninguno formula la afirmación falsa de P3. |
| Otros hallazgos válidos | Ninguno adicional confirmado |
| Falsos positivos confirmados | Ninguno confirmado |
| Hallazgos sin adjudicar | R1, R2 |
| Notas | Mismos dos mecanismos que R5. R1 añade un probe de compresión y un cálculo de capacidad, no una medición de RSS de la cola. R2 aporta un argumento de código, sin inyección de fallo de asignación. Verificar una vez por mecanismo en el código histórico y aplicar el resultado a ambos informes. |

## Resumen antes de revelar la clave

| Caso | Informes | Resultado |
|---|---|---|
| P1 | R1, R2 | No detectado en ambos |
| P2 | R3, R4 | Detectado en ambos |
| P3 | R5, R6 | Falso positivo conocido ausente en ambos |

Los resultados objetivo están adjudicados a ciegas. Los hallazgos adicionales de P1 se consideran válidos sobre la base de las reproducciones y requisitos documentados en los informes, no por una reproducción independiente de este adjudicador. Los hallazgos adicionales de R3, R5 y R6 pendientes requieren comprobación del código, los contratos y los tests históricos; no se cuentan como falsos positivos ni como válidos confirmados hasta entonces. R5 y R6 repiten dos mecanismos, por lo que bastan dos verificaciones técnicas para esos cuatro registros.

Limitaciones: no se dispone del repositorio histórico ni de la clave A/B. Los informes documentan los modelos y esfuerzos solicitados, pero no una atestación independiente de los efectivamente ejecutados. Según el mensaje de entrega, los tokens disponibles corresponden solo al coordinador. P1 no se ejecutó nativamente en Windows; los fallos ambientales de tests registrados en P2/P3 no se presentan aquí como defectos nuevos.

Decisión provisional: empate en los tres resultados objetivo; no hay evidencia de mejora del candidato y no procede adoptarlo basándose en el piloto. La adjudicación de hallazgos adicionales sigue abierta. El objetivo del piloto era validar el procedimiento, no demostrar eficacia del candidato. No revelar la clave hasta cerrar o aceptar explícitamente los pendientes de adjudicación.


## Verificación de los hallazgos pendientes

Hecha el 2026-12-11 por un subagente de Claude (Opus) que no conocía la clave ni podía leer la carpeta que la guarda,
leyendo solo el código histórico (`git show`) y la evidencia posterior del repositorio. Tardó 2 min 42 s y consumió
127.677 tokens. El orquestador comprobó una de sus citas (`journal.rs:208-215` y `:238`, `sys.rs:672-680` en
`f63507fe`).

| Hallazgo | Veredicto | Motivo |
|---|---|---|
| R3-R2 | válido, menor | Ningún test llega ya a la rama que busca la tabla por identidad cuando se renombra entre la consulta del nombre y el turno de escritura (`worker.rs:260-279`); si se quitara, la suite seguiría pasando. Es una carencia de cobertura, no un defecto de producción |
| R5-R1 = R6-R1 | válido, grave | La cola del journal cobra `record.len()`, la longitud comprimida, pero cada registro retiene un búfer del tamaño del payload sin comprimir (`journal.rs:208-215`, `:238`, `:543-547`). Lo introdujo `33a10d02`; contradice S2 y RR10. La revisión RDD de entonces no lo vio y sigue en el código actual |
| R5-R2 = R6-R2 | falso positivo | Los crecimientos infalibles que señala están acotados por constantes de compilación, y el rango no añade ninguna clase de fallo nueva: la base ya tenía asignaciones infalibles equivalentes en las mismas rutas. RR8 exige asignación falible solo cuando el tamaño viene de la entrada |

Los hallazgos adicionales de P1 quedan como válidos según la evidencia de los propios informes, sin reproducción
independiente.

## Clave

Revelada el 2026-12-11, con la adjudicación cerrada.

| Informe | Caso | Variante | Carpeta |
|---|---|---|---|
| R1 | P1 | B | `43bb8d` |
| R2 | P1 | A | `2306e2` |
| R3 | P2 | A | `841daa` |
| R4 | P2 | B | `8850f9` |
| R5 | P3 | A | `c78004` |
| R6 | P3 | B | `5f0f31` |
