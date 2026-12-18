#![no_std]
#![forbid(unsafe_code)]

//! Bounded Cardputer UI. Feed events in order and handle each returned action
//! before processing the next input. The firmware owns all I/O and RF policy.

#[cfg(target_arch = "xtensa")]
pub mod board;
mod render;

use heapless::{Deque, String, Vec};

const COLUMNS: usize = 38;
pub const TEXT_LIMIT: usize = 200;
pub type Bitmap = [u8; 96 * 48 / 8];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Radio {
    #[default]
    Unavailable,
    Offline,
    Ready,
    Loopback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connection {
    #[default]
    Unavailable,
    Disconnected,
    Connected,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Status {
    pub battery_percent: Option<u8>,
    pub radio: Radio,
    pub phone: Connection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Exact entry from the region list supplied at startup. None disables RF TX.
    pub region: Option<&'static str>,
    pub share_position: bool,
    pub brightness: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            region: None,
            share_position: false,
            brightness: 70,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fix {
    #[default]
    Unavailable,
    Searching,
    Stale,
    Live {
        latitude_e7: i32,
        longitude_e7: i32,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct Node {
    pub east_m: i32,
    pub north_m: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Audio {
    #[default]
    Unavailable,
    Idle,
    Recorded,
    Recording,
    Playing,
}

pub enum Event<'a> {
    Key(Key),
    Status(Status),
    Incoming {
        from: &'a str,
        text: &'a str,
    },
    /// Complete the one outstanding text send. A failure keeps the draft.
    SendResult {
        accepted: bool,
    },
    /// Effective settings at startup or after handling Apply.
    Settings(Settings),
    /// A stored image or progressive receive snapshot, in XBM bit order.
    Image {
        pixels: &'a Bitmap,
        passes: u8,
    },
    Map {
        fix: Fix,
        nodes: &'a [Node],
    },
    Audio(Audio),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action<'a> {
    Send(&'a str),
    Apply(Settings),
    SendImage(&'a Bitmap),
    RefreshMap,
    Record,
    Play,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Messages,
    Compose,
    Settings,
    Image,
    Map,
    Audio,
}

#[derive(Default)]
struct Draft {
    text: String<TEXT_LIMIT>,
    cursor: usize,
    state: Delivery,
}

#[derive(Default, PartialEq)]
enum Delivery {
    #[default]
    Editing,
    Sending,
    Failed,
}

struct Message {
    from: String<20>,
    text: String<TEXT_LIMIT>,
}

fn printable<const N: usize>(input: &str) -> String<N> {
    let mut output = String::new();
    for c in input.chars() {
        let glyph = match c {
            ' '..='~' => c,
            '\n' | '\r' | '\t' => ' ',
            _ => '?',
        };
        if output.push(glyph).is_err() {
            output.truncate(N - 3);
            let _ = output.push_str("...");
            break;
        }
    }
    output
}

pub struct Ui {
    screen: Screen,
    status: Status,
    messages: Deque<Message, 8>,
    older: usize,
    unread: bool,
    draft: Draft,
    regions: &'static [&'static str],
    settings: Settings,
    proposed: Settings,
    row: usize,
    image: Option<(Bitmap, u8)>,
    fix: Fix,
    nodes: Vec<Node, 16>,
    range_m: i32,
    audio: Audio,
}

impl Ui {
    /// Only supply region names the radio driver can apply.
    pub fn new(regions: &'static [&'static str]) -> Self {
        Self {
            screen: Screen::Messages,
            status: Status::default(),
            messages: Deque::new(),
            older: 0,
            unread: false,
            draft: Draft::default(),
            regions,
            settings: Settings::default(),
            proposed: Settings::default(),
            row: 0,
            image: None,
            fix: Fix::Unavailable,
            nodes: Vec::new(),
            range_m: 1000,
            audio: Audio::Unavailable,
        }
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn draft(&self) -> &str {
        &self.draft.text
    }
    pub fn settings(&self) -> Settings {
        self.settings
    }
    pub fn message(&self) -> Option<(&str, &str)> {
        self.messages
            .iter()
            .rev()
            .nth(self.older)
            .map(|m| (m.from.as_str(), m.text.as_str()))
    }

    fn append(&mut self, message: Message) {
        if self.messages.is_full() {
            self.messages.pop_front();
        }
        let _ = self.messages.push_back(message);
        if self.older > 0 {
            self.older = (self.older + 1).min(self.messages.len() - 1);
        }
        self.unread = self.older > 0 || self.screen != Screen::Messages;
    }

    pub fn update(&mut self, event: Event<'_>) -> Option<Action<'_>> {
        match event {
            Event::Key(key) => return self.key(key),
            Event::Status(status) => self.status = status,
            Event::Incoming { from, text } => self.append(Message {
                from: printable(from),
                text: printable(text),
            }),
            Event::SendResult { accepted } => {
                if self.draft.state == Delivery::Sending {
                    if accepted {
                        let draft = core::mem::take(&mut self.draft);
                        if self.screen == Screen::Compose {
                            self.show(Screen::Messages);
                        }
                        self.append(Message {
                            from: printable("You"),
                            text: draft.text,
                        });
                    } else {
                        self.draft.state = Delivery::Failed;
                    }
                }
            }
            Event::Settings(mut effective) => {
                effective.region = effective
                    .region
                    .filter(|r| !r.is_empty() && self.regions.contains(r));
                effective.brightness = effective.brightness.clamp(10, 100);
                self.settings = effective;
                self.proposed = effective;
            }
            Event::Image { pixels, passes } => self.image = Some((*pixels, passes.min(4))),
            Event::Map { fix, nodes } => {
                self.fix = fix;
                self.nodes.clear();
                if matches!(fix, Fix::Live { .. }) {
                    self.nodes
                        .extend(nodes.iter().take(self.nodes.capacity()).copied());
                }
            }
            Event::Audio(state) => self.audio = state,
        }
        None
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.proposed = self.settings;
        self.row = 0;
        if screen == Screen::Messages {
            self.older = 0;
            self.unread = false;
        }
    }

    fn send_block(&self) -> Option<&'static str> {
        match self.status.radio {
            Radio::Unavailable => Some("Radio unavailable"),
            Radio::Offline => Some("Radio offline"),
            Radio::Ready if self.settings.region.is_none() => Some("Tab > Setup: choose RF region"),
            Radio::Ready | Radio::Loopback => None,
        }
    }

    fn key(&mut self, key: Key) -> Option<Action<'_>> {
        use Key::*;
        use Screen::*;
        match (self.screen, key) {
            (Audio, Tab | Escape)
                if matches!(self.audio, crate::Audio::Recording | crate::Audio::Playing) =>
            {
                self.show(Messages);
                return Some(Action::Stop);
            }
            (screen, Tab) => self.show(match screen {
                Messages | Compose => Settings,
                Settings => Image,
                Image => Map,
                Map => Audio,
                Audio => Messages,
            }),
            (screen, Escape) => {
                if screen == Compose && self.draft.state != Delivery::Sending {
                    self.draft = Draft::default();
                }
                self.show(Messages);
            }
            (Messages, Up) => {
                self.older = (self.older + 1).min(self.messages.len().saturating_sub(1))
            }
            (Messages, Down) => {
                self.older = self.older.saturating_sub(1);
                if self.older == 0 {
                    self.unread = false;
                }
            }
            (Messages, Enter) => self.show(Compose),
            (Messages, Char(' '..='~')) | (Compose, _) => {
                self.show(Compose);
                if self.draft.state == Delivery::Sending {
                    return None;
                }
                if key == Enter {
                    if self.send_block().is_none() && !self.draft.text.trim().is_empty() {
                        self.draft.state = Delivery::Sending;
                        return Some(Action::Send(&self.draft.text));
                    }
                } else {
                    self.draft.edit(key);
                }
            }
            (Settings, Up) => self.row = self.row.saturating_sub(1),
            (Settings, Down) => self.row = (self.row + 1).min(2),
            (Settings, Left | Right) => self.adjust(key == Right),
            (Settings, Enter) if self.proposed != self.settings => {
                return Some(Action::Apply(self.proposed));
            }
            (Image, Enter) if self.send_block().is_none() => {
                if let Some((pixels, 4)) = &self.image {
                    return Some(Action::SendImage(pixels));
                }
            }
            (Map, Up) => self.range_m = (self.range_m / 2).max(125),
            (Map, Down) => self.range_m = (self.range_m * 2).min(16000),
            (Map, Enter) => return Some(Action::RefreshMap),
            (Audio, _) => {
                return match (self.audio, key) {
                    (crate::Audio::Idle | crate::Audio::Recorded, Char('r' | 'R')) => {
                        Some(Action::Record)
                    }
                    (crate::Audio::Recorded, Char('p' | 'P')) => Some(Action::Play),
                    (crate::Audio::Playing | crate::Audio::Recording, Enter) => Some(Action::Stop),
                    _ => None,
                };
            }
            _ => {}
        }
        None
    }

    fn adjust(&mut self, right: bool) {
        let next = &mut self.proposed;
        match self.row {
            0 => {
                let index = self
                    .regions
                    .iter()
                    .position(|r| Some(*r) == next.region)
                    .map_or(0, |i| i + 1);
                let count = self.regions.len() + 1;
                let index = (index + if right { 1 } else { count - 1 }) % count;
                next.region = index.checked_sub(1).map(|i| self.regions[i]);
            }
            1 => next.share_position = right,
            _ => {
                next.brightness = if right {
                    (next.brightness + 10).min(100)
                } else {
                    next.brightness.saturating_sub(10).max(10)
                }
            }
        }
    }
}

impl Draft {
    fn edit(&mut self, key: Key) {
        use Key::*;
        let i = self.cursor;
        match key {
            Char(c @ ' '..='~') if self.text.insert(i, c).is_ok() => self.cursor += 1,
            Backspace if i > 0 => {
                self.cursor -= 1;
                self.text.remove(i - 1);
            }
            Delete if i < self.text.len() => {
                self.text.remove(i);
            }
            Left => self.cursor = i.saturating_sub(1),
            Right => self.cursor = (i + 1).min(self.text.len()),
            Up => self.cursor = i.saturating_sub(COLUMNS),
            Down => self.cursor = (i + COLUMNS).min(self.text.len()),
            _ => return,
        }
        self.state = Delivery::Editing;
    }
}
