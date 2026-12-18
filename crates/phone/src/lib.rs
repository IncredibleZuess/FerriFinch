#![no_std]

mod wire;

use heapless::{Deque, String, Vec};

pub type Frame = Vec<u8, 510>;
pub type Text = String<233>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    NotSynced,
    Malformed,
    Unsupported,
    TooLong,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub latitude_i: i32,
    pub longitude_i: i32,
    pub altitude: Option<i32>,
    pub time: u32,
}

impl Position {
    fn validate(self) -> Result<(), Error> {
        if self.latitude_i.unsigned_abs() > 900_000_000
            || self.longitude_i.unsigned_abs() > 1_800_000_000
        {
            return Err(Error::Malformed);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep text inline without an allocator"
)]
pub enum Payload {
    Text(Text),
    Position(Position),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub to: u32,
    pub id: u32,
    pub channel: u8,
    pub hop_limit: u8,
    pub want_ack: bool,
    pub want_response: bool,
    pub payload: Payload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub from: u32,
    pub rx_time: u32,
    pub packet: Packet,
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub num: u32,
    pub long_name: &'a str,
    pub short_name: &'a str,
    pub position: Option<Position>,
}

pub struct Profile<'a> {
    pub local: Node<'a>,
    pub peers: &'a [Node<'a>],
    pub firmware_version: &'a str,
    /// Active channel names in index order. Index zero is primary.
    pub channels: &'a [&'a str],
    pub region: u32,
    pub modem_preset: u32,
    pub hop_limit: u8,
    pub tx_enabled: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Sync,
    Queued,
    Heartbeat,
    Disconnect,
}

#[derive(Clone, Copy)]
enum State {
    Locked,
    AwaitConfig,
    Sync { nonce: u32, index: usize },
    Live,
}

pub struct Session<'a> {
    profile: Profile<'a>,
    state: State,
    commands: Deque<Packet, 4>,
    incoming: Deque<Frame, 4>,
    from_num: u32,
    radio_pending: bool,
}

impl<'a> Session<'a> {
    pub fn new(profile: Profile<'a>) -> Result<Self, Error> {
        if !(1..=8).contains(&profile.channels.len()) || profile.hop_limit > 7 {
            return Err(Error::Malformed);
        }
        if profile.peers.len() > u16::MAX as usize
            || profile.firmware_version.len() > 31
            || profile.channels.iter().any(|name| name.len() > 11)
        {
            return Err(Error::TooLong);
        }
        for node in core::iter::once(&profile.local).chain(profile.peers) {
            if node.long_name.len() > 39 || node.short_name.len() > 4 {
                return Err(Error::TooLong);
            }
            if let Some(position) = node.position {
                position.validate()?;
            }
        }
        Ok(Self {
            profile,
            state: State::Locked,
            commands: Deque::new(),
            incoming: Deque::new(),
            from_num: 0,
            radio_pending: false,
        })
    }

    /// Call only after the link has authenticated with MITM protection.
    pub fn authenticated(&mut self) {
        if matches!(self.state, State::Locked) {
            self.state = State::AwaitConfig;
        }
    }

    pub fn disconnect(&mut self) {
        self.state = State::Locked;
        self.commands.clear();
        self.incoming.clear();
        self.from_num = 0;
        self.radio_pending = false;
    }

    /// Keep sync and live LoRa config consistent without using a packet slot.
    pub fn set_radio(&mut self, region: u32, tx_enabled: bool) {
        if (self.profile.region, self.profile.tx_enabled) == (region, tx_enabled) {
            return;
        }
        self.profile.region = region;
        self.profile.tx_enabled = tx_enabled;
        if matches!(self.state, State::Live | State::Sync { .. }) {
            self.radio_pending = true;
            self.from_num = self.from_num.wrapping_add(1);
        }
    }

    pub fn write(&mut self, data: &[u8]) -> Result<Action, Error> {
        if matches!(self.state, State::Locked) {
            return Err(Error::Unauthorized);
        }
        match wire::decode(data)? {
            wire::Request::Config(nonce) => {
                self.state = State::Sync { nonce, index: 0 };
                self.from_num = self.from_num.wrapping_add(1);
                Ok(Action::Sync)
            }
            wire::Request::Packet(packet) => {
                if !self.is_live() {
                    return Err(Error::NotSynced);
                }
                self.validate_packet(&packet)?;
                self.commands.push_back(packet).map_err(|_| Error::Full)?;
                Ok(Action::Queued)
            }
            wire::Request::Heartbeat => Ok(Action::Heartbeat),
            wire::Request::Disconnect => {
                self.disconnect();
                Ok(Action::Disconnect)
            }
        }
    }

    fn validate_packet(&self, packet: &Packet) -> Result<(), Error> {
        if packet.channel as usize >= self.profile.channels.len() || packet.hop_limit > 7 {
            return Err(Error::Malformed);
        }
        match &packet.payload {
            Payload::Text(text) if text.is_empty() => Err(Error::Malformed),
            Payload::Position(position) => position.validate(),
            _ => Ok(()),
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self.state, State::Live)
    }

    pub fn pop_command(&mut self) -> Option<Packet> {
        self.commands.pop_front()
    }

    pub fn enqueue(&mut self, incoming: &Incoming) -> Result<(), Error> {
        match self.state {
            State::Locked => return Err(Error::Unauthorized),
            State::AwaitConfig => return Err(Error::NotSynced),
            _ => {}
        }
        self.validate_packet(&incoming.packet)?;
        self.incoming
            .push_back(wire::packet(incoming)?)
            .map_err(|_| Error::Full)?;
        self.from_num = self.from_num.wrapping_add(1);
        Ok(())
    }

    pub fn from_num(&self) -> Result<u32, Error> {
        if matches!(self.state, State::Locked) {
            return Err(Error::Unauthorized);
        }
        Ok(self.from_num)
    }

    /// One complete FromRadio per ATT read. An empty value ends a drain.
    pub fn read(&mut self) -> Result<Frame, Error> {
        match self.state {
            State::Locked => Err(Error::Unauthorized),
            State::AwaitConfig => Ok(Frame::new()),
            State::Sync { nonce, index } => {
                let (frame, item) = wire::sync(&self.profile, nonce, index)?;
                if matches!(item, wire::SyncItem::Radio) {
                    self.radio_pending = false;
                }
                self.state = if matches!(item, wire::SyncItem::Complete) {
                    State::Live
                } else {
                    State::Sync {
                        nonce,
                        index: index + 1,
                    }
                };
                Ok(frame)
            }
            State::Live if self.radio_pending => {
                self.radio_pending = false;
                wire::radio(&self.profile)
            }
            State::Live => Ok(self.incoming.pop_front().unwrap_or_default()),
        }
    }
}

#[cfg(target_arch = "xtensa")]
pub mod ble;

#[cfg(any(target_arch = "xtensa", test))]
mod gatt;
