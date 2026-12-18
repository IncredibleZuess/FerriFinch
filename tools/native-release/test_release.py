"""Host tests for the public release commands and binary formats."""

import hashlib
import os
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from package import build
from verify import verify_package

HERE = Path(__file__).resolve().parent
TAG = "v0.2.0-alpha.1"
NAME = "FerriFinch-v0.2.0-alpha.1-Cardputer-Adv-M5Launcher-3.1.bin"


def with_hash(data):
    return bytes(data) + hashlib.sha256(data).digest()


def fixture(length=0x10010, marker=b"FerriFinch native v1\0ffprefs\0"):
    # Two ESP segments with an app descriptor in DROM and an IRAM entry.
    header = struct.pack("<BBBBIB3xH3xH4xB", 0xE9, 2, 2, 0x3F, 0x40378000, 0xEE, 9, 65535, 1)
    descriptor = struct.pack("<I28x32s32s160x", 0xABCD5432, b"0.2.0", b"ferrifinch")
    code = b"\x06\xff\xff\x00" * 4
    rodata = (descriptor + marker).ljust(length - 40 - len(code) - 48, b"\0")
    body = header + struct.pack("<II", 0x3C000020, len(rodata)) + rodata
    body += struct.pack("<II", 0x40378000, len(code)) + code
    checksum = 0xEF
    for byte in rodata + code:
        checksum ^= byte
    return with_hash(body + bytes(15) + bytes([checksum]))


class ReleaseTests(unittest.TestCase):
    def test_boundaries(self):
        for size in (0xFFF0, 0x10000, 0x10010, 0x620000):
            with self.subTest(size=size):
                app = fixture(size)
                package = build(app)
                self.assertEqual(package[0x10000:], app)
                self.assertEqual(verify_package(package), app)
        with self.assertRaises(ValueError):
            build(fixture(0x620010))

    def test_wrong_inputs(self):
        app = fixture()
        factory = b"\xe9" + bytes(65535) + app
        for data in (b"", app[:32], app[:-1], factory, build(app), fixture(marker=b"ffprefs\0"),
                     fixture(marker=b"FerriFinch preview\0ffprefs\0"),
                     fixture(marker=b"FerriFinch native v1\0ffprefs\0FerriFinch preview"),
                     fixture(marker=b"FerriFinch native v1\0ffprefs\0/home/example/"),
                     app + b"data", with_hash(app + bytes(4096))):
            with self.assertRaises(ValueError):
                build(data)

    def test_corruption_even_with_new_hash(self):
        app = fixture()
        for offset in (0, 1, 2, 3, 7, 12, 23, 24, 28, 32, 300, -34, -33, -1):
            with self.subTest(offset=offset):
                bad = bytearray(app)
                bad[offset] ^= 0x80
                corrupt = with_hash(bad[:-32]) if offset != -1 else bad
                with self.assertRaises(ValueError):
                    build(corrupt)
                with self.assertRaises(ValueError):
                    verify_package(build(app)[:65536] + corrupt)

    def test_layout_corruption_even_with_new_md5(self):
        package = build(fixture())
        for offset in (0, 0x7FFF, 0x8000, 0x8002, 0x8003, 0x8004, 0x8008, 0x800C,
                       0x8023, 0x8024, 0x8028, 0x803F, 0x8040, 0x8050, 0x8060, 0xFFFF):
            with self.subTest(offset=offset):
                bad = bytearray(package)
                bad[offset] ^= 1
                if 0x8000 <= offset < 0x8040:
                    bad[0x8050:0x8060] = hashlib.md5(bad[0x8000:0x8040], usedforsecurity=False).digest()
                with self.assertRaises(ValueError):
                    verify_package(bad)

    @unittest.skipUnless(os.getenv("LAUNCHER_REPO"), "set LAUNCHER_REPO for tagged SD parser")
    def test_launcher(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages = []
            for length in (65536, 65552):
                path = Path(tmp) / f"{length}.bin"
                path.write_bytes(build(fixture(length)))
                packages.append(path)
            subprocess.run(
                [sys.executable, HERE / "check_launcher.py", os.environ["LAUNCHER_REPO"], *packages],
                check=True,
            )

    def test_commands(self):
        def run(command, *args, ok=True):
            result = subprocess.run([sys.executable, HERE / command, *args], capture_output=True)
            self.assertEqual(result.returncode, 0 if ok else 2, result.stderr)

        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "private.bin"
            release = Path(tmp) / "release"
            app.write_bytes(fixture())
            for tag in ("../bad", "v0.2", "v01.1.1", "v1.2.3\n"):
                run("package.py", tag, app, release, ok=False)
            self.assertFalse(release.exists())
            run("package.py", TAG, app, release)
            run("verify.py", TAG, release, "--app", app)
            self.assertEqual(sorted(p.name for p in release.iterdir()), [NAME, "SHA256SUMS"])
            digest = hashlib.sha256((release / NAME).read_bytes()).hexdigest()
            sums = release / "SHA256SUMS"
            self.assertEqual(sums.read_bytes(), f"{digest}  {NAME}\n".encode())
            app.write_bytes(fixture(65536))
            run("verify.py", TAG, release, "--app", app, ok=False)
            run("package.py", TAG, app, release, ok=False)
            run("verify.py", TAG, release)
            extra = release / "factory.bin"
            extra.write_bytes(b"unexpected")
            run("verify.py", TAG, release, ok=False)
            extra.unlink()
            sums.write_bytes(b"")
            run("verify.py", TAG, release, ok=False)
