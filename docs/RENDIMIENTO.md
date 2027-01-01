# Rendimiento: metas y mediciones

El plan fijó tres metas. Esta página dice qué se ha medido, en qué máquina y qué no se ha podido comprobar.

| Meta ([PLAN.md](PLAN.md)) | Resultado en un MacBook Pro M3 Max | ¿Cumplida? |
|---|---|---|
| 1080p a 30 cuadros/s con 3 capas, color y 3D, sin perder cuadros | El 100 % a tiempo, con o sin copias ligeras. Dibujar un cuadro cuesta de 2,2 a 2,6 ms de los 33 que hay | Sí |
| Saltar a otro punto en menos de 150 ms | Con copias ligeras, de 7 a 8 ms. Con los originales 1080p, de 46 a 49 ms | Sí |
| 4K mediante copias ligeras; exportar siempre desde los originales | El 100 % a tiempo y saltos de 7 a 8 ms | Sí |

Lo único que pasa de 150 ms es saltar por un original 4K sin copia ligera: unos 224 ms con el procesador. Para eso están las copias.

Los saltos son el valor normal (la mediana de 25). El peor de cada serie tarda más: en el M3 Max, de 30 a 36 ms con copias ligeras, 114 ms con
originales 1080p y 539 ms con originales 4K.

## Con qué se midió

- **MacBook Pro (Mac15,10):** Apple M3 Max con 14 núcleos y 36 GB, macOS 27.2.1, enchufado y sin programas pesados abiertos. Enero de 2027.
- **El Mac que presta GitHub:** un Apple M1 *virtual* con 3 núcleos y 7 GB. Tiene menos de la mitad de los núcleos de un M1 normal y comparte
  la máquina con otros, así que el resultado cambia bastante de una vez a otra. Sirve de caso difícil.
- **Proyecto:** `demos/proyectos/velocidad.montaje`. Un video 1080p con corrección de color y curvas, dos videos más encima, un zorro 3D
  animado con su sombra, un texto y sonido. Es más de lo que pedía la meta.
- **Qué cuenta como «a tiempo»:** que en el momento exacto de un cuadro se dibuje ese cuadro, con todos sus videos al día. Si falta uno, la
  imagen sigue moviéndose con el más cercano y el sonido sigue a su ritmo, pero aquí cuenta como perdido.

Siempre son tres repeticiones seguidas de `montaje medir`, con la vista previa a 1920×1080. A la derecha, lo mismo con el video de fondo en 4K.

## MacBook Pro M3 Max

| | 1080p | | | 4K | | |
|---|---:|---:|---:|---:|---:|---:|
| Dibujar un cuadro (hay 33 ms) | 2,6 ms | 2,2 | 2,2 | 2,2 | 2,3 | 2,4 |
| A tiempo, con copias ligeras | 100 % | 100 | 100 | 100 | 100 | 100 |
| A tiempo, leyendo con el procesador | 100 % | 100 | 100 | 100 | 100 | 100 |
| A tiempo, leyendo con el chip | 100 % | 100 | 100 | 100 | 100 | 100 |
| Saltar, con copias ligeras | 8 ms | 7 | 8 | 8 | 7 | 7 |
| Saltar, leyendo con el procesador | 46 ms | 48 | 49 | 224 | 222 | 224 |
| Saltar, leyendo con el chip | 120 ms | 121 | 117 | 565 | 568 | 545 |
| Exportar con el procesador (cuadros/s) | 116 | 116 | 117 | 106 | 106 | 106 |
| Exportar con el chip (cuadros/s) | 255 | 259 | 251 | 196 | 198 | 198 |

Las demos, a 1080p con el procesador: `viaje` tarda 31 s, `tres_d` 14 s y `tutorial` 16 s. Duran entre 1 y 2 minutos.

## M1 virtual de GitHub

