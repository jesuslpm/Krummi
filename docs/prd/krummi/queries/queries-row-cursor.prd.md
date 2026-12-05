# Cursor de una fila de las consultas — PRD

**Versión**: 1.0
**Fecha**: 2026-12-04
**Documento padre**: [Consultas de una tabla — PRD](queries-single-table.prd.md) (v1.0)

## Objetivo y contexto

El cursor de una consulta deja de devolver las filas **por lotes** y pasa a **prestar una fila cada vez**, como
`sqlite3_step` de SQLite o el `DataReader` de .NET: cada lectura avanza a la fila siguiente y la presta; al avanzar
otra vez, la fila anterior ya no se puede leer. Usuario: «deberíamos quitar el modelo de lotes y seguir el modelo del
acceso directo que presta una fila y la pisa con la siguiente. Una vez que pasamos a la siguiente fila la fila
anterior ya no se puede leer, como un cursor»; «lo de los lotes no deberían haber estado nunca, es como un cursor
"gordo"».

**Por qué**: mantener un lote de filas que se pueden leer todas a la vez es lo que más separa la consulta W34 de su
operación directa, W27, que presta una sola fila: alrededor del 42 % de lo que la consulta gasta de más, según el
[análisis de rendimiento de Codex](../../../reviews/queries-performance/2026-12-03-code.md). W34 da 0,51 de W27 y no
llega al umbral de 0,80 de CU22 ([informe de cierre](../../../../odd/done/queries/queries-performance-report.md)); por
K13 del banco, ese incumplimiento se trata en cambios aparte como este. La razón por la que se eligieron los lotes,
que un cursor por lotes cuesta poco más que uno de una fila (documento de diseño 4), no se cumplió en la medición.

Este PRD hereda todo lo de sus ascendientes ([queries-single-table.prd.md](queries-single-table.prd.md),
[queries.prd.md](queries.prd.md) y [krummi.prd.md](../krummi.prd.md)). Cambia reglas de su padre (CU15, CU16, CU24,
*Flujo*, *Validaciones y mensajes*, AC-CU11 y su anotación del 2026-11-30), de las consultas (la definición de cursor,
*Flujo*, *Salida* y la fila de 17.2 del reparto) y de la lectura tipada (LT1, LT4, LT6, LT8, sus criterios y *Fuera de
alcance*); todos llevan su anotación (*Anotaciones a otros PRD*).

### Decisiones de producto

