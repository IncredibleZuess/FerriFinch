use embassy_futures::block_on;
use embedded_hal::digital::{self, OutputPin};
use embedded_hal_async::{
    digital::Wait,
    spi::{self, SpiBus},
};
use finch_radio::{Clock, Error, Packet, Radio, Region};
use std::{cell::RefCell, convert::Infallible, future::pending, rc::Rc};

#[derive(Default)]
struct Chip {
    frames: Vec<Vec<u8>>,
    selected: bool,
    reset_low: bool,
    busy: bool,
    missing_irq: bool,
    stuck_spi: bool,
    irq: u16,
    errors: u16,
    disconnected: bool,
    sync: [u8; 2],
}

type State = Rc<RefCell<Chip>>;
struct Bus(State);
enum Pin {
    Nss(State),
    Reset(State),
    Busy(State),
    Dio1(State),
}

fn setup() -> (Radio<Bus, Pin, Pin>, State) {
    let state = State::default();
    (
        Radio::new(
            Bus(state.clone()),
            Pin::Nss(state.clone()),
            Pin::Reset(state.clone()),
            Pin::Busy(state.clone()),
            Pin::Dio1(state.clone()),
        ),
        state,
    )
}

impl digital::ErrorType for Pin {
    type Error = Infallible;
}

impl OutputPin for Pin {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        match self {
            Self::Nss(state) => {
                let mut c = state.borrow_mut();
                assert!(!c.selected && !c.busy && !c.reset_low);
                c.selected = true;
                c.frames.push(vec![]);
            }
            Self::Reset(state) => state.borrow_mut().reset_low = true,
            _ => unreachable!(),
        }
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Self::Error> {
        match self {
            Self::Nss(state) => state.borrow_mut().selected = false,
            Self::Reset(state) => state.borrow_mut().reset_low = false,
            _ => unreachable!(),
        }
        Ok(())
    }
}

impl Wait for Pin {
    async fn wait_for_low(&mut self) -> Result<(), Self::Error> {
        let Self::Busy(state) = self else {
            unreachable!()
        };
        if state.borrow().busy {
            pending().await
        } else {
            Ok(())
        }
    }
    async fn wait_for_high(&mut self) -> Result<(), Self::Error> {
        let Self::Dio1(state) = self else {
            unreachable!()
        };
        if state.borrow().missing_irq {
            pending().await
        } else {
            Ok(())
        }
    }
    async fn wait_for_rising_edge(&mut self) -> Result<(), Self::Error> {
        unreachable!()
    }
    async fn wait_for_falling_edge(&mut self) -> Result<(), Self::Error> {
        unreachable!()
    }
    async fn wait_for_any_edge(&mut self) -> Result<(), Self::Error> {
        unreachable!()
    }
}

impl spi::ErrorType for Bus {
    type Error = Infallible;
}

impl SpiBus for Bus {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        if self.0.borrow().stuck_spi {
            pending::<()>().await
        }
        let mut c = self.0.borrow_mut();
        assert!(c.selected);
        c.frames.last_mut().unwrap().extend_from_slice(bytes);
        if let [0x0d, 7, 0x40, a, b] = bytes {
            c.sync = [*a, *b];
        }
        Ok(())
    }
    async fn read(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> {
        let c = self.0.borrow();
        assert!(c.selected);
        if c.disconnected {
            bytes.fill(0);
            return Ok(());
        }
        match c.frames.last().unwrap().as_slice() {
            [0x1d, 7, 0x40, 0] => bytes.copy_from_slice(&c.sync),
            [0x1d, _, _, 0] => bytes.copy_from_slice(&[0x80]),
            [0x17, 0] => bytes.copy_from_slice(&c.errors.to_be_bytes()),
            [0x12, 0] => bytes.copy_from_slice(&c.irq.to_be_bytes()),
            [0x13, 0] => bytes.copy_from_slice(&[3, 42]),
            [0x14, 0] => bytes.copy_from_slice(&[161, 0xf7, 180]),
            [0x1e, 42, 0] => bytes.copy_from_slice(&[1, 0, 255]),
            other => panic!("unexpected SPI read {other:x?}"),
        }
        Ok(())
    }
    async fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    async fn transfer(&mut self, _: &mut [u8], _: &[u8]) -> Result<(), Self::Error> {
        unreachable!()
    }
    async fn transfer_in_place(&mut self, _: &mut [u8]) -> Result<(), Self::Error> {
        unreachable!()
    }
}

