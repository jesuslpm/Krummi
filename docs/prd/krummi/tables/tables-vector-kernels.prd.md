# Núcleos de distancia con el conjunto de instrucciones de la CPU y cargas de coseno — PRD

**Versión**: 1.0
**Fecha**: 2026-12-14
**Documento padre**: [Índices vectoriales aproximados — PRD](tables-vector-indexes.prd.md) (v1.2)

## Objetivo y contexto

Hoy los núcleos de distancia de Krummi se compilan para el mínimo común de x86-64 (SSE2): dos números `f64` por
instrucción, aunque casi toda CPU actual admite AVX2 (cuatro) y muchas AVX-512 (ocho). En la consulta de umbral L2 de
17.4, que calcula la distancia exacta de las 100.000 filas, ese cálculo se llevaba el 62,7 % de los ciclos en el último
perfil, y es la única de las tres consultas de 17.4 en que PostgreSQL con pgvector sigue por delante (entre un 6 y un
9 % ronda a ronda en la comparación del 2026-12-14). Además, el caso de uso más común de los vectores, la búsqueda
semántica para la generación aumentada por recuperación (RAG), usa la métrica coseno sobre embeddings normalizados, y
ninguna carga del banco la mide: las de 17.4 son de L2 sobre vectores al azar sin normalizar. Y una columna coseno
guarda la norma de cada vector (N4 de las tablas), pero la búsqueda exacta y el índice la vuelven a calcular en cada
fila.

Este PRD:

- hace que los núcleos de distancia usen el **mejor conjunto de instrucciones de la CPU**, elegido en tiempo de
  ejecución, **con los mismos bits** que hoy en toda plataforma;
- hace que la búsqueda exacta y el índice con coseno **usen la norma guardada**;
- añade **dos cargas de coseno** al banco, W40 y W41, y consultas de coseno a la comparación con pgvector;
- añade una **consulta de diagnóstico** que dice qué conjunto de instrucciones usan los núcleos.

Ninguna operación existente cambia de resultado: ni las filas, ni su orden, ni las distancias, salvo que una norma guardada esté dañada (NV6). El formato del almacén
no cambia.

### Decisiones de producto