| ID | Decisión |
|---|---|
| CF1 | **Una fila cada vez**: cada lectura del cursor avanza a la fila siguiente de la ejecución y la presta, o dice que terminó. La fila prestada se lee, columna a columna y tantas veces como haga falta, hasta la siguiente lectura del cursor; desde entonces ya no se puede leer. La aplicación puede dejar una fila sin leer sus columnas. Mientras una fila está prestada, el cursor no se usa para nada más: describir sus columnas (CU9) y saber las filas examinadas se hace antes de la lectura o después de terminar con la fila. En Rust, el código que lee una fila, o usa un valor prestado de ella (CF6), después de la siguiente lectura del cursor, o que usa el cursor mientras la fila está prestada, no compila. Sustituye a los lotes de CU15. |
| CF2 | **Final y errores** (CU15, por filas): el final lo dice una lectura sin fila; después, cada lectura vuelve a decir que terminó. Los errores de la ejecución aparecen en la lectura que avanza; la lectura que falla no presta ninguna fila, y las filas que se prestaron antes eran válidas. Después de un error o de una cancelación, cada lectura falla con uso incorrecto. Un error de una lectura tipada de una columna (LT4) no es un error de la ejecución y no cambia el cursor. Soltar el cursor sin leerlo entero termina la ejecución (CS9). |
| CF3 | **Sin lectura anticipada**: para prestar una fila, la ejecución examina solo las filas y las entradas que necesita para llegar a ella (CU16); una ordenación o un agregado necesitan antes todas las suyas, como hoy. La lectura que dice que terminó porque se alcanzó el `limit` no examina nada más. |
| CF4 | **Límites y cancelación** (cambia CU16; usuario: «Cancelación en cada lectura»): antes del final, la cancelación se comprueba en cada lectura del cursor; el tiempo, en la primera lectura y cada 1.024 filas que la ejecución examina o que su ordenación mueve, como hoy, así que una ejecución lo nota como mucho 1.024 filas después. Los presupuestos no cambian: el de filas examinadas falla en la fila que lo pasa, y los de memoria y desbordamiento, en la reserva que los pasaría, con la ordenación desbordando antes de pasar el de memoria; al fallar uno, la cancelación y el tiempo se comprueban antes, con la precedencia de CU16. Después del final, cancelar no hace nada y el tiempo no cuenta, como hoy (CU16). Comprobar el tiempo lee el reloj, y hacerlo en cada fila le costaría a W34 alrededor de un 18 %. |
| CF5 | **Sin lotes en la API**: desaparecen la lectura por lotes, el lote y el tamaño de lote de las opciones de ejecución, con su intervalo de 1 a 65.536, su valor por defecto de 256 y la situación de opciones no válidas que lo comprobaba; no queda una forma antigua ni un periodo de transición. El documento de ejecución (`execution/1`) y su JSON Schema no lo tenían y no cambian. Las demás opciones de ejecución y sus validaciones, en el orden de CU14, siguen igual. |
| CF6 | **Lectura de las columnas**: la fila prestada se lee como hoy se lee una fila de un lote: su número de columnas, el valor de una columna por posición como valor dinámico, todos sus valores, y la lectura tipada por posición y con columnas preparadas (LT1–LT8), con los mismos valores, la misma normalización y las mismas clases de error. Un **valor prestado** de la fila se puede usar hasta la siguiente lectura del cursor, en lugar de hasta la siguiente lectura de lotes; para guardarlo más tiempo, la aplicación hace su copia, como hoy. Son valores prestados los mismos que hoy viven lo que su lote: el valor dinámico de una columna y todos los valores de la fila, de cualquier columna, también de un agregado o de lo que pasó por un desbordamiento; y, en la lectura tipada, el texto, los bytes, los vectores y el JSON, que no se copian (*Salida* de 17.1). Los demás valores de la lectura tipada (números, booleanos, fechas, identificadores y los otros tipos de tamaño fijo) son copias de la aplicación, como hoy (D11 del padre raíz), y no dependen de la fila ni del cursor. |
| CF7 | **Lo que no cambia**: qué filas da una ejecución y en qué orden, también con `limit` y `offset`; las columnas que describe el cursor (CU9); qué cuenta como fila examinada (CU16); la ordenación y su desbordamiento, con lo que cuentan en el presupuesto de memoria; los agregados, las uniones y las intersecciones; los presupuestos y el testigo de cancelación; las ejecuciones en una transacción de escritura y que un cursor no sobreviva a un cambio de su propia transacción (CS5, CU18). |
| CF8 | **Interfaz C y C# (módulo 18) y diseño**: el cursor de consultas del módulo 18 también presta una fila cada vez, con estas reglas, y no tiene lectura por lotes. Es una diferencia con la decisión 7 del documento de diseño 6 y con el cursor por lotes de los documentos 4, 8 y 11 y del README del diseño, como las de CU24; la ejecución lo anota en esos documentos. La explicación de 17.2 da por operador las filas, el tiempo, la memoria y el desbordamiento, sin lotes. |
| CF9 | **Banco**: W33, W34 y W35 leen sus filas una a una con columnas preparadas de su sentencia (LT10), hasta el final del cursor, y calculan la misma suma de comprobación que su referencia. Sus cargas, sus datos, sus cantidades (también las de la ejecución reducida), sus referencias y el umbral de 0,80 de CU22 no cambian. |

