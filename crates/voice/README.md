# Short voice notes for the Cardputer-Adv

[Issue 13](https://github.com/IncredibleZuess/FerriFinch/issues/13) is a hardware experiment. This crate records up to two seconds, then compresses and packetizes the clip. Both peers need FerriFinch. The firmware codec is **Pipit LPC10 half-rate**, incompatible with Codec2 and stock Meshtastic audio.

## Why Pipit

Five host round trips per codec used the same 8,000 signed mono samples. Each codec produced 8,000 samples with nonzero RMS and identical output across repeats. The sizes follow directly from frame geometry.

| Codec | One second | ESP32-S3 tradeoff |
| --- | ---: | --- |
| [C Codec2 700C](https://github.com/drowe67/codec2/blob/e39d3f90b64ab2273fc292034e23a773ad026355/src/codec2.c) | 100 frame bytes plus 7 file bytes | 25 frames of 28 bits, each stored in 4 bytes. Needs a C port, allocation and FFT support. Tested on host only. |
| [Rust codec2 0.3.1](https://docs.rs/codec2/0.3.1/codec2/enum.Codec2Mode.html) | 150 frame bytes | Lowest available mode is 1200. The micromath build cross-compiled with alloc for its vectors. The crate leaves 700C disabled. |
| [Pipit 0.2.1](https://docs.rs/pipit/0.2.1/pipit/lpc10/half/) | 207 frame bytes | 23 frames of 9 bytes. Builds with core alone. The vocoder shares the spectral envelope across two 22.5 ms frames, which can blur consonants. |

## Integrate the board

1. Give one task the board's audio pins, shared I2C bus and a static PCM buffer. Start the Embassy time driver. Call `board::Voice::new(audio, bus, gain, volume).await` once with `cardputer_adv::Decibels` and `Percent`. This owns I2S0 and DMA_CH0. Do not initialize another speaker.
2. Call `voice.record(&mut pcm[..8000]).await` for one second or pass 16,000 samples for two. Await completion. Cancelling the future can skip microphone shutdown. The adapter discards a DMA buffer after microphone enable and times out the stream after three seconds.
3. Use `voice.play(&note, &mut pcm).await` for local or received notes. The adapter filters and downsamples 44.1 kHz input, interpolates 8 kHz playback and drains the speaker with silence. Compression and decompression run synchronously outside the DMA callbacks. Keep radio deadlines on a separate executor.
4. Budget 32,000 bytes for reusable two-second PCM and 8,192 for the board's DMA buffers, plus descriptor storage. Xtensa release layouts in bytes were 124 for Voice, 408 for Note, 424 for Receiver, 2,488 for the record future and 2,376 for play. Encoder and decoder sizes were 1,348 and 140. These exclude call stack peaks, executor overhead and other firmware tasks.

## Send and receive

Use one outbound Note and one inbound `Receiver::default()`. Keep the outbound slot busy until delivery or expiry. Call `note.packet(id, i, &mut buf)` with a fresh u32 ID per note, indices in `0..note.packet_count()` and a `[u8; MAX_PACKET]` buffer. Send only the returned slice on PRIVATE_APP (256).

FV1 carries ASCII `FV1`, little-endian u32 note ID, little-endian u16 original sample count, u8 index, up to 207 frame bytes and little-endian CRC-16/CCITT-FALSE over all preceding bytes. Only the last frame has zero padding. A note needs at most two packets. The CRC detects damage. Apply sender policy and replay protection in the mesh layer.

Pass the mesh source and payload to `receiver.push(sender, bytes)`. A different sender or ID returns Busy until the slot is released. Identical duplicates have no effect. Play the completed reference or move it with `take()`. For incomplete notes, `pending()` returns the source, ID and missing bit mask. Let the transport retry missing indices once with the same ID. Call `clear()` at the transport deadline. The crate sends no acknowledgements or retries itself.

## Estimate radio cost

Start with one second on ShortFast on a private, permitted test link. Try MediumFast if the link needs more range. Avoid LongFast for routine notes given its channel occupancy. The radio scheduler must enforce the configured region and airtime budget.

| Clip | Application bytes | ShortFast | MediumFast | LongFast |
| --- | --- | ---: | ---: | ---: |
| 1 s | 219 | 194 ms | 611 ms | 2,034 ms |
| 2 s | 219 + 210 | 380 ms | 1,201 ms | 4,026 ms |

The example uses the [reference airtime formula](https://github.com/meshtastic/firmware/blob/4a8598314d4abc541f21f5481d331ce0dbeedd4f/src/mesh/RadioInterface.cpp#L836-L854) with a 16-byte mesh header, minimal Data protobuf, 250 kHz, SF7/9/11, CR 4/5, explicit header, CRC and a 16-symbol preamble. Estimates exclude extra fields, acknowledgements, retries, relays and contention.

## Reproduce the checks

Run inside this directory. The example reads up to two seconds of 8 kHz mono s16le and writes decoded s16le after reassembly.

```sh
cargo test --locked
cargo run --release --locked --example roundtrip < target/input.raw > target/playback.raw
c2enc 700C target/input.raw target/reference.c2
c2dec 700C target/reference.c2 target/reference.raw
cargo +esp build --release --locked --target xtensa-esp32s3-none-elf -Zbuild-std=core
cargo +esp rustc --release --locked --target xtensa-esp32s3-none-elf -Zbuild-std=core -- -Zprint-type-sizes
```

Hardware acceptance remains open. Check repeated capture and playback after idle, gain, clipping, DMA gaps and stack high-water marks. On two boards log actual transmit time and retries per preset. Have a listener transcribe unfamiliar phrases and score correct words against local playback.
