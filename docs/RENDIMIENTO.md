# Rendimiento: metas y mediciones

El plan fijó tres metas. Esta página dice qué se ha medido, en qué máquina y qué no se ha podido comprobar.

| Meta ([PLAN.md](PLAN.md)) | Resultado en el Mac medido | ¿Cumplida? |
|---|---|---|
| 1080p a 30 cuadros/s con 3 capas, color y 3D, sin perder cuadros | Del 96 al 99,7 % de los cuadros a tiempo leyendo los originales; del 99,7 al 100 % con copias ligeras | Con copias ligeras, sí. Con los originales, casi |
| Saltar a otro punto en menos de 150 ms | 46–55 ms con copias ligeras; 119–241 ms con los originales | Con copias ligeras, sí. Con los originales, a veces |
| 4K mediante copias ligeras; exportar siempre desde los originales | Así funciona, y hay pruebas automáticas que lo comprueban. No se ha medido con video 4K | Funciona; velocidad en 4K sin medir |

Los saltos son el valor normal (la mediana de 25). El peor de cada serie tarda más: de 292 a 361 ms con copias ligeras y de 584 a 808 ms
con los originales.

## Con qué se midió

- **Máquina:** el Mac que presta GitHub, un Apple M1 *virtual* con 3 núcleos y 7 GB. Tiene menos de la mitad de los núcleos de un M1 normal y
  comparte la máquina con otros, así que el resultado cambia bastante de una vez a otra. Por eso se mide tres veces seguidas.
- **Proyecto:** `demos/proyectos/velocidad.montaje`. Un video 1080p con corrección de color y curvas, dos videos más encima, un zorro 3D
  animado con su sombra, un texto y sonido. Es más de lo que pedía la meta.
- **Qué cuenta como «a tiempo»:** que en el momento exacto de un cuadro se dibuje ese cuadro, con todos sus videos al día. Si falta uno, la
  imagen sigue moviéndose con el anterior y el sonido no se corta, pero aquí cuenta como perdido.

## Mediciones

Tres repeticiones seguidas de `montaje medir`, a 1920×1080:

| | 1 | 2 | 3 |
|---|---:|---:|---:|
| Dibujar un cuadro (hay 33 ms) | 19,2 ms | 25,6 ms | 21,5 ms |
| A tiempo, leyendo con el procesador | 99,7 % | 97,7 % | 96,0 % |
| A tiempo, leyendo con el chip | 7,7 % | 97,3 % | 98,0 % |
| A tiempo, con copias ligeras | 99,7 % | 100 % | 100 % |
| Saltar, leyendo con el procesador | 241 ms | 178 ms | 119 ms |
| Saltar, leyendo con el chip | 309 ms | 249 ms | 317 ms |
| Saltar, con copias ligeras | 48 ms | 55 ms | 46 ms |
| Exportar con el procesador | 12,1 cuadros/s | 11,6 | 17,1 |
| Exportar con el chip | 15,2 cuadros/s | 31,1 | 39,9 |

<!--ULTIMA-->

## El chip gráfico

**Exportar.** En Mac (VideoToolbox) fue entre 1,3 y 2,7 veces más rápido. Una prueba automática escribe H.264 y H.265 con el chip, los vuelve
a leer y comprueba que cada cuadro está en su sitio y con su color. Viene apagado porque, al mismo tamaño de archivo, el procesador da
mejor imagen.

**Leer.** Es una preferencia, *Leer los videos con el chip gráfico*, y viene apagada por tres motivos medidos:

- saltar de un punto a otro es más lento;
- su velocidad es menos regular en la máquina medida;
- el Mac medido filtra un poco el color al entregarlo: la luz es idéntica, y el color difiere 0,5 de 255 de media y hasta 27 en bordes muy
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

- Ningún equipo físico: ni un portátil Mac, ni uno con Linux y gráfica Intel, AMD o NVIDIA. Un M1 de verdad debería dar mejores números que
  el virtual, pero es una suposición.
- Videos 4K.
- El chip en Linux (VAAPI).
