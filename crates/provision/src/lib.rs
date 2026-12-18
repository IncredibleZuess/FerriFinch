#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

use embedded_storage::nor_flash::NorFlash;
use finch_mesh::PacketIds;
pub use finch_radio::{Clock, Region};
pub use finch_store::Store;
#[cfg(target_arch = "xtensa")]
pub use finch_store::open_esp32s3;

const SCHEMA: u16 = 1;
pub const BATCH: u32 = 256;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Store(finch_store::Error<E>),
    InvalidSettings,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub region: Option<Region>,
    pub clock: Option<Clock>,
    brightness: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            region: None,
            clock: None,
            brightness: 70,
        }
    }
}

impl Settings {
    pub fn new(region: Option<Region>, clock: Option<Clock>, brightness: u8) -> Option<Self> {
        (10..=100).contains(&brightness).then_some(Self {
            region,
            clock,
            brightness,
        })
    }

    pub fn brightness(self) -> u8 {
        self.brightness
    }

    pub fn radio(self) -> Option<(Region, Clock)> {
        self.region.zip(self.clock)
    }

    fn encode(self) -> [u8; 3] {
        let region = match self.region {
            None => 0,
            Some(Region::Eu868) => 1,
            Some(Region::Us) => 2,
        };
        let clock = match self.clock {
            None => 0,
            Some(Clock::Crystal) => 1,
            Some(Clock::Tcxo1V8) => 2,
            Some(Clock::Tcxo3V0) => 3,
        };
        [region, clock, self.brightness]
    }

    fn decode(data: &[u8]) -> Option<Self> {
        let &[region, clock, brightness] = data else {
            return None;
        };
        let region = match region {
            0 => None,
            1 => Some(Region::Eu868),
            2 => Some(Region::Us),
            _ => return None,
        };
        let clock = match clock {
            0 => None,
            1 => Some(Clock::Crystal),
            2 => Some(Clock::Tcxo1V8),
            3 => Some(Clock::Tcxo3V0),
            _ => return None,
        };
        Self::new(region, clock, brightness)
    }
}

/// One owner for all channels and ACKs. Drop and boot again after a storage error.
pub struct Provision<'a, F> {
    store: &'a mut Store<F>,
    settings: Settings,
    ids: Option<PacketIds>,
    /// Permission for this session only. Never written to flash.
    pub share_position: bool,
}

impl<'a, F: NorFlash> Provision<'a, F> {
    pub fn boot(store: &'a mut Store<F>) -> Result<Self, Error<F::Error>> {
        let settings = match store.load().map_err(Error::Store)?.settings() {
            None => Settings::default(),
            Some((SCHEMA, data)) => Settings::decode(data).ok_or(Error::InvalidSettings)?,
            Some(_) => return Err(Error::InvalidSettings),
        };
        let mut session = Self {
            store,
            settings,
            ids: None,
            share_position: false,
        };
        if settings.radio().is_some() {
            session.refill()?;
        }
        Ok(session)
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn ids(&mut self) -> Option<&mut PacketIds> {
        self.ids.as_mut()
    }

    /// Transfer the remaining range to an owning router such as finch_runtime::App.
    /// Call refill before reconnecting if no new batch is available.
    pub fn take_ids(&mut self) -> Option<PacketIds> {
        self.ids.take()
    }

    /// Commit changes before enabling the first batch. Disable on an uncertain write.
    pub fn save(&mut self, settings: Settings) -> Result<(), Error<F::Error>> {
        self.store
            .save(SCHEMA, &settings.encode())
            .map_err(|e| self.disable(e))?;
        self.settings = settings;
        if settings.radio().is_none() {
            self.ids = None;
        } else if self.ids.is_none() {
            self.refill()?;
        }
        Ok(())
    }

    /// Discard the previous batch, even on failure. Retry the mesh operation
    /// that returned IdsExhausted only after this succeeds.
    pub fn refill(&mut self) -> Result<(), Error<F::Error>> {
        self.settings.radio().ok_or(Error::Disabled)?;
        let range = self.store.reserve(BATCH).map_err(|e| self.disable(e))?;
        let ids = PacketIds::reserved(*range.start() - 1, BATCH)
            .map_err(|_| self.disable(finch_store::Error::Exhausted))?;
        self.ids = Some(ids);
        Ok(())
    }

    fn disable(&mut self, error: finch_store::Error<F::Error>) -> Error<F::Error> {
        self.ids = None;
        self.settings = Settings::default();
        self.share_position = false;
        Error::Store(error)
    }
}