| ID | Decisión |
|---|---|
| NV1 | **Conjunto de instrucciones elegido en tiempo de ejecución** (usuario: «Exactos e índice (Recommended)»): en x86-64, los núcleos de los vectores de elementos `f32` eligen entre SSE2, AVX2 y AVX-512 el más ancho que la CPU tiene y el sistema operativo habilita, sin pasar el tope de NV4. Son los exactos de la búsqueda exacta, de los umbrales y del resto de las distancias de 17.4, que calculan en `f64`; el de la norma, también al escribir; y los del índice vectorial al entrenar, asignar y comparar con los códigos SQ8, que calculan en `f32` sobre los vectores que el índice usa, también los de una columna `f16` o `i8`. Los núcleos exactos de `f16`, `i8` y `bit` pueden usar el mismo mecanismo, sin obligación. Hay **una sola elección por proceso**, la misma para todos los núcleos que la usan: se hace como mucho una vez, antes del primer cálculo que la necesita o de la primera lectura del diagnóstico de NV5, da el mismo resultado desde cualquier hilo y no cambia mientras el proceso vive. |
| NV2 | **Mismos bits con cualquier conjunto** (precisa VI2 de 7.6 y VQ3 de 17.4): con cualquiera de los tres conjuntos, cada núcleo da los mismos bits que hoy, con el orden de suma del documento 5, sin multiplicar y sumar fusionados (FMA) y sin cambiar la precisión (`f64` en los exactos, `f32` en los del índice). La búsqueda exacta, la aproximada con el mismo archivo de almacén y toda distancia de 17.4 dan las mismas filas, en el mismo orden y con las mismas distancias que antes de este PRD, en toda plataforma y con cualquier conjunto. |
| NV3 | **El código no seguro, dentro de una dependencia** (usuario: «Dependencia externa (Recommended)»; aplica la anotación de D12 de la raíz que admite dependencias con código no seguro caso por caso): llamar a un núcleo compilado para un conjunto de instrucciones elegido en tiempo de ejecución exige código no seguro de Rust, y no hay una alternativa segura razonable: Rust seguro solo vectoriza para el conjunto fijado al compilar, y compilar la biblioteca para AVX2 o AVX-512 la haría fallar en las CPU que no lo tienen (decisión de empaquetado del documento 6, fuera de alcance). Lo hace una dependencia de solo Rust (sin C), muy usada y mantenida, que encapsula ese código detrás de una interfaz segura; la biblioteca sigue sin código no seguro fuera del Pager y de la interfaz C, y su comprobación de D12 sigue pasando. La ejecución elige la dependencia y la anota, con su motivo, en D12 de la raíz, como pide esa anotación. Es la única dependencia nueva de la biblioteca. |
| NV4 | **Tope en la compilación** (usuario: «Opción de compilación (Recommended)» y «Es un tope (Recommended)»): una opción de compilación de la biblioteca, para las pruebas y las mediciones, fija el conjunto más alto que los núcleos pueden usar: SSE2, AVX2 o AVX-512. Sin ella, el tope es AVX-512; si se fijan varios, vale el más bajo. Los núcleos usan el más ancho que la CPU tiene sin pasar el tope; una CPU sin el conjunto del tope usa el más ancho que tiene, sin fallar. Ningún binario cambia de camino por el entorno del proceso: no hay variable de entorno ni opción en tiempo de ejecución que lo cambie. El tope nombra el camino que eligen los núcleos, no lo que el compilador vectorice si se compila con otras opciones de CPU (fuera de alcance). |
| NV5 | **Diagnóstico del conjunto elegido** (usuario: «En informes del banco (Recommended)»): una operación pública nueva de la biblioteca, de solo lectura, que no recibe argumentos ni necesita un almacén abierto y que no puede fallar, devuelve el nombre del conjunto que usan los núcleos de NV1 en este proceso: `sse2`, `avx2` o `avx512`. Nunca nombra uno que la CPU no tiene ni uno por encima del tope de NV4, y en un proceso da siempre el mismo. No cambia la información del almacén ni ninguna otra salida pública. |
| NV6 | **Norma guardada en coseno** (usuario: «Sí, en este PRD (Recommended)» y «Error de daño (Recommended)»): la búsqueda exacta con la métrica coseno, toda distancia coseno de 17.4 y el índice vectorial de una columna coseno usan la norma que la columna guarda con cada vector (N4) en lugar de volver a calcularla en cada fila. Es el mismo cálculo que hizo la escritura, así que las distancias y el índice dan los mismos bits que hoy (NV2). Se comprueba que es finita y positiva, como la escritura la deja, en cada fila cuya distancia coseno se calcula (las que un filtro previo descarta no se leen); si no lo es, la búsqueda o la consulta falla con la clase de error de daño (G6 de la raíz), sin devolver ninguna distancia calculada con ella, y un lote del trabajador del índice falla como cualquier otro daño que lee, con VI13: el índice queda como antes de ese lote, sin informar a nadie, y las filas siguen pendientes. |
| NV7 | **Cargas de coseno** (CS14 de las consultas; usuario: «Exacta y aproximada (Recommended)», «768 normalizados (Recommended)» y «Con cat = v (Recommended)»): dos cargas de sobrecoste nuevas, **W40** `consulta-vecinos-coseno-exactos` y **W41** `consulta-vecinos-coseno-aproximados`, como W38 y W39 de VQ16 (misma tabla, sentencias, filtro, `k`, suma de comprobación de CU22, umbral de 0,80 frente a su operación directa de 7.6, ejecución reducida, `no aplica` en los demás motores, y W41 en el proceso y sobre la tabla de W40, como W39 con W38), salvo en esto: la columna es `vector(f32, 768)` con la métrica coseno y su índice vectorial es coseno; los vectores, de las filas y de las consultas, se generan como los de W38 con otra semilla fija y después se normalizan (cada uno dividido por su norma en `f64` y redondeado a `f32`); y la distancia de las sentencias y de las operaciones directas es la coseno. En la ejecución reducida W41 toma el camino exacto, como W39, porque la tabla queda por debajo del umbral de VI6. Un umbral de 0,80 incumplido sigue K13 del banco (CS14). |
| NV8 | **Comparación con pgvector** (sigue VQ16, no la regla de recall@10 de VI15): la comparación del informe de cierre de 17.4 (W38, W39 y el umbral L2) suma tres consultas de coseno sobre los datos de NV7, en Krummi y en PostgreSQL con pgvector (operador de distancia coseno e índice IVFFlat coseno con las listas y los sondeos de W39), en un hilo, sin umbral: W40, W41 y un umbral de distancia coseno sin filtro. Su radio es una constante de los datos de NV7, fijada una vez para que pase en torno al 0,1 % de las filas con su semilla, la misma en los dos motores. Informa la recall@10 de las consultas aproximadas y el conjunto de NV5. |
| NV9 | **Objetivo de rendimiento** (usuario: «Frente a SSE2 forzado (Recommended)» y «1,3× solo en el umbral L2 (Recommended)»): en el equipo Linux de medición, la consulta de umbral L2 de 17.4 rinde al menos **1,3 veces** con el tope AVX2 que con el tope SSE2 (NV4): en un A/B emparejado de 20 rondas con el mismo commit, los mismos datos y el mismo equipo, cada ronda ejecuta la comparación de 17.4 con los dos binarios, en orden alterno y con los mismos datos de semilla fija, y su razón es el p50 con SSE2 dividido por el p50 con AVX2; la cifra es la mediana de las 20 razones. Con el mismo A/B se informan sin umbral la razón de W40 y las del tope AVX-512 frente a SSE2 y frente a AVX2. Como en VI15, si la razón del umbral L2 queda por debajo de 1,3, el PRD queda sin cerrar hasta que el usuario decida; si AVX-512 rinde menos que AVX2, el informe lo dice y el usuario decide el tope por omisión, sin que eso impida cerrar el PRD. |
| NV10 | **Medición de las cargas existentes** (N11 de las tablas y su anotación del 2026-11-20, CS14): el informe de cierre mide antes y después del cambio, en Windows y en Linux, todas las cargas del banco con la regla de N11, con 10 a 20 rondas de W38 y W39, que son las afectadas. W40 y W41 se miden solo después, porque no existen antes. W38 y W39 siguen con su umbral de 0,80. Una regresión de W38 o W39 confirmada en esas rondas se informa en el informe de cierre y el usuario decide; no impide cerrar el PRD, tampoco si incumple su umbral de 0,80, que sigue K13 (CS14: se convierte en un cambio aparte). |
| NV11 | **Pruebas** (D3 de la raíz): las pruebas de los núcleos se ejecutan en Windows x64 y en Linux x86-64, con cada tope de NV4 que la CPU del equipo tiene; la integración continua las ejecuta con los topes SSE2 y AVX2 y sin tope. Con un tope que la CPU no tiene, las pruebas se ejecutan con el conjunto que dé el diagnóstico (NV4) y comprueban que es el más ancho que la CPU tiene sin pasar el tope; el tope AVX-512, con AVX-512 de verdad, se prueba en el equipo Linux de medición, que lo tiene. Restaura Windows en AC-VI10, que la anotación de 7.6 del 2026-11-25 había dejado solo en Linux. |

