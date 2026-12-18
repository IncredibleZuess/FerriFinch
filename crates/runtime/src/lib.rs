#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod aircraft;
mod link;
mod location;
mod notes;

use finch_image::Bitmap;
use finch_mesh::{BROADCAST, Channel, Frame, PacketIds};
use finch_radio::Region;
use finch_ui::{Action, Audio, Connection, Event, Key, Radio, Settings, Status, TEXT_LIMIT, Ui};
use heapless::String;
use link::Link;
use location::Location;

pub use link::{Reception, airtime_ms};
pub use notes::NoteResult;

const REGIONS: &[&str] = &["EU_868", "US"];

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Offline,
    RegionMismatch,
    Busy,
    InvalidPeer,
    InvalidText,
    Mesh(finch_mesh::Error),
}

impl From<finch_mesh::Error> for Error {
    fn from(value: finch_mesh::Error) -> Self {
        Self::Mesh(value)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Save {
    pub settings: Settings,
    sequence: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Persist(Save),
    Record,
    Play,
    Stop,
}

/// A transmission is for immediate dispatch. Never cache it for later.
#[allow(clippy::large_enum_variant)]
pub enum Output {
    Transmit(Frame),
    TimedOut(u32),
    ImageDelivered,
    ImageIncomplete { confirmed: u8 },
}

pub struct App {
    ui: Ui,
    status: Status,
    pending: Option<Settings>,
    sequence: u32,
    link: Option<Link>,
    location: Location,
    overlay: aircraft::Overlay,
    next_tx: u64,
}

impl Default for App {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl App {
    /// Restore only previously confirmed settings. Sharing requires a new opt-in.
    pub fn new(mut restored: Settings) -> Self {
        restored.share_position = false;
        let mut ui = Ui::new(REGIONS);
        ui.update(Event::Settings(restored));
        let status = Status {
            radio: Radio::Loopback,
            ..Status::default()
        };
        ui.update(Event::Status(status));
        Self {
            ui,
            status,
            pending: None,
            sequence: 0,
            link: None,
            location: Location::default(),
            overlay: aircraft::Overlay::Hidden,
            next_tx: 0,
        }
    }

    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    pub fn region(&self) -> Option<Region> {
        match self.ui.settings().region? {
            "EU_868" => Some(Region::Eu868),
            "US" => Some(Region::Us),
            _ => None,
        }
    }

    /// Call after hardware init and durable reservation of ids.high_water().
    /// A peer enables FF1 and FV1 unicast in both directions on this trusted channel.
    pub fn connect(
        &mut self,
        region: Region,
        local: u32,
        channel: Channel,
        ids: PacketIds,
        image_peer: Option<u32>,
        relay: bool,
    ) -> Result<(), Error> {
        if self.link.is_some() || self.pending.is_some() {
            return Err(Error::Busy);
        }
        if self.region() != Some(region) {
            return Err(Error::RegionMismatch);
        }
        self.link = Some(Link::new(local, channel, ids, image_peer, relay)?);
        self.status.radio = Radio::Ready;
        self.ui.update(Event::Status(self.status));
        Ok(())
    }

    /// Discard queued work, retries, the channel and unused IDs. Preserve airtime debt.
    pub fn radio_off(&mut self, unavailable: bool) {
        self.cancel_aircraft();
        self.link = None;
        self.status.radio = if unavailable {
            Radio::Unavailable
        } else {
            Radio::Offline
        };
        self.ui.update(Event::Status(self.status));
        self.cancel_settings();
    }

    pub fn status(&mut self, battery_percent: Option<u8>, phone: Connection) {
        self.status.battery_percent = battery_percent;
        self.status.phone = phone;
        self.ui.update(Event::Status(self.status));
    }

    pub fn audio(&mut self, state: Audio) {
        self.ui.update(Event::Audio(state));
    }

    pub fn image(&mut self, pixels: &Bitmap) {
        self.ui.update(Event::Image { pixels, passes: 4 });
    }

    pub fn gnss(&mut self, now_ms: u64, bytes: &[u8]) {
        self.location.ingest(&mut self.ui, now_ms, bytes);
        self.tick_aircraft(now_ms);
    }

    fn cancel_settings(&mut self) {
        self.pending = None;
        let mut settings = self.ui.settings();
        settings.share_position = false;
        self.ui.update(Event::Settings(settings));
    }

    /// Complete one Persist before processing further input. Failure revokes sharing.
    pub fn persisted(&mut self, request: Save, success: bool) {
        if request.sequence != self.sequence {
            return;
        }
        if let Some(settings) = self.pending.take()
            && success
        {
            self.ui.update(Event::Settings(settings));
        }
    }

    pub fn key(&mut self, now_ms: u64, key: Key) -> Result<Option<Command>, Error> {
        if !matches!(self.overlay, aircraft::Overlay::Hidden) && self.aircraft_key(now_ms, key) {
            return Ok(None);
        }
        if self.pending.is_some() {
            if key != Key::Escape {
                return Err(Error::Busy);
            }
            self.cancel_settings();
        }
        let Some(action) = self.ui.update(Event::Key(key)) else {
            return Ok(None);
        };
        match action {
            Action::Apply(mut settings) => {
                if settings.region != self.ui.settings().region {
                    self.radio_off(false);
                } else {
                    self.cancel_settings();
                }
                settings.share_position &= settings.region.is_some();
                self.pending = Some(settings);
                self.sequence = self.sequence.wrapping_add(1);
                return Ok(Some(Command::Persist(Save {
                    settings,
                    sequence: self.sequence,
                })));
            }
            Action::Send(text) => {
                let text = String::<TEXT_LIMIT>::try_from(text).unwrap();
                if self.status.radio == Radio::Loopback {
                    self.ui.update(Event::SendResult { accepted: true });
                    self.ui.update(Event::Incoming {
                        from: "Loopback",
                        text: &text,
                    });
                } else {
                    let result = self
                        .link
                        .as_mut()
                        .ok_or(Error::Offline)
                        .and_then(|link| link.enqueue(link.destination, &text));
                    self.ui.update(Event::SendResult {
                        accepted: result.is_ok(),
                    });
                    result?;
                }
            }
            Action::SendImage(pixels) => self
                .link
                .as_mut()
                .ok_or(Error::Offline)?
                .start_image(pixels)?,
            Action::RefreshMap => self.location.refresh(&mut self.ui, now_ms),
            Action::Record => return Ok(Some(Command::Record)),
            Action::Play => return Ok(Some(Command::Play)),
            Action::Stop => return Ok(Some(Command::Stop)),
        }
        Ok(None)
    }

    /// Keyboard text defaults to broadcast. Unicast requests a mesh ACK.
    pub fn text_peer(&mut self, peer: Option<u32>) -> Result<(), Error> {
        let link = self.link.as_mut().ok_or(Error::Offline)?;
        let to = peer.unwrap_or(BROADCAST);
        link.validate_destination(to)?;
        link.destination = to;
        Ok(())
    }

    pub fn phone_text(&mut self, to: u32, text: &str) -> Result<(), Error> {
        self.link.as_mut().ok_or(Error::Offline)?.enqueue(to, text)
    }

    /// Snapshot a note for the configured peer only on explicit user request.
    pub fn send_note(&mut self, now_ms: u64, note: &finch_voice::Note) -> Result<(), Error> {
        self.link
            .as_mut()
            .ok_or(Error::Offline)?
            .start_note(now_ms, note)
    }

    /// Collect the last send outcome before starting another note.
    pub fn take_note_result(&mut self) -> Option<NoteResult> {
        self.link.as_mut()?.notes()?.result.take()
    }

    /// Collect a complete note once. Playback requires a separate user action.
    pub fn take_received_note(&mut self) -> Option<finch_voice::Note> {
        self.link.as_mut()?.notes()?.rx.take()
    }

    pub fn receive(&mut self, now_ms: u64, raw: &[u8]) -> Result<Reception, Error> {
        self.link.as_mut().ok_or(Error::Offline)?.receive(
            now_ms,
            raw,
            &mut self.ui,
            &mut self.location,
        )
    }

    /// Advance expirations even while offline. Dispatch at most one frame per call.
    pub fn poll(&mut self, now_ms: u64) -> Result<Option<Output>, Error> {
        self.location.tick(&mut self.ui, now_ms);
        self.tick_aircraft(now_ms);
        let Some(link) = &mut self.link else {
            return Ok(None);
        };
        link.expire(now_ms);
        if self.pending.is_some() || now_ms < self.next_tx {
            return Ok(None);
        }
        let output = link.poll(
            now_ms,
            &mut self.location,
            self.ui.settings().share_position,
        )?;
        if let Some(Output::Transmit(frame)) = &output {
            self.next_tx = now_ms.saturating_add(10 * airtime_ms(frame));
        }
        Ok(output)
    }
}
