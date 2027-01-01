# Plan: editor de video en Rust

Estado: **ejecutado**. Este es el plan con el que se construyó el programa y se conserva por sus razones. Lo que hay de verdad está en
[ARQUITECTURA.md](ARQUITECTURA.md). Cambió durante la construcción:

| Plan | Lo que se hizo | Motivo |
|---|---|---|
| Deshacer con órdenes inversas | Copias inmutables del proyecto (`Arc<Project>`) | Más simple y exacto por construcción |
| Paneles acoplables con `egui_dock` | Áreas fijas con paneles que cambian de tamaño | Más fácil de entender para quien empieza |
| `rubato` para remuestrear | El remuestreador de FFmpeg (archivos) y uno propio (velocidad variable) | Una dependencia menos |
| 8 crates | 11: se añadieron `gpu`, `engine` y `demos` | Separar lo común, lo que une y los ejemplos |

## 1. Qué vamos a construir

Una aplicación de escritorio nativa para **Linux y macOS**, de código abierto, con cinco áreas que comparten un mismo proyecto:

| Área | Qué hace en la versión 1 |
|---|---|
| **Edición** | Varias pistas de video y audio; cortar, recortar, mover, combinar, transiciones, velocidad, texto, fotos |
| **Imagen y color** | Exposición, contraste, saturación, temperatura, curvas, ruedas de color, LUT, desenfoque, máscaras, croma |
| **Audio** | Mixer con canales, buses y master; volumen, paneo, EQ, compresor, reverb, medidores |
| **3D** | Importar modelos, visualizarlos, iluminarlos, animarlos y **verlos sobre el video** |
| **Texturas** | Pintar por capas, en plano 2D o directo sobre el modelo |

**Fuera de la versión 1:** modelado 3D (crear o esculpir mallas), simulación física, seguimiento de cámara
(*camera tracking*), plugins VST/CLAP, HDR, edición colaborativa, Windows. El diseño no los impide.

## 2. La idea central

> Todo lo que aparece en el timeline es un **clip** que, dado un instante `t`, devuelve una imagen con transparencia.

Un video, una foto, un texto y una escena 3D cumplen el mismo contrato. Así, superponer el animador 3D al video
no es una función especial: la escena es un clip en una pista superior. Se corta, se mueve, se corrige de color
y se exporta igual que los demás.

De ahí salen tres reglas para todo el proyecto:

1. **Una sola GPU compartida.** Video, 3D, pintura e interfaz usan el mismo dispositivo `wgpu`. Una textura recién
   pintada aparece en el modelo, y el modelo en el video, sin copias por CPU.
2. **Un solo sistema de keyframes.** La opacidad de un clip, el volumen de una pista y la rotación de un modelo se
   animan con el mismo código y el mismo editor de curvas.
3. **Un solo motor de render.** La vista previa y la exportación ejecutan el mismo código. Solo cambian la resolución
   y si se permite saltar cuadros.

## 3. Tecnología

Versiones comprobadas el 1 de enero de 2027. Compilan juntas en Linux con Rust 1.100 y sin duplicar `wgpu`.

| Pieza | Elección | Por qué |
|---|---|---|
| GPU | `wgpu` **30** | Vulkan en Linux y Metal en Mac con un solo código. Ya existe la 31, pero `egui` 0.38 exige la 30 |
| Interfaz | `egui`/`eframe` 0.38 + `egui_dock` | Paneles acoplables, y muestra texturas de `wgpu` directamente |
| Leer y exportar video | FFmpeg vía `ffmpeg-the-third` 6 | Admite FFmpeg 5.1 a 9.0. `ffmpeg-next`, más conocido, está en mantenimiento |
| Salida de audio | `cpal` 0.18 | CoreAudio en Mac; ALSA en Linux, con PipeWire opcional |
| Remuestreo | `rubato` | Para mezclar archivos de 44.1 y 48 kHz |
| Cambiar velocidad sin cambiar tono | `signalsmith-stretch` | Licencia MIT; incluye C++, así que se necesita un compilador de C++ |
| Modelos 3D | `gltf` (principal), `tobj` (OBJ), `ufbx` (FBX) | glTF/GLB trae materiales, esqueletos y animaciones. Blender lo exporta |
| Render 3D | **Propio**, pequeño, sobre `wgpu` | Ver abajo |
| Texto | `cosmic-text` | Acentos, emojis y escrituras complejas |
| Sonoridad | `ebur128` | Medir LUFS (YouTube, TV) |

