# Robot36 to FF1

Feed signed, zero-centered mono PCM at 8,000 to 48,000 Hz. Keep one
`Decoder` across contiguous audio blocks. Start a new one after a frame,
an error, or a capture overrun. Call `finish` at EOF to detect truncation.

```rust
use finch_sstv::{Decoder, Error, Thumbnail};

fn receive<'a>(
    blocks: impl Iterator<Item = &'a [i16]>,
    sample_rate: u32,
    mut queue_ff1: impl FnMut(&Thumbnail),
) -> Result<(), Error> {
    let mut decoder = Decoder::new(sample_rate)?;
    for pcm in blocks {
        if let Some(bitmap) = decoder.push(pcm)? {
            queue_ff1(bitmap);
            return Ok(());
        }
    }
    decoder.finish().map(|_| ())
}
```

Pass the bitmap to the FF1 packetizer. Copy it if the queue outlives the
decoder. The 96×48 bitmap uses 12 bytes per row with white in set bits,
leftmost pixel first in bit zero. The receiver averages five scan lines
over 64 luminance bins and thresholds at 1,900 Hz. The 16 black columns on
each side preserve the aspect ratio used by `prototype/send.py`.

The receiver interpolates zero crossings, checks the leader sequence and
Robot36 VIS code 8 with parity, and locks to each scan's sync and porch.
It checks the chroma interval for signal loss but discards color. It allows
0.375 ms of timing uncertainty at the end of the last chroma interval.
A cut within that tolerance can pass. Use clean, DC-free audio. Strong
noise can cause extra crossings, and SSTV has no image checksum.

## Host checks

Run these commands from this directory. The optional Python comparison
uses the prototype's PySSTV encoder and Pillow thumbnail operation.

```sh
cargo test
cargo test --release --test robot36 cost -- --ignored --nocapture
cargo build --release --example pcm
uv run --no-project --with pysstv==0.5.10 --with pillow==13.0.0 python tests/reference.py
target/release/examples/pcm 16000 < recording.s16le > thumbnail.bin
```

## Firmware decision

Keep decoding on the device for hardware trials. The allocation-free
decoder occupies 744 bytes on Xtensa, including the 576-byte bitmap and
128-byte row. A 256-sample input block needs another 512 bytes. The decoder
never stores the full recording. Recheck the type layout with the ESP
toolchain.

```sh
cargo +esp rustc --release -Zbuild-std=core --target xtensa-esp32s3-none-elf -- -Zprint-type-sizes
```

The host timing test excludes synthesis, capture, and transmission. Before
enabling live reception, measure task stack headroom and check for missed
audio blocks while the radio is active. At 16 kHz each 256-sample block
arrives every 16 ms.
