"""Build one native firmware executable and stage only the verified SD files."""

import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
RELEASE = ROOT / "tools/native-release"
TARGET = "xtensa-esp32s3-none-elf"
sys.path.insert(0, str(RELEASE))
from verify import asset_name


def build():
    firmware = ROOT / "firmware"
    subprocess.run(["bash", "scripts/build.sh"], cwd=firmware, check=True)
    return firmware / "target" / TARGET / "release/finch-boot.app.bin"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("output", type=Path, help="new directory for the SD release")
    args = parser.parse_args()
    try:
        name = asset_name(args.tag)
    except ValueError as error:
        parser.error(str(error))
    if not (ROOT / "firmware/Cargo.toml").is_file():
        parser.error("integrate firmware/Cargo.toml before packaging")
    if not os.getenv("LAUNCHER_REPO"):
        parser.error("set LAUNCHER_REPO to the Launcher 3.1.0 clone")
    if args.output.exists():
        parser.error("choose a new output directory")

    app = build()
    with tempfile.TemporaryDirectory(dir=args.output.parent) as work:
        sd = Path(work) / "sd"
        subprocess.run([sys.executable, RELEASE / "package.py", args.tag, app, sd], check=True)
        subprocess.run([sys.executable, RELEASE / "verify.py", args.tag, sd, "--app", app], check=True)
        subprocess.run(["sha256sum", "-c", "SHA256SUMS"], cwd=sd, check=True)
        subprocess.run([sys.executable, RELEASE / "check_launcher.py", os.environ["LAUNCHER_REPO"],
                        sd / name], check=True)
        sd.rename(args.output)


if __name__ == "__main__":
    main()
