#[path = "../../provision/tests/support/mod.rs"]
mod support;

use embassy_time::{Duration, MockDriver, Timer};
use finch_cap::{Board, Clock, Error, Event, Ingress, Radio, Region};
use finch_mesh::{BROADCAST, Channel, Header, MAX_DATA, Message};
use finch_provision::{BATCH, Error as ProvisionError, Provision, Settings, Store};
use finch_radio::{Error as RadioError, Packet};
use finch_runtime::Error as AppError;
use finch_ui::Key::*;
use std::{
    cell::{Cell, RefCell},
    pin::pin,
    sync::Mutex,
    task::{Context, Poll, Waker},
};
use support::Flash;

const FIX: &[u8] = b"$GNGGA,123519,2612.0000,S,02802.4000,E,1,08,0.9,545.4,M,46.9,M,,*4D\r\n";

static CLOCK: Mutex<()> = Mutex::new(());

fn advance(ms: u64) {
    MockDriver::get().advance(Duration::from_millis(ms));
}

fn run<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    for _ in 0..200 {
        if let Poll::Ready(value) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        advance(10);
    }
    panic!("service failed to return");
}

#[derive(Default)]
struct Chip {
    ready: Cell<Option<(Region, Clock)>>,
    starts: Cell<usize>,
    error: Cell<Option<RadioError>>,
    sent: RefCell<Vec<Vec<u8>>>,
    incoming: RefCell<Option<Vec<u8>>>,
    delay: Cell<u64>,
}

impl Radio for &Chip {
    fn reset(&mut self) -> Result<(), RadioError> {
        self.ready.set(None);
        Ok(())
    }

    async fn init(&mut self, region: Region, clock: Clock) -> Result<(), RadioError> {
        self.starts.set(self.starts.get() + 1);
        self.ready.set(Some((region, clock)));
        self.error.take().map_or(Ok(()), Err)
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        assert!(self.ready.get().is_some());
        Timer::after_millis(self.delay.get()).await;
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.sent.borrow_mut().push(bytes.to_vec());
        Ok(())
    }

    async fn receive(&mut self, bytes: &mut [u8; 255]) -> Result<Packet, RadioError> {
        assert!(self.ready.get().is_some());
        Timer::after_millis(self.delay.get()).await;
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        let data = self.incoming.take().ok_or(RadioError::Timeout)?;
        bytes[..data.len()].copy_from_slice(&data);
        Ok(Packet {
            len: data.len(),
            rssi_half_dbm: -140,
            snr_quarter_db: 12,
        })
    }
}

fn channel() -> Channel {
    Channel::new("fixture", &[42; 16]).unwrap()
}

type TestBoard<'a, 'b, 'c> = Board<'a, &'b mut Flash<'c>, &'a Chip>;

fn configured<'a, 'b, 'c>(
    chip: &'a Chip,
    store: &'a mut Store<&'b mut Flash<'c>>,
) -> TestBoard<'a, 'b, 'c> {
    let mut provision = Provision::boot(store).unwrap();
    provision
        .save(Settings::new(Some(Region::Us), Some(Clock::Crystal), 80).unwrap())
        .unwrap();
    let mut board = Board::new(chip, provision).unwrap();
    run(board.connect(1, channel(), Some(2), false)).unwrap();
    board
}

fn send(board: &mut TestBoard<'_, '_, '_>) {
    advance(30_000);
    let event =
        run(board.service(async |s| s.app().phone_text(BROADCAST, "test").unwrap())).unwrap();
    assert!(matches!(event, Event::Sent));
}

#[test]
fn settings_require_both_choices_and_explicit_permission_on_each_boot() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    assert_eq!(
        run(board.connect(1, channel(), None, false)),
        Err(Error::Storage(ProvisionError::Disabled))
    );
    run(board.service(async |s| {
        for k in [Tab, Right, Down, Down, Right, Enter] {
            s.key(k).unwrap();
        }
    }))
    .unwrap();
    assert_eq!(board.session().ui().settings().brightness, 80);
    assert_eq!(
        run(board.connect(1, channel(), None, false)),
        Err(Error::Storage(ProvisionError::Disabled))
    );
    board.set_clock(Some(Clock::Tcxo3V0)).unwrap();
    assert_eq!(chip.starts.get(), 0);
    run(board.connect(1, channel(), Some(2), false)).unwrap();
    assert_eq!(chip.ready.get(), Some((Region::Eu868, Clock::Tcxo3V0)));
    cut.set(Some(0));
    run(board.service(async |s| {
        for k in [Escape, Tab, Down, Right, Enter] {
            s.key(k).unwrap();
        }
    }))
    .unwrap();
    assert!(board.session().ui().settings().share_position);
    cut.set(None);
    drop(board);
    assert!(chip.ready.get().is_none());
    assert_eq!(
        store.load().unwrap().settings(),
        Some((1, [1, 3, 80].as_slice()))
    );
    let board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    assert!(!board.session().ui().settings().share_position);
    assert_eq!(board.session().ui().settings().region, Some("EU_868"));
    assert_eq!(board.session().settings().clock, Some(Clock::Tcxo3V0));
    assert!(!board.session().connected());
    assert_eq!(chip.starts.get(), 1);
}

