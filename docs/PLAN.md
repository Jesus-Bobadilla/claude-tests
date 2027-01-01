# Plan: editor de video en Rust

Estado: **propuesta, sin código todavía**. Las decisiones que faltan están en la [sección 11](#11-decisiones-abiertas).

## 1. Qué vamos a construir

Una aplicación de escritorio nativa con cinco áreas que comparten un mismo proyecto:

| Área | Qué hace en la versión 1 |
|---|---|
| **Edición** | Varias pistas de video y audio; cortar, recortar, mover, combinar, transiciones, velocidad, texto, fotos |
| **Imagen y color** | Exposición, contraste, saturación, temperatura, curvas, ruedas de color, LUT, desenfoque, máscaras, croma |
| **Audio** | Mixer con canales, buses y master; volumen, paneo, EQ, compresor, reverb, medidores |
| **3D** | Importar modelos, visualizarlos, iluminarlos, animarlos y **verlos sobre el video** |
| **Texturas** | Pintar por capas, en plano 2D o directo sobre el modelo |

**Fuera de la versión 1:** modelado 3D (crear o esculpir mallas), simulación física, seguimiento de cámara
(*camera tracking*), plugins VST/CLAP, HDR, edición colaborativa. El diseño no los impide.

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
| GPU | `wgpu` **30** | Vulkan, Metal y DX12 con un solo código. Ya existe la 31, pero `egui` 0.38 exige la 30 |
| Interfaz | `egui`/`eframe` 0.38 + `egui_dock` | Paneles acoplables, y muestra texturas de `wgpu` directamente |
| Leer y exportar video | FFmpeg vía `ffmpeg-the-third` 6 | Admite FFmpeg 5.1 a 9.0. `ffmpeg-next`, más conocido, está en mantenimiento |
| Salida de audio | `cpal` 0.18 | Windows, macOS y Linux |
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
| 0 | **Cimientos** | Workspace, CI, ventana, reproducir un video con audio, un GLB girando encima | El audio sigue sincronizado tras 10 minutos y el modelo se ve sobre el video | M |
| 1 | **Timeline** | Pistas, cortar, recortar, mover, imán, enlazar, miniaturas, formas de onda, deshacer, guardar | Editas 20 clips, cierras, abres y todo sigue igual | L |
| 2 | **Exportar** | H.264 + AAC en MP4, cola, progreso, proxies | Exportas un video completo y cada cuadro coincide con la vista previa. **Primer editor usable** | M |
| 3 | **Imagen** | Fotos, texto, transformar, keyframes, curvas, color, transiciones, croma, máscaras | Un video con títulos, corrección de color y fotos animadas | L |
| 4 | **Mixer** | Canales, buses, efectos, automatización, LUFS | Voz con EQ y compresor, y música que baja sola al hablar | M |
| 5 | **3D** | Importar, visor, materiales, luces, sombras, animador, video de fondo | Un modelo animado con sombra, integrado en un video y exportado | L |
| 6 | **Texturas** | Capas, pinceles, canales, pintar sobre el modelo | Pintas el modelo y el cambio se ve al instante en el video | M |
| 7 | **Pulido** | Decodificación y codificación por GPU, instaladores, atajos editables, recuperación tras fallo | Se instala y funciona en un equipo limpio | M |

Después de la fase 3, las fases 4 y 5 son independientes y se puede cambiar su orden. La 6 necesita la 5.

La fase 0 une video, audio y 3D desde el primer día a propósito: si esa combinación va a dar problemas, conviene
saberlo antes de construir encima.

### Objetivos de rendimiento

- 1080p a 30 fps, con 3 capas, color y una escena 3D, sin perder cuadros en un portátil normal.
- Saltar a otro punto: menos de 150 ms hasta ver el cuadro.
- 4K mediante proxies; exportación siempre desde los originales.

Son metas, no mediciones. Se medirán desde la fase 0.

## 10. Riesgos y pruebas

| Riesgo | Cómo se controla |
|---|---|
| Saltar dentro de un video H.264 es lento, porque hay que decodificar desde el último cuadro clave | Proxies con muchos cuadros clave, caché de cuadros, peticiones cancelables |
| Audio y video se separan, sobre todo en grabaciones de celular con fps variable | Reloj maestro de audio y uso de la marca de tiempo de cada cuadro, no de su número |
| Colores distintos entre vista previa y archivo | Leer la matriz y el rango de cada video; comparar cuadros automáticamente |
| Empaquetar FFmpeg en tres sistemas | CI en los tres desde la fase 0 |
| `egui` cambia en cada versión | Actualizar solo entre fases; aislar el timeline en su propio módulo |
| El proyecto crece sin fin | No se empieza una fase sin cerrar la anterior |

**Pruebas automáticas**

- *Edición:* secuencias aleatorias de operaciones. Nunca quedan clips solapados y deshacer todo devuelve el estado inicial.
- *Imagen:* comparar cuadros con referencias guardadas, usando Vulkan por software.
- *Audio:* tonos conocidos a la entrada, nivel y frecuencia esperados a la salida.
- *Exportación:* exportar, volver a leer, comprobar duración, número de cuadros y sincronía.

**Lo que no se puede probar en la nube:** el entorno donde trabaja Claude no tiene GPU ni altavoces. La fluidez, el sonido
y el rendimiento real hay que comprobarlos en tu computadora al final de cada fase.

### Ya comprobado

Una prueba desechable, fuera del repositorio, confirmó en Linux que:

- Todas las librerías de la sección 3 compilan juntas (3 min 28 s desde cero en 4 núcleos).
- Un video 1080p se decodifica con FFmpeg, sube a la GPU, recibe encima un polígono en perspectiva semitransparente y
  vuelve como imagen correcta.
- Detalle para la fase 0: hay que vaciar el decodificador al llegar al final. Sin ese paso se perdieron los 2 últimos
  cuadros de 120.

No se ha probado aún: Windows, macOS, reproducción de audio, ni la interfaz en pantalla.

## 11. Decisiones abiertas

| Decisión | Propuesta | Qué cambia |
|---|---|---|
| ¿En qué sistema lo usarás? | Los tres, con prioridad al tuyo | Dónde se prueba primero y qué aceleración de video se hace antes |
| ¿Uso personal, código abierto o producto cerrado? | Personal o abierto | El codificador `x264` es GPL: en un producto cerrado hay que usar otro, como los de la GPU o del sistema |
| ¿Qué va primero tras la fase 3? | 3D | El orden de las fases 4 y 5 |
| ¿Idioma de la interfaz? | Español, con textos preparados para traducir | Barato ahora, costoso después |
