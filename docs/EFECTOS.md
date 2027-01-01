# Efectos, transiciones y mezclas

<!-- Generado desde el programa: no lo edites a mano (crates/app/src/tests/docs.rs). -->

Hay 19 efectos de imagen y 7 de sonido. Todos se pueden apagar con el ojo, reordenar y copiar a otros clips.
Casi todos los ajustes numéricos y los colores se pueden animar con **puntos clave**: pulsa el rombo ◇ que tienen al lado.
Doble clic en un ajuste lo devuelve a su valor inicial.

## Color

### Corrección básica

Lo primero que se toca en cualquier toma: luz, contraste y color general.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Exposición | -5 EV a 5 EV | 0 EV |
| Contraste | -100 % a 100 % | 0 % |
| Saturación | 0 % a 200 % | 100 % |
| Intensidad | -100 % a 100 % | 0 % |
| Temperatura | -100 % a 100 % | 0 % |
| Matiz | -100 % a 100 % | 0 % |
| Luces | -100 % a 100 % | 0 % |
| Sombras | -100 % a 100 % | 0 % |
| Blancos | -100 % a 100 % | 0 % |
| Negros | -100 % a 100 % | 0 % |

### Curvas

Control fino de la luz y de cada color, punto por punto. Una «S» suave en *Luz* da más contraste.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Luz | curva | recta |
| Rojo | curva | recta |
| Verde | curva | recta |
| Azul | curva | recta |

### Ruedas de color

Tiñe por separado sombras, medios y luces. Sombras azuladas con luces cálidas es el aspecto clásico de cine.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Sombras | rueda de color y brillo | neutro |
| Medios | rueda de color y brillo | neutro |
| Luces | rueda de color y brillo | neutro |

### Color por color

Cambia un solo color sin tocar los demás: cielo más azul, hierba menos amarilla.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Tono | -100 % a 100 % | 0 % |
| Saturación | -100 % a 100 % | 0 % |
| Luz | -100 % a 100 % | 0 % |

Los tres ajustes existen para cada uno de estos 8 colores: rojo, naranja, amarillo, verde, cian, azul, morado y magenta.

### Estilo LUT

Aplica un estilo guardado en un archivo `.cube`, como los que venden o regalan para otros editores.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Archivo LUT | archivo `.cube` | ninguno |
| Intensidad | 0 % a 100 % | 100 % |

### Blanco y negro

Quita el color, del todo o en parte.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Cantidad | 0 % a 100 % | 100 % |

### Dos tintas

Convierte la imagen en una mezcla de dos colores.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Oscuros | un color | — |
| Claros | un color | — |
| Cantidad | 0 % a 100 % | 100 % |

### Negativo

Invierte los colores, como un negativo de foto.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Cantidad | 0 % a 100 % | 100 % |

## Filtros

### Desenfoque

Desenfoca. En una copia del clip recortada con una máscara sirve para tapar una cara o una matrícula.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Radio | 0 px a 200 px | 12 px |

### Enfoque

Marca los bordes. En exceso se nota.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Cantidad | 0 % a 300 % | 60 % |
| Radio | 0,5 px a 10 px | 1,5 px |

### Viñeta

Oscurece las esquinas (o las aclara, con cantidad negativa) para llevar la mirada al centro.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Cantidad | -100 % a 100 % | 50 % |
| Tamaño | 0 % a 150 % | 75 % |
| Suavidad | 1 % a 100 % | 50 % |

### Grano de película

Añade grano, distinto en cada cuadro, como en una película.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Cantidad | 0 % a 100 % | 20 % |
| Tamaño | 1 px a 8 px | 1,5 px |

### Resplandor

Las zonas muy claras desprenden luz alrededor.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Desde luz | 0 % a 200 % | 80 % |
| Intensidad | 0 % a 300 % | 70 % |
| Radio | 1 px a 200 px | 30 px |

### Pixelar

Convierte la imagen en cuadros grandes.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Tamaño | 1 px a 200 px | 16 px |

### Aberración de color

Separa rojo y azul en los bordes, como una lente barata o un fallo de señal.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Separación | 0 px a 50 px | 6 px |

### Espejo

Refleja media imagen en la otra media.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Horizontal | sí o no | sí |
| Vertical | sí o no | no |

## Composición

### Fondo verde

Hace transparente un color de fondo. Elige el color, sube la tolerancia hasta que desaparezca y ajusta la suavidad en el borde.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Quitar color | un color | — |
| Tolerancia | 0 % a 100 % | 30 % |
| Suavidad | 0 % a 100 % | 15 % |
| Sin reflejo | 0 % a 100 % | 70 % |

### Esquinas redondas