#[test]
fn storage_failure_clears_pending_transmit_and_requires_reboot() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    cut.set(Some(0));
    run(board.service(async |s| {
        s.app().phone_text(BROADCAST, "blocked").unwrap();
        for k in [Tab, Down, Down, Right] {
            s.key(k).unwrap();
        }
        assert!(matches!(
            s.key(Enter),
            Err(Error::Storage(ProvisionError::Store(_)))
        ));
    }))
    .unwrap();
    cut.set(None);
    assert_eq!(board.session().ui().settings().brightness, 80);
    assert!(chip.ready.get().is_none());
    assert!(chip.sent.borrow().is_empty());
    assert!(run(board.connect(1, channel(), None, false)).is_err());
    assert_eq!(chip.starts.get(), 1);
}

#[test]
fn exhaustion_disconnect_and_reboot_skip_reserved_suffixes() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    {
        let mut store = Store::open(&mut flash).unwrap();
        let mut board = configured(&chip, &mut store);
        for _ in 0..BATCH {
            send(&mut board);
        }
        advance(30_000);
        assert!(matches!(
            run(board.service(async |s| s.app().phone_text(BROADCAST, "expired").unwrap())),
            Err(Error::App(AppError::Mesh(finch_mesh::Error::IdsExhausted)))
        ));
        assert!(chip.ready.get().is_none());
        for _ in 0..2 {
            run(board.connect(1, channel(), None, false)).unwrap();
            assert!(matches!(run(board.service(async |_| {})), Ok(Event::Idle)));
            send(&mut board);
            board.disconnect().unwrap();
        }
    }
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    run(board.connect(1, channel(), None, false)).unwrap();
    send(&mut board);
    let actual: Vec<_> = chip
        .sent
        .borrow()
        .iter()
        .map(|raw| Header::parse(raw).unwrap().0.id)
        .collect();
    assert_eq!(
        actual,
        (1..=BATCH)
            .chain([BATCH + 1, 2 * BATCH + 1, 3 * BATCH + 1])
            .collect::<Vec<_>>()
    );
}

#[test]
fn long_receive_services_ui_and_delivers_one_phone_message_with_quality() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    send(&mut board);
    board.disconnect().unwrap();
    run(board.connect(2, channel(), None, false)).unwrap();
    chip.incoming.replace(chip.sent.borrow_mut().pop());
    chip.delay.set(1000);
    let mut ticks = 0;
    let event = run(board.service(async |_| ticks += 1)).unwrap();
    assert!(ticks >= 40);
    let Event::Received(packet, rx) = event else {
        panic!()
    };
    assert_eq!(packet.rssi_half_dbm, -140);
    let (from, text) = rx.text.unwrap();
    assert_eq!((from, text.as_str()), (1, "test"));
    assert_eq!(board.session().ui().message(), Some(("!00000001", "test")));
}

#[test]
fn radio_faults_and_revocation_discard_unsent_work() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    for error in [RadioError::Timeout, RadioError::Corrupt] {
        chip.error.set(Some(error));
        assert!(matches!(run(board.service(async |_| {})), Ok(Event::Idle)));
        assert!(board.session().connected());
    }
    chip.error.set(Some(RadioError::Spi));
    assert!(matches!(
        run(board.service(async |_| {})),
        Err(Error::Radio(RadioError::Spi))
    ));
    assert!(chip.ready.get().is_none());
    chip.error.set(Some(RadioError::Readback));
    assert_eq!(
        run(board.connect(1, channel(), None, false)),
        Err(Error::Radio(RadioError::Readback))
    );
    assert!(chip.ready.get().is_none());
    run(board.connect(1, channel(), None, false)).unwrap();
    chip.error.set(Some(RadioError::Timeout));
    assert!(matches!(
        run(board.service(async |s| s.app().phone_text(BROADCAST, "fail").unwrap())),
        Err(Error::Radio(RadioError::Timeout))
    ));
    assert!(chip.ready.get().is_none());
    run(board.connect(1, channel(), None, false)).unwrap();
    advance(30_000);
    chip.delay.set(500);
    let mut first = true;
    run(board.service(async |s| {
        if first {
            s.app().phone_text(BROADCAST, "cancel").unwrap();
            first = false;
        } else {
            s.disconnect();
        }
    }))
    .unwrap();
    assert!(chip.ready.get().is_none());
    run(board.connect(1, channel(), None, false)).unwrap();
    advance(30_000);
    assert!(matches!(run(board.service(async |_| {})), Ok(Event::Idle)));
    assert!(chip.sent.borrow().is_empty());
}