| | 1080p | | | 4K | | |
|---|---:|---:|---:|---:|---:|---:|
| Dibujar un cuadro (hay 33 ms) | 27,8 ms | 38,3 | 25,2 | 24,0 | 20,9 | 19,5 |
| A tiempo, con copias ligeras | 99,0 % | 99,3 | 99,7 | 100 | 100 | 100 |
| A tiempo, leyendo con el procesador | 94,3 % | 82,7 | 98,3 | 93,3 | 93,7 | 94,3 |
| A tiempo, leyendo con el chip | 93,7 % | 95,7 | 97,3 | 39,3 | 48,0 | 77,7 |
| Saltar, con copias ligeras | 54 ms | 50 | 60 | 72 | 41 | 43 |
| Saltar, leyendo con el procesador | 149 ms | 191 | 188 | 919 | 881 | 818 |
| Saltar, leyendo con el chip | 316 ms | 307 | 320 | 1047 | 1096 | 1018 |
| Exportar con el procesador (cuadros/s) | 13,3 | 13,0 | 11,7 | 10,9 | 12,9 | 13,9 |
| Exportar con el chip (cuadros/s) | 17,0 | 28,7 | 22,8 | 26,2 | 25,5 | 23,6 |

En esta máquina se cumplían las metas con copias ligeras, salvo de 1 a 3 cuadros perdidos de cada 300 en 1080p, y una tanda avisó de un corte
de sonido. Los peores saltos llegaban a 400 ms con copias ligeras, 600 ms con originales 1080p y 2 s con originales 4K.

Los cuadros que no llegan a tiempo leyendo con el procesador se ven como mucho 0,03 s tarde. Leyendo con el chip el retraso llegó a 0,1 s en
1080p y a 0,8 s en 4K.

En otras tandas del mismo día los números bailan: leyendo los originales 1080p con el procesador hubo entre el 83 y el 99,7 % a tiempo, y una
vez, leyendo con el chip, solo el 7,7 %. Con copias ligeras, nunca menos del 94,7 %.

## El chip gráfico

**Exportar.** En Mac (VideoToolbox) fue unas 2 veces más rápido en el M3 Max, y entre 1,2 y 2,7 en el M1 virtual. Una
prueba automática escribe H.264 y H.265 con el chip, los vuelve a leer y comprueba que cada cuadro está en su sitio y con su color. Viene
apagado porque, al mismo tamaño de archivo, el procesador da mejor imagen.

**Leer.** Es una preferencia, *Leer los videos con el chip gráfico*, y viene apagada por tres motivos medidos:

- saltar de un punto a otro es más lento;
- en el M1 virtual reproduce de forma menos regular, y con 4K claramente peor que el procesador. En el M3 Max va igual de bien;
- el Mac filtra un poco el color al entregarlo: la luz es idéntica, y el color difiere 0,5 de 255 de media y hasta 27 en bordes muy
  marcados. Le pasa igual a la orden `ffmpeg`, sin este programa.

Nada de esto toca el archivo final: al exportar, los videos originales siempre se leen con el procesador.

**Linux.** El código para VAAPI (Intel y AMD) está hecho y tiene la misma prueba, que se ejecuta sola donde haya un chip compatible. **No se ha
podido probar con un chip de verdad.** Si falla al abrirse, el programa sigue con el procesador.

## Qué se mejoró al medir

La primera medición dio un 60 % de cuadros a tiempo y 214 ms por salto. Desde entonces:

1. Al saltar no se descodifican los cuadros que ningún otro necesita. En un video corriente son la mitad.
2. No se vuelve a dibujar mientras no llegue nada nuevo, para no quitar tiempo a los cuadros que faltan.
3. Tras un salto se espera un instante al cuadro bueno, en vez de dibujar antes el viejo.
4. En pausa se preparan los cuadros siguientes, para que al reproducir no haya un tirón.

## Mide tu equipo

```bash
montaje medir mi_proyecto.montaje
```

Dice cuánto cuesta dibujar cada fila, cuántos cuadros llegan a tiempo, cuánto tarda un salto y a qué velocidad exporta, con el procesador y
con el chip. Si va justo, en este orden: crea copias ligeras de los videos pesados, baja la calidad de la vista previa junto a **Ajustar** y
prueba la lectura con el chip.

## Lo que falta por comprobar

- Un Mac más modesto que el M3 Max. Un M1 o M2 normal debería quedar entre las dos tablas, pero es una suposición.
- Un equipo físico con Linux y gráfica Intel, AMD o NVIDIA.
- Videos 4K grabados con una cámara: el de la prueba es una ampliación de `viaje.mp4`.
- El chip en Linux (VAAPI).
