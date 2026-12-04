# Lectura tipada de las filas de las consultas y de las proyecciones — PRD

**Versión**: 1.0
**Fecha**: 2026-11-30
**Documento padre**: [Consultas de una tabla — PRD](queries-single-table.prd.md) (v1.0)

## Objetivo y contexto

Leer cada columna de una fila del resultado de una consulta **como un tipo de Rust**, como hace el `DataReader` de .NET
con `GetInt32`, y hacerlo con la misma API en las filas que se leen con una proyección. Hay dos formas de leer, las
mismas en las dos superficies: por la posición de la columna, pidiendo el tipo en cada lectura, como
`row.get::<i64>(at)`; o con una **columna preparada** que fija la posición y el tipo una sola vez, que es lo que ya
tienen las proyecciones (PY2, PY3). Usuario: «la api idiomática algo como row.get::<i64>(at)»; «projection debería
tener el mismo api para leer las columnas»; «Las dos en las dos».

**Por qué**: hoy una fila de una consulta solo da sus columnas como un valor dinámico, que la aplicación tiene que
examinar. Es la mitad de lo que separa la consulta W34 de su operación directa, W27, que lee con columnas preparadas
de una proyección. W33 y W34 no llegan al umbral de 0,80 de CU22: dan 0,605 y 0,375
([informe de cierre de la optimización de las consultas](../../../../odd/done/queries/queries-optimization-report.md)).

Este PRD hereda todo lo de sus ascendientes ([queries-single-table.prd.md](queries-single-table.prd.md),
[queries.prd.md](queries.prd.md) y [krummi.prd.md](../krummi.prd.md)). Cambia las reglas de
[tables-projection.prd.md](../tables/tables-projection.prd.md) que no daban lectura por posición dentro de una
proyección (PY2, PY3), cómo leen sus filas las cargas W33 a W35 (CU22, PY7) y añade situaciones de uso incorrecto;
todos llevan su anotación (*Anotaciones a otros PRD*).

### Decisiones de producto

