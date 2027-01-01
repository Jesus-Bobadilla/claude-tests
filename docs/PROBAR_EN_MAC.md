# Probar Montaje en tu Mac

Una media hora. Los pasos marcados con ★ son los más importantes: si tienes poco tiempo, haz esos.

> **Ya probado** en enero de 2027, en un MacBook Pro M3 Max con macOS 27.2.1 y el `.dmg` creado en ese mismo Mac. Faltan por comprobar: cómo se
> oye el sonido, quitar los auriculares mientras suena, videos grabados con un teléfono, un modelo `.fbx` y el aviso de seguridad de un `.dmg`
> descargado.

## 1. Instalar

Hace falta un Mac con Apple Silicon y **macOS 15 o posterior** (un `.dmg` hecho en tu Mac pide la versión que tenías al crearlo) ( → *Acerca de este Mac*). Con uno anterior, [compílalo](COMPILAR.md).

1. En GitHub, con tu sesión iniciada: **Actions → Instaladores →** la última ejecución con marca verde **→ Artifacts → Montaje-macos**.
2. Abre el `.zip`, luego el `.dmg`, y **arrastra Montaje a Aplicaciones**. No lo abras desde la ventana del disco.
3. ★ Ábrelo desde Aplicaciones. El Mac avisará de que no conoce al autor, porque la firma no es de Apple. Ve a *Ajustes del Sistema →
   Privacidad y seguridad* y pulsa **Abrir igualmente**.

Si en vez de eso dice que está «dañado», escribe en Terminal `xattr -dr com.apple.quarantine /Applications/Montaje.app`. Ese comando quita
la marca de «descargado de internet» solo a esta aplicación.

## 2. Medir la velocidad ★

En Terminal. La descarga ocupa unos 400 MB, por los videos de ejemplo.

```bash
cd ~/Downloads
git clone --depth 1 https://github.com/Jesus-Bobadilla/claude-tests montaje && cd montaje
/Applications/Montaje.app/Contents/MacOS/montaje medir demos/proyectos/velocidad.montaje 2>&1 | tee ~/Desktop/medicion.txt
```

Tarda unos minutos y deja el resultado en `medicion.txt`, en el escritorio. Cierra antes los programas pesados. Lo que se busca: dibujar un
cuadro en menos de 33 ms, casi el 100 % de los cuadros a tiempo y saltos de menos de 150 ms. [Compáralo](RENDIMIENTO.md) con otros Mac.

## 3. Abrir un proyecto hecho

- [ ] ★ **⌘O** abre la ventana de archivos del Mac. Elige `demos/proyectos/viaje.montaje`.
- [ ] ★ <kbd>Espacio</kbd> reproduce. El sonido sale limpio por los altavoces, sin chasquidos, y va a la vez que la imagen.
- [ ] ★ Mientras suena, conecta o quita unos auriculares. El sonido debería seguir, aunque se corte un momento.
- [ ] Haz doble clic en un `.montaje` desde Finder: se abre en Montaje.
- [ ] Arrastra la línea roja por la línea de tiempo: la imagen la sigue.
- [ ] Abre `tres_d.montaje` y mira las pestañas **3D** y **Texturas**.

## 4. Hacer un video tuyo

Con archivos tuyos, mejor grabados con el teléfono.

- [ ] ★ Arrastra videos y fotos desde Finder a la ventana. Los verticales salen derechos.
- [ ] Ponlos en la línea de tiempo, corta con <kbd>S</kbd>, borra un trozo y deshaz con **⌘Z**.
- [ ] Añade un título y una transición.
- [ ] **Color**: prueba un estilo y compara con el original.
- [ ] **Audio**: añade música y usa **Bajar la música cuando alguien habla**.
- [ ] **3D**: pon un *Título 3D* encima del video. ★ Si tienes un modelo `.fbx`, suéltalo también.
- [ ] **Texturas**: pinta sobre el modelo.
- [ ] ★ **⌘S** guarda. Cierra el programa, ábrelo de nuevo y comprueba que todo sigue igual.
- [ ] ★ Cambia algo y pulsa **⌘Q**: pregunta si quieres guardar.

## 5. Exportar

- [ ] Exporta como **YouTube y redes** y abre el archivo con QuickTime. Imagen, color y sonido son los de la vista previa.
- [ ] ★ Repite con **Ajustes finos → Usar la tarjeta gráfica para ir más rápido**. Debería tardar menos y verse casi igual.
- [ ] Exporta con **Fondo transparente** y ponlo encima de otro video.

## 6. Las pruebas automáticas (opcional)

Hacen falta [Rust](https://rustup.rs) y [Homebrew](https://brew.sh). Desde la carpeta `montaje`:

```bash
bash packaging/macos/deps.sh && cargo test --workspace
```

## Si algo falla

Apunta qué hiciste, qué esperabas y qué pasó, con una captura (**⌘⇧4**). Para ver los mensajes del programa, ábrelo desde Terminal y copia lo
que escriba:

```bash
/Applications/Montaje.app/Contents/MacOS/montaje
```
