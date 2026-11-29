# Estadísticas compartidas por todo el almacén — PRD

**Versión**: 0.4 (borrador; no autoriza la implementación)
**Fecha**: 2026-11-29
**Documento padre**: [Estadísticas de las tablas — PRD](tables-statistics.prd.md) (v1.0)

## Objetivo y contexto

Hoy una transacción ve las estadísticas guardadas que confirma su instantánea y las que el almacén tiene en memoria, y
usa las de mayor contador de origen (ST1). Las de memoria ya son compartidas, una excepción a G3 de la raíz; las
guardadas siguen el aislamiento por instantánea. Por eso cada transacción vuelve a leer del almacén las guardadas que
necesita, y una lectura abierta antes de que se confirmen unas nuevas no las ve si no están en memoria, como las de
analizar en una escritura (ST1, ST7). La primera estimación de cada transacción paga esa lectura: unos 3 µs en la
medición de la ejecución `queries-overhead`, más que una búsqueda por clave entera.

Las estadísticas son aproximaciones, envejecen con cada escritura que no las recalcula y nunca cambian el resultado de
una consulta, solo su plan. Aislarlas por instantánea no da exactitud. Este PRD hace que todas las transacciones vean
**las mismas estadísticas**, las **compartidas** del almacén, aunque se confirmaran después de que empezara su
instantánea; quien confirma estadísticas nuevas, o las quita, las cambia para todos en ese momento; y lo guardado se lee
del almacén una sola vez desde que se abre. Lo pidió el usuario el 2026-11-29: «Sería ideal que todo el mundo viera las
mismas estadísticas. El escritor de estadísticas invalida la caché a nivel de almacén de las estadísticas de la tabla en
cuestión. Cuando alguien necesita estadísticas y no está en la caché obtiene las últimas estadísticas confirmadas aunque
la trasacción empezara antes de confirmarse las últimas estadísticas.» En lugar de invalidar, quien confirma deja las
nuevas compartidas (usuario, a la opción que lo decía: «También la ausencia», EC4).

Este PRD hereda todo lo de sus ascendientes; cambia ST1 y ST8 y precisa ST3, ST5, ST9, ST14 y ST16 del padre, y
amplía la excepción a G3 y AC6 de la raíz y hace una excepción a G6 y G12 para la lectura de las guardadas (EC5)
(*Anotaciones a otros PRD*).

### Decisiones de producto

