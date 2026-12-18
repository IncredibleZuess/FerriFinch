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
use finch_runtime::{App, Command, Save};
use finch_ui::{Audio, Key, Screen};
use finch_voice::Note;
use heapless::{String, format};

pub enum Request<'a> {
    Record,
    Play(&'a Note),
    ListenSstv,
    Stop,
}

#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Unavailable,
    Ready,
    Active,
    Listening,
    ShutdownFault,
}

#[derive(Default)]
pub struct Panel {
    mode: Mode,
    pub note: Option<Note>,
    pub notice: Option<&'static str>,
}

impl Panel {
    pub fn ready(&mut self, app: &mut App) {
        self.mode = Mode::Ready;
        app.audio(if self.note.is_some() {
            Audio::Recorded
        } else {
            Audio::Idle
        });
    }

    pub fn shutdown_fault(&mut self, app: &mut App) {
        self.mode = Mode::ShutdownFault;
        app.audio(Audio::Unavailable);
    }

    pub fn draw<D: DrawTarget<Color = Rgb565>>(
        &self,
        app: &App,
        link: Link,
        frame: &mut D,
    ) -> Result<(), D::Error> {
        if let Link::Pairing(value) = link {
            let title = if self.mode == Mode::ShutdownFault {
                "Mic fault! Power off"
            } else {
                "BLE pairing"
            };
            return prompt(frame, title, &digits(value));
        }
        app.ui().draw(frame)?;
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
            Screen::Settings => Some("C/P reserved   Enter apply   Tab image"),
            Screen::Audio if self.mode == Mode::Listening => Some("Robot36 listening   Enter stop"),
            Screen::Audio if self.mode == Mode::Ready => {
                Some("S Robot36   V send (off)   Tab exit")
            }
            _ => None,
        }
    }

    pub fn key(
        &mut self,
        app: &mut App,
        now: u64,
        key: Key,
        submit: impl FnOnce(Request<'_>) -> bool,
    ) -> Option<Save> {
        self.notice = None;
        let request = match (app.ui().screen(), key) {
            (Screen::Settings, Key::Char('c' | 'C' | 'p' | 'P')) => {
                self.notice = Some("Setup overlay unavailable");
                return None;
            }
            (Screen::Audio, Key::Char('v' | 'V')) => {
                self.notice = Some("Voice sending unavailable");
                return None;
            }
            (Screen::Audio, Key::Char('s' | 'S')) if self.mode == Mode::Ready => {
                Request::ListenSstv
            }
            _ => match app.key(now, key) {
                Ok(Some(Command::Persist(save))) => return Some(save),
                Ok(Some(Command::Record)) => Request::Record,
                Ok(Some(Command::Play)) => Request::Play(self.note.as_ref()?),
                Ok(Some(Command::Stop)) => Request::Stop,
                Ok(None) => return None,
                Err(_) => {
                    self.notice = Some("Request failed   Check radio and peer");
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
            app.audio(state);
        } else {
            self.notice = Some("Audio busy");
        }
        None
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
mod tests {
    use super::*;
    use finch_ui::Key::*;

    fn keys(panel: &mut Panel, app: &mut App, inputs: &[Key]) {
        for &key in inputs {
            assert_eq!(panel.key(app, 0, key, |_| panic!("unexpected audio")), None);
        }
    }

    #[test]
    fn pairing_masks_the_draft_and_clears_all_digits_on_disconnect() {
        use embedded_graphics::{
            framebuffer::Framebuffer,
            pixelcolor::raw::{LittleEndian, RawU16},
        };
        type Frame = Framebuffer<Rgb565, RawU16, LittleEndian, 240, 135, 64800>;
        let mut frame = Frame::new();
        let mut expected = Frame::new();
        let mut app = App::default();
        let mut panel = Panel::default();
        keys(&mut panel, &mut app, &[Char('x')]);
        panel.draw(&app, Link::Disconnected, &mut frame).unwrap();
        panel.draw(&app, Link::Pairing(42), &mut frame).unwrap();
        prompt(&mut expected, "BLE pairing", "000042").unwrap();
        assert!(frame.data() == expected.data());
        panel.draw(&app, Link::Disconnected, &mut frame).unwrap();
        app.ui().draw(&mut expected).unwrap();
        assert!(frame.data() == expected.data());
    }

    #[test]
    fn local_echo_and_failed_setup_never_enable_radio() {
        let mut app = App::default();
        let mut panel = Panel::default();
        keys(
            &mut panel,
            &mut app,
            &[
                Char('x'),
                Escape,
                Char('s'),
                Char('v'),
                Left,
                Char('p'),
                Enter,
            ],
        );
        assert_eq!(app.ui().message(), Some(("Loopback", "spv")));
        assert!(app.poll(0).unwrap().is_none());
        keys(
            &mut panel,
            &mut app,
            &[Tab, Char('c'), Char('P'), Right, Down, Right],
        );
        let save = panel.key(&mut app, 0, Enter, |_| panic!()).unwrap();
        assert!(save.settings.share_position);
        app.persisted(save, false);
        assert_eq!(app.region(), None);
        assert!(!app.ui().settings().share_position);
        keys(&mut panel, &mut app, &[Escape, Char('a'), Enter]);
        assert_eq!(app.ui().draft(), "a");
        assert!(app.poll(1).unwrap().is_none());
    }

    #[test]
    fn explicit_play_only_and_stop_during_sstv() {
        let mut app = App::default();
        let mut panel = Panel::default();
        keys(
            &mut panel,
            &mut app,
            &[Tab, Tab, Tab, Tab, Char('s'), Char('r')],
        );
        panel.ready(&mut app);
        keys(&mut panel, &mut app, &[Char('p'), Char('v')]);
        panel.key(&mut app, 0, Char('R'), |r| matches!(r, Request::Record));
        keys(&mut panel, &mut app, &[Char('s'), Char('r')]);
        panel.note = Some(Note::encode(&[0; 360]).unwrap());
        panel.ready(&mut app);
        keys(&mut panel, &mut app, &[Char('V')]);
        assert!(app.poll(10).unwrap().is_none());
        let mut played = 0;
        panel.key(&mut app, 10, Char('P'), |r| {
            let Request::Play(note) = r else { panic!() };
            played = note.samples();
            true
        });
        assert_eq!(played, 360);
        panel.ready(&mut app);
        panel.key(&mut app, 11, Char('S'), |r| {
            matches!(r, Request::ListenSstv)
        });
        assert!(panel.hint(Screen::Audio).unwrap().contains("listening"));
        let mut stopped = false;
        panel.key(&mut app, 12, Escape, |r| {
            stopped = matches!(r, Request::Stop);
            true
        });
        assert!(stopped);
        assert_eq!(app.ui().screen(), Screen::Messages);
        panel.shutdown_fault(&mut app);
        keys(
            &mut panel,
            &mut app,
            &[Tab, Tab, Tab, Tab, Char('s'), Char('p'), Char('r')],
        );
        assert!(panel.hint(Screen::Audio).unwrap().contains("Power off"));
    }
}
