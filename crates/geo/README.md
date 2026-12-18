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

## Draw an offline frame

Rebuild `Map::new(&gnss, now_s, radius_m)` each frame. Choose a radius of
1 to 200,000 metres. Clear the frame when the observer has no fresh fix.
Mark `Map::CENTER` with a cross and draw a circle of `Map::RADIUS_PX`.
Label north at the top and show `map.radius_m()` and `map.observer()` locally.
For each stored node, draw `map.node(point, received_s)` at the returned
`(x, y)`. Skip `None`. Node positions expire 15 minutes after receipt.
The map uses a spherical Earth and needs no network or tiles.
