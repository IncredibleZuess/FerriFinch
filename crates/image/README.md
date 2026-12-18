# finch-image

This allocation-free Rust crate sends and receives one 96×48 monochrome image at a time.
It has no radio, filesystem or display dependencies.

## Mesh integration

1. Use a trusted private channel and accept only local unicast `PRIVATE_APP` data.
   Validate the source before dispatch. Configure `Peer::new(node_id)` with the
   expected remote node. Zero and the broadcast ID are invalid.
2. Read a stored `Bitmap` of 576 bytes. Each row has 12 bytes, white is one,
   and bit zero is the leftmost pixel. Give each new image a fresh random u32 ID.
3. Construct `Sender::new(peer, id, &bitmap, interval_ms)` with a nonzero
   slot long enough for pacing and a receipt round trip. Call `poll(now_ms)`
   when the mesh can enqueue. Unicast each `Step::Send(packet)` to the peer
   with a fresh mesh packet ID. Schedule the next poll at `WaitUntil` or on a
   receipt. Use monotonic milliseconds throughout. The radio scheduler must
   enforce regional limits and rate-limit replies.
4. On the receiving board, keep one `Receiver::new(peer, ttl_ms)` alive.
   Pass data to `receive(from, now_ms, payload)`. Ignore `None`. On a changed
   update draw `image()` if present. Before pass zero the screen can keep
   its previous frame. Mark the frame final when `seen == COMPLETE`.
   Unicast any `reply` to the sender, including on duplicates.
5. On the sending board, route replies to `receipt(from, payload)`.
   Only `Step::Delivered` confirms reconstruction. `Step::Incomplete { confirmed }`
   gives the last confirmed pass mask. A lost receipt can hide a successful
   delivery. A mesh ACK alone cannot prove reconstruction.
6. Call `expire(now_ms)` on a timer to clear a stalled preview. Set the fixed
   receive deadline longer than 12 slots plus queue and propagation delays.
   Zero TTL disables reception. Fresh packets cannot extend the deadline.

## Wire and trust limits

`encode(&bitmap, id, pass)` produces the prototype's four 152-byte packets.
Each has ASCII `FF1`, pass 0 through 3, a little-endian u32 ID and 144 sample
bytes. The sender can also use this function alone with a legacy receiver.
Only native peers support the eight-byte application receipt, ASCII `FFA`,
a cumulative four-bit mask and the same little-endian ID. Pass three and
any packet for the current complete transfer trigger a receipt. On timeout
the sender retries unconfirmed passes, starting with pass three if missing.
It allows two retry rounds.

Any pass can open a transfer. Another ID must wait for completion or expiry.
The first copy of each pass wins. The receiver remembers eight retired IDs
in addition to the current one. IDs are random, so numeric order has no
meaning. Eviction, reboot or replacing the receiver loses replay history.
A shared channel key and a node number alone do not authenticate a sender.
Spoofing, ID reuse and forged receipts can corrupt an image or fake delivery.
Use authenticated transport for untrusted networks.

Compile-time limits are 656 bytes for a receiver including its bitmap and
48 bytes for a sender borrowing a bitmap. Budget separately for the source,
packets, stack, mesh queues and display buffers.

## Host evidence

Run these commands here with the prototype Python environment active.
Python is needed only for the ignored parity test.

```sh
cargo test -- --include-ignored --nocapture
cargo +esp build --release -Zbuild-std=core --target xtensa-esp32s3-none-elf
```

The delivery test sums modeled transmit time using the upstream
`RadioInterface::computeTimeOnAirMsec` formula before rounding. It assumes
SF11, 250 kHz, coding rate 4/5, 16 preamble symbols, explicit header, CRC,
a 16-byte mesh header and only port and payload protobuf fields.
It excludes routing, mesh ACKs, extra encryption overhead, contention and idle time.

| Scenario | FF1 packets | FFA replies | Extra airtime over four packets |
| --- | ---: | ---: | ---: |
| Baseline | 4 | 0 | 0 ms over 6168.576 ms |
| Clean delivery | 4 | 1 | 477.184 ms |
| Lost pass 0, 1 or 2 | 5 | 2 | 2496.512 ms |
| Lost pass 3 | 5 | 1 | 2019.328 ms |
| Lost first round | 8 | 2 | 7122.944 ms |

These are deterministic host calculations. Two-board transfer, display
legibility, actual airtime and device memory headroom still need hardware.
