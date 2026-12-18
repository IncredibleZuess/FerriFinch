//! Stateful mono sample-rate conversion across arbitrary I2S callback boundaries.
use crate::RATE;

pub const I2S_RATE: usize = 44_100;

// 49-tap Hamming-windowed sinc, 3250 Hz cutoff at 44100 Hz, normalized to Q15.
// Sum of absolute coefficients is 45227, so even full-scale input fits i32.
const LOW_PASS: [i32; 49] = [
    -35, -36, -31, -17, 12, 56, 110, 160, 183, 156, 62, -100, -312, -529, -686, -711, -536, -122,
    535, 1390, 2354, 3305, 4109, 4648, 4837, 4648, 4109, 3305, 2354, 1390, 535, -122, -536, -711,
    -686, -529, -312, -100, 62, 156, 183, 160, 110, 56, 12, -17, -31, -36, -35,
];

pub struct Capture<'a> {
    pcm: &'a mut [i16],
    written: usize,
    history: [i16; LOW_PASS.len()],
    pos: usize,
    phase: usize,
}

impl<'a> Capture<'a> {
    pub fn new(pcm: &'a mut [i16]) -> Self {
        Self {
            pcm,
            written: 0,
            history: [0; LOW_PASS.len()],
            pos: 0,
            phase: 0,
        }
    }

    /// Return true once the caller's 8 kHz buffer is full. Ignore any excess input.
    pub fn take(&mut self, input: &[i16]) -> bool {
        for &sample in input {
            if self.written == self.pcm.len() {
                break;
            }
            self.history[self.pos] = sample;
            self.pos = (self.pos + 1) % LOW_PASS.len();
            self.phase += RATE;
            if self.phase >= I2S_RATE {
                self.phase -= I2S_RATE;
                let (old, new) = self.history.split_at(self.pos);
                let sum: i32 = new
                    .iter()
                    .chain(old)
                    .zip(LOW_PASS)
                    .map(|(&x, k)| i32::from(x) * k)
                    .sum();
                self.pcm[self.written] = (sum >> 15).clamp(-32768, 32767) as i16;
                self.written += 1;
            }
        }
        self.written == self.pcm.len()
    }
}

pub struct Playback<'a> {
    pcm: &'a [i16],
    phase: usize,
}

impl<'a> Playback<'a> {
    pub fn new(pcm: &'a [i16]) -> Self {
        Self { pcm, phase: 0 }
    }

    /// Interpolate to I2S rate and return the number of trailing silence samples written.
    pub fn fill(&mut self, output: &mut [i16]) -> usize {
        for i in 0..output.len() {
            let Some((&a, rest)) = self.pcm.split_first() else {
                output[i..].fill(0);
                return output.len() - i;
            };
            let b = rest.first().copied().unwrap_or(a);
            let weight = self.phase as i32;
            output[i] = ((i32::from(a) * (I2S_RATE as i32 - weight) + i32::from(b) * weight)
                / I2S_RATE as i32) as i16;
            self.phase += RATE;
            if self.phase >= I2S_RATE {
                self.phase -= I2S_RATE;
                self.pcm = rest;
            }
        }
        0
    }
}