### Estado de partida

Verificado el 2026-12-14 en el código y en las mediciones:

- Los núcleos exactos convierten cada elemento a `f64` y acumulan en 16 carriles con un árbol de suma fijo y la cola en
  orden (documento 5, *Arithmetic in `f64`* y *Determinism*); los del índice hacen lo mismo en `f32` sobre los vectores que
  el índice usa, a los que una columna `f16` o `i8` se convierte. Una prueba dorada fija los bits de las distancias exactas
  L2, producto escalar y coseno y de la norma de vectores `f32`; los demás núcleos (los del índice, `f16` e `i8`) se
  comparan con una referencia, la comparación con los códigos SQ8 con una tolerancia.
- El compilador vectoriza los núcleos con SSE2, el mínimo de x86-64 para el que se compila la biblioteca; no hay
  elección del conjunto de instrucciones en tiempo de ejecución ni opción de compilación que lo cambie.
- El documento 5 prohíbe elegir en tiempo de ejecución entre núcleos con distinto número de carriles, no entre
  conjuntos de instrucciones con los mismos carriles: «AVX2 and SSE2 produce the same bits for the same `L`». Su tabla
  de enfoques deja para más adelante una dependencia que elige en tiempo de ejecución con su código no seguro dentro.
- La biblioteca prohíbe el código no seguro fuera del Pager y de la interfaz C (D12), con una comprobación automática;
  la raíz admite, caso por caso, dependencias de solo Rust con código no seguro, anotadas con su motivo en el PRD que
  las introduce. Una prueba de 7.7 comprueba que las dependencias de la biblioteca son solo las suyas propias.
