//! Read 8 kHz signed mono s16le on stdin, write reassembled playback on stdout.
use finch_voice::{MAX_PACKET, MAX_SAMPLES, Note, Receiver};
use std::io::{Read, Write, stdin, stdout};

fn main() {
    let mut bytes = Vec::new();
    stdin()
        .take((2 * MAX_SAMPLES + 1) as u64)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(
        !bytes.is_empty() && bytes.len().is_multiple_of(2),
        "expected up to 2 s of s16le"
    );
    let mut pcm: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    let note = Note::encode(&pcm).unwrap();
    let mut receiver = Receiver::default();
    let mut buf = [0; MAX_PACKET];
    let mut airtime = [0.; 3];
    eprintln!(
        "{} PCM samples, {} encoded bytes",
        note.samples(),
        note.encoded().len()
    );
    for index in (0..note.packet_count()).rev() {
        let packet = note.packet(1, index, &mut buf).unwrap();
        // 16-byte mesh header and protobuf Data with just port 256 and payload.
        let len = packet.len() + 16 + 5 + usize::from(packet.len() >= 128);
        eprintln!(
            "packet {index}: {} application bytes, {len} radio bytes",
            packet.len()
        );
        // Explicit header, CRC, 16-symbol preamble, 250 kHz, coding rate 4/5.
        for (total, sf) in airtime.iter_mut().zip([7, 9, 11]) {
            let blocks = (8 * len + 44 - 4 * sf).div_ceil(4 * sf);
            *total += (28.25 + (5 * blocks) as f64) * (1 << sf) as f64 / 250.;
        }
        if let Some(received) = receiver.push(2, packet).unwrap() {
            assert_eq!(received, &note);
            let mut out = stdout().lock();
            for sample in received.decode(&mut pcm).unwrap() {
                out.write_all(&sample.to_le_bytes()).unwrap();
            }
        }
    }
    assert_eq!(receiver.pending(), Some((2, 1, 0)));
    eprintln!("estimated airtime ms (ShortFast, MediumFast, LongFast): {airtime:.2?}");
}
