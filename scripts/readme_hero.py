"""Makes the moving picture at the top of the README.

The glass and what stands on it come from the app's own drawing code:

    python scripts/readme_hero.py background <folder>
    ISLORA_LIQUID_GALLERY=<folder> cargo test -p island-app --locked readme_hero -- --ignored
    python scripts/readme_hero.py film <folder>

Needs Pillow and numpy. The result is assets/screenshots/hero.webp.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

SIZE = (1200, 600)
# The window of the island, 460 by 270 DIPs at a scale of 1.5, at the top centre.
GLASS = (690, 405)
LEFT = (SIZE[0] - GLASS[0]) // 2
OUT = Path(__file__).parent.parent / "assets" / "screenshots" / "hero.webp"


def smooth(low, high, x):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


def background():
    """Dusk over dunes, in the colours of the sample cover. Drawn twice as large."""
    w, h = SIZE[0] * 2, SIZE[1] * 2
    x, y = np.meshgrid(np.linspace(0, 1, w), np.linspace(0, 1, h))
    stops = [
        (0.00, (38, 24, 66)),
        (0.30, (104, 42, 92)),
        (0.52, (196, 78, 74)),
        (0.70, (244, 150, 84)),
        (1.00, (255, 206, 128)),
    ]
    at = [s[0] for s in stops]
    sky = np.stack([np.interp(y, at, [s[1][c] for s in stops]) for c in range(3)], -1)
    # The sun, with its glow.
    cx, cy, r = 0.5, 0.575, 0.078
    d = np.hypot((x - cx) * 2, y - cy)
    glow = np.exp(-((d / 0.30) ** 2))[..., None]
    sky += glow * np.array([70, 44, 10])
    sun = (1 - smooth(r * 2 - 0.004, r * 2 + 0.004, d))[..., None]
    sky = sky * (1 - sun) + np.array([255, 214, 122]) * sun
    # Three rows of dunes, darker towards the front.
    for base, height, waves, colour in [
        (0.61, 0.045, (1.1, 0.4, 2.7, 1.9), (150, 52, 62)),
        (0.70, 0.050, (0.8, 2.2, 2.1, 0.3), (92, 30, 54)),
        (0.80, 0.045, (0.9, 4.0, 1.7, 5.1), (42, 16, 40)),
    ]:
        a, p, b, q = waves
        edge = base + height * (
            np.sin(x * a * 2 * np.pi + p) * 0.65 + np.sin(x * b * 2 * np.pi + q) * 0.35
        )
        dune = smooth(0, 0.0025, y - edge)[..., None]
        shade = np.array(colour) * (1 - 0.35 * np.clip((y - edge) / 0.3, 0, 1))[..., None]
        sky = sky * (1 - dune) + shade * dune
    # A little noise keeps the soft colours from showing steps.
    noise = np.random.default_rng(7).normal(0, 1.1, (h, w, 1))
    picture = Image.fromarray(np.clip(sky + noise, 0, 255).astype("uint8"))
    picture = picture.resize(SIZE, Image.LANCZOS)

    def font(name, size, weight):
        made = ImageFont.truetype(f"C:/Windows/Fonts/{name}", size)
        made.set_variation_by_axes([weight, min(size, 36)])
        return made

    draw = ImageDraw.Draw(picture)
    draw.text((600, 492), "Islora", (255, 255, 255), font("SegUIVar.ttf", 76, 620), "mm")
    line = "A live island for Windows 11"
    draw.text((600, 552), line, (240, 214, 208), font("SegUIVar.ttf", 23, 400), "mm")
    return picture


def film(folder):
    page = np.asarray(Image.open(folder / "page.png").convert("RGB")).astype("float32")
    frames, times = [], []
    for row in (folder / "frames.csv").read_text().split():
        index, ms, *layers = row.split(",")
        raw = np.fromfile(folder / f"{index}.glass", "uint8").reshape(GLASS[1], GLASS[0], 4)
        glass = raw.astype("float32")
        colour, alpha = glass[..., 2::-1], glass[..., 3:] / 255
        frame = page.copy()
        part = frame[: GLASS[1], LEFT : LEFT + GLASS[0]]
        part[:] = colour + part * (1 - alpha)
        inside = np.clip((alpha - 0.6) / 0.4, 0, 1)
        for name, opacity in zip(layers[::2], layers[1::2]):
            if float(opacity) <= 0:
                continue
            text = np.asarray(Image.open(folder / name).convert("RGBA")).astype("float32")
            cover = text[..., 3:] / 255 * float(opacity) * inside
            part[:] = text[..., :3] * cover + part * (1 - cover)
        frames.append(Image.fromarray(np.clip(frame + 0.5, 0, 255).astype("uint8")))
        times.append(int(ms))
    # It starts with the island on the screen, for where only the first frame shows.
    start = next(i for i in range(len(times)) if sum(times[:i]) >= 1500)
    frames, times = frames[start:] + frames[:start], times[start:] + times[:start]
    frames[0].save(
        OUT,
        save_all=True,
        append_images=frames[1:],
        duration=times,
        loop=0,
        quality=82,
        method=4,
        minimize_size=False,
    )
    print(OUT, len(frames), "frames", sum(times), "ms", OUT.stat().st_size // 1024, "KiB")


if __name__ == "__main__":
    step, folder = sys.argv[1], Path(sys.argv[2])
    if step == "background":
        folder.mkdir(parents=True, exist_ok=True)
        picture = background()
        picture.save(folder / "page.png")
        behind = np.asarray(picture)[: GLASS[1], LEFT : LEFT + GLASS[0]]
        solid = np.full((*behind.shape[:2], 1), 255, "uint8")
        np.concatenate([behind[..., ::-1], solid], -1).tofile(folder / "page.bgra")
    else:
        film(folder)
