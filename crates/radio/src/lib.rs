#![no_std]
//! Raw LongFast packets on the SX1262. See README.md for board and clock selection.

use embassy_time::{Duration, Timer, with_timeout};
use embedded_hal::digital::OutputPin;
use embedded_hal_async::{digital::Wait, spi::SpiBus};

#[cfg(target_arch = "xtensa")]
pub mod cardputer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Eu868,
    Us,
}

impl Region {
    pub const fn frequency_hz(self) -> u32 {
        match self {
            Self::Eu868 => 869_525_000,
            Self::Us => 906_875_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Tcxo1V8,
    Tcxo3V0,
    Crystal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub len: usize,
    /// Signed half-dBm units, e.g. -161 means -80.5 dBm.
    pub rssi_half_dbm: i16,
    /// Signed quarter-dB units.
    pub snr_quarter_db: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotInitialized,
    InvalidLength,
    InvalidTimeout,
    Spi,
    Pin,
    Readback,
    Device(u16),
    UnexpectedIrq(u16),
    Corrupt,
    /// The chip finished its receive or transmit window.
    Timeout,
    /// The host deadline expired. Call init again.
    Unresponsive,
}

const TX_DONE: u16 = 1;
const RX_DONE: u16 = 2;
const BAD_PACKET: u16 = 0x60; // HeaderErr | CrcErr
const TIMEOUT: u16 = 0x200;
const IRQ_MASK: u16 = TX_DONE | RX_DONE | BAD_PACKET | TIMEOUT;

pub struct Radio<S, O, I> {
    spi: S,
    nss: O,
    reset: O,
    busy: I,
    dio1: I,
    ready: bool,
}

// A cancelled SPI transfer can leave NSS asserted. Abort RF activity as well,
// even when an executor drops a future before its deadline.
struct Operation<'a, S, O: OutputPin, I>(&'a mut Radio<S, O, I>);

impl<S, O: OutputPin, I> Drop for Operation<'_, S, O, I> {
    fn drop(&mut self) {
        if !self.0.ready {
            let _ = self.0.reset.set_low();
            let _ = self.0.nss.set_high();
        }
    }
}

