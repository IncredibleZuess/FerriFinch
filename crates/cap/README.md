# Cardputer-Adv and Cap LoRa-1262

Add `finch-cap` and `finch-provision` as path dependencies. Start esp-rtos with
Embassy time. Keep SPI3 and GPIO12 exclusive to the cap. See the
[radio wiring and clock choices](../radio/README.md) and
[flash requirements](../provision/README.md).

## Connect main

The [compiled example](examples/board.rs) shows the loop with caller-supplied
controls. The following excerpt uses the remaining pins after board setup.

```rust
use finch_cap::{Board, Cap, Event, Ingress, Pins, gnss_task, receiver};
use finch_provision::{Provision, open_esp32s3};

static GNSS: Ingress = Ingress::new();
let cap = Cap::new(Pins {
    spi: p.SPI3, sck: p.GPIO40, miso: p.GPIO39, mosi: p.GPIO14,
    nss: p.GPIO5, reset: p.GPIO3, busy: p.GPIO6, dio1: p.GPIO4,
    sd_cs: p.GPIO12,
})?;
let rx = receiver(p.UART1, p.GPIO15)?;
spawner.spawn(gnss_task(rx, &GNSS).unwrap());
let mut store = open_esp32s3(p.FLASH)?;
let mut board = Board::new(cap, Provision::boot(&mut store)?)?;

loop {
    let event = board.service(async |s| {
        if rf_revoked() {
            s.disconnect();
        }
        GNSS.drain(s.app());
        if let Some(key) = next_key() {
            handle_command(s.key(key));
        }
        draw_if_dirty(s.ui()).await;
    }).await;
    if let Ok(Event::Received(_, rx)) = event
        && let Some((from, text)) = rx.text
    {
        forward_to_phone(from, &text);
    }
}
```

- Keep the cap in reset on mount or boot failure. The example reports the
  failure and parks. For local loopback, use `Board::new(cap, None)` with the
  flash type specified. It refuses saves and RF grants.
- Call `board.defer_saves()` once to keep flash commits outside the callback
  and active radio windows. While `s.saving()`, leave keyboard input queued.
  Handle storage failures returned by `board.service`. A region change or
  withdrawal of consent during transmission cancels the operation.
- Use `s.key(key)` for all keyboard input. It completes settings requests with
  `App::persisted` and returns media commands. GPS consent stays in RAM.
  A change to consent alone skips flash. Use `s.app().phone_text(to, text)`
  for phone input.
- Between service calls, use `board.set_clock(Some(confirmed_clock))?` on
  explicit selection. Use `None` to clear the choice. Never infer a clock or
  region. Check `board.session().settings().radio()` before offering RF.
- Only on a fresh grant, call
  `board.connect(local, channel, image_peer, relay).await?`. Pass an owned
  channel each time. Use `None` for no trusted image peer. Check local
  airtime rules before enabling RF. Revoke with `s.disconnect()` during a
  tick or `board.disconnect()?` between calls.
- Run each service call to completion. The callback runs before dispatch
  and at 20 ms intervals during RF waits. Drain pending permission changes
  first. Use nonblocking input and bounded display work. A slow callback or
  synchronous flash write delays radio progress. Keep the app in the
  executor task and budget stack for the [runtime](../runtime/README.md).
- Each radio window allows 3 seconds for LongFast. Input during RX waits
  for the next dispatch. The adapter sends each frame immediately when
  `App::poll` returns it. Revocation aborts pending work. It cannot recall
  bytes already on air. GNSS keeps the newest eight complete sentences
  with the timestamp of their first byte.
- Report errors from both `key` and `service`. A receive timeout or corrupt
  packet returns `Event::Idle`. Check `board.session().connected()` after
  errors. A radio fault, changed region or clock, or exhausted ID range
  requires a fresh grant. Reconnect reserves new IDs and discards unsent work.
  Reopen storage after a storage fault. Never retry with an old range.

## Verify

Run in this directory with the ESP environment loaded for the ESP commands.

```sh
cargo fmt --check
cargo test --locked
cargo +esp clippy --locked --all-targets -- -D warnings
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
cargo +esp build --locked --release -Zbuild-std=core --target xtensa-esp32s3-none-elf --example board
```

Host tests use simulated NOR flash, radio operations, NMEA input and time.
The example builds as a library. Verify antenna and clock selection, packet
exchange, UI latency, GNSS reception, power loss and launcher return on hardware.
