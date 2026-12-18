# finch-mesh

This standalone, allocation-free crate targets the 16-byte Meshtastic 2.x channel header in
[firmware 2.8.4](https://github.com/meshtastic/firmware/tree/4a8598314d4abc541f21f5481d331ce0dbeedd4f/src/mesh)
and the [pinned protobufs](https://github.com/meshtastic/protobufs/tree/baf8ce972e8d13d7ff39aa0549e2b7c86b1b4f48/meshtastic).

## Radio and storage integration

1. Resolve the effective name and any inherited key before calling `Channel::new(name, psk)`. Supply 16 or 32 bytes, or a public key index from 1 through 255.
2. Load the last reserved ID for this sender. Call `PacketIds::reserved(last, count)` and **durably commit `high_water()` before using any IDs**. Start at zero only for a fresh sender and key. Share one allocation across all channels, including ACKs. If storage rolls back, the counter runs out, or another radio shares this sender ID, change the key or sender before transmitting.
3. Call `Channel::encode(header, message)` with a fresh `ids.take()?` for each new packet. Send `Frame::as_bytes()` as one LoRa payload. Preserve the frame for retries.
4. Call `Channel::decode(raw, &mut scratch)` with exactly the received bytes and a `[u8; MAX_DATA]` buffer. Copy borrowed text or private bytes into the inbox before reusing scratch. Keep scratch, keys and payloads out of logs.

The 255-byte limit leaves 239 bytes for protobuf Data. The encoder includes a zero bitfield and accepts up to 232 bytes of UTF-8 text on port 1 or 231 opaque bytes on PRIVATE_APP port 256. Position on port 3 requires both coordinates in degrees times 10^7 and supports optional altitude, time and precision bits. Routing on port 5 supports error_reason with a nonzero Data.request_id. Other metadata is not preserved by decode and re-encode.

AES-CTR provides **no authentication**. The XOR channel hash can collide. A wrong key or altered packet can yield valid data, including a forged ACK. Public presets offer no secrecy. PRIVATE_APP names a port. Any channel member can read it. Use broadcast text for stock interoperability. Stock PKI builds can reject channel-encrypted unicast text. This crate does not implement PKI direct messages, signatures, ACK proofs, AES-CCM channels, plaintext channels or compressed text.

## Reproduce host fixtures

Run `cargo test --locked`. The tests compare both directions against synthetic packets built with upstream protobufs, the firmware header and nonce layout, and OpenSSL. To regenerate and compare, use the pinned protobuf checkout and run the following in this directory.

```sh
python3 tests/vectors.py "$PROTOBUFS" | diff -u tests/vectors.hex -
```

## Bounded routing

Create one `Router::<HISTORY, PENDING>::new(local, channel, policy)` per channel. Supply monotonic milliseconds. Set `history_ms` to at least `retry_ms * (retries + 1)`. Choose a nonzero retry interval that covers the radio round trip. Enable relaying only on the intended node for a controlled test.

- `send(now, &mut ids, to, message, want_ack)` returns a frame for immediate transmission. Request ACKs only for unicast. A full pending queue returns `Error::QueueFull`.
- `receive(now, &mut ids, raw, &mut scratch)` returns optional inbox data, a frame to send and a receipt. An ACK indicates packet reception only. A receipt with a nonzero error reports a NAK. Only decoded supported traffic can relay. Each relay consumes one hop and preserves the ciphertext.
- Drain `poll(now)` until it returns `None`. Send each retry frame. A retry event without a frame reports timeout. Expired requests ignore late ACKs. Polling frees their slots.

History tracks sender and packet ID in FIFO order. Expiry or eviction allows delivery again. A requested unicast can trigger another relay or ACK after the retry interval without another inbox delivery. There is no broadcast retry, implicit ACK, route learning or persistent replay protection. The radio task owns transmit scheduling, airtime limits and physical delivery. Host simulations do not verify stock-radio exchange or airtime.
