"""Plot a local, north-up aircraft snapshot from readsb/dump1090 aircraft.json."""
import argparse
import json
import math
import time
from pathlib import Path

from PIL import Image, ImageDraw


def snapshot(feed, lat, lon, radius, now):
    if not (-90 <= lat <= 90 and -180 <= lon <= 180 and 0 < radius <= 200):
        raise ValueError("Check latitude, longitude and range (0 to 200 km)")
    age = now - feed["now"]
    if not -5 <= age <= 60:
        raise ValueError("Receiver snapshot is stale or clock is wrong")
    image = Image.new("1", (96, 48))
    draw = ImageDraw.Draw(image)
    draw.ellipse((25, 1, 71, 47), outline=1)
    draw.line((46, 24, 50, 24), fill=1)
    draw.line((48, 22, 48, 26), fill=1)
    draw.text((1, 0), "N", fill=1)
    draw.text((1, 34), f"{radius:g}", fill=1)
    for plane in feed["aircraft"]:
        if "lat" not in plane or "lon" not in plane or not 0 <= plane.get("seen_pos", 61) <= 60 - age:
            continue
        north = (plane["lat"] - lat) * 111.2
        east = ((plane["lon"] - lon + 180) % 360 - 180) * 111.2 * math.cos(math.radians(lat))
        if math.hypot(north, east) <= radius:
            x, y = round(48 + east * 22 / radius), round(24 - north * 22 / radius)
            draw.rectangle((x - 1, y - 1, x + 1, y + 1), fill=1)
    return image


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("feed", type=Path)
    parser.add_argument("latitude", type=float)
    parser.add_argument("longitude", type=float)
    parser.add_argument("radius_km", type=float)
    parser.add_argument("output")
    args = parser.parse_args()
    snapshot(json.loads(args.feed.read_text()), args.latitude, args.longitude,
             args.radius_km, time.time()).save(args.output)
