# finch-radio

This standalone `no_std` crate sends and receives raw LongFast packets. The caller owns mesh framing, encryption, airtime limits and authorization to transmit. There is no default region or automatic transmission.

## Connect the Cardputer-Adv

Start the Embassy time driver in the firmware before calling `init`. Pass the remaining peripherals after `cardputer_adv::board!(p)`. Keep SPI3 exclusive to the cap. GPIO12 holds microSD deselected, so skip `sd_card_pins!`. The cap uses direct GPIO and board power. The keyboard, codec and IMU keep their shared I²C bus.

```rust
use finch_radio::cardputer::{Cap, Pins};

let mut cap = Cap::new(Pins {
    spi: p.SPI3, sck: p.GPIO40, miso: p.GPIO39, mosi: p.GPIO14,
    nss: p.GPIO5, reset: p.GPIO3, busy: p.GPIO6, dio1: p.GPIO4,
    sd_cs: p.GPIO12,
})?;
cap.init(selected_region, board_clock).await?;
let mut buf = [0; 255];
let packet = cap.receive(&mut buf, 5000).await?;
let bytes = &buf[..packet.len];
```

The [M5Stack pin map](https://docs.m5stack.com/en/cap/Cap_LoRa-1262) matches the [Meshtastic variant](https://github.com/meshtastic/firmware/blob/4a8598314d4abc541f21f5481d331ce0dbeedd4f/variants/esp32s3/m5stack_cardputer_adv/variant.h). SPI runs in mode 0 at 4 MHz. SX1262 DIO1 signals completion or error. DIO2 controls the RF switch internally. GPIO6 reads BUSY.

Confirm the oscillator fitted to the board before selecting the DIO3 supply. Meshtastic specifies `Clock::Tcxo1V8` with optional crystal fallback. The [M5Stack mini schematic](https://m5stack-doc.oss-cn-shenzhen.aliyuncs.com/1208/NEW-1262-SCH_A1-Lora_2025_08_27_10_58_52.pdf) labels X1 at 3.0 V. Use `Clock::Tcxo3V0` only for a confirmed 3 V part. Use `Clock::Crystal` for a passive crystal. The driver never changes the voltage on its own.

## Radio behavior

- Select `Region::Eu868` for 869.525 MHz or `Region::Us` for 906.875 MHz. These are the standard LongFast slots. Leave the cap in reset if no supported region is selected.
- The [LongFast preset](https://github.com/meshtastic/firmware/blob/4a8598314d4abc541f21f5481d331ce0dbeedd4f/src/mesh/MeshRadio.h) uses SF11, 250 kHz bandwidth and coding rate 4/5. The driver uses 16 preamble symbols, explicit headers, normal IQ, CRC and sync word 0x2B.
- `cap.send(bytes, timeout_ms).await` accepts 1 to 255 bytes. Nominal PA output is +14 dBm. Check local limits and antenna gain before enabling sends.
- `receive` reports length, RSSI in half-dBm and SNR in quarter-dB units. Discard the buffer on error.
- Both operations accept 1 to 262143 ms. The host allows 50 ms extra for setup and cleanup. A chip timeout returns `Error::Timeout`. A host timeout returns `Error::Unresponsive`. Initialization has a 250 ms deadline.
- `cap.reset()?` holds NRESET low. Failed initialization, a dropped operation or an unresponsive chip also disables TX. If `cap.is_ready()` is false, call `init` again before use.

The driver uses async embedded-hal SPI and GPIO directly. [lora-phy 3.0.1](https://docs.rs/crate/lora-phy/3.0.1/source/src/sx126x/mod.rs) selects only 0x3444 or 0x1424. LongFast needs 0x24B4. That version also logs CRC errors but can return RxDone for the same packet. This driver rejects those packets.

## Verify

Run these checks in this directory with the ESP toolchain environment loaded.

```sh
cargo fmt --check
cargo test --locked
cargo +esp clippy --locked --all-targets -- -D warnings
cargo +esp build --release --locked --target xtensa-esp32s3-none-elf -Zbuild-std=core
```

Host tests simulate SPI, GPIO and IRQ faults. A cross-build verifies the adapter types. Hardware evidence for [#19](https://github.com/IncredibleZuess/FerriFinch/issues/19) still needs two boards with antennas on an allowed preset. Exchange a known payload in both directions. Record byte equality, measured airtime, RSSI and SNR without identifiers or personal data.