| ID | Decisión |
|---|---|
| EC1 | **Qué estadísticas ve una transacción** (cambia ST1): de una columna o de un prefijo de un índice de una tabla, identificada por su identidad (E2), toda transacción, de lectura o de escritura, ve las **compartidas** del almacén (EC2), aunque se construyeran o se confirmaran después de que empezara su instantánea. En su lugar ve **las propias**, que ve solo ella hasta que termina, en tres casos: (1) una escritura que creó la tabla, la vació, o creó o quitó la columna o el índice, usa para lo que cambió las que construye sobre su vista (ST3), sin leer las compartidas ni el almacén; (2) una escritura que analizó en ella (ST7) usa lo que guardó; y (3) lo que una transacción construyó y no pudo compartir, en las columnas y prefijos en que no ve compartidas que pueda usar (EC3). |
| EC2 | **Las compartidas y cuándo cambian**: de cada columna y de cada prefijo, las compartidas son las de mayor contador de origen entre las construidas en memoria (ST1, ST3, ST6, ST7) y las últimas guardadas confirmadas en el almacén, o ninguna; con contadores iguales, las compartidas no cambian, tampoco cuando las iguales vienen de analizar en una escritura que no cambió filas. Una confirmación que guarda estadísticas (el guardado del hilo, ST6; analizar en el almacén o en una escritura, ST7) o que las quita (quitar una columna o un índice, vaciar o borrar la tabla, también al sobrescribirla al renombrar otra, ST8) cambia las compartidas al volver la confirmación, también si aún no es duradera (usuario: «Al volver la confirmación»): toda estimación o lectura de estadísticas que empieza después usa esas o unas más nuevas, y ninguna usa las quitadas, tampoco una transacción abierta antes; lo que queda es lo de la escritura entera, así que una que quita y analiza deja lo analizado. Si después la confirmación no llega a ser duradera (T12), las compartidas siguen hasta cerrar el almacén. Una escritura que se aborta, o cuya confirmación falla, no cambia las compartidas, tampoco si quitaba algo. Unas guardadas con un contador de origen menor que el de las compartidas no las reemplazan (ST6). Lo que analizar en una escritura guarda, de las columnas y prefijos que construyó, queda compartido al confirmarse (cambia «las de analizar en una escritura no van a memoria», ST1). |
| EC3 | **Lo que una transacción muestrea y no puede compartir** (precisa ST3): cuando una transacción muestrea (ST3) y ST6 descarta lo que construyó de una columna o de un prefijo, por cualquiera de sus motivos (después de su instantánea la tabla se vació o se borró, se quitó la columna o el índice, o las compartidas tienen un contador de origen mayor), o lo comparte pero las compartidas siguen siendo de menos de 500 filas para ella (ST2, como en una escritura que insertó muchas), lo que construyó vale solo para ella, hasta que termina, en las columnas y prefijos en que no ve compartidas que pueda usar (no hay, o son de menos de 500 filas para ella, ST2), y sus estimaciones siguientes no vuelven a muestrear por eso; en las demás sigue usando las compartidas y lo que construyó se olvida. Se mira en cada uso: cuando aparecen compartidas que puede usar, las usa y olvida las propias de esa columna o prefijo (usuario: «Propio por columna», «Las compartidas», «Las compartidas nuevas»). Lo propio no se guarda ni pide guardarse. |
| EC4 | **Lo guardado se lee una vez**: desde que se abre el almacén, de cada columna y de cada prefijo se lee del almacén si hay estadísticas guardadas, y cuáles, la primera vez que una transacción las necesita, y desde entonces la respuesta, también que no hay, sirve a todas sin volver a leerla, hasta que una confirmación las cambia (EC2) o se cierra el almacén (ST10) (usuario: «También la ausencia»). Ya están respondidas, sin leer el almacén, las de una columna o un prefijo que tienen unas construidas en memoria desde que se abrió el almacén y las que fijó una confirmación: quien confirma estadísticas las deja compartidas, y quien las quita deja que no hay, aunque nadie las hubiera leído antes, así que una lectura posterior del almacén no vuelve a traer lo quitado. Si dos transacciones las necesitan a la vez, una las lee y la otra espera a esa lectura; una confirmación nunca la espera, y una lectura que empezó antes de una confirmación que cambia esas estadísticas no comparte lo que leyó: la estimación que la pidió lo usa, y las siguientes usan las de la confirmación. |
| EC5 | **Un fallo al leer lo guardado**: si leer del almacén las estadísticas guardadas falla (daño, entrada y salida, memoria agotada), no se recuerda nada y la estimación muestrea como si no las hubiera (ST3), y solo falla, con la clase del muestreo, si también falla este (usuario: «Muestrear en su lugar»); un fallo de la lectura que la estimación supera muestreando no la hace fallar, tampoco en una escritura (T11 sigue valiendo para un muestreo que falla). Lo que construye se comparte con las reglas de ST6. Una lectura de estadísticas (ST16), que nunca muestrea, falla con la clase de ese fallo. Quien esperaba esa lectura (EC4) la vuelve a intentar. Es una excepción a G6 y G12 de la raíz, solo para esta lectura: un daño o un fallo de entrada y salida al leer las guardadas no hace fallar la estimación que muestrea con éxito; una lectura de estadísticas (ST16) y un muestreo que falla siguen fallando con su clase. |
| EC6 | **Memoria** (usuario: «Sin desalojo»): las compartidas se quedan en memoria hasta que una confirmación las quita (ST8) o se cierra el almacén, como las de memoria de hoy (ST1), sin límite propio ni desalojo; como mucho, unas por columna y por prefijo de índice de las tablas cuyas estadísticas se han necesitado. Una memoria agotada al leer lo guardado es un fallo de EC5; al compartir lo que una estimación muestreó, la estimación lo usa como propio (EC3). |
| EC7 | **Guardar las que solo están en memoria** (precisa ST9): la siguiente estimación que use unas compartidas que solo están en memoria, porque su guardado falló o aún no se confirmó, pide que se guarden (ST9); unas leídas del almacén, guardadas por una confirmación o con el mismo contador de origen que las guardadas no lo piden. En un almacén que no acepta escrituras no se pide nada (ST6). |
| EC8 | **Ganchos de prueba** (amplía ST14): uno cuenta, por tabla, identificada por su identidad (E2), cuántas lecturas del almacén de si hay estadísticas guardadas de una columna o de un prefijo han empezado, también las que fallan (EC4); otro detiene la siguiente de esas lecturas después de leer y antes de compartir lo leído; otro informa cuántas transacciones esperan una lectura detenida; y otro hace fallar la siguiente con una clase dada (EC5). Son mecanismos de prueba, no contratos públicos. |
| EC9 | **Medición** (N11): el informe de cierre incluye las mediciones de una sola carga de W1–W32 antes y después del cambio, en Windows y en Linux (usuario: «N11 completo + EC9»), y mide en Linux, con la tabla de 1.000.000 de filas de `query_overhead`, una consulta que estima sus caminos en cada ejecución (la fila entera de cada `n` por un índice no único) con una transacción de lectura nueva por ejecución y con todas las ejecuciones en una transacción, en el commit base de la ejecución y al final. No hay umbral nuevo. |

