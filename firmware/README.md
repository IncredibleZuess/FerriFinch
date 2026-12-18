# Standalone Cardputer-Adv firmware

This independent Rust application targets the ESP32-S3 with Cap LoRa-1262.
It leaves the hybrid alpha in `../prototype` untouched.

## Build the application image

Use Linux with Rustup, Python 3, GNU coreutils and uv. Install the pinned
Espressif toolchain once, then load its environment in each new shell.

```sh
cargo install espup --version 0.19.0 --locked
espup install --targets esp32s3 --toolchain-version 1.100.0.0 \
    --crosstool-toolchain-version 16.1.0_20260609
source ~/export-esp.sh
cd firmware
./scripts/build.sh
```

The script builds Rust `core` and `alloc` from the toolchain's sources, uses
`Cargo.lock`, trims compiler paths and sets the descriptor timestamp to the
Unix epoch. The 12-digit hexadecimal build ID covers the Rust sources,
manifest, lockfile, Cargo configuration, linker script and build scripts.
Cargo metadata selects local dependencies. Their manifests, crate READMEs,
build scripts and source trees contribute to the ID. Paths are relative
to the repository. Build output under `target/` is excluded.

Look in `target/xtensa-esp32s3-none-elf/release/` for the ELF
`finch-boot`, its `.symbols` listing and `finch-boot.app.bin`. The script
prints the ELF header, section sizes, app descriptor, esptool image
inspection and SHA-256 digest. Inspect `target/finch-boot.map` for the
linker's input objects. Keep debug and map files local.

The binary contains only an application for an ESP-IDF-compatible bootloader
and partition table. It excludes both. Keep it separate from factory images
and M5Launcher packages. The script has no flash or serial operation.

Use the [offline packaging and verification procedure](../tools/native-release/README.md)
with the app image. The live DROM marker identifies this build for the
M5Launcher 3.1.0 SD package.

## Board integration

The application uses Espressif's Xtensa Rust fork, GCC linker and ROM
symbols through `esp-rom-sys`. The Rust crates `esp-hal`, `esp-rtos` and
`esp-bootloader-esp-idf` provide peripheral access, Embassy scheduling
and the application descriptor. Trouble runs over `esp-radio`.
The map includes Espressif controller and PHY objects from
`libbtdm_app.a`, `libbtbb.a` and `libphy.a` via `esp-wifi-sys-esp32s3` 0.3.0.
esptool 5.1.0 converts the ELF. No Meshtastic checkout, Arduino, PlatformIO
or ESP-IDF SDK build is involved.

Boot starts TIMG0 timer 0 and FROM_CPU_INTR0. The screen owns SPI2,
DMA channel 1, the backlight, keyboard and battery. Pairing replaces
the screen with six digits. A separate signal clears the prompt even
when the UI queue is full. BLE shows ON after authenticated config sync.
The device derives the node number and static random BLE address from
separate parts of a SHA-256 digest of the eFuse MAC. These are stable,
public identifiers. Truncation can cause collisions. Serial diagnostics
omit identifiers, packet contents, panic details and passkeys.

The [phone API](../crates/phone/README.md) reports TX disabled.
The radio shows N/A. Brightness changes last until reboot. This build
does not initialize the cap, persist settings or send mesh packets.
The manifest includes all nine components. The linker can discard unused code.

## Attach the remaining owners

- In `main`, use `identity.node` before moving the identity to the BLE task.
  Set the effective channel and radio snapshot in `Identity::profile`.
  Leave location sharing disabled until consent and policy checks exist.
- Keep DMA channel 0 and `board.audio` for audio. Use `board.bus` for the codec.
  [Cap pins](../crates/radio/README.md) including SPI3 and GPIO12 remain free.
  GNSS uses RX GPIO15 and TX GPIO13.
- Supply supported regions to `Ui::new`. Handle settings and media actions in
  `panel::key` and send effective state back to the UI. Post
  `UiEvent::Radio` only when the driver state changes.
- Read `panel::DRAFTS.receive().await` for local text. Return one
  `UiEvent::SendResult { accepted }` through `runtime::UI`. Retry on a full
  UI queue. Acceptance means the transport accepted the draft for sending.