**Por qué no Bevy para el 3D.** Bevy quiere controlar el ciclo de la aplicación y fija su propia versión de `wgpu`. Aquí
manda el timeline: el 3D debe dibujar el instante exacto que se le pide. Un renderer de alcance limitado (sección 7)
cuesta menos que adaptar un motor de juegos.

**Gizmo 3D propio.** Las flechas para mover y rotar se hacen a mano: `transform-gizmo-egui` sigue en `egui` 0.36.

## 4. Arquitectura

```mermaid
flowchart TB
    UI["app: interfaz egui"] -->|comandos| CORE["core: proyecto, timeline, keyframes, deshacer"]
    CORE -->|copia inmutable del proyecto| RENDER["render: compositor y efectos"]
    CORE -->|grafo de mezcla| AUDIO["audio: mixer"]
    MEDIA["media: FFmpeg, caché, proxies"] -->|cuadros| RENDER
    MEDIA -->|muestras| AUDIO
    S3D["scene3d: modelos y animación"] -->|RGBA| RENDER
    PAINT["paint: texturas por capas"] -->|texturas| S3D
    AUDIO -->|reloj maestro| RENDER
    RENDER -->|textura| UI
    RENDER --> EXPORT["export: codificación"]
    AUDIO --> EXPORT
```

```
crates/
  core/      modelo de datos, tiempo, comandos. Sin GPU, sin FFmpeg, sin interfaz
  media/     decodificar, miniaturas, formas de onda, proxies
  render/    compositor, efectos 2D, color, texto
  audio/     grafo de mezcla, efectos, medidores
  scene3d/   importar, renderer PBR, animación
  paint/     pinceles y capas
  export/    render completo a archivo
  app/       ventana, paneles, atajos
```

`core` no depende de nada pesado. Por eso toda la lógica de edición, donde más errores aparecen, se prueba en
milisegundos.

### Hilos

| Hilo | Trabajo | Regla |
|---|---|---|
| Interfaz | Dibujar y emitir comandos | Nunca espera al disco ni a FFmpeg |
| Decodificación (varios) | Adelantarse unos cuadros al cabezal | Cancelable al saltar a otro punto |
| Render | Componer el cuadro | Trabaja con una copia inmutable del proyecto |
| Audio (tiempo real) | Llenar el búfer de la tarjeta | Sin reservar memoria, sin candados, sin archivos |
| Exportación | Render completo | Nunca salta cuadros |

**Sincronía:** manda el audio. El video consulta qué muestra está sonando y enseña el cuadro que corresponde. Si se
atrasa, salta cuadros: un cuadro perdido casi no se nota, un chasquido de audio sí.

## 5. Modelo de datos

```rust
/// 1 segundo = 705_600_000 unidades. Divide exacto a 24, 25, 30, 60 y 29.97 fps, y a 44.1, 48 y 96 kHz.
struct Time(i64);

struct Project  { settings: Settings, media: Vec<MediaRef>, scenes: Vec<Scene3D>, sequences: Vec<Sequence> }
struct Sequence { video: Vec<Track>, audio: Vec<Track>, buses: Vec<Bus>, markers: Vec<Marker> }
struct Track    { clips: Vec<Clip>, muted: bool, locked: bool, /* mezcla, efectos */ }

struct Clip {
    source: Source,            // Video | Image | Text | Solid | Scene3D | Sequence | Audio
    start: Time,               // posición en el timeline
    duration: Time,
    source_in: Time,           // desde dónde se lee el original
    speed: Animated<f64>,
    transform: Transform2D,    // posición, escala, rotación, recorte, opacidad
    effects: Vec<Effect>,
    link: Option<LinkId>,      // video y audio que se mueven juntos
}

/// Cualquier valor animable del programa.
struct Animated<T> { base: T, keys: Vec<Keyframe<T>> }
```