| ID | Decisión |
|---|---|
| LT1 | **Dos formas, dos superficies**: una fila de un lote del cursor (CU15) y una fila ligada a una proyección (PY3) leen cada columna de las dos formas: **por posición** (LT3, LT4) y **con una columna preparada** (LT5 para las consultas; PY2 y PY3, sin cambios, para las proyecciones). La posición empieza en 0: en una consulta, la de las columnas del resultado en el orden que describe el cursor (CU9); en una proyección, la de su lista (PY1), que no es la del esquema. En una consulta valen todas sus filas: las de la tabla, las de las entradas de un índice, las que pasaron por una ordenación, en memoria o desbordada, y la fila de los agregados; en una proyección, todas las de PY3 y su anotación de IX8. |
| LT2 | **Tipos**: los de las columnas preparadas de las proyecciones (PY2 y sus anotaciones, también JS5). Se pide el **tipo de la columna**: en una consulta, el que describe el cursor (CU9), que en un agregado es el de CU12; en una proyección, el de su columna de la tabla. La única excepción es la de PY2: una columna `string` se lee también como sus bytes, con `T` y con `Option<T>`, de las dos formas, y eso no es un tipo distinto en LT4 ni en LT5; una columna JSON se lee solo como JSON (JS5). No hay conversiones: una columna `i32` no se lee como `i64`, ni un número como texto. |
| LT3 | **Por posición, el nulo en el tipo** (usuario: «Nulo en el tipo»): pedir un tipo `T` da el valor y, si en esa fila el valor es nulo, falla (LT4); pedir `Option<T>` da `Some` con el valor o `None` si es nulo, también en una columna que no admite nulos. |
| LT4 | **Errores de la lectura por posición** (usuario: «Error, uso incorrecto»; «Datos aparte, como D8»): la lectura de una columna por posición devuelve un resultado que puede fallar con la clase **uso incorrecto**, con la primera de estas situaciones, en este orden: (1) una posición fuera de las columnas, con `T` o con `Option<T>`; (2) un tipo, con `Option` o sin él, que no es el de la columna, también si el valor es nulo en esa fila; (3) un valor nulo leído con un `T` sin `Option`. El error lleva como datos aparte, además de su mensaje (D8): en (1), la posición y el número de columnas; en (2) y (3), la columna (su nombre en el resultado, también el `as` de un agregado; en una proyección, el de la columna de la tabla), el tipo pedido y lo encontrado (el tipo de la columna en (2), nulo en (3)). No cambia la fila, el lote, el cursor ni la transacción, también en una escritura: es un error de validación pública, como los de B7, y no un uso incorrecto interno de T11; no es la lectura de un lote de CU15 que falla, así que después se leen las otras columnas y los lotes siguientes como antes. La lectura por posición no tiene un paso de preparar, así que no usa las clases ni los pánicos de las columnas preparadas de PY2, que siguen sin cambios. |
| LT5 | **Columnas preparadas de una consulta** (usuario: «De la sentencia»): se obtienen de la sentencia preparada, una vez, por posición y tipo. Obtenerla falla con **uso incorrecto** (usuario: «Uso incorrecto»), con los datos de LT4 (1) o (2), si la posición está fuera de las columnas del resultado o el tipo no es el de la columna; a diferencia de PY2, que da esquema distinto y un pánico, porque el tipo de cada columna del resultado está fijo en la sentencia y pedir otro es un fallo del programa. Leer una fila con ella da su valor o nulo, como una columna preparada de una proyección (PY3). Sirve para las filas de toda sentencia cuyo resultado tiene las mismas columnas, con los mismos nombres, tipos y orden, que la sentencia de la que se obtuvo (usuario: «Mismo resultado»): el mismo documento preparado otra vez o en otra transacción, en cualquier hilo. Dos tipos son el mismo cuando también lo son sus parámetros (precisión y escala de un `decimal`, elemento y dimensión de un vector, orden de un `uuid`, intercalación de un `string`); que la columna admita nulos no cuenta. El resultado de una sentencia es el que describe la sentencia, como el cursor (CU9): el de su enlace al prepararla, o el de la última ejecución que la volvió a enlazar (CS5, CU14). Leer con ella una fila de una sentencia con otro resultado termina con un pánico normal del hilo, como leer con una columna preparada de otra proyección (PY3); también la de su propia sentencia cuando, al volver a enlazar (CS5), su resultado cambió, como una consulta sin `project` cuya tabla ganó una columna: hay que obtenerla otra vez de la sentencia, después de la ejecución que la volvió a enlazar, como una proyección tras un cambio de esquema (PY4). Una columna preparada no cuenta como sentencia viva para cerrar el almacén (CU13). |
| LT6 | **Valores y préstamos**: leer una columna, de cualquier forma, da el mismo valor, con la misma normalización (N4, E7) y los mismos préstamos y vidas que hoy: en una consulta, los de leerla como valor dinámico (*Salida* de 17.1, con IX8 y JS5), que vive como mucho lo que su lote; en una proyección, los de su columna preparada (PY3). Leer una columna no la consume: leerla otra vez, de cualquier forma válida, da el mismo valor. |
| LT7 | **Contenido de la fila**: la lectura tipada sigue PY6 (L1, L2), también en las entradas de los índices (IX8): no comprueba el contenido de la fila. |
| LT8 | **Sin efecto en la ejecución**: leer columnas, de cualquier forma, no cambia las filas examinadas, los presupuestos ni el estado del cursor (CU15, CU16). |
| LT9 | **Lo que ya existe**: leer una columna de una consulta como valor dinámico, leer todos los valores de una fila, el número de columnas, las columnas preparadas de las proyecciones y las lecturas de columnas de las filas por nombre o posición del esquema (E11) siguen como hoy. **Anotación (2026-11-30, decisión del usuario tras R1 de la revisión de Codex del código):** la lectura con una columna preparada de una proyección sigue con la misma llamada sin el tipo escrito (`row.get(&columna)`), los mismos valores y las mismas reglas; como la misma operación lee también por posición (LT1, *Salida*), dejan de compilar la llamada con el tipo escrito (`row.get::<T>(&columna)`) y la que pasa una referencia a la referencia de la columna (esta última, sustituida por la anotación de 2026-12-01). Es una excepción a «siguen como hoy» solo en esas dos formas de escribir la llamada. **Anotación (2026-12-01, decisión del usuario tras la cuarta ronda de la revisión de Codex del código):** la llamada que pasa una referencia a la referencia de la columna vuelve a compilar, también a través de otros punteros a la columna; deja de compilar, en cambio, la que pasa otra vez la misma referencia mutable a la columna sin volver a prestarla (`row.get(columna)` dos veces con `columna` una referencia mutable; se escribe `row.get(&*columna)`). Las dos formas de la excepción son la llamada con el tipo escrito y esa. |
| LT10 | **Banco** (usuario: «Sí, con lectura tipada»): W33, W34 y W35 leen cada columna de cada fila con una columna preparada de su sentencia, y calculan la misma suma de comprobación que su referencia, con las mismas columnas. Las columnas preparadas se obtienen con la sentencia, fuera del tiempo medido como ella (CU22); a diferencia de W26 y W27, que preparan su proyección dentro del tiempo medido (PY7). Las cargas, sus datos, sus referencias y el umbral de 0,80 no cambian; no queda una variante que lea valores dinámicos. |

