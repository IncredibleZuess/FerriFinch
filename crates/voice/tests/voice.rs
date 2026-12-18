use finch_voice::{
    Error, MAX_PACKET, MAX_SAMPLES, Note, RATE, ReceiveError, Receiver,
    audio::{Capture, I2S_RATE, Playback},
};
use std::f64::consts::TAU;

fn tone(rate: usize, hz: f64) -> Vec<i16> {
    (0..rate)
        .map(|i| (10000. * (i as f64 * TAU * hz / rate as f64).sin()) as i16)
        .collect()
}

fn rms(samples: &[i16]) -> f64 {
    (samples.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn capture(input: &[i16], block: usize) -> Vec<i16> {
    let mut pcm = vec![0; RATE];
    let mut microphone = Capture::new(&mut pcm);
    let (last, rest) = input.split_last().unwrap();
    for chunk in rest.chunks(block) {
        assert!(!microphone.take(chunk));
    }
    assert!(microphone.take(&[*last, 123]));
    assert!(microphone.take(&[456]));
    pcm
}

#[test]
fn i2s_filters_aliases_and_keeps_time_across_callbacks() {
    let input = tone(I2S_RATE, 200.);
    let pcm = capture(&input, 127);
    assert_eq!(pcm, capture(&input, 256));
    assert!(rms(&pcm) > 6600.);
    assert!(rms(&capture(&tone(I2S_RATE, 7800.), 93)) < 100.);
    let mut output = vec![123; I2S_RATE + 31];
    let mut playback = Playback::new(&pcm);
    let tail: usize = output.chunks_mut(241).map(|out| playback.fill(out)).sum();
    assert_eq!(tail, 31);
    assert_eq!(&output[I2S_RATE..], &[0; 31]);
    // The 49-tap filter delays 24 frames. Capture emits its first sample at frame 5.
    let error: Vec<_> = input
        .iter()
        .zip(&output[19..I2S_RATE])
        .map(|(&a, &b)| a - b)
        .collect();
    assert!(rms(&error) < 300.);
}

#[test]
fn compressed_playback_preserves_voiced_and_quiet_intervals() {
    let mut pcm = capture(&tone(I2S_RATE, 200.), 173);
    pcm[4000..].fill(0);
    let note = Note::encode(&pcm).unwrap();
    assert_eq!(note.encoded().len(), 207);
    assert_eq!(note.packet_count(), 1);
    let mut out = [42; RATE + 1];
    let decoded = note.decode(&mut out).unwrap();
    assert_eq!(decoded.len(), RATE);
    let voiced = &decoded[800..3600];
    assert!(rms(voiced) > 1000.);
    assert!(rms(&decoded[5000..]) < 100.);
    // A 200 Hz vowel repeats every 40 samples at 8 kHz.
    let correlation: f64 = voiced
        .iter()
        .zip(&voiced[40..])
        .map(|(&a, &b)| f64::from(a) * f64::from(b))
        .sum();
    assert!(correlation > 0.6 * rms(voiced).powi(2) * voiced.len() as f64);
    assert_eq!(out[RATE], 42);
}

#[test]
fn lengths_are_bounded_and_padding_is_never_played() {
    assert_eq!(Note::encode(&[]), Err(Error::InvalidLength));
    assert_eq!(
        Note::encode(&[0; MAX_SAMPLES + 1]),
        Err(Error::InvalidLength)
    );
    for count in [1, 359, 360, 361, 8280, 8281, MAX_SAMPLES] {
        let note = Note::encode(&vec![0; count]).unwrap();
        let mut pcm = vec![1; count];
        assert_eq!(note.decode(&mut pcm[..count - 1]), Err(Error::ShortBuffer));
        assert_eq!(note.decode(&mut pcm).unwrap().len(), count);
        assert_eq!(note.packet_count(), count.div_ceil(8280));
        let mut receiver = Receiver::default();
        let mut buf = [0; MAX_PACKET];
        for i in 0..note.packet_count() {
            let bytes = note.packet(11, i, &mut buf).unwrap();
            assert_eq!(
                receiver.push(22, bytes).unwrap(),
                (i + 1 == note.packet_count()).then_some(&note)
            );
        }
        assert!(note.packet(11, usize::MAX, &mut buf).is_none());
    }
}

#[test]
fn either_packet_can_be_lost_retried_and_duplicated() {
    let note = Note::encode(&tone(MAX_SAMPLES, 400.)).unwrap();
    let other = Note::encode(&[0; MAX_SAMPLES]).unwrap();
    let mut buf = [0; MAX_PACKET];
    for lost in 0..2 {
        let mut receiver = Receiver::default();
        let first = note.packet(42, 1 - lost, &mut buf).unwrap().to_vec();
        assert_eq!(receiver.push(9, &first), Ok(None));
        assert_eq!(receiver.push(9, &first), Ok(None));
        assert_eq!(receiver.push(10, &first), Err(ReceiveError::Busy));
        assert_eq!(
            receiver.push(9, note.packet(43, lost, &mut buf).unwrap()),
            Err(ReceiveError::Busy)
        );
        assert_eq!(
            receiver.push(9, other.packet(42, 1 - lost, &mut buf).unwrap()),
            Err(ReceiveError::Conflict)
        );
        assert_eq!(receiver.pending(), Some((9, 42, 1 << lost)));
        assert!(receiver.take().is_none());
        let retry = note.packet(42, lost, &mut buf).unwrap();
        assert_eq!(receiver.push(9, retry), Ok(Some(&note)));
        assert_eq!(receiver.push(9, retry), Ok(None));
        assert_eq!(receiver.take().as_ref(), Some(&note));
        assert!(receiver.take().is_none());
        assert_eq!(receiver.push(10, retry), Ok(None));
    }
}

#[test]
fn damage_never_reserves_the_slot() {
    let note = Note::encode(&[1; RATE]).unwrap();
    let mut buf = [0; MAX_PACKET];
    let packet = note.packet(17, 0, &mut buf).unwrap();
    let mut receiver = Receiver::default();
    for n in 0..packet.len() {
        assert!(receiver.push(7, &packet[..n]).is_err());
        let mut bad = packet.to_vec();
        bad[n] ^= 4;
        assert!(receiver.push(7, &bad).is_err());
    }
    assert_eq!(receiver.pending(), None);
    assert_eq!(receiver.push(7, packet), Ok(Some(&note)));
}

#[test]
fn valid_checksums_do_not_bypass_geometry_checks() {
    // CRC-16 fixtures from binascii.crc_hqx(header + nine_zero_bytes, 0xffff).
    let mut packet = [0; 21];
    packet[..7].copy_from_slice(b"FV1\x11\0\0\0");
    let mut receiver = Receiver::default();
    for (count, index, crc) in [
        (0u16, 0, 0x265eu16),
        (16001, 0, 0x23b7),
        (360, 1, 0x391a),
        (360, 255, 0x3b5b),
        (361, 0, 0x552a),
        (360, 0, 0x565f),
    ] {
        packet[7..9].copy_from_slice(&count.to_le_bytes());
        packet[9] = index;
        packet[19..].copy_from_slice(&crc.to_le_bytes());
        if count == 360 && index == 0 {
            assert_eq!(receiver.push(7, &packet).unwrap().unwrap().samples(), 360);
            receiver.clear();
        } else {
            assert_eq!(receiver.push(7, &packet), Err(ReceiveError::Malformed));
        }
        assert!(receiver.pending().is_none());
    }
}
