"""Hash local build inputs from cargo metadata, independent of checkout location."""

import hashlib
import json
import sys
from pathlib import Path

firmware = Path.cwd()
files = {
    firmware / name
    for name in (
        "boot.x",
        "Cargo.lock",
        ".cargo/config.toml",
        "scripts/build.sh",
        "scripts/build_id.py",
    )
}
for package in json.load(sys.stdin)["packages"]:
    if package["source"] is not None:
        continue
    manifest = Path(package["manifest_path"])
    files.add(manifest)
    crate = manifest.parent
    files.update(crate.glob("build.rs"))
    if crate != firmware:
        # Some libraries include their README as crate documentation.
        files.update(crate.glob("README.md"))
    for path in (crate / "src").rglob("*"):
        if "target" not in path.relative_to(crate).parts and path.is_file():
            files.add(path)

digest = hashlib.sha256()
for path in sorted(files):
    digest.update(path.relative_to(firmware.parent).as_posix().encode() + b"\0")
    digest.update(hashlib.sha256(path.read_bytes()).digest())
print(digest.hexdigest()[:12])