### Estado de partida

Verificado el 2026-11-29 en el código:

- El almacén tiene en memoria las últimas estadísticas construidas de cada columna y de cada prefijo (ST1), y pide
  guardarlas en segundo plano (ST6).
- Cada transacción lee del almacén las estadísticas guardadas que confirma su instantánea, una vez por transacción de
  lectura desde la ejecución `queries-overhead`, y usa las de mayor contador entre esas y las de memoria; con
  contadores iguales usa las guardadas.
- Una escritura lee las guardadas de su vista, incluidas las que guardó al analizar en ella, y tiene además sus
  estadísticas propias de ST3.
- Las de analizar en una escritura no van a memoria: una lectura abierta antes de que esa escritura se confirme no las
  ve nunca, y una lectura posterior las lee del almacén.
- Tras abrir el almacén, cada transacción con una estimación que necesita estadísticas lee las guardadas del almacén al
  menos una vez, también cuando no hay ninguna; una estimación sobre una tabla que la transacción ve sin filas da cero
  sin leerlas (ST2).

## Actores

- **Desarrollador de la aplicación (Rust)**: estima y lee estadísticas como hoy (ST2, ST16); ve las mismas en todas
  sus transacciones.
- **Planificador de las consultas (módulo 17)**: estima en cada ejecución con las compartidas, sin leerlas del almacén.
- **Mantenedor**: ejecuta las mediciones de EC9.

## Flujo

1. La aplicación abre el almacén; la primera estimación de una columna lee sus estadísticas guardadas y las comparte
   (EC4).
2. Las demás transacciones, nuevas o abiertas antes, estiman con esas sin leer el almacén (EC1).
3. Una escritura analiza la tabla y confirma; desde que vuelve la confirmación, toda estimación usa las nuevas, también
   la de una lectura abierta antes (EC2).
4. Una lectura abierta antes de un vaciado, que ya no encuentra compartidas de las filas que ve, muestrea su
   instantánea una vez y usa lo que leyó hasta terminar (EC3).

## Validaciones y mensajes

No hay operaciones ni errores nuevos: valen los de los ascendientes. Un fallo al leer las guardadas no hace fallar una
estimación, que muestrea (EC5); hace fallar una lectura de estadísticas con su clase, que es una de las de leer la
muestra de ST12.

## Salida

No cambia de forma: estimar devuelve las filas estimadas, si alguna estadística usada está vieja y si es conjunta (ST2,
ST18), y leer las estadísticas devuelve los campos de ST16. Cambia de cuáles salen los valores (EC1), por ejemplo:

- una lectura abierta antes de que se confirme un analizar en una escritura lee después, con ST16, el contador de
  origen de ese analizar, y sus estadísticas no están viejas para ella (la diferencia de ST5 es negativa, como con las
  de memoria);
- una lectura abierta antes de que se quite una columna o se vacíe la tabla lee después, con ST16, que no hay
  estadísticas de esa columna, sin muestrear;
- dos lecturas de estadísticas de una misma transacción pueden dar valores distintos si entre ellas se confirmaron
  otras.

## Reutilización

- Las estadísticas en memoria del almacén (ST1) y sus reglas de descarte (ST6).
- El guardado en segundo plano y sus reintentos (ST6, ST9).
- Las estadísticas propias de una escritura (ST3).
- `query_overhead` y su consulta estimada (ejecución `queries-overhead`) para la medición.

## Fuera de alcance

- Las filas, el contador de modificaciones y todos los demás datos de una tabla siguen G3: solo las estadísticas se
  comparten.