*Anotación del 2026-12-04 desde el cursor de una fila ([queries-row-cursor.prd.md](queries-row-cursor.prd.md)): LT1, LT4, LT6 y LT8: «una fila de un lote del
cursor» pasa a ser «la fila que presta el cursor», «el lote» y «los lotes siguientes», «el cursor» y «las filas
siguientes», y un valor prestado vive hasta la siguiente lectura del cursor (CF6). AC-LT3: un valor usado después de
la siguiente lectura del cursor no compila. AC-LT4: «Dado un lote» pasa a «Dada una fila del cursor», y «los lotes
siguientes» a «las filas siguientes». AC-LT7: «sus lotes» pasa a «sus filas». *Fuera de alcance*: «una columna entera
de un lote» pasa a «una columna entera de varias filas».*

### Estado de partida

Verificado el 2026-11-30 en el código:

| Aspecto | Situación |
|---|---|
| Filas de una consulta | Cada fila de un lote da el valor de una columna por su posición como **valor dinámico**, un valor que dice su propio tipo y que la aplicación examina para sacar el dato (nada si la posición está fuera); da también todos sus valores y su número de columnas. No hay lectura tipada ni columnas preparadas. |
| Columnas del resultado | La sentencia y el cursor las describen con su nombre, su tipo, si admiten nulos y su intercalación (CU9). |
| Proyecciones | Leen sus filas solo con columnas preparadas, que dan el valor o nulo; no leen por posición (PY2). |
| Filas de la tabla | Se leen también columna a columna, por el nombre o la posición del esquema (E11). |
| Medición | Razón consulta/directa en ciclos de Kubuntu, en `ccb401bf`: W33 0,605, W34 0,375 y W35 0,853. W33 a W35 leen sus filas como valores dinámicos. |

## Actores

- **Desarrollador integrador**: lee las filas de sus consultas y de sus proyecciones con el tipo de cada columna.
- **Mantenedor**: ejecuta las cargas W33 a W35 y la medición de CS14.

## Flujo

1. La aplicación prepara una consulta y, si quiere, obtiene de la sentencia una columna preparada por cada columna que
   va a leer (LT5); o prepara una proyección y sus columnas preparadas, como hoy (PY1, PY2).
2. Ejecuta la consulta, o lee y recorre filas, como hoy (CU14, E11, E12).
3. En cada fila lee cada columna con su columna preparada, o por posición con `T` u `Option<T>` (LT1–LT3).
4. Un error de uso incorrecto le dice la columna y el tipo; corrige el programa (LT4).

## Validaciones y mensajes

Valen las de los ascendientes. Este PRD añade estas, solo de la biblioteca:

