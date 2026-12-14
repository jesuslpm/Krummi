# Vectores en las consultas — PRD

**Versión**: 1.0
**Fecha**: 2026-12-10
**Documento padre**: [Consultas de Krummi — PRD](queries.prd.md) (v1.0)

## Objetivo y contexto

Construir **17.4, vectores en las consultas**, el cuarto PRD hijo del
[reparto de las consultas](queries.prd.md#reparto-en-prd-hijos). Hoy una consulta solo sabe de una columna vector si es
nula, proyectarla y contarla (CU8), y los vecinos más cercanos se buscan aparte, con la búsqueda de 7.6, que solo
acepta las condiciones de VI7 y devuelve claves primarias. Con este PRD la **distancia** entre una columna vector y un
vector de la aplicación es un operando más de una consulta: se compara con un **umbral**, se ordena por ella, se
proyecta y se agrega; y una consulta pide los **`k` vecinos más cercanos** con cualquier filtro de 17.1 y 17.3. Krummi
los busca con la distancia exacta o, solo si la consulta lo permite expresamente, por el índice vectorial aproximado de
7.6.

Los requisitos vienen del reparto (fila de 17.4), de la anotación del 2026-11-10 a las
[tablas](../tables/tables.prd.md) («una operación de búsqueda de los k vecinos más cercanos que la aplicación pide
expresamente como aproximada [...] Las búsquedas exactas por distancia nunca usan el índice»), de *Fuera de alcance* de
los [índices vectoriales](../tables/tables-vector-indexes.prd.md) (7.6, «Filtrar por un umbral de distancia: es exacto y
del módulo 17») y del diseño: el README («vector distance as a threshold and as top-k nearest»), los documentos 4, 5 y
8 (el operando `Distance`, el umbral y el top-k por distancia) y el 12 (la búsqueda aproximada solo a petición, «Exact
queries never use the index»).

Este PRD hereda todo lo de sus ascendientes ([queries.prd.md](queries.prd.md), [krummi.prd.md](../krummi.prd.md)) y lo
que fijaron sus hermanos anteriores ([queries-single-table.prd.md](queries-single-table.prd.md) (17.1),
[queries-plans-explain.prd.md](queries-plans-explain.prd.md) (17.2),
[queries-typed-rows.prd.md](queries-typed-rows.prd.md), [queries-row-cursor.prd.md](queries-row-cursor.prd.md) y
[queries-text-json.prd.md](queries-text-json.prd.md) (17.3)), y fija lo que la celda *Fija* de 17.4 le encarga. Cuando
los documentos de diseño 4, 5, 8, 11 y 12 difieren de este PRD, gana este PRD (VQ18). Lo que cambia o precisa reglas
anteriores está anotado (ver [Anotaciones a otros PRD](#anotaciones-a-otros-prd)).

En este documento, el **vector consulta** es el vector que da la aplicación como parámetro; la **distancia** de una
fila es la de su columna vector al vector consulta con una métrica; las filas que **pasan** son las que cumplen el
filtro de la consulta y tienen una distancia no nula; y el **camino aproximado** es la búsqueda por un índice vectorial
de 7.6 cuando sondea listas en lugar de calcular la distancia exacta de todas las filas que pasan (VI6).

### Decisiones de producto

| ID | Decisión |
|---|---|
| VQ1 | **Superficie**: en Rust, en los documentos de consulta, de plan y de ejecución, y en la API fluida, que gana el operando de distancia, el nodo `nearest` y el permiso del camino aproximado, y produce el mismo documento que su JSON (CU1, AC-CS2); una constante vector de la API fluida es un parámetro vector con el elemento y la dimensión del valor. Novedades: un tipo de parámetro, **vector** (VQ2); un miembro de un operando, **`distance`** (VQ3); un nodo de consulta y un operador de plan, **`nearest`** (VQ5, VQ8). Las versiones están en VQ14. |
| VQ2 | **Parámetros vector**: `{"type": "vector", "element": "f32", "f16", "i8" o "bit", "dim": d}`, con `d` de 1 a 4.096, múltiplo de 8 en `bit` (N4). Casa solo con una columna vector del mismo elemento y la misma dimensión, tenga o no la métrica coseno (como un `string` casa con cualquier intercalación, CU5). Solo se usa como vector consulta de una distancia (`to`, VQ3): en cualquier otro lugar es `type_mismatch`; una lista de vectores (`{"type":"list","element":{"type":"vector",...}}`) es `invalid_type`. **Formas** (CU6): un vector `f32`, `f16` o `bit` es la lista de sus `d` elementos. Un elemento `f32` o `f16` se acepta como cualquier número JSON, redondeado al valor más cercano de su tipo con las reglas de `f32` de CU6, y se escribe como el número más corto que vuelve a los mismos bits de su tipo (PE17); `"NaN"`, `"Infinity"`, `"-Infinity"` y un número que al redondear desborda su tipo se rechazan (N4), y `-0` se lee como `+0` (E7). Un elemento `bit` es `0` o `1`. Un vector `i8` es `{"scale": x, "elements": [...]}`: la escala es un `f32` finito con las formas de CU6, también cero o negativo, como la de un valor de la columna (documento 5), con `-0` leído como `+0`; cada elemento, un entero de -128 a 127 con las formas de `i8` de CU6. Una lista de otra longitud, o un elemento o una escala en otra forma o fuera de su dominio, falla con valor no válido. Un nulo es el nulo del parámetro (CS4). Un vector cero (todos sus elementos cero o, en `i8`, también una escala cero) es una forma válida; con la métrica coseno falla al ejecutar (VQ13). |
| VQ3 | **Operando de distancia**: un operando sobre una columna (`col`) puede llevar `distance`, `{"metric": ..., "to": {"param": i}}`, con `metric` una de `"l2"`, `"dot"`, `"cosine"` o `"hamming"` y `to` un parámetro vector que casa con la columna (VQ2). Las métricas admitidas son las de la búsqueda exacta de 7.6 (VI2, VI16): en una columna con la métrica coseno, solo `cosine`; en las demás columnas `f32`, `f16` e `i8`, `l2` y `dot`; en las columnas `bit`, solo `hamming`. Su valor es un `f64` en las unidades de VI8 (`l2`, la distancia euclídea; `dot`, el producto con el signo cambiado; `cosine`, uno menos el coseno; `hamming`, el número de bits distintos), calculado con los núcleos deterministas del documento 5, **idéntico bit a bit en toda plataforma y con cualquier plan**, con `-0` escrito y leído como `+0`. Es **nulo** si la columna es nula o el vector consulta es nulo; nunca es NaN ni infinito. `distance` sobre una columna que no es vector, o junto a `path`, `read` o `elem`, es `type_mismatch`; `distance` sin `col` es `missing_member`. Un operando con `distance` vale en un filtro, también como operando de la fila dentro del `where` de un cuantificador (TJ11), en `columns`, en las claves de orden y en los agregados. |
| VQ4 | **Operaciones sobre la distancia**: el operando de distancia admite todo lo que admite una columna `f64` (CU7, CU8, CU10, CU12, como TJ8 para una extracción): `eq`, `lt`, `le`, `gt`, `ge` e `in` con parámetros de coma flotante (CU5: `f32` o `f64`, por el valor exacto), `is_null`, `not` de una comparación de orden invertido como en CU7, claves de orden, proyección, `count`, `min`, `max`, `sum` y `avg`. Una comparación usa el valor de VQ3, el mismo que se proyecta, así que un **umbral** (`lt` o `le` de una distancia) devuelve las mismas filas con cualquier plan (README). Un umbral nunca usa un índice vectorial (documento 12, N1). Una **clave de orden** por distancia ordena por el valor que compara el documento 5 (el cuadrado, en `l2`), como VI8: es el mismo orden que el del `f64`, salvo que no empata dos filas cuyas distancias euclídeas solo coinciden al redondear. Las filas con la misma clave empatan y salen en un orden no especificado en `sort` (CU10); en `top_k`, con la clave primaria (PE3). Un elemento de `columns` con `distance` lleva `as`, obligatorio (TJ13); la columna del resultado es `f64` y admite nulos. Dos claves de orden, o dos agregados del mismo `fn`, con el mismo operando (la misma columna, la misma métrica y el mismo parámetro `to`) son `duplicate_name`. |
| VQ5 | **Vecinos más cercanos** (`nearest`): un nodo de consulta `{"op": "nearest", "col": ..., "distance": {...}, "k": {"param": i}, "approximate": bool, "input": ...}`, que va en la cadena de CU2 después de `scan` y del `filter` opcional, en lugar de `sort` y `limit`, y puede llevar encima `project`; con `sort`, `limit` o `aggregate` en la misma cadena es `invalid_chain`. `k` es un parámetro `u64` de 0 a 10.000 (el techo de CS8); un `k` de 0 da un resultado vacío. Da, de las filas que **pasan** (cumplen el filtro y tienen una distancia no nula), las `k` de menor distancia, o todas si pasan menos, **de menor a mayor distancia y con los empates rotos por la clave primaria en orden ascendente**; el orden y los empates se deciden con el valor que compara el documento 5 (el cuadrado, en `l2`), como VI8, así que dos filas cuyas distancias euclídeas coinciden al redondear salen en el orden de sus cuadrados. Una fila con el vector nulo nunca es un vecino, y con un vector consulta nulo el resultado es vacío. Sin `approximate`, o con `false`, el resultado es **exacto**: una sola secuencia, la misma con cualquier plan. `approximate` falta al leer como `false`; Krummi lo escribe siempre. Sin `project`, el resultado tiene todas las columnas de la tabla en el orden de su esquema (CU2). Para paginar los vecinos, la aplicación pide un `k` mayor. Una ordenación por distancia con `limit` (VQ4) sigue siendo una ordenación exacta general, aparte de `nearest`. Usuario: «Los dos». |
| VQ6 | **Camino aproximado** (CS7, celda *Fija*): con `"approximate": true`, la consulta **permite** el camino aproximado; no nombra un índice. Sin ese permiso, el planificador nunca lee un índice vectorial, también si existe (tablas, anotación del 2026-11-10). Con él, si la tabla tiene un índice vectorial sobre la misma columna y con la misma métrica (VI1 no admite dos), el plan **siempre lo usa**, esté en el estado que esté, y cada ejecución busca por él como VI6: si pasan como mucho el umbral de filas de VI6, o el índice no tiene una generación lista (VI5), calcula la distancia exacta de todas las que pasan y el resultado es exacto; si pasan más, sondea el índice considerando solo las filas que pasan, y el resultado es aproximado. Así, la búsqueda **pasa sola a aproximada** solo cuando la consulta lo permite y pasan bastantes filas. Sin un índice así, el permiso no hace nada y el resultado es exacto: no es un error, porque es un permiso y no una orden. **Resultado exigido** con el permiso (la excepción de CS7): cada fila devuelta pasa, aparece una vez y lleva su distancia exacta de VQ3; están en el orden de VQ5; y son `min(k, filas que pasan)` (la ampliación del sondeo de VI6). Puede no ser el de los `k` vecinos exactos solo por las listas que no sondea y por los códigos de 8 bits (VI5). Cuando el camino fue el exacto, el resultado es el de VQ5 sin el permiso. Las filas pendientes del índice se evalúan con la distancia exacta, así que su retraso nunca oculta una fila (VI5). Usuario: «Siempre con permiso (Recomendado)». |
| VQ7 | **Filtro antes de buscar** (celda *Fija*, VI7): **todo el filtro** de la consulta se aplica antes de buscar, sean cuales sean sus condiciones (las de 17.1, las de 17.3, `or`, `not`, rutas de JSON, cuantificadores y umbrales de distancia), no solo las de VI7: la búsqueda solo considera las filas que lo cumplen, y ninguna condición se aplica después de buscar. Así la regla de VQ6 de devolver `min(k, filas que pasan)` vale con cualquier filtro, que es el objetivo de 7.6 («primero se filtre por los relacionales normales y luego se busquen en los vectores»). Usuario: «Todo antes (Recomendado)». Cómo encuentra el planificador las filas que pasan (por la clave primaria, por un índice, recorriendo la tabla) lo decide por coste (CU21). |
| VQ8 | **Planes** (extiende PE2–PE8): un operador **`nearest`** (`col`, `distance`, `k`, `index`, `input`) da, de las filas de su entrada, las de VQ5, considerando cada clave primaria una sola vez aunque su entrada la dé varias veces (por ejemplo, un `index_scan` de un índice multientrada, TJ14); con `index`, el nombre de un índice vectorial de `refs` sobre `col` con la métrica de `distance`, busca como VQ6 sobre las filas de su entrada, que son las que pasan; sin `index`, es exacto. Da su columna `col` y después las columnas de la clave primaria, en el orden de la clave (como `top_k`, PE5); su entrada tiene que dar `col` (`unavailable_column`) y toda la clave primaria (`missing_key`), y las demás columnas se leen encima con `key_lookup`. Un `index` que no es un índice vectorial de la tabla sobre `col` con esa métrica es `type_mismatch`; en `refs`, un índice vectorial que usa el plan va en `indexes` con su identidad (PE2), y la tabla de [invalidación](queries.prd.md#invalidación-de-las-sentencias) vale para él como para un índice de 7.2. `filter`, `project`, `sort`, `top_k` y `aggregate` admiten el operando de distancia como VQ4; un `project` con una distancia da una columna nueva con su `as` (PE5); un `top_k` con una clave de distancia da, en lugar de esa clave, la columna vector de la que sale, una sola vez, como TJ14 con una extracción. `index_scan` sobre un índice vectorial sigue fallando como un índice que no existe (PE7). `k` de `nearest` lo comprueba la admisión (PE8, VQ13). `nearest` está **completado** (PE13) cuando dio sus `k` filas o todas las que pasaban. |
| VQ9 | **Estado del índice y sentencias** (celda *Fija*): crear o borrar un índice vectorial cambia la marca de estado de los índices de la tabla (VI1, IX6), así que una consulta se vuelve a planificar (con permiso, su plan pasa a usarlo o deja de usarlo) y un plan que lo usa falla con esquema distinto, como con un índice de 7.2 (tabla de invalidación). Entrenarlo, construirlo, ponerlo al día, reconstruirlo y publicar una generación no cambian el catálogo: la sentencia no se vuelve a planificar, y cada ejecución busca con el estado que ve su transacción (VI5, VI9): exacta mientras no hay generación lista, y con la generación que ve su instantánea, nunca con una mezcla. |
| VQ10 | **Explicación** (celda *Fija*, PE9–PE14): el plan de una consulta con permiso y un índice que lo cumple lleva `index` en su `nearest` (VQ6). Estimaciones (PE12): las columnas vector no tienen estadísticas, así que una condición sobre una distancia tiene la confianza `"upper_bound"` y cuenta las filas de su entrada; `nearest` estima, con valores, el menor de `k` y las filas estimadas de su entrada y, sin valores, las filas estimadas de su entrada, siempre con `"upper_bound"`, porque no estima cuántas tienen el vector nulo. Con ejecución, la entrada de `nodes` de cada `nearest` termina con **`path`**, después de `spill_bytes`: `"approximate"` si sondeó listas de una generación del índice, aunque sondeara todas (VI6), y `"exact"` en cualquier otro caso (sin `index`, sin generación lista, con pocas filas que pasan, con `k` de 0, con un vector consulta nulo o si no llegó a buscar); los demás operadores no lo llevan. La explicación en texto escribe `nearest` con su columna, su métrica, `k`, el índice si lo hay y, con ejecución, su camino. |
| VQ11 | **El cursor dice si el resultado fue exacto**: `nearest` termina de buscar antes de dar su primera fila, así que el cursor lo dice desde su primera lectura, dé una fila o el final: exacto si ningún `nearest` tomó el camino aproximado, y aproximado si alguno lo tomó; antes de la primera lectura y después de un error o una cancelación, no lo sabe. Una ejecución sin `nearest` es siempre exacta. La ejecución acotada (PE15) añade a `result/1.1` el miembro **`exact`** (`true` o `false`), después de `truncated`, cuando la sentencia tiene un `nearest`, también si el resultado se cortó. |
| VQ12 | **Normalización y forma escrita** (extiende CU7 y TJ12): en los argumentos de un `and` o un `or`, un operando con `distance` va después del mismo operando sin ella, y entre dos con `distance`, por la métrica en el orden `l2`, `dot`, `cosine`, `hamming` y después por el número de parámetro de `to`; lo demás sigue TJ12. `not` de una comparación de orden sobre una distancia se invierte como en CU7. Krummi escribe los miembros en este orden: en una expresión, en un elemento de `columns`, en una clave de orden y en un agregado, `distance` justo después de `col` (y antes de `value`, `values`, `as`, `desc` o `nulls`); en `distance`, `metric` y `to`; en `nearest` de una consulta, `op`, `col`, `distance`, `k`, `approximate` e `input`; en `nearest` de un plan, `op`, `col`, `distance`, `k`, `index` (si está) e `input`; en un parámetro vector, `type`, `element` y `dim`; en un vector `i8`, `scale` y `elements`. Para los presupuestos de documento (CU16), `nearest` es un nodo, y `distance` y `to` son parte de su operando, no nodos. |
| VQ13 | **Errores** (CU19, PE7, TJ18): los códigos de documento no válido de 17.4 están en [Códigos de 17.4](#códigos-de-174). Al ejecutar, junto con los valores de `count`, `offset` y `k` y los patrones de `like` (CU14, PE8, TJ18), en una sola secuencia en el orden en que aparecen en el documento y antes de los presupuestos: un `k` nulo o mayor que 10.000 falla con valor no válido, con la ruta del nodo `nearest` (como un `k` de `top_k`, PE8), en `expected` «de 0 a 10000» y en `found` el valor o `null`; y un vector consulta cero de una distancia con la métrica `cosine` falla con valor no válido, con la ruta de la expresión, el elemento de `columns`, la clave, el agregado o el nodo que tiene esa distancia, en `expected` «un vector no cero (N4)» y en `found` el vector, aunque no se llegue a leer ninguna fila; también al explicar con valores. Un vector consulta en otra forma o de otra longitud falla al leer los valores (CU4, `/args/i`). |
| VQ14 | **Documentos, versiones y formato** (CS3, PE22, TJ19): `query/1.2`, `plan/1.2`, `explain/1.2` y `execution/1.3` añaden las construcciones de VQ2–VQ12, y un documento de ejecución cuya sentencia es `query/1.2` o `plan/1.2` es `execution/1.3`; `store/1.2` añade a cada índice vectorial `metric`, después de `col`, para que una herramienta sepa qué distancia puede usar el camino aproximado; `result/1.1` y `comparison/1.1` escriben un vector `i8` con su escala, en la forma de VQ2, en lugar de solo sus elementos (corrige PE17, que la perdía; usuario: «Corregir en 17.4 (Recomendado)»), y `result/1.1` lleva `exact` (VQ11). Krummi escribe la menor versión que tiene las construcciones de cada documento, así que los de 17.1 a 17.3 conservan sus bytes, con tres excepciones: la descripción de un almacén con algún índice vectorial pasa a `store/1.2`, y un `result` o un `comparison` con una columna `i8`, a `1.1`. Un documento que dice una versión anterior y usa una construcción de 17.4 falla como un lector de esa versión: un `query/1.1` o un `plan/1.1` con `nearest`, con `unknown_op`; con `distance`, con `unknown_member`; y con un parámetro vector, con `invalid_type`; un `execution/1` a `execution/1.2` cuya sentencia es `query/1.2` o `plan/1.2` falla con `unsupported_version` en `/statement/krummi`. El formato del almacén no cambia: sigue en `17`. |
| VQ15 | **Comparación** (PE16): cuando la consulta de referencia tiene un `nearest` con permiso, Q y C se juzgan con el resultado exigido de VQ6 frente a las filas que pasan, que Krummi calcula con el plan de referencia y la distancia exacta, y, como en PE16, **por los valores visibles** de sus filas: el resultado es `"admissible"` si existe una selección de `min(k, filas que pasan)` filas **distintas** de las que pasan, en el orden de VQ5, cuyas proyecciones, una a una y en ese orden, son sus filas. Así, si la proyección oculta la clave y la distancia y dos filas que pasan se ven iguales, una repetición o un intercambio que no cambian los valores visibles no se distinguen de un resultado válido. Si no es admisible, la primera diferencia, en este orden: `{"kind": "columns"}`; `{"kind": "count", "expected", "found"}` si no tiene `min(k, filas que pasan)` filas; y después, recorriendo sus filas desde la posición 0 y emparejando cada una con la primera fila que pasa, aún sin emparejar y posterior en el orden de VQ5 a la emparejada antes, cuya proyección es igual: `{"kind": "order", "position"}` en la primera posición sin pareja cuya fila es la proyección de alguna fila que pasa, y si no, `{"kind": "row", "row"}` con la fila, que no es la proyección de ninguna fila que pasa. Sin el permiso, se juzgan con la regla de CS7, donde `nearest` es una ordenación sin empates. Usuario, al hallazgo R1 de la revisión con Codex: «Los valores visibles (Recomendado)». |
| VQ16 | **Medición** (CS14): dos cargas de sobrecoste nuevas, con el umbral de 0,80 frente a su operación directa, sobre una tabla de 100.000 filas con una clave `u64`, una columna `u8` `cat` con 10 valores repartidos por igual y un índice de 7.2 sobre ella, y una columna `vector(f32, 128)` con vectores al azar de semilla fija y un índice vectorial `l2` listo: **W38** `consulta-vecinos-exactos`, una sentencia con `nearest` exacto, `k` de 10 y el filtro `cat = v` (10.000 filas pasan), frente a la búsqueda exacta de 7.6 con el mismo filtro; y **W39** `consulta-vecinos-aproximados`, una sentencia con `nearest` con permiso, `k` de 10 y sin filtro (pasan las 100.000 filas, más que el umbral de VI6), frente a la búsqueda por el índice de 7.6; las dos proyectan la clave y la distancia y leen todas sus filas, con la suma de comprobación de sus claves y distancias igual a la de su referencia (CU22). Entran en la ejecución reducida con 10.000 filas y sin umbral, donde W39 toma el camino exacto; Voron y los demás motores dicen `no aplica`. SQLite no tiene vectores sin extensiones: el informe de cierre no compara 17.4 con SQLite y, en su lugar, compara W38, W39 y un umbral de distancia con las mismas consultas en PostgreSQL con pgvector, con el script de VI15, sin umbral (usuario: «pgvector (Recomendado)»); y mide antes y después las cargas existentes con la regla de N11. |
| VQ17 | **Límites y pruebas** (CS8): `nearest` guarda sus filas candidatas en la memoria de la ejecución y, pasado el presupuesto de memoria, desborda a disco como `top_k` (PE3, CU17); el conjunto de las filas que pasan que necesita el camino aproximado cuenta en la misma memoria y desborda como `key_union`. Sus fallos de memoria y desbordamiento llevan la ruta del nodo `nearest`. Las filas examinadas (CU16) cuentan cada fila y cada entrada de índice que la ejecución decodifica, también las que lee para calcular una distancia o reordenar candidatos; los códigos del índice vectorial no son filas y no cuentan. Los contadores de uso (PE18) cuentan las lecturas de la clave primaria y de los índices de 7.2, también las del camino aproximado; las del índice vectorial, no. **Pruebas**: AC-CS1 genera también distancias con cada métrica admitida, umbrales, claves de orden y proyecciones de distancia y `nearest` con y sin permiso, sobre columnas vector de cada elemento, con y sin coseno, con nulos y empates de distancia, con la semilla 17 y 10.000 consultas (CU23); con el permiso, cada resultado se juzga con VQ6. AC-CS3 muta también `distance`, `nearest`, los parámetros vector y sus valores, con 100.000 documentos. Ganchos de pruebas: el umbral de filas de VI6 (el de AC-VI6), uno que detiene el trabajador de 7.6 en un estado (entrenando, construyendo o reconstruyendo) y uno que cuenta las distancias que calcula la búsqueda de un `nearest`, sin las de las proyecciones y claves (AC-VQ7). |
| VQ18 | **Diferencias con el diseño**: frente a los documentos 4 y 8, los vecinos más cercanos son un nodo propio, `nearest`, con `k` de 0 a 10.000 y empates por clave primaria, y no una ordenación por distancia con `LIMIT`; frente al documento 12, la búsqueda aproximada no es un nodo `ApproxNearest` con un sondeo u objetivo de recall, sino el permiso `approximate` de `nearest`, y el plan usa el índice siempre que la consulta lo permite, dejando a VI6 la elección en cada ejecución, en lugar de un cruce estimado por el planificador; el filtro entero se aplica antes de buscar (VQ7); frente al README, la métrica coseno solo se pide sobre una columna coseno, como VI16, en lugar de calcular las normas en cada fila; y frente al documento 8, `nearest` da su columna y la clave primaria, y la distancia se proyecta encima. |

### Códigos de 17.4

Códigos de documento no válido que añade 17.4 a sus situaciones; la fase y los datos siguen la tabla de códigos de 17.1
y la de los planes, y la precedencia, CU19.

| Código | Fase | Situación | Ruta | `expected` / `found` |
|---|---|---|---|---|
| `invalid_type` | Estructura | Un descriptor vector con un `element` que no es `f32`, `f16`, `i8` ni `bit`, un `dim` fuera de 1 a 4.096 o que no es múltiplo de 8 en `bit`, o una lista de vectores | El descriptor | «un vector de f32, f16, i8 o bit, de 1 a 4096 dimensiones (múltiplo de 8 en bit), fuera de una lista» / el descriptor |
| `invalid_option` | Estructura | Una `metric` que no es de VQ3 | `metric` | «l2, dot, cosine o hamming» / el valor |
| `missing_member` | Estructura | Un `distance` sin `metric` o sin `to`, o sin `col` en su operando; un `nearest` sin `col`, `distance` o `k`; un elemento de `columns` con `distance` sin `as` | El objeto | El miembro que falta / `null` |
| `invalid_chain` | Estructura | `nearest` con `sort`, `limit` o `aggregate` en la misma cadena | El primero de esos nodos, al leer el documento | «nearest sin sort, limit ni aggregate» / el `op` del nodo |
| `type_mismatch` | Tipos | `distance` sobre una columna que no es vector, o junto a `path`, `read` o `elem` | El operando | «una columna vector sin path, read ni elem» / el tipo de la columna o el miembro que sobra |
| `type_mismatch` | Tipos | Una métrica que la columna no admite | `metric` | Las métricas que admite la columna / la métrica |
| `type_mismatch` | Tipos | Un `to` que no es un parámetro vector del elemento y la dimensión de la columna | `to` | El descriptor vector de la columna, sin `cosine` / el descriptor del parámetro |
| `type_mismatch` | Tipos | Un parámetro vector fuera de `to` | La referencia al parámetro | El tipo que pide ese lugar / el descriptor vector |
| `type_mismatch` | Tipos | Una operación que un `f64` no admite sobre una distancia (`prefix`, `like`, `exists`), o con un parámetro que no es `f32` ni `f64`; un `k` que no es `u64` | La expresión, o `k` | La operación o el tipo que admite / la operación o el tipo encontrado |
| `type_mismatch` | Tipos | Un `index` de un `nearest` de un plan que no es un índice vectorial de la tabla sobre su `col` con su métrica | `index` | «un índice vectorial sobre la columna con la métrica» / la columna y la métrica del índice, o «índice secundario» |
| `duplicate_name` | Tipos | Dos claves de orden o dos agregados del mismo `fn` con el mismo operando de distancia | El segundo | Como en CU19 |
*Anotación del 2026-12-14 desde los núcleos de distancia ([tables-vector-kernels.prd.md](../tables/tables-vector-kernels.prd.md)): VQ3: el valor de una
distancia es idéntico bit a bit también con cualquier conjunto de instrucciones que elijan los núcleos (NV2). VQ16: se
suman W40 y W41, como W38 y W39 con una columna coseno de 768 dimensiones y vectores normalizados (NV7), y la
comparación con pgvector suma tres consultas de coseno: W40, W41 y un umbral de distancia coseno sin filtro (NV8).*


### Estado de partida

Verificado el 2026-12-10 en el código (HEAD `b8035aab`), en los PRD de los ascendientes y hermanos y en los documentos
de diseño.

| Aspecto | Situación |
|---|---|
| Vectores en las consultas | Una columna vector admite `is_null`, la proyección y `count`; cualquier otra operación, y una clave de orden sobre ella, es `type_mismatch` (CU8). No hay parámetros vector: leer uno falla con `invalid_type` (CU5). No existe ni está reservado ningún operando, nodo u operador de distancia o de vecinos. |
| Salida de vectores | `result/1` y `comparison/1` escriben un vector como la lista de sus elementos; un `i8` sin su escala (PE17). |
| Documentos | `query/1.1`, `plan/1.1`, `explain/1.1`, `execution/1.2` y `store/1.1`; `result/1` y `comparison/1`. `store/1.1` describe cada índice vectorial con `name`, `id` y `col`, sin métrica ni estado (CU20). |
| Planes | Once operadores (PE3); `top_k` ordena por claves que se ordenan, sin techo de `k`, con los empates por clave primaria (PE3, PE7). |
| Planificador | No conoce los índices vectoriales; las columnas vector no tienen estadísticas. |
| Búsqueda de 7.6 | Búsqueda exacta por columna y métrica y búsqueda por un índice vectorial, con `k` de 1 a 10.000, un filtro de las condiciones de VI7 y un número de listas a sondear opcional; devuelven la clave primaria y la distancia `f64` de cada fila, en orden de distancia y con los empates por clave primaria, y una marca de exacto o aproximado. El umbral de filas de VI6 es de 20.000 filas. Un vector consulta ausente es un error. |
| Distancias | Núcleos deterministas para L2, producto escalar, coseno y Hamming, internos del motor; no hay una función pública que calcule una distancia. El producto escalar de dos vectores ortogonales da `-0`. Un vector `i8` lleva una escala `f32` después de sus elementos (documento 5). |
| Índices vectoriales | Crearlos o borrarlos cambia la marca de estado de los índices de la tabla; entrenarlos, construirlos y publicar una generación, no (VI1, IX6). Estados entrenando, construyendo, listo y listo y reconstruyendo (VI4, VI11). |
| Banco | Cargas W1 a W37; ninguna con vectores. La medición de 7.6 frente a pgvector es un script aparte, sin umbral (VI15). |
| Formato | La versión de formato vigente es `17`. |

## Actores

- **Desarrollador integrador**: busca filas por umbral de distancia, ordena y proyecta por distancia y pide los `k`
  vecinos más cercanos con cualquier filtro, exactos o, si lo permite, aproximados por un índice vectorial.
- **Agente o herramienta**: genera documentos con distancias y `nearest`, los valida, lee en la explicación el camino
  que tomó la búsqueda y compara candidatas con el resultado exigido de VQ6 (CS12).
- **Mantenedor**: ejecuta las pruebas, W38, W39 y la comparación con pgvector en Windows y en Linux.

## Flujo

1. La aplicación escribe una consulta con un umbral, una ordenación o una proyección de distancia, o con `nearest`, con
   la API fluida o en JSON, y declara el vector consulta como parámetro (VQ1–VQ5).
2. La prepara: Krummi la valida con los códigos de CU19, TJ18 y VQ13, la normaliza (VQ12) y la planifica; con
   permiso y un índice vectorial que lo cumple, el plan lo usa (VQ6, VQ7).
3. La ejecuta con sus valores; un `k` fuera de su dominio o un vector cero con coseno fallan antes de devolver el
   cursor (VQ13). Lee las filas y, desde la primera lectura, si el resultado fue exacto (VQ11).
4. Pide la explicación y ve el índice, sus estimaciones y, con ejecución, el camino de cada `nearest` (VQ10); puede
   preparar su plan (VQ8).

## Validaciones y mensajes

Valen las de los ascendientes y las de 17.1 a 17.3. Este PRD añade, solo de la biblioteca (los datos de cada error en
[Códigos de 17.4](#códigos-de-174) y VQ13):

| Situación | Regla | Clase de error |
|---|---|---|
| Un descriptor vector con un elemento que no existe o una dimensión no válida, o una lista de vectores | VQ2 | Documento no válido, `invalid_type` |
| Una `metric` que no es `l2`, `dot`, `cosine` ni `hamming` | VQ3 | Documento no válido, `invalid_option` |
| Un `distance` sin `metric`, sin `to` o sin `col`; un `nearest` sin `col`, `distance` o `k`; una distancia proyectada sin `as` | VQ3–VQ5 | Documento no válido, `missing_member` |
| `nearest` con `sort`, `limit` o `aggregate` en la misma cadena | VQ5 | Documento no válido, `invalid_chain` |
| `distance` sobre una columna que no es vector, o con `path`, `read` o `elem` | VQ3 | Documento no válido, `type_mismatch` |
| Una métrica que la columna no admite (`cosine` en una columna sin coseno; `l2` o `dot` en una con coseno o en una `bit`; `hamming` fuera de `bit`) | VQ3 | Documento no válido, `type_mismatch` |
| Un `to` que no es un parámetro vector del elemento y la dimensión de la columna; un parámetro vector fuera de `to` | VQ2, VQ3 | Documento no válido, `type_mismatch` |
| Una operación que un `f64` no admite sobre una distancia, o con un parámetro que no es de coma flotante; un `k` que no es `u64` | VQ4, VQ5 | Documento no válido, `type_mismatch` |
| Dos claves de orden o dos agregados del mismo `fn` con el mismo operando de distancia | VQ4 | Documento no válido, `duplicate_name` |
| Un `index` de un `nearest` de un plan que no es un índice vectorial sobre su columna con su métrica | VQ8 | Documento no válido, `type_mismatch` |
| Un `index_scan` sobre un índice vectorial | PE7 | Como un índice que no existe |
| Una construcción de 17.4 en un documento de una versión anterior | VQ14 | Documento no válido, el código de VQ14 |
| Un vector consulta con otra longitud, o con un elemento o una escala en otra forma, NaN, infinito o fuera de su dominio | VQ2 | Valor no válido, al leer los valores |
| Un `k` nulo o mayor que 10.000 | VQ5, VQ13 | Valor no válido, al ejecutar o explicar con valores |
| Un vector consulta cero con la métrica `cosine` | VQ13 | Valor no válido, al ejecutar o explicar con valores |
| `nearest` que pasa su memoria en modo temporal, o su desbordamiento | VQ17 | Límite superado, con la ruta del `nearest` (CU17) |

Un vector consulta nulo no es un error: todas las distancias son nulas, un umbral no deja pasar ninguna fila y
`nearest` da un resultado vacío (VQ3, VQ5); a diferencia de 7.6, donde buscar sin vector consulta es valor no válido.
Una tabla vacía, un filtro que no deja pasar ninguna fila, un índice que no está listo y un permiso `approximate` sin
índice vectorial que lo cumpla tampoco son errores (VQ6).

## Salida

La salida existente conserva su forma y sus bytes: los documentos de 17.1 a 17.3 se siguen escribiendo con su versión,
salvo la descripción de un almacén con índices vectoriales y los `result` y `comparison` con una columna vector `i8`
(VQ14). Ejemplos de las formas nuevas, que fijan los documentos de referencia de la ejecución:

Los 10 vecinos más cercanos, con el camino aproximado permitido, entre los productos de una categoría cuyo nombre casa
con un patrón, sobre `productos(id u64, cat u8, nombre string ci, emb vector(f32, 3))`, proyectando la clave y la
distancia:

```json
{"krummi":"query/1.2","table":"productos",
 "params":[{"type":"u8"},{"type":"string"},{"type":"vector","element":"f32","dim":3},{"type":"u64"}],
 "root":{"op":"project","columns":["id",{"col":"emb","distance":{"metric":"l2","to":{"param":2}},"as":"dist"}],
  "input":{"op":"nearest","col":"emb","distance":{"metric":"l2","to":{"param":2}},"k":{"param":3},"approximate":true,
   "input":{"op":"filter","predicate":{"op":"and","args":[
     {"op":"eq","col":"cat","value":{"param":0}},
     {"op":"like","col":"nombre","value":{"param":1}}]},
    "input":{"op":"scan"}}}}}
```

(Sin espacios ni saltos de línea en la forma de Krummi, CS4; aquí se parte para leerlo.) Sus valores en un documento
de ejecución: `"args":[3,"%silla%",[0.5,-1.25,2],"10"]`. Un vector `i8`: `{"scale":0.0078125,"elements":[12,-3,127]}`.
Un umbral: `{"op":"lt","col":"emb","distance":{"metric":"cosine","to":{"param":0}},"value":{"param":1}}`.

Un `nearest` en un plan, con el índice:
`{"op":"nearest","col":"emb","distance":{"metric":"l2","to":{"param":2}},"k":{"param":3},"index":"productos_emb","input":{...}}`.
Un índice vectorial en `store/1.2`: `{"name":"productos_emb","id":"5c1e9a0b7d2f4361","col":"emb","metric":"l2"}`.

En la explicación con ejecución, la entrada de `nodes` de un `nearest` termina con `"path":"approximate"` o
`"path":"exact"` (VQ10). En la ejecución acotada: `{"krummi":"result/1.1","columns":[...],"rows":[...],"truncated":false,"exact":false}`.
Una distancia proyectada es una columna `f64` que admite nulos, con la forma de `f64` de CU6, y la lectura tipada del
cursor la lee como un `f64` (LT2).

Lecturas sin copia (D11, AC-CS10): la distancia es un valor que calcula la ejecución y se devuelve en una copia propia
de la aplicación, como dice *Salida* del padre. La columna vector que da `nearest` también, aunque no haya desbordado
a disco: `nearest` guarda sus candidatas mientras busca, así que sus vectores no se pueden prestar desde las páginas del
almacén. Es una **excepción nueva** a *Salida* del padre y a AC-CS10, que solo copian lo desbordado, y a D11 y AC20 de
la raíz, y lleva su anotación. Las columnas que se leen encima con `key_lookup`, y la columna vector de una consulta sin
`nearest`, siguen sin copia, como en 17.1.

## Reutilización

- Los núcleos de distancia deterministas y la búsqueda exacta y por índice de 7.6, con su filtro primero, el umbral de
  VI6, la ampliación del sondeo y la evaluación exacta de las filas pendientes (VI5–VI8, VI16).
- Las reglas de los valores vector de N4 y E7 (dimensión, NaN, infinitos, vector cero en coseno, `-0`) y la escala de
  `i8` del documento 5.
- Las fases, los códigos y el objeto de error de 17.1 (CU19), los operadores, la validación, las estimaciones y la
  explicación de 17.2 (PE3–PE16), y los operandos, la normalización y la forma escrita de 17.3 (TJ8, TJ12–TJ14).
- `top_k`, `key_union` y `key_lookup` de 17.2 como modelo de las columnas, el desbordamiento y la lectura tardía de la
  fila de `nearest`.
- El generador de datos y el script de comparación con pgvector de VI15; la comparación con las operaciones directas de
  CU22.

## Fuera de alcance

- Elegir el número de listas a sondear o un objetivo de recall desde la consulta o el plan (el `nprobe` del documento
  12): la búsqueda usa el de 7.6.
- Nombrar en la consulta el índice vectorial que debe usar; forzarlo de otra forma que preparando un plan (*Fuera de
  alcance* del padre).
- Usar un índice vectorial para un umbral de distancia, una ordenación por distancia o un `top_k`; filtrar después de
  buscar.
- Distancias entre dos columnas, de una columna a un valor de JSON, o con otro operando que un parámetro (17.5); la
  métrica coseno sobre una columna sin coseno, y `l2` o `dot` sobre una columna coseno; listas de vectores e `in` de
  vectores.
- `offset` en `nearest`, y `nearest` con `sort`, `limit` o `aggregate` en la misma consulta: una decisión de este PRD
  (VQ5); se pagina con un `k` mayor.
- Índices vectoriales sobre columnas `bit` (7.6), y crear, reconstruir o informar índices vectoriales desde una consulta.
- Estadísticas de las columnas vector o de las distancias.
- Contar las lecturas de un índice vectorial en los contadores de uso (PE18).
- Comparar 17.4 con SQLite (VQ16).

## Dejado a la implementación

- Cómo encuentra el planificador las filas que pasan, por su modelo de coste (CS5, VQ7).
- El número de listas que sondea, el número de candidatos que reordena y el umbral de filas de VI6, como en 7.6.
- Cómo calcula `nearest` los `k` vecinos (un montículo acotado, la lectura tardía de las filas) y si compara con el
  cuadrado de un umbral `l2`, siempre que el resultado sea el de VQ4–VQ6.
- Los nombres de Rust de las operaciones de la API fluida y de la marca de exacto del cursor (D8 del padre).

## Criterios de aceptación

Valen los de los ascendientes; AC-CS1, AC-CS2, AC-CS3, AC-CS4, AC-CS6, AC-CS7, AC-CS8, AC-CS10, AC-CS12, AC-CS14 y
AC-CS17 se repiten con las construcciones de 17.4: AC-CS4 con crear y borrar un índice vectorial que usa un plan;
AC-CS6 con la memoria de `nearest` llegando a su límite y pasándolo en modo temporal, y su desbordamiento en un almacén
en disco; AC-CS8 con distancias nulas; AC-CS10 con la distancia y la columna vector de `nearest` como copias; y AC-CS12
con las formas de los vectores de VQ2.

1. **AC-VQ1** — Dada una tabla de 1.000 filas con columnas vector `f32`, `f16`, `i8` y `bit`, con y sin coseno, y filas
   nulas, cuando se proyecta la distancia con cada métrica admitida y un vector consulta, entonces cada valor es, bit a
   bit, el que da para esa fila la búsqueda exacta de 7.6 con `k` de 1.000, nulo en las filas nulas, y `+0` en lugar de
   `-0` con `dot` y dos vectores ortogonales; con un vector consulta nulo, todos son nulos; y con cada métrica no
   admitida, la preparación falla con `type_mismatch` (VQ3).
2. **AC-VQ2** — Dada una tabla con distancias conocidas, cuando se filtra por `lt`, `le`, `gt`, `ge`, `eq` e `in` de una
   distancia, con `not`, y se agrega `min`, `max`, `sum`, `avg` y `count`, entonces el resultado es el de comparar y
   agregar esos `f64` (CU12); y un umbral da las mismas filas con un plan que recorre la tabla, uno por un índice de
   7.2 y, con un índice vectorial listo y una consulta con permiso, con el plan que elige el planificador (VQ4).
3. **AC-VQ3** — Dadas filas con distancias distintas, iguales en `f64` y distintas en su cuadrado, e iguales del todo,
   cuando se piden con `nearest` exacto con `k` de 0, 1, el número de filas que pasan, uno más y 10.000, entonces dan
   las filas de VQ5 en su orden, con los empates por clave primaria y por el cuadrado en `l2`; ninguna fila con el vector
   nulo; y la misma secuencia con un plan por la clave primaria, uno por un índice de 7.2 y uno que recorre la tabla
   (VQ5).
4. **AC-VQ4** — Dada una tabla de 50.000 filas con un índice vectorial listo, cuando se pide `nearest` sin permiso,
   entonces el plan de la explicación no tiene `index` y el resultado es exacto; cuando se pide con permiso, entonces el
   plan tiene `index`; con el umbral de VI6 fijado en 1.000 con su gancho y un filtro que deja pasar 10.000 filas, la
   explicación con ejecución da `"path":"approximate"`, el cursor dice aproximado desde su primera lectura y el
   resultado cumple VQ6; y con un filtro que deja pasar 500, `"path":"exact"`, el cursor dice exacto y el resultado es
   el exacto (VQ6, VQ10, VQ11).
5. **AC-VQ5** — Dado un filtro con condiciones que VI7 no tiene (`or`, `like`, una ruta de JSON, un `any`, un umbral de
   distancia), cuando se pide `nearest` con permiso, `k` de 10 y el umbral de VI6 bajado con su gancho, sobre una tabla
   donde las filas que pasan están lejos de las listas que se sondean primero, entonces la explicación con ejecución da
   `"path":"approximate"`, vuelven 10 filas y todas cumplen el filtro (VQ6, VQ7).
6. **AC-VQ6** — Dado un índice vectorial detenido con el gancho de VQ17 en entrenando, en construyendo y en
   reconstruyendo, y listo con filas pendientes, cuando se ejecuta una misma sentencia con permiso en cada estado,
   entonces su plan tiene `index` y no se vuelve a planificar; el resultado es exacto y el cursor dice exacto mientras
   no hay generación lista, cumple VQ6 después, y las filas pendientes aparecen con su distancia exacta; y cuando se
   crea o se borra un índice vectorial, entonces la consulta se vuelve a planificar, con `index` o sin él, y un plan que
   lo usa falla con esquema distinto (VQ9).
7. **AC-VQ7** — Dada una consulta con `nearest` exacto, `k` de 10 y sin proyectar la distancia, sobre una tabla de
   100.000 filas y un filtro de igualdad sobre una columna con un índice de 7.2 que deja pasar 100, cuando se ejecuta,
   entonces el gancho de VQ17 cuenta 100 distancias calculadas: el filtro se aplica antes (VQ7).
8. **AC-VQ8** — Dados parámetros vector en cada forma aceptada y rechazada de VQ2 (elementos que se redondean,
   subnormales, `-0`, un `f16` que desborda, `"NaN"`, un `i8` de 128 y de -129, una escala infinita, cero y negativa, un
   `bit` de 2, otra longitud), cuando se leen en un documento de ejecución, entonces cada aceptado da su vector y se
   escribe en la forma de VQ2, que leída de nuevo da los mismos bytes, y cada rechazado falla con valor no válido y su
   ruta `/args/i` (VQ2).
9. **AC-VQ9** — Dados documentos no válidos, uno por cada fila de [Códigos de 17.4](#códigos-de-174), cuando se
   preparan, entonces fallan con su código, su ruta, `expected` y `found` de esa tabla, con la precedencia de CU19; y
   cuando se ejecuta sobre una tabla vacía con un `k` nulo, con uno de 10.001, con un vector cero con `cosine` (también
   con `k` de 0), y con un `count` nulo antes que un `k` nulo en el documento, entonces falla con valor no válido, sin
   cursor, con los datos y la ruta de VQ13 y con el primero en el orden del documento (VQ13).
10. **AC-VQ10** — Dadas consultas con distancias y `nearest` en cualquier orden de argumentos, cuando se validan sin
    ejecutar, entonces devuelven la forma normalizada y los bytes de VQ12; dos que solo difieren en el orden de sus
    argumentos dan los mismos bytes; y la API fluida da el mismo documento que su JSON (VQ1, VQ12).
11. **AC-VQ11** — Dada una tabla de 1.000 filas, cuando se preparan y ejecutan planes con `nearest` con `k` de 5, con y
    sin `index`, sobre un `table_scan`, sobre un `index_scan` con `key_lookup`, sobre un `filter` y sobre un
    `index_scan` de un índice multientrada que da filas repetidas, con `key_lookup` y `project` de la distancia encima,
    entonces cada uno da 5 filas distintas, con la columna vector y la clave primaria del `nearest`, las mismas que la
    consulta equivalente; un `top_k` por distancia da la columna vector y la clave; y uno con un `index` sobre otra
    columna o métrica falla con `type_mismatch`, uno cuya entrada no da la clave con `missing_key`, uno cuya entrada no
    da la columna vector con `unavailable_column` y un `plan/1.1` con `nearest` con `unknown_op` (VQ8, VQ14).
12. **AC-VQ12** — Dadas consultas explicadas con y sin valores, entonces un umbral de distancia tiene `"upper_bound"` y
    `est_rows` igual a las filas de su entrada, y `nearest` el `est_rows` y la confianza de VQ10; con ejecución, cada
    `nearest` tiene `path` como último miembro de su entrada de `nodes`, y los demás operadores no lo tienen; y la
    explicación en texto de un `nearest` con ejecución contiene la palabra de su camino (VQ10).
13. **AC-VQ13** — Dada una comparación cuya referencia tiene `nearest` con permiso y proyecta la clave primaria y la
    distancia, cuando la candidata es el plan de su explicación, entonces es `"admissible"`; cuando un gancho de
    pruebas altera la candidata (quita una fila, añade una que no pasa, cambia la distancia de una, repite una o
    intercambia dos), entonces es `"not_admissible"` con `count`, `count`, `row`, `order` u `order`, respectivamente; y
    cuando la referencia solo proyecta una columna en la que dos filas que pasan valen lo mismo, y la candidata repite
    una de ellas o las intercambia, entonces es `"admissible"` (VQ15).
14. **AC-VQ14** — Dados documentos de 17.1 a 17.3, cuando se leen y se vuelven a escribir, entonces conservan su versión
    y sus bytes; un `query/1.1` con `nearest`, con `distance` y con un parámetro vector falla con el código de VQ14, y un
    `execution/1.2` con un `query/1.2` con `unsupported_version`; un `result` con una columna `i8` se escribe como
    `result/1.1` con la escala; la descripción de un almacén con un índice vectorial es `store/1.2` con su métrica y una
    sin ellos sigue en `store/1.1`; los documentos de referencia pasan su JSON Schema; y la versión de formato sigue en
    `17` (VQ14).
15. **AC-VQ15** — Dadas W38 y W39, cuando se ejecuta el banco completo en Windows y en Linux, entonces el informe da la
    razón de cada una frente a su operación directa y si llega a 0,80; y el informe de cierre incluye la comparación con
    pgvector y las mediciones antes y después de N11 (VQ16).
16. **AC-VQ16** — Dados AC-CS1 y AC-CS3 con los generadores de VQ17, cuando se ejecutan, entonces todos los resultados
    son admisibles con la regla que les toca y ningún documento mutado termina en un pánico (VQ17).

## Anotaciones a otros PRD

Este PRD cambia o precisa reglas de documentos anteriores, que llevarán las anotaciones del día de su cierre (en sus
traducciones también):

- Consultas: *Salida* y AC-CS10, la columna vector que da `nearest` se devuelve en una copia propia, aunque no haya
  desbordado (*Salida* de este PRD); CS1, el operando de distancia es `distance`; CS3 y CS12, las versiones de VQ14 y el miembro `exact` de
  `result/1.1`; CS4, hay parámetros vector (VQ2); CS7, el camino aproximado se permite con `approximate` y exige el
  resultado de VQ6; CS8, el `k` de `nearest` va de 0 a 10.000; CS14, 17.4 compara con pgvector en lugar de SQLite
  (VQ16).
- Consultas de una tabla: CU2 (el nodo `nearest` en la cadena), CU3, CU8, CU9, CU10 y CU12 (los operandos, claves y
  agregados con `distance`), CU4 (`execution/1.3`), CU5 y CU6 (los parámetros vector y sus formas), CU7 (la
  normalización), CU14 (las comprobaciones de `k` y del vector cero), CU19 y la tabla de códigos (VQ13), CU20
  (`store/1.2`) y la forma escrita (VQ12).
- Planes y explicación: PE2, PE3, PE4, PE5, PE7, PE8, PE11, PE12, PE13, PE14, PE15, PE16, PE17 (la escala de `i8`, y
  los parámetros vector ya no siguen fuera), PE18 y PE22 (VQ8, VQ10, VQ11, VQ14, VQ15, VQ17).
- Condiciones sobre texto y JSON: TJ12, el orden de los operandos con `distance` (VQ12); TJ14, las columnas de `top_k`
  con una distancia (VQ8).
- Índices vectoriales: VI5, la consulta admite `k` de 0 y un vector consulta nulo (VQ5); VI7, las demás condiciones las
  aplica 17.4 antes de buscar (VQ7); *Fuera de alcance*, el umbral de distancia lo cubre 17.4 (VQ4).
- Padre raíz, D11 y AC20: la columna vector que da `nearest` se devuelve en una copia propia, como lo desbordado
  (*Salida* de este PRD).
- Diseño, documentos 4, 5, 8, 12 y README: las diferencias de VQ18.

## Referencias

- Padre: [queries.prd.md](queries.prd.md) v1.0 (CS1–CS14, reparto); raíz: [krummi.prd.md](../krummi.prd.md) (D8, D11)
- Hermanos: [queries-single-table.prd.md](queries-single-table.prd.md) (CU1–CU24),
  [queries-plans-explain.prd.md](queries-plans-explain.prd.md) v1.2 (PE1–PE27),
  [queries-text-json.prd.md](queries-text-json.prd.md) v1.1 (TJ1–TJ24),
  [queries-typed-rows.prd.md](queries-typed-rows.prd.md), [queries-row-cursor.prd.md](queries-row-cursor.prd.md)
- Tablas: [tables.prd.md](../tables/tables.prd.md) (N4, anotación del 2026-11-10 de 7.6),
  [tables-schema.prd.md](../tables/tables-schema.prd.md) (E7),
  [tables-vector-indexes.prd.md](../tables/tables-vector-indexes.prd.md) (VI1–VI16)
- Diseño: [docs/design/tables/README.md](../../../design/tables/README.md) y sus documentos 4, 5, 8, 11 y 12

## Tiempo de elaboración

Medido con el historial de la sesión de Claude Code. Si la persona tarda más de 10 min en responder, se cuentan 10 min y el resto se descarta como inactividad. Intervenciones: mensajes y respuestas de la persona después del pedido inicial.

| Sesión | Inicio | Reloj | Descartado | Activo | Agente | Persona | Intervenciones |
|---|---|---|---|---|---|---|---|
| 9516ecc5 | 2026-12-10 09:25 UTC+00:00 | 1 h 1 min | 6 min | 55 min | 34 min | 21 min | 8 |

<!-- prd-time: [{"session": "9516ecc5-6974-480a-a06e-fde92df19af9", "start": "2026-12-10T09:25:10.817000+00:00", "wall": 3677, "discarded": 365, "agent": 2034, "human": 1278, "interventions": 8, "idle_minutes": 10}] -->
