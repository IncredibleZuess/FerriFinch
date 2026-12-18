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

CPU0 runs the display, [App](../crates/runtime/README.md), battery, heartbeat
and BLE tasks. The display uses SPI2 and DMA channel 1. CPU1 runs keyboard
and [audio](../crates/voice/README.md) tasks on the same async I2C bus.
Speech coding runs synchronously on CPU1. Audio owns I2S0 and DMA channel 0.
The scheduler uses TIMG0 timer 0 and software interrupts 0 and 1.

The device derives the node number and static random BLE address from
separate parts of a SHA-256 digest of the eFuse MAC. These are stable,
public identifiers. Truncation can cause collisions. Serial diagnostics
omit identifiers, packet contents, panic details and passkeys.

## Try the local controls

- Type a message and press **Enter**. **RF LOOP** echoes it locally.
  **Esc** cancels a draft. **Tab** cycles through setup, image, map and audio.
- The [phone API](../crates/phone/README.md) reports TX disabled. Enter
  the six digits shown on the device into the phone. The pairing signal
  bypasses the keyboard queue, requests audio stop and hides the draft.
  **BLE ON** indicates authenticated config sync.
- Setup reserves **C** and **P** for the cap and peer controls. A save
  reports storage unavailable. Applying a region change stops loopback
  until reboot. The build has no cap, GNSS or persistent settings driver.
- On Audio, **R** records one second with Pipit LPC10 half-rate.
  **P** plays the last complete clip. **V** is reserved for sending.
  Initial settings are 18 dB microphone gain and 80% speaker volume.
- Press **S** just before the Robot36 leader. The decoder streams up to
  45 seconds of mono input. On success, press **Esc**, then **Tab** twice
  to view the thumbnail. No clip plays or transmits automatically.
- **Enter** stops an operation. **Esc** and **Tab** also stop it on exit.
  If microphone shutdown fails twice, the device disables audio and
  warns that the microphone may remain on. Power off the device.

## Attach the remaining owners

1. Restore confirmed settings with `App::new` in `init_app`. In `screen`,
   finish each save with `app.persisted(save, success)` before the next key.
   Keep the failure result until the write is durable.
2. Use `identity.node` before moving the identity to BLE. Update
   `Identity::profile` with the effective radio configuration. Call
   `app.connect` only after cap initialization and durable ID reservation.
3. Before polling, feed `app.gnss(now, bytes)` and `app.receive(now, raw)`.
   For a live phone, pass the same frame and accepted text to
   `phone::incoming(raw, text)` and queue the result with `BLE.try_send`.
   Handle receipts and dropped responses separately. The reverse path
   accepts only primary-channel text without response requests. The runtime
   assigns IDs, hops and ACK policy. Phone positions never enter the mesh.
4. Dispatch `Output::Transmit(frame)` immediately in the poll match.
   On failure, call `app.radio_off(true)`. Never queue the frame for later.
5. Replace the reserved key arms in `Panel::key`. Use `panel.note.as_ref()`
   for an explicit send. Keep incoming notes idle until playback is requested.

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
| UI | keyboard input to main | 16 | 116 |
| STORAGE | storage owner | 4 | 68 |
| GNSS | position parser | 2 | 60 |
| BLE | phone transport | 4 | 1108 |
| COMMANDS | App in main | 4 | 1076 |

RADIO, STORAGE and GNSS reserve notification IDs for future drivers.
The LCD frame uses 66,156 static bytes. The app cell uses 7,608 bytes.
The audio control uses 1,008 bytes and holds one command through result
collection. Stop bypasses that slot. The PCM cell uses 32,002 bytes for
up to two seconds of playback. The two DMA buffers use 8,192 bytes.
Trouble reserves 8,212 bytes for its default packet pool.

The linked release reserves 23,016 bytes for CPU0's stack and 24,576
for CPU1. The largest individual frames include BLE task initialization
at 10,880 bytes and `init_app` at 7,648. Keep these calls separate.
These are frame sizes from Xtensa `entry` instructions. Callers, nested
calls and interrupts consume additional space.

| Task pool | Static bytes |
| --- | ---: |
| Main | 1,088 |
| BLE | 10,880 |
| Heartbeat | 96 |
| Audio | 3,376 |
| Keyboard | 1,056 |

Check task pools and stacks again after integration. The second symbol
column is hexadecimal. Use the difference between CPU0 stack symbols
and the configured CPU1 stack length. The ELF includes alias reservations
and the stack in its aggregate BSS count.

```sh
elf=target/xtensa-esp32s3-none-elf/release/finch-boot
grep -E 'finch_boot::(runtime::[A-Z]+|audio::[A-Z]+|phone::LINK|FRAME|.*POOL|.*HEAP|.*STACK|.*APP)$|DEFAULT_POOL$|_stack_(start|end)_cpu0$|::start::BUFFER$' "$elf.symbols"
xtensa-esp-elf-size -A "$elf"
xtensa-esp-elf-objdump -dC "$elf" | grep -A1 -E 'finch_boot::.*(poll|write_in_place.*|init_app)>:$'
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

The display checks commands and audio results after each key or link
change and after 25 ms of idle time. It refreshes the battery on redraw
and at least once a second while idle. The heartbeat reports one inbox per tick.
`stats()` returns depth, high-water mark, rejection and
cancellation counts and the largest CPU0 stack sample in bytes.
Dispatch samples the stack automatically. Call `sample_stack()` inside
deep handler paths too. Zero means no sample. Samples include shared
executor frames and can miss peaks between calls.

## Pending board checks

Check the splash ID against the serial heartbeat after a cold restart.
Verify keyboard editing, battery and brightness. Check capture, repeated
playback, clipping, cancellation and Robot36 reception during BLE traffic.
Measure both cores' stack peaks, heap use and input latency. Test pairing, reconnect,
resync and prompt clearing without recording the code.
With all owners attached, run simultaneous traffic. Exceed each capacity
and stop the burst. Record stack samples and queue high-water marks. Confirm that rejection counts
increase, queues drain, new work completes and heartbeat uptime continues
without a reset.
