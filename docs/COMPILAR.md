# Compilar e instalar

Necesitas Rust estable reciente (1.97 o posterior; `rustup update stable`) y FFmpeg 5.1 o posterior.

## Linux (Ubuntu 24.04, Debian 12 o posteriores, y derivados)

```bash
sudo bash packaging/linux/deps.sh
cargo run --release -p ve-app
```

En otras distribuciones instala los equivalentes de los paquetes que aparecen en `packaging/linux/deps.sh`. Hace falta un controlador
gráfico con Vulkan (`mesa-vulkan-drivers` para Intel y AMD; el controlador propietario en NVIDIA).

## macOS (Apple Silicon o Intel, macOS 13 o posterior)

```bash
xcode-select --install     # solo la primera vez
bash packaging/macos/deps.sh
cargo run --release -p ve-app
```

`deps.sh` usa [Homebrew](https://brew.sh) para instalar FFmpeg y pkgconf.

La primera compilación tarda varios minutos. Las siguientes, segundos.

## Instaladores

| Sistema | Orden | Resultado |
|---|---|---|
| Linux | `bash packaging/linux/appimage.sh` | `dist/Montaje-<versión>-x86_64.AppImage` |
| macOS | `brew install dylibbundler && bash packaging/macos/dmg.sh` | `dist/Montaje-<versión>-arm64.dmg` |

También se generan en GitHub: pestaña **Actions → Instaladores → Run workflow**, o al subir una etiqueta `v*`. Los dos llevan FFmpeg
dentro, así que quien los use no tiene que instalar nada. El de Linux funciona en sistemas de 2024 o posteriores (Ubuntu 24.04, Debian 13,
Fedora 40); el de Mac, en la versión de macOS donde se creó o posterior.

### Aviso de seguridad en Mac

El `.dmg` lleva una firma local, no una de Apple. En otro Mac, el sistema avisará al abrirlo: hay que ir a *Ajustes del Sistema →
Privacidad y seguridad* y pulsar *Abrir igualmente*. Para evitarlo hace falta una cuenta de Apple Developer: firma con
`codesign --options runtime --sign "Developer ID Application: …"` y notariza con `xcrun notarytool submit`.

## Pruebas

```bash
cargo test --workspace                      # todo
cargo test -p ve-core                       # solo las reglas de edición: menos de un segundo
cargo clippy --workspace --all-targets      # avisos
cargo fmt --all                             # formato
```

Las pruebas de imagen necesitan una GPU o Vulkan por software (`mesa-vulkan-drivers`). Las de medios usan la orden `ffmpeg` para crear
archivos pequeños; si no está, se saltan y lo dicen.

## Problemas frecuentes

| Síntoma | Solución |
|---|---|
| `libavcodec not found` al compilar | Falta FFmpeg de desarrollo: vuelve a ejecutar `deps.sh` |
| `Unable to find libclang` | `sudo apt install libclang-dev`, o `xcode-select --install` en Mac |
| «No se encontró una GPU compatible» | Instala el controlador de Vulkan y comprueba con `vulkaninfo` |
| No suena nada en Linux | Comprueba que `pipewire-alsa` o `pulseaudio-alsa` está instalado |
