<img src="assets/icon.svg" width="64" height="64" alt="">

# FerriFinch

FerriFinch is experimental Rust firmware for the 8 MiB M5Stack Cardputer-Adv with Cap LoRa-1262. It provides keyboard messaging, BLE phone support, local GNSS maps, progressive images, Robot36 reception and one-second voice notes. It implements a subset of the Meshtastic protocol.

## Native Rust preview for M5Launcher 3.1.0

**[Download v0.1.0-alpha.3 for microSD](https://github.com/IncredibleZuess/FerriFinch/releases/download/v0.1.0-alpha.3/FerriFinch-v0.1.0-alpha.3-Cardputer-Adv-M5Launcher-3.1.bin)** · [Checksums](https://github.com/IncredibleZuess/FerriFinch/releases/download/v0.1.0-alpha.3/SHA256SUMS) · [Release notes](https://github.com/IncredibleZuess/FerriFinch/releases/tag/v0.1.0-alpha.3)

**Hardware testing is pending.** Read the [backup and recovery guide](tools/native-release/HARDWARE.md) before installation. Use M5Launcher’s SD installer only. Direct flashing can overwrite Launcher. Stop if `ffprefs` is in use or Launcher needs to reclaim other data. The native and hybrid releases use incompatible settings formats.

[Board controls and build instructions](firmware/README.md) · [Storage isolation](crates/storage/README.md#isolation-and-recovery) · [Offline verification](tools/native-release/README.md)

On Map, press **A** for [on-demand aircraft snapshots](firmware/README.md#request-an-aircraft-snapshot). This requires an external receiver and a private bridge channel. Never use these plots for navigation.

RF and location sharing start off. LongFast is public. Keep RF off unless the antenna, oscillator and regional settings are confirmed.

## Earlier hybrid prototype

FerriFinch adds a progressive monochrome image viewer to Meshtastic on the M5Stack Cardputer-Adv with the Cap LoRa-1262. A Python sender uses a second Meshtastic node. A Rust decoder draws a coarse preview after the first packet and fills in the remaining pixels over three more packets.

### Hybrid download for M5Launcher 3.1.0

**[Download the v0.1.0-alpha.1 SD installer](https://github.com/IncredibleZuess/FerriFinch/releases/download/v0.1.0-alpha.1/FerriFinch-v0.1.0-alpha.1-Cardputer-Adv-M5Launcher-3.1.bin)** · [Release notes and checksums](https://github.com/IncredibleZuess/FerriFinch/releases/tag/v0.1.0-alpha.1)

This experimental build has passed host checks. Physical installation, radio delivery, GPS and phone pairing still need hardware verification.

1. Back up your apps and settings. Allow at least 3 MiB of contiguous free flash. Launcher can reclaim partitions when space is tight.
2. Copy the single **.bin** to your microSD card.
3. Open the file in M5Launcher and select **Install**. Cancel if prompted to remove another app.

**Use the M5Launcher SD installer only.** Direct USB flashing of this package can overwrite the launcher. The app reserves the storage label `ffprefs`. NVS remains shared. Use a private test mesh.

### Hybrid features

The host checks cover a 96×48 image, packet loss after the first pass, out-of-order refinements, malformed input and aircraft plots from sample data. The phone app handles regular Meshtastic messages. The image viewer runs on the Cardputer. Aircraft snapshots require an external ADS-B feed. Codec2 voice notes and Robot36 SSTV are desktop experiments.

[Build, test and send an image](prototype/README.md) · [Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md)

The hybrid firmware incorporates [Meshtastic](https://github.com/meshtastic/firmware/tree/4a8598314d4abc541f21f5481d331ce0dbeedd4f) under the [GNU GPL v3](LICENSE). The release includes the modified firmware source and the upstream submodules. Third-party components retain their own notices.