impl<S: SpiBus, O: OutputPin, I: Wait> Radio<S, O, I> {
    /// Supply an exclusive mode-0 SPI bus and idle-high NSS.
    pub fn new(spi: S, nss: O, reset: O, busy: I, dio1: I) -> Self {
        Self {
            spi,
            nss,
            reset,
            busy,
            dio1,
            ready: false,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Disable transmission and hold NRESET low until the next init.
    pub fn reset(&mut self) -> Result<(), Error> {
        self.ready = false;
        self.reset.set_low().map_err(|_| Error::Pin)?;
        self.nss.set_high().map_err(|_| Error::Pin)
    }

    /// Hard reset, configure LongFast at nominal +14 dBm and verify the radio.
    pub async fn init(&mut self, region: Region, clock: Clock) -> Result<(), Error> {
        self.reset()?;
        let op = Operation(self);
        with_timeout(Duration::from_millis(250), op.0.configure(region, clock))
            .await
            .map_err(|_| Error::Unresponsive)??;
        op.0.ready = true;
        Ok(())
    }

    async fn configure(&mut self, region: Region, clock: Clock) -> Result<(), Error> {
        Timer::after_millis(1).await;
        self.reset.set_high().map_err(|_| Error::Pin)?;
        Timer::after_millis(5).await;
        self.write(&[0x80, 0]).await?; // STDBY_RC
        self.write(&[0x96, 1]).await?; // DC-DC
        self.write(&[0x9d, 1]).await?; // DIO2 controls RF switch
        self.write(&[0x07, 0, 0]).await?; // Clear startup oscillator errors
        if clock != Clock::Crystal {
            let voltage = if clock == Clock::Tcxo1V8 { 2 } else { 6 };
            self.write(&[0x97, voltage, 0, 1, 0x40]).await?; // DIO3, 5 ms
        }
        self.write(&[0x89, 0x7f]).await?; // Calibrate after oscillator setup
        let image = match region {
            Region::Eu868 => [0x98, 0xd7, 0xdb],
            Region::Us => [0x98, 0xe1, 0xe9],
        };
        self.write(&image).await?;
        self.write(&[0x8a, 1]).await?; // LoRa
        let pll = ((u64::from(region.frequency_hz()) << 25) + 16_000_000) / 32_000_000;
        let [a, b, c, d] = (pll as u32).to_be_bytes();
        self.write(&[0x86, a, b, c, d]).await?;
        self.write(&[0x8f, 0, 0]).await?; // FIFO bases
        self.write(&[0x8b, 11, 5, 1, 0]).await?; // SF11, 250 kHz, 4/5, LDRO off
        self.write(&[0x0d, 7, 0x40, 0x24, 0xb4]).await?; // Meshtastic 0x2b

        // SX1262 errata: PA clamp, non-500 kHz modulation and normal IQ.
        for (hi, lo, mask) in [(8, 0xd8, 0x1e), (8, 0x89, 4), (7, 0x36, 4)] {
            let [value] = self.read(&[0x1d, hi, lo, 0]).await?;
            self.write(&[0x0d, hi, lo, value | mask]).await?;
        }
        // Semtech +14 dBm PA operating point with a 200 us ramp.
        self.write(&[0x95, 2, 2, 0, 1]).await?;
        self.write(&[0x8e, 22, 4]).await?;
        let [hi, lo] = IRQ_MASK.to_be_bytes();
        self.write(&[0x08, hi, lo, hi, lo, 0, 0, 0, 0]).await?;
        let errors = u16::from_be_bytes(self.read(&[0x17, 0]).await?);
        if errors != 0 {
            return Err(Error::Device(errors));
        }
        if self.read::<2>(&[0x1d, 7, 0x40, 0]).await? != [0x24, 0xb4] {
            return Err(Error::Readback);
        }
        Ok(())
    }

    pub async fn send(&mut self, bytes: &[u8], timeout_ms: u32) -> Result<(), Error> {
        if bytes.is_empty() || bytes.len() > 255 {
            return Err(Error::InvalidLength);
        }
        self.run(timeout_ms, async |radio| {
            radio.packet_params(bytes.len() as u8).await?;
            radio.command(&[0x0e, 0], bytes, &mut []).await?;
            radio.wait_done(0x83, timeout_ms, TX_DONE).await
        })
        .await
    }

    pub async fn receive(&mut self, buffer: &mut [u8], timeout_ms: u32) -> Result<Packet, Error> {
        if buffer.is_empty() {
            return Err(Error::InvalidLength);
        }
        self.run(timeout_ms, async |radio| {
            radio.packet_params(255).await?;
            radio.wait_done(0x82, timeout_ms, RX_DONE).await?;
            let [size, offset] = radio.read(&[0x13, 0]).await?;
            let len = usize::from(size);
            if len == 0 || len > buffer.len() {
                return Err(Error::InvalidLength);
            }
            let [rssi, snr, _] = radio.read(&[0x14, 0]).await?;
            radio
                .command(&[0x1e, offset, 0], &[], &mut buffer[..len])
                .await?;
            Ok(Packet {
                len,
                rssi_half_dbm: -i16::from(rssi),
                snr_quarter_db: snr as i8,
            })
        })
        .await
    }

    async fn run<T>(
        &mut self,
        timeout_ms: u32,
        action: impl AsyncFnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if !self.ready {
            return Err(Error::NotInitialized);
        }
        // 24-bit 64 kHz counter. Zero disables timeout and 0xffffff is continuous RX.
        if !(1..=0x00ff_ffff / 64).contains(&timeout_ms) {
            return Err(Error::InvalidTimeout);
        }
        self.ready = false;
        let op = Operation(self);
        let deadline = Duration::from_millis(u64::from(timeout_ms) + 50);
        let result = with_timeout(deadline, action(op.0))
            .await
            .map_err(|_| Error::Unresponsive)?;
        op.0.ready = matches!(
            result,
            Ok(_) | Err(Error::Timeout | Error::Corrupt | Error::InvalidLength)
        );
        result
    }

    async fn packet_params(&mut self, len: u8) -> Result<(), Error> {
        // Explicit header, CRC enabled, normal IQ and a 16-symbol preamble.
        self.write(&[0x8c, 0, 16, 0, len, 1, 0]).await
    }

    async fn wait_done(
        &mut self,
        command: u8,
        timeout_ms: u32,
        expected: u16,
    ) -> Result<(), Error> {
        self.write(&[0x02, 0xff, 0xff]).await?;
        let [_, a, b, c] = (timeout_ms * 64).to_be_bytes();
        self.write(&[command, a, b, c]).await?;
        self.dio1.wait_for_high().await.map_err(|_| Error::Pin)?;
        let irq = u16::from_be_bytes(self.read(&[0x12, 0]).await?);
        self.write(&[0x80, 0]).await?;
        self.write(&[0x02, 0xff, 0xff]).await?;
        if irq & TIMEOUT != 0 {
            Err(Error::Timeout)
        } else if irq & BAD_PACKET != 0 {
            Err(Error::Corrupt)
        } else if irq != expected {
            Err(Error::UnexpectedIrq(irq))
        } else {
            Ok(())
        }
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.command(bytes, &[], &mut []).await
    }

    async fn read<const N: usize>(&mut self, header: &[u8]) -> Result<[u8; N], Error> {
        let mut data = [0; N];
        self.command(header, &[], &mut data).await?;
        Ok(data)
    }

    async fn command(&mut self, header: &[u8], tx: &[u8], rx: &mut [u8]) -> Result<(), Error> {
        self.busy.wait_for_low().await.map_err(|_| Error::Pin)?;
        self.nss.set_low().map_err(|_| Error::Pin)?;
        self.spi.write(header).await.map_err(|_| Error::Spi)?;
        if !tx.is_empty() {
            self.spi.write(tx).await.map_err(|_| Error::Spi)?;
        }
        if !rx.is_empty() {
            self.spi.read(rx).await.map_err(|_| Error::Spi)?;
        }
        self.spi.flush().await.map_err(|_| Error::Spi)?;
        self.nss.set_high().map_err(|_| Error::Pin)?;
        // BUSY can rise up to 600 ns after NSS on a write.
        if rx.is_empty() {
            Timer::after_micros(1).await;
        }
        Ok(())
    }
}
