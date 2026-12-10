# Condiciones sobre texto y JSON de las consultas — PRD

**Versión**: 1.1
**Fecha**: 2026-12-09
**Documento padre**: [Consultas de Krummi — PRD](queries.prd.md) (v1.0)

## Objetivo y contexto

Construir **17.3, condiciones sobre texto y JSON**, el tercer PRD hijo del
[reparto de las consultas](queries.prd.md#reparto-en-prd-hijos). Hoy una consulta solo compara una columna con un
parámetro por igualdad u orden, y de una columna JSON solo sabe si es nula, proyectarla y contarla (CU8). Con este PRD
una aplicación busca textos que **empiezan por** algo o que casan con un **patrón `LIKE`**, con la intercalación de la
columna; filtra, proyecta, ordena y agrega por el valor de una **ruta dentro de un JSON**, leído como JSON o con un
tipo (también fecha e instante); pregunta si **alguno** o **todos** los elementos de un array cumplen una condición
sobre sus propiedades; y crea un **índice multientrada** que hace rápidas las preguntas de «alguno» sobre varias
propiedades de un mismo elemento. Una carga nueva del banco mide el filtro por una ruta y decide si hace falta el
índice de navegación que 7.5 dejó reservado.

Los requisitos vienen de las tablas (anotación del 2026-11-12 a [tables.prd.md](../tables/tables.prd.md), «sí»), de
*Fuera de alcance* de la [intercalación](../tables/tables-collation.prd.md) (7.7) y de las
[columnas JSON](../tables/tables-json.prd.md) (7.5), y del diseño: el documento 13 (rutas, extracción tipada,
cuantificadores, carga JB3) y el 14 (índice multientrada sobre varias propiedades de un elemento).

Este PRD hereda todo lo de sus ascendientes ([queries.prd.md](queries.prd.md), [krummi.prd.md](../krummi.prd.md)) y lo
que fijaron sus hermanos anteriores ([queries-single-table.prd.md](queries-single-table.prd.md) (17.1),
[queries-plans-explain.prd.md](queries-plans-explain.prd.md) (17.2),
[queries-typed-rows.prd.md](queries-typed-rows.prd.md) y [queries-row-cursor.prd.md](queries-row-cursor.prd.md)), y
fija lo que la celda *Fija* de 17.3 le encarga. Cuando los documentos de diseño 4, 11, 13 y 14 difieren de este PRD,
gana este PRD (TJ21). Lo que cambia o precisa reglas anteriores está anotado (ver
[Anotaciones a otros PRD](#anotaciones-a-otros-prd)).

En este documento, una **ruta** es una lista de pasos dentro de un valor JSON; una **extracción** es el valor que da
una ruta en una fila, como JSON o leído con un tipo; el **operando** de una operación es la columna, o la columna con
una ruta, a la que se aplica; y un **cuantificador** es `any` o `all`.

### Decisiones de producto

| ID | Decisión |
|---|---|
| TJ1 | **Superficie**: en Rust, en los documentos de consulta, de plan y de ejecución, y en la API fluida, que gana las operaciones nuevas y produce el mismo documento que su JSON (CU1, AC-CS2); una constante JSON de la API fluida (un valor JSON de 7.5) es un parámetro `json`. Nuevas operaciones de filtro: `prefix`, `like`, `exists`, `any` y `all`; nuevos miembros de un operando: `path`, `read` y `elem`; un nuevo tipo de parámetro, `json`; y una nueva clase de índice de 7.2, el **índice multientrada**. Las versiones de los documentos están en TJ19. |
| TJ2 | **Prefijo de texto** (`prefix`): `{"op": "prefix", "col": ..., "value": {"param": i}}`, sobre una columna `string`, una columna `bytes` o una extracción leída como `string` (TJ6). Es verdadero cuando el valor **empieza por** el parámetro: en `bytes`, byte a byte; en texto, cuando la forma plegada del valor con su intercalación (IC2 de las tablas; en `binary`, el texto tal cual) empieza, byte a byte en UTF-8, por la forma plegada del parámetro con la misma intercalación. Con el prefijo `Jose`, en una columna `binary` casan `Jose` y `Josefa`; en `ci`, además `JOSE` y `josefa`; en `ci_ai`, además `José` y `JOSÉ`. Un prefijo vacío es verdadero en todo valor no nulo; un nulo a cualquier lado lo hace desconocido (CS7). El parámetro es `string` sobre texto y `bytes` sobre `bytes`, de cualquier tamaño (CU6): un prefijo más largo que todos los valores no es un error, solo no casa con ninguno. El resultado es el mismo con cualquier plan (CS7), también cuando el prefijo plegado pasa de los 2.048 bytes de una clave (IC7). |
| TJ3 | **`LIKE`** (`like`): `{"op": "like", "col": ..., "value": {"param": i}}`, sobre una columna `string` o una extracción leída como `string`, con un parámetro `string` que es el **patrón**. El patrón casa con el valor entero, de principio a fin: `%` casa con cualquier secuencia de cero o más caracteres, `_` con exactamente un carácter, y cualquier otro carácter consigo mismo. Un **carácter** es un valor escalar Unicode de la forma plegada: el valor se pliega entero con su intercalación, y el patrón, tramo literal a tramo literal (lo que hay entre comodines), con la misma; así, en `ci`, `stra_e` no casa con `Straße` (plegada `strasse`) y `stra__e` sí. **Escape**: `\` es el carácter de escape, fijo: `\%`, `\_` y `\\` son un `%`, un `_` y un `\` literales; un `\` seguido de otro carácter o al final del patrón hace el patrón no válido (TJ18), para que un patrón tenga un solo significado. Usuario: «\ fijo y estricto (Recomendado)». Un nulo a cualquier lado lo hace desconocido. Comparar un valor con un patrón cuesta como mucho en proporción al producto de sus longitudes, nunca más, sea cual sea el patrón. |
| TJ4 | **Mayúsculas y acentos** (CS3): `prefix` y `like` comparan, como `eq` y las comparaciones de orden (CU8), con la **intercalación del operando**: la de la columna, o la del `read` de una extracción (TJ6), `binary` si no la nombra. No hay variantes con otro nombre (`cs_like`, `ci_prefix`): la sensibilidad a mayúsculas la decide la intercalación, que ya está en el esquema o en la lectura. Una búsqueda que distingue mayúsculas sobre una columna `ci` queda fuera (*Fuera de alcance*). En el documento 11 el usuario proponía «añadir cs_like como case sensitive like» para no cambiar el significado de `like`; con esta regla ninguna construcción cambia de significado, porque el de `like` es, desde su primera versión, el de la intercalación de su operando. Usuario: «Intercalación del operando (Recomendado)». |
| TJ5 | **Rutas** (documento 13): un operando sobre una columna JSON puede llevar `path`, una lista de 1 a 128 **pasos**, cada uno un texto (el nombre de una propiedad, comparado después de decodificar sus escapes y sin normalización Unicode, JS2) o un entero de 0 a 4.294.967.295 escrito sin signo, fracción ni exponente (una posición de array, desde 0; `-0`, `1.0` o `1e0` no son posiciones válidas). No hay un texto de ruta que analizar ni un puntero JSON. Un paso que busca una propiedad en algo que no es un objeto, una posición en algo que no es un array, una propiedad que no existe o una posición más allá del final da **no está**, y los pasos siguientes también. Sin `path`, el operando es el valor entero de la columna; `"path": []` es un documento no válido, para que cada operando tenga una sola forma. `path`, `read` o un cuantificador sobre una columna que no es JSON es un documento no válido. |
| TJ6 | **Extracción**: sin `read`, el operando es el valor JSON en la ruta, de tipo `json`. Con `read`, un descriptor de tipo, es la **lectura tipada** de JS7: `{"type": "string", "collation": ...}`, con `"binary"`, `"ci"` o `"ci_ai"` (si falta al leer, `binary`; Krummi la escribe siempre, como los descriptores de columna de CU20), `{"type": "bool"}`, `{"type": "i64"}`, `{"type": "u64"}` (enteros exactos en cualquier notación), `{"type": "f64"}` (el más cercano, `-0` como `+0`), `{"type": "decimal", "precision": p, "scale": s}` (redondeado como E8), `{"type": "date"}` (exactamente `AAAA-MM-DD`) y `{"type": "timestamp"}` (`AAAA-MM-DDTHH:MM:SS`, fracción opcional y `Z`, `+HH:MM` o `-HH:MM`, pasado a UTC y redondeado al microsegundo). `read` vale también sin `path`, sobre el valor entero de la columna. Sin `path` ni `read`, el operando es la columna, como en 17.1: un documento guardado que es el `null` de JSON no es nulo (CU8). La extracción es **nula** cuando la columna es nula, la ruta no está, el valor en la ruta es el `null` de JSON, o, con `read`, el valor es de otra clase o no se puede representar en el tipo (JS7); nunca es un error. Un texto JSON se lee como el texto de su cadena, sin las comillas y con los escapes decodificados. |
| TJ7 | **Existencia** (`exists`): `{"op": "exists", "col": ..., "path": [...]}`, o con `elem` dentro de un cuantificador (TJ11), siempre con al menos un paso y sin `read`: verdadero si la ruta está, aunque su valor sea `null`; falso si no está o la columna es nula. Nunca es desconocido, como `is_null`. Con `is_null` sobre la misma ruta, la aplicación distingue el `null` de JSON (`exists` y `is_null` verdaderos) de la ausencia (`exists` falso). |
| TJ8 | **Operaciones sobre una extracción**: con `read`, la extracción admite todo lo que admite una columna de su tipo (CU7, CU8, CU10, CU12): las comparaciones, `in`, `is_null`, las claves de orden, `count`, `min` y `max`, y `sum` y `avg` en los numéricos, y `not` de una comparación de orden se invierte como en CU7; los de `string` admiten además `prefix` y `like`. Sus parámetros casan con el tipo de `read` como con una columna de ese tipo (CU5: entre números, por familia y por el valor exacto). Sin `read`, la extracción es `json` y admite lo mismo que una columna JSON: `eq` e `in` con parámetros `json` (TJ9), `is_null`, la proyección y `count`. Sobre una columna JSON sin `path`, `eq` e `in` pasan a admitirse con parámetros `json` (cambia CU8). Lo demás sobre `json`, y un parámetro de otro tipo con un operando `json`, sigue siendo un documento no válido (`type_mismatch`). |
| TJ9 | **Igualdad de JSON**: `eq` e `in` sobre `json` comparan **por significado**, no por texto: dos valores son iguales si son de la misma clase y: dos objetos tienen los mismos nombres de propiedad (decodificados, sin normalización Unicode) con valores iguales, en cualquier orden; dos arrays tienen los mismos elementos iguales en el mismo orden; dos números tienen el mismo valor exacto (`1`, `1.0`, `1e0` y `10e-1` son iguales, y `-0` es `0`); dos cadenas tienen los mismos caracteres después de decodificar sus escapes, sin plegar; y dos booleanos son el mismo. `{"a":1,"b":2}` es igual a `{"b":2,"a":1.0}`. Es la igualdad que el documento 13 llama estructural, y no cambia la igualdad de representación con que 7.5 guarda los valores (JS5). Usuario: «Por significado (Recomendado)». |
| TJ10 | **Parámetros `json`**: `{"type": "json"}` es un tipo de parámetro y de elemento de una lista de `in`. Su valor se escribe incrustado en el documento tal cual, como cualquier valor JSON: lo leen las reglas de los documentos, así que una propiedad repetida es `duplicate_member` y un valor demasiado profundo `too_deep`, por el techo de anidación del documento que lo contiene (CU16, CU19). Los números no tienen límite de dígitos (JS2). Krummi lo escribe en el texto normalizado de JS4 (las propiedades en su orden y los números tal como llegaron), sin espacios. Un `null` es el nulo del parámetro (CS4), no el `null` de JSON: no hay parámetro con el `null` de JSON, porque `is_null` y `exists` ya lo distinguen (TJ7). Los parámetros vector siguen fuera (17.4). |
| TJ11 | **Cuantificadores** (`any`, `all`): `{"op": "any" o "all", "col": ..., "path": [...], "where": <expresión>}`, con `path` opcional, hasta el array. Dentro de `where`, un operando relativo al elemento se escribe con `elem`, una lista de 0 a 128 pasos desde el elemento, en lugar de `col` y `path` (`"elem": []` es el elemento mismo, por ejemplo cada etiqueta de un array de textos), con `read` opcional como en TJ6. `where` puede usar también las columnas de la fila con `col` y `path`. Un cuantificador dentro de `where` toma su array con `elem` en lugar de `col` y `path`, y los `elem` de su propio `where` son relativos a su propio elemento. **`any`** es verdadero si algún elemento hace verdadero `where`, y falso si ninguno; un elemento con `where` desconocido no cuenta. **`all`** es falso si algún elemento hace falso `where`; si no, desconocido si alguno lo hace desconocido; si no, verdadero. Sobre un array vacío, `any` es falso y `all` verdadero. Una misma condición la cumple un mismo elemento: `any` de `producto = 'A' AND cantidad > 5` no casa con una fila cuyo `A` tiene 2 y otro producto 9. **Sin array**: si la columna es nula, la ruta no está o su valor no es un array, `any` y `all` son desconocidos, como cualquier extracción nula (documento 13); quien quiera esas filas las pide con `exists`. Usuario: «Desconocido (Recomendado)». `not` de un cuantificador es su negación en lógica de tres valores; no se reescribe como el otro cuantificador. |
| TJ12 | **Normalización y forma escrita** (extiende CU7 y la forma escrita de 17.1): `not` se queda sobre `prefix`, `like`, `exists`, `any` y `all`. Los argumentos de un `and` o un `or` se ordenan: primero las operaciones sobre un operando, por su operando (los de `elem` antes que los de `col`; por el nombre de la columna en bytes; por la ruta paso a paso, una posición antes que un nombre, los nombres por sus bytes y las posiciones por su valor, y una ruta que es prefijo de otra antes; y por `read`, sin `read` antes y después por los bytes de su descriptor escrito), después por la operación en el orden `eq`, `lt`, `le`, `gt`, `ge`, `in`, `prefix`, `like`, `is_null`, `exists`, con su `not` justo detrás, y después por el número de parámetro; luego `any` y después `all`, cada uno con su `not` justo detrás, por su operando y después por su `where` ya normalizado, comparado como una lista de un argumento con las reglas de CU7; y luego los `and` y `or` anidados, como en CU7. El `where` de un cuantificador se normaliza con las mismas reglas, y dos argumentos iguales, también dos cuantificadores, se quedan en uno. Al ejecutar, una lista de `in` sobre `json` quita los repetidos por la igualdad de TJ9. Krummi escribe los miembros en este orden: en una expresión, `op`, `col` o `elem`, `path`, `read` y después `value`, `values` o `where`; en un elemento de `columns`, `col`, `path`, `read` y `as`; en una clave de orden, `col`, `path`, `read`, `desc` y `nulls`; en un agregado, `fn`, `col`, `path`, `read` y `as`; y en `read`, `type` y después `collation`, `precision` y `scale`. |
| TJ13 | **Proyección, orden y agregados**: un elemento de `columns` puede ser, además de un nombre de columna, `{"col": ..., "path": [...], "read": ..., "as": ...}`, con `path` o `read` (al menos uno) y `as` obligatorio (las reglas de los nombres de columna de 7.1, único entre las columnas del resultado); la columna del resultado se llama `as`, es del tipo de `read` (`string` con su intercalación) o `json` sin él, y siempre admite nulos. Una clave de orden puede ser `{"col", "path", "read", "desc", "nulls"}` con un `read` de un tipo que se ordena (no `json`); se puede ordenar por una extracción que no se proyecta (CU9); dos claves con el mismo operando (`col`, `path` y `read`) son `duplicate_name`. Un agregado puede ser `{"fn", "col", "path", "read", "as"}`: `count` cuenta las extracciones no nulas, también sin `read`; `min`, `max`, `sum` y `avg` exigen un `read` de un tipo que admiten (CU12), con sus reglas. El cursor y la lectura tipada leen esas columnas como las de su tipo (LT2: una extracción sin `read` se lee como JSON). |
| TJ14 | **Planes** (extiende PE2–PE8): `filter` admite las expresiones nuevas; `project`, `sort`, `top_k` y `aggregate`, los elementos de TJ13. Un `top_k` con una clave sobre una extracción da, en lugar de esa clave, la columna JSON de la que sale, una sola vez (PE5). Una extracción proyectada por `project` es, para los operadores de encima, una columna nueva con el nombre `as` y su tipo (PE5). Un intervalo de `table_scan` o `index_scan` puede llevar, en lugar de `lower` y `upper`, **`prefix`** (`{"param": i}` de un parámetro `string` o `bytes`) o **`like_prefix`** (`{"param": i}` de un patrón `string`), nunca los dos, que acotan la columna siguiente a las de `eq` a los valores que empiezan por el parámetro, o por la parte literal del patrón hasta su primer comodín sin escape (vacía si empieza por uno), plegados con la intercalación de esa columna; excluyen los nulos (IX9), un parámetro nulo no casa con ninguna entrada y un prefijo más largo que cualquier clave tampoco, sin error. La columna tiene que ser `string` (o `bytes`, solo con `prefix`, con un parámetro `bytes`). Para los contadores (PE18), un intervalo con `prefix` o `like_prefix` empieza en una clave, en los dos sentidos, y no suma puntos (PE8). Un `index_scan` puede leer un índice multientrada (TJ16): su clave son sus columnas ordinarias y después sus propiedades, con el tipo de su `read`, y sus intervalos la acotan con las reglas de PE6; sus `cols` (PE3, PE5) solo pueden nombrar sus columnas ordinarias, sus incluidas y las de la clave primaria, y da una fila por cada entrada que cae en los intervalos, así que una fila de la tabla sale una vez por cada entrada. Un plan que usa un índice multientrada es `plan/1.1`; uno `plan/1` que lo usa falla con `unsupported_version` en `/krummi`. En `refs`, sus columnas son las ordinarias, la columna JSON y las incluidas (PE2). `key_union` admite **una sola entrada**, y entonces da cada clave primaria una vez, en orden ascendente (quita las repetidas). Un plan que usa un índice multientrada para un `any` sigue necesitando su `filter` para ser exacto: Krummi no lo comprueba (CS6). La explicación en texto (PE14) escribe las operaciones nuevas con sus operandos y sus parámetros. La comparación (PE16) compara los valores `json` por sus bytes guardados, que son los mismos con cualquier plan. |
| TJ15 | **Estimaciones** (ST2, PE12): las rutas no tienen estadísticas, y una columna JSON sigue sin las suyas (JS10). El planificador no estima la selectividad de una condición sobre una extracción, de `exists`, `all`, ni de un `any` que no acota un índice multientrada: su confianza es `"upper_bound"` y cuenta las filas de su entrada; nunca hay una fracción supuesta (cambia el documento 13, que daba una selectividad por defecto). Un `prefix` sobre una columna `string` o `bytes` con estadísticas se estima, con los valores, como el intervalo de los valores que empiezan por él, con las estadísticas de 7.3 sobre formas plegadas (IC8): `"estimated"`; sin valores, `"upper_bound"`, como un intervalo (PE12). Un `like` se estima, con los valores, como un `eq` si su patrón no tiene comodines sin escape y como un `prefix` si su único comodín sin escape es un `%` final; con otro patrón, `"upper_bound"`; sin valores, como un intervalo, `"upper_bound"`. La estimación de una condición la lleva el nodo que la aplica: el `filter` de su predicado, o el recorrido de su intervalo; y en un `and`, `or` o `not` se combina como en 17.2 (PE12). La estimación pública de 7.3 no cambia. |
| TJ16 | **Índice multientrada** (documento 14): una definición de índice de 7.2 puede tener, después de 0 a 31 columnas ordinarias de su clave, una parte **`elements`**: una columna JSON, una ruta de 0 a 128 pasos hasta un array y de 1 a 32 **propiedades** del elemento, cada una con una ruta `elem` de 0 a 128 pasos desde el elemento, un `read` de un tipo que se ordena (TJ6) y su sentido y sus nulos (IX1); la clave tiene a lo sumo 32 columnas en total, y puede tener columnas incluidas, también la columna JSON. Cada fila tiene **una entrada por cada combinación distinta** de sus columnas ordinarias y los valores de las propiedades de uno de sus elementos, seguida de la clave primaria, como un índice no único (IX7); dos combinaciones son la misma si son iguales como claves (N5: `-0` es `+0`, dos nulos son iguales y el texto `ci` o `ci_ai` se compara por su forma plegada). Una propiedad que no está, es `null` o es de otra clase vale **nulo** en su entrada (pregunta 2 del documento 14); un elemento que no es un objeto da nulo en las propiedades con pasos. Una fila cuya columna es nula, cuya ruta no está o no es un array, o cuyo array está vacío, no tiene entradas; no hay más límite de entradas por fila que el tamaño de la fila. Una entrada de más de 2.048 bytes hace **fallar la escritura sin efecto** con tamaño no válido, y la transacción puede confirmar sus otros cambios, como cualquier índice (N7, IX10, IX11; pregunta 1 del documento 14); el error lleva los datos de IX10 con el índice y la posición en el array del primer elemento cuya entrada es demasiado grande. Calcular las entradas de una fila usa memoria en proporción a la fila, cuyo tamaño ya está comprobado (CS8). El índice se mantiene **en la misma transacción** que la escritura, como los de 7.2 (N7, IX7; pregunta 5 del documento 14): una escritura aplica la diferencia entre las entradas viejas y las nuevas de la fila, y los contadores de PE18 cuentan como escritas solo las entradas que cambian. No puede ser único: pedir uno único falla con esquema no válido. Crear, crear si no existe (comparando `elements` después de las columnas incluidas, con lo esperado y lo encontrado como en IX2), describir y borrar el índice, y quitar o renombrar sus columnas, siguen las reglas de 7.2 (IX2, IX5, IX6); la columna JSON puede estar también entre sus incluidas. Para las reglas de IX3 de claves repetidas y redundantes, la clave de un índice multientrada es la **clave completa**: sus columnas ordinarias y toda su parte `elements` (la columna, la ruta y cada propiedad con su `read`, su sentido y sus nulos); dos índices tienen la misma clave solo si coinciden en todo eso, y entonces el segundo falla con el error de IX3 para una clave igual a la de otro índice; y un índice multientrada nunca es redundante con la clave primaria ni con uno de sus prefijos, porque sus propiedades amplían la clave. Usuario: «Clave completa (Recomendado)». Recorrer un índice multientrada con la API de las tablas (IX8) no se admite: falla con esquema no válido y una regla nueva, índice multientrada; se lee con las consultas. La descripción del almacén lo describe (TJ19). Usuario, a las preguntas 1, 2 y 5 del documento 14 y a la unicidad: «Sí, las cuatro (Recomendado)». |
| TJ17 | **Uso del índice multientrada**: el planificador puede usarlo para un `any` sobre la misma columna y la misma ruta (un `any` sin `path` y un índice con ruta vacía son la misma), cuando su `where`, o una de sus ramas de `and`, acota sus propiedades por su orden (`eq`, `in`, las comparaciones de orden, `prefix` y un `like` con parte literal, con el mismo `read` y la misma intercalación), y las columnas ordinarias de su clave por condiciones de la fila fuera del cuantificador. Lee las entradas, quita las filas repetidas y vuelve a comprobar la condición entera, así que el resultado es el de recorrer la tabla (CS7). `all`, `not any` y un `any` cuya condición no acota la primera columna de la clave no lo usan para acotar. Las filas examinadas cuentan las entradas que lee (CU16). |
| TJ18 | **Errores** (CU19, PE7): nuevos códigos de documento no válido, en la fase de estructura: **`invalid_path`**, con la ruta al paso que falla y, en `expected`, «un nombre o una posición de 0 a 4294967295» y en `found` el paso; con la ruta a `path` o a `elem` y, en `expected`, «de 1 a 128 pasos» («de 0 a 128 pasos» en un `elem` que no es de un `exists`) y en `found` su número, para un `path` vacío, un `exists` con `elem` vacío o una ruta de más pasos; y **`misplaced_elem`**, con la ruta al operando, en `expected` el miembro que corresponde en ese lugar y en `found` el que sobra: `col` y `elem` para un `elem` fuera de un cuantificador; `elem` y `col` para un cuantificador con `col` dentro de `where`; y `elem` y `col` o `path` para un `elem` junto a uno de ellos. Un `path` o un `elem` que no es una lista es `wrong_kind`; un miembro que no corresponde (por ejemplo `read` en un `and`, o `collation` en un `read` que no es `string`) es `unknown_member`; un elemento de `columns` sin `path` ni `read` o sin `as`, o un `exists` sin `path` ni `elem`, es `missing_member`; un `read` con un tipo que no es de TJ6, o un `decimal` con una precisión o una escala fuera de N4, es `invalid_type`, y una `collation` que no existe, `invalid_option`. Los demás códigos de 17.1 y 17.2 llevan los datos de CU19 y de la tabla de códigos de los planes. En la fase de tipos, con `type_mismatch`: `path`, `read` o un cuantificador sobre una columna que no es JSON, `exists` con `read`, `prefix` sobre algo que no es `string`, `bytes` ni una extracción `string`, `like` sobre algo que no es texto, un parámetro que no casa con el tipo de su operando, una operación que el tipo no admite (TJ8), y un `prefix` o `like_prefix` de un plan sobre una columna de otro tipo o con un parámetro de otro tipo. Un intervalo con `prefix` o `like_prefix` y además `lower`, `upper` o el otro, o con `eq` que ya cubre toda la clave, es `invalid_range`. Al ejecutar, junto con los valores de `count`, `offset` y `k` (CU14, PE8), en el orden en que aparecen en el documento, y antes de los presupuestos, un patrón de `like` o de `like_prefix` no válido falla con **valor no válido**, con la ruta de su expresión o de su intervalo (de `/statement/...` en un documento de ejecución), en `found` el patrón y en `expected` «`\` seguido de `%`, `_` o `\`», aunque no se llegue a comparar ninguna fila; también al explicar con valores. Una definición de índice multientrada no válida (sin propiedades, más de 32 columnas, una columna que no existe o que no es JSON, una ruta de más de 128 pasos, un `read` que no es de TJ6 o no se ordena, única) falla con esquema no válido y la regla que la nombra, después de las comprobaciones de IX3 sobre sus columnas ordinarias. La API fluida que recibe una constante JSON que, incrustada, pasaría el techo de anidación falla con `too_deep` al preparar, como PE27, para que todo documento que escribe Krummi se pueda volver a leer. |
| TJ19 | **Documentos, versiones y formato** (CS3, PE22): `query/1.1`, `plan/1.1`, `explain/1.1` y `execution/1.2` añaden las construcciones de TJ1–TJ14, y un documento de ejecución cuya sentencia es `query/1.1` o `plan/1.1` es `execution/1.2`; `store/1.1` añade a cada índice multientrada el miembro `elements`, `{"col", "path", "keys": [{"elem", "read", "desc", "nulls"}]}`, después de `keys` (sus columnas ordinarias), con todos sus miembros siempre escritos, también `"path": []`. Krummi escribe la menor versión que tiene las construcciones de cada documento, así que los documentos de 17.1 y 17.2 conservan sus bytes. Un documento que dice una versión anterior y usa una construcción de 17.3 falla como un lector de esa versión: `unknown_op` con una operación nueva, `unknown_member` con un miembro nuevo (`path`, `read`, `elem`, `prefix`, `like_prefix`), `wrong_kind` con un elemento de `columns` que es un objeto, `invalid_type` con un parámetro `json`, e `invalid_arity` con un `key_union` de una entrada; un `execution/1` o `execution/1.1` cuya sentencia es `query/1.1` o `plan/1.1` falla con `unsupported_version` en `/statement/krummi` (PE22). Los JSON Schema de cada tipo son los de su versión vigente. El catálogo guarda la nueva clase de índice, así que la versión de formato pasa a `17`: todo almacén nuevo es `17`, y este motor no abre uno `16` (D7, diferente formato). |
| TJ20 | **Medición** (CS14): dos cargas de sobrecoste nuevas, con el umbral de 0,80 frente a su operación directa, sobre una tabla de 1.000.000 de filas con una clave `u64` y una columna JSON con documentos de unos 4 KiB de la clase M del generador de JS13, con semilla fija, que tienen como primera propiedad `a` y como última `z`, dos enteros de 0 a 99 repartidos por igual, así que cada valor lo tiene el 1 % de las filas: **W36** `consulta-ruta-json-temprana`, una sentencia que filtra por la igualdad del `i64` leído de la primera propiedad, y **W37** `consulta-ruta-json-tardia`, de la última; las dos recorren la tabla entera, proyectan la clave y leen todas las filas de su resultado, con la suma de comprobación de sus claves igual a la de su referencia (CU22); su operación directa recorre la tabla con 7.1 y lee la propiedad con la navegación de 7.5. El informe muestra además cada una frente a un recorrido de la misma tabla que lee una columna `string` con el mismo texto (el suelo de JB3), sin umbral. Si W37 cuesta más del doble de su suelo en Windows o en Linux, 17.3 construye el índice de navegación D1 de 7.5 (TJ24) y vuelve a medir W36, W37 y sus operaciones directas con él; usuario: «Construir D1 dentro de 17.3». Entran en la ejecución reducida con 10.000 filas y sin umbral; Voron y los demás motores dicen `no aplica`. El informe de cierre compara W36, W37, un `prefix` sobre un índice de texto y un `any` sobre un array con las mismas consultas en SQLite (`json_extract`, `LIKE` con `case_sensitive_like` y `json_each`), sin umbral, y mide antes y después las cargas existentes con la regla de N11; con D1, también el coste de escribir y el tamaño guardado de los documentos de JS13. |
| TJ21 | **Diferencias con el diseño**: frente a los documentos 4 y 11, `prefix` sigue la intercalación de su operando y no compara siempre bytes, y no hay `ci_prefix` (TJ4); frente al documento 13, los predicados sobre JSON no tienen una selectividad por defecto (TJ15), las posiciones de array son de 0 a 4.294.967.295 y un paso `-` es un nombre de propiedad, no un error (JS6); frente al documento 14, el índice multientrada da una entrada por combinación distinta, no es único y el plan que lo usa vuelve a comprobar la condición entera (TJ14, TJ16, TJ17), en lugar de dar las filas exactas sin comprobarlas; frente al documento 13, el umbral de D1 queda en los 256 bytes que midió X4, sin una medida propia de 17.3 (TJ24). |
| TJ22 | **Pruebas**: AC-CS1 genera también las operaciones y operandos de 17.3 sobre columnas `string` con las tres intercalaciones y columnas JSON con documentos generados (objetos, arrays, `null`, números en notaciones distintas, rutas que no están), con la semilla 17 y 10.000 consultas, como CU23; AC-CS3 muta también rutas, `read`, `elem`, cuantificadores y los intervalos de prefijo, con 100.000 documentos. Ganchos de pruebas nuevos: uno que cuenta las columnas que lee el muestreo (AC-TJ13), uno que dice si un valor JSON guardado lleva el índice de D1 (AC-TJ16) y uno que cuenta los pasos de comparar un patrón de `like` (AC-TJ2). |
| TJ23 | **Estadísticas de los índices multientrada** (ST1, ST17; cambia JS10): cada índice multientrada tiene estadísticas de sus **entradas**: su número estimado y, por cada prefijo de su clave desde la primera columna hasta todas, las de ST1 si el prefijo tiene una columna (fracción de nulos, valores distintos, los más frecuentes y el histograma, sobre formas plegadas, IC8) y las de ST17 si tiene dos o más; cada fracción es de las entradas, no de las filas. Se construyen en el mismo muestreo que las de la tabla (ST3), de la misma instantánea y con el mismo contador (ST4, ST5): de cada fila muestreada se leen solo las columnas JSON que usan sus índices multientrada y se calculan sus entradas como al escribirlas (TJ16); el muestreo sigue sin leer las demás columnas JSON. Crear el índice las pide como las de un índice de 7.2. Esas columnas se leen enteras y comprobadas (G6): no les vale la excepción de ST1 para los valores grandes, así que muestrear una tabla con documentos grandes cuesta más. Con ellas, las condiciones de un `any` que acotan el índice se estiman con `"estimated"` con los valores, salvo una cota o un prefijo sobre una columna de la clave posterior a la primera: esa cota no acota la estimación, que deja todas las entradas del prefijo de la clave anterior a ella, con `"upper_bound"`, porque las estadísticas no dicen cómo se reparte esa columna dentro de cada prefijo (usuario, el 2026-12-09, tras la revisión cruzada: «Anotar TJ23 (Recomendado)»); y sin los valores, como una columna (PE12): una igualdad con `"average"` y las demás con `"upper_bound"`; el `key_union` que quita las filas repetidas tiene la confianza de su entrada, y el planificador elige por coste entre el índice multientrada y los demás caminos (CS5). Usuario: «Estadísticas del índice multientrada». No se leen por la lectura pública de estadísticas de 7.3 (ST16). |
| TJ24 | **Índice de navegación D1** (7.5, documento 13), solo si W37 lo pide (TJ20): un valor JSON se guarda con su texto normalizado, igual que hoy (JS4), seguido de un índice de los contenedores (objetos y arrays) cuyo texto ocupa más de 256 bytes, el umbral que midió el documento 13 (X4), marcado con el bit reservado de la cabecera; el índice cuenta para el tamaño de la fila (E18); leer una propiedad salta por ese índice en lugar de recorrer el texto. El índice no cambia nada de lo que se lee: el texto, la navegación, la lectura tipada, la igualdad, la comparación y la salida son los mismos byte a byte, y el máximo de JS2 sigue siendo el del texto: si el texto con su índice no cabe en la fila, el valor se guarda sin índice. Todo valor que escribe el motor lleva su índice cuando tiene algún contenedor por encima del umbral y el texto con su índice cabe en la fila; si no cabe, se guarda sin él; no hay valores viejos que reconstruir, porque el formato `17` es nuevo (TJ19). El tamaño guardado y el coste de escribir crecen; el informe de cierre los da (TJ20). Si W37 no lo pide, el bit sigue reservado y D1 queda fuera. |

*Anotación del 2026-12-10 desde los vectores en las consultas
([queries-vectors.prd.md](queries-vectors.prd.md), 17.4): TJ12: en los argumentos de un `and` o un `or`, un operando
con `distance` va después del mismo operando sin ella, y entre dos con `distance`, por la métrica en el orden `l2`,
`dot`, `cosine`, `hamming` y después por el número de parámetro de `to`; lo demás sigue TJ12 (VQ12). TJ14: un `top_k`
con una clave de distancia da, en lugar de esa clave, la columna vector de la que sale, una sola vez (VQ8).*

### Estado de partida

Verificado el 2026-12-08 en el código (HEAD `f69a9ee3`), en los PRD de los ascendientes y hermanos y en los documentos
de diseño.

| Aspecto | Situación |
|---|---|
| Filtros | `eq`, `lt`, `le`, `gt`, `ge`, `in`, `is_null`, `and`, `or` y `not`; una comparación es siempre de una columna con un parámetro (CU3). No existe ni está reservado nada de `prefix`, `like`, rutas, `exists`, `any` ni `all`. |
| JSON en las consultas | Una columna JSON admite `is_null`, la proyección (incrustada tal cual en `result/1`, PE17) y `count`; cualquier otra operación falla con `type_mismatch` (CU8). No hay parámetros `json` ni vector: no tienen forma aceptada (CU5, PE17). |
| Planes | Once operadores (PE3); los intervalos solo tienen `eq`, `lower` y `upper` (PE6); `key_union` exige dos entradas o más (PE4). |
| Documentos | `query/1`, `plan/1` y `explain/1` en la versión 1.0, `execution/1.1`; `store/1`, `result/1` y `comparison/1`. |
| Texto | Intercalaciones `binary`, `ci` y `ci_ai` con su forma plegada (7.7); las claves de texto se codifican de modo que un prefijo de la forma plegada es un prefijo de la clave. No hay búsqueda por prefijo de texto ni `LIKE`. |
| JSON guardado | Texto normalizado con una cabecera; el bit del índice de navegación (D1) está reservado y nunca se escribe, así que leer una propiedad recorre el texto (7.5). Navegación por propiedades y posiciones y lectura tipada como texto, booleano, `i64`, `u64`, `f64`, `decimal`, fecha e instante (JS6, JS7). Hasta 256 MiB por valor y 128 niveles. |
| Índices | Una clave de 1 a 32 columnas de la tabla, nunca JSON ni vector (IX1, IX3); entradas de hasta 2.048 bytes (IX10); mantenimiento síncrono (IX7); un hueco reservado para la condición de un índice parcial (17.6). No hay índices multientrada ni sobre expresiones. |
| Estadísticas | Igualdad, intervalo de una columna e igualdad sobre un prefijo de índice (ST2, ST17, ST18), sobre formas plegadas (IC8); nada para prefijos de texto ni rutas; las columnas JSON no tienen estadísticas ni se leen al muestrear (JS10). |
| Banco | Cargas W1 a W35; las de sobrecoste de las consultas son W33 a W35 (CU22). No hay carga de JSON (JS13 midió con un ejemplo, sin umbral). La comparación con SQLite existe para W33 a W35. |
| Formato | La versión de formato vigente es `16`. |

## Actores

- **Desarrollador integrador**: filtra por prefijo, por patrón y por rutas de sus documentos JSON, proyecta y ordena
  por ellas, pregunta por los elementos de sus arrays y crea índices multientrada para hacerlo rápido.
- **Agente o herramienta**: genera documentos con los operandos nuevos, los valida y corrige por la ruta de sus
  errores (CS12).
- **Mantenedor**: ejecuta las pruebas, las cargas W36 y W37 y la comparación con SQLite en Windows y en Linux, y
  registra la decisión sobre D1.

## Flujo

1. La aplicación escribe una consulta con `prefix`, `like`, operandos con `path` y `read`, `exists`, `any` o `all`,
   con la API fluida o en JSON (TJ1–TJ13).
2. La prepara: Krummi la valida con los códigos de CU19 y TJ18, la normaliza (TJ12) y la planifica con las reglas de
   TJ15, TJ17 y TJ23.
3. La ejecuta con sus valores; un patrón de `like` no válido falla antes de devolver el cursor (TJ18). Lee las filas,
   con las extracciones proyectadas en su tipo (TJ13).
4. Si quiere, crea un índice multientrada sobre las propiedades de los elementos de un array (TJ16); las consultas
   con `any` se vuelven a planificar y pueden usarlo (TJ17, [invalidación](queries.prd.md#invalidación-de-las-sentencias)).
5. Pide la explicación, ve los intervalos de prefijo, el índice multientrada y la confianza de cada estimación, y puede
   preparar su plan (TJ14).

## Validaciones y mensajes

Valen las de los ascendientes y las de 17.1 y 17.2. Este PRD añade, solo de la biblioteca (los datos de cada error en
TJ18):

| Situación | Regla | Clase de error |
|---|---|---|
| Un paso de ruta que no es texto ni entero de 0 a 4.294.967.295, una ruta vacía o de más de 128 pasos | TJ5, TJ11 | Documento no válido, `invalid_path` |
| `path` o `elem` que no son una lista | TJ5, TJ11 | Documento no válido, `wrong_kind` |
| `elem` fuera de un cuantificador, junto a `col` o `path`, o un cuantificador con `col` dentro de `where` | TJ11 | Documento no válido, `misplaced_elem` |
| Un miembro que no corresponde a su objeto (`read` en un `and`, `collation` en un `read` que no es `string`) | TJ6, TJ18 | Documento no válido, `unknown_member` |
| Un elemento de `columns` sin `path` ni `read`, o sin `as`; un `exists` sin pasos | TJ7, TJ13 | Documento no válido, `missing_member` |
| `read` con un tipo que no es de TJ6; una `collation` que no existe | TJ6 | Documento no válido, `invalid_type`, `invalid_option` |
| `path` o `read` sobre una columna que no es JSON; `exists` con `read` | TJ5–TJ7 | Documento no válido, `type_mismatch` |
| `prefix` sobre algo que no es `string`, `bytes` ni una extracción `string`; `like` sobre algo que no es texto | TJ2, TJ3 | Documento no válido, `type_mismatch` |
| Una operación que el tipo de la extracción no admite (por ejemplo `lt` sobre `json`, o `sum` de un `read` de texto), o un parámetro que no casa con su operando | TJ8, TJ13 | Documento no válido, `type_mismatch` |
| Dos claves de orden con el mismo operando, o un `as` repetido | TJ13 | Documento no válido, `duplicate_name` |
| Un `prefix` o `like_prefix` de un plan sobre una columna o con un parámetro de otro tipo | TJ14 | Documento no válido, `type_mismatch` |
| Un intervalo con `prefix` o `like_prefix` junto a `lower`, `upper` o el otro, o con `eq` que cubre toda la clave | TJ14 | Documento no válido, `invalid_range` |
| Un parámetro `json` con una propiedad repetida o demasiado profundo en un documento de ejecución | TJ10 | Documento no válido, `duplicate_member` o `too_deep` |
| Una construcción de 17.3 en un documento de una versión anterior | TJ19 | Documento no válido, el código de TJ19 |
| Un patrón de `like` o `like_prefix` con `\` seguido de otro carácter o al final | TJ3, TJ18 | Valor no válido, al ejecutar o explicar con valores |
| Una escritura que deja una entrada de índice multientrada de más de 2.048 bytes | TJ16 | Tamaño no válido; la escritura no tiene efecto |
| Una definición de índice multientrada no válida (sin propiedades, más de 32 columnas, columna que no es JSON, `read` que no se ordena, única) | TJ16 | Esquema no válido |

Las extracciones nulas, las rutas que no están y los valores de otra clase nunca son un error (TJ6).

## Salida

La salida existente conserva su forma y sus bytes: los documentos de 17.1 y 17.2 se siguen escribiendo con su versión
(TJ19). Ejemplos de las formas nuevas, que fijan los documentos de referencia de la ejecución:

Una consulta sobre `pedidos(id u64, cliente string ci, doc json)` con prefijo, patrón, una ruta leída como instante y
un `any` sobre las líneas:

```json
{"krummi":"query/1.1","table":"pedidos",
 "params":[{"type":"string"},{"type":"string"},{"type":"timestamp"},{"type":"string"},{"type":"i64"}],
 "root":{"op":"project","columns":["id",{"col":"doc","path":["envio","fecha"],"read":{"type":"timestamp"},"as":"enviado"}],
  "input":{"op":"filter","predicate":{"op":"and","args":[
   {"op":"prefix","col":"cliente","value":{"param":0}},
   {"op":"like","col":"doc","path":["nota"],"read":{"type":"string","collation":"ci"},"value":{"param":1}},
   {"op":"ge","col":"doc","path":["envio","fecha"],"read":{"type":"timestamp"},"value":{"param":2}},
   {"op":"any","col":"doc","path":["lineas"],"where":{"op":"and","args":[
     {"op":"eq","elem":["producto"],"read":{"type":"string","collation":"binary"},"value":{"param":3}},
     {"op":"gt","elem":["cantidad"],"read":{"type":"i64"},"value":{"param":4}}]}}]},
   "input":{"op":"scan"}}}}
```

(Es la consulta tal como se construyó, sin normalizar, y sin espacios ni saltos de línea en la forma de Krummi, CS4; aquí se parte para leerlo.) Un parámetro `json` en un
documento de ejecución: `"args":[{"talla":"M","color":"rojo"}]`; el nulo del parámetro, `null`.

Un índice multientrada en `store/1.1`:

```json
{"name":"pedidos_lineas","id":"3f9a0c51e2b74d86","unique":false,"keys":[],
 "elements":{"col":"doc","path":["lineas"],"keys":[
   {"elem":["producto"],"read":{"type":"string","collation":"binary"},"desc":false,"nulls":"first"},
   {"elem":["cantidad"],"read":{"type":"i64"},"desc":false,"nulls":"first"}]},
 "include":[]}
```

Un intervalo de prefijo en un plan: `{"prefix":{"param":0}}`; uno con la parte literal de un patrón tras fijar una
columna: `{"eq":[{"param":1}],"like_prefix":{"param":2}}`. En la explicación, `confidence` toma los valores de PE12 con
las reglas de TJ15. Una extracción proyectada sin `read` se escribe en `result/1` como una columna `json` (PE17), y una
extracción nula, `null`.

Lecturas sin copia (D11, AC-CS10): una extracción sin `read`, y una de `string` cuya cadena no tiene escapes, apuntan a
memoria del motor, como un valor JSON de una fila; una cadena con escapes, como en JS7, y los valores de los demás
tipos de `read` son copias propias de la aplicación.

## Reutilización

- La forma plegada, sus reglas y el orden de las claves de texto de 7.7, para `prefix`, `like` y los intervalos de
  prefijo (IC2, IC3, IC7, IC8).
- La navegación y la lectura tipada de 7.5 (JS6, JS7), para las extracciones; su forma normalizada (JS4), para escribir
  los parámetros `json`.
- Los índices de 7.2 (definición, creación, mantenimiento síncrono, tamaño de las entradas, reglas de esquema) para el
  índice multientrada, y el muestreo y las estadísticas de 7.3 (ST1, ST3, ST17) para las suyas.
- El diseño del índice de navegación D1 del documento 13 y su bit reservado de la cabecera (7.5), si W37 lo pide.
- Las fases, los códigos y el objeto de error de 17.1 (CU19), los operadores, los intervalos, la validación, los
  contadores y la explicación de 17.2 (PE3–PE18), y `key_union` para quitar las filas repetidas.
- El generador de documentos de JS13 para W36 y W37, y la comparación con SQLite de CU22.

## Fuera de alcance

- Operaciones que comparan con otra intercalación que la del operando (`cs_like`, `ci_prefix`, una intercalación por
  operación) y `ILIKE`; un carácter de escape elegido por la consulta; expresiones regulares (fuera de alcance del
  padre); `like` sobre `bytes`.
- Rutas con comodines, descenso recursivo, filtros dentro de la ruta o un texto de ruta como JSONPath; contar los
  elementos de un array o leer su longitud; recorrer las propiedades de un objeto con un cuantificador; funciones que
  modifican un JSON.
- Comparar una propiedad de un elemento con una columna de la fila o con otra propiedad (17.5, CU3); referirse al
  elemento de un cuantificador exterior desde uno anidado.
- Ordenar o comparar por orden valores `json`; `min` y `max` de `json`; usar extracciones como claves de agrupación,
  de `DISTINCT` o de un join (17.8, 17.9).
- Lecturas tipadas como `i8` a `i32`, `f32`, `uuid`, `time`, `duration` y `bytes` (*Fuera de alcance* de 7.5).
- Estadísticas de rutas sin índice multientrada, leer las de un índice multientrada por la API pública, índices sobre expresiones y parciales, y otras clases de índice
  sobre JSON (invertidos): 17.6.
- Recorrer un índice multientrada con la API de las tablas (IX8).
- Un índice multientrada único, con más de un array o con arrays anidados (una ruta que atraviesa un array dentro de
  otro); usar el índice multientrada para `all`, `exists` o `is_null`.
- El índice de navegación D1 de 7.5 si W37 no lo pide (TJ20, TJ24); la forma binaria B del documento 13.
- Cambios en la estimación pública de 7.3.
- Vectores y distancias en las consultas (17.4), expresiones y comparaciones entre columnas (17.5).
- Búsqueda de texto completo (fuera de alcance del padre).

## Dejado a la implementación

- Cómo se evalúan `prefix`, `like` y las rutas, y si se pliega una vez por fila o por comparación, siempre que el
  resultado sea el de TJ2–TJ11 y el coste de `like` el de TJ3.
- Cuándo el planificador usa un intervalo de prefijo o de patrón, un índice ordinario o uno multientrada, por su
  modelo de coste (CS5), y cómo pasa de las entradas estimadas de un índice multientrada a las filas (TJ23).
- La representación interna de las entradas del índice multientrada, de su definición en el catálogo y del índice D1
  dentro de un valor JSON.
- Cómo se estima el número de entradas de un índice multientrada y sus estadísticas, con la precisión de las de 7.3.
- Los nombres de Rust de las operaciones de la API fluida y de la definición del índice multientrada (D8 del padre).

## Criterios de aceptación

Valen los de los ascendientes; AC-CS1, AC-CS2, AC-CS3, AC-CS4, AC-CS6, AC-CS7, AC-CS8, AC-CS10, AC-CS14 y AC-CS17 se
repiten con las construcciones de 17.3: AC-CS4 con crear y borrar un índice multientrada que usa un plan; AC-CS6 con
los presupuestos `nodes` y `depth` llenos de cuantificadores anidados y con `max_lookup_points` en un plan con
intervalos de prefijo; y AC-CS10 con las extracciones de [Salida](#salida).

1. **AC-TJ1** — Dadas columnas `string` `binary`, `ci` y `ci_ai` con textos con mayúsculas, acentos, `ß` y formas
   descompuestas, y una columna `bytes`, cuando se filtran con `prefix`, entonces casan exactamente los valores cuya
   forma plegada empieza por la del prefijo, con el ejemplo de TJ2; el prefijo vacío casa con todos los no nulos; un
   nulo da desconocido; y el resultado es el mismo con un plan que recorre la tabla, uno con un intervalo `prefix` de
   un índice y un prefijo de más de 2.048 bytes plegados (TJ2, TJ4, TJ14).
2. **AC-TJ2** — Dados patrones con `%`, `_`, `\%`, `\_`, `\\`, sin comodines y con varios `%`, cuando se filtra con
   `like` sobre las tres intercalaciones, entonces casa lo que dice TJ3, también `stra__e` con `Straße` en `ci`; un
   patrón con `\` seguido de otro carácter o al final falla al ejecutar con valor no válido, la ruta de la expresión,
   el patrón en `found` y el `expected` de TJ18, sin devolver cursor, aunque la tabla esté vacía; y el patrón
   `%a%a%a%a%a%a%a%a%b` sobre un texto de 100.000 `a` no da más pasos que el producto de sus longitudes, según el
   gancho de TJ22 (TJ3, TJ18).
3. **AC-TJ3** — Dados documentos JSON con objetos, arrays, `null`, números `1`, `1.0` y `1e0`, fechas e instantes con
   zona y propiedades que no están, cuando se filtran, proyectan, ordenan y agregan extracciones con cada tipo de
   `read`, entonces dan los valores de JS7, nulo donde TJ6 lo dice y ningún error; un paso sobre algo que no es objeto
   o array da no está; y la lectura tipada del cursor lee cada columna en su tipo (TJ5, TJ6, TJ13).
4. **AC-TJ4** — Dada una ruta con `null`, una que no está, un documento guardado que es `null` y una columna nula,
   cuando se filtran con `exists` y con `is_null`, entonces dan los valores de TJ7 y ninguno es desconocido.
5. **AC-TJ5** — Dados pares de valores JSON iguales por significado y distintos por texto (orden de propiedades,
   números en otra notación, escapes) y pares distintos (otro orden de array, `"1"` y `1`), cuando se comparan con `eq`
   e `in` y parámetros `json`, entonces casan los iguales y no los distintos (TJ9, TJ10).
6. **AC-TJ6** — Dados arrays con elementos que cumplen, no cumplen o dejan desconocida la condición, arrays vacíos,
   rutas que no están, valores que no son arrays y columnas nulas, cuando se filtran con `any`, `all` y sus `not`, y
   con cuantificadores anidados y condiciones que mezclan `elem` y `col`, entonces cada fila da lo que dice TJ11; y
   `any` de dos condiciones no casa con una fila que cumple cada una en un elemento distinto.
7. **AC-TJ7** — Dadas consultas con las operaciones de 17.3 en cualquier orden, con `not` y argumentos repetidos,
   cuando se validan sin ejecutar, entonces devuelven la forma normalizada y los bytes de TJ12, y dos consultas que solo
   difieren en el orden de sus argumentos dan los mismos bytes.
8. **AC-TJ8** — Dados documentos no válidos, uno por cada fila de [Validaciones y mensajes](#validaciones-y-mensajes)
   que es de un documento, cuando se preparan, entonces fallan con su clase, su código, su ruta, `expected` y `found`
   (los de TJ18 para los códigos nuevos y los de CU19 y PE7 para los demás), con la precedencia de CU19.
9. **AC-TJ9** — Dada una tabla con un índice multientrada sobre dos propiedades de los elementos de un array, con
   filas cuyos elementos repiten valores (también `Ana` y `ANA` en una propiedad `ci`), les falta una propiedad, la
   tienen de otra clase, no son objetos, o cuyo array está vacío, no está o es nulo, cuando un plan lee el índice con
   un `index_scan` sin intervalos y con intervalos sobre sus propiedades, también con `{"is_null":true}`, entonces da
   exactamente una fila por cada entrada de TJ16; cuando se insertan, actualizan y borran filas, entonces esos planes
   ven las entradas de la última versión de cada fila en la misma transacción, y los contadores de PE18 cuentan como
   escritas solo las entradas que cambian; y cuando una escritura dejaría una entrada de más de 2.048 bytes, entonces
   falla sin efecto con tamaño no válido y la transacción confirma sus otros cambios (TJ14, TJ16).
10. **AC-TJ10** — Dada una tabla de 100.000 filas con estadísticas en la que el producto buscado está en 10 filas, y
    una consulta con un `any` que acota con `eq` la primera propiedad de un índice multientrada, cuando se explica con
    valores, entonces su plan lee el índice multientrada, con confianza `"estimated"` en su `index_scan` (TJ23), y al
    ejecutarlo los contadores de PE18 dan búsquedas en ese índice; cuando se ejecuta y se compara (PE16) con la consulta de referencia, entonces el
    resultado es admisible y cada fila sale una vez; y una consulta con `all` o `not any` sobre el mismo array no lee el
    índice (TJ14, TJ17).
11. **AC-TJ11** — Dados planes con intervalos `prefix` y `like_prefix` (también con un patrón que empieza por `%`, un
    parámetro nulo y un prefijo de más de 2.048 bytes), `key_union` de una entrada e `index_scan` sobre un índice
    multientrada, cuando se preparan y se ejecutan, entonces dan lo que dice TJ14; y con un `prefix` sobre una columna
    `i64` falla con `type_mismatch`, en otro plan junto a `lower` con `invalid_range`, en otro con `cols` que el índice
    multientrada no da con `unavailable_column`, y un `plan/1` que usa un índice multientrada con
    `unsupported_version` (TJ14, TJ18).
12. **AC-TJ12** — Dadas consultas explicadas con y sin valores sobre una tabla con estadísticas, cada una con un
    predicado de una sola condición, cuando la condición es un `prefix`, un `like` sin
    comodines, con un `%` final y con otro patrón, una condición sobre una extracción, `exists`, `all` y un `any` sin
    índice multientrada, entonces la confianza de cada nodo es la de TJ15: `"estimated"` en el `prefix` y en los `like`
    estimables con valores, y `"upper_bound"`, con `est_rows` igual a las filas de su entrada, en los demás, también
    en todo `like` explicado sin valores, cuyo patrón no se conoce, en el nodo que aplica la condición (TJ15).
13. **AC-TJ13** — Dada una tabla con un índice multientrada y una columna JSON sin él, cuando se analiza, entonces una
    consulta que acota el índice se explica con `"estimated"` en su `index_scan`, y antes de analizar espera al
    muestreo como ST3; y el gancho de TJ22 muestra que el muestreo lee la columna del índice y no la otra; y estimar, leer las estadísticas o analizar esa columna JSON sigue fallando con esquema no válido (JS10,
    TJ23).
14. **AC-TJ14** — Dados documentos de 17.1 y 17.2, cuando se leen y se vuelven a escribir, entonces conservan su
    versión y sus bytes; un documento de una versión anterior con cada construcción de 17.3 falla con el código de
    TJ19; los documentos de referencia de 17.3 pasan su JSON Schema; y un almacén nuevo tiene la versión de formato
    `17` y uno `16` no se abre, con diferente formato (TJ19).
15. **AC-TJ15** — Dadas W36 y W37, cuando se ejecuta el banco completo en Windows y en Linux, entonces el informe da
    la razón de cada una frente a su operación directa y si llega a 0,80, y frente a su suelo de `string`; el informe de
    cierre registra si W37 pasa del doble de su suelo y, si pasa, las medidas de W36 y W37 con D1, el coste de escribir
    y el tamaño guardado; e incluye la comparación con SQLite y las mediciones antes y después de N11 (TJ20).
16. **AC-TJ16** — Solo si se construye D1 (TJ24): dados los documentos de las pruebas de 7.5 y de 17.3, con
    contenedores por encima y por debajo de 256 bytes, cuando se guardan y se leen, navegan, extraen, comparan y
    proyectan, entonces dan los mismos bytes y valores que sin D1; según el gancho de TJ22, llevan el índice los que
    tienen un contenedor de más de 256 bytes y caben en la fila con él, y no los demás; y el valor más grande que cabe
    en una fila (el de las pruebas de 7.5), con un contenedor de más de 256 bytes, se guarda sin índice y se lee igual.
17. **AC-TJ17** — Dados AC-CS1 y AC-CS3 con los generadores de TJ22, cuando se ejecutan, entonces todos los resultados
    son admisibles y ningún documento mutado termina en un pánico (TJ22).

## Anotaciones a otros PRD

Este PRD cambia o precisa reglas de documentos anteriores, que llevarán las anotaciones del día de su cierre (en sus
traducciones también):

- Consultas, CS3 y CS4: hay parámetros `json` (TJ10); las versiones de TJ19. CS1: los operandos de 17.3 son rutas con
  `path`, `read` y `elem`.
- Consultas, CS3 y la celda *Fija* de 17.3: los nombres de las operaciones de texto con y sin distinción de mayúsculas
  son los mismos, `prefix` y `like`, con la intercalación del operando; no hay `cs_like` (TJ4).
- Consultas de una tabla, CU3, CU4, CU5, CU6 (la forma de los valores `json`), CU7, CU8, CU9, CU10, CU12, CU14 (el
  orden de la admisión), CU20 (`store/1.1` y los índices multientrada), la forma escrita y la tabla de códigos: las operaciones, operandos, parámetros, normalización, forma escrita y códigos de TJ2–TJ13 y TJ18;
  `eq` e `in` se admiten sobre `json` (TJ8).
- Planes y explicación, PE2, PE3, PE4, PE5, PE6, PE8, PE12, PE14, PE16, PE17 (los parámetros `json` ya no siguen
  fuera), PE18, PE22 y la tabla de códigos: los intervalos
  `prefix` y `like_prefix`, `index_scan` sobre un índice multientrada, `key_union` de una entrada, las columnas de
  `top_k` con extracciones, los contadores, las estimaciones y las versiones (TJ14, TJ15, TJ18, TJ19, TJ23).
- Tablas, N7, e índices, IX1, IX2, IX3 (la columna JSON de `elements` puede estar entre las incluidas, y las claves repetidas y redundantes comparan la
  clave completa), IX6, IX7 (una
  entrada por combinación distinta), IX8 (no recorre un índice multientrada), IX9, IX10 e IX11 (los datos y el
  efecto de una entrada demasiado grande): una definición de índice puede tener una parte `elements` sobre
  una columna JSON (TJ16); una columna JSON sigue sin poder ser una columna ordinaria de la clave; un prefijo de un plan
  más largo que una clave no es un error (TJ14).
- Columnas JSON, JS10: el muestreo lee las columnas JSON que usan índices multientrada, para sus estadísticas
  (TJ23); la columna JSON sigue sin estadísticas propias. JS4 y su bit reservado: D1, si W37 lo pide (TJ20, TJ24).
  *Fuera de alcance*: la igualdad por significado, las rutas, los cuantificadores y la lectura tipada en las consultas
  los cubre 17.3; las estadísticas de rutas sin índice, 17.6.
- Estadísticas, ST1, ST3 y ST17: los índices multientrada tienen estadísticas de sus entradas, también de un prefijo de
  una columna, construidas en el mismo muestreo, que lee sus columnas JSON enteras y comprobadas (TJ23).
- Intercalación, *Fuera de alcance*: el prefijo de texto y `LIKE` los cubre 17.3 (TJ2–TJ4).
- Padre raíz, D7: la versión de formato pasa a `17` (TJ19).
- Diseño, documentos 4, 11, 13 y 14: las diferencias de TJ21.

## Referencias

- Padre: [queries.prd.md](queries.prd.md) v1.0 (CS1–CS14, reparto); raíz: [krummi.prd.md](../krummi.prd.md) (D7, D8,
  D11, G3, G6)
- Hermanos: [queries-single-table.prd.md](queries-single-table.prd.md) (CU1–CU24),
  [queries-plans-explain.prd.md](queries-plans-explain.prd.md) v1.2 (PE1–PE27),
  [queries-typed-rows.prd.md](queries-typed-rows.prd.md) (LT2, LT6), [queries-row-cursor.prd.md](queries-row-cursor.prd.md)
- Tablas: [tables.prd.md](../tables/tables.prd.md) (N5, N7, anotación del 2026-11-12),
  [tables-indexes.prd.md](../tables/tables-indexes.prd.md) (IX1–IX11),
  [tables-statistics.prd.md](../tables/tables-statistics.prd.md) (ST1–ST5, ST16–ST18),
  [tables-json.prd.md](../tables/tables-json.prd.md) (JS2, JS4–JS7, JS10, JS13),
  [tables-collation.prd.md](../tables/tables-collation.prd.md) (IC2, IC3, IC7, IC8)
- Banco: [benchmark.prd.md](../benchmark/benchmark.prd.md) (K13, N11 de las tablas)
- Diseño: [docs/design/tables/README.md](../../../design/tables/README.md) y sus documentos 4, 11, 13 (rutas,
  cuantificadores, JB3, D1) y 14 (índice multientrada, preguntas 1, 2 y 5)

## Tiempo de elaboración

Medido con el historial de la sesión de Claude Code. Si la persona tarda más de 10 min en responder, se cuentan 10 min y el resto se descarta como inactividad. Intervenciones: mensajes y respuestas de la persona después del pedido inicial.

| Sesión | Inicio | Reloj | Descartado | Activo | Agente | Persona | Intervenciones |
|---|---|---|---|---|---|---|---|
| debc9cb4 | 2026-12-08 05:11 UTC+00:00 | 1 h 7 min | 0 min | 1 h 7 min | 50 min | 17 min | 9 |

<!-- prd-time: [{"session": "debc9cb4-89de-4c8c-a7c0-751d9a157671", "start": "2026-12-08T05:11:50.320000+00:00", "wall": 4024, "discarded": 0, "agent": 2981, "human": 1043, "interventions": 9, "idle_minutes": 10}] -->