*Anotación del 2026-12-05 desde la ejecución queries-planner-io (revisión de Codex, R2; usuario: «Excepción para pistas»): CF3 admite que un recorrido por un índice lento lea hasta 64 entradas por delante de su fila solo para pedir al sistema las páginas de sus próximas filas. Esas entradas no cuentan entre las examinadas (CU16) ni se prestan; si entre ellas hay una página dañada, se ignora, y la ejecución falla solo si llega a esa fila. Una escritura no mira nada por adelantado.*

### Estado de partida

Verificado el 2026-12-04 en el código y en los documentos:

| Aspecto | Situación |
|---|---|
| Cursor | Devuelve las filas por lotes: cada lectura da un lote de hasta el tamaño pedido, que se lee entero hasta la siguiente lectura; un lote vacío es el final (CU15). Describe sus columnas y cuenta las filas examinadas. |
| Tamaño de lote | Una opción de ejecución de Rust, de 1 a 65.536 y 256 por defecto; fuera del intervalo falla con opciones no válidas («a batch of N rows is outside 1 to 65536»). No está en `execution/1` ni en su JSON Schema. La guía de errores la documenta. |
| Errores y final | La lectura que falla no devuelve filas; después de un error o una cancelación, uso incorrecto («the cursor failed or was cancelled»); después del final, lotes vacíos. |
| Límites y cancelación | Se comprueban al empezar cada lote y cada 1.024 unidades de trabajo (CU16). Las filas de un lote no cuentan en el presupuesto de memoria; la ordenación y las claves de las uniones e intersecciones, sí. |
| Lectura tipada | Los valores de una fila de un lote viven lo que su lote; una prueba de compilación comprueba que un valor usado después de la siguiente lectura no compila (AC-LT3). |
| Consumidores | La API de Rust, la guía de las consultas (con sus ejemplos, que se ejecutan como pruebas), la guía de los errores, las pruebas de las consultas, el banco (W33–W35) y el ejemplo de medición. La interfaz C y C# y la explicación de 17.2 no existen todavía. |
| Diseño | Los documentos 4, 6, 8 y 11 y el README del diseño describen el cursor por lotes; el 6 dice que su primer borrador proponía una fila por llamada y que ganó el cursor por lotes del 4. |
| Medición | Razón consulta/directa en ciclos de Kubuntu, al cierre de la mejora del rendimiento de las consultas: W33 ≈ 0,62, W34 ≈ 0,51 y W35 ≈ 0,89. |

## Actores

- **Desarrollador integrador**: lee las filas de sus consultas una a una.
- **Mantenedor**: ejecuta las cargas W33 a W35 y la medición de CS14.

## Flujo

1. La aplicación prepara y ejecuta una consulta como hoy (CU14, CU16), sin tamaño de lote.
2. Lee el cursor: cada lectura le presta la fila siguiente, que lee columna a columna (CF1, CF6).
3. Cuando una lectura no da fila, la ejecución terminó; si falla, corrige o reintenta (CF2).
4. Si hace falta, cancela desde otro hilo; la siguiente lectura lo nota (CF4).

## Validaciones y mensajes

Valen las de los ascendientes, con este cambio:

| Situación | Regla | Mensaje |
|---|---|---|
| Un tamaño de lote fuera de 1 a 65.536 | Desaparece: ya no hay tamaño de lote (CF5) | — |
| Leer una fila, o usar un valor prestado de ella, después de la siguiente lectura del cursor; usar el cursor mientras una fila está prestada | No compila (CF1, CF6) | El del compilador |
| Leer el cursor después de un error o de una cancelación | Uso incorrecto, como hoy (CF2) | «the cursor failed or was cancelled» |

## Salida

El módulo no escribe nada en pantalla. Leer las filas de una consulta, en Rust, con columnas preparadas de su sentencia
(LT5) y por posición (LT3):

```rust
let id = statement.column::<Ulid>(0)?;
let mut cursor = statement.execute(&tx, &args, ExecuteOptions::default())?;
while let Some(row) = cursor.next()? {
    let id = row.get(&id).expect("not null");
    let total = row.get::<Option<Decimal>>(1)?;
    // `row` and the values borrowed from it are usable until the next `cursor.next()`;
    // `id` and `total` are the application's own copies.
}
```

