#![no_std]
#![forbid(unsafe_code)]

use core::pin::pin;
use embassy_futures::select::{Either, select};
use embassy_time::{Instant, Timer};
use embedded_storage::nor_flash::NorFlash;
use finch_mesh::{Channel, Error::IdsExhausted};
use finch_provision::{Error as ProvisionError, Provision, Settings};
pub use finch_radio::{Clock, Region};
use finch_radio::{Error as RadioError, Packet};
use finch_runtime::{App, Command, Error as AppError, Output, Reception, Save};
use finch_ui::Key;

#[cfg(target_arch = "xtensa")]
mod cardputer;
#[cfg(target_arch = "xtensa")]
pub use cardputer::{Cap, Pins, gnss_task, receiver};

mod gnss;
pub use gnss::Ingress;

const UI_TICK_MS: u64 = 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Storage(ProvisionError<E>),
    Radio(RadioError),
    App(AppError),
}

/// A reset must abort any operation. Dropping an incomplete operation must
/// also hold the chip in reset, as finch_radio::cardputer::Cap does.
#[allow(async_fn_in_trait)]
pub trait Radio {
    fn reset(&mut self) -> Result<(), RadioError>;
    async fn init(&mut self, region: Region, clock: Clock) -> Result<(), RadioError>;
    async fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError>;
    async fn receive(&mut self, bytes: &mut [u8; 255]) -> Result<Packet, RadioError>;
}

#[derive(PartialEq, Eq)]
enum State {
    Offline,
    Connected,
    StorageFault,
}

pub struct Session<'a, F> {
    app: App,
    provision: Option<Provision<'a, F>>,
    state: State,
    defer_saves: bool,
    pending: Option<Save>,
}

impl<F: NorFlash> Session<'_, F> {
    /// For display, phone, GNSS and media. Route keys through Session::key.
    /// Only Board drives the radio lifecycle, receive and poll.
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    pub fn ui(&self) -> &finch_ui::Ui {
        self.app.ui()
    }

    pub fn settings(&self) -> Settings {
        self.provision
            .as_ref()
            .map(Provision::settings)
            .unwrap_or_default()
    }

    pub fn connected(&self) -> bool {
        self.state == State::Connected
    }

    /// Revoke RF permission. During service this aborts the current operation.
    pub fn disconnect(&mut self) {
        self.pending = None;
        self.app.radio_off(self.state == State::StorageFault);
        if self.connected() {
            self.state = State::Offline;
        }
    }

    pub fn saving(&self) -> bool {
        self.pending.is_some()
    }

    pub fn key(&mut self, key: Key) -> Result<Option<Command>, Error<F::Error>> {
        if self.saving() {
            return Err(Error::App(AppError::Busy));
        }
        match self.app.key(now(), key) {
            Ok(Some(Command::Persist(save))) if self.defer_saves => {
                if self.connected() && save.settings.region != self.ui().settings().region {
                    self.state = State::Offline;
                }
                self.pending = Some(save);
                Ok(None)
            }
            Ok(Some(Command::Persist(save))) => {
                self.persist(save)?;
                Ok(None)
            }
            Ok(other) => Ok(other),
            Err(error) => Err(self.app_error(error)),
        }
    }

    fn app_error(&mut self, error: AppError) -> Error<F::Error> {
        if error == AppError::Mesh(IdsExhausted) {
            self.disconnect();
        }
        Error::App(error)
    }

    fn finish_save(&mut self) -> Result<(), Error<F::Error>> {
        if let Some(save) = self.pending.take() {
            self.persist(save)?;
        }
        Ok(())
    }

    fn persist(&mut self, request: Save) -> Result<(), Error<F::Error>> {
        let old = self.settings();
        let region = match request.settings.region {
            Some("EU_868") => Some(Region::Eu868),
            Some("US") => Some(Region::Us),
            None => None,
            Some(_) => {
                self.app.persisted(request, false);
                self.disconnect();
                return Err(Error::App(AppError::RegionMismatch));
            }
        };
        // App::key already disconnected the link on a region change. Calling
        // radio_off again here would cancel its pending settings request.
        if old.region != region && self.connected() {
            self.state = State::Offline;
        }
        let settings = Settings::new(region, old.clock, request.settings.brightness);
        let result = match settings {
            Some(settings) => self.save(settings),
            None => Err(self.storage_fault(ProvisionError::InvalidSettings)),
        };
        self.app.persisted(request, result.is_ok());
        if result.is_err() {
            self.app.radio_off(true);
        }
        result
    }

    fn save(&mut self, settings: Settings) -> Result<(), Error<F::Error>> {
        if self.state == State::StorageFault {
            return Err(Error::Storage(ProvisionError::Disabled));
        }
        if settings != self.settings() {
            self.provision
                .as_mut()
                .ok_or(Error::Storage(ProvisionError::Disabled))?
                .save(settings)
                .map_err(|e| self.storage_fault(e))?;
        }
        Ok(())
    }

    fn storage_fault(&mut self, error: ProvisionError<F::Error>) -> Error<F::Error> {
        self.state = State::StorageFault;
        Error::Storage(error)
    }
}