- Una columna coseno guarda la norma `f64` después de cada vector (N4); la lectura de la fila la quita, y la búsqueda
  exacta y el índice la vuelven a calcular en cada fila con el mismo cálculo.
- El banco tiene las cargas W1 a W39; las de vectores, W38 y W39 (VQ16), usan L2 sobre `vector(f32, 128)` con
  elementos al azar uniformes en [-1, 1) sin normalizar. Ninguna carga ni la comparación con pgvector usan coseno. La
  cabecera del informe del banco no dice qué conjunto de instrucciones usa Krummi.
- Plataformas: Windows x64 y Linux x86-64 con glibc (D3); ARM64 queda fuera de alcance en la raíz. La integración
  continua prueba en las dos, sin fijar el conjunto de instrucciones.
- Comparación del 2026-12-14 en el equipo Linux de medición (AMD Ryzen 7 8700G, con AVX2 y AVX-512, 16 MB de caché
  L3; tres rondas, p50): W38 4,07–4,15 ms en Krummi y 4,41–4,44 ms en pgvector; W39 0,23 ms y 0,84–0,94 ms; umbral L2
  13,81–14,40 ms y 12,97–13,22 ms.
- El perfil del umbral L2 de 17.4 que atribuye el 62,7 % de los ciclos a la distancia exacta es del 2026-12-12,
  anterior a la ejecución `vector-query-performance`, que preparó una vez el vector consulta en `f64` y aceleró esa
  consulta en torno a un 9 %; después no se volvió a perfilar.

## Actores

- **Desarrollador de la aplicación (Rust)**: busca, filtra y consulta con distancias como hoy y obtiene los mismos
  resultados; puede leer el diagnóstico de NV5.
- **Mantenedor**: compila con el tope de NV4 para las pruebas y el A/B, ejecuta W40 y W41 en el banco y la comparación
  con pgvector, y lee el conjunto elegido en los informes.

## Flujo

1. La aplicación hace su primer cálculo de una distancia o lee el diagnóstico; en ese momento se elige el conjunto más
   ancho de la CPU sin pasar el tope, una vez para todo el proceso (NV1, NV4).
2. Todas las distancias del proceso usan ese conjunto y dan los bits de siempre (NV2).
3. Una búsqueda con coseno usa la norma guardada de cada fila, después de comprobarla (NV6).
4. El mantenedor ejecuta el banco y la comparación con pgvector; sus informes dicen qué conjunto usaron (NV5, NV7,
   NV8).
5. El mantenedor compila con el tope SSE2 y con el tope AVX2 y compara los dos binarios (NV9).

## Validaciones y mensajes

| Situación | Regla | Mensaje |
|---|---|---|
| Leer el diagnóstico | NV5 | No falla; no hay mensaje |
| Un tope por encima de lo que tiene la CPU | NV4 | No es un error; el diagnóstico dice el conjunto usado |
| Una norma guardada que no es finita y positiva, en una fila cuya distancia coseno calcula una búsqueda o una consulta | NV6 | La operación falla con la clase de error de daño y los datos de error que ya tiene esa clase |
| La misma norma, leída por el trabajador del índice | NV6, VI13 | Ninguno: el lote falla sin informar a nadie y se reintenta |
| Pedir W40 o W41 en el banco | NV7 | Como las demás cargas; un identificador desconocido falla con el mensaje que ya tiene el banco |

