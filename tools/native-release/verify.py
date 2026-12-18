"""Verify a native FerriFinch SD release offline, without running the builder."""

import argparse
import hashlib
import re
import struct
from functools import reduce
from operator import xor
from pathlib import Path

APP_OFFSET = 0x10000
PREFS_SIZE = 0x70000
# Cardputer custom_8Mb.csv reserves through the end of coredump.
MAX_APP = 0x800000 - 0x170000 - PREFS_SIZE
MARKER = b"FerriFinch native v1\0ffprefs\0"


def asset_name(tag):
    number = r"(?:0|[1-9][0-9]*)"
    if not re.fullmatch(rf"v{number}\.{number}\.{number}(?:-(?:alpha|beta|rc)\.{number})?", tag):
        raise ValueError("expected a tag like v1.2.3 or v1.2.3-alpha.1")
    return f"FerriFinch-{tag}-Cardputer-Adv-M5Launcher-3.1.bin"


def read_bounded(path, limit):
    with path.open("rb") as source:
        data = source.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{path.name} exceeds {limit} bytes")
    return data


def verify_app(app):
    if not 24 + 8 + 256 + 32 < len(app) <= MAX_APP:
        raise ValueError("app size outside Cardputer limits")
    if app[0] != 0xE9 or app[12:14] != b"\x09\x00" or not 1 <= app[1] <= 16:
        raise ValueError("expected an ESP32-S3 app image")
    if app[2] > 3 or app[3] >> 4 != 3 or app[3] & 15 not in (0, 1, 2, 15):
        raise ValueError("expected an 8 MiB flash configuration")
    if app[23] != 1 or hashlib.sha256(app[:-32]).digest() != app[-32:]:
        raise ValueError("missing or invalid ESP SHA-256")
    if b"FerriFinch preview" in app:
        raise ValueError("hybrid prototype build")
    if any(prefix in app for prefix in (b"/home/", b"/root/", b"/Users/", b"C:\\Users\\", b"/tmp/")):
        raise ValueError("possible local build path in app, remap paths before release")

    entry = struct.unpack_from("<I", app, 4)[0]
    cursor = 24
    checksum = 0xEF
    native = executable = False
    for index in range(app[1]):
        if cursor + 8 > len(app) - 32:
            raise ValueError("truncated ESP segment header")
        address, size = struct.unpack_from("<II", app, cursor)
        cursor += 8
        end = cursor + size
        if end > len(app) - 32 or size % 4:
            raise ValueError("invalid ESP segment size")
        segment = app[cursor:end]
        limit = address + size
        drom = 0x3C000000 <= address < limit <= 0x3E000000
        irom = 0x42000000 <= address < limit <= 0x44000000
        iram = 0x40370000 <= address < limit <= 0x403E0000
        dram = 0x3FC88000 <= address < limit <= 0x3FD00000
        rtc = (0x50000000 <= address < limit <= 0x50002000 or
               0x600FE000 <= address < limit <= 0x60100000)
        if not (drom or irom or iram or dram or rtc or (address == 0 and not any(segment))):
            raise ValueError("invalid ESP32-S3 load range or padding segment")
        if (drom or irom) and address % 65536 != cursor % 65536:
            raise ValueError("misaligned flash segment")
        if index == 0 and (not drom or size < 256 or segment[:4] != b"\x32\x54\xcd\xab"):
            raise ValueError("missing ESP application descriptor")
        if drom and MARKER in segment:
            native = True
        if (irom or iram) and address <= entry < limit:
            executable = True
        checksum = reduce(xor, segment, checksum)
        cursor = end

    checksum_at = cursor | 15
    if checksum_at + 33 != len(app) or any(app[cursor:checksum_at]):
        raise ValueError("invalid ESP padding or trailing payload")
    if app[checksum_at] != checksum:
        raise ValueError("invalid ESP checksum")
    if not executable or not native:
        raise ValueError("missing executable entry or native FerriFinch marker")


def verify_package(package):
    if not APP_OFFSET < len(package) <= APP_OFFSET + MAX_APP:
        raise ValueError("invalid package length")
    if package[:0x8000].strip(b"\xff") or package[0x8060:APP_OFFSET].strip(b"\xff"):
        raise ValueError("unexpected payload outside partition table and app")
    table = package[0x8000:0x8040]
    if package[0x8040:0x8050] != b"\xeb\xeb" + b"\xff" * 14:
        raise ValueError("invalid table terminator")
    if package[0x8050:0x8060] != hashlib.md5(table, usedforsecurity=False).digest():
        raise ValueError("invalid partition table MD5")
    prefs, ota = struct.iter_unpack("<HBBII16sI", table)
    app = package[APP_OFFSET:]
    capacity = ((len(app) + 65535) // 65536) * 65536
    if prefs != (0x50AA, 1, 0x82, APP_OFFSET + capacity, PREFS_SIZE, b"ffprefs".ljust(16, b"\0"), 0):
        raise ValueError("expected empty 448 KiB ffprefs first")
    if ota != (0x50AA, 0, 0x10, APP_OFFSET, capacity, b"FerriFinch".ljust(16, b"\0"), 0):
        raise ValueError("unexpected OTA app layout")
    verify_app(app)
    return app


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("directory", type=Path)
    parser.add_argument("--app", type=Path, help="also compare against the raw build")
    args = parser.parse_args()
    try:
        name = asset_name(args.tag)
        if {p.name for p in args.directory.iterdir()} != {name, "SHA256SUMS"}:
            raise ValueError("release directory must contain only the SD package and SHA256SUMS")
        package = read_bounded(args.directory / name, APP_OFFSET + MAX_APP)
        digest = hashlib.sha256(package).hexdigest()
        sums = read_bounded(args.directory / "SHA256SUMS", 512)
        if sums != f"{digest}  {name}\n".encode():
            raise ValueError("SHA256SUMS mismatch")
        app = verify_package(package)
        if args.app and read_bounded(args.app, MAX_APP) != app:
            raise ValueError("embedded app differs from build")
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(f"PASS {name}  {digest}")
    print(f"App {len(app)} bytes, ffprefs 448 KiB, no data payload")
    required = ((len(app) + 0xFFFF) & ~0xFFFF) + PREFS_SIZE
    print(f"Allow {required} bytes aligned to 64 KiB")


if __name__ == "__main__":
    main()
