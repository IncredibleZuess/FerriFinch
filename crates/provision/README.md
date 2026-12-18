# Provision the Cardputer-Adv

Add `finch-provision` as a path dependency. Keep one store and one session in the task that allocates packet IDs. Schedule blocking flash operations outside radio deadlines.

1. Hold the cap in reset. Call `let mut store = finch_provision::open_esp32s3(p.FLASH)?;` after HAL initialization. Then call `let mut session = finch_provision::Provision::boot(&mut store)?;`.
2. Read `session.settings()` and `session.share_position`. Blank or cleared settings give 70% brightness, no region, and no oscillator. GPS sharing starts off on every boot. Change it in RAM only after consent.
3. For changes, call `Settings::new(region, clock, brightness)`. Reject `None`. Pass the validated settings to `session.save(settings)?`. Skip writes when only GPS sharing changes.
4. Initialize the cap only when `session.settings().radio()` returns `Some((region, clock))`. Confirm the installed oscillator before selecting a clock. Keep TX authorization, airtime limits, and location policy in firmware. Recheck them for ACKs, retries, and relays.
5. Pass the mutable `PacketIds` from `session.ids()` to every channel's `Router::send` and `Router::receive`. On `finch_mesh::Error::IdsExhausted`, call `session.refill()?` and retry that operation. Retransmit existing frames unchanged.
6. On any storage error or missing IDs, stop TX and reset the cap. Drop the session and reload before retrying. A failed write can still reach flash.

Boot with both radio choices, first enable, and refill each reserve 256 IDs through `finch-store`. A restart skips the unused suffix. Never reuse the sender and key after loss or rollback of counter history. Use `store.clear()` after local confirmation to clear settings while retaining the counter.

## Stored settings

Schema 1 contains exactly three bytes. Unknown schemas and malformed settings stop boot before reservation.

| Byte | Values |
| --- | --- |
| Region | 0 unset, 1 EU_868, 2 US |
| Oscillator | 0 unset, 1 crystal, 2 TCXO 1.8 V, 3 TCXO 3.0 V |
| Brightness | 10 to 100 percent inclusive |

Both builds use the same `ffprefs` partition label and size. The hybrid alpha can auto-format native records on mount. Back up hybrid data and follow the [explicit fresh-start procedure](../storage/README.md#isolation-and-recovery). Never format on failure or erase shared NVS. M5Launcher owns updates and boot selection. This schema stores no keys, coordinates, or GPS consent.

## Verify

Run in this directory with the ESP environment loaded for the last two commands.

```sh
cargo fmt --check
cargo test --locked
cargo +esp clippy --locked --all-targets -- -D warnings
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
```

The memory flash tests simulate sequential word cuts. Verify brownouts, launcher return, other apps, pairing records, and actual radio behavior separately on disposable hardware.