- Compartir estadísticas entre almacenes abiertos, en el mismo proceso o en otros: cada almacén abierto tiene las
  suyas.
- Recordar entre aperturas lo que estaba en memoria sin guardar (ST10).
- Cambiar qué se guarda, cuándo se construye, el umbral de ST5 o el formato del almacén.
- Compartir con otras transacciones las propias de EC1 antes de que se confirmen, o las de EC1 (3) nunca.
- Leer las estadísticas como estaban en una instantánea anterior.
- Un límite de memoria, un desalojo o una opción para configurarlos (EC6).

## Dejado a la implementación

- Cómo se comparten, cómo se sustituyen al confirmar y cómo se ordenan una lectura del almacén y una confirmación que
  ocurren a la vez, siempre que se cumplan EC2 y EC4.
- Cómo se distingue una tabla que se borró y se volvió a crear con el mismo nombre, siempre que sus estadísticas no se
  mezclen (E2).
- Cómo se construyen los ganchos de EC8.

## Criterios de aceptación

Valen los de los ascendientes. AC-ST2 («una lectura más antigua que unas estadísticas de memoria las usa y no están
viejas»), AC-ST6 y AC-ST14 (otra transacción no ve las que una escritura construye sobre lo que solo ella ve) y AC-ST8
(la siguiente estimación pide guardar las que solo están en memoria) siguen valiendo.

1. **AC-EC1** — Dada una tabla con un índice de dos columnas, analizada, y una lectura abierta, cuando una escritura
   cambia filas, analiza la tabla y confirma, entonces la lectura, al estimar una columna y una igualdad en las dos
   columnas del índice (ST18) y al leer las estadísticas de la columna y del índice, usa las de ese analizar (su
   contador de origen, con ST16), que no están viejas para ella, sin que el gancho de EC8 cuente ninguna lectura; antes
   de confirmar, solo la escritura ve las suyas; y cuando otra escritura analiza y aborta, entonces ninguna otra
   transacción ve lo que construyó (EC1, EC2).
2. **AC-EC2** — Dadas unas estadísticas compartidas de una tabla y una lectura abierta, cuando se quita una columna, se
   borra un índice, se vacía la tabla, se borra o se sobrescribe al renombrar otra, y se confirma, entonces ninguna
   estimación ni lectura de estadísticas que empieza después usa las quitadas, tampoco la de la lectura abierta (ST16
   dice que no hay, sin que el gancho de EC8 cuente lecturas); cuando una escritura quita una columna, analiza y
   confirma, entonces quedan las de ese analizar; y cuando la escritura que las quitaba aborta, entonces las compartidas
   siguen (EC2, ST8).
3. **AC-EC3** — Dada una lectura abierta antes de un vaciado confirmado de una tabla con filas, y filas añadidas después
   del vaciado, cuando la lectura estima dos veces la misma columna, entonces la primera muestrea su instantánea y la
   segunda no (el gancho cuenta un muestreo), las dos dan las filas que ve, y no se pide guardar nada (el gancho de
   ST14 no cuenta ninguna petición); y una lectura nueva que estima esa columna muestrea las filas nuevas (el gancho
   cuenta otro). Lo mismo cuando la tabla se borra y se vuelve a crear con el mismo nombre. Dadas unas compartidas de
   menos de 500 filas y una escritura que inserta más del doble de filas, cuando estima dos veces, entonces muestrea
   solo la primera, lee con ST16 lo que construyó (su contador de origen) y no se pide guardarlo; cuando después otra
   transacción comparte unas que la escritura puede usar, entonces su estimación siguiente las usa; y cuando una lectura
   muestrea por una columna sin estadísticas de una tabla cuyas otras columnas tienen compartidas
   más nuevas que su instantánea, entonces de esas otras sigue leyendo, con ST16, las compartidas (EC3).
4. **AC-EC4** — Dado un almacén en disco con estadísticas guardadas de una columna, cerrado y reabierto, cuando diez
   transacciones de lectura, una tras otra, estiman esa columna, entonces el gancho de EC8 cuenta una lectura, el de
   ST14 ningún muestreo y ninguna petición de guardar; cuando otras diez estiman una columna sin estadísticas guardadas,
   entonces cuenta una lectura y un muestreo; y dada la primera lectura de otra columna detenida en su gancho después de
   leer, cuando una segunda transacción estima esa columna en otro hilo, entonces el gancho informa que una espera y la
   segunda no responde antes de liberarlo; y cuando se libera, entonces las dos dan lo mismo y el gancho cuenta una
   lectura empezada (EC4, EC7).
