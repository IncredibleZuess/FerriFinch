//! Cardputer-Adv wiring. SPI3 and both chip selects belong to this adapter.
use super::{Clock, Error, Packet, Radio, Region};
use esp_hal::{
    Async,
    gpio::{Input, InputConfig, Level, Output, OutputConfig},
    peripherals::{GPIO3, GPIO4, GPIO5, GPIO6, GPIO12, GPIO14, GPIO39, GPIO40, SPI3},
    spi::{
        Mode,
        master::{Config, Spi},
    },
    time::Rate,
};

pub struct Pins {
    pub spi: SPI3<'static>,
    pub sck: GPIO40<'static>,
    pub miso: GPIO39<'static>,
    pub mosi: GPIO14<'static>,
    pub nss: GPIO5<'static>,
    pub reset: GPIO3<'static>,
    pub busy: GPIO6<'static>,
    pub dio1: GPIO4<'static>,
    pub sd_cs: GPIO12<'static>,
}

pub struct Cap {
    radio: Radio<Spi<'static, Async>, Output<'static>, Input<'static>>,
    _sd_cs: Output<'static>,
}

impl Cap {
    pub fn new(p: Pins) -> Result<Self, Error> {
        let sd_cs = Output::new(p.sd_cs, Level::High, OutputConfig::default());
        let nss = Output::new(p.nss, Level::High, OutputConfig::default());
        let reset = Output::new(p.reset, Level::Low, OutputConfig::default());
        let busy = Input::new(p.busy, InputConfig::default());
        let dio1 = Input::new(p.dio1, InputConfig::default());
        let config = Config::default()
            .with_mode(Mode::_0)
            .with_frequency(Rate::from_mhz(4));
        let spi = Spi::new(p.spi, config)
            .map_err(|_| Error::Spi)?
            .with_sck(p.sck)
            .with_miso(p.miso)
            .with_mosi(p.mosi)
            .into_async();
        Ok(Self {
            radio: Radio::new(spi, nss, reset, busy, dio1),
            _sd_cs: sd_cs,
        })
    }

    pub async fn init(&mut self, region: Region, clock: Clock) -> Result<(), Error> {
        self.radio.init(region, clock).await
    }

    pub fn is_ready(&self) -> bool {
        self.radio.is_ready()
    }

    pub fn reset(&mut self) -> Result<(), Error> {
        self.radio.reset()
    }

    pub async fn send(&mut self, bytes: &[u8], timeout_ms: u32) -> Result<(), Error> {
        self.radio.send(bytes, timeout_ms).await
    }

    pub async fn receive(&mut self, buffer: &mut [u8], timeout_ms: u32) -> Result<Packet, Error> {
        self.radio.receive(buffer, timeout_ms).await
    }
}