No hay otros errores ni mensajes nuevos: valen los de los ascendientes.

## Salida

Las operaciones existentes no cambian de forma ni de resultado (NV2). El diagnóstico de NV5 devuelve uno de tres
nombres: `sse2`, `avx2` o `avx512`.

El informe del banco añade en su cabecera, justo después de la línea *Krummi* y en toda ejecución (también la reducida
y con `--solo-krummi-voron`), una línea con el conjunto que eligen los procesos que miden Krummi; la línea *Núcleos* de B5 sigue justo después de
*Procesador*. Por ejemplo:

```text
- Krummi: 0.1.0 (f42d9ce8)
- Instrucciones de las distancias: avx512
```

W40 y W41 salen en el informe del banco como las demás cargas, con su nombre de NV7, su razón frente a la operación
directa y su umbral de 0,80; en la ejecución reducida, sin umbral, y W41 con su camino como W39. El recuento de
umbrales del informe pasa a contar los 41.

El informe de la comparación de 17.4 de Krummi añade, después de su línea del índice vectorial, la misma línea del
conjunto elegido, y después de su tabla de 17.4, siempre, una sección de coseno con las mismas columnas; el de pgvector, la suya.
Por ejemplo:

```text
## Krummi, consultas de coseno (100000 filas de 768 dimensiones)

| Consulta | Filas por consulta | recall@10 | p50 ms | p95 ms |
|---|---|---|---|---|
| W40: `nearest` exacto con coseno, k = 10, `cat = v` | 10.0 | exacto | … | … |
| W41: `nearest` con permiso con coseno, k = 10, sin filtro | 10.0 | … | … | … |
| Umbral: distancia `cosine` < … | … | exacto | … | … |
```

## Reutilización

- Los núcleos de 16 carriles, su orden de suma y su prueba dorada (documento 5): se compilan para varios conjuntos, no
  se reescriben con otro orden.
- La norma que la columna coseno ya guarda (N4) y la clase de error de daño (G6).
- Las cargas W38 y W39 (VQ16) y las de sobrecoste de las consultas (CS14).
- La comparación de 17.4 con pgvector y su script (VI15, VQ16).

## Fuera de alcance

- ARM64, NEON y toda plataforma fuera de D3 de la raíz: el diagnóstico solo nombra conjuntos de x86-64.
- Compilar la biblioteca con opciones de CPU del compilador (por ejemplo, para la CPU nativa): el tope y el
  diagnóstico siguen nombrando el camino que eligen los núcleos.
- Cambiar la precisión de los núcleos (calcular los exactos en `f32`), usar FMA, cambiar el número de carriles o el orden de
  suma, o cambiar cualquier distancia que Krummi devuelve.
- Elegir el conjunto por su velocidad medida en lugar de por su ancho (NV1), o con una variable de entorno o una opción
  en tiempo de ejecución (NV4).
- Distribuir un binario compilado solo para AVX2 o AVX-512 (decisión de empaquetado del documento 6).
- Ofrecer el diagnóstico de NV5 en la interfaz C, en el binding o en una línea de órdenes.
- Usar el conjunto de instrucciones de la CPU en otros cálculos (sumas de comprobación, hash, compresión).
- Guardar normas para L2 o para el producto escalar, o calcular L2 a partir de normas.
- La copia de los núcleos del laboratorio de índices aproximados, que no es parte de la biblioteca.
- Cargas o comparaciones con embeddings reales descargados, con el producto escalar o con otras dimensiones.
- Paralelizar una búsqueda, cambiar el índice vectorial, su entrenamiento o su cuantización, o el formato del almacén.

## Dejado a la implementación

- Qué dependencia de NV3 se usa, siempre que cumpla la anotación de D12 de la raíz; la ejecución la anota.
- El nombre de la opción de compilación de NV4 y de la operación de diagnóstico de NV5.
- Qué extensiones exige cada nombre además de su base (AVX2 o AVX-512), siempre que la CPU y el sistema las
  habiliten y el cálculo no use FMA (NV2).