- **Tiempo entero, nunca decimal.** Con segundos en `f64` aparecen huecos de un cuadro tras muchos cortes.
- **Edición no destructiva.** Cortar cambia números; el archivo original no se toca.
- **Deshacer con comandos.** Cada acción guarda su inversa. Arrastrar un control cuenta como una sola acción.
- **`Source::Sequence`** permite meter un timeline dentro de otro (clips compuestos).
- **Archivo de proyecto:** JSON con número de versión, rutas relativas, autoguardado y opción de reubicar archivos perdidos.

## 6. Imagen y audio

### Orden de render por cuadro

```
decodificar → YUV a RGB lineal → efectos del clip → transformar → mezclar pistas
           → corrección global → convertir a pantalla o archivo
```

Se compone en **luz lineal**, 16 bits flotantes por canal y alfa premultiplicado. Así los bordes transparentes, los
desenfoques y el 3D se mezclan bien con el video. Mezclar en sRGB directo deja halos oscuros.

| Grupo | Efectos de la versión 1 |
|---|---|
| Básico | Exposición, contraste, saturación, intensidad, temperatura, tinte, luces y sombras |
| Color | Curvas RGB, ruedas (sombras, medios, luces), LUT `.cube`, tono/saturación por color |
| Filtros | Desenfoque, enfoque, viñeta, grano, resplandor |
| Composición | Croma (pantalla verde), máscaras con borde suave, modos de fusión |
| Transiciones | Disolver, fundir a negro, cortinilla, deslizar |
| Análisis | Histograma, forma de onda, vectorscopio |

Cada efecto es un shader WGSL más una lista de parámetros. El panel de controles se genera a partir de esa lista, así que
añadir un efecto no exige escribir interfaz.

### Mixer

```
clip (volumen, fundidos) → pista (EQ, compresor, paneo, fader) → bus (reverb…) → master (limitador) → salida
```

- Por canal: fader, paneo, silenciar, solo, medidor de pico y RMS, ranuras de efectos.
- Efectos: EQ paramétrico, compresor, puerta de ruido, limitador, reverb, eco.
- Automatización de volumen y paneo con los mismos keyframes que el resto.
- Atenuar la música cuando alguien habla (*ducking*), con un compresor controlado por otra pista.
- Medidor LUFS en el master y normalización al exportar.

## 7. 3D y texturas

### Visualizador y animador

- **Importa** GLB/glTF, OBJ y FBX. Lo que no sea glTF se convierte a la misma estructura interna.
- **Renderer:** materiales PBR (color, metal, rugosidad, normal, emisión), luz de entorno HDRI, luces direccional,
  puntual y focal, sombras de la luz direccional, antialiasing.
- **Anima:** posición, rotación y escala de objetos, cámara, luces y materiales. También reproduce las animaciones que
  traiga el modelo (esqueletos y *morph targets*).
- **Edita** con gizmos, árbol de escena, hoja de tiempos y editor de curvas.

### Sobre el video

- El visor de la escena puede mostrar **el video del timeline detrás mientras animas**, en el cuadro exacto.
- **Plano receptor de sombra:** invisible, pero recoge la sombra del modelo. Hace que parezca apoyado en la escena real.
- **Video como textura:** un clip puede ser la pantalla de un televisor 3D.
- **Pasar por detrás de algo** del video se hace con una máscara en una pista superior.
- **Límite de la versión 1:** si la cámara real se mueve, el modelo no la sigue solo; se ajusta con keyframes.

### Editor de texturas

- Capas con opacidad y modos de fusión; pincel, borrador, relleno, degradado, sello, ruido procedural.
- Canales: color, rugosidad, metal, normal (a partir de un mapa de altura) y emisión.
- Pintar en el plano UV o **directamente sobre el modelo**, con resultado en vivo.
- Deshacer por bloques de 256×256 píxeles, para no guardar la textura entera en cada trazo.
- **Límite de la versión 1:** para pintar sobre el modelo, este debe traer coordenadas UV.

