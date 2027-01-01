#!/usr/bin/env bash
# Narration of demo 3. Needs: libttspico-utils and ffmpeg.
set -euo pipefail
cd "$(dirname "$0")"; mkdir -p voz
say() { pico2wave -l es-ES -w "/tmp/voz_$1.wav" "$2"; ffmpeg -v error -y -i "/tmp/voz_$1.wav" -af "silenceremove=start_periods=1:start_threshold=-50dB,apad=pad_dur=0.1" -ar 48000 -c:a aac -b:a 96k "voz/$1.m4a"; rm "/tmp/voz_$1.wav"; }
say 1 "Hola. Esto es Montaje, un editor de video escrito en Rust. Te lo enseño en poco más de un minuto."
say 2 "Arrastra tus videos, tus fotos o tu música, y suéltalos en la línea de tiempo."
say 3 "Para cortar, pulsa la tecla ese. Para quitar un trozo, selecciónalo y bórralo."
say 4 "Añade un título con un clic, y escribe directamente sobre la imagen."
say 5 "En Color, ajusta la exposición, el contraste o la saturación. El resultado se ve al instante."
say 6 "En Audio tienes un mezclador completo. Fíjate: la música baja sola cuando hablo."
say 7 "En Tres D, importa un modelo, ilumínalo, y anímalo encima de tu video."
say 8 "En Texturas, pinta por capas, directamente sobre el modelo."
say 9 "Y cuando termines, pulsa Exportar. Este video se ha montado con el propio editor. ¡Gracias por verlo!"