5. **AC-EC5** — Dada una lectura de estadísticas (ST16) cuya lectura de las guardadas está detenida en su gancho después
   de leer, cuando una escritura analiza la tabla y confirma sin esperarla, y después se libera, entonces la detenida
   devuelve lo que leyó (su contador de origen) y toda estimación o lectura de estadísticas que empieza después de la
   confirmación usa las de ese analizar; y cuando la escritura, en lugar de analizar, vacía la tabla, entonces ninguna
   que empieza después usa las leídas (EC2, EC4).
6. **AC-EC6** — Dado un fallo de la siguiente lectura de las guardadas, con cada clase (EC8), cuando se estima en una
   lectura, entonces la estimación muestrea y da sus filas, y la siguiente transacción no vuelve a muestrear; cuando se
   estima en una escritura, entonces muestrea y la escritura confirma; y cuando se leen las estadísticas, entonces falla
   con la clase del fallo (EC5).
7. **AC-EC7** — Dado un almacén temporal, cuando se repiten AC-EC1 a AC-EC6, entonces dan lo mismo, salvo lo que
   depende de reabrir (ST11).
8. **AC-EC8** — Dado un almacén en disco con un modo de confirmación que vuelve antes de ser duradera (G11), cuando una
   escritura analiza la tabla y su confirmación vuelve, entonces una estimación que empieza después usa las de ese
   analizar antes de que la confirmación sea duradera; con un fallo de entrada y salida simulado al hacerla duradera
   (T12), las compartidas siguen hasta cerrar el almacén; y cuando la confirmación de otra escritura que analiza falla,
   entonces las compartidas no cambian (EC2).
9. **AC-EC9** — Dado el cierre de este PRD, cuando se revisa su informe, entonces incluye las mediciones de EC9: las de
   una sola carga en Windows y en Linux y la de `query_overhead` en el commit base y al final (AC-N10).

## Anotaciones a otros PRD

Este PRD cambia o precisa reglas de documentos anteriores, que llevan estas anotaciones del 2026-11-29 (en sus
traducciones también):

- [krummi.prd.md](../krummi.prd.md): G3 y AC6 (la excepción para las estadísticas se amplía: también las guardadas son
  compartidas, y toda transacción ve las últimas confirmadas desde que vuelve la confirmación, aunque no sea duradera y
  aunque se confirmaran después de su instantánea; las filas, el contador de modificaciones y los demás datos siguen G3;
  EC1, EC2); G6 y G12 (excepción: un daño o un fallo de entrada y salida al leer las estadísticas guardadas no hace
  fallar una estimación que muestrea con éxito en su lugar; una lectura de estadísticas y un muestreo que falla siguen
  fallando con su clase, EC5).
- [tables-statistics.prd.md](tables-statistics.prd.md): ST1 (cambia: lo que ve una transacción, EC1, y lo que guarda
  analizar en una escritura se comparte al confirmarse, EC2); ST3 (precisa: lo que una transacción no puede compartir
  vale para ella, EC3); ST5 (la diferencia negativa vale también con las compartidas confirmadas después de la
  instantánea); ST8 (cambia: lo que una escritura quita deja de verse para todos al confirmarse, EC2); ST9 (precisa:
  EC7); ST14 (amplía: EC8); ST16 (lee las compartidas y puede fallar al leer las guardadas, EC1, EC5).

## Referencias

- Padre: [tables-statistics.prd.md](tables-statistics.prd.md) (ST1, ST2, ST3, ST5, ST6, ST7, ST8, ST9, ST10, ST11,
  ST12, ST14, ST16, ST18, AC-ST2, AC-ST6, AC-ST8, AC-ST14); su padre, [tables.prd.md](tables.prd.md) (N8, N11,
  AC-N10); la raíz, [krummi.prd.md](../krummi.prd.md) (G3, G6, G11, G12, AC6); [tables-schema.prd.md](tables-schema.prd.md) (E2);
  [transactions.prd.md](../transactions/transactions.prd.md) (T11, T12).
- Ejecución `queries-overhead`: [queries-overhead.md](../../../../odd/done/queries/queries-overhead.md) y su
  [informe](../../../../odd/done/queries/queries-overhead-report.md).
