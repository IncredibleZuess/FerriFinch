//! Cardputer-Adv ES8311 and I2S adapter. Give one task exclusive ownership.
use crate::{
    MAX_SAMPLES, Note,
    audio::{Capture, I2S_RATE, Playback},
};
use cardputer_adv::{Audio, AudioPins, Codec, Decibels, I2cBus, Percent};
use core::{cell::Cell, convert::Infallible, future::poll_fn, pin::pin, task::Poll};
use embassy_time::{Duration, with_timeout};

const _: () = assert!(cardputer_adv::SAMPLE_RATE as usize == I2S_RATE);
// Each stream in cardputer-adv 0.5.0 buffers 4096 bytes of 16-bit stereo.
const DMA_FRAMES: usize = 1024;

#[derive(Debug)]
pub enum Error {
    Board(cardputer_adv::Error),
    Voice(crate::Error),
    Timeout,
}

pub struct Voice {
    audio: Audio,
    codec: Codec,
}

impl Voice {
    /// Call once, in place of a separate speaker or audio initializer.
    pub async fn new(
        pins: AudioPins,
        bus: &'static I2cBus,
        gain: Decibels,
        volume: Percent,
    ) -> Result<Self, Error> {
        let audio = cardputer_adv::audio(pins).map_err(Error::Board)?;
        let mut codec = cardputer_adv::codec(bus).await.map_err(Error::Board)?;
        codec.set_volume(volume).await.map_err(Error::Board)?;
        codec
            .set_microphone_gain(gain)
            .await
            .map_err(Error::Board)?;
        Ok(Self { audio, codec })
    }

    /// The buffer length sets the duration. Await to completion so the ADC is switched off.
    pub async fn record(&mut self, pcm: &mut [i16]) -> Result<Note, Error> {
        if !(1..=MAX_SAMPLES).contains(&pcm.len()) {
            return Err(Error::Voice(crate::Error::InvalidLength));
        }
        let mut capture = Capture::new(pcm);
        let mut discard = DMA_FRAMES;
        let done = Cell::new(false);
        let enabled = self.codec.set_microphone(true).await;
        let result = match enabled {
            Ok(()) => {
                run_until(
                    self.audio.run(
                        |out| out.fill(0),
                        |input| {
                            let skip = discard.min(input.len());
                            discard -= skip;
                            done.set(capture.take(&input[skip..]));
                        },
                    ),
                    &done,
                )
                .await
            }
            Err(error) => Err(Error::Board(error)),
        };
        self.codec
            .set_microphone(false)
            .await
            .map_err(Error::Board)?;
        result?;
        Note::encode(pcm).map_err(Error::Voice)
    }

    pub async fn play(&mut self, note: &Note, pcm: &mut [i16]) -> Result<(), Error> {
        let mut playback = Playback::new(note.decode(pcm).map_err(Error::Voice)?);
        let mut drain = DMA_FRAMES;
        let done = Cell::new(false);
        run_until(
            self.audio.run(
                |out| {
                    drain = drain.saturating_sub(playback.fill(out));
                    done.set(drain == 0);
                },
                |_| {},
            ),
            &done,
        )
        .await
    }
}

// Audio::run owns neither stream. Stop polling it after the callback finishes
// the clip, leaving the same DMA transfers available for the next operation.
async fn run_until(
    stream: impl Future<Output = Result<Infallible, cardputer_adv::Error>>,
    done: &Cell<bool>,
) -> Result<(), Error> {
    let mut stream = pin!(stream);
    let pump = poll_fn(|cx| match stream.as_mut().poll(cx) {
        Poll::Ready(Err(error)) => Poll::Ready(Err(Error::Board(error))),
        Poll::Ready(Ok(never)) => match never {},
        Poll::Pending if done.get() => Poll::Ready(Ok(())),
        Poll::Pending => Poll::Pending,
    });
    with_timeout(Duration::from_secs(3), pump)
        .await
        .map_err(|_| Error::Timeout)?
}