## 8. Interfaz

Los paneles se pueden mover y acoplar. Cada pestaña de arriba es una disposición guardada.

```
┌ Edición │ Color │ Audio │ 3D │ Texturas │ Exportar ─────────────────────┐
├──────────────┬──────────────────────────────────┬──────────────────────┤
│ Medios       │                                  │ Inspector            │
│ Efectos      │          Vista previa            │  Transformar         │
│ Escenas 3D   │    (gizmos 2D y 3D encima)       │  Color               │
│              │                                  │  Efectos             │
│              │       ◀◀   ▶   ▶▶   00:00:12:08  │  ◆ keyframes         │
├──────────────┴──────────────────────────────────┴──────────────────────┤
│ V3  Título          ▒▒▒▒▒▒                                              │
│ V2  Escena 3D            ▓▓▓▓▓▓▓▓▓▓▓▓   ← el animador, sobre el video   │
│ V1  Video           ████████╳███████████████                           │
│ A1  Voz             ∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿                               │
│ A2  Música          ∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿∿                         │
└─────────────────────────────────────────────────────────────────────────┘
```

Atajos estándar: `Espacio` reproducir, `J K L` transporte, `I O` entrada y salida, `C` cortar, `V` seleccionar, imán activable.

## 9. Fases

Cada fase termina con algo que se puede usar. El tamaño es relativo.

| # | Fase | Contenido | Lista cuando… | Tamaño |
|---|---|---|---|---|
| 0 | **Cimientos** | Workspace, CI, ventana, reproducir un video con audio, un GLB girando encima | El audio sigue sincronizado tras 10 minutos y el modelo se ve sobre el video, en Linux y en Mac | M |
| 1 | **Timeline** | Pistas, cortar, recortar, mover, imán, enlazar, miniaturas, formas de onda, deshacer, guardar | Editas 20 clips, cierras, abres y todo sigue igual | L |
| 2 | **Exportar** | H.264 + AAC en MP4, cola, progreso, proxies | Exportas un video completo y cada cuadro coincide con la vista previa. **Primer editor usable** | M |
| 3 | **Imagen** | Fotos, texto, transformar, keyframes, curvas, color, transiciones, croma, máscaras | Un video con títulos, corrección de color y fotos animadas | L |
| 4 | **3D** | Importar, visor, materiales, luces, sombras, animador, video de fondo | Un modelo animado con sombra, integrado en un video y exportado | L |
| 5 | **Mixer** | Canales, buses, efectos, automatización, LUFS | Voz con EQ y compresor, y música que baja sola al hablar | M |
| 6 | **Texturas** | Capas, pinceles, canales, pintar sobre el modelo | Pintas el modelo y el cambio se ve al instante en el video | M |
| 7 | **Pulido** | Decodificación y codificación por GPU, instaladores, atajos editables, recuperación tras fallo | Se instala y funciona en un equipo limpio | M |

Se hacen todas, en este orden. El volumen básico por clip y por pista ya existe desde la fase 1; la 5 añade el mixer completo.

La fase 0 une video, audio y 3D desde el primer día a propósito: si esa combinación va a dar problemas, conviene
saberlo antes de construir encima.

### Objetivos de rendimiento

- 1080p a 30 fps, con 3 capas, color y una escena 3D, sin perder cuadros en un portátil normal (Apple Silicon base o gráfica integrada reciente).
- Saltar a otro punto: menos de 150 ms hasta ver el cuadro.
- 4K mediante proxies; exportación siempre desde los originales.

Son metas. Las mediciones están en [RENDIMIENTO.md](RENDIMIENTO.md).

## 10. Riesgos y pruebas

