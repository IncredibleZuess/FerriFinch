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
- Call `send_note(ms, &note)` only on an explicit send action. The app copies
  the [Pipit note](../voice/README.md) for the configured image peer. Both
  ends need FerriFinch. Recording alone never queues a transmission.
- Collect `take_note_result()` before the next send. `NoteResult::Delivered`
  means the peer confirmed all fragments. `Incomplete { confirmed }` gives
  the confirmed bit mask. Collect `take_received_note()` after reception and
  keep the note for an explicit Play action. The runtime never plays audio.
- Report `audio(state)` and `status(battery_percent, phone)`. Pass `app.ui()`
  to `finch_ui::board::present` after each batch.

## Aircraft overlay

Configure the [bridge](../aircraft/README.md) and pass its node number as
`image_peer` to `connect`. Use distinct local and peer IDs from 10 through
0xfffffffe. Leave the primary channel unchanged. The bridge is also the
trusted peer for FF1 and FV1 on the primary.

1. On entry to BLE pairing, call `app.cancel_aircraft()`. Discard pending
   keyboard events and give the pairing prompt priority. Suppress all local
   commands while pairing.
2. On the normal map, pass local keys to `app.aircraft_key(now_ms, key)`
   before any shortcut, logging, phone or text handler. If it returns true,
   consume the key and mark the display dirty. Route other keys as usual.
3. After the pairing check and before drawing the normal UI, call
   `app.draw_aircraft(frame, now_ms)?`. If it returns true, flush that frame
   without other overlays. Redraw on input, reception and once per second.
4. Keep feeding `gnss`, `receive` and `poll` while the overlay is hidden.
   Call `radio_off` on disconnect or RF revocation. Regenerate the firmware
   lockfile when first adding the runtime dependency on `finch-aircraft`.

Press **A** on the map. Enter 32 hexadecimal digits for a separate,
random 16-byte FinchAir key on the local keyboard. Backspace edits the
masked input. Enter confirms the key without sending. The runtime rejects
all-zero keys, the indexed public key prefix and a primary hash collision.
Never provision this key through BLE, settings or the firmware image.

Press **Enter** in the aircraft view to request one snapshot with fresh
[active RMC time](../geo/README.md#connect-the-cap). Up and Down change
the radius, initially 50 km. Escape closes the overlay and cancels unsent
work. A confirmed key lasts until Delete in the aircraft view or radio
disconnect. Both discard the session. Opening the view never changes
position sharing. **Never use these plots for navigation.**

The secondary uses a zero-hop router with no relay, retries or ACKs. It
shares the primary's reserved packet IDs and airtime limit. Only the
configured peer's unicast reply can populate the view. No secondary
payload reaches the phone. Channel encryption does not authenticate the
sender. Queued intent expires after 30 seconds or on UTC loss. A sent
request waits up to 30 seconds. No refresh triggers another request.

## Limits

The scheduler spaces start times by ten times the rounded-up LongFast airtime
of each actual frame. This includes ACKs, retries and optional relays. The board
must enforce any stricter airtime or access rules before polling for TX.
The last argument of `connect` enables controlled relaying. New primary packets
start with two hops. Responses take priority over retries, text, aircraft
requests, voice notes, images and position.

FV1 uses PRIVATE_APP without a mesh ACK. Each note reserves one increasing
ID from `PacketIds`. Each fragment, retry and receipt uses a fresh mesh ID.
The eight-byte receipt contains ASCII `FVA`, a cumulative bit mask and the
little-endian u32 note ID. Bit zero confirms fragment zero. The receiver
remembers the latest ID until disconnect. After collection it can still
answer retries until expiry. Channel members can forge data or receipts.

| Resource | Capacity and behavior |
| --- | --- |
| Text | Three queued messages of 200 bytes each. Busy keeps the keyboard draft. Acceptance means queued. |
| Router | Two pending unicasts with two retries at 30-second intervals. 32 duplicate records expire after 180 seconds. |
| ACK and relay | Two frames, 30-second expiry. A full queue drops the newest response. |
| FF1 | One sender, one receiver, one coalesced receipt. 30-second slots and a 10-minute receive deadline. |
| FV1 | One sender, one receiver, one coalesced receipt. Send each of up to two fragments once, then retry each unconfirmed fragment once. Allow 30 seconds per slot. Expire sends after 180 seconds and uncollected notes 180 seconds after the first fragment. |
| UI and GNSS | Eight messages, 16 recent nodes, one 128-byte NMEA buffer. Nodes expire after 15 minutes. |
| Storage and BLE | One pending save. Each receive returns up to one 233-byte phone message directly. |

## Verification

Run in this crate with the ESP environment loaded for the cross-build.

```sh
cargo test --locked
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
cargo +esp rustc --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf -- -Zprint-type-sizes --emit=asm
```

The Xtensa release layout reserves 8,912 bytes per app. This includes 2,824
for the UI, 600 for location, 24 for the overlay and 5,432 for the link.
The link includes 1,680 for routing, 1,264 for images, 880 for notes and
376 for aircraft. Keep the app and the separate 64,800-byte RGB565 framebuffer
in static storage. Check the assembly
`entry` instructions when budgeting stack. Individual frames here used
4,720 bytes for `connect`, 2,896 for `new`, 1,872 for `receive`, 2,496 for
`poll` and 416 for `aircraft_key`. Callers, callees and interrupts need additional
space. Measure stack peaks on the linked board firmware.
Host tests simulate packet loss and inspect rendered pixels.
Physical throughput, airtime, stock-node interoperability and simultaneous
peripheral load still need hardware.