#[test]
fn longfast_and_explicit_region_gate_tx() {
    block_on(async {
        let (mut radio, chip) = setup();
        assert_eq!(radio.send(b"abc", 1000).await, Err(Error::NotInitialized));
        assert!(chip.borrow().frames.is_empty());
        radio.init(Region::Eu868, Clock::Tcxo1V8).await.unwrap();
        assert!(!chip.borrow().frames.iter().any(|f| f[0] == 0x83));
        chip.borrow_mut().irq = 1;
        radio.send(b"abc", 1000).await.unwrap();
        radio.reset().unwrap();
        assert!(chip.borrow().reset_low);
        assert_eq!(radio.send(b"abc", 1000).await, Err(Error::NotInitialized));
        let c = chip.borrow();
        for frame in [
            vec![0x9d, 1],
            vec![0x97, 2, 0, 1, 64],
            vec![0x98, 0xd7, 0xdb],
            vec![0x86, 0x36, 0x58, 0x66, 0x66],
            vec![0x8b, 11, 5, 1, 0],
            vec![0x0d, 7, 0x40, 0x24, 0xb4],
            vec![0x0d, 8, 0xd8, 0x9e],
            vec![0x08, 2, 0x63, 2, 0x63, 0, 0, 0, 0],
            vec![0x8c, 0, 16, 0, 3, 1, 0],
            vec![0x0e, 0, 97, 98, 99],
            vec![0x83, 0, 0xfa, 0],
        ] {
            assert!(c.frames.contains(&frame), "missing {frame:x?}");
        }
        assert_eq!(c.frames.iter().filter(|f| f[0] == 0x83).count(), 1);
    });
}

#[test]
fn rx_reports_signed_quality_and_uses_fifo_offset() {
    block_on(async {
        let (mut radio, chip) = setup();
        radio.init(Region::Us, Clock::Tcxo3V0).await.unwrap();
        let mut buf = [77; 4];
        chip.borrow_mut().irq = 2;
        assert_eq!(
            radio.receive(&mut buf, 500).await,
            Ok(Packet {
                len: 3,
                rssi_half_dbm: -161,
                snr_quarter_db: -9
            })
        );
        assert_eq!(buf, [1, 0, 255, 77]);
        let c = chip.borrow();
        assert!(c.frames.contains(&vec![0x86, 0x38, 0xae, 0, 0]));
        assert!(c.frames.contains(&vec![0x98, 0xe1, 0xe9]));
        assert!(c.frames.contains(&vec![0x97, 6, 0, 1, 64]));
        assert!(c.frames.contains(&vec![0x82, 0, 0x7d, 0]));
    });
}

#[test]
fn bad_packets_and_chip_timeouts_leave_receiver_usable() {
    block_on(async {
        let (mut radio, chip) = setup();
        radio.init(Region::Us, Clock::Crystal).await.unwrap();
        assert!(!chip.borrow().frames.iter().any(|f| f[0] == 0x97));
        let mut buf = [0; 3];
        for (irq, err) in [
            (0x42, Error::Corrupt),
            (0x20, Error::Corrupt),
            (0x200, Error::Timeout),
        ] {
            chip.borrow_mut().irq = irq;
            assert_eq!(radio.receive(&mut buf, 100).await, Err(err));
            assert_eq!(buf, [0; 3]);
        }
        chip.borrow_mut().irq = 2;
        assert_eq!(
            radio.receive(&mut buf[..2], 100).await,
            Err(Error::InvalidLength)
        );
        radio.receive(&mut buf, 100).await.unwrap();
        assert_eq!(buf, [1, 0, 255]);
    });
}

