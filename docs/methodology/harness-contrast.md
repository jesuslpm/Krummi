# Contraste del harness: mejorar a los revisores con evidencia

En Krummi, cada cambio de código lo revisan agentes de IA antes de integrarse. Lo que encuentran depende de sus
instrucciones, y esas instrucciones se van retocando con el tiempo. El **contraste del harness** es la forma de
comprobar, antes de adoptarlo, que un retoque mejora de verdad lo que hace el revisor.

El documento distingue tres cosas diferentes:

| Parte | Qué cuenta | Secciones |
|---|---|---|
| **La metodología** | La idea general, que no depende de ninguna herramienta | 1, 2 y 3 |
| **La implementación inicial** | Cómo se aplica hoy en Krummi: qué revisor, qué casos, qué scripts | 4 |
| **El experimento piloto** | La primera ejecución, que valida el procedimiento | 5 |

Las secciones 1 a 3 se entienden sin conocer ningún script ni archivo del repositorio.

## 1. Qué es y para qué sirve

### El problema

Un revisor automático es un modelo de lenguaje más un conjunto de instrucciones: qué debe mirar, en qué orden, qué
reglas debe aplicar y cómo informar. A ese conjunto se le llama **harness** (el "arnés" que guía al modelo). Dos
revisiones con el mismo modelo y distinto harness encuentran cosas distintas.

Cuando una revisión deja escapar un defecto, lo natural es añadir una regla al harness: "comprueba también esto". En
Krummi ya se hace de forma ordenada: los hallazgos de todas las revisiones se catalogan y, cuando un mismo tipo de
problema aparece en tres o más funcionalidades, se convierte en una regla de revisión.

Pero nadie comprueba después qué efecto tiene la regla. Una regla puede:

- **funcionar**: el revisor encuentra ahora lo que antes se le escapaba;
- **no servir**: el revisor ya lo encontraba, o ignora la regla;
- **empeorar las cosas**: añade falsas alarmas, o le quita atención a otros problemas que antes sí detectaba.

Hoy no hay forma de distinguir estos tres casos. Las reglas se acumulan por intuición y frecuencia, no por evidencia.

### La propuesta

**Ningún cambio en el harness se adopta sin haber visto que cambia el comportamiento del revisor.**

Para verlo se aprovecha la propia historia del proyecto. Hay cambios pasados cuyo resultado ya se conoce: un defecto
que la revisión dejó escapar y alguien encontró después, uno que la revisión sí detectó, una alarma que se demostró
falsa. Se vuelve a revisar cada uno de esos cambios dos veces, una con el harness actual y otra con el harness
modificado, y se comparan los informes.

### Cómo funciona

1. **Hipótesis.** Se formula un cambio concreto del harness, llamado *candidato*, y lo que se espera que cambie: "con
   esta instrucción, el revisor detectará los problemas de codificación de texto".
2. **Casos.** Se eligen cambios pasados con resultado conocido: al menos uno donde el candidato debería ayudar, uno
   donde el revisor ya acertaba (para comprobar que no se pierde nada) y uno con una falsa alarma conocida (para
   comprobar que no aparecen nuevas).
3. **Revisiones aisladas.** Cada caso se revisa con el harness actual (variante **A**) y con el candidato (variante
   **B**), en un entorno preparado para que el revisor no pueda ver la respuesta: sin los informes ni las correcciones
   posteriores.
4. **Adjudicación a ciegas.** Una persona evalúa cada informe sin saber qué variante lo produjo: ¿encontró el defecto
   esperado?, ¿qué más encontró?, ¿es cierto?
5. **Decisión.** Se adopta el candidato, se rechaza o se declara el resultado no concluyente. Cuando hay dudas, se
   mantiene el harness actual.

### Qué se espera ganar

- **Reglas con respaldo.** Cada regla adoptada viene con la evidencia de que cambia algo.
- **Menos ruido.** Las reglas que no sirven o que generan falsas alarmas se detectan antes de llegar al revisor.
- **Un banco de casos reutilizable.** Cada defecto escapado, cada detección y cada falsa alarma conocida pasa a ser un
  caso con el que probar cualquier cambio futuro del revisor, también los cambios de modelo.
