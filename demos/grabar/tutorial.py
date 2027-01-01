#!/usr/bin/env python3
"""Uses the editor with a real pointer and keyboard, and records each part of demo 3.

    python3 demos/grabar/tutorial.py <montaje program> [parts to record, all by default]

Every part continues from what the previous ones left in the project, so all of them are always played; the ones that
are not asked for are played without recording. Positions are in pixels of a 1920x1080 window at 125 %.
"""
import os, sys, tempfile, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
from pantalla import Screen

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "media/video/tutorial"
TABS = dict(editar=(720, 33), color=(840, 33), audio=(972, 33), tres_d=(1080, 33), texturas=(1212, 33), exportar=(1845, 37))


def main():
    app, want = sys.argv[1], [int(x) for x in sys.argv[2:]] or list(range(1, 10))
    fast = os.environ.get("RAPIDO")  # Rehearsal: normal clock, a picture at the end of each part.
    os.environ["HOME"] = home = tempfile.mkdtemp(prefix="montaje-casa-")
    slow = 1.0 if fast else 5.0
    OUT.mkdir(parents=True, exist_ok=True)

    def part(s, n, f):
        if n > max(want): return
        rec = n in want and not fast
        if rec: s.start(OUT / f"{n}.mp4")
        f(s)
        if rec: s.stop()
        if fast: time.sleep(1); s.shot(f"{fast}/{n}.png")
        print("parte", n, flush=True)

    if 1 in want:
        with Screen(app, [str(ROOT / "proyectos/viaje.montaje")], slow=slow) as s:
            s.wait(2)
            s.click(820, 725)
            s.wait(1)
            part(s, 1, lambda s: (s.key("space"), s.move(1250, 620, 1.2), s.wait(7.5)))
    if not any(n > 1 for n in want): return
    media = ["fotos/lago.jpg", "fotos/campo.jpg", "video/conejo.mp4", "modelos/zorro.glb", "audio/musica_tutorial.m4a", "audio/voz/2.m4a"]
    with Screen(app, [str(ROOT / "media" / m) for m in media], slow=slow) as s:
        s.wait(3)
        s.move(700, 620)
        part(s, 2, drop)
        part(s, 3, cut)
        part(s, 4, title)
        # Its small pictures take a while without a graphics card: they get ready before recording.
        s.click(*TABS["color"]); s.wait(4); s.click(*TABS["editar"]); s.wait(0.5)
        part(s, 5, colour)
        # Music and a voice, to have something to mix.
        s.click(*TABS["editar"]); s.click(56, 110); s.drag((200, 560), (197, 1000)); s.drag((370, 560), (822, 945))
        for y, name in [(946, "Voz"), (1007, ["M", "dead_acute", "u", "s", "i", "c", "a"])]:
            s.click(37, y); s.click(37, y, 0.01); s.wait(0.3); s.key("ctrl+a"); [s.key(k) for k in name]; s.key("Return")
        s.click(725, 725)
        part(s, 6, audio)
        s.click(*TABS["editar"]); s.key("Home"); s.wait(0.5)
        part(s, 7, three_d)
        s.move(400, 838); s.key("space"); s.wait(0.3)
        part(s, 8, paint)
        # So that the last part shows the fox and the title.
        s.click(*TABS["editar"]); s.key("Home"); s.wait(1); s.click(1010, 725); s.wait(0.5)
        part(s, 9, export)


def drop(s):
    s.wait(0.5)
    for a, b in [((200, 270), (197, 880)), ((200, 410), (574, 880)), ((370, 270), (968, 880))]: s.move(*a, 0.55); s.drag(a, b, 1.0); s.wait(0.25)
    s.move(1100, 980, 0.5); s.wait(0.5)


def cut(s):
    s.click(420, 725, 0.8); s.wait(0.5)
    s.key("s"); s.wait(0.8)
    s.click(500, 900, 0.7); s.wait(0.6)
    s.key("shift+Delete"); s.wait(0.6)
    s.move(600, 980, 0.5); s.key("space"); s.wait(2.2); s.key("space"); s.wait(0.2)


def title(s):
    s.click(870, 725, 0.6); s.wait(0.2)
    s.click(56, 190, 0.7); s.wait(0.4)
    s.click(200, 240, 0.5); s.wait(0.7)
    s.type("Mi primer video", 0.09); s.wait(0.5)
    s.click(1390, 560, 0.6); s.wait(0.8)


def colour(s):
    s.click(*TABS["color"], 0.7); s.wait(1.0)
    s.click(1542, 395, 0.7); s.wait(0.8)
    for y, x in [(791, 1671), (831, 1700), (951, 1694)]: s.drag((1680, y), (x, y), 0.6); s.wait(0.2)
    s.click(1375, 914, 0.7); s.wait(0.4)
    s.drag((731, 475), (1050, 475), 0.9); s.drag((1050, 475), (480, 475), 1.1); s.wait(0.4)


def audio(s):
    s.click(*TABS["audio"], 0.6); s.wait(1.0)
    s.click(185, 560, 0.7); s.wait(0.9)
    s.click(197, 292, 0.6); s.wait(1.4)
    s.drag((682, 352), (682, 300), 0.8); s.wait(0.5); s.drag((682, 300), (682, 375), 0.8)
    s.move(820, 760, 0.5); s.wait(1.6); s.key("space")


def three_d(s):
    s.wait(0.3)
    s.drag((370, 410), (818, 752), 1.0); s.wait(0.5)
    s.click(*TABS["tres_d"], 0.6); s.wait(1.2)
    s.click(1612, 388, 0.7); s.wait(0.6)
    s.click(100, 337, 0.7); s.wait(0.4)
    s.drag((890, 410), (1120, 625), 0.9); s.wait(0.2)
    s.click(1760, 188, 0.6); s.wait(0.3)
    s.click(1710, 322, 0.5); s.wait(0.2)
    s.click(156, 987, 0.7); s.wait(0.3)
    s.click(90, 838, 0.5); s.wait(3.0)


def paint(s):
    s.click(*TABS["texturas"], 0.6); s.wait(1.2)
    s.click(960, 946, 0.6); s.wait(0.9)
    s.click(300, 737, 0.5); s.wait(0.2)
    s.move(850, 560, 0.4)
    s.path([(850, 560), (930, 520), (1010, 500), (1060, 560), (1000, 600), (900, 590)], 1.8); s.wait(0.2)
    s.click(224, 586, 0.5); s.click(115, 349, 0.5); s.wait(0.2)
    for p in [(1080, 500), (960, 560), (820, 520)]: s.click(*p, 0.45)
    s.wait(1)


def export(s):
    s.click(*TABS["exportar"], 0.7); s.wait(1.8)
    s.click(1755, 1025, 0.9); s.wait(0.3)
    s.move(700, 800, 0.8); s.wait(6)


main()
