<img src="assets/icon.svg" width="64" height="64" alt="">

# FerriFinch

FerriFinch is a project to build standalone Rust LoRa firmware for the M5Stack Cardputer-Adv and Cap LoRa-1262. The [roadmap](ROADMAP.md) covers the native interface, mesh networking and compatibility with Meshtastic radios and phone apps.

**The available alpha is a hybrid prototype.** It adds a progressive monochrome image viewer to Meshtastic’s C++ firmware. A Python sender uses a second Meshtastic node. A Rust decoder draws a coarse preview after the first packet and fills in the remaining pixels over three more packets.

## Download the hybrid alpha for M5Launcher 3.1.0

**[Download the v0.1.0-alpha.1 SD installer](https://github.com/IncredibleZuess/FerriFinch/releases/download/v0.1.0-alpha.1/FerriFinch-v0.1.0-alpha.1-Cardputer-Adv-M5Launcher-3.1.bin)** · [Release notes and checksums](https://github.com/IncredibleZuess/FerriFinch/releases/tag/v0.1.0-alpha.1)

This experimental build has passed host checks. Physical installation, radio delivery, GPS and phone pairing still need hardware verification.

1. Back up your apps and settings. Allow at least 3 MiB of contiguous free flash. Launcher can reclaim partitions when space is tight.
2. Copy the single **.bin** to your microSD card.
3. Open the file in M5Launcher and select **Install**. Cancel if prompted to remove another app.

**Use the M5Launcher SD installer only.** Direct USB flashing of this package can overwrite the launcher. The app reserves the storage label `ffprefs`. NVS remains shared. Use a private test mesh.

## What works today

The host checks cover a 96×48 image, packet loss after the first pass, out-of-order refinements, malformed input and aircraft plots from sample data. The phone app handles regular Meshtastic messages. The image viewer runs on the Cardputer. Aircraft snapshots require an external ADS-B feed. Codec2 voice notes and Robot36 SSTV are desktop experiments.

[Build, test and send an image](prototype/README.md) · [Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md)

The firmware incorporates [Meshtastic](https://github.com/meshtastic/firmware/tree/4a8598314d4abc541f21f5481d331ce0dbeedd4f) under the [GNU GPL v3](LICENSE). The release includes the modified firmware source and the upstream submodules. Third-party components retain their own notices.
