#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

/// FF1 framebuffer, row-major, white = 1, leftmost pixel in bit zero.
pub type Thumbnail = [u8; 576];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    SampleRate,
    NoLeader,
    InvalidVis,
    LostSync,
    BadSignal,
    Truncated,
}

#[derive(Clone, Copy)]
enum Phase {
    Search,
    AwaitBreak,
    Break,
    Leader,
    Vis(usize),
    Sync,
    AwaitPorch,
    Porch,
    Luma(usize),
    Chroma,
    Complete,
    Failed(Error),
}

// Start, seven bits of VIS 8 (LSB first), even parity, stop.
const VIS: [u32; 10] = [1200, 1300, 1300, 1300, 1100, 1300, 1300, 1300, 1100, 1200];

// A sample advances the clock by 8000 units. One eighth of a millisecond
// therefore lasts exactly sample_rate units, even at 44100 Hz.
const SAMPLE: u32 = 8000;

#[derive(Default)]
struct Tone {
    duration: u32,
    half_cycles: u32,
    outliers: u32,
}

impl Tone {
    fn record(&mut self, period: u32, rate: u32) {
        self.duration += period;
        self.half_cycles += 1;
        // Half cycles outside roughly 900..2800 Hz indicate noise or dropouts.
        if !(rate * 10 / 7..=rate * 40 / 9).contains(&period) {
            self.outliers += 1;
        }
    }

    fn hz(&self, rate: u32, ticks: u32) -> Result<u32, Error> {
        if self.duration < ticks * rate * 2 / 3 || self.outliers * 8 > self.half_cycles {
            return Err(Error::BadSignal);
        }
        Ok(((self.half_cycles as u64 * 4000 * rate as u64) / self.duration as u64) as u32)
    }
}

/// A single Robot36 reception. Create a new decoder for the next transmission.
pub struct Decoder {
    rate: u32,
    phase: Phase,
    elapsed: u32,
    previous: i32,
    since_crossing: u32,
    tone: Tone,
    leader_blocks: u8,
    line: u8,
    row: [u16; 64],
    image: Thumbnail,
}

impl Decoder {
    /// Use the PCM capture rate in Hz.
    pub fn new(sample_rate: u32) -> Result<Self, Error> {
        if !(8000..=48000).contains(&sample_rate) {
            return Err(Error::SampleRate);
        }
        Ok(Self {
            rate: sample_rate,
            phase: Phase::Search,
            elapsed: 0,
            previous: 0,
            since_crossing: 0,
            tone: Tone::default(),
            leader_blocks: 0,
            line: 0,
            row: [0; 64],
            image: [0; 576],
        })
    }

    /// Feed contiguous, zero-centered mono samples. Stops at the first frame
    /// or error. Both outcomes persist until the decoder is dropped.
    pub fn push(&mut self, pcm: &[i16]) -> Result<Option<&Thumbnail>, Error> {
        for &sample in pcm {
            match self.phase {
                Phase::Complete | Phase::Failed(_) => break,
                _ => {}
            }
            if let Err(error) = self.sample(i32::from(sample)) {
                self.phase = Phase::Failed(error);
                return Err(error);
            }
        }
        match self.phase {
            Phase::Complete => Ok(Some(&self.image)),
            Phase::Failed(error) => Err(error),
            _ => Ok(None),
        }
    }

    /// End the capture. Never returns a partial image.
    pub fn finish(&self) -> Result<&Thumbnail, Error> {
        match self.phase {
            Phase::Complete => Ok(&self.image),
            Phase::Failed(error) => Err(error),
            Phase::Search | Phase::AwaitBreak => Err(Error::NoLeader),
            _ => Err(Error::Truncated),
        }
    }

