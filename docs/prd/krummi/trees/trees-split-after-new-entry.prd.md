# División de hojas después de la entrada nueva — PRD

**Versión**: 1.0
**Fecha**: 2026-11-28
**Documento padre**: [Árboles B+ de Krummi — PRD](trees.prd.md) (v1.0)
**Estado**: posible mejora futura, aparcada sin plan de implementación. Ha pasado la revisión cruzada con Codex y no
autoriza ninguna implementación; mientras no se implemente, la política de división de las hojas sigue siendo la de hoy.

## Objetivo y contexto

Llenar las hojas de los árboles normales cuando las claves llegan en **series ascendentes intercaladas**: varias
secuencias de claves crecientes que se insertan por turnos, cada una en su propia zona del árbol. Es lo que hacen,
por ejemplo, un índice secundario sobre (cliente, fecha) cuando cada cliente añade registros con fechas crecientes,
una tabla con clave (inquilino, contador) o varios productores que escriben cada uno con su propio contador.

Hoy esas cargas dejan las hojas **a medio llenar**. Una hoja que se llena con el final de una serie y el principio
de la siguiente recibe la entrada nueva entre las dos, así que no se aplica la división para claves en orden (la
entrada nueva no es la última de la hoja) y la hoja se divide equilibrando los bytes de las dos mitades. La serie
sigue en la mitad derecha, que vuelve a contener el principio de la serie siguiente, y la mitad izquierda ya no
recibe nada: cada división deja atrás una hoja medio vacía.

Este cambio hace que, en ese caso, la hoja se divida **justo después de la entrada nueva**: la hoja de la izquierda
queda llena con la serie hasta la entrada nueva, y la de la derecha empieza con la serie siguiente. Las entradas
siguientes de la serie caen al final de la hoja izquierda y siguen con la división para claves en orden que ya
existe. Es lo que hace PostgreSQL en sus índices (división después del elemento nuevo).

**Por qué**: en el experimento que llevó a este PRD (Linux, 1 millón de entradas de 100 bytes, mediana de tres
rondas), 16 series intercaladas ocuparon 29.538 páginas frente a 15.211 de las mismas entradas en orden de clave;
con la división después de la entrada nueva, 15.252 (−48 %), con un 23 % menos de tiempo para guardarlas y unos
recorridos un 40 % más rápidos. Con 1.000 series, −46 % de páginas y un 18 % menos de tiempo. En las cargas al azar
(claves de 16 y de 64 bytes, valores de 100 bytes a 3 KiB) dio exactamente las mismas páginas y las mismas
divisiones que hoy.

**Por qué ahora**: las tablas con índices secundarios (módulo 7) ya se apoyan en los árboles normales, y un índice
cuya clave empieza por una columna de agrupación seguida de otra creciente es una de sus cargas habituales.