| Riesgo | Cómo se controla |
|---|---|
| Saltar dentro de un video H.264 es lento, porque hay que decodificar desde el último cuadro clave | Proxies con muchos cuadros clave, caché de cuadros, peticiones cancelables |
| Audio y video se separan, sobre todo en grabaciones de celular con fps variable | Reloj maestro de audio y uso de la marca de tiempo de cada cuadro, no de su número |
| Colores distintos entre vista previa y archivo | Leer la matriz y el rango de cada video; comparar cuadros automáticamente |
| Empaquetar FFmpeg en dos sistemas | CI en Linux y macOS desde la fase 0 |
| La fase 0 funciona en Linux y falla en Mac | La pruebas en los dos antes de seguir con la fase 1 |
| `egui` cambia en cada versión | Actualizar solo entre fases; aislar el timeline en su propio módulo |
| El proyecto crece sin fin | No se empieza una fase sin cerrar la anterior |

**Pruebas automáticas**

- *Edición:* secuencias aleatorias de operaciones. Nunca quedan clips solapados y deshacer todo devuelve el estado inicial.
- *Imagen:* comparar cuadros con referencias guardadas, usando Vulkan por software.
- *Audio:* tonos conocidos a la entrada, nivel y frecuencia esperados a la salida.
- *Exportación:* exportar, volver a leer, comprobar duración, número de cuadros y sincronía.

**Lo que no se puede probar en la nube:** el entorno donde trabaja Claude no tiene GPU ni altavoces. La fluidez, el sonido
y el rendimiento real hay que comprobarlos en tus equipos al final de cada fase.

### Ya comprobado

Una prueba desechable, fuera del repositorio, confirmó en Linux que:

- Todas las librerías de la sección 3 compilan juntas (3 min 28 s desde cero en 4 núcleos).
- Un video 1080p se decodifica con FFmpeg, sube a la GPU, recibe encima un polígono en perspectiva semitransparente y
  vuelve como imagen correcta.
- Detalle para la fase 0: hay que vaciar el decodificador al llegar al final. Sin ese paso se perdieron los 2 últimos
  cuadros de 120.

- Las dependencias escritas en Rust pasan la comprobación de tipos para Mac con Apple Silicon (`cargo check`), con Metal y
  CoreAudio. Las que incluyen C o C++ (FFmpeg, `ufbx`, `signalsmith-stretch`) necesitan un Mac para comprobarse.
- Las licencias declaradas por todas las dependencias de la prueba son compatibles con GPL-3.0.

Entonces no se había probado a ejecutar nada en un Mac. Lo que se comprobó después está en [PROBAR_EN_MAC.md](PROBAR_EN_MAC.md) y
[RENDIMIENTO.md](RENDIMIENTO.md).

## 11. Decisiones tomadas

| Tema | Decisión | Motivo |
|---|---|---|
| Sistemas | Linux y macOS | Son los que usas. Nada en el diseño impide Windows más adelante |
| Licencia | **GPL-3.0 o posterior** | La vía más simple siendo código abierto: permite usar `x264` y cualquier FFmpeg con partes GPL. Consecuencia: quien distribuya una versión modificada debe publicar su código |
| Orden | 3D antes que el mixer | Tu preferencia |
| Idioma | Español, con los textos en un archivo aparte | Añadir inglés después no exige tocar el código |
| Exportar | MP4 (H.264 + AAC) y **ProRes 4444 con transparencia** | El segundo permite llevar una animación 3D sola a otro editor |
| Codificar por GPU | VideoToolbox en Mac y VAAPI en Linux, en la fase 7 | Hasta entonces `x264` por CPU, igual en los dos sistemas |
| FFmpeg | El del sistema al desarrollar (`apt`, `brew`); incluido en los instaladores | Compilar sencillo y usuario final sin instalar nada |
| Instaladores | AppImage en Linux, `.dmg` en Mac | Un solo archivo en cada uno |

El repositorio ya es público, así que las pruebas en Linux y Mac de GitHub Actions no gastan cuota.

Queda una cosa que solo te toca a ti, y no bloquea el inicio:

- **Firma en Mac.** Sin una cuenta de pago de Apple Developer, macOS avisa al abrir la app descargada y hay que autorizarla a
  mano. Para usarla tú, compilada en tu Mac, no hace falta.

## 12. Tareas por fase