| Situación | Clase de error |
|---|---|
| Leer por posición una posición fuera de las columnas | Uso incorrecto, con la posición y el número de columnas (LT4) |
| Leer por posición con un tipo que no es el de la columna | Uso incorrecto, con la columna, el tipo pedido y el de la columna (LT4) |
| Leer por posición un valor nulo con un tipo sin `Option` | Uso incorrecto, con la columna, el tipo pedido y nulo (LT4) |
| Obtener de una sentencia una columna preparada con una posición fuera del resultado o un tipo que no es el de la columna | Uso incorrecto, con los datos de LT4 (LT5) |
| Leer con una columna preparada de una sentencia una fila de una sentencia con otro resultado | Pánico normal del hilo, no un error (LT5) |

Ninguno cambia la fila, el cursor, la sentencia ni la transacción (LT4). Las validaciones de las columnas preparadas de
las proyecciones no cambian (PY2, PY3).

## Salida

El módulo no escribe nada en pantalla. Con las columnas `id` (`ulid`), `name` (`string`, admite nulos) y `total`
(`decimal(12, 2)`), por posición, en una consulta o en una proyección:

```rust
let id = row.get::<Ulid>(0)?;                 // el valor; error si es nulo
let name = row.get::<Option<Text>>(1)?;       // None si es nulo; el texto, sin copia
```

Y con una columna preparada de la sentencia, en una consulta:

```rust
let total = statement.column::<Decimal>(2)?;  // una vez
let value = row.get(&total);                  // Some(valor) o None
```

Leer `name` con `get::<Text>(1)` en una fila donde es nulo falla con uso incorrecto, con la columna `name`, el tipo
pedido y nulo como datos, y un mensaje como `column name is null, read as string`; `get::<i64>(2)` falla con la columna
`total`, el tipo pedido y `decimal(12, 2)`. El texto exacto lo fija la implementación (D8). Las lecturas que ya existen
no cambian su salida (LT9). El informe del banco no cambia de forma.

## Reutilización

- Las columnas preparadas de las proyecciones: sus tipos, sus valores, sus préstamos y sus reglas (PY2, PY3, PY6).
- La descripción de las columnas del resultado (CU9) y los tipos de los agregados (CU12).
- La clase uso incorrecto y los datos de los errores (D8).
- Las cargas W33 a W35, su suma de comprobación y la medición de CS14 (CU22).

## Fuera de alcance

- Leer una columna, o obtener una columna preparada, por su nombre en lugar de su posición.
- Conversiones entre tipos al leer (de `i32` a `i64`, de número a texto, de texto a número).
- Leer una fila entera de una vez en una tupla o una estructura, o una columna entera de un lote.
- Columnas preparadas con el nulo en el tipo: leen el valor o nulo, como PY3.
- Columnas preparadas de una consulta obtenidas del cursor en lugar de la sentencia.
- Quitar o cambiar la lectura como valor dinámico, las columnas preparadas de las proyecciones y las lecturas de E11
  (LT9), salvo las dos formas de escribir la llamada que anota LT9.
- La lectura tipada de las filas leídas o recorridas sin proyección (E11), de las entradas de un índice leídas por la
  aplicación (IX8) y de los valores fuera de las filas del cursor y de las filas ligadas a una proyección: la
  explicación (17.2), los documentos JSON, la línea de órdenes (módulo 12), la interfaz C y el binding C# (módulo 18).
- Leer sin copia las columnas de la clave de las entradas de los índices, los agregados o lo desbordado.
- El resto de la diferencia de W33 con W26, que es el costo fijo de cada ejecución.

## Dejado a la implementación

- Los nombres de los tipos y de los métodos en Rust, que siguen las convenciones de Rust (D8): los ejemplos de
  *Salida* son la forma, no los nombres; el texto en inglés de los mensajes y cómo se escriben los tipos en los datos
  de los errores.
- Si los parámetros del tipo (precisión y escala de un `decimal`, elemento y dimensión de un vector, orden de un
  `uuid`) cuentan al pedirlo, con la misma convención que las columnas preparadas de las proyecciones (PY2).
