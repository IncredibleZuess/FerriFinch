"""Run the tagged M5Launcher 3.1.0 SD parser on packages, offline."""

import argparse
import subprocess
import tempfile
from pathlib import Path

REVISION = "20f41f0d315fefc6903cc4016ef72d571f5f475b"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("launcher", type=Path, help="local Launcher git repository")
    parser.add_argument("packages", type=Path, nargs="+")
    args = parser.parse_args()

    def excerpt(path, start, stop):
        source = subprocess.check_output(
            ["git", "-C", args.launcher, "show", f"{REVISION}:{path}"], text=True
        )
        first = source.index(start)
        return source[first:source.index(stop, first)]

    sd = "src/sd_functions.cpp"
    model = "src/partition_table_model.cpp"
    source = "\n".join([
        excerpt(model, "void launcherPartitionInitDefaultSizes()", "bool LauncherPartitionEntry::isApp"),
        excerpt(model, "uint32_t launcherAlignUp(", "\n}\n") + "\n}",
        excerpt(sd, "static bool readSdBytes(", "static bool installFromSdDynamic("),
        excerpt(sd, "static bool readSdInstallImage(", "String sdFirmwareUpdateTarget("),
    ])
    with tempfile.TemporaryDirectory() as tmp:
        (Path(tmp) / "sd_parser.inc").write_text(source)
        binary = Path(tmp) / "check"
        subprocess.run(["c++", "-std=c++17", "-I", tmp, Path(__file__).with_name("sd_host.cpp"),
                        "-o", binary], check=True)
        subprocess.run([binary, *args.packages], check=True)


if __name__ == "__main__":
    main()
