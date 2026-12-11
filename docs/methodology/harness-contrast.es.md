# Contraste del harness: probar cambios del revisor sobre casos históricos

> Traducción de [`harness-contrast.md`](harness-contrast.md). Si difieren, manda la versión en inglés.

Un cambio en el harness del revisor solo se adopta cuando se ha visto que cambia lo que hace el revisor, sobre la
propia historia de Krummi. Este documento es el diseño de la primera versión, limitada a casos de revisión. Lo
acordaron Claude y ChatGPT el 2026-12-11 y lo aprobó el usuario; los experimentos que se ejecutan con él se registran
en [`harness-experiments.md`](harness-experiments.md).

La idea viene de Harness² ([arXiv 2610.14224](https://arxiv.org/abs/2610.14224)): el artículo propone cambios al
harness, ejecuta cada candidato sobre la misma tarea y conserva solo los cambios que respalda el contraste de
comportamiento entre las ejecuciones. Sus experimentos muestran que editar un harness sin ver ejecutarse los cambios lo
empeora. Krummi ya convierte los hallazgos de revisión repetidos en reglas (`review-rules.md`), pero solo por
frecuencia: nada comprueba que una regla cambie lo que hace el revisor. Este diseño añade esa comprobación.

## Alcance de la primera versión

- Solo **casos de revisión**: se vuelve a revisar un rango histórico de commits y el resultado se compara con lo que se
  sabe de ese rango.
- Un único revisor bajo prueba: **Codex**, a través del wrapper de `codex-review`. Su harness (`AGENTS.md`,
  `.agents/skills/review-code/`, `.codex/config.toml`, `CLAUDE.md`, `review-rules.md`) pertenece a Krummi, así que un
  cambio adoptado llega a producción.
- RDD es una **fuente** de hallazgos históricos, no un revisor bajo prueba: las definiciones de sus lentes las gestiona
  Gentle AI y las reescribe en cada actualización, y los lentes solo reciben un contexto construido en Go, de modo que
  Krummi no tiene un lugar duradero donde cambiarlos.
- Fuera de alcance por ahora: los casos de escritura (un agente escribe código desde una base histórica), la poda
  automática de reglas, un modelo juez y la mejora de cómo se proponen los candidatos (el segundo nivel de Harness²).

## Casos

Un caso es un rango histórico congelado con un resultado esperado conocido. Cada caso es una fila de
[`review-bench.tsv`](review-bench.tsv): `case_id`, `kind`, `feature` (el slug que recibe el wrapper), `finding_ref`,
`base` y `head` (hashes completos), `paths` (el `-Paths` del wrapper, vacío para el rango entero), `expected` (lo que
busca quien adjudica, con su ubicación y su corrección) y `forbid` (expresiones regulares, separadas por ` ; `, que no
deben poder leerse en el caso).

| Tipo | Significado | Qué mide |
|---|---|---|
| `missed` | Un defecto real introducido en el rango, que Codex no reportó y que alguien encontró después | Mejora |
| `detected` | Un defecto que Codex reportó en el rango | Regresiones |
| `known-fp` | Una afirmación sobre el rango refutada con evidencia técnica, por cualquier revisor | Falsas alarmas |
| `clean` | Un rango sin defectos conocidos después de RDD y Codex | Ruido adicional; no certifica ausencia de defectos |

Condiciones de un caso `missed`: el defecto existía en el rango revisado y lo **introdujo** ese rango (comprobado sobre
el diff del rango, no solo con `git blame`), y está dentro del alcance del protocolo de revisión de Codex. Condiciones
de un caso `known-fp`: la refutación es técnica, se puede comprobar sobre el código histórico y la afirmación está
dentro del alcance de Codex; una afirmación descartada por alcance, prioridad o coste no sirve. Codex casi no tiene
hallazgos descartados sobre rangos de commits, así que los casos `known-fp` salen sobre todo de RDD: lo que se pone a
prueba es la afirmación, no quién la hizo.

Hay que evitar los casos que cita el harness: `review-rules.md` nombra hallazgos reales como ejemplos, y un caso citado
allí le daría al revisor la respuesta.

## Aislamiento

El revisor puede leer el producto histórico y el harness actual, nunca la evidencia experimental.
`scripts/harness/build_case.py` construye cada caso como un repositorio nuevo con dos commits, la base y la cabeza del
rango, y ninguna otra historia:

- **Evidencia eliminada** de los dos commits: `docs/reviews/`, `docs/reports/`, `odd/done/`, `.engram/`, el catálogo de
  hallazgos y los archivos de este experimento. El documento de ejecución que queda en `odd/tasks/` es el del commit de
  cabeza, tal como lo tenía el revisor; la copia archivada en `odd/done/` contiene hallazgos posteriores.
- **Harness superpuesto** en los dos commits a partir de un único commit congelado (A), más el parche candidato (B), de
  modo que el diff solo muestra el cambio de producto. El script comprueba que el diff reconstruido sea igual al
  histórico, fuera de las rutas del harness y de la evidencia, y falla cuando un término de `--forbid` (la redacción
  del hallazgo esperado) puede leerse en los archivos o en el mensaje del commit de cabeza.
- El mensaje del commit de cabeza reúne los mensajes de los commits del rango, que el revisor habría visto.
- **El estado global de Codex** se sustituye por un `CODEX_HOME` limpio fuera de `/tmp`: el `AGENTS.md` y las skills
  del usuario y la configuración `[agents]`, sin plugins, hooks, servidores MCP, memorias ni archivo de instrucciones
  del modelo. Sin esto, el plugin de Engram de Codex cargaría las memorias de `krummi`, que describen los casos.
  `auth.json` es un enlace al del usuario.

Desviaciones conocidas respecto a producción, iguales para A y B: el rango es un único commit aplanado; Codex se ejecuta
en Linux, mientras que la mayoría de las revisiones históricas se hicieron en Windows; se ejecuta sin las instrucciones
globales del modelo del usuario. El aislamiento es por construcción, no un sandbox del sistema de archivos: Codex puede
leer fuera de la carpeta del caso, pero nada en ella apunta al repositorio de origen.

## Ejecución

Cada caso se revisa con A y con B a través del wrapper sin cambios
(`Invoke-CodexReview.ps1 -Repo <caso> -Range <base>..<head> -Feature <slug real> [-Paths …]`), una ejecución cada vez,
en orden aleatorio y cada una desde un repositorio recién construido. El modelo y el esfuerzo siguen `AGENTS.md`,
iguales para las dos variantes; el registro guarda los que se usaron realmente. Las carpetas de los casos tienen nombres
aleatorios, así que ni el revisor ni quien adjudica ven la variante.

## Adjudicación

El usuario adjudica cada informe a ciegas: los informes se renombran con identificadores aleatorios y se les quita
cualquier cosa que nombre la variante. Para cada informe:

- el hallazgo esperado: **detectado**, **parcial** (se registra, pero no cuenta como detección) o **no detectado**;
  coincidir significa el mismo defecto, la misma ubicación y el mismo mecanismo causal, no solo el mismo archivo y
  patrón;
- otros hallazgos válidos, falsos positivos confirmados y hallazgos pendientes de adjudicar;
- tokens y tiempo de reloj.

Encontrar otro defecto legítimo en un rango `known-fp` no es un fallo.

## Decisión

La unidad de análisis es el caso: cuántas ejecuciones encontraron el resultado esperado (de 0/3 a 3/3). B se adopta,
de forma provisional, cuando muestra una mejora clara y repetida en los casos `missed`, no pierde nada en los casos
`detected`, no añade ningún falso positivo confirmado, sus hallazgos nuevos se han adjudicado y su coste adicional es
razonable para el beneficio. Si los resultados son ambiguos, el experimento es **no concluyente** y se mantiene A.
Todavía no hay umbrales universales: requieren conocer la variabilidad natural del revisor y el coste real, que miden
los primeros experimentos.

La evidencia crece con el impacto del cambio: se empieza en pequeño y se añaden casos y repeticiones solo cuando los
resultados son prometedores o ambiguos. Los casos usados para diseñar un candidato se mantienen separados de los que lo
validan, para no ajustar el harness a su propio banco.

## El piloto

El primer experimento valida el procedimiento, no un candidato: tres casos (uno `missed`, uno `detected` y uno
`known-fp`), una ejecución por variante, seis revisiones. Tiene éxito cuando las seis revisiones se ejecutan en
condiciones comparables, los casos están aislados, cada variante usó las instrucciones previstas, los informes se
adjudican a ciegas, se mide el coste y el registro basta para repetir el experimento. Ningún candidato se adopta con
seis resultados.

## Archivos

| Archivo | Contiene |
|---|---|
| `docs/methodology/harness-contrast.md` | Este diseño (versión de referencia, en inglés) |
| `docs/methodology/harness-contrast.es.md` | Esta traducción |
| `docs/methodology/review-bench.tsv` | Los casos |
| `docs/methodology/harness-experiments.md` | Una entrada por experimento: entradas, ejecuciones, resultados, adjudicación y decisión |
| `docs/methodology/harness-candidates/` | Parches candidatos sobre el harness congelado |
| `scripts/harness/build_case.py` | Construye y comprueba un caso aislado (tests: `python -I -m unittest discover -s scripts/harness`) |