pub struct Board<'a, F, R: Radio> {
    session: Session<'a, F>,
    radio: R,
}

impl<F, R: Radio> Drop for Board<'_, F, R> {
    fn drop(&mut self) {
        let _ = self.radio.reset();
    }
}

impl<'a, F: NorFlash, R: Radio> Board<'a, F, R> {
    /// Without storage, keep local loopback available and reject saves and RF grants.
    #[inline(always)]
    pub fn new(
        mut radio: R,
        provision: impl Into<Option<Provision<'a, F>>>,
    ) -> Result<Self, Error<F::Error>> {
        let provision = provision.into();
        radio.reset().map_err(Error::Radio)?;
        let settings = provision
            .as_ref()
            .map(Provision::settings)
            .unwrap_or_default();
        let mut board = Self {
            radio,
            session: Session {
                app: App::new(finch_ui::Settings {
                    region: settings.region.map(|region| match region {
                        Region::Eu868 => "EU_868",
                        Region::Us => "US",
                    }),
                    brightness: settings.brightness(),
                    share_position: false,
                }),
                state: if provision.is_some() {
                    State::Offline
                } else {
                    State::StorageFault
                },
                provision,
                defer_saves: false,
                pending: None,
            },
        };
        if board.session.state == State::Offline {
            board.session.app.radio_off(false);
        }
        Ok(board)
    }

    /// Complete saves outside the callback and any in-flight radio operation.
    /// While Session::saving(), leave further keys queued. Service reports errors.
    pub fn defer_saves(&mut self) {
        self.session.defer_saves = true;
    }

