extern crate std;

mod support {
    extern crate std;
    use std::{vec, vec::Vec};
    include!("../../../crates/provision/tests/support/mod.rs");
}

use super::*;
use embassy_time::{Duration, MockDriver};
use embedded_graphics::{
    framebuffer::Framebuffer,
    pixelcolor::raw::{LittleEndian, RawU16},
};
use finch_cap::{Event, Region};
use finch_mesh::{Header, MAX_DATA, Message};
use finch_provision::{Provision, Store};
use finch_radio::{Error as RadioError, Packet};
use finch_ui::Key::*;
use std::{
    cell::{Cell, RefCell},
    pin::pin,
    sync::Mutex,
    task::{Context, Poll, Waker},
    vec::Vec,
};
use support::Flash;

type Frame = Framebuffer<Rgb565, RawU16, LittleEndian, 240, 135, 64800>;
type Device<'a, 'b, 'c> = Board<'a, &'b mut Flash<'c>, &'a Chip>;
static CLOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Chip {
    starts: Cell<usize>,
    sent: RefCell<Vec<Vec<u8>>>,
    incoming: Cell<Option<finch_mesh::Frame>>,
}

impl Radio for &Chip {
    fn reset(&mut self) -> Result<(), RadioError> {
        Ok(())
    }
    async fn init(&mut self, region: Region, clock: Clock) -> Result<(), RadioError> {
        assert_eq!((region, clock), (Region::Eu868, Clock::Crystal));
        self.starts.set(self.starts.get() + 1);
        Ok(())
    }
    async fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        self.sent.borrow_mut().push(bytes.to_vec());
        Ok(())
    }
    async fn receive(&mut self, bytes: &mut [u8; 255]) -> Result<Packet, RadioError> {
        let frame = self.incoming.take().ok_or(RadioError::Timeout)?;
        let len = frame.as_bytes().len();
        bytes[..len].copy_from_slice(frame.as_bytes());
        Ok(Packet {
            len,
            rssi_half_dbm: -140,
            snr_quarter_db: 12,
        })
    }
}

fn run<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    for _ in 0..10 {
        if let Poll::Ready(value) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        MockDriver::get().advance(Duration::from_millis(20));
    }
    panic!("service stalled");
}

fn keys(board: &mut Device, panel: &mut Panel, keys: &[Key]) {
    board.defer_saves();
    for &key in keys {
        let mut change = None;
        let result = run(board.service(async |s| {
            change = panel.key(s, 0, key, |_| panic!("unexpected audio"));
            panel
                .draw(s.app(), 0, Link::Disconnected, &mut Frame::new())
                .unwrap();
        }));
        match (result, change) {
            (Ok(Event::Idle), Some(change)) => run(panel.apply(board, change)),
            (Err(error), _) => panel.notice = Some(error_message(error)),
            _ => {}
        }
    }
}

#[test]
fn region_warning_pairing_peer_and_reboot_gate_transmissions() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let chip = Chip::default();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    let mut panel = Panel::new(17);
    keys(
        &mut board,
        &mut panel,
        &[Tab, Right, Char('c'), Char('x'), Char('y')],
    );
    assert_eq!(chip.starts.get(), 0);
    assert_eq!(board.session().settings().clock, None);
    keys(
        &mut board,
        &mut panel,
        &[Right, Enter, Char('C'), Char('X')],
    );
    run(board.service(async |s| {
        panel
            .draw(s.app(), 0, Link::Pairing(42), &mut Frame::new())
            .unwrap();
    }))
    .unwrap();
    keys(&mut board, &mut panel, &[Char('Y')]);
    assert_eq!(chip.starts.get(), 0);
    keys(&mut board, &mut panel, &[Char('C'), Char('x'), Char('Y')]);
    assert!(board.session().connected());
    keys(&mut board, &mut panel, &[Char('P')]);
    for c in "0000002A".chars() {
        keys(&mut board, &mut panel, &[Char(c)]);
    }
    keys(&mut board, &mut panel, &[Enter]);
    assert!(!board.session().connected());
    assert_eq!(panel.console.peer(), Some(42));
    assert_eq!(chip.starts.get(), 1);
    drop(board);
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    assert_eq!(board.session().settings().clock, Some(Clock::Crystal));
    keys(&mut board, &mut Panel::new(17), &[Char('x'), Enter]);
    assert!(!board.session().connected());
    assert_eq!(chip.starts.get(), 1);
    assert!(chip.sent.borrow().is_empty());
}