    fn sample(&mut self, sample: i32) -> Result<(), Error> {
        let rate = self.rate;
        self.elapsed += SAMPLE;
        // Saturate through silence, including arbitrarily long preambles.
        self.since_crossing = (self.since_crossing + SAMPLE).min(16 * rate);
        if self.since_crossing > 8 * rate
            && !matches!(self.phase, Phase::Search | Phase::AwaitBreak)
        {
            return Err(Error::BadSignal);
        }
        let previous = core::mem::replace(&mut self.previous, sample);
        if (previous < 0) != (sample < 0) {
            let offset = SAMPLE * sample.unsigned_abs() / (sample - previous).unsigned_abs();
            let period = self.since_crossing - offset;
            self.since_crossing = offset;
            // Align to the crossing preceding the frequency change. Reacquire
            // the 1200 -> 1500 Hz edge on each line to track clock drift.
            match self.phase {
                Phase::AwaitBreak if period > rate * 8 / 3 => {
                    self.start(Phase::Break, period + offset);
                    return Ok(());
                }
                Phase::AwaitPorch if period < rate * 3 => {
                    self.start(Phase::Porch, period + offset);
                    return Ok(());
                }
                _ => self.tone.record(period, rate),
            }
        }
        self.advance()
    }

    fn advance(&mut self) -> Result<(), Error> {
        let rate = self.rate;
        let ticks = match self.phase {
            Phase::Search => 40,
            Phase::AwaitBreak => 400,
            Phase::Break => 80,
            Phase::Leader => 2400,
            Phase::Vis(_) => 240,
            Phase::Sync => 64,
            Phase::AwaitPorch => 16,
            Phase::Porch => 24,
            Phase::Luma(_) => 11,
            // Allow three ticks for sync edge uncertainty on an unpadded EOF.
            Phase::Chroma if self.line == 239 => 397,
            Phase::Chroma => 400,
            _ => unreachable!(),
        };
        if self.elapsed < ticks * rate {
            return Ok(());
        }
        let hz = self.tone.hz(rate, ticks);
        let next = match self.phase {
            Phase::Search => {
                if hz.is_ok_and(|f| f.abs_diff(1900) <= 70) {
                    self.leader_blocks += 1;
                } else {
                    self.leader_blocks = 0;
                }
                if self.leader_blocks == 56 {
                    Phase::AwaitBreak
                } else {
                    Phase::Search
                }
            }
            Phase::AwaitBreak => {
                self.leader_blocks = 0;
                Phase::Search
            }
            Phase::Break if hz?.abs_diff(1200) <= 60 => Phase::Leader,
            Phase::Leader if hz?.abs_diff(1900) <= 50 => Phase::Vis(0),
            Phase::Vis(i) if hz?.abs_diff(VIS[i]) <= 35 => {
                if i + 1 == VIS.len() {
                    Phase::Sync
                } else {
                    Phase::Vis(i + 1)
                }
            }
            Phase::Break | Phase::Leader | Phase::Vis(_) => return Err(Error::InvalidVis),
            Phase::Sync if hz?.abs_diff(1200) <= 60 => Phase::AwaitPorch,
            Phase::Porch if hz?.abs_diff(1500) <= 100 => Phase::Luma(0),
            Phase::Sync | Phase::AwaitPorch | Phase::Porch => return Err(Error::LostSync),
            Phase::Luma(x) => {
                let y = hz?;
                if !(1300..=2500).contains(&y) {
                    return Err(Error::BadSignal);
                }
                self.row[x] += y as u16;
                if x == 63 {
                    Phase::Chroma
                } else {
                    Phase::Luma(x + 1)
                }
            }
            Phase::Chroma => {
                if !(1400..=2400).contains(&hz?) {
                    return Err(Error::BadSignal);
                }
                self.end_line()
            }
            _ => unreachable!(),
        };
        self.start(next, self.elapsed - ticks * rate);
        Ok(())
    }

    fn end_line(&mut self) -> Phase {
        self.line += 1;
        if self.line.is_multiple_of(5) {
            let start = (self.line as usize / 5 - 1) * 12 + 2;
            for (x, sum) in self.row.iter_mut().enumerate() {
                if *sum >= 5 * 1900 {
                    self.image[start + x / 8] |= 1 << (x % 8);
                }
                *sum = 0;
            }
        }
        if self.line == 240 {
            Phase::Complete
        } else {
            Phase::Sync
        }
    }

    fn start(&mut self, phase: Phase, elapsed: u32) {
        self.phase = phase;
        self.elapsed = elapsed;
        self.tone = Tone::default();
    }
}