- **Coste conocido.** Cada experimento mide el tiempo y los tokens de las revisiones, de modo que una regla nueva llega
  con su precio.

### Un ejemplo de principio a fin

1. **Lo que pasó.** En una funcionalidad de Krummi, un script imprimía una tabla con texto en español. En Windows, al
   pasar su salida a otro programa, el texto se codificaba con la página de códigos de Windows y no en UTF-8, y la
   tabla copiada al informe de cierre decía "Patr�n" en lugar de "Patrón". La revisión de ese cambio no lo señaló; el
   defecto se encontró y corrigió más tarde.
2. **La hipótesis.** El procedimiento de revisión no pide comprobar la portabilidad entre Windows y Linux; solo una
   regla sobre tests la menciona de pasada. El candidato añade un punto al procedimiento: comprobar que cada lectura o
   escritura nueva de archivos, consola o procesos se comporta igual en las dos plataformas.
3. **Los casos.** El cambio del script (un defecto escapado), otro cambio donde la revisión sí había acertado y un
   tercero con una falsa alarma conocida.
4. **Las revisiones.** Cada caso se reconstruye tal como estaba antes de la corrección, sin ningún rastro de ella, y se
   revisa con A y con B: seis revisiones.
5. **La adjudicación.** La persona que adjudica recibe seis informes con nombres aleatorios. En el primer caso, busca si
   el informe señala la codificación del texto en ese script, por el mismo motivo. En los otros dos, comprueba que el
   acierto se mantiene y que la falsa alarma no reaparece.
6. **La decisión.** Si B detecta el defecto, A no, y B no pierde nada en los otros casos, el candidato es prometedor.
   Pero como se diseñó mirando ese mismo defecto, todavía no prueba nada: hay que repetirlo sobre casos de portabilidad
   que no se usaron para diseñarlo.

## 2. La metodología

### Conceptos

| Término | Significado |
|---|---|
| Harness | Todo lo que guía al revisor además del modelo: instrucciones, procedimiento, reglas y configuración |
| Candidato | Un cambio concreto y pequeño del harness, con la hipótesis de lo que mejora |
| Variantes A y B | A es el harness actual, congelado en un commit; B es A más el candidato |
| Caso | Un cambio pasado del proyecto, congelado, con un resultado esperado conocido |
| Banco | El conjunto de casos disponibles |
| Contraste | Revisar los mismos casos con A y con B y comparar los resultados |
| Adjudicación a ciegas | Evaluar los informes sin saber qué variante produjo cada uno |
| Experimento | Un candidato, un conjunto de casos, sus revisiones, su adjudicación y su decisión |

### Tipos de caso

| Tipo | Qué es | Qué mide |
|---|---|---|
| Escapado | Un defecto real que introdujo el cambio, que la revisión no señaló y que se encontró después | Si el candidato mejora |
| Detectado | Un defecto que la revisión sí señaló | Si el candidato hace perder algo |
| Falso positivo conocido | Una afirmación sobre el cambio que se refutó con evidencia técnica | Si el candidato añade falsas alarmas |
| Limpio | Un cambio sin defectos conocidos tras todas las revisiones | Ruido adicional; no certifica que no haya defectos |

Para que un caso sirva:

- **Escapado:** el defecto lo introdujo ese mismo cambio, comprobado sobre su diff, y está dentro de lo que el revisor
  debe revisar.
- **Falso positivo conocido:** la refutación es técnica y se puede comprobar en el código de entonces. Una afirmación
  descartada por prioridad, alcance o coste no sirve, porque no demuestra que fuera falsa. Lo que se pone a prueba es
  la afirmación, no quién la hizo: puede venir de cualquier revisor.
- **Ninguno** puede aparecer como ejemplo en el propio harness: si una regla cita ese defecto, el revisor ya tiene la
  respuesta.

### Principios

