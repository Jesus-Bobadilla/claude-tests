# Los tres videos de ejemplo

Hechos con el propio programa. Los dos primeros se montan con código que llama a las mismas operaciones que la interfaz y luego se exportan
desde el archivo `.montaje` guardado, así que puedes abrirlos en el editor y cambiarlos. El tercero es una grabación real de la interfaz, montada también aquí.

| Video (en [`videos/`](videos)) | Proyecto | Qué enseña |
|---|---|---|
| **1. Un viaje** (1:47) | `proyectos/viaje.montaje` | Cortes al ritmo, fotos con movimiento, transiciones, corrección de color, LUT, máscaras animadas, clip compuesto, rampa de velocidad, reversa, cuadro congelado, modos de fusión, títulos animados, capa de ajuste, mezcla con fundidos. Al final, cuadrículas con todas las transiciones, efectos, modos de mezcla, animaciones de texto y máscaras |
| **2. 3D sobre video** (1:09) | `proyectos/tres_d.montaje` | Título 3D, personaje animado con sombra sobre una foto, video dentro de la escena 3D, luces con puntos clave al ritmo, textura pintada por capas, pantalla verde, materiales realistas, los 12 materiales listos bajo los 4 ambientes |
| **3. Tutorial** (1:58) | `proyectos/tutorial.montaje` | La interfaz en uso, con narración, música que baja sola al hablar, acercamientos y rótulos, y cada efecto de sonido aplicado a la propia voz |

### Dónde se ve cada cosa

| Capacidad | Dónde |
|---|---|
| Cortar, mover, añadir títulos, usar la interfaz entera | Tutorial, todo |
| Las 14 transiciones | Un viaje, 1:02 |
| Los 19 efectos de imagen, cada uno junto al original | Un viaje, 1:11 |
| Los 12 modos de mezcla | Un viaje, 1:19 |
| Las 7 animaciones de texto y las máscaras: rectángulo, elipse, forma libre, borde suave, al revés | Un viaje, 1:28 |
| Cámara rápida, lenta, hacia atrás y congelada | Un viaje, 0:45–0:54 |
| Clips compuestos, capa de ajuste, LUT, sonido repartido en buses | Un viaje, todo |
| Título 3D, modelo con esqueleto, sombra sobre la foto, video en una pantalla 3D, luces animadas | 3D sobre video, 0:00–0:24 |
| Textura pintada por capas, pantalla verde, productos | 3D sobre video, 0:24–0:49 |
| 12 materiales y 4 ambientes | 3D sobre video, 0:49 |
| Mezclador y música que baja sola al hablar | Tutorial, 0:42 |
| Los 7 efectos de sonido | Tutorial, 0:51 |

La prueba `the_films_show_everything` (en `crates/demos/src/cobertura.rs`) recorre las listas del programa y falla si algo de esto deja de
salir en algún video, también cuando se añade una transición o un efecto nuevo.

## Volver a crearlos

```bash
cargo run --release -p ve-demos -- demos                     # los tres, en demos/salida/
cargo run --release -p ve-demos -- demos viaje --draft       # solo uno, pequeño y rápido
cargo run --release -p ve-demos -- demos tres_d --frames 5,20  # cuadros sueltos, para mirar
cargo run --release -p ve-demos -- demos --projects          # solo los archivos .montaje
```

También con el programa: abre un proyecto y pulsa **Exportar**.

Las grabaciones del tutorial se repiten con `python3 demos/grabar/tutorial.py <programa montaje>`, que mueve un ratón y un teclado de verdad en una
pantalla virtual. Se hicieron en una máquina sin tarjeta gráfica: el reloj del programa va cinco veces más lento mientras se graba y el video se
acelera lo mismo, así que **la fluidez que se ve es la de un equipo con tarjeta gráfica, no una medida de velocidad**.

Las imágenes de la documentación se repiten con `python3 demos/grabar/imagenes.py <programa montaje>`.

## De dónde sale cada cosa

Autores y licencias de fotos, modelos y video: [`media/CREDITOS.md`](media/CREDITOS.md). La música y los efectos de sonido son originales y se
generan con `media/audio/componer_musica.py` y `sonidos.py`. Los videos resultantes se publican con licencia **CC BY-SA 4.0**, que es la que exigen las fotos.
