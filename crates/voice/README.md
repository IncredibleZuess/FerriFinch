# Voice notes and Robot36 on the Cardputer-Adv

[Issue 13](https://github.com/IncredibleZuess/FerriFinch/issues/13) is a hardware experiment. This crate records up to two seconds, then compresses and packetizes the clip. Both peers need FerriFinch. The firmware codec is **Pipit LPC10 half-rate**, incompatible with Codec2 and stock Meshtastic audio.

## Why Pipit

Five host round trips per codec used the same 8,000 signed mono samples. Each codec produced 8,000 samples with nonzero RMS and identical output across repeats. The sizes follow directly from frame geometry.

| Codec | One second | ESP32-S3 tradeoff |
| --- | ---: | --- |
| [C Codec2 700C](https://github.com/drowe67/codec2/blob/e39d3f90b64ab2273fc292034e23a773ad026355/src/codec2.c) | 100 frame bytes plus 7 file bytes | 25 frames of 28 bits, each stored in 4 bytes. Needs a C port, allocation and FFT support. Tested on host only. |
| [Rust codec2 0.3.1](https://docs.rs/codec2/0.3.1/codec2/enum.Codec2Mode.html) | 150 frame bytes | Lowest available mode is 1200. The micromath build cross-compiled with alloc for its vectors. The crate leaves 700C disabled. |
| [Pipit 0.2.1](https://docs.rs/pipit/0.2.1/pipit/lpc10/half/) | 207 frame bytes | 23 frames of 9 bytes. Builds with core alone. The vocoder shares the spectral envelope across two 22.5 ms frames, which can blur consonants. |

## Integrate the board

Start Embassy time and call `board::Voice::new(audio_pins, bus, gain, volume).await` once. Pass the shared I2C bus, `cardputer_adv::Decibels` and `Percent`. This owns I2S0 and DMA_CH0. Do not initialize another speaker.

Give one Embassy task the initialized device and a static PCM buffer. Keep radio deadlines separate from synchronous speech compression and decompression.

```rust
use finch_voice::{MAX_SAMPLES, board::{Control, Voice}};

static AUDIO: Control = Control::new();

#[embassy_executor::task]
async fn audio_task(mut voice: Voice, pcm: &'static mut [i16; MAX_SAMPLES]) {
    voice.run(&AUDIO, pcm).await
}
```

Submit each explicit UI action with `AUDIO.try_submit(command)`. Collect one result per accepted start with `AUDIO.try_event()` or `AUDIO.event().await`. The slot stays busy until collection. A rejected start returns `Err(command)` with the original note if present.

| `board::Command` | Successful `board::Event` |
| --- | --- |
| `Record { samples: 8000 }` | `Recorded(note)` for one second. Use 16,000 for two seconds. |
| `Play(note)` | `Played` after the speaker drains. Clone the note first to keep it. |
| `ListenSstv` | `Thumbnail(bitmap)` with a 576-byte `finch_image::Bitmap` ready for display or FF1. |
| `Stop` | Interrupts a queued or active operation with `Stopped`. No separate reply. A completed result stays available. |

The driver never sends packets. Require a separate user action for transmission or playback. The [Robot36 receiver](../sstv/README.md) consumes mono 44.1 kHz blocks directly. Start listening before the leader. A 45-second window allows about eight seconds before the frame. At expiry, `Error::Sstv` reports a missing leader or truncated frame. Voice streams time out after three seconds.

For direct use, call `voice.record_until(&mut pcm, &stop)`, `voice.play_until(&note, &mut pcm, &stop)` or `voice.listen_sstv(&stop)`. Use a fresh `board::StopSignal::new()` per operation. Call `stop.signal(())` to interrupt. The original `record` and `play` methods remain available. **Always await completion.** Dropping a microphone future can skip async ADC shutdown. Playback can leave up to 1,024 queued frames, about 23 ms, after Stop.

Both input modes discard one DMA buffer after enable. Even a partial enable triggers shutdown. Each microphone enable or disable has a 250 ms deadline. If both shutdown attempts fail, treat `Error::Shutdown` as a hardware fault. The ADC may still be on.

### Memory budget

Xtensa release type sizes from `-Zprint-type-sizes` are 124 bytes for `Voice`, 1,008 for `Control` and 3,200 for the `run` future. The future includes the 744-byte streaming decoder during reception. The command and event slots hold a 412-byte command and a 578-byte event. A note occupies 408 bytes. Budget another 32,000 bytes for reusable two-second PCM and 8,192 for DMA buffers. These figures exclude DMA descriptors, stack peaks, the enclosing task and executor overhead.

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

For host tests of the board adapter, use an ALSA speech sample and PySSTV. The tests substitute the codec registers, DMA callbacks and clock. They check speech playback, Stop, timeouts, failed shutdown and clean, noisy, truncated and damaged Robot36 audio.

```sh
mkdir -p target
ffmpeg -loglevel error -i /usr/share/sounds/alsa/Front_Center.wav -ar 44100 -ac 1 -f s16le -y target/speech.raw
uv run --no-project --with pysstv==0.5.10 --with pillow==13.0.0 cargo test --locked -- --include-ignored
```

Hardware acceptance remains open. Check repeated capture and playback after idle, gain, clipping, DMA gaps and stack high-water marks. On two boards log actual transmit time and retries per preset. Have a listener transcribe unfamiliar phrases and score correct words against local playback.
