//! Read signed little-endian mono PCM on stdin. Write one FF1 bitmap on stdout.
use finch_sstv::Decoder;
use std::io::{self, Read, Write};

fn main() -> Result<(), String> {
    let rate = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("usage: pcm SAMPLE_RATE_HZ")?;
    let mut decoder = Decoder::new(rate).map_err(|e| format!("{e:?}"))?;
    let mut bytes = io::stdin().lock().bytes();
    let mut samples = [0i16; 256];
    loop {
        let mut n = 0;
        for sample in &mut samples {
            let Some(lo) = bytes.next() else { break };
            let hi = bytes.next().ok_or("incomplete PCM sample")?;
            *sample = i16::from_le_bytes([
                lo.map_err(|e| e.to_string())?,
                hi.map_err(|e| e.to_string())?,
            ]);
            n += 1;
        }
        if decoder
            .push(&samples[..n])
            .map_err(|e| format!("{e:?}"))?
            .is_some()
            || n < samples.len()
        {
            break;
        }
    }
    let bitmap = decoder.finish().map_err(|e| format!("{e:?}"))?;
    io::stdout().write_all(bitmap).map_err(|e| e.to_string())
}
