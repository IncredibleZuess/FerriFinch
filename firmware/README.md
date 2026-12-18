# Standalone Cardputer-Adv firmware

This independent Rust application targets the ESP32-S3 with Cap LoRa-1262.
It leaves the hybrid alpha in `../prototype` untouched.

## Build the application image

Use Linux with Rustup, GNU coreutils and uv. Install the pinned
Espressif toolchain once, then load its environment in each new shell.

```sh
cargo install espup --version 0.19.0 --locked
espup install --targets esp32s3 --toolchain-version 1.100.0.0 \
    --crosstool-toolchain-version 16.1.0_20260609
source ~/export-esp.sh
cd firmware
./scripts/build.sh
```

The script builds Rust `core` from the toolchain's sources, uses
`Cargo.lock`, trims compiler paths and sets the descriptor timestamp to the
Unix epoch. The 12-digit hexadecimal build ID covers the Rust sources,
manifest, lockfile, Cargo configuration, linker script and build script.

Look in `target/xtensa-esp32s3-none-elf/release/` for the ELF
`finch-boot`, its `.symbols` listing and `finch-boot.app.bin`. The script
prints the ELF header, section sizes, app descriptor, esptool image
inspection and SHA-256 digest. Inspect `target/finch-boot.map` for the
linker's input objects. Keep debug and map files local.

The binary contains only an application for an ESP-IDF-compatible bootloader
and partition table. It excludes both. Keep it separate from factory images
and M5Launcher packages. The script has no flash or serial operation.

## Board integration

The application uses Espressif's Xtensa Rust fork, GCC linker and ROM
symbols through `esp-rom-sys`. The Rust crates `esp-hal`, `esp-rtos` and
`esp-bootloader-esp-idf` provide peripheral access, Embassy scheduling
and the application descriptor. `esp-println` and `esp-backtrace` handle
logs and panics. esptool 5.1.0 converts the ELF. No Meshtastic checkout,
Arduino, PlatformIO or ESP-IDF SDK build is involved.

In `src/main.rs`, `esp_rtos::start` takes TIMG0 timer 0 and FROM_CPU_INTR0.
`cardputer_adv::board!(p).await` initializes the board. The LCD takes
`board.display` and uses SPI2. Other fields remain available, including
`board.keyboard`, `board.audio`, `board.bus` and `board.battery`.
Use the remaining fields of `p` for the Cap. Share SPI3 on GPIO40/39/14
between the SX1262 and microSD with separate chip selects on GPIO5 and
GPIO12. GNSS uses RX GPIO15 and TX GPIO13.

## Pending board checks

After a cold start, check the LCD for FerriFinch and the build ID.
Compare the ID with the build output and serial heartbeat. Check that
uptime advances once per second and starts over after a cold restart.
Host image inspection cannot establish these results.

## Startup link layout

`esp-hal` 1.2.2 puts the S3's `__pre_init` in IRAM. It shares a literal
pool with `__post_init`. With the pinned compiler, the default linker
script puts that pool in flash beyond the reach of the Xtensa `l32r`
instruction. `boot.x` places the pool and `__post_init` before
`.rwtext` in IRAM and reserves the same number of bytes in the DRAM
alias. Recheck the map when updating the HAL or toolchain.

## Runtime budgets

Run `cargo test --locked` from this directory with host Rust. The tests
interleave bursts on all five inboxes, fill and drain a queue, cancel
pending work, drop a woken receiver and check that a backlog yields.

The CPU0 Embassy executor shares a stack. Each owner awaits one
`finch_boot::runtime` inbox. Only the UI has a consumer in this slice.
The other inboxes hold non-owning `u32` notification IDs for future
drivers. Keep payloads in bounded storage owned by the driver.

| Inbox | Consumer | Slots | Static bytes including counters |
| --- | --- | ---: | ---: |
| RADIO | SX1262 owner | 8 | 84 |
| UI | LCD task in main | 4 | 56 |
| STORAGE | microSD owner | 4 | 68 |
| GNSS | position parser | 2 | 60 |
| BLE | phone transport | 8 | 84 |

These are initial limits for bursty radio and BLE traffic, smaller UI
and storage backlogs and two pending GNSS updates. Verify them under
load. The five queues use 352 bytes in total. The main and heartbeat
task pools use 816 and 96 bytes respectively. Check the release ELF
after changing an event type or async task. The second column below
gives each symbol's size in hexadecimal.

```sh
grep -E 'finch_boot::(runtime::[A-Z]+|.*POOL)$' \
    target/xtensa-esp32s3-none-elf/release/finch-boot.symbols
```

Each subsystem allocates zero heap bytes in this build. The target
builds only `core` and compiler builtins and has no global allocator.
The ROM symbol table includes allocator addresses even when unused.

Use `try_send(item)` from a producer. On overload it returns `Err(item)`
and increments the rejection count. `receive().await` yields before
each FIFO dequeue, even under sustained traffic. Keep handlers bounded
and await I/O. Dropping a pending receive leaves the item queued.
`cancel_pending()` returns the number discarded and leaves dispatched
work with the consumer.

The heartbeat toggles a green square once per second and reports one
inbox per tick. `stats()` returns depth, high-water mark, rejection and
cancellation counts and the largest CPU0 stack sample in bytes.
Dispatch samples the stack automatically. Call `sample_stack()` inside
deep handler paths too. Zero means no sample. Samples include shared
executor frames and can miss peaks between calls.

Hardware validation remains open. With all five owners attached, run
simultaneous traffic, exceed each capacity and stop the burst. Record
stack samples and queue high-water marks. Confirm that rejection counts
increase, queues drain, new work completes and heartbeat uptime continues
without a reset.