Los nombres de las operaciones son orientativos (*Dejado a la implementación*). Los valores siguen *Salida* de 17.1:
sin copia los de `string`, `bytes`, vector y JSON leídos de una fila, y en una copia propia de la ejecución los de las
claves de las entradas de índice, los agregados y lo que pasó por un desbordamiento; los valores prestados se usan
hasta la siguiente lectura del cursor (CF6).

## Reutilización

- Las ejecuciones, sus fuentes de filas, la ordenación, los agregados, las uniones y las intersecciones, que ya
  producen una fila cada vez.
- La lectura de las columnas de una fila del cursor y la lectura tipada (LT1–LT8).
- El préstamo de una sola fila que ya usan las lecturas directas de las tablas (W27).

## Fuera de alcance

- Leer varias filas a la vez, o guardar una fila entera en una copia propia con una sola operación.
- Recorrer el cursor con el bucle `for` de Rust o con adaptadores de iteradores.
- Que el motor lea filas por adelantado o las guarde en un búfer interno (CF3 lo impide).
- La interfaz C y C# en sí (módulo 18): este PRD solo fija la forma de su cursor (CF8).
- La explicación de 17.2 en sí: este PRD solo quita los lotes de lo que dará (CF8).
- Cambiar el umbral de 0,80 de CU22 o las cargas del banco.
- La ejecución acotada a un número de filas de CS12, que es de 17.2.

## Dejado a la implementación

- Los nombres de las operaciones del cursor y de su fila.
- Cómo se consigue que no compile el código de CF1.

## Criterios de aceptación

Valen los de los ascendientes, con las filas en lugar de los lotes (*Anotaciones a otros PRD*). Este PRD añade estos:

1. **AC-CF1** — Dadas las 10.000 consultas generadas de AC-CS1 (CU23) y, además, consultas por la clave primaria, por
   un índice, por un índice que las cubre, por una unión y una intersección de índices, por un recorrido completo, con
   `limit` y `offset`, con una ordenación en memoria y desbordada a disco y con agregados, en una transacción de
   lectura y en una de escritura después de escribir en la tabla, cuando se leen fila a fila, entonces su resultado es
   admisible frente a su referencia con la regla de AC-CS1 y CS7, y, en las consultas cuyo resultado está determinado
   (con una ordenación total), da las mismas filas, en el mismo orden y con los mismos valores; y después del final
   cada lectura vuelve a decir que terminó (CF1, CF2, CF7).
2. **AC-CF2** — Dado un cursor, cuando el código lee una fila, o usa un valor prestado de ella (un valor dinámico,
   también de un agregado; un texto leído por posición o con una columna preparada), después de la siguiente lectura
   del cursor, o usa el cursor mientras la fila está prestada, entonces no compila; leer la fila antes, todas las
   veces que haga falta, compila y da los mismos valores; y un número leído con la lectura tipada se usa después de
   avanzar y de soltar el cursor (CF1, CF6).
3. **AC-CF3** — Dada una consulta por un intervalo de la clave primaria sin filtro residual, `limit` ni `offset`, sobre
   un intervalo con al menos k+1 filas, cuando su presupuesto de filas examinadas es k, un error del almacén se inyecta al leer la fila k+1 o el testigo se cancela entre las
   lecturas de las filas k y k+1, entonces las k filas anteriores se leyeron con sus valores, la lectura k+1 falla
   (límite superado, el error del almacén o cancelada) sin prestar fila, y cada lectura posterior falla con uso
   incorrecto; con un presupuesto de desbordamiento que una ordenación no puede respetar, la ejecución falla con
   límite superado y no presta ninguna fila; con un tiempo que vence durante la lectura, la lectura que falla es como mucho
   1.024 filas examinadas posterior al vencimiento; cancelar después del final no cambia nada; y soltar un cursor sin
   leerlo entero borra su desbordamiento (CF2, CF4).
