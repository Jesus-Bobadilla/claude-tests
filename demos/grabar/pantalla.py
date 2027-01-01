"""Drives the real program with a virtual mouse and records its window.

The program runs with a clock `SLOW` times slower and the recording is sped up by the same factor, so a computer without a
graphics card gives a smooth video too. Needs: Xvfb, xdotool, ffmpeg, python3-numpy, faketime and dmz-cursor-theme (all in Ubuntu's repositories).
"""
import math, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

W, H, FPS = 1920, 1080, 30


def torn(path):
    """Frames captured while the window was half drawn. It is drawn from top to bottom, so the panel in the bottom right
    corner is missing: only the colour of the window is there, which is darker than any panel."""
    import numpy as np
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-vf", "scale=192:108:flags=area,format=gray", "-f", "rawvideo", "-"], check=True, capture_output=True).stdout
    f = np.frombuffer(raw, np.uint8).reshape(-1, 108, 192)
    return np.flatnonzero(np.median(f[:, 103:106, 160:189], axis=(1, 2)) < 16.5).tolist()  # The median forgets the pointer.


class Screen:
    def __init__(self, app, args=(), slow=5.0, display=":77", scale="1.25"):
        self.slow, self.rec = slow, None
        self.config = tempfile.mkdtemp(prefix="montaje-grabar-")
        self.xvfb = subprocess.Popen(["Xvfb", display, "-screen", "0", f"{W}x{H}x24"], stderr=subprocess.DEVNULL)
        time.sleep(1.5)
        self.env = {**os.environ, "DISPLAY": display, "WINIT_UNIX_BACKEND": "x11", "WINIT_X11_SCALE_FACTOR": scale, "MONTAJE_CONFIG_DIR": self.config, "XCURSOR_THEME": "DMZ-White", "XCURSOR_SIZE": "40", "RUST_LOG": "error",
                    # With more threads the software driver shows pictures before finishing them.
                    "LP_NUM_THREADS": "1"}
        self.env.pop("WAYLAND_DISPLAY", None)
        clock = ["faketime", "-f", f"+0 x{1 / slow:.6f}"] if slow != 1 else []
        self.app = subprocess.Popen([*clock, str(app), *map(str, args)], env=self.env, stderr=open("/tmp/grabar-app.log", "w"))
        for _ in range(240):
            time.sleep(0.5)
            if self.x("search", "--name", "Montaje", check=False).strip(): break
        else: raise RuntimeError("the window did not open")
        self.win = self.x("search", "--name", "Montaje").split()[-1]
        self.x("windowsize", self.win, str(W), str(H)); self.x("windowmove", self.win, "0", "0")
        for _ in range(120):
            time.sleep(0.5)
            if subprocess.run(["xdotool", "windowfocus", self.win], env=self.env, capture_output=True).returncode == 0: break
        self.x_keyboard()
        while self._dark(): time.sleep(0.5)
        time.sleep(2)
        self.pos = (W * 0.6, H * 0.55); self._put(*self.pos)

    def x_keyboard(self): subprocess.run(["setxkbmap", "es"], env=self.env, check=False)
    def _dark(self):
        """Nothing was drawn yet."""
        raw = subprocess.run(["ffmpeg", "-v", "error", "-f", "x11grab", "-video_size", f"{W}x{H}", "-i", self.env["DISPLAY"], "-frames:v", "1", "-vf", "scale=64:36,format=gray", "-f", "rawvideo", "-"], check=True, capture_output=True).stdout
        return sum(b > 15 for b in raw) < 200
    def x(self, *a, check=True): return subprocess.run(["xdotool", *a], env=self.env, check=check, capture_output=True, text=True).stdout
    def _put(self, x, y): self.x("mousemove", str(round(x)), str(round(y)))

    # Durations are seconds of the finished video.
    def wait(self, s): time.sleep(s * self.slow)
    def move(self, x, y, s=0.6):
        """Moves like a hand: it starts and ends slowly."""
        (x0, y0), t0, d = self.pos, time.monotonic(), s * self.slow
        while (t := (time.monotonic() - t0) / max(d, 1e-3)) < 1:
            k = (1 - math.cos(math.pi * t)) / 2
            self._put(x0 + (x - x0) * k, y0 + (y - y0) * k); time.sleep(0.02)
        self._put(x, y); self.pos = (x, y)
    def down(self, b=1): self.x("mousedown", str(b))
    def up(self, b=1): self.x("mouseup", str(b))
    def click(self, x=None, y=None, s=0.5, b=1):
        if x is not None: self.move(x, y, s); self.wait(0.12)
        self.down(b); self.wait(0.07); self.up(b); self.wait(0.05)
    def drag(self, a, b, s=0.9):
        self.move(*a, 0.5); self.wait(0.1); self.down(); self.wait(0.1); self.move(*b, s); self.wait(0.12); self.up()
    def path(self, pts, s):
        """Presses at the first point and follows the others."""
        self.move(*pts[0], 0.4); self.down(); self.wait(0.05)
        for p in pts[1:]: self.move(*p, s / (len(pts) - 1))
        self.up()
    def key(self, *k):
        for c in k: self.x("key", "--clearmodifiers", c); self.wait(0.05)
    def type(self, text, per=0.06):
        for c in text: self.x("type", "--clearmodifiers", c); self.wait(per)
    def wheel(self, n):
        for _ in range(abs(n)): self.x("click", "4" if n > 0 else "5"); self.wait(0.04)

    def shot(self, path): subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-video_size", f"{W}x{H}", "-draw_mouse", "1", "-i", self.env["DISPLAY"], "-frames:v", "1", str(path)], check=True)
    def start(self, path):
        self.out = Path(path)
        self.rec = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-framerate", f"{3 * FPS / self.slow}", "-video_size", f"{W}x{H}", "-draw_mouse", "1", "-i", self.env["DISPLAY"], "-c:v", "libx264", "-preset", "ultrafast", "-qp", "6", "/tmp/grabar.mkv"], stdin=subprocess.PIPE)
        time.sleep(1.0)
    def stop(self):
        self.rec.communicate(b"q"); self.rec = None
        self.out.parent.mkdir(parents=True, exist_ok=True)
        bad = torn("/tmp/grabar.mkv")
        print(f"{len(bad)} cuadros incompletos descartados", flush=True)
        keep = "select='not(" + "+".join(f"eq(n,{i})" for i in bad) + ")'," if bad else ""
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", "/tmp/grabar.mkv", "-vf", f"{keep}setpts=PTS/{self.slow},fps={FPS},scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-c:v", "libx264", "-preset", "slow", "-crf", "16", "-g", "15", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-movflags", "+faststart", str(self.out)], check=True)
    def close(self):
        if self.rec: self.stop()
        for p in (self.app, self.xvfb):
            p.terminate()
            try: p.wait(5)
            except subprocess.TimeoutExpired: p.kill()
        shutil.rmtree(self.config, ignore_errors=True)
    def __enter__(self): return self
    def __exit__(self, *_): self.close()
