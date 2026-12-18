#![no_std]
#![forbid(unsafe_code)]

mod render;

use finch_radio::Clock;
use finch_ui::{Key, Screen};
use heapless::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Action {
    Pass,
    Handled,
    Radio(Option<Clock>),
    Peer(Option<u32>),
}

enum Overlay {
    Closed,
    Clock,
    Review(Clock),
    Confirm(Clock),
    Peer(String<9>),
}

pub struct Console {
    local: u32,
    clock: Option<Clock>,
    peer: Option<u32>,
    overlay: Overlay,
}

impl Console {
    pub const fn new(local: u32) -> Self {
        Self {
            local,
            clock: None,
            peer: None,
            overlay: Overlay::Closed,
        }
    }

    pub fn clock(&self) -> Option<Clock> {
        self.clock
    }

    pub fn peer(&self) -> Option<u32> {
        self.peer
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.overlay, Overlay::Closed)
    }

    pub fn reviewing(&self) -> bool {
        matches!(self.overlay, Overlay::Review(_))
    }

    pub fn revoke(&mut self) {
        self.clock = None;
    }

    pub fn cancel(&mut self) {
        self.overlay = Overlay::Closed;
    }

    pub fn key(&mut self, screen: Screen, key: Key) -> Action {
        use Key::*;
        if screen != Screen::Settings {
            self.cancel();
            return Action::Pass;
        }
        match (&mut self.overlay, key) {
            (Overlay::Closed, Char('c' | 'C')) => self.overlay = Overlay::Clock,
            (Overlay::Closed, Char('p' | 'P')) => {
                self.overlay = Overlay::Peer(String::new());
            }
            (Overlay::Closed, _) => return Action::Pass,
            (_, Escape) => self.cancel(),
            (Overlay::Clock, Char('1')) => self.overlay = Overlay::Review(Clock::Tcxo1V8),
            (Overlay::Clock, Char('3')) => self.overlay = Overlay::Review(Clock::Tcxo3V0),
            (Overlay::Clock, Char('x' | 'X')) => self.overlay = Overlay::Review(Clock::Crystal),
            (Overlay::Clock | Overlay::Review(_) | Overlay::Confirm(_), Char('0')) => {
                self.clock = None;
                self.cancel();
                return Action::Radio(None);
            }
            (Overlay::Confirm(clock), Char('y' | 'Y')) => {
                self.clock = Some(*clock);
                self.cancel();
                return Action::Radio(self.clock);
            }
            (Overlay::Peer(digits), Char(c)) => {
                let digit = if c.is_ascii_hexdigit() {
                    c.to_ascii_uppercase()
                } else {
                    '?'
                };
                let _ = digits.push(digit);
            }
            (Overlay::Peer(digits), Backspace) => {
                digits.pop();
            }
            (Overlay::Peer(_), Delete) => {
                self.peer = None;
                self.cancel();
                return Action::Peer(None);
            }
            (Overlay::Peer(digits), Enter) => {
                if let Ok(node) = peer_id(digits, self.local) {
                    self.peer = Some(node);
                    self.cancel();
                    return Action::Peer(self.peer);
                }
            }
            _ => {}
        }
        Action::Handled
    }
}

fn peer_id(digits: &str, local: u32) -> Result<u32, &'static str> {
    if digits.contains('?') {
        return Err("Use 0-9 or A-F. Backspace to edit.");
    }
    if digits.len() > 8 {
        return Err("Too long. Backspace to edit.");
    }
    if digits.len() < 8 {
        return Err("Type 8 hex digits. Backspace to edit.");
    }
    let node = u32::from_str_radix(digits, 16).unwrap();
    if node == local || !(10..u32::MAX).contains(&node) {
        return Err("Local or reserved ID. Try another.");
    }
    Ok(node)
}
