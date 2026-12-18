"""Emit the grayscale source, FF1 packets and successive display frames for Rust."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "prototype"))
from send import Image, packets


def emit(pixel):
    for y in range(48):
        for x in range(0, 96, 8):
            sys.stdout.buffer.write(bytes([sum(bool(pixel(x + i, y)) << i for i in range(8))]))


image = Image.new("L", (96, 48))
image.putdata([255 * int((x * 13 + y * 17) % 23 < 11) for y in range(48) for x in range(96)])
for source in [image.tobytes(), *(path.read_bytes() for path in sorted(
        Path(__file__).with_name("data").glob("*.gray")))]:
    image = Image.frombytes("L", (96, 48), source)
    bitmap = image.convert("1", dither=Image.Dither.NONE)
    sys.stdout.buffer.write(source)
    frames = list(packets(image, 0x89abcdef))
    seen = set()
    for phase in (0, 3, 1, 2):
        seen.add(phase)
        sys.stdout.buffer.write(frames[phase])
        emit(lambda x, y: bitmap.getpixel((x, y) if x % 2 + 2 * (y % 2) in seen
                                          else (x & ~1, y & ~1)))
