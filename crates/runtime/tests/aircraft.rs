use embedded_graphics::{
    framebuffer::Framebuffer,
    image::GetPixel,
    pixelcolor::{
        Rgb565,
        raw::{LittleEndian, RawU16},
    },
    prelude::*,
};
use finch_mesh::{BROADCAST, Channel, Frame, Header, MAX_DATA, Message, PacketIds};
use finch_radio::Region;
use finch_runtime::{App, Output, airtime_ms};
use finch_ui::{Key::*, Screen, Settings};

type Display = Framebuffer<Rgb565, RawU16, LittleEndian, 240, 135, 64800>;
const LOCAL: u32 = 10;
const BRIDGE: u32 = 42;
const UTC: u32 = 764426119;
const RMC: &[u8] = b"$GPRMC,123519,A,4807.038,N,01131.000,W,022.4,084.4,230394,003.1,W*78\n";

fn primary() -> Channel {
    Channel::new("LongFast", &[1]).unwrap()
}

fn fixture() -> [u8; 16] {
    core::array::from_fn(|i| (i as u8).wrapping_mul(17))
}

fn connect(app: &mut App, last: u32, peer: u32) {
    app.connect(
        Region::Us,
        LOCAL,
        primary(),
        PacketIds::reserved(last, 10).unwrap(),
        Some(peer),
        true,
    )
    .unwrap();
}

fn map(peer: u32) -> App {
    let mut app = App::new(Settings {
        region: Some("US"),
        ..Settings::default()
    });
    connect(&mut app, 0, peer);
    assert!(!app.aircraft_key(0, Char('a')));
    for _ in 0..3 {
        app.key(0, Tab).unwrap();
    }
    assert_eq!(app.ui().screen(), Screen::Map);
    assert!(!app.aircraft_key(0, Up));
    assert!(app.aircraft_key(0, Char('A')));
    app
}

fn enter_key(app: &mut App, ms: u64, key: [u8; 16]) {
    for byte in key {
        for c in format!("{byte:02x}").chars() {
            assert!(app.aircraft_key(ms, Char(c)));
        }
    }
    assert!(app.aircraft_key(ms, Enter));
}

fn tx(app: &mut App, ms: u64) -> Frame {
    let Some(Output::Transmit(frame)) = app.poll(ms).unwrap() else {
        panic!("missing transmission")
    };
    frame
}

fn quiet(app: &mut App, ms: u64) {
    assert!(app.poll(ms).unwrap().is_none());
}

fn target(app: &App, now: u64) -> bool {
    let mut frame = Display::new();
    assert!(app.draw_aircraft(&mut frame, now).unwrap());
    frame.pixel(Point::new(120, 67)) == Some(Rgb565::YELLOW)
}

