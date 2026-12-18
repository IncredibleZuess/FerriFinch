# FerriFinch Cardputer UI

Add `finch-ui` as a path dependency. The crate uses `no_std` and fixed storage.
The caller owns the 240 × 135 RGB565 display buffer.

## Connect the firmware

1. Construct `Ui::new(&["EU_868", "US"])` with the region names your driver supports.
   Use short, distinct ASCII names. Pass an empty list for local loopback.
   No region is selected at startup. GPS sharing defaults to off.
2. Feed restored settings through `ui.update(Event::Settings(effective))`.
   Report battery, radio and phone changes through `Event::Status`.
   Set `Radio::Loopback` only for a local echo transport.
3. Process every key from `board::keys(&mut keyboard).await?` in order.
   Pass each to `ui.update(Event::Key(key))`. Handle its action before the next event.
4. Call `board::present(&ui, frame, &mut display, &mut light).await?` after each batch.
   Use `cardputer_adv::frame_display` and a static `Frame` for DMA.
   Other RGB565 targets can call `ui.draw(&mut target)?` directly.

| Action | Firmware response |
| --- | --- |
| `Send(text)` | Copy the borrowed text into the transport. Return one `Event::SendResult { accepted }` per request. Failure retains the draft. Acceptance means queued. |
| `Apply(settings)` | Validate the region and sharing policy. Apply and persist changes. Return the effective settings even on failure. Enforce TX and location permission at the radio boundary. |
| `SendImage(pixels)` | Copy the complete 576-byte XBM before the next update. Supply previews through `Event::Image` with the number of distinct decoded passes. |
| `RefreshMap` | Supply `Event::Map` with the current fix and up to 16 nearby node offsets in metres. North is up. |
| `Record`, `Play`, `Stop` | Drive the codec and report its state with `Event::Audio`. |

Use `Event::Incoming { from, text }` for received messages. History retains eight messages.
The keyboard accepts printable ASCII. The display substitutes unsupported glyphs with
`?` and marks incoming text over 200 characters with an ellipsis.

## Exercise local loopback on the board

After Embassy and the board peripherals start, call
`board::loopback(&mut keyboard, &mut battery, frame, &mut display, &mut light).await?`.
Type a message. Move the cursor with Fn and comma or slash. Edit with Backspace
or Fn and Backspace. Cancel with Fn and the backtick key. Send with Enter.
The newest message should show **Loopback**. Fn and semicolon should reveal
the preceding **You** message. Tab opens setup. Use Fn with semicolon and
period to select a row. Change brightness with the horizontal arrows and apply
with Enter. The loopback routine keeps GPS sharing off and uses no RF.

## Verify without a device

Run these commands in this directory with the ESP environment loaded.
The screen tests write synthetic PPM files under `target/screens` when
`FINCH_SCREENS` is set.

```sh
cargo fmt --check
FINCH_SCREENS=1 cargo test --locked
cargo +esp build --locked --release --target xtensa-esp32s3-none-elf -Zbuild-std=core
```

The build produces a library. Hardware loopback requires the parent firmware.