#[test]
fn gnss_overflow_lost_fix_and_age_are_checked_at_dispatch() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    let ingress = Ingress::new();
    let now = || embassy_time::Instant::now().as_millis();
    ingress.push(now(), FIX);
    advance(12_000);
    assert!(matches!(
        run(board.service(async |s| {
            for k in [Tab, Down, Right, Enter] {
                s.key(k).unwrap();
            }
            ingress.drain(s.app());
        })),
        Ok(Event::Idle)
    ));
    for _ in 0..10 {
        ingress.push(now(), FIX);
    }
    ingress.push(now(), b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n");
    assert!(matches!(
        run(board.service(async |s| ingress.drain(s.app()))),
        Ok(Event::Idle)
    ));
    for chunk in FIX.chunks(7) {
        ingress.push(now(), chunk);
    }
    assert!(matches!(
        run(board.service(async |s| ingress.drain(s.app()))),
        Ok(Event::Sent)
    ));
    let mut scratch = [0; MAX_DATA];
    assert!(matches!(
        channel()
            .decode(&chip.sent.borrow()[0], &mut scratch)
            .unwrap()
            .message,
        Message::Position(_)
    ));
}

#[test]
fn changing_region_or_clock_requires_a_new_grant_and_clears_the_outbox() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    run(board.service(async |s| {
        s.app().phone_text(BROADCAST, "old region").unwrap();
        for k in [Tab, Left, Enter] {
            s.key(k).unwrap();
        }
    }))
    .unwrap();
    assert!(chip.ready.get().is_none());
    assert_eq!(board.session().settings().region, Some(Region::Eu868));
    run(board.connect(1, channel(), None, false)).unwrap();
    assert_eq!(chip.ready.get(), Some((Region::Eu868, Clock::Crystal)));
    assert!(matches!(run(board.service(async |_| {})), Ok(Event::Idle)));
    board.set_clock(None).unwrap();
    assert!(chip.ready.get().is_none());
    assert_eq!(
        run(board.connect(1, channel(), None, false)),
        Err(Error::Storage(ProvisionError::Disabled))
    );
    assert!(chip.sent.borrow().is_empty());
}

#[test]
fn revoking_sharing_interrupts_a_pending_position_send() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    chip.delay.set(500);
    let mut ticks = 0;
    run(board.service(async |s| {
        ticks += 1;
        if ticks == 1 {
            for k in [Tab, Down, Right, Enter] {
                s.key(k).unwrap();
            }
            s.app().gnss(embassy_time::Instant::now().as_millis(), FIX);
        } else {
            s.key(Left).unwrap();
            s.key(Enter).unwrap();
        }
    }))
    .unwrap();
    assert_eq!(ticks, 2);
    assert!(!board.session().ui().settings().share_position);
    assert!(chip.ready.get().is_none());
    assert!(chip.sent.borrow().is_empty());
}

#[test]
fn failed_reconnect_reservation_never_releases_reset() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    board.disconnect().unwrap();
    cut.set(Some(0));
    assert!(matches!(
        run(board.connect(1, channel(), None, false)),
        Err(Error::Storage(ProvisionError::Store(_)))
    ));
    assert_eq!(chip.starts.get(), 1);
    assert!(chip.ready.get().is_none());
}

#[test]
fn missing_storage_rejects_saves_and_radio_grants() {
    let _clock = CLOCK.lock().unwrap();
    let chip = Chip::default();
    let mut board: TestBoard = Board::new(&chip, None).unwrap();
    run(board.service(async |s| {
        for key in [Char('x'), Enter, Tab, Right] {
            s.key(key).unwrap();
        }
        assert_eq!(s.ui().message(), Some(("Loopback", "x")));
        assert_eq!(s.key(Enter), Err(Error::Storage(ProvisionError::Disabled)));
        assert_eq!(s.ui().settings().region, None);
    }))
    .unwrap();
    assert!(board.set_clock(Some(Clock::Crystal)).is_err());
    assert!(run(board.connect(10, channel(), None, false)).is_err());
    assert_eq!(chip.starts.get(), 0);
}

#[test]
fn deferred_save_waits_for_radio_completion_and_fault_revokes_rf() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let chip = Chip::default();
    let mut store = Store::open(&mut flash).unwrap();
    let mut board = configured(&chip, &mut store);
    board.defer_saves();
    chip.delay.set(100);
    let mut ticks = 0;
    run(board.service(async |s| {
        ticks += 1;
        if ticks == 2 {
            for key in [Tab, Down, Down, Right, Enter] {
                s.key(key).unwrap();
            }
        }
        if ticks >= 2 {
            assert!(s.saving());
            assert_eq!(s.settings().brightness(), 80);
        }
    }))
    .unwrap();
    assert!(ticks > 2);
    assert_eq!(board.session().settings().brightness(), 90);
    assert!(board.session().connected());
    cut.set(Some(0));
    let result = run(board.service(async |s| {
        s.key(Left).unwrap();
        s.key(Enter).unwrap();
        assert!(s.saving());
    }));
    assert!(matches!(result, Err(Error::Storage(_))));
    assert!(!board.session().connected());
    assert!(chip.ready.get().is_none());
}
