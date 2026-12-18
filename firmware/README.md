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

The pinned Cargo version hashes absolute paths for sibling dependencies.
To make the image independent of checkout location, the script writes a
build-only manifest under `target/source` and links the original sources,
lockfile, linker script and crates beneath it. Edit the tracked files only.
The [cross-checkout test](../tools/native-checks/README.md#compare-two-source-directories)
compares the application, installer and checksums.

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

The [cap board](../crates/cap/README.md) owns the app, SPI3 radio and
[provisioning](../crates/provision/README.md) on CPU0. GPIO12 holds the SD
card deselected. A UART1 task reads GPIO15 and queues eight GNSS sentences.
`Board::service` checks controls before dispatch and at 20 ms intervals
during radio waits. The callback drains GNSS, takes at most one key and
one phone command, checks audio results and awaits LCD DMA on redraw.
A queued transmission can wait for the current three-second receive window.

`Session::key` handles saves. With `Board::defer_saves`, flash commits run
outside the callback and active RF operations. Input stays queued until
completion. The firmware opens `Store` with `multicore_auto_park()` because
the default flash policy rejects writes while CPU1 runs. Flash operations
can interrupt audio and delay BLE. Verify this on hardware.

## Start offline

Every boot starts with the cap in reset and GNSS sharing off.
A saved region and oscillator can reserve a fresh batch of 256 packet IDs
at boot. They never authorize the radio. The firmware uses only the
[dedicated ffprefs partition](../crates/storage/README.md#isolation-and-recovery).
It never formats the partition or saves to shared NVS. Missing or incompatible
storage starts local loopback with saves and RF disabled. A failed save
leaves RF unavailable. Restart after investigating the storage error.
Keep hybrid firmware away from native data because it can auto-format this partition.
Loss of packet ID history risks nonce reuse with the same sender and key.

**Tab** cycles through Setup, Image, Map, Audio and Messages.
**Esc** exits a prompt or returns to Messages. It discards a draft in Compose.
Type a message and press **Enter**. **RF LOOP** echoes locally. **RF OFF**
keeps the draft. With RF enabled, keyboard messages broadcast on LongFast.
A queued message can still fail.

## Authorize the radio

**LongFast is public.** Anyone with the default key can read or forge
texts, locations, media and acknowledgements. The peer ID filters traffic
without authenticating its sender. Attach an antenna and check the
[hardware and regional settings](../crates/radio/README.md) before enabling RF.
The firmware uses two hops and disables relaying. It spaces transmissions
by ten times the calculated airtime. It cannot enforce all local access
rules or track airtime across reboots.

1. In Setup, select the region with **Left** or **Right**. Press **Enter**
   to save. Choose only a permitted region. **Up** and **Down** select
   the region, GPS sharing or brightness.
2. For images or voice, press **P**. Enter the other device's eight hex
   digits without the exclamation mark. Press **Enter** to select or
   **Delete** to clear. The overlay also shows your local ID. A peer
   change stops RF and discards pending transfers. The peer lasts one boot.
3. Press **C**. Confirm your cap's oscillator before choosing **1** for
   1.8 V TCXO, **3** for 3.0 V TCXO or **X** for a passive crystal.
   Wrong voltage can damage hardware. If uncertain, press **Esc**.
4. Read the warning and saved region. Only then press **Y** to authorize.
   RF can now send automatic acknowledgements and retries. Press **C**
   then **0** to disable and clear the saved clock. After a region change,
   peer change, radio fault or ID exhaustion, authorize again.
5. To broadcast full coordinates, enable GPS sharing after connecting and
   press **Enter**. Sharing requires a fresh local fix and runs at most once
   every five minutes. Disconnect clears consent. On Map, press **Enter**
   to refresh and **Up** or **Down** to zoom.

## Request an aircraft snapshot

The SX1262 cannot receive ADS-B directly. Configure the [readsb or dump1090
bridge](../crates/aircraft/README.md) on a separate receiver computer with
a compatible Meshtastic radio. Select its node ID as the media peer in
Setup before authorizing RF. The private secondary channel is named
`FinchAir`. Use a separate random 16-byte key. The normal LongFast channel
remains public.

On Map, press **A** and type the 32 hexadecimal digits locally.
**Enter** confirms the masked key. With fresh active RMC time, press
**Enter** again to request one snapshot. **Up** and **Down** adjust range.
**Esc** closes the view and cancels an unsent request. BLE pairing also
closes the view. **Delete** in the view or an RF disconnect clears the
confirmed key. No key is saved to flash. A query sends a timestamp and
keeps the observer coordinates local. GPS sharing is a separate setting.

The view expires stale data. It can miss nearby aircraft and channel
members can forge replies. **Never use it for navigation or collision avoidance.**

## Audio and images

- On Audio, press **R** to record one second of Pipit LPC10 half-rate
  speech. Initial microphone gain is 18 dB and speaker volume is 80%.
  Press **P** to play. Only **V** sends a local recording to the selected
  peer. A received note replaces the clip and waits for **P**. Longer
  notes can receive a transport receipt but cannot play on this build.
- Press **S** before a Robot36 leader. Capture runs for up to 45 seconds.
  After decoding, press **Esc** and then **Tab** twice to view the thumbnail.
  Press **Enter** on Image to send a complete 96 by 48 bitmap via FF1.
  Both media formats require a compatible FerriFinch peer.
- Press **Enter** to stop audio. **Esc** and **Tab** also stop it on exit.
  If the device warns that the microphone may remain on, power it off.

## Pair a phone

Enter the six digits on the display into the phone. Pairing hides the
draft, cancels setup prompts, requests audio stop and discards queued keys.
**BLE ON** indicates authenticated sync. The [phone API](../crates/phone/README.md)
reports the saved region and current TX permission. It omits channel keys.
Only accepted mesh texts and positions reach the linked phone.
Only primary-channel text without a response request can enter the mesh
from the phone. Phone GPS never enters the radio queue.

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

Run `cargo test --locked` in this directory with host Rust. Tests exercise
keyboard input and rendered frames, simulated flash and RF, reboot and
peer changes, FF1 targeting, explicit voice send and playback, queue
overload, pairing and live phone configuration.

The linked release uses these static buffers. The GNSS queue evicts the
oldest sentence on overflow. Other inboxes reject the newest item.

| Buffer | Slots | Static bytes |
| --- | ---: | ---: |
| Keyboard to main | 16 | 116 |
| GNSS sentences | 8 | 1,320 |
| BLE to phone | 4 | 1,108 |
| Phone commands | 4 | 1,076 |
| LCD frame | 1 | 66,156 |
| Audio control | 1 | 1,008 |
| One-second PCM | 1 | 16,002 |
| Audio DMA | 2 | 8,192 |
| Trouble packet pool | 16 | 8,212 |

| Task pool | Static bytes |
| --- | ---: |
| Main including board and app | 12,224 |
| BLE | 10,880 |
| Heartbeat | 88 |
| GNSS | 264 |
| Audio | 3,376 |
| Keyboard | 1,056 |

The alpha.3 ELF reserves 32,144 bytes for CPU0’s stack and 24,576 for CPU1.
The staged build reserves 32,176 bytes for CPU0 with the same frame sizes.
On CPU0, the main poll frame uses 4,640 bytes. It calls `init_board`
at 17,968 bytes, which calls `App::new` at 2,896 bytes. Their sum is
25,504 bytes. Keep board construction separate from BLE task initialization
at 10,880 bytes and `App::connect` at 6,352 bytes. These figures come
from Xtensa `entry` instructions. Other calls, executor overhead and
interrupts consume additional space. Only hardware can establish peak use.

Recheck the release ELF after source, compiler or dependency changes.
The second symbol column is hexadecimal. Subtract the CPU0 stack symbols
and use the configured CPU1 stack length. Aggregate BSS includes alias
reservations and the stack.

```sh
elf=target/xtensa-esp32s3-none-elf/release/finch-boot
grep -E 'finch_(boot|cap)::(runtime::[A-Z]+|audio::[A-Z]+|phone::LINK|FRAME|GNSS|.*POOL|.*HEAP|.*STACK)$|DEFAULT_POOL$|_stack_(start|end)_cpu0$|::start::BUFFER$' "$elf.symbols"
xtensa-esp-elf-size -A "$elf"
xtensa-esp-elf-objdump -dC "$elf" | grep -A1 -E 'finch_boot::.*(poll|write_in_place.*|init_board)>:$|finch_runtime::App>::(new|connect)>:$'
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

The display samples the battery on redraw and refreshes once a second
while idle. The heartbeat reports one inbox per tick.
`stats()` returns depth, high-water mark, rejection and
cancellation counts and the largest CPU0 stack sample in bytes.
Keyboard, BLE and phone command dispatch sample the stack. Zero means no sample. Samples include shared
executor frames and can miss peaks between calls.

## Pending board checks

Check the splash ID against the serial heartbeat after a cold restart.
Verify keyboard editing, battery and brightness. Check capture, repeated
playback, clipping, cancellation and Robot36 reception during BLE traffic.
Measure both cores' stack peaks, heap use and input latency. Test pairing, reconnect,
resync and prompt clearing without recording the code.
Verify radio exchange, GNSS freshness, flash recovery and launcher return.
Run simultaneous traffic. Exceed each capacity
and stop the burst. Record stack samples and queue high-water marks. Confirm that rejection counts
increase, queues drain, new work completes and heartbeat uptime continues
without a reset.
