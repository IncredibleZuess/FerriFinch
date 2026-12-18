//! Cardputer-Adv ES8311 and I2S adapter. Give one task exclusive ownership.
mod driver;
use crate::{
    MAX_SAMPLES, Note,
    audio::{Capture, I2S_RATE, Playback},
};
#[cfg(target_arch = "xtensa")]
use cardputer_adv::{AudioPins, Decibels, I2cBus, Percent};
pub use driver::{Command, Control, Event};
#[cfg(all(test, not(target_arch = "xtensa")))]
#[path = "board_tests.rs"]
mod cardputer_adv;
use cardputer_adv::{Audio, Codec};
use core::{cell::Cell, convert::Infallible, future::poll_fn, pin::pin, task::Poll};
use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, with_timeout};
use finch_image::Bitmap;
use finch_sstv::Decoder;

#[cfg(target_arch = "xtensa")]
const _: () = assert!(cardputer_adv::SAMPLE_RATE as usize == I2S_RATE);
// Each stream in cardputer-adv 0.5.0 buffers 4096 bytes of 16-bit stereo.
const DMA_FRAMES: usize = 1024;

const CLIP_TIMEOUT: Duration = Duration::from_secs(3);
/// Robot36 takes 36.91 seconds including the leader and VIS.
pub const LISTEN_TIMEOUT: Duration = Duration::from_secs(45);
const CODEC_TIMEOUT: Duration = Duration::from_millis(250);

/// Signal once to stop the current operation. Await its result before reusing the device.
pub type StopSignal = Signal<CriticalSectionRawMutex, ()>;

#[derive(Debug)]
pub enum Error {
    Board(cardputer_adv::Error),
    Voice(crate::Error),
    Sstv(finch_sstv::Error),
    Timeout,
    Stopped,
    /// The ADC could still be on after two failed shutdown attempts.
    Shutdown,
}

pub struct Voice {
    audio: Audio,
    codec: Codec,
}

impl Voice {
    /// Call once, in place of a separate speaker or audio initializer.
    #[cfg(target_arch = "xtensa")]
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

    /// The buffer length sets the duration. Await to completion.
    pub async fn record(&mut self, pcm: &mut [i16]) -> Result<Note, Error> {
        self.record_until(pcm, &StopSignal::new()).await
    }

    pub async fn record_until(
        &mut self,
        pcm: &mut [i16],
        stop: &StopSignal,
    ) -> Result<Note, Error> {
        if !(1..=MAX_SAMPLES).contains(&pcm.len()) {
            return Err(Error::Voice(crate::Error::InvalidLength));
        }
        let mut capture = Capture::new(pcm);
        self.listen(CLIP_TIMEOUT, stop, |input| capture.take(input))
            .await?;
        Note::encode(pcm).map_err(Error::Voice)
    }

    /// Receive one Robot36 frame at native I2S rate. No partial image is returned.
    pub async fn listen_sstv(&mut self, stop: &StopSignal) -> Result<Bitmap, Error> {
        let mut decoder = Decoder::new(I2S_RATE as u32).map_err(Error::Sstv)?;
        let result = self
            .listen(LISTEN_TIMEOUT, stop, |input| {
                !matches!(decoder.push(input), Ok(None))
            })
            .await;
        match result {
            Ok(()) | Err(Error::Timeout) => decoder.finish().copied().map_err(Error::Sstv),
            Err(error) => Err(error),
        }
    }

    async fn listen(
        &mut self,
        timeout: Duration,
        stop: &StopSignal,
        mut take: impl FnMut(&[i16]) -> bool,
    ) -> Result<(), Error> {
        if stop.try_take().is_some() {
            return Err(Error::Stopped);
        }
        let mut discard = DMA_FRAMES;
        let done = Cell::new(false);
        // Even a failed enable may have written some of the ES8311 registers.
        let result = match self.microphone(true).await {
            Ok(()) => {
                run_until(
                    self.audio.run(
                        |out| out.fill(0),
                        |input| {
                            let skip = discard.min(input.len());
                            discard -= skip;
                            if !done.get() && skip < input.len() {
                                done.set(take(&input[skip..]));
                            }
                        },
                    ),
                    &done,
                    stop,
                    timeout,
                )
                .await
            }
            Err(error) => Err(error),
        };
        if self.microphone(false).await.is_err() && self.microphone(false).await.is_err() {
            return Err(Error::Shutdown);
        }
        result?;
        if stop.try_take().is_some() {
            return Err(Error::Stopped);
        }
        Ok(())
    }

    async fn microphone(&mut self, on: bool) -> Result<(), Error> {
        with_timeout(CODEC_TIMEOUT, self.codec.set_microphone(on))
            .await
            .map_err(|_| Error::Board(cardputer_adv::Error::Codec))?
            .map_err(Error::Board)
    }

    pub async fn play(&mut self, note: &Note, pcm: &mut [i16]) -> Result<(), Error> {
        self.play_until(note, pcm, &StopSignal::new()).await
    }

    pub async fn play_until(
        &mut self,
        note: &Note,
        pcm: &mut [i16],
        stop: &StopSignal,
    ) -> Result<(), Error> {
        if stop.try_take().is_some() {
            return Err(Error::Stopped);
        }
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
            stop,
            CLIP_TIMEOUT,
        )
        .await
    }
}

// Audio::run owns neither stream. Stop polling it after the callback finishes
// the clip, leaving the same DMA transfers available for the next operation.
async fn run_until(
    stream: impl Future<Output = Result<Infallible, cardputer_adv::Error>>,
    done: &Cell<bool>,
    stop: &StopSignal,
    timeout: Duration,
) -> Result<(), Error> {
    let mut stream = pin!(stream);
    let pump = poll_fn(|cx| match stream.as_mut().poll(cx) {
        Poll::Ready(Err(error)) => Poll::Ready(Err(Error::Board(error))),
        Poll::Ready(Ok(never)) => match never {},
        Poll::Pending if done.get() => Poll::Ready(Ok(())),
        Poll::Pending => Poll::Pending,
    });
    match select(stop.wait(), with_timeout(timeout, pump)).await {
        Either::First(()) => Err(Error::Stopped),
        Either::Second(result) => result.map_err(|_| Error::Timeout)?,
    }
}
