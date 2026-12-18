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
   channel name `FinchAir` and 16-byte private PSK. Disable both MQTT
   directions on the channel. Use compatible AES-CTR mode. Use a
   distinct board identity without a stored PKI key on the radio. Automatic
   PKI, signatures or CCM can prevent delivery. Disable any independent
   location announcements on the stock radio.
3. After building the encoder above, set the serial device, allowed board
   node number in decimal or 0x hex, channel index 1 through 7 and feed
   path locally. Use distinct node numbers from 10 through 0xfffffffe.
   The following command opens the radio and enables replies.
   Stop it with Ctrl+C.

```sh
python bridge.py --device "$DEVICE" --peer "$CARDPUTER" --channel "$CHANNEL" \
  --feed "$FEED" --encoder "$PWD/target/debug/examples/aircraft"
```

The bridge checks the radio's channel settings at startup and before
sending. It assumes index zero is the primary and an unnamed primary uses
LongFast. It rejects public indexed keys, an empty key, primary key reuse
and a channel hash collision. Restart after any radio configuration change.
Requests and replies use zero hops.

The bridge reads the file only for an accepted request. It selects the
24 freshest positions before local range filtering. A nearer target may
be absent. The observer position stays on the board. Channel members can
read and forge packets, including node numbers. Node filters and request
IDs do not authenticate either end.

## Use the Cardputer overlay

Follow the [runtime integration instructions](../runtime/README.md#aircraft-overlay).
Set the board's media peer to the bridge radio's node number. Press **A**
on the map and enter the private key locally. Press **Enter** to confirm
the key. With fresh RMC time, press **Enter** again to request one feed.
The cross marks the observer. The left column shows signed latitude and
longitude in degrees. Yellow squares show aircraft. Without a fresh fix
the map clears. The view never changes position sharing.

For a standalone display, pass monotonic milliseconds and fresh Unix seconds
to `Aircraft::tick` every second, even when hidden. The read-only `draw`
checks freshness again before plotting. Use `None` for unavailable UTC.
Drop the adapter on disconnect. A router can generate ACKs before delivery,
so filter ACK requests before handing frames to the router.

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
