# Banco comparativo de Krummi

- Fecha: 2026-11-28 21:17 (UTC+00:00)
- Ejecución: completa, solo Krummi y Voron
- Sistema: Ubuntu 26.04 (Linux 7.0.0-44-generic)
- Procesador: AMD Ryzen 7 8700G w/ Radeon 780M Graphics, 16 núcleos lógicos
- Núcleos: sin fijar (el sistema no distingue núcleos de rendimiento)
- Memoria: 31 GiB
- Disco: FO-SSD-PLUS2TB, xfs
- Krummi: 4d2b2559010e
- Motores: Voron 7.2.7 (.NET 10.0.15)
- Rust: 1.99.0
- Repeticiones: 1 previa y 3 medidas, mediana

## Resultado

Krummi cumple 33 de 35 umbrales. Incumple: `consulta-lecturas`, `consulta-intervalos`.

## Operaciones por segundo

| Carga | Krummi | Voron | Krummi / Voron | Umbral |
|---|---|---|---|---|
| carga-en-orden | 3.352.769 | 1.650.164 | 2,03 | cumple |
| carga-al-azar | 249.149 | 206.867 | 1,20 | cumple |
| carga-masiva | 842.128 | 741.210 | 1,13 | cumple |
| escrituras-sueltas | 63.451 | 26.817 | 2,36 | cumple |
| escrituras-concurrentes-4 | 72.234 | 25.556 | 2,82 | cumple |
| escrituras-concurrentes-16 | 63.051 | 36.605 | 1,72 | cumple |
| lecturas-al-azar | 2.032.051 | 1.854.199 | 1,09 | cumple |
| lecturas-al-azar-4 | 7.780.420 | 7.058.747 | 1,10 | cumple |
| lecturas-al-azar-16 | 24.845.907 | 18.680.418 | 1,33 | cumple |
| recorrido | 43.882.732 | 14.910.651 | 2,94 | cumple |
| intervalos | 32.383.231 | 25.291.091 | 1,28 | cumple |
| lecturas-con-escritor | 5.135.056 | 4.277.581 | 1,20 | cumple |
| escritor-con-lectores | 256.727 | 168.500 | 1,52 | cumple |
| borrado | 253.778 | 194.239 | 1,30 | cumple |
| reutilizacion | 239.701 | 195.657 | 1,22 | cumple |
| apertura | 4.952 | 6 | 775,00 | cumple |
| valores-grandes-carga | 10.403 | 8.755 | 1,18 | cumple |
| valores-grandes-lectura | 528.264 | 157.515 | 3,35 | cumple |
| multivalor-carga | 278.075 | 230.515 | 1,20 | cumple |
| multivalor-lectura | 20.212.498 | 7.229.148 | 2,79 | cumple |
| tamano-fijo-carga | 303.542 | 245.277 | 1,23 | cumple |
| tamano-fijo-lectura | 5.222.193 | 4.335.495 | 1,20 | cumple |
| tabla-insercion-en-orden | 1.183.059 | 857.138 | 1,38 | cumple |
| tabla-insercion-al-azar | 217.522 | 198.518 | 1,09 | cumple |
| tabla-carga-masiva | 1.123.181 | 960.526 | 1,16 | cumple |
| tabla-lecturas | 1.687.815 | 1.566.765 | 1,07 | cumple |
| tabla-intervalos | 24.796.596 | 20.747.389 | 1,19 | cumple |
| tabla-actualizacion | 276.237 | 242.590 | 1,13 | cumple |
| tabla-borrado | 255.852 | 106.073 | 2,41 | cumple |
| tabla-insercion-con-indices | 119.802 | 96.443 | 1,24 | cumple |
| tabla-busqueda-por-indice | 706.351 | 598.404 | 1,18 | cumple |
| tabla-intervalos-de-indice | 1.809.500 | 2.005.304 | 0,90 | cumple |
| consulta-lecturas | 781.960 | no aplica | 0,46 | incumple |
| consulta-intervalos | 6.304.438 | no aplica | 0,25 | incumple |
| consulta-intervalos-de-indice | 1.450.293 | no aplica | 0,80 | cumple |

En las cargas de consulta, *Krummi / Voron* es la razón entre la sentencia y su operación directa en Krummi.

## Tamaño del almacén (bytes)

| Carga | Krummi | Voron |
|---|---|---|
| carga-en-orden | 134.217.728 | 335.544.644 |
| carga-al-azar | 268.435.456 | 671.088.964 |
| carga-masiva | 268.435.456 | 402.719.044 |
| borrado | 268.435.456 | 671.088.964 |
| reutilizacion | 268.435.456 | 671.088.964 |
| valores-grandes-carga | 536.870.912 | 939.524.420 |
| multivalor-carga | 33.554.432 | 536.871.236 |
| tamano-fijo-carga | 33.554.432 | 570.425.668 |
| tabla-insercion-en-orden | 134.217.728 | 469.762.372 |
| tabla-insercion-al-azar | 268.435.456 | 671.088.964 |
| tabla-carga-masiva | 134.217.728 | 402.719.044 |
| tabla-borrado | 134.217.728 | 671.088.964 |
| tabla-insercion-con-indices | 268.435.456 | 1.073.742.148 |

## Opciones cambiadas

Ninguna.
