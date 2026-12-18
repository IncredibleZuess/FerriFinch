"""Compare PySSTV Robot36 reception to the prototype's Pillow thumbnail."""
import random
import subprocess
import sys
from array import array

from PIL import Image, ImageOps
from pysstv.color import Robot36

random.seed(14)
image = Image.new("RGB", (320, 240))
image.putdata([
    ((x * 3 + y) % 256, (y * 5 + x) % 256, (x + y * 2) % 256)
    for y in range(240) for x in range(320)
])
reference = ImageOps.pad(image.convert("L"), (96, 48)).convert("1", dither=Image.Dither.NONE)
for rate in (8000, 16000, 22050, 44100, 48000):
    samples = array("h", Robot36(image, rate, 16).gen_samples())
    if sys.byteorder == "big":
        samples.byteswap()
    bitmap = subprocess.check_output(
        ["target/release/examples/pcm", str(rate)], input=samples.tobytes()
    )
    assert len(bitmap) == 576
    errors = 0
    for y in range(48):
        for x in range(96):
            white = bool(bitmap[y * 12 + x // 8] & (1 << (x % 8)))
            if 16 <= x < 80:
                errors += white != bool(reference.getpixel((x, y)))
            else:
                assert not white
    print(f"{rate} Hz, {len(samples)} samples, {errors}/3072 interior pixels differ")
    assert errors / 3072 < 0.03
