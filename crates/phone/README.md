# Meshtastic phone service

`finch-phone` implements a subset of the Meshtastic phone API for issue #22.
The allocation-free `no_std` core exchanges protobuf messages with one phone.
The ESP32-S3 adapter runs the Trouble 0.7 GATT server over esp-radio.
Neither layer operates the Cap LoRa-1262.

## Integration

1. Initialize the ESP32-S3 allocator and start esp-rtos before BLE. See
   [examples/link.rs](examples/link.rs) for the initialization sequence.
   This is a link check with no display or packet delivery. Do not flash it.
2. Build `Session::new(Profile { ... })` with a local node, a borrowed peer
   snapshot, active channel names in index order and the actual radio settings.
   Exclude private positions and secrets. Sync reads this same snapshot on every
   request. Send live updates through the bridge.
3. Implement `ble::Bridge::passkey(&mut self, Option<u32>)`. Display six digits
   with leading zeros locally. Clear the prompt on `None`. Never log passkeys.
4. Implement `ble::Bridge::poll(&mut self, session: &mut Session<'_>)`. This
   synchronous callback runs after events and every 50 ms while connected.
   Call `session.set_radio(region, tx_enabled)` on changes, including during sync.
   Wait for `session.is_live()` before moving traffic between queues.
   Drain `session.pop_command() -> Option<Packet>` while the mesh queue has room.
   Use the local sender, assign missing IDs and enforce radio policy, destination,
   acknowledgements and position consent in the mesh task. A successful BLE write
   only means the command entered the queue. For received traffic, call
   `session.enqueue(&Incoming { from, rx_time, packet })`. Retain the message
   on `Error::Full` and retry on a later poll. Each FIFO holds four items.
5. Await `ble::run(p.BT, address, name, &mut session, &mut bridge)` once in an
   Embassy task. Use a unique static random address in little-endian order and
   a name of at most 22 bytes. Trouble uses static cells for the service.
   The task advertises again after disconnect. Controller failures return
   `RunError`. Size the heap and task memory with the integrated firmware.

## Supported API

| Operation | Behavior |
| --- | --- |
| Discovery | Advertises service `6ba1b218-15a8-461f-9fa8-5dcae273eafd` with the name in the scan response. |
| Authorization | LE Secure Connections with display-only passkey entry on the phone. The characteristics and notification subscription require authenticated encryption. Bonds live in RAM. After reboot the phone may need to forget the old bond. |
| ToRadio | One protobuf per write, up to 504 bytes. Supports contiguous prepared writes. A rejected execute closes the link to discard buffered data. |
| FromRadio | Read one protobuf at a time until empty. Read Blob continues the same frame. No serial framing. |
| FromNum | Read or subscribe to a little-endian 32-bit counter. Sync requests and queued incoming packets advance it. Notifications can coalesce. |
| Sync | `want_config_id` restarts the stream of MyNodeInfo, local NodeInfo, metadata, active channel names and roles, LoRa preset settings, peers and matching completion ID. 69420 skips peers. 69421 sends only nodes and completion. |
| Packets | UTF-8 text up to 233 bytes and positions with both signed coordinates in 1e-7 degrees, optional altitude and time. Preserves destination, ID, channel, hop limit and request flags. Ignores supplied sender, priority, bitfield and extra position metrics. |
| Lifecycle | Empty heartbeat and explicit disconnect. Link loss clears both queues. Each connection requires fresh authorization and sync. |
| Unsupported | Admin, config writes, keys, encrypted packets, other ports, replies, telemetry, module config, log service, file transfer, MQTT proxy, delivery status and heartbeat actions. Unsupported writes return ATT Request Not Supported. Invalid values, missing sync and full queues have separate errors. |

This subset omits channel PSKs and most config sections. Clients that require
them or specific firmware versions may fail setup. Stock app interoperability
and radio delivery remain unverified.

## Verification

Run in this directory with the ESP toolchain environment loaded for target checks.

```sh
cargo test --locked
cargo +esp clippy --locked --all-targets -- -D warnings
cargo +esp build --locked --release -Zbuild-std=core,alloc --target xtensa-esp32s3-none-elf
cargo +esp rustc --locked --release -Zbuild-std=core,alloc --target xtensa-esp32s3-none-elf \
  --example link -- -C link-arg=-Tlinkall.x -C link-arg=-Wl,-Map=target/link.map
```

The host tests inspect the generated GATT table and replay synthetic fixtures.
Regenerate with `python tests/fixtures.py` using `meshtastic==2.7.11`.
The same fixtures matched bindings generated from Meshtastic protobufs
`baf8ce972e8d13d7ff39aa0549e2b7c86b1b4f48`. The Trouble 0.7 macros need the
`central` feature for the secure GAP table constant. Only the peripheral runs.

The link map includes Espressif binary archives through
`esp-wifi-sys-esp32s3 0.3.0`, including `libbtdm_app.a`, `libbtbb.a` and
`libphy.a`. The example linker warns about an RWX LOAD segment.
No controller blobs or firmware images are checked in.

Hardware checks for #22 and #2 remain open. Verify discovery, denied access
before authentication, bad and correct passkeys, subscription, long reads and
writes, text and position exchange, disconnect during sync, bonded reconnect
and fresh sync on a Cardputer-Adv with the cap. Keep identifiers, keys,
coordinates and message bodies out of the evidence.
