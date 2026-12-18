"""Build one native Cardputer-Adv release for the M5Launcher 3.1 SD installer."""

import argparse
import hashlib
import struct
from pathlib import Path

from verify import APP_OFFSET, MAX_APP, PREFS_SIZE, asset_name, read_bounded, verify_app


def build(app):
    verify_app(app)
    entry = struct.Struct("<HBBII16sI")
    size = (len(app) + 0xFFFF) & ~0xFFFF
    # Launcher detects the table only when the first entry is data.
    table = entry.pack(0x50AA, 1, 0x82, APP_OFFSET + size, PREFS_SIZE, b"ffprefs", 0)
    table += entry.pack(0x50AA, 0, 0x10, APP_OFFSET, size, b"FerriFinch", 0)
    table += b"\xeb\xeb" + b"\xff" * 14 + hashlib.md5(table, usedforsecurity=False).digest()
    return (b"\xff" * 0x8000 + table).ljust(APP_OFFSET, b"\xff") + app


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("app", type=Path)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        name = asset_name(args.tag)
        package = build(read_bounded(args.app, MAX_APP))
        args.directory.mkdir(parents=True, exist_ok=True)
        if any(args.directory.iterdir()):
            raise ValueError("choose an empty release directory")
        with (args.directory / name).open("xb") as output:
            output.write(package)
        line = f"{hashlib.sha256(package).hexdigest()}  {name}\n"
        with (args.directory / "SHA256SUMS").open("xb") as sums:
            sums.write(line.encode())
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(line, end="")


if __name__ == "__main__":
    main()
