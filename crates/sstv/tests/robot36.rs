use finch_sstv::{Decoder, Error, Thumbnail};
use std::f64::consts::TAU;
use std::time::Instant;

fn white(x: usize, y: usize) -> bool {
    (x + 3 * y) % 7 < 3 || x == 63 || y == 47
}

// Synthesize continuous-phase PCM independently of the receiver's timing.
fn signal(rate: u32, noise: f64) -> Vec<i16> {
    let mut pcm = vec![0; 127];
    let mut phase = 0.72;
    let mut seed = 33_u32;
    let mut us = 0_u64;
    let mut tone = |hz: f64, duration: u64| {
        us += duration;
        while pcm.len() < 127 + (us * u64::from(rate) / 1_000_000) as usize {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let jitter = f64::from(seed as i32) / 2147483648.0;
            pcm.push(((f64::sin(phase) + noise * jitter) * 16000.0) as i16);
            phase = (phase + hz * TAU / f64::from(rate)) % TAU;
        }
    };
    tone(1900., 300000);
    tone(1200., 10000);
    tone(1900., 300000);
    tone(1200., 30000);
    for bit in 0..8 {
        tone(if 0x88 & (1 << bit) != 0 { 1100. } else { 1300. }, 30000);
    }
    tone(1200., 30000);
    for line in 0..240 {
        tone(1200., 9000);
        tone(1500., 3000);
        for x in 0..64 {
            tone(if white(x, line / 5) { 2300. } else { 1500. }, 1375);
        }
        tone(if line % 2 == 0 { 1500. } else { 2300. }, 4500);
        tone(1900., 1500);
        tone(1900., 44000);
    }
    pcm
}

fn decode(rate: u32, pcm: &[i16], block: usize) -> Result<Thumbnail, Error> {
    let mut rx = Decoder::new(rate)?;
    for samples in pcm.chunks(block) {
        rx.push(samples)?;
    }
    rx.finish().copied()
}

fn check_pixels(bitmap: &Thumbnail) {
    for y in 0..48 {
        for x in 0..96 {
            let on = bitmap[y * 12 + x / 8] & (1 << (x % 8)) != 0;
            assert_eq!(on, (16..80).contains(&x) && white(x - 16, y), "({x}, {y})");
        }
    }
}

#[test]
fn clean_and_noisy_tones() {
    for (rate, noise, block) in [
        (8000, 0., 1),
        (16000, 0.05, 137),
        (44100, 0.02, 512),
        (48000, 0., 4096),
    ] {
        let pcm = signal(rate, noise);
        let bitmap = decode(rate, &pcm, block).unwrap_or_else(|e| panic!("{rate}: {e:?}"));
        check_pixels(&bitmap);
    }
}

#[test]
fn no_partial_frame() {
    let pcm = signal(16000, 0.);
    for end in [8127, 14200, 25000, pcm.len() / 2, pcm.len() - 16] {
        assert_eq!(decode(16000, &pcm[..end], 256), Err(Error::Truncated));
    }
}

#[test]
fn malformed_header_or_scan() {
    let rate = 16000;
    let pcm = signal(rate, 0.);
    for (start, duration, hz, expected) in [
        (610, 30, 1300, Error::InvalidVis),
        (730, 30, 1300, Error::InvalidVis),
        (850, 30, 1300, Error::InvalidVis),
        (880, 30, 1100, Error::InvalidVis),
        (910 + 150 * 130, 9, 1900, Error::LostSync),
        (910 + 150 * 200 + 12, 88, 3000, Error::BadSignal),
    ] {
        let mut bad = pcm.clone();
        let offset = 127 + start * 16;
        for (i, sample) in bad[offset..offset + duration * 16].iter_mut().enumerate() {
            *sample = (16000. * (TAU * hz as f64 * i as f64 / 16000.).sin()) as i16;
        }
        let mut rx = Decoder::new(rate).unwrap();
        assert_eq!(rx.push(&bad), Err(expected), "{start} ms");
        assert_eq!(rx.finish(), Err(expected));
    }
}

#[test]
fn noise_and_silence() {
    let mut pcm = signal(16000, 0.);
    pcm[127 + 16000..].fill(0);
    assert_eq!(decode(16000, &pcm, 512), Err(Error::BadSignal));
    let mut seed = 17u32;
    for sample in &mut pcm {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *sample = (seed >> 16) as i16;
    }
    assert_eq!(decode(16000, &pcm, 512), Err(Error::NoLeader));
    assert_eq!(decode(4000, &pcm, 512), Err(Error::SampleRate));
}

#[test]
fn memory_budget() {
    assert!(size_of::<Decoder>() <= 1024);
}

#[test]
#[ignore = "host timing, run in release mode"]
fn cost() {
    let pcm = signal(16000, 0.05);
    println!(
        "{} samples, {} decoder bytes",
        pcm.len(),
        size_of::<Decoder>()
    );
    for _ in 0..7 {
        let start = Instant::now();
        let image = decode(16000, std::hint::black_box(&pcm), 256).unwrap();
        let elapsed = start.elapsed();
        check_pixels(&image);
        println!("{elapsed:?}");
    }
}

#[test]
fn tracks_clock_drift_and_stops_at_the_first_frame() {
    // A 250 ppm rate mismatch would shift the last scan by more than 9 ms
    // without per-line synchronization.
    let mut pcm = signal(16004, 0.);
    pcm.extend_from_slice(&[0; 160]);
    let mut decoder = Decoder::new(16000).unwrap();
    check_pixels(decoder.push(&pcm).unwrap().unwrap());
    check_pixels(decoder.push(&[0; 256]).unwrap().unwrap());
}

#[test]
fn corrupted_audio_after_lock() {
    let mut pcm = signal(16000, 0.);
    let end = pcm.len();
    pcm[end - 160..].fill(0);
    assert_eq!(decode(16000, &pcm, 1024), Err(Error::BadSignal));
    for pair in pcm[32000..].as_chunks_mut::<2>().0 {
        pair[0] = i16::MIN;
        pair[1] = i16::MAX;
    }
    assert_eq!(decode(16000, &pcm, 1024), Err(Error::BadSignal));
}
