# finch-runtime

One board task owns an `App`. Pass monotonic milliseconds to all timed calls.
Keep the display buffer, devices, UART reads, persistent storage and BLE transport
in the board code. The runtime uses fixed storage and no heap.

## Connect the board

Start with `App::default()` for local keyboard loopback. Use `App::new(restored)`
only for previously confirmed settings. A restart always clears sharing.
On each key, handle the returned command. Save the region and brightness.
Only the matching successful completion applies a proposal. Escape cancels
pending work. A failed or canceled save leaves sharing off.

```rust
use finch_runtime::{App, Command, Error};
use finch_ui::{Key, Settings};

fn key(app: &mut App, ms: u64, input: Key, save: impl FnOnce(Settings) -> bool,
       audio: impl FnOnce(Command)) -> Result<(), Error> {
    match app.key(ms, input)? {
        Some(Command::Persist(request)) => {
            let ok = save(request.settings);
            app.persisted(request, ok);
        }
        Some(command) => audio(command),
        None => {}
    }
    Ok(())
}
```

A region change drops the radio session. Stop the old radio, then initialize
the cap for `app.region()` after confirmation. Keep RF off for `None`.
Reserve a unique range for the sender and durably commit `ids.high_water()`
**before** passing it to the app. Never reuse a range after reset or disconnect.
The runtime cannot verify storage durability.

```rust
use finch_mesh::{Channel, PacketIds};
use finch_radio::Region;
use finch_runtime::{App, Error, Output};

fn ready(app: &mut App, initialized: Region, identity: u32, channel: Channel,
         reserved: PacketIds, trusted_peer: Option<u32>) -> Result<(), Error> {
    app.connect(initialized, identity, channel, reserved, trusted_peer, false)
}

fn tick(app: &mut App, ms: u64, send_now: impl FnOnce(&[u8]),
        report: impl FnOnce(Output)) -> Result<(), Error> {
    match app.poll(ms)? {
        Some(Output::Transmit(frame)) => send_now(frame.as_bytes()),
        Some(event) => report(event),
        None => {}
    }
    Ok(())
}
```

- Call `poll` regularly, including when offline. Dispatch a returned frame
  immediately, before any further input. Never queue it in the driver.
  On radio failure call `radio_off(true)`. Use `radio_off(false)` for deliberate
  shutdown. Reconnect with fresh IDs after `Error::Mesh(IdsExhausted)`.
- Feed `receive(ms, &buffer[..packet.len])` one complete RF frame. Forward
  `Reception::text` to the phone if connected. Report `receipt` and
  `dropped_response`. Use `phone_text(to, text)` for the other direction.
  Keyboard text broadcasts by default. Use `text_peer(Some(node))` for
  acknowledged unicast or `text_peer(None)` to restore broadcast.
- Pass UART chunks to `gnss(ms, bytes)`. Fresh fixes update the map locally.
  Opt-in broadcasts full coordinates at most every five minutes. The app
  checks permission and freshness when the radio slot opens.
- Pass a completed SSTV thumbnail or a stored FF1 bitmap to `image(&pixels)`.
  Press Enter on the image screen to snapshot it for the configured peer.
  FF1 consumes a reserved ID per transfer plus one per transmitted packet.
  The receiver replies with a cumulative mask. Only `ImageDelivered` indicates
  a complete receipt. Channel encryption does not authenticate peers or hide
  private-port payloads from channel members.
- Report `audio(state)` and `status(battery_percent, phone)`. Pass `app.ui()`
  to `finch_ui::board::present` after each batch.

## Limits

The scheduler spaces start times by ten times the rounded-up LongFast airtime
of each actual frame. This includes ACKs, retries and optional relays. The board
must enforce any stricter airtime or access rules before polling for TX.
The last argument of `connect` enables controlled relaying. New packets start
with two hops. Responses take priority over retries, text, images and position.

| Resource | Capacity and behavior |
| --- | --- |
| Text | Three queued messages of 200 bytes each. Busy keeps the keyboard draft. Acceptance means queued. |
| Router | Two pending unicasts with two retries at 30-second intervals. 32 duplicate records expire after 180 seconds. |
| ACK and relay | Two frames, 30-second expiry. A full queue drops the newest response. |
| FF1 | One sender, one receiver, one coalesced receipt. 30-second slots and a 10-minute receive deadline. |
| UI and GNSS | Eight messages, 16 recent nodes, one 128-byte NMEA buffer. Nodes expire after 15 minutes. |
| Storage and BLE | One pending save. Each receive returns up to one 233-byte phone message directly. |

## Verification

Run in this crate with the ESP environment loaded for the cross-build.

```sh
cargo test --locked
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
cargo +esp rustc --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf -- -Zprint-type-sizes --emit=asm
```

The Xtensa release layout reserves 7,600 bytes per app. This includes 2,824
for the UI, 576 for location and 4,168 for the link. The link includes 1,680
for routing and 1,272 for images. Keep the app and the separate 64,800-byte
RGB565 framebuffer in static storage. Check the assembly `entry` instructions
when budgeting stack. Individual frames here used 4,720 bytes for `connect`,
2,896 for `new`, 1,744 for `receive` and 1,584 for `poll`. Callers, callees
and interrupts need additional space. Measure stack peaks on the linked board
firmware. Host tests simulate packet loss and inspect rendered pixels.
Physical throughput, airtime, stock-node interoperability and simultaneous
peripheral load still need hardware.
