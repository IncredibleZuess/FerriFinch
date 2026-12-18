"""Wrap a Cardputer-Adv application for M5Launcher 3.1's SD installer."""
import hashlib
import struct
import sys
from pathlib import Path

source, destination = map(Path, sys.argv[1:])
app = source.read_bytes()
if app[0] != 0xE9 or app[12:14] != b"\x09\x00" or app[32:36] != b"\x32\x54\xcd\xab":
    sys.exit("Expected an ESP32-S3 application image")
if app[23] != 1 or hashlib.sha256(app[:-32]).digest() != app[-32:]:
    sys.exit("Invalid ESP image hash")
if b"ffprefs\0" not in app or b"FerriFinch preview" not in app:
    sys.exit("Missing FerriFinch launcher build markers")

# The SD loader reads the data entry first. It allocates storage by label
# and copies only the app because the data offset is beyond EOF.
entry = struct.Struct("<HBBII16sI")
start = 0x10000
size = (len(app) + 0xffff) & ~0xffff
table = entry.pack(0x50AA, 1, 0x82, start + size, 0x70000, b"ffprefs", 0)
table += entry.pack(0x50AA, 0, 0x10, start, size, b"FerriFinch", 0)
table += b"\xeb\xeb" + b"\xff" * 14 + hashlib.md5(table).digest()
# No bootloader, OTA data, NVS contents or filesystem payload.
package = (b"\xff" * 0x8000 + table).ljust(start, b"\xff") + app
output = destination / "FerriFinch-ADV-M5Launcher-3.1.bin"
output.write_bytes(package)
print(hashlib.sha256(package).hexdigest(), output)
