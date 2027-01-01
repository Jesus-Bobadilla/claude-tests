#!/usr/bin/env python3
"""Takes the pictures of docs/imagenes.   python3 demos/grabar/imagenes.py <montaje program>"""
import shutil, subprocess, sys, tempfile, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
from pantalla import Screen

ROOT = Path(__file__).resolve().parents[2]
TABS = dict(color=(840, 33), audio=(972, 33), tres_d=(1080, 33), texturas=(1212, 33), exportar=(1845, 37))


def main():
    out = ROOT / "docs/imagenes"
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        # A copy: looking at the textures could change the originals.
        demos = Path(tmp) / "demos"
        shutil.copytree(ROOT / "demos/proyectos", demos / "proyectos")
        (demos / "media").symlink_to(ROOT / "demos/media")

        def shot(s, name, wait=3):
            s.wait(wait); s.shot(f"{tmp}/a.png")
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", f"{tmp}/a.png", "-vf", "scale=1600:-1:flags=lanczos", "-compression_level", "9", out / f"{name}.png"], check=True)
            print(name, flush=True)

        with Screen(sys.argv[1], [demos / "proyectos/viaje.montaje"], slow=1, display=":78") as s:
            s.wait(4)
            s.click(850, 725); s.click(840, 800); shot(s, "editar")
            s.click(340, 725); s.click(*TABS["color"]); s.wait(5); s.click(1375, 914); shot(s, "color")
            s.click(*TABS["audio"]); s.wait(1); s.key("space"); s.wait(4); shot(s, "audio", 0); s.key("space")
            s.click(*TABS["exportar"]); shot(s, "exportar")
        with Screen(sys.argv[1], [demos / "proyectos/tres_d.montaje"], slow=1, display=":78") as s:
            s.wait(5)
            s.click(560, 725); s.wait(1); s.click(*TABS["tres_d"]); s.wait(3); shot(s, "3d")
    # The fox painted in the lesson.
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-sseof", "-0.8", "-i", ROOT / "demos/media/video/tutorial/8.mp4", "-frames:v", "1", "-vf", "scale=1600:-1:flags=lanczos", "-compression_level", "9", out / "texturas.png"], check=True)
    print("texturas")


main()