- Si usar una columna preparada de una sentencia con una fila de una proyección, o al revés, no compila o termina con
  un pánico; nunca da un valor.
- Cómo llega cada clase de fila al valor tipado, siempre que dé los valores de LT6 y no cambie lo de LT8.
- Cuándo se comprueba el tipo pedido por posición, siempre que falle como dice LT4.
- Cómo comprueban las pruebas que W33 a W35 leen con columnas preparadas: es un gancho de prueba, no un contrato.

## Criterios de aceptación

Valen los de los ascendientes; los de 17.1 y los de las proyecciones siguen pasando sin cambios (LT9). Este PRD añade
estos.

1. **AC-LT1** — Dada una tabla con una columna fuera de la clave de cada tipo de LT2, una que admite nulos y otra que
   no de cada uno, y una clave con columnas de los tipos que la clave admite (E5, JS1), con valores nulos y no nulos, `string` binario, `ci` y `ci_ai`, `uuid` en los dos órdenes,
   `decimal` de varias precisiones y escalas y filas guardadas con una versión anterior del esquema (N3), en una
   transacción de lectura y en una de escritura que cambió filas, cuando una consulta sin `project` la lee entera y una
   proyección con las columnas en otro orden que el esquema lee sus filas, también por un índice, y cada columna se
   lee por posición con `T` donde el valor no es nulo, con `Option<T>` en todas las filas y con una columna preparada,
   entonces cada valor es el que da leerla como valor dinámico en la consulta, y con su columna preparada (PY3) en la
   proyección, `None` donde es nulo, y cada `string` se lee también como sus bytes (LT1–LT3, LT5, LT6).
2. **AC-LT2** — Dada esa tabla, cuando la consulta lee sus filas por un índice que la cubre, con columnas incluidas,
   por una ordenación en memoria y otra que desborda a disco, y con `count`, `sum`, `avg`, `min` y `max` (también sobre
   cero filas), entonces cada columna se lee de las dos formas con el tipo que describe el cursor y da el valor
   dinámico de esa fila; `Option<u64>` sobre `count` da `Some` (LT1, LT2, LT6).
3. **AC-LT3** — Dada una fila de la tabla y una entrada de índice con columnas incluidas, con texto, bytes, un vector y
   JSON, cuando se leen de las dos formas y otra vez, entonces el texto y los bytes de la fila de la tabla y de las
   columnas incluidas de la entrada señalan la misma memoria que leerlos como valor dinámico; los de la clave de la
   entrada, de un agregado y de lo desbordado son iguales a los del valor dinámico y no señalan la página; un valor de una consulta no compila si se usa después de su lote; y una fila copiada de una proyección da
   sus valores en una copia que vive más que ella (LT6).
4. **AC-LT4** — Dado un lote y una fila ligada a una proyección, cuando se lee por posición una posición igual al
   número de columnas (con `T` y con `Option<T>`), cada columna con un tipo de otra clase (también una `i32` como `i64`,
   una JSON como texto y un `bytes` como texto), con `T` y con `Option` de otro tipo sobre un valor nulo, y un valor
   nulo con `T`, entonces cada lectura falla con uso incorrecto, la que corresponde por el orden de LT4, con la
   posición y el número de columnas en (1), el nombre de la columna, el tipo pedido y el de la columna en (2), y el
   nombre de la columna y nulo como lo encontrado en (3); un `string` leído como sus bytes no falla; y después las
   demás columnas de esa fila y los lotes siguientes se leen bien, y la transacción, también una escritura, confirma
   (LT4).
5. **AC-LT5** — Dada una sentencia sin `project`, otra con `project` y `bind` y otra con agregados, cuando se obtiene
   una columna preparada con una posición fuera del resultado y con otro tipo, entonces falla con uso incorrecto y los
   datos de LT4; cuando se obtiene bien, entonces lee las filas de dos ejecuciones de su sentencia y de la misma
   consulta preparada otra vez en otra transacción, y la transacción confirma; y cuando se lee con ella una fila de una
   sentencia con otro resultado (otra columna, otro orden u otro `decimal` en una posición), o, en la sentencia sin
   `project`, una fila de la ejecución que la volvió a enlazar después de que su tabla ganara una columna, entonces
   termina con un pánico (LT5).