- Read `runtime::COMMANDS.receive().await` for a phone `Packet`.
  Validate destination, region, channel, IDs and consent before acting.
  The BLE task leaves commands in the session when the bridge fills.
  Disconnect clears queued work. Recheck policy on work already dispatched.
- For received traffic use `UI.try_send(UiEvent::Incoming { from, text })`
  and `BLE.try_send(incoming)` with a validated `finch_phone::Incoming`.
  The bridge retries a full session on the next poll. It discards traffic
  accumulated before the first live poll of a new connection.

## Startup link layout

`esp-hal` 1.2.2 puts the S3's `__pre_init` in IRAM. It shares a literal
pool with `__post_init`. With the pinned compiler, the default linker
script puts that pool in flash beyond the reach of the Xtensa `l32r`
instruction. `boot.x` places the pool and `__post_init` before
`.rwtext` in IRAM and reserves the same number of bytes in the DRAM
alias. Recheck the map when updating the HAL or toolchain.

The linker reports an RWX LOAD segment at `0x42000020`.
Inspect `xtensa-esp-elf-readelf -lSW finch-boot` in the release directory.
The HAL's `esp32s3.x` reserves a gap in IROM so code cannot overlap
DROM data in shared flash. GNU ld combines this writable
`.rotext_dummy` reservation (NOLOAD, NOBITS, WA) with executable
`.text` (AX). The gap contributes no payload to the esptool image.
No writable code section appeared in this build. Keep the warning visible
and recheck the section mapping after toolchain changes.

## Runtime budgets

Run `cargo test --locked` here with host Rust. The tests cover offline editing,
send results, pairing format, queue overload, cancellation, session sync
and retries in both directions.

| Inbox | Consumer | Slots | Static bytes including counters |
| --- | --- | ---: | ---: |
| RADIO | SX1262 owner | 8 | 84 |
| UI | LCD in main | 4 | 1044 |
| STORAGE | storage owner | 4 | 68 |
| GNSS | position parser | 2 | 60 |
| BLE | phone transport | 4 | 1108 |
| COMMANDS | mesh owner | 4 | 1076 |
| DRAFTS | mesh owner | 1 | 256 |

RADIO, STORAGE and GNSS reserve notification IDs for future drivers.
The LCD frame uses 66,156 static bytes. The main, BLE and heartbeat task
pools use 4,672, 10,880 and 104 bytes respectively. Trouble reserves
8,212 bytes for its default packet pool. The linker leaves 96,540 bytes
for the shared CPU0 stack. Check sizes again after integration.
The second symbol column is hexadecimal.

```sh
grep -E 'finch_boot::(runtime::[A-Z]+|panel::DRAFTS|phone::LINK|FRAME|.*POOL|.*HEAP)$|DEFAULT_POOL$|_stack_(start|end)_cpu0$' \
    target/xtensa-esp32s3-none-elf/release/finch-boot.symbols
```

The BLE controller and RTOS share a 96 KiB internal heap, following
the phone link example. The UI and bridge use inline storage.
The heartbeat reports current and estimated peak heap usage once a second.
These counters cover the whole allocator. Actual peaks need a board run.

Use `try_send(item)` from a producer. On overload it returns `Err(item)`
and increments the rejection count. `receive().await` yields before
each FIFO dequeue, even under sustained traffic. Keep handlers bounded
and await I/O. Dropping a pending receive leaves the item queued.
`cancel_pending()` returns the number discarded and leaves dispatched
work with the consumer.

The heartbeat requests a battery refresh and reports one inbox per tick.
`stats()` returns depth, high-water mark, rejection and
cancellation counts and the largest CPU0 stack sample in bytes.
Dispatch samples the stack automatically. Call `sample_stack()` inside
deep handler paths too. Zero means no sample. Samples include shared
executor frames and can miss peaks between calls.

## Pending board checks

Check the splash ID against the serial heartbeat after a cold restart.
Verify keyboard editing, battery and brightness. Test pairing, reconnect,
resync and prompt clearing without recording the code.
With all owners attached, run simultaneous traffic. Exceed each capacity
and stop the burst. Record
stack samples and queue high-water marks. Confirm that rejection counts
increase, queues drain, new work completes and heartbeat uptime continues
without a reset.