#[test]
fn unicast_exchange_shares_ids_and_airtime_but_never_public_payloads() {
    let mut app = map(BRIDGE);
    app.gnss(0, RMC);
    enter_key(&mut app, 0, fixture());
    quiet(&mut app, 0);
    assert!(!app.ui().settings().share_position);
    app.phone_text(BROADCAST, "public").unwrap();
    let public = tx(&mut app, 0);
    let mut buf = [0; MAX_DATA];
    let msg = primary().decode(public.as_bytes(), &mut buf).unwrap();
    assert_eq!(msg.header.id, 1);
    assert!(msg.message == Message::Text("public"));
    let slot = 10 * airtime_ms(&public);
    assert!(app.aircraft_key(1, Enter));
    assert!(app.aircraft_key(2, Enter));
    quiet(&mut app, slot - 1);
    let query = tx(&mut app, slot);
    let channel = Channel::new("FinchAir", &fixture()).unwrap();
    assert!(primary().decode(query.as_bytes(), &mut buf).is_err());
    let request = channel.decode(query.as_bytes(), &mut buf).unwrap();
    assert_eq!(request.header, Header::new(LOCAL, BRIDGE, 2, 0));
    let utc = UTC + (slot / 1000) as u32;
    let mut expected = b"AQ1".to_vec();
    expected.extend(utc.to_le_bytes());
    assert!(request.message == Message::Private(&expected));
    assert!(app.aircraft_key(slot, Enter));
    let mut reply = b"AR1".to_vec();
    reply.extend(request.header.id.to_le_bytes());
    reply.extend(b"FA\x01\x18");
    reply.extend(utc.to_le_bytes());
    for _ in 0..24 {
        reply.extend(481173000_i32.to_le_bytes());
        reply.extend((-115166667_i32).to_le_bytes());
        reply.push(59);
    }
    for (i, (from, to, ack)) in [
        (BRIDGE, LOCAL, true),
        (BRIDGE, BROADCAST, false),
        (43, LOCAL, false),
        (BRIDGE, LOCAL, false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut header = Header::new(from, to, 100 + i as u32, 2);
        header.want_ack = ack;
        let response = channel.encode(header, Message::Private(&reply)).unwrap();
        assert_eq!(response.as_bytes().len(), 255);
        let rx = app.receive(slot + 1, response.as_bytes()).unwrap();
        assert!(
            rx.header.is_none()
                && rx.text.is_none()
                && rx.position.is_none()
                && rx.receipt.is_none()
        );
        assert_eq!(target(&app, slot + 1), i == 3);
    }
    assert!(!target(&app, slot + 2000));
    let private_text = channel
        .encode(Header::new(BRIDGE, LOCAL, 200, 2), Message::Text("hidden"))
        .unwrap();
    assert!(
        app.receive(slot + 2001, private_text.as_bytes())
            .unwrap()
            .text
            .is_none()
    );
    assert!(app.ui().message().is_none());
    let next = slot + 10 * airtime_ms(&query);
    app.phone_text(BROADCAST, "next").unwrap();
    quiet(&mut app, next - 1);
    let frame = tx(&mut app, next);
    let msg = primary().decode(frame.as_bytes(), &mut buf).unwrap();
    assert_eq!(msg.header.id, 3);
    assert!(msg.message == Message::Text("next"));
    quiet(&mut app, 60_000);
}

#[test]
fn input_is_modal_masked_and_discarded_on_cancel_or_disconnect() {
    let mut app = map(BRIDGE);
    let mut a = Display::new();
    let mut b = Display::new();
    assert!(app.draw_aircraft(&mut a, 0).unwrap());
    for k in [Tab, Char('z'), Down, Enter, Char('F')] {
        assert!(app.aircraft_key(0, k));
    }
    assert!(app.draw_aircraft(&mut b, 0).unwrap());
    assert_ne!(
        a.data_mut()[58 * 480..68 * 480],
        b.data_mut()[58 * 480..68 * 480]
    );
    for k in [Backspace, Char('1')] {
        assert!(app.aircraft_key(0, k));
    }
    app.draw_aircraft(&mut a, 0).unwrap();
    assert!(a.data_mut() == b.data_mut());
    assert_eq!(app.key(0, Tab), Ok(None));
    assert_eq!(app.ui().screen(), Screen::Map);
    assert_eq!(app.ui().draft(), "");
    app.cancel_aircraft();
    assert!(!app.draw_aircraft(&mut a, 0).unwrap());
    assert!(app.aircraft_key(0, Char('a')));
    enter_key(&mut app, 0, fixture());
    app.gnss(0, RMC);
    assert!(app.aircraft_key(0, Enter));
    assert!(app.aircraft_key(0, Escape));
    quiet(&mut app, 0);
    assert!(app.aircraft_key(0, Char('a')));
    assert!(app.aircraft_key(0, Enter));
    tx(&mut app, 0);
    app.radio_off(true);
    assert!(!app.draw_aircraft(&mut a, 0).unwrap());
    connect(&mut app, 10, BRIDGE);
    assert!(app.aircraft_key(1, Char('a')));
    assert!(app.aircraft_key(1, Enter));
    quiet(&mut app, 10_000);
    enter_key(&mut app, 10_000, fixture());
    assert!(app.aircraft_key(10_000, Enter));
    assert!(app.aircraft_key(10_000, Delete));
    quiet(&mut app, 10_000);
}

#[test]
fn no_late_send_after_clock_loss_or_timeout() {
    let mut app = map(BRIDGE);
    enter_key(&mut app, 0, fixture());
    assert!(app.aircraft_key(0, Enter));
    app.gnss(1, RMC);
    quiet(&mut app, 1);
    assert!(app.aircraft_key(1, Enter));
    quiet(&mut app, 11_000);
    app.gnss(12_000, b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n");
    app.gnss(12_000, RMC);
    quiet(&mut app, 12_000);
    assert!(app.aircraft_key(12_000, Enter));
    tx(&mut app, 12_000);
    assert!(app.aircraft_key(12_001, Enter));
    quiet(&mut app, 42_000);
    app.gnss(42_000, b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n");
    app.gnss(42_000, RMC);
    assert!(app.aircraft_key(42_000, Enter));
    let body = "GPRMC,123630,A,4807.038,N,01131.000,W,022.4,084.4,230394,003.1,W";
    let xor = body.bytes().fold(0, |a, b| a ^ b);
    app.gnss(72_000, format!("${body}*{xor:02X}\n").as_bytes());
    quiet(&mut app, 72_000);
    assert!(app.aircraft_key(72_000, Enter));
    app.radio_off(false);
    quiet(&mut app, 72_000);
    connect(&mut app, 10, BRIDGE);
    quiet(&mut app, 72_000);
}

#[test]
fn reserved_peers_empty_keys_and_hash_collisions_cannot_send() {
    let mut collision = fixture();
    collision[0] ^= primary().hash() ^ Channel::new("FinchAir", &collision).unwrap().hash();
    for (peer, bytes) in [(9, fixture()), (BRIDGE, [0; 16]), (BRIDGE, collision)] {
        let mut app = map(peer);
        app.gnss(0, RMC);
        enter_key(&mut app, 0, bytes);
        assert!(app.aircraft_key(0, Enter));
        quiet(&mut app, 0);
        assert!(app.aircraft_key(0, Escape));
    }
}