Redondea las esquinas del clip y le pone un marco si quieres.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Redondez | 0 % a 50 % | 8 % |
| Borde | 0 px a 60 px | 0 px |
| Color borde | un color | — |

### Sombra

Sombra detrás del clip o del texto.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Color | un color | — |
| Distancia | 0 px a 200 px | 16 px |
| Ángulo | 0° a 360° | 90° |
| Suavidad | 0 px a 200 px | 24 px |

## Sonido

### Ecualizador

Sube o baja graves, medios y agudos. En voces, quitar graves por debajo de 80 Hz limpia casi siempre.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Sin graves | 10 Hz a 1000 Hz | 10 Hz |
| Graves (Hz) | 20 Hz a 1000 Hz | 100 Hz |
| Graves | -24 dB a 24 dB | 0 dB |
| Medios 1 (Hz) | 50 Hz a 5000 Hz | 400 Hz |
| Medios 1 | -24 dB a 24 dB | 0 dB |
| Medios 1 (Q) | 0,1 a 10 | 1 |
| Medios 2 (Hz) | 200 Hz a 16000 Hz | 2500 Hz |
| Medios 2 | -24 dB a 24 dB | 0 dB |
| Medios 2 (Q) | 0,1 a 10 | 1 |
| Agudos (Hz) | 1000 Hz a 20000 Hz | 8000 Hz |
| Agudos | -24 dB a 24 dB | 0 dB |
| Sin agudos | 1000 Hz a 22000 Hz | 22000 Hz |

### Compresor

Iguala las partes fuertes y flojas. Con *Bajar con* y la pista de la voz, la música se aparta cuando alguien habla.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Umbral | -60 dB a 0 dB | -18 dB |
| Fuerza | 1:1 a 20:1 | 3:1 |
| Ataque | 0 ms a 200 ms | 10 ms |
| Liberación | 5 ms a 2000 ms | 120 ms |
| Suavidad | 0 dB a 24 dB | 6 dB |
| Ganancia | 0 dB a 24 dB | 0 dB |
| Bajar con | otra pista | ninguna |

### Puerta de ruido

Silencia la pista cuando no suena nada importante: quita el ruido de fondo entre frases.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Umbral | -90 dB a 0 dB | -45 dB |
| Ataque | 0 ms a 100 ms | 2 ms |
| Espera | 0 ms a 1000 ms | 60 ms |
| Liberación | 5 ms a 2000 ms | 150 ms |
| Reducción | -90 dB a 0 dB | -60 dB |

### Limitador

Impide que el sonido pase de un techo. Ponlo al final, en la mezcla.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Máximo | -24 dB a 0 dB | -1 dB |
| Ganancia | 0 dB a 24 dB | 0 dB |
| Liberación | 5 ms a 1000 ms | 80 ms |

### Reverberación

Pone el sonido en una sala, pequeña o enorme.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Sala | 0 % a 100 % | 60 % |
| Absorción | 0 % a 100 % | 40 % |
| Retraso | 0 ms a 200 ms | 15 ms |
| Amplitud | 0 % a 100 % | 100 % |
| Mezcla | 0 % a 100 % | 25 % |

### Eco

Repite el sonido.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Tiempo | 1 ms a 2000 ms | 350 ms |
| Repetición | 0 % a 95 % | 35 % |
| Brillo | 0 % a 100 % | 50 % |
| Alternar lados | sí o no | no |
| Mezcla | 0 % a 100 % | 25 % |

### Cambio de tono

Hace la voz o la música más grave o más aguda sin cambiar su duración.

| Ajuste | Valores | Al empezar |
|---|---|---|
| Semitonos | -24 st a 24 st | 0 st |

## Transiciones

Se arrastran al corte entre dos clips, o al principio o final de uno suelto.

- Fundido
- Fundido a negro
- Fundido a blanco
- Cortina a la izquierda
- Cortina a la derecha
- Cortina hacia arriba
- Cortina hacia abajo
- Deslizar a la izquierda
- Deslizar a la derecha
- Empujar a la izquierda
- Empujar hacia arriba
- Zoom
- Círculo
- Desenfoque

## Modos de mezcla

Cómo se junta un clip con lo que tiene debajo. Se eligen en **Mezcla**, a la derecha.

- Normal
- Multiplicar
- Trama
- Superponer
- Luz suave
- Sumar
- Restar
- Oscurecer
- Aclarar
- Diferencia
- Sobreexponer
- Subexponer

## Animaciones de texto

Para la entrada y la salida de un título.

- Ninguna
- Aparecer
- Máquina de escribir
- Palabra a palabra
- Subir
- Entrar de lado
- Saltar
- Letra a letra
