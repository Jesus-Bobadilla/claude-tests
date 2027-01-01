#!/usr/bin/env bash
# Narration of demo 3. Needs: libttspico-utils and ffmpeg.
set -euo pipefail
cd "$(dirname "$0")"; mkdir -p voz
say() { pico2wave -l es-ES -w "/tmp/voz_$1.wav" "$2"; ffmpeg -v error -y -i "/tmp/voz_$1.wav" -af "silenceremove=start_periods=1:start_threshold=-50dB,apad=pad_dur=0.1" -ar 48000 -c:a aac -b:a 96k "voz/$1.m4a"; rm "/tmp/voz_$1.wav"; }
say 1 "Hola. Esto es Montaje, un editor de video escrito en Rust. Te lo enseño en dos minutos."
say 2 "Arrastra tus videos, tus fotos o tu música, y suéltalos en la línea de tiempo."
say 3 "Para cortar, pulsa la tecla ese. Para quitar un trozo, selecciónalo y bórralo."
say 4 "Añade un título con un clic, y escribe directamente sobre la imagen."
say 5 "En Color, ajusta la exposición, el contraste o la saturación. El resultado se ve al instante."
say 6 "En Audio tienes un mezclador completo. Fíjate: la música baja sola cuando hablo."
say 7 "En Tres D, importa un modelo, ilumínalo, y anímalo encima de tu video."
say 8 "En Texturas, pinta por capas, directamente sobre el modelo."
say 9 "Y cuando termines, pulsa Exportar. Este video se ha montado con el propio editor. ¡Gracias por verlo!"

# One sentence for each sound effect. They are clean here: the effects are put by the editor.
# The silence at the end leaves room for echoes.
fx() { say "$1" "$2"; ffmpeg -v error -y -i "voz/$1.m4a" -af "apad=pad_dur=1" -ar 48000 -c:a aac -b:a 96k "/tmp/voz_$1.m4a"; mv "/tmp/voz_$1.m4a" "voz/$1.m4a"; }
say efectos "Cada sonido puede llevar efectos."
say eq "Ecualizador: puedo sonar como un teléfono."
say compressor "Compresor: lo suave y lo fuerte, igualados."
say gate "Con ruido de fondo. Y ahora, con la puerta de ruido."
ffmpeg -v error -y -i voz/gate.m4a -f lavfi -i "anoisesrc=color=pink:amplitude=0.05:seed=7:sample_rate=48000" -filter_complex "[0]apad=pad_dur=0.3[v];[v][1]amix=inputs=2:duration=first:normalize=0" -ar 48000 -c:a aac -b:a 128k /tmp/voz_gate.m4a; mv /tmp/voz_gate.m4a voz/gate.m4a
fx reverb "Reverberación: una iglesia."
fx delay "Eco: una montaña."
say pitch_grave "Cambio de tono: más grave,"
say pitch_agudo "o más agudo."
say limiter "Y el limitador, para que nada sature."
