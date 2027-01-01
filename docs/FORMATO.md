# Formato de los archivos

## Proyecto: `.montaje`

Texto JSON legible. Se puede comparar y guardar en git.

```json
{
  "next_id": 218,
  "project": { "version": 1, "name": "…", "media": [], "textures": [], "scenes": [], "sequences": [], "active": 3 }
}
```

| Campo | Contenido |
|---|---|
| `next_id` | Primer número de identificación libre |
| `version` | Versión del formato. Un programa más nuevo convierte los archivos antiguos al abrirlos; uno más antiguo se niega a abrir los nuevos |
| `media` | Archivos usados: ruta, tipo, duración, tamaño, copia ligera |
| `textures` | Texturas pintadas: nombre, tamaño y ruta de su archivo `.pintura` |
| `scenes` | Escenas 3D completas: objetos, materiales, luces, cámaras, animación |
| `sequences` | Timelines: pistas de video y audio, grupos, master, marcas |
| `active` | La secuencia abierta |

**Tiempos.** Números enteros: 705 600 000 es un segundo. Un cuadro a 30 fps son 23 520 000.

**Rutas.** Relativas a la carpeta del proyecto, siempre que compartan carpeta raíz. Así el proyecto y sus archivos se pueden mover juntos a otro disco o a otro ordenador. Si
aun así falta algo, el programa ofrece buscarlo.

**Valores animables.** `{"base": 1.0, "keys": [{"t": 0, "value": 0.0, "interp": "Smooth"}, …]}`. Sin `keys` vale siempre `base`.

**Guardado seguro.** Se escribe en un archivo aparte y se cambia de nombre al final: un corte de luz no deja un proyecto a medias.

La descripción exacta de cada campo son los comentarios de [`core/src/project.rs`](../crates/core/src/project.rs) y
[`core/src/scene.rs`](../crates/core/src/scene.rs).

## Carpeta `<proyecto>_archivos`

Al lado del proyecto. Guarda las texturas pintadas. Hay que moverla junto con el `.montaje`.

## Textura: `.pintura`

Un solo archivo con todas las capas, comprimido y con suma de comprobación. Se abre y se edita en el área **Texturas**; para usarla
en otro programa, expórtala a PNG desde ahí.

## Lo que se puede borrar

Miniaturas, formas de onda y copias ligeras están en `~/.cache/montaje` (Linux) o `~/Library/Caches/montaje` (Mac). Se vuelven a crear solas.
