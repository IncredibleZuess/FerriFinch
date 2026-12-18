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
