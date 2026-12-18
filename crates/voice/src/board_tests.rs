//! Host substitutes for the two Cardputer peripherals. Exercise the same async
//! adapter, timeouts and signals that run on the board.
extern crate std;
use super::{Command, Control, DMA_FRAMES, Error as Failure, Event, StopSignal, Voice};
use crate::{Note, RATE, audio::I2S_RATE};
use core::{convert::Infallible, future::pending, pin::pin};
use embassy_futures::{block_on, poll_once, yield_now};
use embassy_time::{Duration, MockDriver};
use std::{sync::Mutex, vec, vec::Vec};

// The mock clock is global.
static CLOCK: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub enum Error {
    Codec,
    Microphone,
}

#[derive(Default)]
pub struct Codec {
    on: bool,
    fail_enable: bool,
    fail_disable: usize,
}

impl Codec {
    pub async fn set_microphone(&mut self, on: bool) -> Result<(), Error> {
        if !on && self.fail_disable > 0 {
            self.fail_disable -= 1;
            return Err(Error::Codec);
        }
        self.on = on;
        if on && self.fail_enable {
            return Err(Error::Codec);
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Audio {
    input: Vec<i16>,
    output: Vec<i16>,
    fail: bool,
}

impl Audio {
    pub async fn run(
        &mut self,
        mut fill: impl FnMut(&mut [i16]),
        mut take: impl FnMut(&[i16]),
    ) -> Result<Infallible, Error> {
        if self.fail {
            return Err(Error::Microphone);
        }
        for input in self.input.chunks(173) {
            let mut out = [1; 173];
            fill(&mut out);
            self.output.extend_from_slice(&out);
            take(input);
            yield_now().await;
        }
        MockDriver::get().advance(Duration::from_secs(45));
        pending().await
    }
}

fn device(samples: &[i16]) -> Voice {
    let mut input = vec![i16::MAX; DMA_FRAMES];
    input.extend_from_slice(samples);
    Voice {
        audio: Audio {
            input,
            ..Audio::default()
        },
        codec: Codec::default(),
    }
}

#[test]
fn capture_then_play_on_the_same_stream() {
    let _clock = CLOCK.lock().unwrap();
    let samples: Vec<_> = (0..I2S_RATE)
        .map(|i| (12000. * (core::f64::consts::TAU * i as f64 / 210.).sin()) as i16)
        .collect();
    check_clip(&samples);
}

#[test]
#[ignore = "requires target/speech.raw, one second or more of 44.1 kHz mono s16le"]
fn speech_fixture() {
    let _clock = CLOCK.lock().unwrap();
    let raw = std::fs::read("target/speech.raw").unwrap();
    let samples: Vec<_> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    check_clip(&samples[..I2S_RATE]);
}

fn check_clip(samples: &[i16]) {
    let mut voice = device(samples);
    let mut pcm = [0; RATE];
    let note = block_on(voice.record(&mut pcm)).unwrap();
    assert_eq!(note.samples(), RATE);
    assert!(!voice.codec.on);
    assert!(voice.audio.output.iter().all(|&x| x == 0));
    voice.audio.output.clear();
    block_on(voice.play(&note, &mut pcm)).unwrap();
    assert!(
        voice.audio.output[..I2S_RATE]
            .iter()
            .any(|x| x.abs_diff(0) > 1000)
    );
    assert!(voice.audio.output[I2S_RATE..].iter().all(|&x| x == 0));
}

#[test]
fn stop_interrupts_input_and_output() {
    let _clock = CLOCK.lock().unwrap();
    let stop = StopSignal::new();
    let mut voice = device(&[]);
    let mut pcm = [0; RATE];
    let note = Note::encode(&pcm).unwrap();
    macro_rules! interrupt {
        ($operation:expr) => {{
            let mut task = pin!($operation);
            assert!(poll_once(&mut task).is_pending());
            stop.signal(());
            assert!(matches!(block_on(task), Err(Failure::Stopped)));
        }};
    }
    interrupt!(voice.record_until(&mut pcm, &stop));
    assert!(!voice.codec.on);
    interrupt!(voice.play_until(&note, &mut pcm, &stop));
    interrupt!(voice.listen_sstv(&stop));
    assert!(!voice.codec.on);
}

#[test]
fn partial_enable_stream_and_shutdown_failures() {
    let _clock = CLOCK.lock().unwrap();
    let stop = StopSignal::new();
    let mut voice = device(&[]);
    voice.codec.fail_enable = true;
    assert!(matches!(
        block_on(voice.listen_sstv(&stop)),
        Err(Failure::Board(Error::Codec))
    ));
    assert!(!voice.codec.on);
    voice.codec.fail_enable = false;
    voice.audio.fail = true;
    voice.codec.fail_disable = 1;
    assert!(matches!(
        block_on(voice.record(&mut [0; RATE])),
        Err(Failure::Board(Error::Microphone))
    ));
    assert!(!voice.codec.on);
    voice.codec.fail_disable = 2;
    assert!(matches!(
        block_on(voice.listen_sstv(&stop)),
        Err(Failure::Shutdown)
    ));
}

#[test]
fn timeout_turns_off_the_microphone() {
    let _clock = CLOCK.lock().unwrap();
    let mut voice = device(&[]);
    {
        let mut pcm = [0; RATE];
        let mut task = pin!(voice.record(&mut pcm));
        assert!(poll_once(&mut task).is_pending());
        MockDriver::get().advance(Duration::from_secs(3));
        assert!(matches!(block_on(task), Err(Failure::Timeout)));
    }
    assert!(!voice.codec.on);
}

#[test]
#[ignore = "requires Python, Pillow and PySSTV"]
fn pysstv_checkerboard() {
    use finch_sstv::Error::{BadSignal, Truncated};

    let audio = std::process::Command::new("python")
        .args([
            "-c",
            r#"
from array import array
from PIL import Image
from pysstv.color import Robot36
import random, sys
random.seed(14)
image = Image.new('RGB', (320, 240))
image.putdata([(255 if (x//40 + y//40) % 2 else 0,)*3
               for y in range(240) for x in range(320)])
sys.stdout.buffer.write(array('h', Robot36(image, 44100, 16).gen_samples()))
"#,
        ])
        .output()
        .unwrap();
    assert!(
        audio.status.success(),
        "{:?}",
        std::string::String::from_utf8_lossy(&audio.stderr)
    );
    let mut samples: Vec<_> = audio
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_ne_bytes)
        .collect();
    let _clock = CLOCK.lock().unwrap();
    let stop = StopSignal::new();
    let mut expected = [0; 576];
    for (y, row) in expected.chunks_mut(12).enumerate() {
        for x in 0..8 {
            if (x + y / 8) % 2 == 1 {
                row[x + 2] = 0xff;
            }
        }
    }
    for noise in [0, 300] {
        let mut seed = 14_u32;
        for sample in &mut samples {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *sample = sample.saturating_add(((seed as i32 >> 16) * noise / 32768) as i16);
        }
        let mut voice = device(&samples);
        let control = Control::new();
        control.try_submit(Command::ListenSstv).unwrap();
        let event = block_on(embassy_futures::select::select(
            control.event(),
            voice.run(&control, &mut []),
        ));
        let embassy_futures::select::Either::First(Ok(Event::Thumbnail(bitmap))) = event else {
            panic!("expected an FF1 thumbnail");
        };
        assert_eq!(bitmap, expected);
        assert!(!voice.codec.on);
    }

    let mut voice = device(&samples[..I2S_RATE * 2]);
    assert!(matches!(
        block_on(voice.listen_sstv(&stop)),
        Err(Failure::Sstv(Truncated))
    ));
    assert!(!voice.codec.on);
    voice.audio.input.extend_from_slice(&[0; 1024]);
    assert!(matches!(
        block_on(voice.listen_sstv(&stop)),
        Err(Failure::Sstv(BadSignal))
    ));
    assert!(!voice.codec.on);
}

#[test]
fn one_action_until_result_collected_and_stop_bypasses_busy_slot() {
    let _clock = CLOCK.lock().unwrap();
    let control = Control::new();
    let mut voice = device(&[0; I2S_RATE]);
    let mut pcm = [0; RATE];
    {
        let mut task = pin!(voice.run(&control, &mut pcm));
        assert!(poll_once(&mut task).is_pending());
        assert!(control.try_event().is_none());
        control.try_submit(Command::ListenSstv).unwrap();
        control.try_submit(Command::Stop).unwrap();
        assert!(poll_once(&mut task).is_pending());
        assert!(control.try_submit(Command::ListenSstv).is_err());
        assert!(matches!(control.try_event(), Some(Ok(Event::Stopped))));
    }
    assert!(!voice.codec.on);
    assert!(voice.audio.output.is_empty());
    {
        let mut task = pin!(voice.run(&control, &mut pcm));
        control.try_submit(Command::Stop).unwrap();
        control
            .try_submit(Command::Record { samples: RATE })
            .unwrap();
        assert!(poll_once(&mut task).is_pending());
        assert!(control.try_submit(Command::ListenSstv).is_err());
        let mut next = || {
            for _ in 0..300 {
                assert!(poll_once(&mut task).is_pending());
                if let core::task::Poll::Ready(event) = poll_once(control.event()) {
                    return event;
                }
            }
            panic!("no result");
        };
        let Event::Recorded(note) = next().unwrap() else {
            panic!()
        };
        control.try_submit(Command::Play(note)).unwrap();
        assert!(matches!(next(), Ok(Event::Played)));
        control
            .try_submit(Command::Record { samples: RATE + 1 })
            .unwrap();
        assert!(matches!(
            next(),
            Err(Failure::Voice(crate::Error::ShortBuffer))
        ));
        control.try_submit(Command::ListenSstv).unwrap();
        assert!(poll_once(&mut task).is_pending());
        control.try_submit(Command::Stop).unwrap();
        assert!(poll_once(&mut task).is_pending());
        assert!(matches!(control.try_event(), Some(Ok(Event::Stopped))));
    }
    assert!(!voice.codec.on);
}
