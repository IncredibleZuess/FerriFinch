"""Regenerate the host comparison inputs from KDE Plasma's CC0 photo avatars."""
import sys
from pathlib import Path
from PIL import Image, ImageOps

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "prototype"))
from radar import snapshot

data = Path(__file__).with_name("data")
for name in ("Cat", "Owl"):
    with Image.open(Path(sys.argv[1]) / (name + ".png")) as image:
        thumb = ImageOps.pad(image.convert("L"), (96, 48))
        (data / (name + ".gray")).write_bytes(thumb.tobytes())

for i in range(3):
    feed = {"now": 100, "aircraft": [
        {"lat": 0.1, "lon": 0.03 * i, "seen_pos": 1},
        {"lat": 0.04 * i, "lon": -0.1, "seen_pos": 2},
    ]}
    image = snapshot(feed, 0, 0, 22, 105)
    (data / f"map{i}.bits").write_bytes(image.tobytes("raw", "1;R"))
