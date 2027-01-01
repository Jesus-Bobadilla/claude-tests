# Manual de Montaje

Montaje tiene cinco pestañas arriba (**Editar**, **Color**, **Audio**, **3D** y **Texturas**) y un botón **Exportar**. Las cinco trabajan
sobre el mismo proyecto: lo que cambias en una se ve al momento en las demás.

- [Tu primer video en cinco pasos](#tu-primer-video-en-cinco-pasos)
- [Editar](#editar) · [Color](#color) · [Audio](#audio) · [3D](#3d) · [Texturas](#texturas) · [Exportar](#exportar)
- [Animar cualquier cosa](#animar-cualquier-cosa)
- [Guardar y recuperar](#guardar-y-recuperar) · [Preguntas frecuentes](#preguntas-frecuentes)

Otras páginas: [todos los atajos](ATAJOS.md) · [todos los efectos](EFECTOS.md) · [instalar](COMPILAR.md)

> En Mac, donde aquí dice <kbd>Ctrl</kbd> usa <kbd>⌘</kbd>.

## Tu primer video en cinco pasos

1. **Trae tus archivos.** Arrástralos desde tu carpeta a la ventana, o pulsa **Importar archivos**.
2. **Ponlos en orden.** Arrástralos a la línea de tiempo, abajo. Con doble clic se añaden donde está la línea roja.
3. **Corta lo que sobra.** Lleva la línea roja al sitio, pulsa <kbd>S</kbd>, haz clic en el trozo que no quieres y pulsa <kbd>Supr</kbd>.
4. **Añade un texto o música.** El texto está en **Textos**: un clic y escribe sobre la imagen. La música se arrastra como un video.
5. **Exporta.** Pulsa **Exportar**, elige para qué es y pulsa otra vez.

¿Algo salió mal? <kbd>Ctrl</kbd>+<kbd>Z</kbd> deshace todos los pasos que quieras.

## Editar

![La pestaña Editar](imagenes/editar.png)

A la izquierda, lo que puedes añadir; en el centro, tu video; a la derecha, los ajustes de lo que elijas; abajo, la línea de tiempo.
Arrastra el borde de un panel para hacerlo más grande o más pequeño; el programa lo recuerda la próxima vez.

### La línea de tiempo

Las pistas de arriba tapan a las de abajo. Las azules son de imagen y las verdes de sonido.

| Para… | Haz esto |
|---|---|
| Cortar donde está la línea roja | <kbd>S</kbd>, o el botón **Cortar** |
| Cortar con el ratón | <kbd>C</kbd> (cuchilla) y clic en el clip. <kbd>V</kbd> para terminar |
| Alargar o acortar | Arrastra el borde del clip |
| …moviendo también lo que sigue | Con <kbd>Mayús</kbd> mientras arrastras el borde |
| …moviendo el corte entre dos clips | Con <kbd>Ctrl</kbd> mientras arrastras el borde |
| Insertar un clip entre otros sin tapar nada | Con <kbd>Ctrl</kbd> mientras lo arrastras |
| Copiar arrastrando | Con <kbd>Alt</kbd> |
| Cambiar qué parte del video se ve, sin moverlo | <kbd>Ctrl</kbd>+<kbd>Alt</kbd> y arrastra |
| Borrar y cerrar el hueco | <kbd>Mayús</kbd>+<kbd>Supr</kbd> |
| Acercar o alejar | <kbd>Ctrl</kbd> y la rueda. <kbd>Mayús</kbd>+<kbd>Z</kbd> lo muestra todo |
| Poner un marcador | <kbd>M</kbd> |

Si al cerrar un hueco se descolocaría lo que suena o se ve debajo (por ejemplo, la música), el hueco se queda y un aviso lo explica. Arrastra los
clips para juntarlos.

El **imán** hace que los clips se peguen a los bordes, a los marcadores y a la línea roja. Se quita con <kbd>N</kbd>.

Con el botón derecho sobre un clip están además la velocidad, **Invertir**, **Congelar fotograma**, **Separar audio y video** y
**Crear clip compuesto**, que junta varios clips en uno solo. Con doble clic se entra en él y con **Volver** se sale.

### Textos, transiciones, efectos y elementos

- **Textos**: títulos, rótulos y subtítulos. Un clic lo añade; después escribe encima de la imagen. Letra, borde, sombra, caja y animación están a la derecha.
- **Transiciones**: arrástrala al corte entre dos clips. Tira de sus bordes en la línea de tiempo para que dure más o menos.
- **Efectos**: elige un clip y haz clic en el efecto. Se ajusta a la derecha.
- **Elementos**: colores lisos, degradados, escenas 3D y la **capa de ajuste**, cuyos efectos cambian todo lo que tiene debajo.

### Posición, tamaño y máscaras

Haz clic en la imagen: aparecen un marco y unos puntos para moverla, girarla y cambiar su tamaño. Con el botón de recortar se quita lo
que sobra por los lados.

Una **máscara** deja ver solo una parte del clip, o esconde esa parte: caja, óvalo o forma libre. Para aplicar un efecto solo a una zona, pon una
copia del clip en la pista de arriba (arrástralo con <kbd>Alt</kbd>), dale el efecto y recórtala con una máscara.

### Velocidad

En **Velocidad** hay valores de un clic y tres **rampas** hechas: *Acelerar*, *Frenar* y *Cámara lenta en el centro*. Un número negativo va
hacia atrás. El sonido mantiene su tono si dejas encendido **Mantener el tono de la voz**.

### Videos pesados

Si un video va a tirones, haz clic derecho en él en **Medios** y elige **Crear copia ligera**. Solo se usa para editar: al exportar se lee
siempre el original. También puedes bajar la calidad de la vista previa junto a **Ajustar**.

Con videos 4K, crea siempre la copia ligera: es lo que más ayuda. En **Preferencias** también está **Leer los videos con el chip gráfico**, que
descarga al procesador; según el equipo va mejor o peor. Cuánto da el tuyo lo dice `montaje medir` ([mediciones](RENDIMIENTO.md)).

## Color

![La pestaña Color](imagenes/color.png)

Elige un clip en la fila de abajo y prueba en este orden:

1. **Mejorar automáticamente** mide la imagen y corrige la luz y los tonos raros.
2. Un **estilo** (Cálido, Cine, Atardecer, Noche…) con la **fuerza** que quieras.
3. Los ajustes de **Luz y color** para rematar: brillo, contraste, color, frío o cálido.

**Comparar** enseña el antes y el después a la vez; arrastra la línea blanca. **Ver original** lo muestra mientras lo mantienes pulsado.

Cuando te guste, **Aplicar a todo** lo lleva a los demás clips, o lo pone en una sola capa que cubre el video entero.

Para ir más lejos: **Curvas**, **Ruedas de color**, **Color por color** (cambia solo el azul del cielo, por ejemplo) y **Estilo desde un
archivo**, para usar LUT `.cube`. Los **Medidores** dicen con precisión si algo está quemado o demasiado oscuro, y cada uno trae su explicación.

## Audio

![La pestaña Audio](imagenes/audio.png)

Cada pista tiene su columna en el **Mezclador**: volumen, lado por el que suena, silenciar y escuchar sola. **Sonido final** es la suma de todas.

- **Estilos de sonido**: un clic para *Voz clara*, *Podcast*, *Sin ruido*, *Radio antigua*, *Catedral*… Son efectos normales que luego puedes retocar.
- **Bajar la música cuando alguien habla**: di en qué pista está la voz y en cuál la música, y pulsa **Hacerlo**.
- **Igualar volumen**: mide todo el video y te dice si suena flojo o fuerte para internet, podcast o televisión. **Arreglarlo** lo corrige.
- **Grabar movimientos**: enciéndelo, reproduce y mueve un volumen. El movimiento se repetirá solo.
- **Grupos**: juntan varias pistas, por ejemplo todas las voces, para cambiarlas a la vez. También sirven para compartir un eco.

Si se enciende la luz roja de una pista, está sonando demasiado fuerte.

## 3D

![La pestaña 3D](imagenes/3d.png)

Una escena 3D es un clip como los demás. Se coloca sobre tu video y deja ver lo que hay detrás.

**Empieza por una escena hecha**: *Título 3D*, *Producto girando*, *Personaje sobre el video* o *Pantalla en una habitación*. Después cambia
lo que quieras. Para usar un modelo tuyo, suelta un archivo `.glb`, `.gltf`, `.obj` o `.fbx`; los de Sketchfab o Blender funcionan.

### Mirar y mover

- **Ver sobre mi video** muestra el resultado, con tu video detrás. **Vista libre** te deja girar alrededor sin cambiarlo.
- En la vista libre: arrastra para girar, rueda para acercar, botón derecho para desplazar.
- Haz clic en un objeto y tira de las flechas. <kbd>W</kbd> mueve, <kbd>E</kbd> gira y <kbd>R</kbd> cambia el tamaño.
- **Mover la cámara** cambia desde dónde se ve la escena en tu video. **Usar esta vista como cámara** copia la vista libre.

### Que parezca parte del video

Añade un **Suelo para sombras**: no se ve, pero recoge la sombra del objeto y parece apoyado en tu video. Luego gira el **Sol** para que la
luz venga del mismo lado que en la imagen, y elige el **Ambiente** más parecido.

### Animar

Abajo hay movimientos de un clic: *Girar*, *Flotar*, *Entrar desde abajo*, *Rebotar*, *Latido*, *Órbita de cámara* y *Acercarse*. Para hacer el tuyo:

1. Enciende **Grabar movimiento**.
2. Ve a otro momento.
3. Mueve el objeto. Repite.

Si el modelo trae sus propios movimientos (andar, correr…), se eligen en **Movimientos del modelo**.

### Materiales y pantallas

Cada parte tiene color, metal, rugosidad y brillo, y hay materiales listos: oro, vidrio, madera, neón… En **Imagen** puedes poner una foto o un
**video** de tu proyecto sobre el objeto. **Pintar textura** lo abre en la pestaña Texturas, y **Quitar la pintura** deja solo el material.

## Texturas

![La pestaña Texturas](imagenes/texturas.png)

Pinta directamente sobre el objeto (**Modelo**), sobre la textura desplegada (**Lienzo**) o ves los dos a la vez (**Ambos**).

- **Herramientas**: pincel, borrar, rellenar, gotero, suavizar, difuminar, clonar y degradado. Con <kbd>Alt</kbd>, el pincel toma el color de lo que señalas.
- **Material**: no solo cambia el color. *Metal*, *Oro* u *Óxido* cambian también el brillo y el relieve; *Luz* hace que la pintura brille sola.
- **Simetría**: pinta los dos lados a la vez.
- **Capas**: pintura, relleno, imagen o patrones como mármol, óxido o piedra. Se reordenan arrastrándolas.

Botón derecho para girar el objeto y rueda para acercarte. El botón de arriba a la derecha guarda la textura como imágenes PNG, para usarla en otro programa.

## Exportar

![La pantalla Exportar](imagenes/exportar.png)

Elige para qué es el video. Si dudas, **YouTube y redes**.

| Opción | Para qué |
|---|---|
| YouTube y redes | Se ve bien en todas partes |
| TikTok, Reels y Shorts | Vertical |
| Mensajes | Ligero, para WhatsApp o correo |
| Máxima calidad | Para guardarlo |
| Archivo pequeño | La mitad de espacio, para equipos recientes |
| Fondo transparente | Para ponerlo encima de otro video |
| GIF · Solo el sonido | Trozos cortos · Un MP3 |

Mientras se crea puedes seguir editando, y puedes poner varios en la cola. Para exportar solo una parte, marca el principio y el final
en la línea de tiempo con <kbd>I</kbd> y <kbd>O</kbd>. **Guardar este cuadro como imagen** crea una portada.

En **Ajustes finos** están el formato, el tamaño, los fotogramas por segundo, la calidad, el ajuste de volumen y el uso de la tarjeta gráfica.

Un video vertical se prepara antes: sin ningún clip elegido, cambia el **Formato** a la derecha en **Editar**.

## Animar cualquier cosa

Junto a casi todos los valores hay un rombo ◇. Así se anima uno:

1. Pon la línea roja donde empieza el cambio y pulsa el rombo. Se crea un **punto clave**.
2. Mueve la línea roja y cambia el valor. El segundo punto se crea solo.

Entre los dos, el valor cambia poco a poco. Con <kbd>G</kbd> se abre **Curvas de animación**, donde puedes mover los puntos y elegir si el
movimiento es suave, constante o termina lento. Funciona igual para la posición, un efecto, el volumen, una luz o un objeto 3D.

## Guardar y recuperar

- El proyecto es un archivo `.montaje`. Guarda *cómo* está montado, no los videos: no borres los originales.
- Las texturas pintadas van en una carpeta junto al proyecto, llamada `<nombre>_archivos`. Muévela con él.
- Al cerrar con cambios sin guardar, pregunta antes. En Mac, también con <kbd>⌘</kbd>+<kbd>Q</kbd>.
- En Mac, un doble clic en el archivo `.montaje` lo abre.
- Cada minuto se guarda una copia de seguridad. Si el programa se cierra de golpe, al abrirlo te ofrecerá recuperarla.
- Si mueves los originales, aparecerá **Faltan archivos**: pulsa **Buscarlos** y elige la carpeta donde están ahora.

## Preguntas frecuentes

**¿Cómo pongo música de fondo sin que tape mi voz?** Pon cada una en su pista, ve a **Audio** y usa **Bajar la música cuando alguien habla**.

**¿Cómo quito un fondo verde?** Elige el clip, añade el efecto **Fondo verde** y sube la tolerancia hasta que desaparezca. Pon el fondo nuevo en la pista de abajo.

**¿Cómo pongo un video dentro de otro?** Ponlo en una pista de arriba y hazlo más pequeño tirando de sus esquinas.

**¿Cómo tapo una cara?** Arrastra el clip con <kbd>Alt</kbd> a la pista de arriba para copiarlo. A la copia ponle **Desenfoque** y una máscara ovalada sobre
la cara. Si la cara se mueve, anima el **Centro** de la máscara.

**No se oye nada.** Mira si la pista está silenciada, si otra está en «escuchar sola» o si el sistema usa otra salida de sonido.

**El video exportado se ve distinto.** No debería: se calcula igual que la vista previa. Comprueba que el reproductor no aplique mejoras de color.
