//! Bounded, store-and-forward speech for FerriFinch.
#![no_std]
#![forbid(unsafe_code)]

use pipit::lpc10::half::{Decoder, Encoder, SUPERFRAME_BYTES, SUPERFRAME_SAMPLES};

pub mod audio;
#[cfg(any(target_arch = "xtensa", test))]
pub mod board;
mod packet;
pub use packet::{MAX_PACKET, ReceiveError, Receiver};

pub const RATE: usize = 8000;
pub const MAX_SAMPLES: usize = 2 * RATE;
const CAPACITY: usize = encoded_len(MAX_SAMPLES);

const fn encoded_len(samples: usize) -> usize {
    samples.div_ceil(SUPERFRAME_SAMPLES) * SUPERFRAME_BYTES
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLength,
    ShortBuffer,
    Codec(pipit::Error),
}

/// A complete Pipit LPC10 half-rate note. Only the last frame can have padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    samples: u16,
    data: [u8; CAPACITY],
}

impl Note {
    /// Encode one to 16,000 signed mono samples at 8 kHz.
    pub fn encode(pcm: &[i16]) -> Result<Self, Error> {
        if !(1..=MAX_SAMPLES).contains(&pcm.len()) {
            return Err(Error::InvalidLength);
        }
        let mut note = Self {
            samples: pcm.len() as u16,
            data: [0; CAPACITY],
        };
        let mut encoder = Encoder::new();
        let mut frame = [0; SUPERFRAME_SAMPLES];
        for (input, out) in pcm
            .chunks(SUPERFRAME_SAMPLES)
            .zip(note.data.as_chunks_mut::<SUPERFRAME_BYTES>().0)
        {
            frame[..input.len()].copy_from_slice(input);
            frame[input.len()..].fill(0);
            encoder
                .encode_superframe(&frame, out)
                .map_err(Error::Codec)?;
        }
        Ok(note)
    }

    pub fn samples(&self) -> usize {
        self.samples.into()
    }

    pub fn encoded(&self) -> &[u8] {
        &self.data[..encoded_len(self.samples())]
    }

    /// Return just the original duration, leaving the rest of the buffer untouched.
    pub fn decode<'a>(&self, pcm: &'a mut [i16]) -> Result<&'a [i16], Error> {
        let pcm = pcm.get_mut(..self.samples()).ok_or(Error::ShortBuffer)?;
        let mut decoder = Decoder::new();
        let mut frame = [0; SUPERFRAME_SAMPLES];
        for (input, out) in self
            .encoded()
            .as_chunks::<SUPERFRAME_BYTES>()
            .0
            .iter()
            .zip(pcm.chunks_mut(SUPERFRAME_SAMPLES))
        {
            decoder
                .decode_superframe(input, &mut frame)
                .map_err(Error::Codec)?;
            out.copy_from_slice(&frame[..out.len()]);
        }
        Ok(pcm)
    }
}
