# finch-aircraft

Request one local readsb or dump1090 snapshot from a separate computer.
The Cardputer-Adv's Cap LoRa-1262 carries mesh packets. Its SX1262 cannot
receive 1090 MHz ADS-B. Coverage, delivery and timestamps can be incomplete.
**Never use this display for navigation or collision avoidance.**

## Check offline

Run here with Python 3.12 and `meshtastic==2.7.11` installed. Build the
[existing encoder](../geo/examples/aircraft.rs) before the Python tests.

```sh
cargo test --locked
cargo build --locked --manifest-path ../geo/Cargo.toml --target-dir "$PWD/target" --example aircraft
python -B -m unittest -v
```

The tests use synthetic positions, a memory display and a mocked radio link.
With the ESP environment loaded, cross-build the library separately.

```sh
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
```

A library build leaves physical display, stock radio interoperability and
airtime checks for hardware testing.

## Run the bridge on the receiver computer

1. Sync both UTC clocks. Provide a local regular `aircraft.json` file
   with Unix `now` and an `aircraft` array containing `lat`, `lon` and
   `seen_pos`. The encoder reads at most 1 MiB plus one overflow byte.
2. Configure a trusted private secondary channel on the serial stock
   Meshtastic radio. Match the board's region, modem, frequency, resolved
   channel name and PSK. Use compatible AES-CTR mode with MQTT off. Use a
   distinct board identity without a stored PKI key on the radio. Automatic
   PKI, signatures or CCM can prevent delivery. Disable any independent
   location announcements on the stock radio.
3. After building the encoder above, set the serial device, allowed board
   node number in decimal or 0x hex, channel index 1 through 7 and feed
   path locally. The following command opens the radio and enables replies.
   Stop it with Ctrl+C.

```sh
python bridge.py --device "$DEVICE" --peer "$CARDPUTER" --channel "$CHANNEL" \
  --feed "$FEED" --encoder "$PWD/target/debug/examples/aircraft"
```

The bridge reads the file only for an accepted request. It selects the
24 freshest positions before local range filtering. A nearer target may
be absent. The observer position stays on the board. Channel members can
read and forge packets, including node numbers. Node filters and request
IDs do not authenticate either end.

## Wire the standalone adapter into the board

The runtime and firmware do not enable this crate yet. Use the existing
[link scheduler](../runtime/src/link.rs), router, durable packet ID pool
and [GNSS state](../runtime/src/location.rs).

1. Start with `None`. On opt-in, use `Aircraft::new(bridge_node)`. Drop
   the adapter and any queued intent on disable, disconnect or channel change.
2. Pass `Time { ms, unix_s }` with monotonic milliseconds since boot and
   synchronized UTC Unix seconds as `Option<u32>`. Supply `None` without
   trusted UTC. The geo fix receipt time uses monotonic seconds.
3. On a fresh Enter keypress in the aircraft view, queue one intent.
   At the next permitted TX slot consume it once with
   `aircraft.request(now, &mut self.router, &mut self.ids)?`. Dispatch
   `Some(frame)` immediately as `Output::Transmit(frame)` through the normal
   airtime limits. Missing UTC or a pending request returns `None`.
   Never call this from a periodic refresh or retry.
4. Before dispatching other private data, pass the router's inbox packet to
   `aircraft.receive(now, &packet)`. A true result consumes the reply.
   Call `aircraft.tick(now)` each second while hidden.
5. Redraw each second and on input or receipt with
   `aircraft.draw(frame, now, &gnss, radius_m)`, then `display.flush(frame).await?`.
   Use the 240 by 135 RGB565 frame and a radius of 1 to 200,000 metres.
   The cross marks the observer. The left column shows signed latitude
   and longitude in degrees. Yellow squares show aircraft. Without a fresh
   fix the map clears. The view never changes position sharing.

## Wire format and expiry

Use unicast PRIVATE_APP port 256 without ACK, response flags or retries.
All integers below are little-endian u32 values.

| Payload | Fields | Bytes |
| --- | --- | --- |
| Request | ASCII `AQ1`, dispatch Unix seconds | 7 |
| Reply | ASCII `AR1`, request mesh header ID, [FA v1 snapshot](../geo/README.md#request-an-aircraft-snapshot) | 15 to 231 |

The largest reply uses 224 snapshot bytes, 7 prefix bytes, 8 protobuf
bytes including the stock bitfield and a 16-byte mesh header. It fits
one 255-byte frame without fragmentation.

The bridge accepts increasing IDs per process from one peer on one channel.
It rejects future requests and requests aged 30 seconds or more.
Encoder failure or a two-second subprocess timeout produces no reply.
The board waits less than 30 monotonic seconds for one matching reply.
Both ends reject MQTT traffic. A new request clears the old snapshot.
The board rejects future feeds and expires feeds older than 60 seconds.
Target age includes transit and rounded-up `seen_pos`. The view recomputes
range and age every draw. Loss of UTC clears a received snapshot.