- **Ver antes de adoptar.** Un cambio del harness que no se ha visto actuar no se adopta.
- **Aislar al revisor.** El revisor ve el código del cambio y el harness, nunca la evidencia de lo que pasó después.
- **Comparar en igualdad de condiciones.** A y B se ejecutan con el mismo modelo, el mismo esfuerzo y el mismo entorno;
  solo cambia el candidato.
- **Adjudicar a ciegas.** Quien evalúa no sabe qué variante produjo cada informe.
- **Separar diseño y validación.** Los casos que inspiraron un candidato no sirven para validarlo; se usan casos nuevos.
- **Evidencia proporcional.** Se empieza con pocos casos y se añaden casos y repeticiones solo cuando los resultados
  son prometedores o ambiguos.
- **"No concluyente" es un resultado válido.** Si la evidencia no es clara, se mantiene A.

### Cómo se decide

La unidad de análisis es el caso: en cuántas de sus ejecuciones apareció el resultado esperado (por ejemplo, 2 de 3). B
se adopta, de forma provisional, cuando:

- muestra una mejora clara y repetida en los casos escapados;
- no pierde ninguna detección en los casos detectados;
- no añade ningún falso positivo confirmado;
- todos sus hallazgos nuevos se han adjudicado;
- su coste adicional es razonable para lo que aporta.

Si los resultados son ambiguos, el experimento es **no concluyente** y se mantiene A. Todavía no hay umbrales fijos:
para fijarlos hay que conocer cuánto varía el revisor de una ejecución a otra con el mismo harness, y eso lo medirán
los primeros experimentos.

Una coincidencia cuenta como detección solo si es el mismo defecto, en la misma ubicación y por el mismo mecanismo; no
basta con señalar el mismo archivo o un patrón parecido. Una coincidencia parcial se registra, pero no cuenta.

### De dónde viene

