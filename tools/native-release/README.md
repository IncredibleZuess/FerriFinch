# Package a native FerriFinch build

Use Python 3.10 or later. The builder and verifier use only the standard library.
The output targets the **M5Launcher 3.1.0 SD installer only** on an 8 MiB
Cardputer-Adv. Direct flashing can erase Launcher. Keep the raw app, ELF,
factory images and private backups outside the release directory.

## Prepare the Rust application

Build the reviewed tag for `xtensa-esp32s3-none-elf`. Include
`esp_bootloader_esp_idf::esp_app_desc!();` and retain these exact bytes
in flash read-only data. For example, call `core::hint::black_box(NATIVE);`
in the entry function with this static.

```rust
static NATIVE: &[u8; 29] = b"FerriFinch native v1\0ffprefs\0";
```

The marker identifies the intended build type. The caller supplies the
release tag independently of the app descriptor. Anyone can forge it or recompute
hashes. Verify the source tag and build provenance separately. Remap local
source paths with rustc's `--remap-path-prefix`. The verifier checks common
home and temporary directory prefixes. Review the release for private data too.

Convert the ELF to an app-only image with an appended hash. For example,
run these commands from the repository root with esptool 5.4.0. Set `ELF`
to the release executable and `TAG` to the reviewed tag, such as
`v0.2.0-alpha.1`. Choose a new or empty output directory.

```sh
mkdir -p build
esptool --chip esp32s3 elf2image --flash-size 8MB -o build/app.bin "$ELF"
python3 tools/native-release/package.py "$TAG" build/app.bin build/sd
python3 tools/native-release/verify.py "$TAG" build/sd --app build/app.bin
(cd build/sd && sha256sum -c SHA256SUMS)
```

Tags use `vMAJOR.MINOR.PATCH` with an optional `-alpha.N`, `-beta.N`
or `-rc.N`. Launcher [uses the filename to find updates](https://github.com/bmorcelli/Launcher/blob/3.1.0/src/app_registry.cpp).
Keep the generated filename. Verify the installer and its checksum file in
a directory containing only those two files. Publish only the SD installer and its
`SHA256SUMS` alongside the source for that tag. Download both files and the
source without credentials. Compare the source revision and downloaded digest
with the reviewed build. Run `verify.py "$TAG" DOWNLOAD_DIRECTORY` offline
without `--app` when the raw build is unavailable.

## Repeat the host checks

Set `LAUNCHER_REPO` to a local Git clone of
[Launcher](https://github.com/bmorcelli/Launcher/tree/3.1.0) containing the
3.1.0 commit. Without this variable, the unit suite skips the parser test.

```sh
export LAUNCHER_REPO
python3 -m unittest discover -s tools/native-release -v
python3 tools/native-release/check_launcher.py "$LAUNCHER_REPO" build/sd/*.bin
```

The parser check uses a C++17 compiler to build the tagged
SD parser and partition size logic with host file and board adapters.
The tests cover aligned and unaligned app sizes. The final command checks
the app copy range and the empty 448 KiB partition. It never accesses hardware.

## Inspect the SD layout

| File offset | Contents |
| --- | --- |
| `0x0000` through `0x7fff` | Erased bytes |
| `0x8000` | Data entry first, subtype `0x82`, label `ffprefs`, size `0x70000` |
| `0x8020` | OTA app entry, subtype `0x10`, label `FerriFinch`, capacity rounded up to 64 KiB |
| `0x8040` | Table MD5 record, then erased bytes |
| `0x10000` through EOF | Original ESP app including its checksum and SHA-256 |

The data offset equals `0x10000` plus app capacity, at or beyond EOF.
Launcher assigns the actual flash offsets. The [stock layout](https://github.com/bmorcelli/Launcher/blob/3.1.0/support_files/custom_8Mb.csv)
uses the first `0x170000` bytes. Reserving `0x70000` more leaves an absolute
app limit of `0x620000`. Installed apps can reduce available space.
Follow the [bench and recovery procedure](HARDWARE.md) before installation.
