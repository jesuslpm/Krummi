# Planes y explicación de las consultas — PRD

**Versión**: 1.2
**Fecha**: 2026-12-07
**Documento padre**: [Consultas de Krummi — PRD](queries.prd.md) (v1.0)

## Objetivo y contexto

Construir **17.2, planes y explicación**, el segundo PRD hijo del [reparto de las consultas](queries.prd.md#reparto-en-prd-hijos):
una aplicación ve cómo ejecuta Krummi una consulta, con las estimaciones y, si la ejecuta, lo que pasó de verdad en
cada operador; puede guardar ese plan, cambiarlo y prepararlo como sentencia; un agente o una herramienta ejecuta una
sentencia acotada a unas filas y compara su resultado con el de una consulta de referencia; y la aplicación lee cuánto
se usa cada índice y recibe el registro de cada ejecución. Es lo que necesita quien afina consultas, a mano o con un
agente, y la base del perfil de 17.13.

Este PRD hereda todo lo de sus ascendientes ([queries.prd.md](queries.prd.md), [krummi.prd.md](../krummi.prd.md)) y lo
que fijaron sus hermanos anteriores ([queries-single-table.prd.md](queries-single-table.prd.md),
[queries-typed-rows.prd.md](queries-typed-rows.prd.md), [queries-row-cursor.prd.md](queries-row-cursor.prd.md)), y fija lo
que la celda *Fija* de 17.2 le encarga. El estado de partida técnico son los documentos de diseño 4, 8, 10, 11 y 15
([README](../../../design/tables/README.md)); cuando difieren, gana el 11, salvo donde este PRD declara otra cosa (PE24).
Lo que cambia o precisa reglas anteriores está anotado (ver [Anotaciones a otros PRD](#anotaciones-a-otros-prd)).

### Decisiones de producto

| ID | Decisión |
|---|---|
| PE1 | **Superficie**: en Rust. Preparar acepta un documento de plan (`plan/1`) además de uno de consulta, y la sentencia que resulta se ejecuta, se cancela y se lee por su cursor como la de una consulta (CU14–CU18, CF1–CF9). Preparar un plan no planifica ni espera a un muestreo. Nuevas funciones: la **explicación** de una sentencia (PE9), su **forma en texto** (PE14), la **ejecución acotada** (PE15), la **comparación** (PE16), los **contadores de uso** del almacén (PE18) y el **receptor de ejecuciones** (PE20). No hay API fluida para escribir planes. |
| PE2 | **Documento de plan** (`plan/1`, CS3, CS6): un objeto con `krummi`, `refs`, `params` (las declaraciones de CU5, con sus reglas) y `root` (el operador raíz). `refs` es obligatorio y es una lista con exactamente una tabla en 17.2: `{"table", "id", "schema_state", "schema_version", "columns", "indexes"}`, con el nombre de la tabla, su identidad, su marca de estado de esquema, su versión de esquema (un entero), `columns`, `{<nombre>: <identidad>}` con exactamente las columnas de la tabla que leen sus recorridos y búsquedas (sus `cols`) más las de la clave primaria y las de la clave de cada índice que usa (los nombres que crea un `aggregate` no son columnas de la tabla y no van en `refs`), e `indexes`, `{<nombre>: <identidad>}` con exactamente los índices que usa, vacío si no usa ninguno; identidades y marcas en la forma de `bind` (CU5), y `columns` e `indexes` en el orden de los bytes de sus nombres. Un plan no lleva estimaciones ni métricas (CS6): `est_rows`, `est_cost` o cualquier miembro que no esté en PE3 es un miembro desconocido. |
| PE3 | **Operadores** (documento 8, en `snake_case` por §2.1 del 11), cada uno un objeto con `op`, sus miembros e `input` (un operador) o `inputs` (una lista de dos o más) al final: **`table_scan`** (`table`, `ranges`, `dir`, `cols`) lee la tabla por su clave primaria; **`index_scan`** (`index`, `ranges`, `dir`, `cols`) lee las entradas de un índice; **`key_lookup`** (`table`, `cols`, `input`) lee, por cada fila de su entrada, la fila de la tabla con su clave primaria; **`filter`** (`predicate`, `input`), con las expresiones de CU3; **`project`** (`columns`, `input`), **`sort`** (`keys`, `input`), **`limit`** (`count`, `offset`, `input`) y **`aggregate`** (`aggregates`, `input`), como en la consulta (CU2, CU9–CU12); **`top_k`** (`keys`, `k`, `offset`, `input`) ordena por `keys` y deja, saltadas `offset` filas, las `k` siguientes, con los empates rotos por la clave primaria en orden ascendente; un `k` de 0 da un resultado vacío; `k` y `offset` no tienen techo, y pasado el presupuesto de memoria `top_k` desborda a disco como `sort` (CU17). Usuario: «sin techo para k ni para offset. Si tiene que ordenar porque no hay índice y se supera el límite de memoria se hace ordenación externa o spill»; **`key_union`** y **`key_intersect`** (`inputs`) dan las claves primarias que da alguna de sus entradas, o todas, una vez cada una y en orden ascendente de la clave. `k` y `offset` de `top_k` son parámetros `u64`, y `offset` es opcional y falta como cero. `dir` es `"forward"` o `"backward"`: el sentido del recorrido en el orden de las entradas de N5. `cols` es la lista de columnas que da el recorrido o la búsqueda, sin repetidas, en ese orden; puede estar vacía en `table_scan` e `index_scan`, no en `key_lookup`. Todos los miembros son obligatorios salvo `offset` de `top_k` y los que la consulta ya tiene opcionales (`count` u `offset` de `limit`, `desc` y `nulls` de las claves de orden), que faltan como en CU2 y CU10. Una suma de `k` y `offset` que pasa de `u64` no es un error (CU11). `key_union` y `key_intersect` desbordan a disco, como `sort`, pasado el presupuesto de memoria. `table` e `index` son nombres de `refs`. Los nombres reservados del documento 8 (`hash_join`, `group_by`, …) y cualquier otro son operaciones desconocidas. |
| PE4 | **Composición**: un plan es un árbol libre de esos operadores. `table_scan` e `index_scan` son hojas; `key_union` y `key_intersect` tienen dos o más entradas; los demás, una. Cualquier operador puede ser la entrada de cualquier otro que tenga entrada, siempre que su entrada dé las columnas que usa (PE5): por ejemplo, un `filter` sobre un `aggregate` filtra su única fila, y un `limit` bajo un `sort` ordena solo las filas que dejó pasar. Ningún operador de 17.2 exige un orden a su entrada. Una raíz sin columnas es válida: su resultado tiene filas sin columnas. Usuario: «Árbol libre (Recomendado)». El documento de plan es un formato de transporte, no la representación interna del plan: Krummi puede ejecutar un plan como quiera, siempre que dé el resultado, los errores y los diagnósticos que fija este PRD. Las formas comunes se ejecutan con **caminos especializados**, y el ejecutor general queda para las demás: al menos los que ya existen (la búsqueda por toda la clave primaria con `eq` o `in`, y el cursor de etapas fijas de 17.1 sobre un recorrido, una búsqueda, una unión o una intersección), que un plan de la misma forma usa igual que una consulta; qué otras formas se especializan lo deciden las mediciones. Usuario: «quisiera que hubiera caminos especializados, generalizar suele dar malos resultados de rendimiento». Usuario: «el JSON que describe el plan no tiene por qué ser la representación interna del plan, es sólo un formato de transporte». |
| PE5 | **Columnas de cada operador** (documento 8, y CU9 para las del resultado): `table_scan` da sus `cols`, de entre las columnas de la tabla; `index_scan`, sus `cols`, de entre las columnas de la clave del índice, sus incluidas y las de la clave primaria; `key_lookup`, sus `cols`, de entre las de la tabla, en el orden de `cols` y con las filas en el orden de su entrada; `filter`, `sort` y `limit`, las de su entrada; `project`, sus `columns`; `aggregate`, sus agregados con los nombres `as` y los tipos de CU12; `top_k`, sus claves de orden, en su orden, y después las columnas de la clave primaria que no son claves, en el orden de la clave; `key_union` y `key_intersect`, las de la clave primaria, en su orden. Cada columna que un operador usa (en `predicate`, `keys`, `columns`, `aggregates`) la tiene que dar su entrada; la entrada de `key_lookup` y de `top_k`, y cada entrada de `key_union` y `key_intersect`, tiene que dar todas las columnas de la clave primaria. Cada operador resuelve los nombres que usa entre las columnas que da su entrada, no en el catálogo: un `as` de un `aggregate` es una columna nueva, con el tipo de CU12, aunque se llame como una de la tabla. Las columnas de la clave primaria que exigen `key_lookup`, `top_k`, `key_union` y `key_intersect` tienen que venir de la tabla, por operadores que dejan pasar las columnas de su entrada; una columna de un `aggregate` con el mismo nombre y tipo no es la clave, y el plan falla con `missing_key`. Así un plan nunca da una clave inventada a una búsqueda por clave (CS6). |
| PE6 | **Intervalos**: `ranges` es una lista no vacía; cada intervalo es `{"eq": [...], "lower": [...], "upper": [...]}`, los tres opcionales pero ninguno vacío. `eq` fija las primeras columnas de la clave (la del índice seguida de la clave primaria, o la clave primaria en `table_scan`), una por elemento: `{"param": i}` de un parámetro del tipo de la columna, `{"param": i}` de un parámetro lista de ese tipo, o `{"is_null": true}`, que pide los nulos. Los valores que fija `eq` son los **puntos** del intervalo: uno si no hay listas; con listas, cada valor de la lista o, con varias, cada combinación de sus valores (con un índice de `country` y `status`, `country` en `[ES, FR]` y `status` en `[A, B, C]` son seis puntos), y el intervalo se lee en cada punto. `lower` y `upper` acotan la columna siguiente a las de `eq` por su valor, también en una columna descendente (`lower` es la cota de los valores menores): cada uno es una lista de `{"value": {"param": i}, "inclusive": bool}`, los dos miembros obligatorios, y la cota efectiva es la más estrecha con los valores de la ejecución. Una cota excluye los nulos de su columna (IX9). Un intervalo sin miembros es la clave entera, con los nulos. Un recorrido da cada entrada que cae en alguno de sus intervalos, una sola vez, en el orden de las entradas en el sentido `dir`, aunque los intervalos se solapen o vengan desordenados. Un valor nulo en `eq` o en una cota no casa con ninguna entrada (CS7); una lista nula o vacía deja el intervalo sin puntos. Usuario, a los límites de intervalos y puntos (PE8): «Sí, me sirve así». Los tipos casan como en CU5, y un valor fuera del dominio de la columna se compara por su valor exacto (300 en una columna `u8` no casa con ninguna entrada). `is_null` sobre una columna que no admite nulos no da entradas. Los puntos se cuentan después de quitar los repetidos de cada lista, como al ejecutar una consulta (CU7). |
| PE7 | **Validación de un plan** (CS6, CS10): las fases y la precedencia de CU19 (sintaxis; estructura, con los presupuestos de documento de 17.1; enlace; tipos), con una fase más, **invariantes**, entre tipos y la admisión (§2.5 del documento 11). En el enlace, cada nombre de `refs` resuelve en el catálogo que ve la transacción a la misma identidad, la tabla tiene la misma marca de estado de esquema y la misma versión de esquema, y cada índice pertenece a la tabla; si no, falla con esquema distinto como dice la [tabla de invalidación](queries.prd.md#invalidación-de-las-sentencias), con la ruta en `refs` del primer valor que no coincide y en `expected` y `found` lo fijado y lo actual: la identidad de la tabla (nula si su nombre ya no existe), su marca de estado de esquema (con sus dos versiones de esquema en el mensaje), o la identidad de una columna o un índice (nula si ya no existe). Un nombre de tabla que es de un árbol o una secuencia falla con tipo distinto (CU13), y el de un índice vectorial, como un índice que no existe. Un índice creado después no invalida el plan, que se ejecuta sin usarlo. En los tipos, `top_k` exige claves que se ordenan, como `sort` (CU8). La admisión es al ejecutar (PE8). Los códigos y su aplicación a los planes están en [Códigos de los planes](#códigos-de-los-planes). |
| PE8 | **Admisión y ejecución de un plan**: la llamada que ejecuta comprueba lo de CU14 y, con los valores de `count` y `offset`, los de `k` y `offset` de `top_k`, en el orden en que aparecen en el documento: uno nulo falla con valor no válido (CU11). Con el presupuesto de las listas de `in` comprueba el de los **puntos**: los de un recorrido, sumados los de todos sus intervalos con listas, no pasan de `max_lookup_points` (un intervalo sin listas no cuenta, aunque se lea en un punto: no es una búsqueda por listas; usuario, el 2026-12-07, a que el plan de la explicación quepa también con `max_lookup_points` en 0: «vamos con la recomendación»); pasarlo falla con límite superado, nombrando `max_lookup_points`, sin reservar memoria en proporción a los puntos antes de comprobarlo. El número de **intervalos** de un plan, las entradas de todas sus `ranges`, es un presupuesto de documento, `ranges` (10.000 por defecto, 1.000.000 de máximo duro; se configura al abrir el almacén y al preparar, como `nodes`), que se comprueba en la fase de estructura con el código `too_many_ranges`. Una consulta nunca falla por intervalos ni por puntos de su camino: el planificador no elige un camino con más puntos que `max_lookup_points` (busca por menos columnas y filtra el resto), así que el plan de su explicación cabe en sus presupuestos. Un `aggregate` cuyos agregados son todos `count` sin columna, directamente sobre un `table_scan` con un solo intervalo sin miembros, cuenta las filas sin leerlas, como el atajo de una consulta (CU16): no examina ninguna fila. Usuario: «El ejecutor lo reconoce (Recomendado)». Un `key_lookup` que no encuentra la fila de una clave que le dio su entrada falla con dañado: en una instantánea, la entrada de un índice siempre tiene su fila. Los errores de la ejecución de un plan llevan la ruta, en el documento enviado, del operador cuyo trabajo falló, con las reglas de CU19: el recorrido o la búsqueda para las filas examinadas, un daño o un fallo de entrada y salida; el `sort`, `top_k`, `key_union` o `key_intersect` para su memoria y su desbordamiento; el recorrido para sus puntos; el `top_k` o el `limit` para un `k`, `count` u `offset` nulo; la expresión `in` para su lista y la entrada de `aggregates` para un desbordamiento, como en CU19. Un `k` o un `offset` grandes no reservan memoria en proporción a su valor. Los de una sentencia de consulta siguen llevando la ruta de su nodo de consulta (CU19), también al explicarla. |
| PE9 | **Explicación** (CS3, CS6): la explicación de una sentencia, de consulta o de plan, se pide de tres maneras: **sin valores** (el plan que Krummi elegiría sin conocer los valores), **con valores** (el que elegiría con esos valores) y **con valores y ejecución** (además lo ejecuta, dentro de los límites de la ejecución, lee todas sus filas y las descarta). Devuelve un documento `explain/1`: `{"krummi", "plan", "query", "args", "diagnostics"}`, con el plan en un documento `plan/1` completo, la consulta normalizada con su `bind` (CU5, CU7), la misma que devuelve validar sin ejecutar, que falta si la sentencia es de un plan, los valores con que se explicó, como `args` de un documento de ejecución (CU4), que faltan si se explicó sin valores, y los diagnósticos de PE11. Así una explicación es reproducible: su plan con sus `args` es una ejecución. Usuario: «explain/1 guarda los valores (Recomendado)». Explicar una sentencia de plan devuelve ese mismo plan en la forma de Krummi. Antes de explicar, la llamada comprueba lo de CU14 que no depende de ejecutar: sin valores, la sentencia y el catálogo (con la tabla de invalidación); con valores, además los valores y los presupuestos de las listas de `in` y de los puntos; un fallo hace fallar la llamada sin documento. Krummi escribe el plan aunque pase los presupuestos de documento del almacén, y prepararlo puede pedir entonces subirlos; en un plan, `nodes` cuenta los operadores y las expresiones, y `depth` su anidación, como en una consulta, y las entradas de `ranges` cuentan en su propio presupuesto. El plan de una explicación pasa la validación sin cambios, con presupuestos de documento suficientes, en la transacción en que se escribió y en toda transacción que vea sus identidades, y con los valores con que se explicó devuelve un resultado admisible para la sentencia (CS6); el de una explicación sin valores, con cualquier valor que no falle por PE8. Una nueva planificación (CS5) se ve en que la explicación siguiente da el plan nuevo. Una explicación no se puede preparar (CS3). |
| PE10 | **Espera al explicar** (CU21): explicar sin ejecución una consulta, o un plan por sus estimaciones, espera a un muestreo sin límite, como preparar una consulta (ST3); con ejecución, la espera cuenta en el tiempo de la ejecución y la cancela su testigo, como al ejecutar (CU14), y la espera vencida o cancelada hace fallar la llamada sin documento. Los fallos de la ejecución ya empezada (un presupuesto, el tiempo, una cancelación, un daño, un fallo de entrada y salida) no hacen fallar la llamada: van en el documento (PE11), con lo medido hasta el fallo. Usuario: «Documento con el error (Recomendado)». Dentro de una escritura, un fallo de la ejecución sigue CU18. |
| PE11 | **Diagnósticos**: `diagnostics` es `{"search_truncated", "nodes", "execution"}`. `search_truncated` dice si la planificación agotó su presupuesto y se quedó con el mejor plan encontrado (CS8); es falso en una sentencia de plan. `nodes` tiene una entrada por operador, en preorden (la raíz, después cada entrada en su orden): `{"node", "est_rows", "confidence", "cost"}` y, con ejecución, además `{"rows", "completed", "time_us", "memory_bytes", "spill_bytes"}`. `node` es el JSON Pointer del operador en el `plan` de esa explicación (`"/plan/root/input"`); `est_rows` y `cost` son números con la forma de `f64` de CU6; `cost` es el coste estimado del operador con sus entradas, en las unidades del modelo de coste; `rows`, las filas que dio; `completed`, PE13; `time_us`, el tiempo de reloj del operador con sus entradas; `memory_bytes`, el máximo de memoria de sus propias estructuras; `spill_bytes`, lo que desbordó a disco. Un operador que no llegó a empezar tiene `rows`, `time_us`, `memory_bytes` y `spill_bytes` a cero y `completed` falso. `execution` está solo con ejecución: `{"outcome", "error", "rows", "rows_examined", "pages", "cpu_us", "duration_us", "memory_bytes", "spill_bytes"}`, con `outcome` `"finished"` o `"failed"`, `error` el objeto de error de CU19 solo si falló, `rows` las filas que dio antes de terminar o fallar, `pages` las páginas lógicas que leyó (en caché o del disco), `cpu_us` el tiempo de CPU que gastó, `duration_us` el tiempo de CU16 y `memory_bytes` el máximo de la ejecución. Los recuentos, tiempos y bytes son `u64` en su forma de texto (CU6). |
| PE12 | **Confianza** de una estimación: `"exact"` (exacta por construcción: el número de filas de la tabla, una tabla vacía, un intervalo vacío, la única fila de un `aggregate`), `"estimated"` (de las estadísticas de 7.3 con los valores, también para una lista de `in`; y, con valores o sin ellos, `is_null` por la fracción de nulos y una igualdad sobre toda la clave primaria o un índice único de una columna, que ST2 estima en una fila como mucho), `"average"` (sin valores, de la frecuencia media de la columna o del prefijo en sus estadísticas) y `"upper_bound"` (Krummi no estimó su selectividad y cuenta las filas de su entrada, o la tabla entera). La de un operador es la más débil, en ese orden, entre la suya y las de sus entradas. Sin valores, una igualdad que no es exacta se estima con la frecuencia media, y un intervalo o una lista de `in`, como cota superior. Nunca hay una fracción supuesta (ST2). |
| PE13 | **Completado** (M1): un operador está completado cuando dio todas las filas que le tocaba dar: su entrada se acabó, o, en `limit` y `top_k`, dio sus `count` o `k` filas. No lo está cuando la ejecución dejó de pedirle filas antes: un `limit` por encima ya servido, un cursor soltado a medias, un fallo o una cancelación. Así, en una ejecución que terminó bien, solo tienen `completed` falso los operadores de los que otro dejó de pedir filas o que no se leyeron: bajo un `limit` o un `top_k` con `k` de 0, una entrada de `key_intersect` que ya no hacía falta, o el `table_scan` del atajo de `count(*)`; un operador que no se leyó tiene `rows` a cero. |
| PE14 | **Explicación en texto**: una función convierte un documento `explain/1`, de los que acepta reescribir (PE22), en texto para personas; con otro tipo de documento falla con `unsupported_version`: una cabecera y después una línea por operador, en preorden y sangrada por su profundidad. Cada línea tiene el operador (`op`), sus argumentos (tabla o índice, intervalos, sentido, claves, `k`, columnas), con los valores de `args` cuando se explicó con valores y, cuando no, el nombre de cada parámetro que lo tiene y `$i` (su número) el de los demás, `est` con su confianza y, con ejecución, las filas reales con `*` cuando no se completó, el tiempo, y la memoria y el desbordamiento cuando no son cero. La cabecera dice si es de una consulta o de un plan y su tabla, `search truncated` si la planificación se quedó sin presupuesto y, con ejecución, el resultado y los totales de `execution`. Krummi no lee este texto, y lo demás de su forma no es un contrato. |
| PE15 | **Ejecución acotada** (C6 del documento 10, CS12): ejecuta un documento de ejecución, en cualquier transacción como ejecutar, con un máximo de N filas, de 0 a 10.000, y devuelve un documento `result/1`: `{"krummi", "columns", "rows", "truncated"}`; `columns` describe las columnas del resultado como el cursor (`{"name", "type", "nullable"}`, con el descriptor de columna de `store/1`, CU20); `rows` es la lista de filas, cada una la lista de sus valores en el orden de `columns` y en la forma que escribe Krummi (CU6, y PE17 para vector y JSON), en el orden en que las da el cursor; `truncated` es verdadero si el resultado de la sentencia, con su propio `limit`, tenía más de N filas. Un N fuera de 0 a 10.000 falla con opciones no válidas, con las demás opciones de la ejecución (CU14). Para saber si hay más, lee una fila más que N (con N de 0, una); un error de la ejecución, también al leer esa fila, hace fallar la llamada, sin las filas ya leídas. Las filas del documento no cuentan en la memoria de la ejecución. Para una aplicación de Rust no añade nada al cursor: es la salida canónica para agentes y herramientas (módulos 12 y 18). Usuario: «Mantenerla, hasta 10.000 (Recomendado)». |
| PE16 | **Comparación** (C7 del documento 10, CS12): compara, en la instantánea de una transacción, una sentencia candidata (un documento de ejecución de consulta o de plan) con una consulta de referencia (un documento de ejecución de consulta), cada una con sus valores y sus límites, y devuelve un documento `comparison/1`: `{"krummi", "verdict", "difference", "candidate", "reference"}`. `candidate` y `reference` dicen el trabajo de C y de Q, para que se vea también si la candidata trabaja menos: `{"rows_examined", "pages", "duration_us"}`, como en `execution` de PE11, de una sola ejecución cada una, y de una candidata que falla, hasta el fallo; repetir y cronometrar es de la herramienta del módulo 12. Usuario, a dar ese trabajo: «Sí, agrégalo así». Krummi ejecuta tres veces: la consulta de referencia con el plan de referencia (un `table_scan` entero, `filter`, `sort` sin límite y `project` o `aggregate`), que da R; la consulta de referencia con el plan que elige Krummi, que da Q; y la candidata, que da C. `verdict` es `"engine_defect"` si Q no es admisible (CS7) frente a R; si no, `"not_admissible"` si C no lo es, y `"admissible"` si lo es. `difference` falta si es admisible; si no, nombra la primera diferencia de Q (en un defecto) o de C, en este orden: `{"kind": "columns"}` (otros nombres, tipos o nulos), `{"kind": "count", "expected", "found"}` (otro número de filas, en `u64` de texto), y después, de un mismo recorrido, `{"kind": "order", "position"}` o `{"kind": "row", "row"}`. El recorrido reparte las filas de R en grupos con las mismas claves de orden (todas en un grupo si la sentencia no ordena) y va por las posiciones del resultado desde 0: cada posición toma, de las filas que quedan sin tomar en el grupo de la fila de la ventana de R en esa misma posición, una igual a la suya, así que cada fila de R se toma una sola vez (CS7). La primera posición que no puede da `order`, con la posición en `u64` de texto, si su fila sigue entre las filas de R sin tomar, en otro grupo; y si no, `row`, con la fila: R no la tiene, o la tiene menos veces. Las filas se comparan por sus valores con su tipo (CS7): dos valores son iguales si tienen la misma forma escrita y son los dos, o ninguno, nulos de la columna, así que un nulo de la columna no es igual al JSON `null` guardado aunque se escriban igual (PE17); salvo `min` y `max` de texto `ci` o `ci_ai`, por su forma plegada (CU12); las claves de orden, como las compara `sort` (CU8, CU10), con la intercalación de su columna, también las que no se proyectan (CU9): R las tiene y C no tiene que darlas. R y Q corren con los límites del documento de la referencia, cada una con los suyos, y C con los del suyo. Los tres resultados cuentan juntos en el presupuesto de memoria de la referencia, aparte de la memoria de cada ejecución y sin desbordar; pasarlo falla con límite superado, sin ruta. Un fallo de la candidata, al prepararla o al ejecutarla, da `"not_admissible"` con `{"kind": "error", "error"}`, con el objeto de error de CU19 y su ruta precedida de `/candidate`, antes que las demás diferencias, y `candidate` con lo medido hasta el fallo (ceros si no llegó a ejecutarse); salvo los fallos del almacén (dañado, entrada y salida, disco lleno, memoria agotada) y la cancelación, que hacen fallar la llamada; un fallo de la referencia, al dar R o Q, hace fallar la llamada, con la ruta precedida de `/reference`, y una referencia que es un plan falla con `unsupported_version` en `/reference/statement/krummi`. Usuario: «Veredicto no admisible (Recomendado)». |
| PE17 | **Formas de salida de vector y JSON** en `result/1` y `comparison/1`, solo escritas: un vector es la lista de sus elementos en orden (`f32` con la forma de `f32` de CU6; `f16`, el número más corto que vuelve al mismo `f16`; `i8` como entero; `bit` como 0 o 1); un JSON, el documento incrustado como valor JSON, sin escapes, copiado byte a byte tal como está guardado (`{"tags":["a","b"],"vip":true}`); un nulo de la columna y el JSON `null` guardado se escriben los dos `null`, y no se distinguen en la salida. Usuario: «La que no escapa nada, es más simple y más legible». Los parámetros de esos tipos siguen fuera (17.3, 17.4). |
| PE18 | **Contadores de uso** (M4): cada tabla cuenta sus filas insertadas, actualizadas, borradas y cargadas en masa, por lo que pasó a cada fila (vaciar la tabla cuenta sus filas como borradas); y su clave primaria y cada índice de 7.2, sus búsquedas, sus recorridos, las entradas leídas y las entradas escritas (solo las que cambian). Cada lectura de un árbol es una **búsqueda** si empieza en una clave (la lectura de una clave, cada intervalo con cota o igualdad en su sentido, cada fila de un `key_lookup`) o un **recorrido** si empieza en un extremo del árbol; una lectura hacia delante empieza en una clave si su intervalo tiene igualdad o cota inferior, y una hacia atrás, si tiene igualdad o cota superior; un `key_lookup` cuenta, por fila, una búsqueda y una entrada leída de la clave primaria; las entradas leídas son las que la lectura decodifica. Una entrada insertada o borrada cuenta una escrita, y una que cambia de clave, dos; vaciar la tabla cuenta como borradas sus filas y como escritas las entradas de sus índices. Cuentan las lecturas y escrituras de la aplicación, por la API de las tablas y por las consultas; no cuentan las de Krummi (el muestreo y las estimaciones de 7.3, crear un índice, comprobar el almacén, el atajo de `count(*)`). Las lecturas cuentan al hacerse, también las de un cursor abierto y las de transacciones que después abortan; las escrituras, al confirmarse su transacción. Los índices vectoriales no cuentan. Los contadores siguen a una tabla o un índice renombrados, y valen igual en modo temporal. |
| PE19 | **Lectura de los contadores**: viven en memoria, empiezan en cero al abrir el almacén, no se guardan y no se ponen a cero; la aplicación resta dos lecturas. Una función del almacén devuelve una copia de todos, con las tablas y los índices en el orden de los bytes de sus nombres: por tabla, con su nombre y su identidad, sus contadores de filas, los de su clave primaria y los de cada índice con su nombre y su identidad. Una tabla o un índice borrado desaparece con sus contadores. Cada contador incluye toda lectura hecha y toda escritura confirmada antes de la lectura de los contadores; las que ocurren a la vez pueden estar o no. Un contador que llega al máximo de `u64` se queda en él. Usuario: «En memoria, sin reinicio (Recomendado)». |
| PE20 | **Receptor de ejecuciones** (M6): la aplicación da un receptor al abrir el almacén, uno por almacén y para toda la apertura; sin él no se construye ningún registro (CS13). Krummi lo llama una vez por cada ejecución que pasó las comprobaciones de CU14, cuando termina (el cursor devuelve su final, falla, se cancela o se suelta), en el hilo que la termina, y puede llamarlo desde varios hilos a la vez; también por las ejecuciones de la explicación con ejecución, la ejecución acotada y la comparación (una por cada una de sus tres ejecuciones). El receptor no devuelve nada; lo que tarde lo tarda la ejecución; desde él se pueden leer los contadores. Un pánico del receptor no cambia el resultado de la ejecución ni sale por ella: se pierde ese registro. Usuario: «Por almacén, en el hilo (Recomendado)». |
| PE21 | **Registro de una ejecución**: la sentencia (de la que se puede pedir su documento), el plan que ejecutó (en `plan/1`, a petición), si se planificó en esta ejecución, el origen (`execute`, `explain`, `bounded`, `compare`) y, en una comparación, su papel (`r`, `q` o `c`, que se ejecutan en ese orden), la identidad de la transacción y el número de orden de la ejecución dentro de ella (desde 1, contando las ejecuciones que pasaron CU14 en ella), los valores de los parámetros, el resultado (`finished`, también una ejecución acotada que paró en su máximo; `failed` con su error; `cancelled`; `dropped`), el instante de reloj de su inicio, la duración de CU16, el tiempo de CPU, las páginas lógicas, las filas devueltas y examinadas, el máximo de memoria, lo desbordado y, por operador, su JSON Pointer en el plan (`/root/...`), las filas estimadas y reales y la marca de completado. La **identidad de una transacción** es un número de 64 bits único entre las transacciones de una apertura del almacén, sin orden prometido; la transacción la da también a la aplicación. |
| PE22 | **Documentos y versiones** (CS3): `plan/1` y `explain/1` son la versión 1.0 de sus tipos. `execution/1.1` añade que `statement` sea un documento de plan; un documento que dice `"execution/1"` con un plan falla con `unsupported_version` en `/statement/krummi`. `result/1` y `comparison/1` son dos tipos nuevos que solo escribe Krummi, como `store/1`; leerlos falla con `unsupported_version`. Krummi escribe cada documento con la menor versión de su tipo que tiene todas las construcciones que usa, así que los documentos de 17.1 conservan sus bytes. Reescribir (CU20) acepta también planes y explicaciones, y comprueba en una explicación su forma (los miembros de ejecución de cada entrada de `nodes` están solo si está `execution`) y que `nodes` tiene una entrada por operador de su plan, en preorden y con su puntero (`invalid_diagnostics`); la forma en texto acepta las explicaciones que acepta reescribir. Validar sin ejecutar acepta una consulta o un plan, y devuelve el plan en la forma de Krummi, sin normalizarlo, o el error; con otro tipo falla con `unsupported_version`. El JSON Schema de cada tipo es el de su versión vigente y valida también sus versiones anteriores (CU20). Krummi escribe los miembros en el orden de PE2–PE21 (en cada operador, `op`, sus miembros en el orden de PE3 e `input` o `inputs` al final), sin espacios. |
| PE23 | **Pruebas**: AC-CS3 extiende a los planes su prueba de propiedades con 100.000 planes mutados (CU23); ganchos de pruebas: el que cuenta los registros construidos (AC-CS16), el que quita una fila de la tabla dejando su entrada de índice (AC-PE6), el que altera Q (AC-PE13, AC-CS14) y el que pone un contador cerca del máximo (AC-PE14); AC-PE10 detiene el muestreo con el gancho de 7.3 (AC-N8). |
| PE24 | **Diferencias con el diseño**: frente al documento 8, un plan nombra tablas, índices y columnas por su nombre y los comprueba en `refs` (como el 11); los intervalos pueden solaparse y venir desordenados (PE6), en lugar de exigirlos ordenados y disjuntos; una búsqueda por puntos es un intervalo con `eq`, no un intervalo de un punto, y su número lo limita `max_lookup_points`, mientras que `ranges` cuenta las entradas que escribe el plan (PE8); `project` tiene `columns` y no expresiones hasta 17.5; `top_k` no tiene techo de `k` (el README lo ponía en 10.000) y desborda a disco; no hay rechazo por coste estimado; la explicación no tiene lotes (CF8); y ninguna ejecución vuelve a comprobar un orden, porque ningún operador de 17.2 lo exige. Frente al documento 11, `refs` es una lista de tablas con sus columnas e índices, y hay dos tipos de documento más, `result/1` y `comparison/1` (cambia CS3). Frente al documento 10, la comparación no repite ni cronometra ejecuciones ni pone sus explicaciones lado a lado: eso es de la herramienta del módulo 12. |
| PE25 | **Rendimiento**: el cambio no empeora más de un 5 % ninguna de las cargas W23 a W35 frente a `main`: con 20 rondas alternadas en Linux, la razón rama ÷ base en operaciones por segundo es al menos 0,95 en cada una, sin receptor. W33 a W35 miden el nuevo ejecutor de las sentencias de consulta; W23 a W32, el coste de los contadores de uso (PE18). Es un criterio que impide cerrar 17.2, a diferencia de K13, que sigue valiendo para los umbrales frente a Voron y de 0,80. Usuario: «Deberíamos permitir algo de empeoramiento» y «5 % en todas». |
| PE26 | **Nombre del presupuesto de los puntos**: el presupuesto que limita los elementos de una lista de `in` (CU16) y los puntos de un recorrido de un plan (PE8) se llama `max_lookup_points`, y no `in_list`, en todos los sitios donde se nombra: las opciones al abrir, los `limits` de un documento de ejecución y de una llamada, su JSON Schema y el valor `found` de un límite superado. Su valor por defecto (10.000) y su máximo (1.000.000) no cambian. El cambio es limpio: `in_list` deja de aceptarse y falla como cualquier otro nombre desconocido (en un documento, como miembro desconocido de `limits`), sin versión nueva de los documentos, porque no hay ninguna versión publicada. Usuario, el 2026-12-07: «vaya nombre más malo in_list suena a condición IN», luego «max_lookup_points» y «Cambio limpio». |
| PE27 | **Techo de anidación de una explicación** (CS4): Krummi no escribe una explicación que no podría volver a leer. Si el documento `explain/1` de una sentencia, de consulta o de plan, pasaría el techo de anidación JSON (128 niveles, contado el valor más interno), por ejemplo porque el plan llega al techo y la explicación lo mete en `plan`, explicar falla con `too_deep`, de cualquiera de las tres maneras, sin ejecutar nada, y `path` es el del primer valor de la explicación que pasaría el techo. Así toda explicación que Krummi escribe queda dentro del techo, que ningún presupuesto puede subir; como su plan (PE9), puede pasar los presupuestos de documento por defecto con que la leen reescribir y pasarla a texto. Codex, R1 del 2026-12-07; usuario, el 2026-12-07: «Explicar falla». |

### Códigos de los planes

Las fases son las de PE7. La ruta apunta al valor que falla, salvo donde se dice otra cosa; todos llevan `expected` y
`found`.

| Código | Fase | Situación | Ruta | `expected` / `found` |
|---|---|---|---|---|
| `invalid_refs` | Estructura | Un `refs` con una identidad o una marca que no están en la forma de CU5, con un `schema_version` que no es un entero no negativo, con más o menos de una tabla, o que no tiene exactamente las columnas y los índices de PE2; un `table`, `index` o nombre de `cols` de un recorrido o una búsqueda que no está en `refs` | El valor, `refs` o el nombre | Lo que pide PE2 / el valor o el nombre |
| `too_many_ranges` | Estructura | Más entradas en las `ranges` del plan que el presupuesto `ranges` | `""` (el documento) | El presupuesto / el número de entradas |
| `invalid_range` | Enlace | Un intervalo con más elementos en `eq` que columnas tiene su clave, o con cotas cuando `eq` ya cubre toda la clave | El intervalo | El número de columnas de la clave, y sin cotas si `eq` las cubre todas / el número de elementos de `eq`, o la cota |
| `unavailable_column` | Invariantes | Un operador usa una columna que su entrada no da, o `cols` nombra una que el recorrido no puede dar (PE5) | El nombre | Las columnas que da la entrada / el nombre |
| `missing_key` | Invariantes | La entrada de un `key_lookup` o `top_k`, o de un `key_union` o `key_intersect`, no da toda la clave primaria de la tabla (PE5) | La entrada | La columna de la clave que falta / el `op` de la entrada |
| `invalid_diagnostics` | Estructura | Al reescribir una explicación, un `node` que no apunta a un operador de su plan, o sin una entrada por operador | El `node` o `nodes` | El puntero del operador en esa posición, o el número de operadores / el puntero o el número de entradas |

De los códigos de 17.1, valen para los planes, con su significado y su ruta: `malformed_json`, `too_large`, `too_deep`,
`duplicate_member`, `unsupported_version`, `removed_construct`, `unknown_member`, `missing_member`, `unknown_op`,
`wrong_kind`, `invalid_option` (también un `dir` o un `is_null` distinto de `true`), `invalid_type`, `invalid_arity`
(también `ranges`, `eq`, `lower`, `upper` o `cols` de `key_lookup` vacíos, e `inputs` con menos de dos),
`too_many_nodes`, `too_many_params`, `invalid_param_ref`, `unused_param`, `duplicate_name` (también en `cols`),
`invalid_args` (en una ejecución), `invalid_name` y `type_mismatch` (también un parámetro de un intervalo que no casa
con su columna). No valen `invalid_chain`, `invalid_bind` ni `unknown_column`: en un plan, un nombre de `cols` que no
está en `refs` es `invalid_refs`, y uno que la entrada de su operador no da, `unavailable_column`.

*Anotación del 2026-12-08 desde las condiciones sobre texto y JSON de las consultas
([queries-text-json.prd.md](queries-text-json.prd.md), 17.3): PE2, PE3, PE4, PE5, PE6, PE8, PE12, PE14, PE16, PE17 (los
parámetros `json` ya no siguen fuera), PE18, PE22 y la tabla de códigos: los intervalos `prefix` y `like_prefix`,
`index_scan` sobre un índice multientrada, `key_union` de una entrada, las columnas de `top_k` con extracciones, los
contadores, las estimaciones y las versiones (TJ14, TJ15, TJ18, TJ19, TJ23).*

*Anotación del 2026-12-10 desde los vectores en las consultas
([queries-vectors.prd.md](queries-vectors.prd.md), 17.4): PE2, PE3, PE4, PE5, PE7 y PE8: el operador `nearest`
(`col`, `distance`, `k`, `index`, `input`) da su columna `col` y después la clave primaria, considera cada clave
primaria una sola vez y, con `index`, busca como VQ6; `filter`, `project`, `sort`, `top_k` y `aggregate` admiten el
operando de distancia, y un `top_k` con una clave de distancia da la columna vector de la que sale; un índice vectorial
que usa el plan va en `indexes` de `refs`; `index_scan` sobre un índice vectorial sigue fallando como un índice que no
existe; la admisión comprueba el `k` de `nearest` (VQ8, VQ13). PE11, PE12 y PE14: la entrada de `nodes` de cada
`nearest` termina con `path` (`"approximate"` o `"exact"`), después de `spill_bytes`; una condición sobre una distancia
y `nearest` estiman con `"upper_bound"`; la explicación en texto escribe `nearest` con su columna, su métrica, `k`, el
índice si lo hay y, con ejecución, su camino (VQ10). PE13: `nearest` está completado cuando dio sus `k` filas o todas
las que pasaban (VQ8). PE15: `result/1.1` lleva `exact` después de `truncated` cuando la sentencia tiene un `nearest`
(VQ11). PE16: cuando la referencia tiene un `nearest` con permiso, Q y C se juzgan con el resultado exigido de VQ6 por
los valores visibles (VQ15). PE17: `result/1.1` y `comparison/1.1` escriben un vector `i8` con su escala, en la forma
`{"scale": x, "elements": [...]}`, y los parámetros vector ya no siguen fuera (VQ2, VQ14). PE18: los contadores de uso
cuentan también las lecturas del camino aproximado en la clave primaria y en los índices de 7.2, y no las del índice
vectorial (VQ17). PE22: las versiones de VQ14.*

### Estado de partida

Verificado el 2026-12-06 en el código y en los documentos de diseño:

| Aspecto | Situación |
|---|---|
| Documentos | Existen `query/1`, `execution/1` y `store/1`. Un `plan/1` o `explain/1` falla con `unsupported_version` («a plan document is not accepted here»). Reescribir acepta consultas y ejecuciones; validar sin ejecutar acepta una consulta y devuelve su forma normalizada con `bind`; hay JSON Schema de `query/1`, `execution/1` y `store/1`, que solo se escribe. |
| Plan interno | No es un árbol de operadores: un camino de acceso (recorrido entero, clave primaria o un índice, solo sus entradas o con la fila, unión de varios caminos, intersección de dos) y etapas fijas del cursor (filtro, ordenación completa o de los primeros, agregado, salto y límite, proyección). El atajo de `count(*)` por el número de filas existe. |
| Planificación | Se planifica en cada ejecución; preparar enlaza y enumera los candidatos. Hay caché de planes por forma y marcas de estado. Pasado el presupuesto de planificación se saltan candidatos, pero nada lo registra. Las filas estimadas solo existen dentro del planificador; no hay confianza. La lista de candidatos con su coste existe solo como gancho de pruebas. |
| Métricas | Por ejecución, solo las filas examinadas y la memoria, para sus presupuestos. No hay métricas por operador, páginas lógicas, tiempo de CPU ni bytes desbordados medidos. |
| Contadores y receptor | No existen. Cada tabla tiene su contador de modificaciones de ST4, que no es de uso. Las transacciones no tienen una identidad pública. |
| Ejecución acotada y comparación | No existen. La prueba diferencial de AC-CS1 compara con un plan de referencia dentro de las pruebas. |
| Banco | 35 cargas, W1 a W35; W33 a W35 miden el sobrecoste de las consultas frente a sus operaciones directas. |

## Actores

- **Desarrollador integrador**: pide la explicación de una sentencia, la lee en texto o como documento, guarda su plan,
  lo cambia y lo prepara; da un receptor al abrir el almacén y lee los contadores.
- **Agente o herramienta**: escribe o corrige planes con su JSON Schema y los errores, ejecuta sentencias acotadas y
  compara candidatas con una consulta de referencia (CS12).
- **Mantenedor**: ejecuta las pruebas de PE23 y las mediciones de AC-PE16.

## Flujo

1. La aplicación prepara una consulta y pide su explicación, sin valores, con valores o con ejecución (PE9–PE13).
2. Lee el documento o su forma en texto (PE14) y, si quiere fijar el plan, guarda el plan de la explicación, lo cambia
   si quiere y lo prepara como sentencia (PE2–PE8).
3. Ejecuta la sentencia del plan como cualquier otra; si el catálogo cambió, falla con esquema distinto o se ejecuta
   como dice la [tabla de invalidación](queries.prd.md#invalidación-de-las-sentencias).
4. Un agente ejecuta una sentencia acotada y la compara con la consulta de referencia (PE15–PE17).
5. La aplicación lee los contadores de uso y recibe el registro de cada ejecución en su receptor (PE18–PE21).

## Validaciones y mensajes

Valen las de los ascendientes y las de 17.1. Este PRD fija estas, solo de la biblioteca:

| Situación | Clase de error |
|---|---|
| Un plan que no cumple PE2–PE7, un documento de explicación, resultado o comparación al preparar, o uno de esos dos últimos al leer | Documento no válido, con su código |
| Un plan cuyas identidades, marca de estado de esquema o versión de esquema no coinciden con el catálogo, también con su tabla o un índice borrados | Esquema distinto (PE7) |
| Un plan con más intervalos que `ranges` | Documento no válido, `too_many_ranges` (PE8) |
| Un recorrido de un plan con más puntos que `max_lookup_points`, al ejecutar o al explicar con valores | Límite superado (PE8) |
| Un `k` o un `offset` de `top_k` nulo | Valor no válido (PE8) |
| Un `key_lookup` que no encuentra la fila de una clave | Dañado (PE8) |
| Un presupuesto de intervalos por encima de su máximo duro, o un máximo de filas de la ejecución acotada fuera de 0 a 10.000 | Opciones no válidas |
| Una comparación cuyos resultados pasan el presupuesto de memoria de la referencia | Límite superado (PE16) |
| Explicar una sentencia cuya explicación pasaría el techo de anidación JSON | Documento no válido, `too_deep` (PE27) |
| Explicar con ejecución cuando la ejecución ya empezada falla | Ningún error: el fallo va en el documento (PE10) |

## Salida

El módulo no escribe nada en pantalla. Una consulta de los 20 clientes más recientes de España desde una fecha, con su
nombre, sobre un índice `ix_country` de `country` que incluye `created`, explicada con valores y ejecución, en la forma
de Krummi con espacios añadidos para leerla (identidades abreviadas con `…`):

```json
{ "krummi": "explain/1",
  "plan": { "krummi": "plan/1",
    "refs": [ { "table": "customers", "id": "9f3a0c7e5b1d2468", "schema_state": "5e0b…", "schema_version": 3,
                "columns": { "country": "03c1…", "created": "77a0…", "id": "1b2c…", "name": "c4d5…" },
                "indexes": { "ix_country": "e6f7…" } } ],
    "params": [ { "type": "string", "name": "country" }, { "type": "timestamp", "name": "since" },
                { "type": "u64", "name": "n" } ],
    "root": { "op": "key_lookup", "table": "customers", "cols": [ "id", "name", "created" ],
      "input": { "op": "top_k", "keys": [ { "col": "created", "desc": true, "nulls": "first" } ], "k": { "param": 2 },
        "input": { "op": "filter", "predicate": { "op": "ge", "col": "created", "value": { "param": 1 } },
          "input": { "op": "index_scan", "index": "ix_country", "ranges": [ { "eq": [ { "param": 0 } ] } ],
                     "dir": "forward", "cols": [ "created", "id" ] } } } } },
  "query": { "krummi": "query/1", "table": "customers", "bind": { "...": "CU5" }, "...": "la consulta normalizada" },
  "args": [ "ES", "2026-01-01T00:00:00.000000Z", "20" ],
  "diagnostics": { "search_truncated": false,
    "nodes": [
      { "node": "/plan/root", "est_rows": 20, "confidence": "upper_bound", "cost": 61.4,
        "rows": "20", "completed": true, "time_us": "412", "memory_bytes": "0", "spill_bytes": "0" },
      { "node": "/plan/root/input", "est_rows": 20, "confidence": "upper_bound", "cost": 21.4,
        "rows": "20", "completed": true, "time_us": "230", "memory_bytes": "1946", "spill_bytes": "0" },
      { "node": "/plan/root/input/input", "est_rows": 840, "confidence": "upper_bound", "cost": 21.4,
        "rows": "655", "completed": true, "time_us": "180", "memory_bytes": "0", "spill_bytes": "0" },
      { "node": "/plan/root/input/input/input", "est_rows": 840, "confidence": "estimated", "cost": 18.8,
        "rows": "912", "completed": true, "time_us": "120", "memory_bytes": "0", "spill_bytes": "0" } ],
    "execution": { "outcome": "finished", "rows": "20", "rows_examined": "932", "pages": "17", "cpu_us": "395",
                   "duration_us": "418", "memory_bytes": "1946", "spill_bytes": "0" } } }
```

Su forma en texto (la disposición, las unidades y el formato de los números son de la implementación):

```text
explain query customers, with values, executed: finished, 20 rows, 932 examined, 17 pages, cpu 0.40 ms, 0.42 ms, mem 1.9 KiB
key_lookup customers (id, name, created)           est 20 upper_bound    act 20    0.41 ms
└─ top_k k=20 by created desc nulls first           est 20 upper_bound    act 20    0.23 ms  mem 1.9 KiB
   └─ filter created >= 2026-01-01T00:00:00.000000Z  est 840 upper_bound  act 655   0.18 ms
      └─ index_scan ix_country [country = "ES"] forward (created, id)  est 840 estimated  act 912  0.12 ms
```

Ejecutada acotada a 2 filas:

```json
{ "krummi": "result/1",
  "columns": [ { "name": "id", "type": { "type": "u64" }, "nullable": false },
               { "name": "name", "type": { "type": "string", "collation": "ci" }, "nullable": false },
               { "name": "created", "type": { "type": "timestamp" }, "nullable": true } ],
  "rows": [ [ "4117", "Lucía", "2026-12-05T18:02:11.000000Z" ], [ "3990", "Pablo", "2026-12-05T09:40:00.500000Z" ] ],
  "truncated": true }
```

Una comparación de una candidata que ordena por `created` ascendente: su primera fila es el cliente de España más
antiguo desde la fecha, que R tiene pero con otra clave de orden que la fila de la posición 0 de su ventana, así que
da `order` en la posición 0 (una candidata que olvidara el filtro del país daría un cliente de Francia que R no tiene,
y `row` con esa fila):

```json
{ "krummi": "comparison/1", "verdict": "not_admissible",
  "difference": { "kind": "order", "position": "0" },
  "candidate": { "rows_examined": "932", "pages": "17", "duration_us": "431" },
  "reference": { "rows_examined": "932", "pages": "17", "duration_us": "418" } }
```

Los documentos de 17.1 conservan su forma y sus bytes (PE22).

## Reutilización

- Las lecturas de las tablas y los índices de 7.1 y 7.2, como recorridos y búsquedas de los planes.
- La validación por fases, los códigos, las clases de error y el objeto de error de 17.1 (CU19).
- La normalización, `bind`, reescribir, validar sin ejecutar y los JSON Schema de 17.1 (CU5, CU7, CU20).
- La estimación y el muestreo de 7.3 (ST2, ST3) y su gancho de pruebas (AC-N8).
- La ordenación con desbordamiento, los presupuestos y la cancelación de 17.1 (CU16, CU17).
- El cursor de una fila (CF1–CF9) para las sentencias de plan.
- La comparación con un plan de referencia de la prueba diferencial de AC-CS1, como base de PE16.
- Las cargas W23 a W35 del banco y la comparación con SQLite de 17.1 (CU22).

## Fuera de alcance

- Lo de los PRD hijos siguientes (17.3 a 17.13): sus operadores, sus planes y su explicación; `refs` con varias tablas
  (17.9); los agregados, el muestreo de ejecuciones, la detección de regresiones y el plan forzado del perfil (17.13).
- Una API fluida para planes; preparar o validar una explicación (CS3); leer `result/1`, `comparison/1` o `store/1`
  como entrada; leer la explicación en texto.
- Rechazar un plan por su coste estimado (`max_estimated_cost` del documento 8).
- Las alternativas que consideró el planificador en la explicación: siguen siendo un gancho de pruebas.
- Explicar una ejecución que está en curso o un cursor ya abierto.
- Los contadores de los índices vectoriales; guardar los contadores o ponerlos a cero.
- Un receptor por sentencia o por ejecución, más de un receptor por almacén, o cambiarlo o quitarlo sin cerrar el
  almacén.
- Comparar resultados que no caben en el presupuesto de memoria (desbordando); repetir o cronometrar las ejecuciones de
  una comparación y poner sus explicaciones lado a lado (C7 del documento 10); los contadores de verificación (C8).
- La línea de órdenes, la skill y el servidor MCP (módulo 12, CS12); la interfaz C y el binding C# (módulo 18).
- Parámetros de tipo vector o JSON (17.3, 17.4); un `index_scan` sobre un índice vectorial (17.4).
- Una referencia de comparación que es un plan, o comparar dos candidatas entre sí.
- Páginas y tiempo de CPU por operador; guardar registros o explicaciones; controlar la caché de planes.
- Lotes en la explicación (CF8); explicar escrituras (17.7).

## Dejado a la implementación

- Los nombres de los tipos y funciones de Rust de la explicación, los contadores, el receptor y su registro, los tipos
  de Rust de los miembros del registro, y el texto en inglés de los mensajes y de `expected` y `found` (D8).
- La disposición de la explicación en texto fuera de lo que fija PE14: los dibujos de la sangría, columnas,
  alineación, unidades y formato de los números.
- El modelo de coste y sus unidades, qué plan elige el planificador salvo lo que fija PE9, qué estimaciones calcula cada
  operador y con qué confianza dentro de PE12, cómo se reparte el tiempo entre operadores, y si la explicación usa o
  llena la caché de planes (CS5, CS8).
- La representación interna de los planes y cómo se ejecutan (PE4), como dejaba el padre.
- Cómo se miden el tiempo de CPU y las páginas, y cuándo, siempre que la explicación y el receptor los den.
- Cómo se guardan los contadores (por ejemplo, repartidos por hilo), siempre que cumplan PE19, y si una transacción que
  no ejecuta nada gasta una identidad.

## Criterios de aceptación

Valen los de los ascendientes; este PRD comprueba con sus reglas los de su padre que nombran 17.2 (AC-CS2, AC-CS3,
AC-CS4 y AC-CS14 en lo de los planes y la explicación, AC-CS15, AC-CS16 y AC-CS17) y, aplicados a los planes, AC-CS6,
AC-CS7 y AC-CS8; y añade estos.

1. **AC-PE1** — Dados los documentos de referencia de cada operador, cada forma de intervalo y cada miembro opcional,
   guardados en la forma de Krummi, cuando se preparan, se ejecutan y se reescriben, entonces dan el resultado esperado y
   los mismos bytes; un documento `explain/1` escrito por Krummi se reescribe con los mismos bytes; un plan de 127 contenedores JSON
   anidados (124 operadores, 123 `project` sobre un `table_scan`, con `depth` en 128) se prepara y se ejecuta, y
   explicarlo, de las tres maneras, falla con `too_deep`, mientras que el de 126 contenedores se explica y su
   explicación queda dentro del techo (PE27); preparar una
   explicación, un `result/1` o un `comparison/1` falla con `unsupported_version`; un documento de ejecución con un plan
   se escribe como `"execution/1.1"`, uno con una consulta como `"execution/1"`, y uno que dice
   `"execution/1"` con un plan falla (PE2, PE3, PE22, PE27).
2. **AC-PE2** — Dadas las 10.000 consultas generadas de AC-CS1 con la semilla 17, cuando se explican sin valores y con
   valores y se prepara el plan de cada explicación en la misma transacción, entonces cada plan se valida sin cambios y,
   ejecutado con los valores con que se explicó, y el de la explicación sin valores también con otros valores, da un
   resultado admisible frente al plan de referencia (PE9).
3. **AC-PE3** — Dados planes escritos a mano para cada composición de PE4 (un `filter` sobre un `aggregate`, un `limit`
   bajo un `sort`, un `key_lookup` sobre un `top_k`, un `key_intersect` de un `filter` y un `index_scan`, dos `limit`
   seguidos, una raíz sin columnas, un `top_k` con `k` 0), con intervalos solapados, desordenados, con listas (también
   nulas), con `is_null`, con un valor nulo, con varias cotas, sobre columnas ascendentes y descendentes y en los dos
   sentidos, cuando se ejecutan, entonces dan un resultado admisible (CS7) frente al de un intérprete de referencia de PE3–PE6,
   y las mismas filas cuando las claves de orden incluyen la clave primaria (PE3–PE6).
4. **AC-PE4** — Dado cada código de la tabla de códigos de los planes y cada código de 17.1 que vale para ellos, cuando
   se prepara un plan que lo provoca, entonces falla con ese código, su ruta, `expected` y `found`; dos fallos de fases
   distintas dan el de la fase anterior y dos de la misma fase, el que aparece antes; un `filter` por el `as` de un
   `aggregate` se prepara, también con el nombre de una columna de la tabla; y un `key_lookup` sobre un `aggregate`
   cuyo `as` se llama y tiene el tipo de la clave primaria falla con `missing_key` (PE5, PE7).
5. **AC-PE5** — Dado un plan que usa un índice, cuando la transacción que lo ejecuta ve cada caso de la tabla de
   invalidación, entonces hace lo que dice la columna *Plan*: con un índice creado después se ejecuta sin usarlo; con su
   índice borrado o creado de nuevo, o un cambio de esquema, falla con esquema distinto con los datos de PE7; con
   estadísticas reconstruidas se ejecuta igual y solo cambian sus estimaciones; y el párrafo de las escrituras, como
   AC-CS4 (PE7).
6. **AC-PE6** — Dados un plan con tantos intervalos como `ranges` y otro con uno más; un recorrido de un plan con dos
   listas cuyos puntos (su producto) llegan justo a `max_lookup_points` y lo pasan por uno, sin que un asignador de pruebas
   registre una reserva proporcional a los puntos antes de comprobarlo; la consulta de la que salió ese plan, que con
   más puntos que `max_lookup_points` busca por menos columnas y da un resultado admisible; un `ranges` de 1.000.000 y de
   1.000.001; y un `k` y un `offset` de `top_k` nulos, entonces lo que llega se ejecuta y lo demás falla con
   `too_many_ranges`, límite superado, opciones no válidas o valor no válido; un `top_k` con `k` de 1.000.000 y con
   `offset` de 1.000.000 que pasa su memoria desborda y da las filas de un `sort` con `limit` por las mismas claves y la
   clave primaria; un `k` de `u64` máximo no hace ninguna reserva proporcional; con `max_lookup_points` en 0, el plan de la explicación de una
   consulta sin listas se ejecuta y da las filas de la consulta; un documento de ejecución cuyo `limits` tiene `in_list` falla como
   cualquier miembro desconocido de `limits`, en `/limits/in_list` (PE26); y un `key_lookup` cuya fila
   quitó el gancho de PE23 falla con dañado (PE8).
7. **AC-PE7** — Dada una sentencia de consulta y una de plan, cuando se explican de las tres maneras, entonces el
   documento tiene los miembros, el orden y las formas de PE9 y PE11, con `args` solo cuando se explicó con valores; cada `node` apunta a un operador del `plan`; la
   consulta es la que devuelve validar sin ejecutar; sin valores, una igualdad sobre un índice no único tiene confianza
   `average`, una sobre la clave primaria `estimated`, un intervalo `upper_bound` y la de un operador, la más débil de
   las suyas; una tabla vacía da `exact`; con valores, una igualdad sobre un
   índice no único tiene `estimated`; con ejecución, las filas de cada operador son las que dio, una ordenación que
   desborda tiene `spill_bytes` mayor que cero, y una ejecución que examina al menos 100.000 filas tiene `pages` y
   `cpu_us` mayores que cero; una ejecución que agota su memoria da `outcome` `"failed"` con el error y lo medido hasta
   él; y dentro de una escritura, después de ese fallo, la escritura confirma sus otros cambios (PE9–PE12).
8. **AC-PE8** — Dada una ejecución con explicación en la que un `limit` detiene a un operador, y un cursor soltado a
   medias con un receptor, entonces los operadores bajo el `limit` que detuvo tienen `completed` falso, y el `limit` y
   los que terminan lo tienen verdadero; con el cursor soltado, los que no llegaron a su final lo tienen falso; y un
   `count(*)` por el atajo tiene su `table_scan` con `completed` falso y `rows` a cero (PE13, AC-CS16).
9. **AC-PE9** — Dada una planificación con un presupuesto de una sola operación de estimación, cuando se explica con
   ejecución, entonces el resultado es admisible y `search_truncated` es verdadero; con el presupuesto por defecto, y en
   una sentencia de plan, falso (PE11, AC-CS15).
10. **AC-PE10** — Dada una sentencia cuyas estadísticas faltan y el muestreo detenido en el gancho de 7.3, cuando se
    explica sin ejecución, entonces espera y devuelve la explicación al liberarse; y con ejecución y un tiempo que vence
    o una cancelación durante la espera, falla con tiempo de espera agotado o con cancelada, sin documento (PE10).
11. **AC-PE11** — Dadas las explicaciones de AC-PE7 y AC-PE9, cuando se convierten a texto, entonces tienen una
    cabecera y una línea por operador en preorden, cada una con su operador, sus argumentos, su estimación con su
    confianza y, con ejecución, sus filas reales con `*` cuando no se completó; la cabecera dice `search truncated` solo
    cuando lo está (PE14).
12. **AC-PE12** — Dada una consulta de 10 filas, cuando se ejecuta acotada a 0, 9, 10 y 10.000 filas, y con su propio
    `limit` de 5 acotada a 5, entonces devuelve esas filas con `truncated` verdadero en las dos primeras y falso en las
    demás; con 10.001 falla con opciones no válidas; y una tabla con una columna de cada tipo, vector y JSON incluidos,
    con nulos y con el JSON `null`, da los valores en las formas de CU6 y PE17 (PE15, PE17, AC-CS14).
13. **AC-PE13** — Dada una consulta de referencia, cuando se compara con un plan por índice, con uno que quita su filtro,
    con uno que da otras columnas, con uno que da filas de menos, con uno que da otro orden y con el gancho de PE23 que
    altera Q, entonces los veredictos son `admissible`, `not_admissible` con `row`, con `columns`, con `count` y con
    `order`, y `engine_defect`; `candidate` y `reference` dan las filas examinadas y las páginas que dan las
    explicaciones con ejecución de C y de Q; un `min` de texto `ci` que devuelve otra fila con la misma forma plegada es
    admisible; una candidata que da el JSON `null` guardado donde la referencia da un nulo de la columna no es
    admisible; con una referencia que ordena por `rank` y solo proyecta `id`, una candidata que da `[2,1]` cuando `rank`
    de 1 es menor que el de 2 da `order` en la posición `"0"`, y una que intercambia dos filas con el mismo `rank` es
    admisible; con las filas `(1,"a",1)`, `(2,"b",1)` y `(3,"a",2)` de `(id, label, rank)` y una referencia que ordena
    por `rank`, toma 2 y solo proyecta `label`, una candidata que da `["a","a"]` da `order` en la posición `"1"`; una
    comparación que pasa la memoria falla con límite superado; una candidata que agota su memoria da `not_admissible`
    con `error` y una ruta que empieza por `/candidate`; y una referencia que falla hace fallar la llamada con una ruta
    que empieza por `/reference` (PE16, AC-CS14).
14. **AC-PE14** — Dada una prueba que hace un número conocido de lecturas de claves, intervalos con cota y recorridos
    desde un extremo por la clave primaria y por un índice, por la API de las tablas y por consultas, e inserciones,
    actualizaciones, borrados y filas cargadas en masa, en una transacción que confirma y en otra que aborta, desde varios
    hilos, cuando lee los contadores, entonces dan esos números, sin las escrituras de la que abortó; el muestreo, crear
    un índice y `count(*)` sin filtro no los cambian; un índice borrado desaparece de la lectura; un contador puesto
    cerca del máximo por el gancho de PE23 se queda en él; y al reabrir el almacén están a cero (PE18, PE19, AC-CS16).
15. **AC-PE15** — Dado un almacén sin receptor, cuando se ejecutan sentencias, entonces el gancho de pruebas no cuenta
    ningún registro construido; con un receptor, cada ejecución, también de la explicación con ejecución, la ejecución
    acotada y las tres de una comparación, entrega un registro en el hilo que la termina con su transacción (la misma
    identidad que da la transacción), su número de orden desde 1, sus valores, su origen, su resultado (`finished`,
    `failed`, `cancelled`, `dropped`) y, para una ejecución también explicada, las mismas filas devueltas y examinadas y
    las mismas filas por operador que su explicación; una ejecución que falla en CU14 no entrega ninguno; dos
    transacciones tienen identidades distintas; el receptor puede leer los contadores; y un receptor que entra en
    pánico no cambia el resultado de la ejecución (PE20, PE21, AC-CS16).
16. **AC-PE16** — Dadas las cargas W23 a W35, cuando se ejecuta el banco antes y después del cambio en Windows y en
    Linux con la regla de N11, entonces el informe de cierre muestra el efecto de los contadores de uso en W23 a W32
    frente a Voron (K7) y el de los planes en W33 a W35, sin receptor, y repite la comparación con SQLite de CU22; un
    umbral frente a Voron o de 0,80 incumplido sigue K13 y no impide cerrar; y con 20 rondas alternadas en Linux,
    rama ÷ base en operaciones por segundo es al menos 0,95 en cada carga de W23 a W35, y la sentencia del plan explicado
    de W33, W34 y W35, ejecutada en su lugar, rinde al menos 0,95 veces la de su consulta, citando la carpeta de la
    ejecución en `work/runner/` (PE4, PE25, AC-CS17).
17. **AC-PE17** — Dados los documentos de referencia de `plan/1`, `explain/1`, `result/1`, `comparison/1` y de
    `execution/1` y `execution/1.1`, cuando se validan con su JSON Schema, entonces todos pasan (PE22, AC-CS14).
18. **AC-PE18** — Dados un `count(*)` sin filtro preparado como plan, una explicación cuya comprobación previa falla,
    la explicación de una sentencia de plan, validar sin ejecutar un plan y otro tipo de documento, y una explicación
    reescrita con sus entradas de `nodes` desordenadas, entonces el plan no examina ninguna fila; la llamada falla sin
    documento; devuelve el mismo plan; devuelve el plan en la forma de Krummi y falla con `unsupported_version`; y
    falla con `invalid_diagnostics` (PE8, PE9, PE22).
19. **AC-PE19** — Dado un receptor que llaman a la vez ejecuciones de varios hilos, cuando terminan, entonces cada una
    entrega un registro con todos los miembros de PE21 (su plan, si se planificó, el instante, la duración, el tiempo
    de CPU, las páginas, la memoria, lo desbordado y sus operadores), una ejecución acotada que paró en su máximo con
    `finished`, y las tres de una comparación con sus papeles en el orden `r`, `q`, `c`; y los contadores de entradas
    escritas, las de vaciar una tabla y los de la clave primaria dan los números de PE18 (PE18, PE21).

## Anotaciones a otros PRD

Este PRD precisa reglas de documentos anteriores, que llevan su anotación del 2026-12-06 (en sus traducciones
también):

- Consultas, CS3 y CS12: dos tipos de documento más, `result/1` y `comparison/1`, que solo escribe Krummi; Krummi
  escribe la menor versión de cada tipo que tiene sus construcciones (PE22). CS6: la explicación sin valores da un plan
  válido con cualquier valor que no falle por PE8, y un plan fija también la versión de esquema (PE7, PE9). CS7: los puntos
  de un plan (`in_list`) también pueden fallar con un plan y no con otro (PE8). CS8: `k` y `offset` de `top_k` no
  tienen techo, y `top_k` desborda a disco (PE3; el `k` de los vecinos más cercanos lo fija 17.4); el presupuesto de
  los intervalos de un plan se llama `ranges`, es de documento y tiene 1.000.000 de máximo duro; los puntos de un
  recorrido los limita el de las listas de `in` (PE8). CS13: el registro y los
  contadores son los de PE18–PE21, y cuenta también la clave primaria. CS12: la ejecución acotada da de 0 a 10.000
  filas (PE15). CS3: hay siete tipos de documento. AC-CS2: `result/1` y `comparison/1` no se leen, así que no se reescriben (PE22). La
  celda *Fija* de 17.2: queda fijada aquí.
- Consultas de una tabla: CU4, `execution/1.1` acepta un plan en `statement`; CU16, `ranges` se configura al abrir y al
  preparar, e `in_list` limita también los puntos de un recorrido de un plan; CU14, las comprobaciones de `k` y de los
  puntos (PE8); CU21, el planificador no elige un camino con más puntos que `in_list` (PE8); CU19 y AC-CU9, la fase de invariantes y los códigos
  nuevos (PE7); CU24, siete tipos de documento; CU20, reescribir y validar sin ejecutar aceptan planes, y los JSON Schema cubren los tipos nuevos;
  CU21, la espera al explicar es la de PE10; la tabla de códigos, `unsupported_version` ya no cubre `plan/1` al
  preparar y cubre siempre `result/1` y `comparison/1`; la tabla de límites, el presupuesto `ranges`.
- Transacciones ([transactions.prd.md](../transactions/transactions.prd.md)): cada transacción tiene una identidad,
  única entre las de una apertura del almacén (PE21).
- Tablas con esquema (7.1, [tables-schema.prd.md](../tables/tables-schema.prd.md)) e índices (7.2,
  [tables-indexes.prd.md](../tables/tables-indexes.prd.md)): las lecturas y escrituras de la aplicación cuentan en los contadores de uso (PE18), y
  un intervalo de un plan puede fijar con `eq` también columnas de la clave primaria detrás de las del índice (PE6).
- Banco ([benchmark.prd.md](../benchmark/benchmark.prd.md)), K13: en 17.2, un empeoramiento de más de un 5 % de W23 a W35 frente a `main` impide cerrar (PE25).

La versión 1.2 añade una anotación del 2026-12-07 (en sus traducciones también): en Consultas (CS7 y CS8) y en
Consultas de una tabla (CU4, CU16, CU21 y la tabla de límites), el presupuesto `in_list` se llama `max_lookup_points`
(PE26); y en Consultas (CS4), explicar falla con `too_deep` cuando la explicación pasaría el techo de anidación JSON
(PE27). Las anotaciones del 2026-12-06 de arriba conservan el nombre de entonces.

## Referencias

- Padre: [queries.prd.md](queries.prd.md) v1.0 (CS3, CS5–CS8, CS10, CS12–CS14, AC-CS2–AC-CS4, AC-CS6–AC-CS8,
  AC-CS14–AC-CS17); raíz: [krummi.prd.md](../krummi.prd.md)
- Hermanos: [queries-single-table.prd.md](queries-single-table.prd.md) (CU1–CU24),
  [queries-typed-rows.prd.md](queries-typed-rows.prd.md), [queries-row-cursor.prd.md](queries-row-cursor.prd.md) (CF1–CF9)
- Tablas: [tables.prd.md](../tables/tables.prd.md) (N5, N11), [tables-indexes.prd.md](../tables/tables-indexes.prd.md)
  (IX9), [tables-statistics.prd.md](../tables/tables-statistics.prd.md) (ST2, ST3, ST4)
- Banco: [benchmark.prd.md](../benchmark/benchmark.prd.md) (K7, K13)
- Diseño: [docs/design/tables/](../../../design/tables/README.md) documentos 4, 8, 10, 11 y 15

## Tiempo de elaboración

Medido con el historial de la sesión de Claude Code. Si la persona tarda más de 10 min en responder, se cuentan 10 min y el resto se descarta como inactividad. Intervenciones: mensajes y respuestas de la persona después del pedido inicial.

| Sesión | Inicio | Reloj | Descartado | Activo | Agente | Persona | Intervenciones |
|---|---|---|---|---|---|---|---|
| 0c306c45 | 2026-12-05 20:06 UTC+00:00 | 38 h 15 min | 15 h 48 min | 22 h 27 min | 20 h 15 min | 2 h 12 min | 60 |

<!-- prd-time: [{"session": "0c306c45-7890-4d0c-abd8-c4c2288a87d6", "start": "2026-12-05T20:06:24.790000+00:00", "wall": 137715, "discarded": 56906, "agent": 72884, "human": 7924, "interventions": 60, "idle_minutes": 10}] -->