6. **AC-LT6** — Dada una fila mal formada con un texto que no es UTF-8, cuando se lee como texto de cualquier forma,
   entonces termina con un pánico, y como sus bytes los devuelve tal cual (LT7).
7. **AC-LT7** — Dada una ejecución, cuando se leen todas las columnas de todas sus filas de las dos formas, entonces
   sus filas examinadas, sus lotes y su final son los mismos que sin leerlas (LT8).
8. **AC-LT8** — Dadas W33, W34 y W35 en la ejecución reducida del banco, entonces leen con columnas preparadas y su
   suma de comprobación es la de su referencia; su medición con la regla de N11, en Windows y en Linux, no muestra
   regresión en W1 a W32, y el informe de cierre da sus razones antes y después; el umbral de 0,80 no es condición para
   cerrar (K13) (LT10, CS14).

## Anotaciones a otros PRD

Este PRD precisa reglas de documentos anteriores, que llevan la anotación del 2026-11-30 (en sus traducciones también):

- Proyecciones, PY2, PY3, *Validaciones y mensajes* y *Fuera de alcance* («No hay lectura por posición dentro de la
  proyección»; «se lee columna a columna con las columnas preparadas»; «Leer por posición dentro de la proyección, sin
  columnas preparadas»): una fila ligada a una proyección se lee también por posición, con el nulo en el tipo y los
  errores de uso incorrecto de LT3 y LT4; las columnas preparadas no cambian.
- Proyecciones, PY7, y banco, K7: W33 a W35 leen sus filas con columnas preparadas de su sentencia, obtenidas fuera del
  tiempo medido con la sentencia (LT10).
- Consultas de una tabla, CU15 y *Salida*: las filas de un lote se leen también como tipos de Rust, por posición o con
  columnas preparadas de la sentencia (LT1–LT6).
- Consultas de una tabla, *Validaciones y mensajes*: las situaciones de uso incorrecto de este PRD (LT4, LT5).
- Consultas de una tabla, CU22: W33 a W35 leen sus filas con columnas preparadas de su sentencia (LT10).
- Consultas de una tabla, CU9: la sentencia describe también las columnas de su resultado, como el cursor, con el
  resultado de su último enlace (LT5).
- Árboles, B7, y transacciones, T11: los usos incorrectos de la lectura tipada son errores de validación pública, que no
  invalidan la transacción (LT4, LT5).

## Referencias

- Padre: [queries-single-table.prd.md](queries-single-table.prd.md) v1.0 (CU9, CU12, CU13, CU15, CU16, CU22,
  *Salida*); [queries.prd.md](queries.prd.md) v1.0 (CS5, CS14); raíz: [krummi.prd.md](../krummi.prd.md) (D8)
- Tablas: [tables.prd.md](../tables/tables.prd.md) (N3, N4), [tables-schema.prd.md](../tables/tables-schema.prd.md)
  (E5, E7, E11), [tables-row-reads.prd.md](../tables/tables-row-reads.prd.md) (L1, L2),
  [tables-projection.prd.md](../tables/tables-projection.prd.md) (PY1–PY7),
  [tables-indexes.prd.md](../tables/tables-indexes.prd.md) (IX8), [tables-json.prd.md](../tables/tables-json.prd.md)
  (JS1, JS5)
- Árboles: [trees.prd.md](../trees/trees.prd.md) (B7); transacciones:
  [transactions.prd.md](../transactions/transactions.prd.md) (T11)
- Banco: [benchmark.prd.md](../benchmark/benchmark.prd.md) (K7, K13)
- Medición: [queries-optimization-report.md](../../../../odd/done/queries/queries-optimization-report.md) y el análisis
  de Codex [2026-11-30-code.md](../../../reviews/queries-optimization/2026-11-30-code.md)
