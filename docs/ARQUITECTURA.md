# Arquitectura

Para quien quiera entender o cambiar el código. El porqué de cada elección está en [PLAN.md](PLAN.md); aquí está lo que hay.

## Las piezas

```mermaid
flowchart TB
    APP["ve-app<br/>ventana, paneles, atajos"] --> ENGINE["ve-engine<br/>une todo; nunca espera"]
    APP --> EXPORT["ve-export<br/>archivo final; nunca salta nada"]
    EXPORT --> ENGINE
    ENGINE --> RENDER["ve-render<br/>compositor 2D, efectos, texto"]
    ENGINE --> SCENE["ve-scene3d<br/>modelos, luces, sombras"]
    ENGINE --> PAINT["ve-paint<br/>texturas por capas"]
    ENGINE --> AUDIO["ve-audio<br/>mezclador y reproducción"]
    ENGINE --> MEDIA["ve-media<br/>FFmpeg: leer y escribir"]
    RENDER --> GPU["ve-gpu<br/>dispositivo wgpu compartido"]
    SCENE --> GPU
    PAINT --> GPU
    GPU --> CORE["ve-core<br/>el documento y sus reglas"]
    AUDIO --> CORE
    MEDIA --> CORE
```

| Crate | Qué hace | No hace |
|---|---|---|
| `ve-core` | Proyecto, timeline, keyframes, catálogo de efectos, deshacer, archivo `.montaje` | Nada de GPU, FFmpeg ni ventanas |
| `ve-gpu` | Crear el dispositivo, texturas, leer resultados, color sRGB ↔ lineal | Decidir qué se dibuja |
| `ve-media` | Decodificar con caché, sonido, miniaturas, formas de onda, copias ligeras, codificar | Conocer el timeline |
| `ve-render` | Un cuadro 2D completo: clips, efectos, máscaras, transiciones, texto, medidores de color | 3D: lo pide por el trait `SceneSource` |
| `ve-scene3d` | Importar glTF, OBJ y FBX; dibujar; elegir con el ratón; flechas de mover y girar | Saber de dónde salen los videos: trait `SceneAssets` |
| `ve-paint` | Documento de pintura: capas, pinceles, deshacer propio, pintar sobre modelos | Ventanas |
| `ve-audio` | Mezclar cualquier tramo (puro) y reproducirlo en tiempo real | Leer archivos: trait `AudioSource` |
| `ve-engine` | `Engine` para la interfaz, `Offline` para exportar, `Stage` para dibujar | Editar el proyecto |
| `ve-export` | Ajustes, progreso, cola, volumen final | |
| `ve-app` | Todo lo que se ve | Reglas de edición |
| `ve-demos` | Construye y exporta los videos de ejemplo con las mismas piezas | Forma parte del programa |

`ve-core` no depende de nada pesado, así que las reglas de edición se prueban en menos de un segundo.

## Un cuadro, de principio a fin

1. `Engine::preview(tamaño)` pregunta al reproductor de audio en qué instante está: **el sonido es el reloj**.
2. `Stage::render` recorre las pistas de abajo arriba. `Track::state_at(t)` dice qué hay: nada, un clip o una transición.
3. Cada clip da una imagen: cuadro de video (`FrameSource`), texto, color, otra secuencia o escena 3D (`SceneSource`).
4. Se aplican sus efectos, recorte y máscaras; se coloca; se mezcla.
5. El resultado, en luz lineal y 16 bits, se convierte a sRGB para la pantalla o el archivo.

La vista previa y la exportación ejecutan ese mismo código. Solo cambia quién entrega los cuadros:

| | Vista previa | Exportar |
|---|---|---|
| Cuadros | `RealtimeFrames`: el mejor que haya, y encarga el que falta | `BlockingFrames`: espera el exacto |
| Modelos 3D y texturas | Se leen en otro hilo y aparecen al llegar | Se leen antes de dibujar |
| Falta algo | Deja el cuadro anterior un momento, y avisa si no existe | Error con el nombre del archivo |
| Archivos | Copia ligera si existe | Siempre el original |
| Sonido | `Player`, al ritmo de la tarjeta | `Mixer`, tan rápido como pueda |

## Reglas que no hay que romper

- **Tiempo entero.** `Time` cuenta 705 600 000 partes por segundo: divide exacto a todas las cadencias y frecuencias habituales. Nunca
  se guarda un instante en segundos con decimales.
- **El proyecto es inmutable al compartirse.** La interfaz lo cambia a través de `Editor`; los demás reciben un `Arc<Project>` y nunca ven
  un estado a medias.
- **Deshacer guarda copias, no órdenes inversas.** Cada paso conserva el proyecto anterior entero, hasta 300 pasos. Un proyecto es una lista
  de decisiones, no de imágenes: el de la demo 1 ocupa 236 KB. Así no existe el error de «la orden inversa no deshacía todo».
- **Luz lineal y alfa premultiplicado** en todas las texturas de trabajo (`WORK_FORMAT`). Las distancias de los efectos se miden en
  píxeles de la secuencia, así que se ven igual a cualquier tamaño de vista previa.
- **El hilo de la tarjeta de sonido no espera.** Solo lee de una cola; mezclar y leer archivos ocurre en otro hilo.
- **Un instante cae en un solo cuadro.** Usa `Clip::picture_time` para saber qué cuadro de un video toca: cuenta velocidad, rampas y marcha atrás.
- **La interfaz no espera.** Si algo tarda, va a un hilo y avisa con `set_waker`.

## Hilos

| Hilo | Qué hace |
|---|---|
| Interfaz | Dibuja, recibe ratón y teclado, pide cuadros a la GPU |
| Decodificadores | Van por delante del cabezal, en la dirección de reproducción |
| Mezcla | Mantiene llena una cola de unos 85 ms |
| Tarjeta de sonido | Vacía esa cola |
| Trabajos | Analizar archivos, miniaturas, formas de onda, copias ligeras |
| Exportar | Una exportación tras otra, con su propia copia del proyecto |

## Dónde tocar para…

| Quiero… | Archivo |
|---|---|
| Añadir un efecto de imagen | Definirlo en `core/src/effects.rs`, dibujarlo en `render/src/ops.rs` y sus shaders, nombrarlo en `app/lang/es.json`. Los controles aparecen solos |
| Añadir un efecto de sonido | `core/src/effects.rs` y `audio/src/fx/` |
| Añadir una transición | `TransitionKind` en `core/src/project.rs` y el compositor |
| Cambiar una regla de edición | `core/src/ops.rs`. Hay una prueba que hace miles de ediciones al azar y comprueba que nada se rompe |
| Añadir un formato de exportación | `media/src/encode.rs` y `Format` en `export/src/lib.rs` |
| Traducir el programa | Copiar `app/lang/es*.json` y cargarlo en `app/src/i18n.rs` |
| Cambiar el formato de proyecto | Subir `FORMAT_VERSION` y añadir el paso en `migrate` (`core/src/io.rs`) |

## Pruebas

- **Reglas de edición:** propiedades sobre secuencias aleatorias de operaciones (nada se solapa, deshacer vuelve al estado exacto).
- **Imagen:** se dibuja en la GPU (o en una simulada por software) y se comparan píxeles con valores calculados.
- **Sonido:** se mezclan tonos y se miden niveles, curvas y retrasos; la sonoridad se contrasta con FFmpeg.
- **3D:** luz, sombras y selección contra el cálculo exacto.
- **Exportar:** se escriben archivos reales y se vuelven a leer.