- Qué núcleos exactos de `f16`, `i8` y `bit` usan también el mecanismo (NV1); los que lo usen cumplen NV2 y NV11.
- El valor del radio del umbral coseno de NV8; el informe lo dice.
- Cómo carga el script de pgvector los datos de coseno, siempre que las consultas sean las de NV8.

## Criterios de aceptación

Valen los de los ascendientes; AC-VI10 vale con cada tope y otra vez en Windows (NV11).

1. **AC-NV1** — Dada la prueba dorada ampliada a todos los núcleos que usan el mecanismo de NV1 (exactos y de la norma
   de `f32`, y los del índice al entrenar, asignar y comparar con los códigos SQ8, sin tolerancia), con vectores de
   valores extremos (cerca del desbordamiento, subnormales, longitudes que dejan cola), cuando se ejecuta con cada tope
   de NV4 que la CPU tiene, en Windows x64 y en Linux x86-64, entonces cada resultado da exactamente los bits que fija
   la prueba, que son los del commit base de la ejecución, y ninguna distancia ni norma de los núcleos exactos es NaN
   ni infinita; la integración continua la ejecuta con los topes SSE2 y AVX2 y sin tope; y en el equipo Linux de
   medición se ejecuta con los tres topes, cada uno con su conjunto (NV2, NV11).
2. **AC-NV2** — Dado cada equipo donde se prueba, cuando se lee el diagnóstico, entonces es el más ancho que la CPU
   tiene sin pasar el tope con que se compiló; en el equipo Linux de medición, sin tope devuelve `avx512`, con el tope
   AVX2 `avx2`, con el tope SSE2 `sse2` y con los topes AVX2 y SSE2 a la vez `sse2`; y dos lecturas en el mismo
   proceso, una antes y otra después de calcular distancias y desde hilos distintos, dan lo mismo (NV1, NV4, NV5).
3. **AC-NV3** — Dado un archivo de almacén escrito con el commit base de la ejecución, con columnas vector `f32`, `f16`
   e `i8` con las métricas L2, producto escalar y coseno, valores extremos y un índice listo y sin filas pendientes en
   cada una, cuando el commit base y la biblioteca con cada tope que la CPU tiene abren cada uno su propia copia de ese
   archivo, sin escribir en ella y sin que el trabajador del índice cambie nada mientras se compara, y hacen las mismas
   búsquedas exactas, aproximadas y consultas de 17.4 con distancias, entonces las filas, su orden y sus distancias son
   idénticas bit a bit. Es una comprobación diferencial de la ejecución, con su evidencia en el informe de cierre; las
   pruebas que quedan fijan los resultados esperados (NV2, NV6).
4. **AC-NV4** — Dada una columna coseno, cuando se busca, se consulta con distancia coseno y se entrena y usa su índice,
   entonces un gancho de prueba que cuenta los cálculos de la norma de las filas leídas no cuenta ninguno (la del
   vector consulta y las de las escrituras no se cuentan); y dada una fila cuya norma guardada se cambia por cero, por
   un NaN o por un infinito con un gancho de prueba, cuando una búsqueda exacta, una consulta o una búsqueda aproximada
   calculan su distancia, entonces fallan con la clase de error de daño; cuando un filtro previo la descarta, no
   fallan; y cuando el trabajador del índice la lee, su lote falla, el índice queda como antes y la fila sigue
   pendiente (NV6, VI13).
5. **AC-NV5** — Dada la comprobación de D12 de la raíz, cuando se ejecuta, entonces pasa: la biblioteca no tiene código
   no seguro fuera del Pager y la interfaz C; la dependencia de NV3 es la única dependencia directa nueva de la
   biblioteca y está anotada con su motivo en D12; y el informe de cierre muestra que ni ella ni sus dependencias
   compilan código C (NV3).
6. **AC-NV6** — Dado el banco, cuando se ejecutan W40 y W41, entonces su suma de comprobación es la de su referencia,
   el informe da su razón y su umbral de 0,80, cuenta 41 umbrales y lleva la línea del conjunto elegido; y en la
   ejecución reducida, sin umbral, con W41 por el camino exacto (NV5, NV7).
