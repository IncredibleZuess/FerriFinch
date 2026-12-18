//! Screen-specific controls around the runtime. Only the display task owns the clip.
use crate::phone::Link;
use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        ascii::{FONT_6X10, FONT_10X20},
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::Rectangle,
    text::{Baseline, Text},
};
use embedded_storage::nor_flash::NorFlash;
use finch_cap::{Board, Clock, Error, Radio, Session};
use finch_console::{Action, Console};
use finch_mesh::Channel;
use finch_runtime::{App, Command, Error as AppError, NoteResult};
use finch_ui::{Audio, Key, Screen};
use finch_voice::Note;
use heapless::{String, format};

pub enum Request<'a> {
    Record,
    Play(&'a Note),
    ListenSstv,
    Stop,
}

#[derive(PartialEq)]
enum Mode {
    Unavailable,
    Ready,
    Active,
    Listening,
    ShutdownFault,
}

pub enum RadioChange {
    Enable(Clock),
    Disable,
}

enum Clip {
    Recorded(Note),
    Received(Note),
}

pub struct Panel {
    local: u32,
    pub console: Console,
    mode: Mode,
    clip: Option<Clip>,
    pub notice: Option<&'static str>,
}

impl Panel {
    pub fn new(local: u32) -> Self {
        Self {
            local,
            console: Console::new(local),
            mode: Mode::Unavailable,
            clip: None,
            notice: None,
        }
    }

    pub fn recorded(&mut self, note: Note) {
        self.clip = Some(Clip::Recorded(note));
    }

    pub fn notes(&mut self, app: &mut App) -> bool {
        let result = app.take_note_result();
        if let Some(result) = &result {
            self.notice = Some(match result {
                NoteResult::Delivered => "Voice acknowledged",
                NoteResult::Incomplete { .. } => "Voice incomplete   V retry",
            });
        }
        if self.mode != Mode::Ready {
            return result.is_some();
        }
        let Some(note) = app.take_received_note() else {
            return result.is_some();
        };
        if note.samples() > finch_voice::RATE {
            self.notice = Some("Voice too long   1 second maximum");
        } else {
            self.clip = Some(Clip::Received(note));
            self.ready(app);
            self.notice = Some("Voice received   Audio > P play");
        }
        true
    }

    pub fn ready(&mut self, app: &mut App) {
        self.mode = Mode::Ready;
        app.audio(if self.clip.is_some() {
            Audio::Recorded
        } else {
            Audio::Idle
        });
    }

    pub fn shutdown_fault(&mut self, app: &mut App) {
        app.cancel_aircraft();
        self.mode = Mode::ShutdownFault;
        app.audio(Audio::Unavailable);
    }

    pub fn draw<D: DrawTarget<Color = Rgb565>>(
        &mut self,
        app: &mut App,
        now: u64,
        link: Link,
        frame: &mut D,
    ) -> Result<(), D::Error> {
        if let Link::Pairing(value) = link {
            app.cancel_aircraft();
            self.console.cancel();
            let title = if self.mode == Mode::ShutdownFault {
                "Mic fault! Power off"
            } else {
                "BLE pairing"
            };
            return prompt(frame, title, &digits(value));
        }
        if self.mode != Mode::ShutdownFault && app.draw_aircraft(frame, now)? {
            return Ok(());
        }
        self.console.draw(app.ui(), frame)?;
        if self.console.is_open() && self.mode != Mode::ShutdownFault {
            return Ok(());
        }
        if let Some(hint) = self.hint(app.ui().screen()) {
            frame.fill_solid(
                &Rectangle::new(Point::new(0, 118), Size::new(240, 17)),
                Rgb565::BLACK,
            )?;
            Text::with_baseline(
                hint,
                Point::new(6, 122),
                MonoTextStyle::new(&FONT_6X10, Rgb565::YELLOW),
                Baseline::Top,
            )
            .draw(frame)?;
        }
        Ok(())
    }

