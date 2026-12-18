# Check the native firmware

Run these commands from the repository root. The [workflow](../../.github/workflows/native-checks.yml)
pins the toolchains and runs the same checks on pull requests and pushes to main.

## Run local checks

Use Bash, Rust 1.99.1, and Python 3.12.16. Each crate under
`crates/*/Cargo.toml` needs its own committed lockfile. For offline runs,
set `CARGO_NET_OFFLINE=true` after caching dependencies for each target.

```sh
tools/native-checks/check host
```

The host check runs Cargo tests and the available SD packaging tests.
For the parser test, install a C++17 compiler and export `LAUNCHER_REPO`
as the absolute path to a local [Launcher 3.1.0](https://github.com/bmorcelli/Launcher/tree/3.1.0)
Git clone. Without it, the suite reports a skip. CI supplies the exact commit.

Activate a virtual environment with both `python` and `python3` on PATH.
Run the FF1 packet and frame comparison and the Robot36 PCM comparison
for the crates present in this checkout.

```sh
python -m pip install -r tools/native-checks/requirements.txt
tools/native-checks/check references
```

With espup 0.19.0, install the ESP toolchain once. Source its export
file in each new shell. This builds release libraries with `core`
and enables the storage crate's `esp32s3` feature.

```sh
espup install --targets esp32s3 --toolchain-version 1.100.0.0 --skip-version-parse \
  --crosstool-toolchain-version 16.1.0_20260609 --export-file "$HOME/export-esp.sh"
source "$HOME/export-esp.sh"
tools/native-checks/check xtensa
```

## Stage a reviewed SD installer

Commit `firmware/Cargo.toml`, its lockfile, and one binary target.
Keep linker flags in `firmware/.cargo/config.toml` under
`[target.xtensa-esp32s3-none-elf]` or in the build script.
Use the [native descriptor and marker](../native-release/README.md).
Lock `esp-hal` to 1.2.3 within `~1.2.2` to avoid startup literal relocation
errors with this compiler.

After review, dispatch the workflow on the matching tag. For example,
substitute the actual reviewed tag in both places.

```sh
gh workflow run native-checks.yml --ref v0.2.0-alpha.1 -f version=v0.2.0-alpha.1
```

To repeat the packaging step locally, check out the reviewed tag in a
clean tree. Load the ESP environment and set `LAUNCHER_REPO` as above.
Use a new output directory.

```sh
python -m pip install esptool==5.4.0
python -B tools/native-checks/installer.py v0.2.0-alpha.1 sd
```

The workflow checks the tag name. Review and tag provenance remain manual.
The local command trusts the supplied version. Both build from the firmware
directory with `core,alloc` and use the commit timestamp for the ESP descriptor.
Only the verified SD installer and `SHA256SUMS` enter the workflow artifact.
Keep the matching source tag for release. Publication, public download verification,
and [hardware checks](../native-release/HARDWARE.md) remain separate.