### Fase 0: Cimientos
1. Workspace con los ocho crates, licencia, formato, lints y CI en Linux y macOS.
2. `core`: `Time` con conversión exacta a cuadros y muestras, y sus pruebas.
3. `media`: abrir un archivo, leer fps, color, rotación y duración; decodificar, saltar a un punto y vaciar al final.
4. `render`: YUV a RGB lineal en la GPU y mezcla de capas con alfa.
5. `audio`: salida con `cpal`, cola sin candados y reloj maestro.
6. `scene3d`: cargar un GLB y dibujarlo con alfa, color base y una luz.
7. `app`: ventana con vista previa, reproducir, pausar y barra de posición.

### Fase 1: Timeline
1. Modelo de pistas y clips, con las reglas que impiden solapamientos.
2. Comandos: insertar, cortar, recortar, mover, borrar, borrar cerrando hueco, enlazar. Deshacer y rehacer.
3. Pruebas con secuencias aleatorias de operaciones.
4. Widget del timeline: zoom, desplazamiento, selección múltiple, imán, arrastrar desde Medios.
5. Miniaturas y formas de onda en segundo plano, guardadas en caché.
6. Reproducción de varias pistas, con caché de cuadros y volumen básico.
7. Guardar, abrir, autoguardar y reubicar archivos perdidos.

### Fase 2: Exportar
1. Render completo sin saltar cuadros, a cualquier resolución y fps.
2. MP4 con `x264` y AAC; ajustes por calidad y plantillas (YouTube, vertical, máxima calidad).
3. ProRes 4444 con transparencia.
4. Cola en segundo plano, con progreso y cancelar.
5. Proxies automáticos para archivos pesados.
6. Prueba automática: lo exportado coincide con la vista previa dentro de la tolerancia de compresión.

### Fase 3: Imagen
1. Fotos (PNG, JPEG, WebP, TIFF) y texto con fuente, borde y sombra.
2. Transformar con controles sobre la imagen: mover, escalar, rotar, recortar.
3. Keyframes y editor de curvas, compartidos con 3D y audio.
4. Sistema de efectos con panel generado, y los efectos básicos y de color de la sección 6.
5. Curvas, ruedas, LUT e instrumentos de análisis.
6. Transiciones, modos de fusión, croma y máscaras.

### Fase 4: 3D
1. Importar glTF, OBJ y FBX a una estructura común, con aviso claro de lo que no se admite.
2. Materiales PBR, luz de entorno, tipos de luz, sombras, antialiasing.
3. Visor con cámara orbital, rejilla, selección y gizmos propios.
4. Esqueletos, *morph targets* y animaciones del archivo.
5. Animador: keyframes de objetos, cámara, luces y materiales.
6. Escena como clip: video de fondo al animar, plano receptor de sombra y video como textura.

### Fase 5: Mixer
1. Grafo de pista a bus a master, con compensación de retardo entre efectos.
2. Interfaz: faders, paneo, silenciar, solo, medidores.
3. EQ, compresor, puerta, limitador, reverb y eco, cada uno con pruebas de señal.
4. Automatización, *ducking*, velocidad sin cambiar el tono, LUFS y normalización.

### Fase 6: Texturas
1. Documento por capas con modos de fusión y deshacer por bloques.
2. Pincel con tamaño, dureza, flujo y espaciado; borrador, relleno, degradado, sello, ruido.
3. Lienzo UV con la malla dibujada encima.
4. Pintar sobre el modelo: del cursor al triángulo y a la coordenada UV, sin costuras visibles.
5. Canales de material y exportar a PNG.

### Fase 7: Pulido
1. Decodificar y codificar con VideoToolbox y VAAPI.
2. Atajos editables (`Cmd` en Mac, `Ctrl` en Linux), disposiciones guardadas.
3. Recuperación tras un cierre inesperado.
4. Medir contra los objetivos de la sección 9 y corregir.
5. AppImage, `.dmg`, manual breve y proyecto de ejemplo.

### Al cerrar cada fase
- Pruebas, formato y lints en verde en los dos sistemas.
- Instrucciones para ejecutarla y una lista corta de lo que debes mirar y escuchar en tus equipos.
- Informe de lo que quedó pendiente o no se pudo comprobar.
