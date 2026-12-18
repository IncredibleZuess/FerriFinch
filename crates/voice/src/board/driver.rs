//! One user action in flight, including its unread result.
use super::{Error, StopSignal, Voice};
use crate::Note;
use core::cell::Cell;
use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};
use finch_image::Bitmap;

#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "own the note in static memory without a heap"
)]
pub enum Command {
    Record { samples: usize },
    Play(Note),
    ListenSstv,
    Stop,
}

#[derive(Debug)]
pub enum Event {
    Recorded(Note),
    Played,
    Thumbnail(Bitmap),
    Stopped,
}

/// Static mailbox for one UI consumer and one [Voice::run] task.
pub struct Control {
    busy: Mutex<CriticalSectionRawMutex, Cell<bool>>,
    command: Signal<CriticalSectionRawMutex, Command>,
    stop: StopSignal,
    result: Signal<CriticalSectionRawMutex, Result<Event, Error>>,
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}

impl Control {
    pub const fn new() -> Self {
        Self {
            busy: Mutex::new(Cell::new(false)),
            command: Signal::new(),
            stop: Signal::new(),
            result: Signal::new(),
        }
    }

    /// Return the original command if busy. Stop is always accepted and has
    /// no separate result. A stop while idle has no effect on the next action.
    #[expect(
        clippy::result_large_err,
        reason = "return ownership of a rejected note without allocation"
    )]
    pub fn try_submit(&self, command: Command) -> Result<(), Command> {
        self.busy.lock(|busy| {
            if matches!(command, Command::Stop) {
                if busy.get() {
                    self.stop.signal(());
                }
            } else if busy.get() {
                return Err(command);
            } else {
                self.stop.reset();
                busy.set(true);
                self.command.signal(command);
            }
            Ok(())
        })
    }

    pub fn try_event(&self) -> Option<Result<Event, Error>> {
        let result = self.result.try_take()?;
        self.busy.lock(|busy| busy.set(false));
        Some(result)
    }

    pub async fn event(&self) -> Result<Event, Error> {
        let result = self.result.wait().await;
        self.busy.lock(|busy| busy.set(false));
        result
    }
}

impl Voice {
    /// Run for the lifetime of the audio task. Only Stop may interrupt an action.
    pub async fn run(&mut self, control: &Control, pcm: &mut [i16]) -> ! {
        loop {
            let stop = &control.stop;
            let result = match control.command.wait().await {
                Command::Record { samples } => match pcm.get_mut(..samples) {
                    Some(buf) => self.record_until(buf, stop).await.map(Event::Recorded),
                    None => Err(Error::Voice(crate::Error::ShortBuffer)),
                },
                Command::Play(note) => self
                    .play_until(&note, pcm, stop)
                    .await
                    .map(|()| Event::Played),
                Command::ListenSstv => self.listen_sstv(stop).await.map(Event::Thumbnail),
                Command::Stop => unreachable!("stop bypasses the command slot"),
            };
            control.result.signal(match result {
                Err(Error::Stopped) => Ok(Event::Stopped),
                other => other,
            });
        }
    }
}
