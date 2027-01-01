<div align="center">
<img src="assets/montaje.png" width="96" alt="">

# Montaje

**Editor de video de escritorio para Linux y Mac, hecho en Rust.**
Video, fotos, color, mezcla de sonido, animación 3D y pintura de texturas en un solo programa, sobre la misma línea de tiempo.

![Montaje editando un video](docs/imagenes/editar.png)
</div>

## Qué hace

| | |
|---|---|
| **Editar** | Las pistas que quieras de video y sonido. Cortar, recortar, mover con imán, transiciones, velocidad y rampas, reversa, cuadro congelado, clips compuestos, títulos animados, máscaras, 12 modos de mezcla |
| **Color** | Luz, contraste, saturación, temperatura, curvas, ruedas, color por color, archivos LUT, estilos de un clic y medidores |
| **Audio** | Mezclador con una columna por pista, grupos y sonido final; ecualizador, compresor, puerta, limitador, reverberación y eco; la música baja sola cuando hablas; volumen medido en LUFS |
| **3D** | Modelos glTF, OBJ y FBX, textos en 3D, luces, cámara y animación con puntos clave. **Una escena 3D es un clip**: se pone encima del video como cualquier otro |
| **Texturas** | Pintar por capas en plano o directamente sobre el modelo, con relieve, brillo y metal |
| **Exportar** | MP4 (H.264 y H.265), ProRes con transparencia, GIF, PNG, WAV y MP3, con tamaños listos para YouTube, TikTok o Instagram |

Todo se puede animar, todo se puede deshacer, y lo que ves al editar sale de los mismos cálculos que lo que exportas.

## Empezar

```bash
git clone https://github.com/Jesus-Bobadilla/claude-tests montaje && cd montaje
bash packaging/macos/deps.sh          # en Mac
sudo bash packaging/linux/deps.sh     # en Ubuntu o Debian
cargo run --release -p ve-app
```

Hace falta [Rust](https://rustup.rs). Los detalles y los instaladores están en [docs/COMPILAR.md](docs/COMPILAR.md).

Después: arrastra un video a la ventana, arrástralo a la línea de tiempo, pulsa <kbd>S</kbd> para cortar y **Exportar** para terminar.
El [manual](docs/MANUAL.md) lo explica todo paso a paso.

## Tres videos hechos con Montaje

| | |
|---|---|
| [Un viaje](demos/videos/viaje.mp4) | Fotos, color, transiciones, capas y velocidad, al ritmo de la música |
| [3D sobre video](demos/videos/tres_d.mp4) | Títulos y personajes 3D sobre fotos y video, texturas pintadas, pantalla verde |
| [Tutorial](demos/videos/tutorial.mp4) | El programa en uso, explicado con voz |

Los proyectos están en [`demos/`](demos/README.md): ábrelos en el editor y mira cómo están hechos.

## Documentación

- [Manual de uso](docs/MANUAL.md)
- [Atajos de teclado](docs/ATAJOS.md) · [Efectos, transiciones y mezclas](docs/EFECTOS.md)
- [Compilar e instalar](docs/COMPILAR.md) · [Probarlo en tu Mac](docs/PROBAR_EN_MAC.md) · [Rendimiento medido](docs/RENDIMIENTO.md)
- Para programar: [Arquitectura](docs/ARQUITECTURA.md) · [Formato de los proyectos](docs/FORMATO.md) · [Plan original](docs/PLAN.md)

## Desde la terminal

```bash
montaje exportar boda.montaje boda.mp4 --altura 1080 --calidad alta --volumen -14
montaje cuadro boda.montaje 12.5 portada.png
montaje medir boda.montaje            # cómo de rápido va este equipo
```

## Licencia

Código: [GPL-3.0 o posterior](LICENSE). Fotos, modelos y videos de `demos/`: cada uno con la suya, en [CREDITOS.md](demos/media/CREDITOS.md);
los videos de ejemplo son CC BY-SA 4.0.
