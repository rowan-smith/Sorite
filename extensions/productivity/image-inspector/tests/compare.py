"""Fills a folder with random pictures and the pixels that Pillow reads from
them, for the test `pictures_are_drawn_as_another_reader_does`:

    python3 tests/compare.py FOLDER
    SORITE_IMAGES=FOLDER cargo test -p ide-images -- --ignored
"""

import io
import os
import random
import sys

from PIL import Image

folder = sys.argv[1]
os.makedirs(folder, exist_ok=True)
random.seed(37)


def noise(mode, width, height):
    bands = {"1": 1, "L": 1, "LA": 2, "RGB": 3, "RGBA": 4}[mode]
    if mode == "1":
        return Image.frombytes("L", (width, height), random.randbytes(width * height)).convert("1")
    return Image.frombytes(mode, (width, height), random.randbytes(width * height * bands))


def keep(name, data):
    with open(os.path.join(folder, name), "wb") as f:
        f.write(data)
    with Image.open(io.BytesIO(data)) as image:
        pixels = image.convert("RGBA").tobytes()
    with open(os.path.join(folder, name + ".rgba"), "wb") as f:
        f.write(pixels)


for i in range(40):
    width, height = random.randint(1, 70), random.randint(1, 70)
    for mode in ["1", "L", "LA", "RGB", "RGBA", "P2", "P16", "P200"]:
        if mode[0] == "P":
            image = noise("RGB", width, height).quantize(int(mode[1:]))
        else:
            image = noise(mode, width, height)
        out = io.BytesIO()
        image.save(out, "PNG", optimize=i % 2 == 0)
        keep(f"{i}-{mode}.png", out.getvalue())
        if mode != "LA":
            out = io.BytesIO()
            image.save(out, "BMP")
            keep(f"{i}-{mode}.bmp", out.getvalue())
    side = random.randint(1, 64)
    for form in ["bmp", "png"]:
        out = io.BytesIO()
        noise("RGBA", side, side).save(out, "ICO", sizes=[(side, side)], bitmap_format=form)
        keep(f"{i}-{form}.ico", out.getvalue())
