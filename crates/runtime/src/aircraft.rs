use crate::{App, link::Link};
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Baseline, Text},
};
use finch_aircraft::{Aircraft, TIMEOUT_MS, Time};
use finch_mesh::{Channel, Frame, PacketIds, Policy, Router};
use finch_ui::{Key, Screen};
use zeroize::Zeroizing;

pub(super) enum Overlay {
    Hidden,
    Entry {
        key: Zeroizing<[u8; 16]>,
        digits: usize,
        error: bool,
    },
    Open,
}

impl Overlay {
    fn entry(error: bool) -> Self {
        Self::Entry {
            key: Zeroizing::new([0; 16]),
            digits: 0,
            error,
        }
    }
}

pub(super) struct Session {
    pub hash: u8,
    pub router: Router<1, 0>,
    pub adapter: Aircraft,
    queued: Option<u64>,
    radius_m: u32,
}

impl Session {
    fn new(link: &Link, key: &[u8; 16]) -> Option<Self> {
        // All indexed public Meshtastic keys share this reserved prefix.
        if *key == [0; 16]
            || key.starts_with(&[
                0xd4, 0xf1, 0xbb, 0x3a, 0x20, 0x29, 0x07, 0x59, 0xf0, 0xbc, 0xff, 0xab, 0xcf, 0x4e,
                0x69,
            ])
        {
            return None;
        }
        let channel = Channel::new("FinchAir", key).ok()?;
        let hash = channel.hash();
        if hash == link.primary_hash {
            return None;
        }
        let policy = Policy {
            hops: 0,
            relay: false,
            retry_ms: TIMEOUT_MS as u32,
            retries: 0,
            history_ms: TIMEOUT_MS as u32,
        };
        Some(Self {
            hash,
            router: Router::new(link.local, channel, policy).ok()?,
            adapter: Aircraft::new(link.bridge()?)?,
            queued: None,
            radius_m: 50_000,
        })
    }

    pub fn poll(
        &mut self,
        now: Time,
        ids: &mut PacketIds,
    ) -> Result<Option<Frame>, finch_mesh::Error> {
        if self.queued.take().is_none() {
            return Ok(None);
        }
        self.adapter.request(now, &mut self.router, ids)
    }
}

impl App {
    pub(super) fn tick_aircraft(&mut self, ms: u64) {
        if let Some(session) = self.link.as_mut().and_then(|l| l.aircraft.as_mut()) {
            let now = self.location.time(ms);
            session.adapter.tick(now);
            if now.unix_s.is_none()
                || session
                    .queued
                    .is_some_and(|start| ms.wrapping_sub(start) >= TIMEOUT_MS)
            {
                session.queued = None;
            }
        }
    }

    /// Consume local keys before any shortcuts, text entry or phone handling.
    pub fn aircraft_key(&mut self, now_ms: u64, key: Key) -> bool {
        if self.ui.screen() != Screen::Map {
            return false;
        }
        if matches!(self.overlay, Overlay::Hidden) {
            if !matches!(key, Key::Char('a' | 'A')) {
                return false;
            }
            self.overlay = match &self.link {
                Some(link)
                    if link.aircraft.is_none()
                        && link.local >= 10
                        && link.bridge().is_some_and(|n| n >= 10) =>
                {
                    Overlay::entry(false)
                }
                _ => Overlay::Open,
            };
            return true;
        }
        if key == Key::Escape {
            self.cancel_aircraft();
            return true;
        }
        let Some(link) = &mut self.link else {
            return true;
        };
        match &mut self.overlay {
            Overlay::Entry {
                key: bytes, digits, ..
            } => match key {
                Key::Char(c) if *digits < 32 && c.is_ascii_hexdigit() => {
                    let nibble = c.to_digit(16).unwrap() as u8;
                    let byte = &mut bytes[*digits / 2];
                    if *digits % 2 == 0 {
                        *byte = nibble << 4;
                    } else {
                        *byte |= nibble;
                    }
                    *digits += 1;
                }
                Key::Backspace if *digits != 0 => {
                    *digits -= 1;
                    bytes[*digits / 2] &= if *digits % 2 == 0 { 0 } else { 0xf0 };
                }
                Key::Enter if *digits == 32 => {
                    link.aircraft = Session::new(link, bytes);
                    self.overlay = if link.aircraft.is_some() {
                        Overlay::Open
                    } else {
                        Overlay::entry(true)
                    };
                }
                _ => {}
            },
            Overlay::Open => {
                let Some(session) = link.aircraft.as_mut() else {
                    return true;
                };
                let now = self.location.time(now_ms);
                match key {
                    Key::Enter if now.unix_s.is_some() && !session.adapter.waiting(now) => {
                        session.queued.get_or_insert(now_ms);
                    }
                    Key::Up => session.radius_m = (session.radius_m / 2).max(1000),
                    Key::Down => session.radius_m = (session.radius_m * 2).min(200_000),
                    Key::Delete => {
                        link.aircraft = None;
                        self.overlay = Overlay::entry(false);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        true
    }

    /// Close the overlay, discard partial input and cancel any unsent request.
    pub fn cancel_aircraft(&mut self) {
        self.overlay = Overlay::Hidden;
        if let Some(session) = self.link.as_mut().and_then(|l| l.aircraft.as_mut()) {
            session.queued = None;
        }
    }

    /// True when this drew the complete frame in place of the normal map.
    pub fn draw_aircraft<D: DrawTarget<Color = Rgb565>>(
        &self,
        frame: &mut D,
        now_ms: u64,
    ) -> Result<bool, D::Error> {
        if self.ui.screen() != Screen::Map || matches!(self.overlay, Overlay::Hidden) {
            return Ok(false);
        }
        if let Some(session) = self.link.as_ref().and_then(|l| l.aircraft.as_ref()) {
            session.adapter.draw(
                frame,
                self.location.time(now_ms),
                &self.location.gnss,
                session.radius_m,
            )?;
            let hint = if session.queued.is_some() {
                "Queued"
            } else {
                "Esc back"
            };
            Text::with_baseline(
                hint,
                Point::new(186, 76),
                MonoTextStyle::new(&FONT_6X10, Rgb565::CYAN),
                Baseline::Top,
            )
            .draw(frame)?;
            return Ok(true);
        }
        frame.clear(Rgb565::BLACK)?;
        let mut label = |y, value: &str, color| {
            Text::with_baseline(
                value,
                Point::new(10, y),
                MonoTextStyle::new(&FONT_6X10, color),
                Baseline::Top,
            )
            .draw(frame)
            .map(|_| ())
        };
        label(10, "FinchAir   Private ADS-B", Rgb565::CYAN)?;
        if let Overlay::Entry { digits, error, .. } = &self.overlay {
            label(
                34,
                if *error {
                    "Invalid key or channel collision"
                } else {
                    "Enter 32 hex digits"
                },
                Rgb565::YELLOW,
            )?;
            label(
                58,
                &"********************************"[..*digits],
                Rgb565::WHITE,
            )?;
            label(84, "Enter confirms   Backspace edits", Rgb565::WHITE)?;
        } else {
            label(46, "Connect radio and set a media peer", Rgb565::YELLOW)?;
        }
        label(112, "Esc closes   Never use to navigate", Rgb565::CYAN)?;
        Ok(true)
    }
}
