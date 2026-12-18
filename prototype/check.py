"""Exercise the same C ABI as the Cardputer without radio hardware."""
import ctypes as c
import subprocess
import tempfile
from pathlib import Path

from send import Image, packets


class State(c.Structure):
    _fields_ = [("sender", c.c_uint32), ("id", c.c_uint32), ("seen", c.c_uint8)]


with tempfile.TemporaryDirectory() as folder:
    library = Path(folder) / "decoder.so"
    subprocess.run(["rustc", "--edition=2024", "--crate-type=cdylib", "-Cpanic=abort",
                    "-O", "src/lib.rs", "-o", library], check=True)
    receive = c.CDLL(str(library)).finch_receive
    receive.restype = c.c_bool
    receive.argtypes = [c.POINTER(State), c.c_uint32, c.c_char_p, c.c_size_t, c.c_void_p]
    state = State()
    pixels = (c.c_uint8 * 576)()

    def feed(packet, sender=1):
        return receive(c.byref(state), sender, packet, len(packet), pixels)

    image = Image.new("L", (96, 48))
    image.putdata([255 * int((x * 13 + y * 17) % 23 < 11) for y in range(48) for x in range(96)])
    frames = list(packets(image, 123))
    assert not feed(frames[1])
    assert feed(frames[0])
    assert not feed(frames[0])
    assert not feed(frames[1], 2)
    assert not feed(frames[1][:-1])
    assert not feed(b"FF1\x04" + frames[1][4:])
    assert not feed(b"bad" + frames[1][3:])
    for phase in [0, 3, 1, 2]:
        if phase:
            assert feed(frames[phase])
        for y in range(48):
            for x in range(96):
                received = pixels[y * 12 + x // 8] >> (x % 8) & 1
                known = state.seen & (1 << (x % 2 + 2 * (y % 2)))
                source = (x, y) if known else (x & ~1, y & ~1)
                assert received == bool(image.getpixel(source)), (phase, x, y)
    assert state.seen == 15
    assert feed(next(packets(Image.new("L", (96, 48)), 124)))
    assert not any(pixels) and state.seen == 1
    print("PASS: preview, loss, reordering, duplicates, malformed packets, replacement and all 4608 pixels")

from radar import snapshot

feed = {"now": 100, "aircraft": [
    {"lat": 0.1, "lon": 0, "seen_pos": 1},
    {"lat": 0, "lon": 0.1, "seen_pos": 65},
    {"lat": 0, "lon": -0.1, "seen_pos": 2},
    {"lat": 1, "lon": 0, "seen_pos": 2},
]}
plot = snapshot(feed, 0, 0, 22, 105)
assert plot.getpixel((48, 13)) and plot.getpixel((37, 24))
assert not plot.getpixel((59, 24))
try:
    snapshot(feed, 0, 0, 22, 165)
except ValueError:
    pass
else:
    raise AssertionError("stale feed accepted")
print("PASS: north, west, stale position and stale feed")