#[test]
fn reject_unbounded_windows_and_bad_lengths_before_spi() {
    block_on(async {
        let (mut radio, chip) = setup();
        radio.init(Region::Us, Clock::Tcxo1V8).await.unwrap();
        chip.borrow_mut().frames.clear();
        for t in [0, 262144, u32::MAX] {
            assert_eq!(radio.send(b"x", t).await, Err(Error::InvalidTimeout));
            assert_eq!(
                radio.receive(&mut [0; 3], t).await,
                Err(Error::InvalidTimeout)
            );
        }
        assert_eq!(radio.send(&[], 1).await, Err(Error::InvalidLength));
        assert_eq!(radio.send(&[0; 256], 1).await, Err(Error::InvalidLength));
        assert!(chip.borrow().frames.is_empty());
        chip.borrow_mut().irq = 1;
        radio.send(&[0; 255], 262143).await.unwrap();
        assert!(chip.borrow().frames.contains(&vec![0x83, 0xff, 0xff, 0xc0]));
    });
}

#[test]
fn failed_calibration_disarms_previous_region() {
    block_on(async {
        let (mut radio, chip) = setup();
        radio.init(Region::Eu868, Clock::Tcxo1V8).await.unwrap();
        chip.borrow_mut().errors = 0x20;
        assert_eq!(
            radio.init(Region::Us, Clock::Tcxo1V8).await,
            Err(Error::Device(0x20))
        );
        assert_eq!(radio.send(b"x", 1).await, Err(Error::NotInitialized));
        assert!(chip.borrow().reset_low);
    });
}

#[test]
fn stuck_busy_spi_or_dio1_aborts_then_allows_reinit() {
    block_on(async {
        let (mut radio, chip) = setup();
        chip.borrow_mut().busy = true;
        assert_eq!(
            radio.init(Region::Eu868, Clock::Tcxo1V8).await,
            Err(Error::Unresponsive)
        );
        assert!(chip.borrow().reset_low);
        chip.borrow_mut().busy = false;
        for stuck_spi in [true, false] {
            radio.init(Region::Eu868, Clock::Tcxo1V8).await.unwrap();
            chip.borrow_mut().stuck_spi = stuck_spi;
            chip.borrow_mut().missing_irq = !stuck_spi;
            assert_eq!(radio.send(b"x", 1).await, Err(Error::Unresponsive));
            assert!(chip.borrow().reset_low);
            assert!(!chip.borrow().selected);
            assert_eq!(radio.send(b"x", 1).await, Err(Error::NotInitialized));
            chip.borrow_mut().stuck_spi = false;
        }
        chip.borrow_mut().missing_irq = false;
        radio.init(Region::Eu868, Clock::Tcxo1V8).await.unwrap();
        chip.borrow_mut().irq = 1;
        radio.send(b"x", 1000).await.unwrap();
    });
}

#[test]
fn all_zero_miso_cannot_enable_tx() {
    block_on(async {
        let (mut radio, chip) = setup();
        chip.borrow_mut().disconnected = true;
        assert_eq!(
            radio.init(Region::Us, Clock::Tcxo1V8).await,
            Err(Error::Readback)
        );
        assert!(!radio.is_ready());
        assert_eq!(radio.send(b"x", 1).await, Err(Error::NotInitialized));
    });
}

#[test]
fn cancelling_a_transfer_releases_nss_and_disarms_tx() {
    use std::task::{Context, Waker};
    let (mut radio, chip) = setup();
    block_on(radio.init(Region::Us, Clock::Tcxo1V8)).unwrap();
    chip.borrow_mut().stuck_spi = true;
    {
        let mut tx = std::pin::pin!(radio.send(b"x", 1000));
        assert!(
            tx.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert!(chip.borrow().selected);
    }
    assert!(!chip.borrow().selected);
    assert!(chip.borrow().reset_low);
    assert!(!radio.is_ready());
}
