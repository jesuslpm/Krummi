# Banco comparativo de Krummi

- Fecha: 2026-11-28 21:24 (UTC+00:00)
- Ejecución: completa, solo Krummi y Voron
- Sistema: Windows 11 Pro 10.0.26200
- Procesador: 13th Gen Intel(R) Core(TM) i9-13980HX, 32 núcleos lógicos
- Núcleos: 16 lógicos de rendimiento de 32 (los motores se miden en ellos)
- Memoria: 64 GiB
- Disco: NVMe SAMSUNG MZVL22T0HBLB-00B00, NTFS
- Krummi: 30a65b137454 (con cambios sin confirmar)
- Motores: Voron 7.2.7 (.NET 10.0.5)
- Rust: 1.99.0
- Repeticiones: 1 previa y 3 medidas, mediana

## Resultado

Krummi cumple 28 de 35 umbrales. Incumple: `carga-al-azar`, `carga-masiva`, `reutilizacion`, `multivalor-carga`, `consulta-lecturas`, `consulta-intervalos`, `consulta-intervalos-de-indice`.

## Operaciones por segundo

| Carga | Krummi | Voron | Krummi / Voron | Umbral |
|---|---|---|---|---|
| carga-en-orden | 1.967.962 | 990.959 | 1,98 | cumple |
| carga-al-azar | 117.218 | 158.273 | 0,74 | incumple |
| carga-masiva | 429.032 | 574.306 | 0,74 | incumple |
| escrituras-sueltas | 11.468 | 10.435 | 1,09 | cumple |
| escrituras-concurrentes-4 | 23.712 | 10.342 | 2,29 | cumple |
| escrituras-concurrentes-16 | 17.418 | 9.681 | 1,79 | cumple |
| lecturas-al-azar | 1.441.568 | 1.380.362 | 1,04 | cumple |
| lecturas-al-azar-4 | 3.120.470 | 3.499.162 | 0,89 | cumple |
| lecturas-al-azar-16 | 4.424.482 | 4.162.612 | 1,06 | cumple |
| recorrido | 51.391.687 | 15.616.874 | 3,29 | cumple |
| intervalos | 27.480.507 | 26.460.934 | 1,03 | cumple |
| lecturas-con-escritor | 1.979.477 | 2.193.646 | 0,90 | cumple |
| escritor-con-lectores | 66.669 | 65.979 | 1,01 | cumple |
| borrado | 121.434 | 147.426 | 0,82 | cumple |
| reutilizacion | 111.360 | 149.846 | 0,74 | incumple |
| apertura | 65 | 2 | 26,80 | cumple |
| valores-grandes-carga | 11.052 | 7.479 | 1,47 | cumple |
| valores-grandes-lectura | 226.160 | 112.590 | 2,00 | cumple |
| multivalor-carga | 112.286 | 170.768 | 0,65 | incumple |
| multivalor-lectura | 17.025.566 | 7.068.801 | 2,40 | cumple |
| tamano-fijo-carga | 208.615 | 215.214 | 0,96 | cumple |
| tamano-fijo-lectura | 3.397.453 | 2.980.898 | 1,13 | cumple |
| tabla-insercion-en-orden | 829.394 | 512.715 | 1,61 | cumple |
| tabla-insercion-al-azar | 140.532 | 156.209 | 0,89 | cumple |
| tabla-carga-masiva | 856.072 | 696.316 | 1,22 | cumple |
| tabla-lecturas | 1.256.400 | 1.244.103 | 1,00 | cumple |
| tabla-intervalos | 19.746.414 | 17.436.375 | 1,13 | cumple |
| tabla-actualizacion | 172.489 | 178.222 | 0,96 | cumple |
| tabla-borrado | 159.927 | 75.915 | 2,10 | cumple |
| tabla-insercion-con-indices | 80.363 | 71.765 | 1,11 | cumple |
| tabla-busqueda-por-indice | 471.005 | 396.425 | 1,18 | cumple |
| tabla-intervalos-de-indice | 1.453.655 | 1.503.492 | 0,96 | cumple |
| consulta-lecturas | 418.277 | no aplica | 0,33 | incumple |
| consulta-intervalos | 4.282.709 | no aplica | 0,21 | incumple |
| consulta-intervalos-de-indice | 1.152.436 | no aplica | 0,79 | incumple |

En las cargas de consulta, *Krummi / Voron* es la razón entre la sentencia y su operación directa en Krummi.

## Tamaño del almacén (bytes)

| Carga | Krummi | Voron |
|---|---|---|
| carga-en-orden | 134.217.728 | 234.881.348 |
| carga-al-azar | 268.435.456 | 671.088.964 |
| carga-masiva | 268.435.456 | 402.719.044 |
| borrado | 268.435.456 | 671.088.964 |
| reutilizacion | 268.435.456 | 671.088.964 |
| valores-grandes-carga | 536.870.912 | 671.088.964 |
| multivalor-carga | 33.554.432 | 536.871.236 |
| tamano-fijo-carga | 33.554.432 | 570.425.668 |
| tabla-insercion-en-orden | 134.217.728 | 369.099.076 |
| tabla-insercion-al-azar | 268.435.456 | 671.088.964 |
| tabla-carga-masiva | 134.217.728 | 402.719.044 |
| tabla-borrado | 134.217.728 | 671.088.964 |
| tabla-insercion-con-indices | 268.435.456 | 1.073.742.148 |

## Opciones cambiadas

Ninguna.