    pub fn session(&self) -> &Session<'a, F> {
        &self.session
    }

    pub fn disconnect(&mut self) -> Result<(), Error<F::Error>> {
        self.session.disconnect();
        self.radio.reset().map_err(Error::Radio)
    }

    pub fn set_clock(&mut self, clock: Option<Clock>) -> Result<(), Error<F::Error>> {
        let mut settings = self.session.settings();
        if clock != settings.clock {
            self.disconnect()?;
            settings.clock = clock;
            self.session.save(settings)?;
        }
        Ok(())
    }

    /// Calling this method grants RF permission for this connection only.
    pub async fn connect(
        &mut self,
        local: u32,
        channel: Channel,
        image_peer: Option<u32>,
        relay: bool,
    ) -> Result<(), Error<F::Error>> {
        let s = &mut self.session;
        match s.state {
            State::Connected => return Err(Error::App(AppError::Busy)),
            State::StorageFault => return Err(Error::Storage(ProvisionError::Disabled)),
            State::Offline => {}
        }
        self.radio.reset().map_err(Error::Radio)?;
        let (region, clock) = s
            .settings()
            .radio()
            .ok_or(Error::Storage(ProvisionError::Disabled))?;
        let provision = s
            .provision
            .as_mut()
            .ok_or(Error::Storage(ProvisionError::Disabled))?;
        if provision.ids().is_none()
            && let Err(e) = provision.refill()
        {
            s.app.radio_off(true);
            return Err(s.storage_fault(e));
        }
        let ids = provision
            .take_ids()
            .ok_or(Error::Storage(ProvisionError::Disabled))?;
        if let Err(e) = self.radio.init(region, clock).await {
            self.radio.reset().map_err(Error::Radio)?;
            s.app.radio_off(true);
            return Err(Error::Radio(e));
        }
        if let Err(e) = s
            .app
            .connect(region, local, channel, ids, image_peer, relay)
        {
            self.disconnect()?;
            return Err(Error::App(e));
        }
        s.state = State::Connected;
        Ok(())
    }

    /// Run one dispatch or receive window. Keep tick short and nonblocking.
    /// The same radio future stays pinned while tick handles UI input.
    pub async fn service(
        &mut self,
        mut tick: impl AsyncFnMut(&mut Session<'a, F>),
    ) -> Result<Event, Error<F::Error>> {
        let connected = self.session.connected();
        tick(&mut self.session).await;
        if connected && !self.session.connected() {
            self.radio.reset().map_err(Error::Radio)?;
        }
        if let Err(error) = self.session.finish_save() {
            self.radio.reset().map_err(Error::Radio)?;
            return Err(error);
        }
        if !self.session.connected() {
            self.session.app.poll(now()).map_err(Error::App)?;
            Timer::after_millis(UI_TICK_MS).await;
            return Ok(Event::Idle);
        }
        let result = self.step(tick).await;
        if matches!(result, Err(Error::Radio(_))) {
            self.session.pending = None;
            self.session.state = State::Offline;
            self.session.app.radio_off(true);
            self.radio.reset().map_err(Error::Radio)?;
            return result;
        }
        let saved = self.session.finish_save();
        if !self.session.connected() {
            self.disconnect()?;
        }
        saved?;
        result
    }

    async fn step(
        &mut self,
        tick: impl AsyncFnMut(&mut Session<'a, F>),
    ) -> Result<Event, Error<F::Error>> {
        let s = &mut self.session;
        let output = s.app.poll(now()).map_err(|e| s.app_error(e))?;
        match output {
            Some(Output::Transmit(frame)) => {
                match wait(self.radio.send(frame.as_bytes()), s, tick, true).await {
                    Some(Ok(())) => Ok(Event::Sent),
                    Some(Err(e)) => Err(Error::Radio(e)),
                    None => Ok(Event::Idle),
                }
            }
            Some(event) => Ok(Event::Runtime(event)),
            None => {
                let mut buffer = [0; 255];
                match wait(self.radio.receive(&mut buffer), s, tick, false).await {
                    Some(Ok(packet)) => {
                        let Some(bytes) = buffer.get(..packet.len) else {
                            return Err(Error::Radio(RadioError::InvalidLength));
                        };
                        let rx = s.app.receive(now(), bytes).map_err(|e| s.app_error(e))?;
                        Ok(Event::Received(packet, rx))
                    }
                    Some(Err(
                        RadioError::Timeout | RadioError::Corrupt | RadioError::InvalidLength,
                    ))
                    | None => Ok(Event::Idle),
                    Some(Err(e)) => Err(Error::Radio(e)),
                }
            }
        }
    }
}

pub enum Event {
    Idle,
    Sent,
    Received(Packet, Reception),
    Runtime(Output),
}

fn now() -> u64 {
    Instant::now().as_millis()
}

async fn wait<'a, F: NorFlash, T>(
    operation: impl Future<Output = T>,
    session: &mut Session<'a, F>,
    mut tick: impl AsyncFnMut(&mut Session<'a, F>),
    transmitting: bool,
) -> Option<T> {
    let mut operation = pin!(operation);
    let sharing = session.app.ui().settings().share_position;
    loop {
        match select(Timer::after_millis(UI_TICK_MS), operation.as_mut()).await {
            Either::Second(result) => return Some(result),
            Either::First(_) => {
                tick(session).await;
                let consent = session.pending.as_ref().map_or_else(
                    || session.ui().settings().share_position,
                    |save| save.settings.share_position,
                );
                if session.connected() && transmitting && sharing && !consent {
                    // Drop the operation now. Service commits any pending save
                    // before radio_off clears the runtime's pending settings.
                    session.state = State::Offline;
                }
                if !session.connected() {
                    return None;
                }
            }
        }
    }
}