    fn hint(&self, screen: Screen) -> Option<&'static str> {
        if self.mode == Mode::ShutdownFault {
            return Some("Mic may be ON! Power off device");
        }
        if self.notice.is_some() {
            return self.notice;
        }
        match screen {
            Screen::Audio if self.mode == Mode::Listening => Some("Robot36 listening   Enter stop"),
            Screen::Audio if self.mode == Mode::Ready => Some(match self.clip {
                Some(Clip::Recorded(_)) => "S Robot36   V send voice   Tab exit",
                Some(Clip::Received(_)) => "Received   S Robot36   Tab exit",
                None => "S Robot36   Tab exit",
            }),
            _ => None,
        }
    }

    pub fn key<F: NorFlash>(
        &mut self,
        session: &mut Session<'_, F>,
        now: u64,
        key: Key,
        submit: impl FnOnce(Request<'_>) -> bool,
    ) -> Option<RadioChange> {
        self.notice = None;
        if self.mode != Mode::ShutdownFault && session.app().aircraft_key(now, key) {
            return None;
        }
        let screen = session.ui().screen();
        let peer = self.console.peer();
        match self.console.key(screen, key) {
            Action::Pass => {}
            Action::Handled => return None,
            Action::Peer(next) => {
                if next != peer {
                    session.disconnect();
                    self.console.revoke();
                    self.notice = Some("Peer changed   C to authorize RF");
                }
                return None;
            }
            Action::Radio(clock) => {
                session.disconnect();
                return match clock {
                    None => Some(RadioChange::Disable),
                    Some(clock) if session.settings().region.is_some() => {
                        Some(RadioChange::Enable(clock))
                    }
                    Some(_) => {
                        self.console.revoke();
                        self.notice = Some("Choose region   Enter save   C retry");
                        None
                    }
                };
            }
        }
        let request = match (screen, key) {
            (Screen::Audio, Key::Char('v' | 'V')) => {
                self.notice = Some(match (&self.mode, &self.clip) {
                    (Mode::Ready, Some(Clip::Recorded(note))) => {
                        match session.app().send_note(now, note) {
                            Ok(()) => "Voice queued",
                            Err(e) => {
                                if e == AppError::Mesh(finch_mesh::Error::IdsExhausted) {
                                    session.disconnect();
                                }
                                app_error(e)
                            }
                        }
                    }
                    _ => "Record a voice note first",
                });
                return None;
            }
            (Screen::Audio, Key::Char('s' | 'S')) if self.mode == Mode::Ready => {
                Request::ListenSstv
            }
            _ => match session.key(key) {
                Ok(Some(Command::Record)) => Request::Record,
                Ok(Some(Command::Play)) => match self.clip.as_ref()? {
                    Clip::Recorded(note) | Clip::Received(note) => Request::Play(note),
                },
                Ok(Some(Command::Stop)) => Request::Stop,
                Ok(Some(Command::Persist(_))) => unreachable!("Session completes saves"),
                Ok(None) => return None,
                Err(error) => {
                    self.notice = Some(error_message(error));
                    return None;
                }
            },
        };
        let (mode, state) = match request {
            Request::Record => (Mode::Active, Audio::Recording),
            Request::Play(_) => (Mode::Active, Audio::Playing),
            Request::ListenSstv => (Mode::Listening, Audio::Recording),
            Request::Stop => {
                submit(request);
                return None;
            }
        };
        if submit(request) {
            self.mode = mode;
            session.app().audio(state);
        } else {
            self.notice = Some("Audio busy");
        }
        None
    }

    pub async fn apply<F: NorFlash, R: Radio>(
        &mut self,
        board: &mut Board<'_, F, R>,
        change: RadioChange,
    ) {
        let clock = match change {
            RadioChange::Enable(clock) => Some(clock),
            RadioChange::Disable => None,
        };
        let mut result = board.set_clock(clock);
        if result.is_ok() && clock.is_some() {
            let channel = Channel::new("LongFast", &[1]).unwrap();
            result = board
                .connect(self.local, channel, self.console.peer(), false)
                .await;
        }
        self.notice = Some(match result {
            Ok(()) if clock.is_some() => "RF on   LongFast is public",
            Ok(()) => "Radio off",
            Err(error) => {
                self.console.revoke();
                error_message(error)
            }
        });
    }
}

fn app_error(error: AppError) -> &'static str {
    match error {
        AppError::Offline => "Radio off   Setup > C",
        AppError::Busy => "Busy   Try again later",
        AppError::InvalidPeer => "Setup > P peer   C authorize",
        AppError::Mesh(finch_mesh::Error::IdsExhausted) => "IDs exhausted   C to reconnect",
        _ => "Mesh request failed",
    }
}

pub fn error_message<E>(error: Error<E>) -> &'static str {
    match error {
        Error::Storage(_) => "Storage failed   RF off   Restart",
        Error::Radio(_) => "Radio failed   Check cap   C retry",
        Error::App(error) => app_error(error),
    }
}

pub fn prompt<D: DrawTarget<Color = Rgb565>>(
    frame: &mut D,
    title: &str,
    detail: &str,
) -> Result<(), D::Error> {
    frame.clear(Rgb565::BLACK)?;
    let style = MonoTextStyle::new(&FONT_10X20, Rgb565::WHITE);
    for (line, y) in [(title, 56), (detail, 86)] {
        Text::new(line, Point::new(120 - line.len() as i32 * 5, y), style).draw(frame)?;
    }
    Ok(())
}

fn digits(value: u32) -> String<6> {
    format!(6; "{value:06}").unwrap()
}

#[cfg(test)]
mod tests;