4. **AC-CF4** — Dada una consulta por un intervalo de la clave primaria sin filtro residual ni `offset`, con `limit` n,
   sobre un intervalo con al menos n filas, cuando se termina con su fila k (1 ≤ k ≤ n) y antes de la siguiente
   lectura se leen las filas examinadas, entonces son k; y después de la lectura que dice que terminó, n. Por un índice
   que no la cubre, sobre valores distintos, en las mismas condiciones, son 2·k (CF3).
5. **AC-CF5** — Dado un programa que da un tamaño de lote al ejecutar, o que lee el cursor por lotes, entonces no
   compila; y la guía de las consultas, la de los errores y sus ejemplos leen las filas una a una y no nombran lotes
   (CF5).
6. **AC-CF6** — Dadas W33, W34 y W35, cuando se ejecutan, entonces dan la misma suma de comprobación que su
   referencia; y medidas en ciclos en Kubuntu y con N11 en Windows y Kubuntu contra el último commit con lotes, en la
   misma sesión, ninguna es más lenta que esa base según la regla de N11, y el informe de cierre dice cuánto sube su
   razón consulta/directa y si alguna llega al umbral de 0,80 de CU22 (CF9; K13 si sigue sin llegar).

## Anotaciones a otros PRD

Este PRD cambia reglas de documentos anteriores, que llevan la anotación del 2026-12-04 (en sus traducciones también):

- Consultas de una tabla, CU15: el cursor presta una fila cada vez (CF1, CF2). CU16: sin tamaño de lote, y la
  cancelación se comprueba en cada lectura (CF4, CF5). CU24: las diferencias con el diseño de CF8. *Flujo*, paso 4, y
  *Validaciones y mensajes*: sin lotes ni tamaño de lote. AC-CU11: se lee fila a fila, sin los lotes de 1, 256 y
  65.536 ni los tamaños 0 y 65.537 (AC-CF1, AC-CF3, AC-CF5). Su anotación del 2026-11-30: las filas que se leen como
  tipos de Rust son las que presta el cursor.
- Consultas, definición de cursor, *Flujo*, paso 3, y *Salida*: la aplicación lee el cursor fila a fila (CF1). Fila
  de 17.2 del reparto: la explicación no da lotes por operador (CF8).
- Lectura tipada, LT1, LT4, LT6 y LT8: «una fila de un lote del cursor» pasa a ser «la fila que presta el cursor»,
  «el lote» y «los lotes siguientes», «el cursor» y «las filas siguientes», y un valor vive hasta la siguiente lectura
  del cursor (CF6). AC-LT3: un valor usado después de la siguiente lectura del cursor no compila. AC-LT4: «Dado un
  lote» pasa a «Dada una fila del cursor», y «los lotes siguientes» a «las filas siguientes». AC-LT7: «sus lotes» pasa
  a «sus filas». *Fuera de alcance*: «una columna entera de un lote» pasa a «una columna entera de varias filas».

## Referencias

- Padre: [queries-single-table.prd.md](queries-single-table.prd.md) v1.0 (CU9, CU14, CU15, CU16, CU18, CU22, CU23,
  CU24, AC-CU11); [queries.prd.md](queries.prd.md) v1.0 (CS5, CS9, CS12, CS14, 17.2); raíz:
  [krummi.prd.md](../krummi.prd.md)
- Lectura tipada: [queries-typed-rows.prd.md](queries-typed-rows.prd.md) (LT1–LT10)
- Banco: [benchmark.prd.md](../benchmark/benchmark.prd.md) (K13); N11 de las tablas
- Medición: [análisis de Codex](../../../reviews/queries-performance/2026-12-03-code.md),
  [informe de cierre de queries-performance](../../../../odd/done/queries/queries-performance-report.md)
- Diseño: [docs/design/tables/](../../../design/tables/README.md) documentos 4, 6, 8 y 11
