# FerriFinch feasibility build

The target is an [M5Stack Cardputer-Adv with a Cap LoRa-1262](https://docs.m5stack.com/en/cap/Cap_LoRa-1262). The cap supplies the SX1262 radio and GNSS receiver.

Keep [Meshtastic's Cardputer firmware](https://github.com/meshtastic/firmware/tree/4a8598314d4abc541f21f5481d331ce0dbeedd4f/variants/esp32s3/m5stack_cardputer_adv) in charge of LoRa, BLE, pairing, messages and GPS. A C++ module passes image packets to Rust and draws the result on the Cardputer. The stock phone app has no FerriFinch image viewer. [MeshCore](https://github.com/meshcore-dev/MeshCore/blob/main/docs/companion_protocol.md) has a different companion protocol. A standalone Rust radio would need a Meshtastic-compatible phone interface and mesh implementation.

## Run the local checks

Use Linux, Python 3.12, Rust and uv. Run all commands from this directory.

```sh
uv venv --python 3.12
source .venv/bin/activate
uv pip install -r requirements.txt
python check.py
python send.py photo.png
```

Use any local image for the last command. It prints four packet lengths without opening a serial port. The check exercises the sender, Rust C interface, intermediate images and aircraft plot with synthetic inputs.

## Build for the Cardputer-Adv

Install [Espressif's Rust toolchain](https://docs.espressif.com/projects/rust/book/getting-started/toolchain.html) once. The script downloads a pinned Meshtastic checkout into the ignored firmware directory. Reserve that directory for the build script.

```sh
cargo install espup --locked
espup install --targets esp32s3
source ~/export-esp.sh
./build.sh
```

The build does not flash a device. The Rust archive is under `target/xtensa-esp32s3-none-elf/release/`. PlatformIO writes board outputs under `firmware/.pio/build/m5stack-cardputer-adv/`.

## Image protocol

Each [PRIVATE_APP](https://github.com/meshtastic/protobufs/blob/baf8ce972e8d13d7ff39aa0549e2b7c86b1b4f48/meshtastic/portnums.proto) packet carries the three ASCII bytes `FF1`, a pass number, a little-endian 32-bit image ID and 144 bytes of pixels. Each byte holds eight pixels, least significant bit first. The sender samples each 2×2 block in row-major order. Pass zero expands the top-left sample to fill the block. Passes one through three replace the remaining samples.

A lost first pass prevents decoding. Later passes can arrive in any order. A new first pass from another sender or image replaces the active transfer. The prototype has no replay protection, sender allowlist or application-level recovery. Use a private test mesh. The sender requests acknowledgements but does not verify delivery. Choose packet spacing for the [radio preset](https://meshtastic.org/docs/overview/radio-settings/), network load and regional restrictions. Use a second Meshtastic node for the sender.

```sh
python send.py photo.png --device "$SERIAL_PORT" --dest "$NODE_ID" --interval "$SECONDS_BETWEEN_PACKETS"
```

Use a unicast ID such as `!1234abcd`. Check phone pairing, ordinary text, GPS and the image frame on hardware. Measure free heap and the largest contiguous block before and during reception. The fixed 576-byte bitmap and 12-byte transfer state exclude the module object, screen buffers and Meshtastic's own allocations. Rust alone does not establish a memory saving.

## Aircraft snapshots

The [SX1262](https://www.semtech.com/products/wireless-rf/lora-connect/sx1262) tops out at 960 MHz. Use a separate [ADS-B receiver](https://www.faa.gov/documentLibrary/media/Advisory_Circular/AC%2090-114.pdf) for 1090 MHz traffic. Supply a fresh readsb or dump1090 aircraft.json, observer latitude, longitude and radius in kilometres.

```sh
python radar.py aircraft.json -26.20 28.04 50 radar.png
python send.py radar.png
```

North is up. The cross marks the observer. The ring shows the chosen range. This is a snapshot, unsuitable for navigation. The script needs a supplied location. It does not read the board GPS or stream aircraft traffic. For a live local map, update from GNSS and the receiver locally and keep map tiles on microSD.

## Audio experiments

Use a terminal with FFmpeg, [PySSTV](https://github.com/dnet/pySSTV), [sstv](https://github.com/colaclanth/sstv) and [Codec2](https://github.com/drowe67/codec2) commands c2enc and c2dec available.

```sh
uv pip install pysstv==0.5.10 'git+https://github.com/colaclanth/sstv.git@3e556eee8ad4c4425799cb652bac26ee58f8e113'
./media.sh photo.png speech.wav new-output-directory
```

Robot36 encodes an image as audio. The script decodes that audio locally and prepares a thumbnail for LoRa. Transmitting the audio waveform would use much more airtime. For photos, consider ordered dithering. For repeated maps, send only changed tiles with periodic complete frames.

The second experiment encodes up to one second of speech with Codec2 700C and decodes it to playback.wav. A one-second test produced a 107-byte Codec2 file including its header. Short recorded clips are a better first target than a continuous call. [Meshtastic's audio module](https://github.com/meshtastic/firmware/blob/4a8598314d4abc541f21f5481d331ce0dbeedd4f/src/modules/esp32/AudioModule.cpp) requires SX1280. These host experiments do not add voice or SSTV playback to the Cardputer.

## Install through M5Launcher on a Cardputer-Adv

Use the SD installer in [M5Launcher 3.1.0](https://github.com/bmorcelli/Launcher/releases/tag/3.1.0). Earlier versions may interpret the storage label differently. Back up your apps and settings first. Allow at least 3 MiB of contiguous free flash aligned to 64 KiB. If space is tight, [Launcher may reclaim data partitions](https://github.com/bmorcelli/Launcher/blob/3.1.0/src/partition_install_layout.cpp). Cancel any prompt to remove or overwrite an unrelated app.

1. Copy only `FerriFinch-ADV-M5Launcher-3.1.bin` to the microSD card.
2. In M5Launcher, browse to the file and select **Install**.
3. Use M5Launcher for subsequent updates. The Meshtastic OTA loader switch is disabled in this build.

This package is exclusive to [Launcher's SD installer](https://github.com/bmorcelli/Launcher/blob/3.1.0/src/sd_functions.cpp). Never write it directly to flash. It contains an application and layout metadata. Launcher allocates the app and a 448 KiB data partition named `ffprefs`. Reserve that label for FerriFinch. FerriFinch can format that partition if it cannot mount it. The package has no bootloader or filesystem payload. NVS remains shared for settings and Bluetooth. A factory reset skips the full NVS erase, so stored bonds may survive.

To reproduce the package with the build environment above, run `./build.sh --m5launcher`. This uses a separate checkout under `target/`. The installer package appears in `target/`. Keep the ordinary build and its factory image separate.
