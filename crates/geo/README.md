# finch-geo

Run `cargo test --locked` here. With the ESP toolchain environment loaded, run
`cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf`.
The target build produces a library. Board operation still needs hardware verification.

## Connect the cap

1. Start with `Gnss::default()` on every boot. On ESP32-S3, call
   `cap::receiver(p.UART1, p.GPIO15)?` for the cap's 115200 baud RX line.
2. Await `rx.read_async(&mut buf)` in a dedicated task. Pass the received slice
   to `gnss.ingest(&buf[..n], Instant::now().as_secs())` immediately.
   Use the same monotonic clock for every local age check.
3. Show quality and receipt age from `last_fix()`. Use `fresh_fix(now_s)` for
   local positioning. GP and GN GGA or RMC fixes expire after 10 seconds.
   Explicit loss of fix clears the position. Damaged sentences never refresh it.
4. Call `set_sharing(true)` only on explicit consent to share precise coordinates.
   At radio dispatch, send the bytes from `position_payload(now_s)` on
   `POSITION_APP` only for `Some`. Queue requests, never coordinates.
   Call `set_sharing(false)` on disable and cancel pending sends and retries.
   Sharing starts off. The library never sends on its own.
5. Decode incoming Meshtastic Position payloads with `Point::decode(bytes)`.
   Store the resulting point and local receipt time with the node.

Use `fresh_utc(now_s)` for Unix seconds. Only a checksum-valid active RMC
with a valid fix, time and date sets the clock. Years span 1980 through 2079.
The clock discards fractional seconds and advances by monotonic age for
up to 10 seconds. GGA and repeated timestamps cannot extend that deadline.
A checked loss of fix or an invalid RMC clock clears UTC. Position sharing
remains independent.

## Draw an offline frame

Rebuild `Map::new(&gnss, now_s, radius_m)` each frame. Choose a radius of
1 to 200,000 metres. Clear the frame when the observer has no fresh fix.
Mark `Map::CENTER` with a cross and draw a circle of `Map::RADIUS_PX`.
Label north at the top and show `map.radius_m()` and `map.observer()` locally.
For each stored node, draw `map.node(point, received_s)` at the returned
`(x, y)`. Skip `None`. Node positions expire 15 minutes after receipt.
The map uses a spherical Earth and needs no network or tiles.

## Request an aircraft snapshot

Use a local readsb or dump1090 receiver. The SX1262 cannot receive ADS-B.
These plots are incomplete and unsuitable for navigation.

On a user request, run the host bridge once with the receiver's current file.

```sh
cargo run --locked --quiet --example aircraft < aircraft.json > snapshot.bin
```

The bridge reads up to 1 MiB of JSON and selects up to 24 positions by
freshness before range filtering. It emits at most 224 bytes and never
opens a transport. Forward one successful response over the application's
requested snapshot transport. Do not broadcast or schedule updates.

Pass the frame to `aircraft::Snapshot::decode(&bytes)`. On each redraw,
show `snapshot.age_s(unix_s)` alongside the observer and scale. Draw each
pixel returned by `snapshot.plots(&map, unix_s)`. Use synchronized UTC
Unix seconds here. Hide aircraft until UTC is available. Future feeds,
out-of-range positions and targets older than 60 seconds disappear.
Target age includes feed age and the receiver's `seen_pos`.

The little-endian header contains ASCII `FA`, version 1, a one-byte count
and the feed's Unix timestamp as a u32. Each record contains latitude
and longitude as signed i32 values in ten-millionths of a degree, then
`seen_pos` rounded up to whole seconds as a u8. No observer position is sent.
