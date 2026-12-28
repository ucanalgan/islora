"""Makes the moving picture at the top of the README.

The glass and what stands on it come from the app's own drawing code:

    python scripts/readme_hero.py background <folder>
    ISLORA_LIQUID_GALLERY=<folder> cargo test -p island-app --locked readme_hero -- --ignored
    python scripts/readme_hero.py film <folder>

The still pictures of liquid glass come the same way, from two other tests:

    python scripts/readme_hero.py pages <other folder>
    ISLORA_LIQUID_GALLERY=<other folder> cargo test -p island-app --locked gallery -- --ignored
    ISLORA_LIQUID_GALLERY=<other folder> cargo test -p island-app --locked liquid_buttons -- --ignored
    python scripts/readme_hero.py stills <other folder>

Needs Pillow and numpy. The results go to assets/screenshots. The other pictures
there come from the tests render_all_readme_island_screenshots and
render_readme_settings_screenshot, which need no folder.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

SIZE = (1200, 600)
# The window of the island, 460 by 270 DIPs at a scale of 1.5, at the top centre.
GLASS = (690, 405)
LEFT = (SIZE[0] - GLASS[0]) // 2
SHOTS = Path(__file__).parent.parent / "assets" / "screenshots"
OUT = SHOTS / "hero.webp"
# What the gallery in render/liquid/tests.rs draws on.
STILL = (920, 440)
PAGES = ("dusk", "light", "dark")


def smooth(low, high, x):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


def font(name, size, weight):
    made = ImageFont.truetype(f"C:/Windows/Fonts/{name}", size)
    made.set_variation_by_axes([weight, min(size, 36)])
    return made


def put(picture, path):
    """Leaves the picture for the tests, blue first and solid."""
    behind = np.asarray(picture.convert("RGB"))
    solid = np.full((*behind.shape[:2], 1), 255, "uint8")
    np.concatenate([behind[..., ::-1], solid], -1).tofile(path)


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

    draw = ImageDraw.Draw(picture)
    draw.text((600, 492), "Islora", (255, 255, 255), font("SegUIVar.ttf", 76, 620), "mm")
    line = "A live island for Windows 11"
    draw.text((600, 552), line, (240, 214, 208), font("SegUIVar.ttf", 23, 400), "mm")
    return picture


def pages(folder):
    left = (SIZE[0] - STILL[0]) // 2
    made = {"dusk": background().crop((left, 0, left + STILL[0], STILL[1]))}
    line = "The page behind the island shows through the glass and bends at its rim. " * 2
    for name, paper, ink in [("light", 255, 34), ("dark", 28, 215)]:
        page = Image.new("RGB", STILL, (paper,) * 3)
        draw = ImageDraw.Draw(page)
        for row in range(12):
            draw.text((16, 4 + row * 38), line, (ink,) * 3, font("SegUIVar.ttf", 25, 400))
        made[name] = page
    for name, page in made.items():
        page.save(folder / f"{name}.page.png")
        put(page, folder / f"{name}.bgra")


def still(folder, page, what):
    """One picture of the gallery: the page, the glass over it and what stands on it."""
    behind = np.asarray(Image.open(folder / f"{page}.page.png")).astype("float32")
    raw = np.fromfile(folder / f"{page}-{what}.glass", "uint8")
    glass = raw.reshape(STILL[1], STILL[0], 4).astype("float32")
    text = np.asarray(Image.open(folder / f"{page}-{what}.text.png").convert("RGBA"))
    text = text.astype("float32")
    colour = glass[..., 2::-1] + behind * (1 - glass[..., 3:] / 255)
    cover = text[..., 3:] / 255
    colour = text[..., :3] * cover + colour * (1 - cover)
    return Image.fromarray(np.clip(colour + 0.5, 0, 255).astype("uint8"))


def stills(folder):
    still(folder, "dusk", "music").save(SHOTS / "liquid.png", optimize=True)
    still(folder, "dusk", "music-vivid").save(SHOTS / "liquid_vivid.png", optimize=True)
    # As high as the pictures of the other surfaces, to stand beside them.
    small = still(folder, "dusk", "bubble").crop((0, 0, STILL[0], 136))
    small.save(SHOTS / "liquid_island.png", optimize=True)

    gap, rows = 20, [("pill", 130), ("bubble", 130), ("notch", 130), ("music", STILL[1])]
    size = (
        STILL[0] * len(PAGES) + gap * (len(PAGES) - 1),
        sum(height for _, height in rows) + gap * (len(rows) - 1),
    )
    sheet = Image.new("RGBA", size)
    for column, page in enumerate(PAGES):
        top = 0
        for what, height in rows:
            part = still(folder, page, what).crop((0, 0, STILL[0], height))
            sheet.paste(part, (column * (STILL[0] + gap), top))
            top += height + gap
    sheet = sheet.resize((1840, round(size[1] * 1840 / size[0])), Image.LANCZOS)
    sheet.save(SHOTS / "liquid_surfaces.png", optimize=True)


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
    folder.mkdir(parents=True, exist_ok=True)
    if step == "background":
        picture = background()
        picture.save(folder / "page.png")
        put(picture.crop((LEFT, 0, LEFT + GLASS[0], GLASS[1])), folder / "page.bgra")
    elif step == "film":
        film(folder)
    elif step == "pages":
        pages(folder)
    elif step == "stills":
        stills(folder)
    else:
        sys.exit(__doc__)