La idea procede de *Harness²* ([arXiv 2610.14224](https://arxiv.org/abs/2610.14224)), un artículo que mejora los
harness de agentes proponiendo cambios, ejecutando cada candidato sobre las mismas tareas y conservando solo los cambios
que respalda la comparación. Sus experimentos muestran que editar un harness sin ver ejecutarse los cambios lo empeora.

Krummi adopta de ese trabajo la comparación de candidatos sobre las mismas tareas y la biblioteca de casos. No adopta,
por ahora, la repetición de tareas completas de escritura de código ni la mejora automática de cómo se proponen los
candidatos: su coste solo se justifica cuando el contraste sobre revisiones haya demostrado su valor.

## 3. Integración en el ciclo de Krummi

### El ciclo actual

1. Cada funcionalidad empieza con un PRD (el documento de producto).
2. Se implementa en tramos. Al cerrar cada tramo, los revisores de RDD lo revisan desde varios enfoques: riesgo,
   legibilidad, fiabilidad y resiliencia.
3. Al final, Codex revisa el rango completo de commits de la funcionalidad.
4. El informe de cierre cataloga los hallazgos de todas las revisiones.
5. Cuando un tipo de hallazgo se repite en tres o más funcionalidades, se propone como regla de revisión.

### Dónde entra el contraste

El contraste se sitúa entre **"se propone un cambio del harness"** y **"se adopta"**:

```text
hallazgos catalogados ──► candidato ──► experimento (A frente a B) ──► adoptar · rechazar · no concluyente
         ▲                                                                         │
         └──────────── los casos del experimento enriquecen el banco ◄─────────────┘
```

- **De dónde salen los candidatos:** de los defectos escapados que muestran los informes de cierre, de los patrones
  repetidos en el catálogo de hallazgos y de lo que se observa al usar los revisores (por ejemplo, que unas
  instrucciones demasiado largas se recorten).
- **Cuándo se experimenta:** bajo demanda, cuando un candidato justifica el coste de las revisiones.
- **Qué pasa con el resultado:** un candidato adoptado entra en el harness con un commit normal, que pasa por las
  revisiones de siempre. Uno rechazado o no concluyente queda registrado con su evidencia, para no volver a proponerlo
  sin datos nuevos.
- **Cómo crece el banco:** cada defecto escapado, cada detección y cada falsa alarma refutada de una funcionalidad
  cerrada es un caso potencial.

### Estado actual

El contraste es experimental y se ejecuta bajo demanda. No es un paso obligatorio del ciclo y no cambia cómo se
desarrolla ni cómo revisa RDD. Se integrará en el cierre de las funcionalidades solo si los primeros experimentos
demuestran que aporta más de lo que cuesta.

## 4. Implementación inicial en Krummi

### Alcance

- **Solo casos de revisión.** Se vuelve a revisar un rango histórico de commits y se compara el informe con lo que se
  sabe de ese rango.
- **Un único revisor bajo prueba: Codex**, a través del wrapper de la skill `codex-review`. Su harness pertenece a
  Krummi (`AGENTS.md`, `.agents/skills/review-code/`, `.codex/config.toml`, `CLAUDE.md` y
  `docs/methodology/review-rules.md`), de modo que un cambio adoptado llega a producción.
- **RDD es fuente de casos, no revisor bajo prueba.** Las definiciones de sus lentes las gestiona Gentle AI y las
  reescribe en cada actualización, y los lentes reciben un contexto que construye Gentle AI en Go, sin herramientas:
  Krummi no tiene un lugar duradero donde cambiarlos.
- **Fuera de alcance por ahora:** casos de escritura (un agente escribe código desde una base histórica), la poda
  automática de reglas, un modelo juez y la mejora automática de los candidatos.

### El banco de casos

Cada caso es una fila de [`review-bench.tsv`](review-bench.tsv):

| Columna | Contenido |
|---|---|
| `case_id` | Identificador del caso |
| `kind` | `missed` (escapado), `detected` (detectado), `known-fp` (falso positivo conocido) o `clean` (limpio) |
| `feature` | El slug de la funcionalidad, que recibe el wrapper |
| `finding_ref` | Dónde está documentado el resultado esperado |
| `base`, `head` | Los hashes completos del rango |
| `paths` | El `-Paths` del wrapper; vacío para el rango entero |
| `expected` | Lo que busca quien adjudica: el defecto, su ubicación y su corrección |
| `forbid` | Expresiones regulares, separadas por ` ; `, que no deben poder leerse en el caso |

Codex casi no tiene hallazgos descartados sobre rangos de commits, así que los casos `known-fp` salen sobre todo de RDD.

### Construcción aislada de los casos

`scripts/harness/build_case.py` construye cada caso como un repositorio nuevo con solo dos commits, la base y la cabeza
del rango:

- **Evidencia eliminada** de los dos commits: `docs/reviews/`, `docs/reports/`, `odd/done/`, `.engram/`, el catálogo de
  hallazgos, el banco y los archivos de este experimento. El documento de ejecución que queda en `odd/tasks/` es el del
  commit de cabeza, tal como lo tenía el revisor; la copia archivada en `odd/done/` contiene hallazgos posteriores.
- **Harness superpuesto** en los dos commits a partir de un único commit congelado (A), más el parche del candidato (B),
  de modo que el diff solo muestra el cambio de producto.
- **Mensaje del commit de cabeza:** reúne los mensajes de los commits del rango, que el revisor habría visto.
- **Comprobaciones:** el script compara el diff reconstruido con el histórico, byte a byte, fuera de las rutas del
  harness y de la evidencia. Además, falla si un término de `--forbid` (la redacción del hallazgo esperado) puede leerse
  en los archivos o en el mensaje de cabeza.
- **Códigos de salida:** 0 si el caso es válido; 1 si el diff no coincide o aparece un término prohibido; 2 si hay un
  error de uso o de construcción, en cuyo caso no deja la carpeta a medias.

El estado global de Codex se sustituye por un `CODEX_HOME` limpio fuera de `/tmp`, porque Codex no crea allí sus
binarios auxiliares. Contiene el `AGENTS.md` y las skills del usuario y la configuración `[agents]`, sin plugins,
hooks, servidores MCP, memorias ni archivo de instrucciones del modelo. Sin esto, el plugin de Engram de Codex cargaría
las memorias de `krummi`, que describen los casos. `auth.json` es un enlace al del usuario.

Desviaciones conocidas respecto a producción, iguales para A y B:

- el rango es un único commit aplanado;
- Codex se ejecuta en Linux, mientras que la mayoría de las revisiones históricas se hicieron en Windows;
- se ejecuta sin las instrucciones globales del modelo del usuario;
- el aislamiento es por construcción, no un sandbox del sistema de archivos: Codex puede leer fuera de la carpeta del
  caso, pero nada en ella apunta al repositorio de origen.

### Ejecución

Cada caso se revisa con A y con B a través del wrapper sin cambios:

```text
Invoke-CodexReview.ps1 -Repo <caso> -Range <base>..<head> -Feature <slug real> [-Paths …]
```

Las revisiones se ejecutan de una en una, en orden aleatorio, cada una desde un repositorio recién construido. El modelo
y el esfuerzo siguen la política de `AGENTS.md`, iguales para las dos variantes, y el registro guarda los que se usaron
realmente. Las carpetas de los casos tienen nombres aleatorios, así que ni el revisor ni quien adjudica ven la variante.

### Adjudicación

Los informes se renombran con identificadores aleatorios y se les quitan los hashes del caso y las rutas locales. Lo que
quede en un informe que pueda delatar la variante, como un fallo del entorno que solo sufrió una ejecución, es motivo
para repetir esa ejecución, no para editar el informe. La clave que relaciona cada informe con su variante se guarda fuera del repositorio hasta que
termina la adjudicación. Para cada informe se registra:

- el hallazgo esperado: **detectado**, **parcial** o **no detectado**;
- otros hallazgos válidos, falsos positivos confirmados y hallazgos pendientes de adjudicar;
- tokens y tiempo de reloj.

Encontrar otro defecto legítimo en un caso `known-fp` no es un fallo.

### Archivos

| Archivo | Contenido |
|---|---|
| `docs/methodology/harness-contrast.md` | Este diseño |
| `docs/methodology/review-bench.tsv` | El banco de casos |
| `docs/methodology/harness-experiments.md` | Una entrada por experimento: entradas, ejecución, resultados, adjudicación y decisión |
| `docs/methodology/harness-experiments/<experimento>/` | Los informes anonimizados que se adjudican |
| `docs/methodology/harness-candidates/` | Los parches candidatos sobre el harness congelado |
| `scripts/harness/build_case.py` | Construye y comprueba un caso aislado (tests: `python -I -m unittest discover -s scripts/harness`) |

## 5. El experimento piloto (E1)

El primer experimento valida el **procedimiento**, no un candidato. Usa tres casos (uno escapado, uno detectado y uno
con un falso positivo conocido) y una revisión por variante: seis revisiones. El candidato es el del ejemplo de la
sección 1, la comprobación de portabilidad.

Tiene éxito cuando:

- las seis revisiones se ejecutan en condiciones comparables;
- los casos están aislados: ninguno deja leer el resultado esperado;
- cada variante usó las instrucciones previstas;
- los informes se adjudican a ciegas;
- se mide el coste;
- el registro basta para repetir el experimento.

Ningún candidato se adopta con seis resultados. El registro completo está en
[`harness-experiments.md`](harness-experiments.md), entrada E1.

## 6. Siguientes pasos

1. Adjudicar E1 y decidir si el procedimiento es válido.
2. Si lo es, medir la variabilidad natural de Codex: repetir A varias veces sobre los mismos casos.
3. Validar el candidato de portabilidad con casos que no se usaron para diseñarlo.
4. Añadir casos limpios para medir el ruido.
5. Estudiar un candidato observado durante el piloto: las instrucciones combinadas que recibe Codex superan el límite
   de su configuración (`project_doc_max_bytes`), así que parte del `AGENTS.md` de Krummi podría no llegar al revisor.