#[test]
fn pairing_masks_draft_and_offline_saves_fail() {
    let _clock = CLOCK.lock().unwrap();
    let chip = Chip::default();
    let mut board: Device = Board::new(&chip, None).unwrap();
    let mut panel = Panel::new(17);
    keys(&mut board, &mut panel, &[Char('x')]);
    run(board.service(async |s| {
        let mut frame = Frame::new();
        let mut expected = Frame::new();
        panel
            .draw(s.app(), 0, Link::Pairing(42), &mut frame)
            .unwrap();
        prompt(&mut expected, "BLE pairing", "000042").unwrap();
        assert!(frame.data() == expected.data());
        panel
            .draw(s.app(), 0, Link::Disconnected, &mut frame)
            .unwrap();
        s.ui().draw(&mut expected).unwrap();
        assert!(frame.data() == expected.data());
    }))
    .unwrap();
    keys(
        &mut board,
        &mut panel,
        &[Escape, Char('s'), Char('v'), Left, Char('p'), Enter],
    );
    assert_eq!(board.session().ui().message(), Some(("Loopback", "spv")));
    keys(&mut board, &mut panel, &[Tab, Right, Down, Right, Enter]);
    assert!(panel.notice.unwrap().contains("Storage"));
    assert_eq!(board.session().ui().settings().region, None);
    assert!(!board.session().ui().settings().share_position);
}

#[test]
fn voice_requires_explicit_send_and_play_and_collects_receipts() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let chip = Chip::default();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    let mut panel = Panel::new(17);
    keys(&mut board, &mut panel, &[Tab, Right, Enter, Char('p')]);
    for c in "0000002a".chars() {
        keys(&mut board, &mut panel, &[Char(c)]);
    }
    keys(
        &mut board,
        &mut panel,
        &[Enter, Char('c'), Char('x'), Char('y'), Tab, Tab, Tab],
    );
    let note = Note::encode(&[0; 360]).unwrap();
    run(board.service(async |s| {
        panel.ready(s.app());
        panel.key(s, 0, Char('R'), |r| matches!(r, Request::Record));
        panel.recorded(note.clone());
        panel.ready(s.app());
    }))
    .unwrap();
    assert!(chip.sent.borrow().is_empty());
    keys(&mut board, &mut panel, &[Char('V')]);
    let channel = Channel::new("LongFast", &[1]).unwrap();
    let sent = chip.sent.borrow();
    let mut scratch = [0; MAX_DATA];
    let packet = channel.decode(&sent[0], &mut scratch).unwrap();
    assert_eq!(
        (
            packet.header.from,
            packet.header.to,
            packet.header.hop_limit
        ),
        (17, 42, 2)
    );
    let Message::Private(payload) = packet.message else {
        panic!()
    };
    assert!(payload.starts_with(b"FV1"));
    let mut receipt = *b"FVA\x01\0\0\0\0";
    receipt[4..].copy_from_slice(&payload[3..7]);
    drop(sent);

    let receive = |board: &mut Device, id, bytes: &[u8]| {
        chip.incoming.set(Some(
            channel
                .encode(Header::new(42, 17, id, 2), Message::Private(bytes))
                .unwrap(),
        ));
        let Event::Received(_, rx) = run(board.service(async |_| {})).unwrap() else {
            panic!()
        };
        assert!(crate::phone::incoming(rx).is_none());
    };
    receive(&mut board, 1, &receipt);
    run(board.service(async |s| {
        assert!(panel.notes(s.app()));
        assert_eq!(panel.notice, Some("Voice acknowledged"));
        assert!(!panel.notes(s.app()));
    }))
    .unwrap();
    receive(
        &mut board,
        2,
        note.packet(2, 0, &mut [0; finch_voice::MAX_PACKET])
            .unwrap(),
    );
    run(board.service(async |s| {
        assert!(panel.notes(s.app()));
        assert!(panel.notice.unwrap().contains("received"));
        panel.key(s, 0, Char('V'), |_| panic!());
        assert!(panel.notice.unwrap().contains("Record"));
        let mut played = false;
        panel.key(s, 0, Char('P'), |r| {
            played = matches!(r,Request::Play(n) if *n==note);
            true
        });
        assert!(played);
    }))
    .unwrap();
    assert_eq!(chip.sent.borrow().len(), 1);
}

