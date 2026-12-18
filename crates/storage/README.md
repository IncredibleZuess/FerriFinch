# FerriFinch storage

`finch-store` is an allocation-free `no_std` store for Cardputer-Adv under M5Launcher 3.1.

## Firmware integration

Enable the `esp32s3` feature. Call `finch_store::open_esp32s3(peripherals.FLASH)` once after HAL initialization. Give one task exclusive ownership of the returned store. Use the default single-core flash policy. Keep these blocking operations outside radio deadlines. Budget stack for two snapshots, flash buffers and the caller. Check stack headroom on the board.

- Read `store.load()?.settings()` on a retained snapshot. The result is `Option<(u16, &[u8])>`. The application defines and validates the payload. Flash stores it in plaintext. Never log it.
- Use `store.save(schema, bytes)` for up to 1024 bytes and a nonzero schema. For a known older schema, decode and validate the old payload before calling `store.migrate(old, new, converted)`. Leave unknown schemas untouched.
- Use `store.reserve(count)?` before sending. Consume its inclusive `u32` range once, in order, starting at 1. Discard unused IDs after restart. Batch reservations to limit wear. Each update erases two sectors. Stop sending on failure or exhaustion.
- After an uncertain write, reload before deciding what to retry. An update may have committed even if the caller saw an error. Never derive usable IDs from `reserved_through()`.

## Isolation and recovery

The store reads the installed ESP partition table at `0x8000`. It requires a valid MD5, a factory or test launcher, OTA data, and disjoint sector-aligned ranges within flash. Exactly one unflagged data partition must have subtype `0x82`, label `ffprefs` and size `0x70000`. The SD package offset has no authority at runtime. M5Launcher owns updates and boot selection. Keep OTA commands disabled in the app.

Only a fully erased partition starts fresh. The first two 4 KiB sectors hold mirrored snapshots. All unused space must remain erased. Version 1 uses little-endian fields, a generation, a packet high-water mark, a payload schema and length, CRC32 and a final commit word. The store verifies each new copy before replacing the other. Either copy can recover an acknowledged reservation. CRC and MD5 detect accidental damage only.

A missing partition, hybrid LittleFS, foreign contents, or no recoverable copy stops writes. This includes a torn first write with no valid predecessor. Do not auto-format. For a fresh start, back up any needed hybrid settings first. Have the owner explicitly provision a clean, erased `ffprefs` through partition maintenance after verifying its identity. Reinstalling can reuse old data. After losing counter history, use fresh mesh keys or a fresh sender identity before transmitting. Never run the auto-formatting hybrid build against native data.

After local confirmation, `store.clear()?` replaces both native settings copies and preserves the packet counter. Retry an interrupted clear through success before reporting key removal. Clear in-memory keys and discard old snapshots separately. Shared NVS credentials, Bluetooth bonds and copies on phones or backups survive. Remove those through their owning services. Never erase shared NVS to repair this store.

## Verification

Run these commands here with the ESP toolchain environment loaded for the last command.

```sh
cargo fmt --check
cargo test --locked
cargo +esp clippy --locked --all-targets -- -D warnings
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf --features esp32s3
```

The host simulator cuts sequential writes and erases on word boundaries. Real brownouts can damage different bits. On a disposable board, compare other apps, pairing records and OTA selection before and after each failure case. Include interrupted updates, shared NVS faults, a cold restart, launcher return and booting another app. These checks require hardware.