7. **AC-NV7** — Dado el equipo Linux de medición, cuando se hace el A/B de NV9, entonces la mediana de las razones del
   umbral L2 de 17.4, tope AVX2 frente a tope SSE2, es de al menos 1,3, y el informe da también las razones de W40 y del
   tope AVX-512, y dice si AVX-512 rinde menos que AVX2 (NV9).
8. **AC-NV8** — Dado el cierre de este PRD, cuando se revisa su informe, entonces incluye la comparación de NV8 con el
   radio del umbral coseno, la recall@10 y el conjunto elegido, y las mediciones de NV10 (NV8, NV10).

## Anotaciones a otros PRD

Este PRD cambia o precisa reglas de documentos anteriores, que llevarán las anotaciones del día de su cierre (en sus
traducciones también):

- [krummi.prd.md](../krummi.prd.md): D12, la dependencia de NV3 con su motivo; AC19, las cargas del banco incluyen W40 y
  W41.
- [benchmark.prd.md](../benchmark/benchmark.prd.md): K7 y *Salida*, el informe cuenta 41 umbrales y su cabecera lleva la
  línea del conjunto de instrucciones; K11, la tabla de cargas suma W40 y W41 con sus cantidades reducidas; AC-K2, los
  textos esperados del informe cambian por lo mismo, con la línea del conjunto fijada por la prueba.
- [tables-vector-indexes.prd.md](tables-vector-indexes.prd.md): VI2 (precisa: los mismos bits con cualquier conjunto
  de instrucciones, NV2); VI15 (la comparación de 17.4 con pgvector suma las consultas de coseno de NV8, que siguen
  VQ16); AC-VI10 y la anotación del 2026-11-25 (Windows vuelve a ser criterio para los núcleos, NV11).
- [tables-collation.prd.md](tables-collation.prd.md): IC11 y AC-IC12 (no ganar dependencias vale para plegar el texto;
  la biblioteca gana la de NV3).
- [queries.prd.md](../queries/queries.prd.md): CS14, las cargas de sobrecoste W40 y W41 (NV7).
- [queries-vectors.prd.md](../queries/queries-vectors.prd.md): VQ3 (precisa: idéntico bit a bit también con cualquier
  conjunto de instrucciones, NV2); VQ16 (añade W40, W41 y las consultas de coseno de la comparación, NV7, NV8).
- Diseño, documento 5: el resumen («Kernels are safe Rust», «No new dependency in v1»), *Determinism* (prohíbe elegir
  en tiempo de ejecución solo entre núcleos con distinto número de carriles), la tabla de enfoques de *Fast distance in
  safe Rust* (elige en tiempo de ejecución con una dependencia), la tabla de costes (la base SSE2 y la política de
  dependencias) y el diseño decidido («no unsafe and no dependency»): los núcleos siguen siendo Rust seguro en la
  biblioteca, con una dependencia que elige el conjunto en tiempo de ejecución (NV1, NV3).

## Referencias

- Padre: [tables-vector-indexes.prd.md](tables-vector-indexes.prd.md) (VI2, VI6, VI15, AC-VI10); su padre,
  [tables.prd.md](tables.prd.md) (N4, N11); la raíz, [krummi.prd.md](../krummi.prd.md) (D3, D12, G6, AC19).
- [queries.prd.md](../queries/queries.prd.md) (CS14); [queries-vectors.prd.md](../queries/queries-vectors.prd.md)
  (VQ3, VQ16); [queries-single-table.prd.md](../queries/queries-single-table.prd.md) (CU22);
  [benchmark.prd.md](../benchmark/benchmark.prd.md) (K7, K11, K13, AC-K2);
  [benchmark-krummi-voron.prd.md](../benchmark/benchmark-krummi-voron.prd.md) (B5);
  [tables-collation.prd.md](tables-collation.prd.md) (IC11, AC-IC12).
- Diseño de las tablas, documento 5: [05-vectors.md](../../../design/tables/05-vectors.md).
- Ejecución `vector-query-performance`: [informe](../../../../odd/done/queries/vector-query-performance-report.md);
  análisis de rendimiento de Codex: [2026-12-12-code.md](../../../reviews/queries-vectors-performance/2026-12-12-code.md).