#[test]
fn sstv_exit_stops_audio_and_shutdown_fault_stays_visible() {
    let _clock = CLOCK.lock().unwrap();
    let chip = Chip::default();
    let mut board: Device = Board::new(&chip, None).unwrap();
    let mut panel = Panel::new(17);
    keys(
        &mut board,
        &mut panel,
        &[Tab, Tab, Tab, Tab, Char('s'), Char('r')],
    );
    run(board.service(async |s| {
        panel.ready(s.app());
        panel.key(s, 0, Char('S'), |r| matches!(r, Request::ListenSstv));
        assert!(panel.hint(Screen::Audio).unwrap().contains("listening"));
        let mut stopped = false;
        panel.key(s, 0, Escape, |r| {
            stopped = matches!(r, Request::Stop);
            true
        });
        assert!(stopped);
        assert_eq!(s.ui().screen(), Screen::Messages);
        panel.shutdown_fault(s.app());
    }))
    .unwrap();
    keys(
        &mut board,
        &mut panel,
        &[Tab, Tab, Tab, Tab, Char('s'), Char('p'), Char('r')],
    );
    assert!(panel.hint(Screen::Audio).unwrap().contains("Power off"));
}

#[test]
fn image_enter_targets_only_the_configured_peer() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let chip = Chip::default();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    let mut panel = Panel::new(17);
    keys(&mut board, &mut panel, &[Tab, Right, Enter, Char('p')]);
    for c in "0000002a".chars() {
        keys(&mut board, &mut panel, &[Char(c)]);
    }
    keys(
        &mut board,
        &mut panel,
        &[Enter, Char('c'), Char('x'), Char('y'), Tab],
    );
    run(board.service(async |s| s.app().image(&[0x55; 576]))).unwrap();
    assert!(chip.sent.borrow().is_empty());
    keys(&mut board, &mut panel, &[Enter]);
    let mut scratch = [0; MAX_DATA];
    let packet = Channel::new("LongFast", &[1])
        .unwrap()
        .decode(&chip.sent.borrow()[0], &mut scratch)
        .unwrap();
    assert_eq!(packet.header.to, 42);
    assert!(matches!(packet.message, Message::Private(bytes) if bytes.starts_with(b"FF1")));
    keys(&mut board, &mut panel, &[Escape, Tab, Char('c'), Char('0')]);
    assert!(!board.session().connected());
    assert_eq!(board.session().settings().clock, None);
    MockDriver::get().advance(Duration::from_secs(60));
    run(board.service(async |_| {})).unwrap();
    assert_eq!(chip.sent.borrow().len(), 1);
}

#[test]
fn pairing_closes_aircraft_entry_and_cancels_an_unsent_query() {
    let _clock = CLOCK.lock().unwrap();
    let cut = Cell::new(None);
    let mut flash = Flash::new(&cut, 1);
    let mut store = Store::open(&mut flash).unwrap();
    let chip = Chip::default();
    let mut board = Board::new(&chip, Provision::boot(&mut store).unwrap()).unwrap();
    let mut panel = Panel::new(17);
    keys(&mut board, &mut panel, &[Tab, Right, Enter, Char('p')]);
    for c in "0000002a".chars() {
        keys(&mut board, &mut panel, &[Char(c)]);
    }
    keys(
        &mut board,
        &mut panel,
        &[
            Enter,
            Char('c'),
            Char('x'),
            Char('y'),
            Tab,
            Tab,
            Char('a'),
            Char('b'),
        ],
    );
    run(board.service(async |s| {
        let app = s.app();
        let mut frame = Frame::new();
        let mut expected = Frame::new();
        assert!(app.draw_aircraft(&mut expected, 0).unwrap());
        panel.draw(app, 0, Link::Disconnected, &mut frame).unwrap();
        assert!(frame.data() == expected.data());
        panel.draw(app, 0, Link::Pairing(42), &mut frame).unwrap();
        prompt(&mut expected, "BLE pairing", "000042").unwrap();
        assert!(frame.data() == expected.data());
        assert!(!app.draw_aircraft(&mut frame, 0).unwrap());
        app.gnss(
            0,
            b"$GPRMC,123519,A,4807.038,N,01131.000,W,022.4,084.4,230394,003.1,W*78\n",
        );
        assert!(app.aircraft_key(0, Char('a')));
        for c in "00112233445566778899aabbccddeeff".chars() {
            assert!(app.aircraft_key(0, Char(c)));
        }
        assert!(app.aircraft_key(0, Enter));
        assert!(app.aircraft_key(0, Enter));
        panel.draw(app, 0, Link::Pairing(42), &mut frame).unwrap();
        assert!(app.poll(0).unwrap().is_none());
        assert!(!app.draw_aircraft(&mut frame, 0).unwrap());
    }))
    .unwrap();
    assert!(chip.sent.borrow().is_empty());
}
