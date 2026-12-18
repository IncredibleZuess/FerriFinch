# Check the native firmware

Run these commands from the repository root. The [workflow](../../.github/workflows/native-checks.yml)
pins the toolchains and runs the same checks on pull requests and pushes to main.

## Run local checks

Use Bash, Rust 1.99.1, and Python 3.12.16. Keep a committed lockfile for the firmware and each crate under
`crates/*/Cargo.toml`. For offline runs,
set `CARGO_NET_OFFLINE=true` after caching dependencies for each target.

```sh
tools/native-checks/check host
```

The host check runs Cargo tests and the available SD packaging tests.
For the parser test, install a C++17 compiler and export `LAUNCHER_REPO`
as the absolute path to a local [Launcher 3.1.0](https://github.com/bmorcelli/Launcher/tree/3.1.0)
Git clone. Without it, the suite reports a skip. CI supplies the exact commit.

Activate a virtual environment with both `python` and `python3` on PATH.
Run the FF1 packet and frame comparison, the Robot36 PCM comparison
and the audio driver's Robot36 checkerboard test.

```sh
python -m pip install -r tools/native-checks/requirements.txt
tools/native-checks/check references
```

With espup 0.19.0, install the ESP toolchain once. Source its export
file in each new shell. This builds release libraries with `core,alloc` for BLE
and enables the storage crate's `esp32s3` feature.

```sh
espup install --targets esp32s3 --toolchain-version 1.100.0.0 --skip-version-parse \
  --crosstool-toolchain-version 16.1.0_20260609 --export-file "$HOME/export-esp.sh"
source "$HOME/export-esp.sh"
tools/native-checks/check xtensa
```

## Stage a reviewed SD installer

Every pull request builds a test installer with a placeholder version and
runs the tagged Launcher parser. Only manual dispatch on a matching tag
uploads the verified files. The [firmware build](../../firmware/README.md)
uses a custom linker script for its pinned HAL version.

After review, dispatch the workflow on the matching tag. For example,
substitute the actual reviewed tag in both places.

```sh
gh workflow run native-checks.yml --ref v0.2.0-alpha.1 -f version=v0.2.0-alpha.1
```

To repeat the packaging step locally, check out the reviewed tag in a
clean tree. Load the ESP environment and set `LAUNCHER_REPO` as above.
Use a new output directory.

```sh
python -m pip install uv==0.14.0
python -B tools/native-checks/installer.py v0.2.0-alpha.1 sd
```

The workflow checks the tag name. Review and tag provenance remain manual.
The local command trusts the supplied version. Both use `firmware/scripts/build.sh` for the same source-derived build ID,
linker flags, fixed descriptor timestamp and flash parameters.
Only the verified SD installer and `SHA256SUMS` enter the workflow artifact.
Keep the matching source tag for release. Publication, public download verification,
and [hardware checks](../native-release/HARDWARE.md) remain separate.

## Compare two source directories

Run from a clean repository root with the ESP environment, uv and
`LAUNCHER_REPO` configured above. Both builds below use committed files
and an unpublished test version. Keep build outputs outside the source tree.

```sh
set -eu
scratch=$(mktemp -d)
git archive HEAD > "$scratch/source.tar"
for name in first second-checkout; do
    mkdir "$scratch/$name"
    tar -xf "$scratch/source.tar" -C "$scratch/$name"
    (cd "$scratch/$name" && python3 -B tools/native-checks/installer.py \
        v0.0.0-alpha.1 "$scratch/$name-sd")
done
app=firmware/target/xtensa-esp32s3-none-elf/release/finch-boot.app.bin
cmp "$scratch/first/$app" "$scratch/second-checkout/$app"
diff -rq "$scratch/first-sd" "$scratch/second-checkout-sd"
```

The tag is part of the installer filename. Compare the same tag and toolchain
in both directories. Published alpha.2 and alpha.3 predate the staging fix.
Verify those releases against their published SHA256SUMS.