Este PRD es un cambio del módulo de árboles fuera de su reparto en PRD hijos (B2): no es uno de ellos ni cuenta para
el cierre del módulo. Fija un caso de la política de división de las hojas, que el padre deja a la implementación; el
resto de esa política sigue dejado a la implementación. Lo que precisa reglas anteriores está declarado en sus
decisiones y anotado en los documentos afectados (ver [Anotaciones a otros PRD](#anotaciones-a-otros-prd)).

### Decisiones de producto

| ID | Decisión |
|---|---|
| Z1 | **Cuándo se divide después de la entrada nueva**: se guarda una entrada cuya clave el árbol no tiene en ese momento de la escritura, al guardar o al añadir, también si se quitó antes en la misma escritura. Si la entrada no cabe en su hoja, cae entre dos entradas de esa hoja y **continúa la serie** de la anterior (Z2), entonces la hoja se divide justo después de la entrada nueva: la hoja se queda con sus entradas hasta la nueva, incluida, y una hoja nueva a su derecha recibe las siguientes. Ninguna de las dos tiene un mínimo de llenado. Si esa parte izquierda no cabe en una hoja vacía, contando los bytes de sus entradas, la hoja se divide con la política vigente (Z3); pasa cuando la entrada nueva ocupa más que las que pasarían a la derecha y el sitio libre que tenía la hoja. Una entrada nueva cuyo valor se guarda fuera de su hoja sigue esta regla como cualquier otra: lo que decide es su clave. |
| Z2 | **Qué es continuar la serie** (la regla que midió el experimento): sean *a* el número de bytes iniciales que la clave nueva comparte con la clave de la entrada anterior de la hoja y *b* el que comparte con la de la entrada siguiente; la entrada nueva continúa la serie cuando *a* es al menos *b* + 4. Las claves son las que guarda el árbol: en una tabla, la clave de su árbol de filas o la de la entrada del índice, con la clave primaria al final; en un subárbol de un árbol multivalor, los valores. Es lo que pasa con la clave de una serie frente a la primera de la serie siguiente, y lo que no pasa con claves al azar, cuya división no cambia. Una clave de menos de 4 bytes nunca la cumple. |
| Z3 | **Las demás divisiones siguen la política vigente**, que sigue dejada a la implementación (padre). Son estas: una entrada nueva detrás de la última de su hoja, que hoy usa la división para claves en orden; una entrada nueva delante de la primera de su hoja; una que no continúa la serie; una que la continúa pero cuya parte izquierda no cabe (Z1); y todo cambio del valor de una clave que ya existe, también cuando un árbol multivalor añade un valor a una clave existente o un valor pasa a guardarse fuera de su hoja. Las cuatro últimas usan hoy la división que equilibra los bytes de las dos mitades. Las ramas y las fusiones no cambian. |
| Z4 | **Dónde vale**: en las hojas de los árboles normales, también cuando el árbol es una sola hoja, y de todo lo que se apoya en ellos: el catálogo, los árboles multivalor (el árbol de sus claves y el subárbol de cada clave, cuyas claves son los valores) y las tablas, con su árbol de filas y sus índices. No vale en los árboles de tamaño fijo, que tienen su propia división. Las ramas guardan otras claves de separación, porque las hojas se cortan en otro sitio, y eso se acepta. Una hoja nueva que queda por debajo de un cuarto de página tras el corte no se fusiona por eso, como hoy tras una división para claves en orden; las fusiones siguen siendo las de hoy en cada escritura posterior de la hoja, al añadir, cambiar o quitar entradas. |
| Z5 | **Qué cambia y qué no**: las operaciones devuelven lo mismo y fallan con las mismas clases de error; valen sin cambios las garantías de orden, de instantáneas y de caídas (AC-B7, AC-B17, AC-B18). Cambia dónde se corta una hoja en el caso de Z1 y, con ello, las páginas en uso que da la información del almacén (P12), en disco y en modo temporal, las páginas que modifica una escritura y lo que ocupa en el diario (la hoja que se corta se reescribe, mientras que la división para claves en orden la deja como está), y el punto en que una escritura cerca del tamaño máximo o del disco lleno (P10, G7) falla o deja de fallar. Las hojas ya guardadas no se reorganizan: un almacén existente cambia solo en las hojas que se dividen después del cambio. |
| Z6 | **Formato** (B12): el cambio es compatible. Las páginas que escribe tienen la misma organización que hoy, así que un motor anterior lee y modifica sin riesgo un almacén escrito con el cambio, y el motor nuevo abre uno escrito antes. La versión de formato sigue siendo `16`. |
| Z7 | **Medición** (B12, sin umbral por D5): reproducible, se ejecuta a mano en Windows y en Linux, fuera de la integración continua y de las pruebas normales. Compara el motor antes y después del cambio en el mismo equipo, en almacenes en disco con confirmación durable, escrituras de 1.000 entradas, 1 millón de entradas y semillas fijas. Cargas: valores de 100 bytes con claves de 16 bytes al azar; las mismas en orden de clave; en 16 y en 1.000 series (8 bytes del número de serie y 8 de un contador creciente, una entrada de cada serie por turno); y en 1.000 grupos (8 bytes de grupo y 8 al azar), con las entradas en orden al azar; claves de 64 bytes al azar con valores de 8 bytes; y, como excepción al número de entradas y al tamaño de las escrituras, 128 MiB de valores de 1, 2 y 3 KiB con claves de 16 bytes al azar, en escrituras de 16 MiB. Para cada una informa el tiempo de guardarla y las páginas en uso; tras reabrir, el tiempo de leer todas las claves en un orden al azar de semilla fija y el de recorrer el árbol; y el tiempo y las páginas en uso tras quitar la mitad de las claves al azar. El informe de cierre incluye sus resultados, también si alguna carga empeora. |

### Estado de partida

Verificado el 2026-11-28 en el código:

| Aspecto | Situación |
|---|---|
| División de las hojas de los árboles normales | En dos. Si la entrada nueva va detrás de la última de su hoja, en cualquier hoja del árbol, la hoja no cambia y la hoja nueva empieza con la entrada nueva; si no, se corta equilibrando los bytes de las dos mitades. |
| División de las ramas | La misma regla para una entrada detrás de la última; si no, equilibrando los bytes. |
| Fusiones | Una hoja o rama por debajo de un cuarto de página se fusiona con una vecina cuando las dos caben en una página. |
| Árboles de tamaño fijo | División propia, por número de entradas, con la misma regla para una entrada detrás de la última. |
| Series intercaladas | Dejan las hojas a medio llenar: casi el doble de páginas que en orden de clave (*Por qué*). |
| Experimento | Un prototipo con la regla de Z2 se midió en Linux y pasó las pruebas de los árboles y las de las tablas; no comprobaba si la parte izquierda cabe en una página (Z1), un caso que sus cargas no alcanzaban. |

## Actores

- **Desarrollador integrador**: guarda y lee árboles y tablas como hasta ahora; no cambia nada de lo que usa. Sus
  cargas de series intercaladas ocupan menos páginas.
- **Mantenedor**: ejecuta en Windows y en Linux las pruebas y la medición de Z7, y la comprobación manual de AC-Z8.

## Flujo

1. Una aplicación inserta claves de varias series ascendentes por turnos, por ejemplo filas de 16 clientes con
   fechas crecientes en una tabla con un índice sobre (cliente, fecha).
2. Cuando se llena la hoja que guarda el final de una serie y el principio de la siguiente, la entrada nueva de la
   primera serie cae entre las dos y continúa su serie: la hoja se divide justo después de ella (Z1).
3. La entrada siguiente de esa serie va detrás de la última de la hoja izquierda, ya llena, y sigue la división para
   claves en orden de hoy (Z3): la serie llena hojas nuevas una tras otra.
4. Las lecturas, los recorridos y las fusiones funcionan como hoy (Z5).

## Validaciones y mensajes

No hay situaciones, clases de error ni datos de error nuevos.

## Salida

Nada de lo que devuelve una operación cambia de forma (Z5); la información del almacén (P12) no añade datos y la
versión de formato sigue siendo `16` (Z6).

## Reutilización

- La política vigente de división de las hojas, para todos los casos que no son el de Z1 (Z3).
- Las páginas en uso de la información del almacén (P12), para las pruebas y la medición.
- La medición del experimento, como base de la de Z7.

## Fuera de alcance

- Las series descendentes (una entrada nueva delante de la primera de su hoja que continúa la serie de la
  siguiente).
- Las ramas, su división y su grado de llenado (Z3, Z4).
- Los árboles de tamaño fijo (5.5), con su división propia (Z4).
- Reorganizar las hojas ya guardadas a medio llenar (Z5).
- Repartir entradas entre hojas vecinas al dividir o al borrar, como SQLite, que el mismo experimento midió y es un
  cambio aparte.
- Acortar las claves de separación de las ramas y guardar una vez las claves repetidas de un índice.
- Cambiar a partir de qué tamaño un valor se guarda fuera de su hoja, las fusiones, un tamaño mínimo de la hoja
  nueva tras el corte o dejar sitio libre al dividir.
- Una opción pública para activar o desactivar la regla, y estadísticas de divisiones en la información del almacén.
- Umbrales de rendimiento (módulo 6, D5).

## Dejado a la implementación

- Cómo compara la medición el motor antes y después del cambio sin una opción pública, y sus unidades y
  repeticiones, dentro de Z7.
- Cómo obtiene AC-Z7 un almacén escrito por el motor anterior (un archivo de prueba guardado u otro medio).

## Criterios de aceptación

Valen los de los ascendientes, que deben seguir pasando sin cambios. Cada criterio se comprueba en un almacén en
disco y en modo temporal, salvo las partes que reabren el almacén o provocan caídas, que son solo en disco. Las
pruebas usan el conocimiento de la implementación para saber qué regla cortó cada hoja que se divide.

1. **AC-Z1** — Dadas 16 series de claves de 16 bytes (los números de serie 0 a 15 en los 8 primeros bytes y un
   contador desde 0 en los 8 últimos, los dos con el byte más significativo primero) con valores de 100 bytes,
   guardadas en el orden serie 0, 1, …, 15, 0, 1, … (6.250 turnos, que siguen de una escritura a la siguiente) en
   escrituras de las 1.000 entradas siguientes hasta 100.000 entradas, y las mismas entradas guardadas en orden de
   clave en otro almacén, también en escrituras de 1.000, cuando se consulta la información de los dos almacenes,
   entonces las páginas en uso del primero son como mucho un 10 % más que las del segundo, al menos una hoja se cortó
   después de la entrada nueva, y todas las entradas se leen idénticas por clave y en orden (Z1). El experimento dio
   un 0,3 % más con 1 millón de entradas.
2. **AC-Z2** — Dadas 100.000 claves de 16 bytes al azar de una semilla fija que la prueba deja escrita, con valores de
   100 bytes, guardadas en escrituras de 1.000, cuando se guardan, entonces ninguna hoja se corta después de la
   entrada nueva (Z2).
3. **AC-Z3** — Dada una hoja llena, cuando se guarda una entrada nueva delante de la primera de la hoja, se cambia el
   valor de una clave existente por uno que no cabe, o se guarda una entrada nueva que continúa la serie pero cuya
   parte izquierda no cabría en una hoja vacía, entonces la hoja no se corta después de la entrada nueva, y las dos
   hojas resultantes tienen, en orden, las mismas entradas que la hoja con el cambio (Z1, Z3).
4. **AC-Z4** — Dada una hoja llena y una clave nueva entre dos de sus entradas, cuando *a* es *b* + 4, entonces la
   hoja se corta después de la entrada nueva; y cuando *a* es *b* + 3, no (Z2).
5. **AC-Z5** — Dadas operaciones al azar de guardar, añadir, cambiar y quitar entradas, mezcladas con series
   intercaladas que cortan hojas después de la entrada nueva al menos una vez en cada caso, en un árbol normal que
   empieza con una sola hoja, en un árbol multivalor con claves cuyos valores empiezan en la propia entrada y pasan a
   un subárbol, en el catálogo con nombres de árboles en series y en una tabla con un índice secundario sobre dos
   columnas, cuando se confirman y, en disco, se reabre el almacén, entonces el contenido coincide en cada
   confirmación con un modelo en memoria (Z1, Z4).
6. **AC-Z6** — Dada una carga de series intercaladas que corta hojas después de la entrada nueva, cuando se repiten
   AC-B7, AC-B17 y AC-B18, incluidos los fallos a mitad de una división en ese corte, entonces se cumplen igual (Z5).
7. **AC-Z7** — Dado un almacén escrito por el motor anterior con series intercaladas, cuando se abre con el cambio,
   se le añaden entradas que cortan hojas después de la entrada nueva y se confirma, entonces se lee y se modifica sin
   error y la versión de formato es `16` (Z6, AC-B12).
8. **AC-Z8** — Dado un almacén escrito con el cambio, con hojas cortadas después de la entrada nueva, cuando el motor
   anterior lo abre, lo lee entero, le añade y le quita entradas y se confirma, entonces todo funciona sin error. Es
   una comprobación manual, una sola vez, cuyo resultado va en el informe de cierre (Z6).
9. **AC-Z9** — Dada la medición de Z7, cuando se ejecuta en Windows y en Linux antes y después del cambio, entonces
   informa para cada carga los tiempos y las páginas en uso de Z7, y los resultados quedan en el informe de cierre
   (Z7).

## Anotaciones a otros PRD

Este PRD precisa reglas de documentos anteriores, que llevan las anotaciones correspondientes:

- Árboles B+, *Dejado a la implementación*: la política de división de las hojas de los árboles normales sigue
  dejada a la implementación salvo el corte después de la entrada nueva, que fijan Z1 y Z2.
- Árboles B+, B2: este cambio no es uno de los PRD hijos del reparto ni cuenta para el cierre del módulo.

Revisados sin anotación: los árboles de tamaño fijo (su división no cambia) y las estadísticas de las tablas, cuyas
páginas cuentan en los totales (ST13) pero que no dependen de cuántas páginas ocupa un árbol.

## Referencias

- Padre: [trees.prd.md](trees.prd.md) v1.0
- Raíz: [krummi.prd.md](../krummi.prd.md) v1.1
- Relacionados: [pager.prd.md](../pager/pager.prd.md) (P10, P12), [trees-keys.prd.md](trees-keys.prd.md),
  [trees-multivalue.prd.md](trees-multivalue.prd.md), [trees-fixed-size.prd.md](trees-fixed-size.prd.md),
  [trees-large-values.prd.md](trees-large-values.prd.md) (V4),
  [tables-statistics.prd.md](../tables/tables-statistics.prd.md)
- Experimento: rama `exp/three-way-split`, registro de la división en tres y sus variantes, sección *PostgreSQL ideas*
- PostgreSQL, elección del punto de división: <https://github.com/postgres/postgres/blob/master/src/backend/access/nbtree/nbtsplitloc.c>

## Tiempo de elaboración

Medido con el historial de la sesión de Claude Code. Si la persona tarda más de 10 min en responder, se cuentan 10 min y el resto se descarta como inactividad. Intervenciones: mensajes y respuestas de la persona después del pedido inicial.

| Sesión | Inicio | Reloj | Descartado | Activo | Agente | Persona | Intervenciones |
|---|---|---|---|---|---|---|---|
| bd78ad37 | 2026-11-28 11:26 UTC+00:00 | 8 h 0 min | 2 h 43 min | 5 h 18 min | 3 h 34 min | 1 h 44 min | 42 |

<!-- prd-time: [{"session": "bd78ad37-b3f6-4a43-abf1-25e6b78bda39", "start": "2026-11-28T11:26:42.943000+00:00", "wall": 28808, "discarded": 9756, "agent": 12814, "human": 6236, "interventions": 42, "idle_minutes": 10}] -->
