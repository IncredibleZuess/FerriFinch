use embedded_graphics::{
    framebuffer::Framebuffer,
    image::GetPixel,
    pixelcolor::{
        Rgb565,
        raw::{LittleEndian, RawU16},
    },
    prelude::*,
};
use finch_mesh::{BROADCAST, Channel, Frame, Header, MAX_DATA, Message, PacketIds, Position};
use finch_radio::Region;
use finch_runtime::{App, Command, Error, Output, Save, airtime_ms};
use finch_ui::{
    Audio,
    Key::{self, *},
    Settings,
};

fn channel() -> Channel {
    Channel::new("fixture", &[42; 16]).unwrap()
}

fn offline() -> App {
    App::new(Settings {
        region: Some("EU_868"),
        share_position: true,
        ..Settings::default()
    })
}

fn online(local: u32, peer: Option<u32>, relay: bool) -> App {
    let mut app = offline();
    app.connect(
        Region::Eu868,
        local,
        channel(),
        PacketIds::reserved(0, 100).unwrap(),
        peer,
        relay,
    )
    .unwrap();
    app
}

fn keys(app: &mut App, now: u64, keys: &[Key]) {
    for &key in keys {
        assert_eq!(app.key(now, key), Ok(None));
    }
}

fn tx(app: &mut App, now: u64) -> Frame {
    let Some(Output::Transmit(frame)) = app.poll(now).unwrap() else {
        panic!("no frame at {now}")
    };
    frame
}

fn quiet(app: &mut App, now: u64) {
    assert!(
        app.poll(now).unwrap().is_none(),
        "unexpected output at {now}"
    );
}

fn apply(app: &mut App, now: u64) -> Save {
    let Some(Command::Persist(s)) = app.key(now, Enter).unwrap() else {
        panic!("no persistence request")
    };
    s
}

#[test]
fn loopback_cancel_region_confirmation_and_audio() {
    let mut app = App::default();
    assert_eq!(
        app.connect(
            Region::Us,
            1,
            channel(),
            PacketIds::reserved(0, 1).unwrap(),
            None,
            false
        ),
        Err(Error::RegionMismatch)
    );
    keys(
        &mut app,
        0,
        &[
            Char('x'),
            Escape,
            Char('h'),
            Char('i'),
            Left,
            Char('!'),
            Enter,
        ],
    );
    assert_eq!(app.ui().message(), Some(("Loopback", "h!i")));
    quiet(&mut app, 0);
    keys(&mut app, 0, &[Tab, Right]);
    let request = apply(&mut app, 0);
    assert_eq!(request.settings.region, Some("EU_868"));
    assert_eq!(app.region(), None);
    app.persisted(request, true);
    assert_eq!(app.region(), Some(Region::Eu868));
    assert_eq!(
        app.connect(
            Region::Us,
            1,
            channel(),
            PacketIds::reserved(1, 1).unwrap(),
            None,
            false
        ),
        Err(Error::RegionMismatch)
    );
    assert_eq!(
        app.connect(
            Region::Eu868,
            0,
            channel(),
            PacketIds::reserved(2, 1).unwrap(),
            None,
            false
        ),
        Err(Error::Mesh(finch_mesh::Error::InvalidPolicy))
    );
    keys(&mut app, 0, &[Tab, Tab, Tab]);
    app.audio(Audio::Idle);
    assert_eq!(app.key(0, Char('r')), Ok(Some(Command::Record)));
    app.audio(Audio::Recording);
    assert_eq!(app.key(0, Escape), Ok(Some(Command::Stop)));
}

#[test]
fn typed_unicast_lost_data_and_ack_then_broadcast_back() {
    let mut a = online(1, None, false);
    let mut b = online(2, None, false);
    a.text_peer(Some(2)).unwrap();
    keys(&mut a, 0, &[Char('h'), Char('i'), Enter]);
    let lost = tx(&mut a, 0);
    quiet(&mut a, 29_999);
    let retry = tx(&mut a, 30_000);
    assert_eq!(lost.as_bytes(), retry.as_bytes());
    let (from, text) = b.receive(30_000, retry.as_bytes()).unwrap().text.unwrap();
    assert_eq!((from, text.as_str()), (1, "hi"));
    assert_eq!(b.ui().message(), Some(("!00000001", "hi")));
    let _lost_ack = tx(&mut b, 30_000);
    let retry = tx(&mut a, 60_000);
    assert!(b.receive(60_000, retry.as_bytes()).unwrap().text.is_none());
    let ack = tx(&mut b, 60_000);
    let receipt = a.receive(60_000, ack.as_bytes()).unwrap().receipt.unwrap();
    assert_eq!(
        receipt.request_id,
        Header::parse(lost.as_bytes()).unwrap().0.id
    );
    assert_eq!(receipt.error, 0);
    keys(&mut b, 60_000, &[Char('o'), Char('k'), Enter]);
    quiet(&mut b, 60_001);
    let answer = tx(&mut b, 70_000);
    let header = Header::parse(answer.as_bytes()).unwrap().0;
    assert_eq!(header.to, BROADCAST);
    assert!(!header.want_ack);
    a.receive(70_000, answer.as_bytes()).unwrap();
    assert_eq!(a.ui().message(), Some(("!00000002", "ok")));
    quiet(&mut a, 100_000);
    quiet(&mut b, 100_000);
}

#[test]
fn saturation_pacing_timeout_and_radio_off() {
    let mut app = online(1, None, false);
    for text in ["one", "two", "three"] {
        app.phone_text(BROADCAST, text).unwrap();
    }
    assert_eq!(app.phone_text(2, "full"), Err(Error::Busy));
    keys(&mut app, 0, &[Char('x')]);
    assert_eq!(app.key(0, Enter), Err(Error::Busy));
    assert_eq!(app.ui().draft(), "x");
    let first = tx(&mut app, 0);
    let gap = 10 * airtime_ms(&first);
    assert_eq!(gap, 4370); // 25 bytes, 53.25 symbols at 8192 us each.
    keys(&mut app, 0, &[Enter]);
    assert_eq!(app.ui().draft(), "");
    quiet(&mut app, gap - 1);
    tx(&mut app, gap);
    app.radio_off(false);
    assert_eq!(app.phone_text(2, "no"), Err(Error::Offline));
    assert!(matches!(
        app.receive(gap, first.as_bytes()),
        Err(Error::Offline)
    ));
    app.connect(
        Region::Eu868,
        1,
        channel(),
        PacketIds::reserved(100, 1).unwrap(),
        None,
        false,
    )
    .unwrap();
    app.phone_text(2, "new").unwrap();
    quiet(&mut app, gap);
    let request = tx(&mut app, 20_000);
    assert_eq!(Header::parse(request.as_bytes()).unwrap().0.id, 101);
    assert!(matches!(app.poll(110_000), Ok(Some(Output::TimedOut(101)))));
    app.phone_text(2, "exhausted").unwrap();
    assert!(matches!(
        app.poll(110_001),
        Err(Error::Mesh(finch_mesh::Error::IdsExhausted))
    ));
    app.radio_off(true);
    quiet(&mut app, 200_000);
}

#[test]
fn bounded_controlled_relay_and_expiry() {
    let mut relay = online(2, None, true);
    let mut end = online(3, None, false);
    for id in 1..=3 {
        let frame = channel()
            .encode(Header::new(1, 3, id, 1), Message::Text("relay"))
            .unwrap();
        let result = relay.receive(0, frame.as_bytes()).unwrap();
        assert_eq!(result.dropped_response, id == 3);
        assert!(result.text.is_none());
    }
    let forwarded = tx(&mut relay, 0);
    assert_eq!(Header::parse(forwarded.as_bytes()).unwrap().0.hop_limit, 0);
    assert_eq!(
        end.receive(0, forwarded.as_bytes())
            .unwrap()
            .text
            .unwrap()
            .1,
        "relay"
    );
    quiet(&mut relay, 30_000);
    end.phone_text(1, "reply").unwrap();
    tx(&mut end, 30_000);
    end.radio_off(false);
    quiet(&mut end, 60_000);
}

const GGA: &[u8] = b"$GNGGA,123519,2612.0000,S,02802.4000,E,1,08,0.9,545.4,M,46.9,M,,*4D\r\n";

#[test]
fn sharing_requires_volatile_consent_and_a_fresh_fix_at_dispatch() {
    let mut app = online(1, None, false);
    assert!(!app.ui().settings().share_position);
    for chunk in GGA.chunks(7) {
        app.gnss(0, chunk);
    }
    quiet(&mut app, 0);
    keys(&mut app, 0, &[Tab, Down, Right, Escape]);
    quiet(&mut app, 0);
    keys(&mut app, 0, &[Tab, Down, Right]);
    let canceled = apply(&mut app, 0);
    assert!(canceled.settings.share_position);
    quiet(&mut app, 0);
    keys(&mut app, 0, &[Escape]);
    quiet(&mut app, 0);
    keys(&mut app, 0, &[Tab, Down, Right]);
    let current = apply(&mut app, 0);
    app.persisted(canceled, true);
    quiet(&mut app, 0);
    app.persisted(current, true);
    quiet(&mut app, 11_000);
    app.gnss(12_000, GGA);
    app.gnss(12_000, b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n");
    quiet(&mut app, 12_000);
    app.gnss(13_000, GGA);
    let frame = tx(&mut app, 13_000);
    let mut scratch = [0; MAX_DATA];
    let p = channel().decode(frame.as_bytes(), &mut scratch).unwrap();
    assert_eq!(p.header.to, BROADCAST);
    assert!(matches!(
        p.message,
        Message::Position(Position {
            latitude_i: -262000000,
            longitude_i: 280400000,
            ..
        })
    ));
    app.gnss(100_000, GGA);
    quiet(&mut app, 100_000);
    app.phone_text(BROADCAST, "occupy slot").unwrap();
    app.gnss(313_000, GGA);
    tx(&mut app, 313_000);
    keys(&mut app, 313_001, &[Left]);
    let revoke = apply(&mut app, 313_001);
    assert!(!revoke.settings.share_position);
    app.persisted(revoke, false);
    app.gnss(325_000, GGA);
    quiet(&mut app, 325_000);
    app.gnss(700_000, GGA);
    quiet(&mut app, 700_000);
}

type Screen = Framebuffer<Rgb565, RawU16, LittleEndian, 240, 135, 64800>;
fn draw(app: &App) -> Screen {
    let mut fb = Screen::new();
    app.ui().draw(&mut fb).unwrap();
    fb
}

#[test]
fn map_places_northern_node_and_hides_it_on_stale_fix_or_expiry() {
    let mut app = online(1, None, false);
    keys(&mut app, 0, &[Tab, Tab, Tab]);
    app.gnss(0, GGA);
    let marker = Point::new(51, 44);
    let amber = Some(Rgb565::new(31, 46, 9));
    assert_ne!(draw(&app).pixel(marker), amber);
    let packet = channel()
        .encode(
            Header::new(2, BROADCAST, 1, 1),
            Message::Position(Position {
                latitude_i: -261950000,
                longitude_i: 280400000,
                altitude: None,
                time: 0,
                precision_bits: 32,
            }),
        )
        .unwrap();
    app.receive(0, packet.as_bytes()).unwrap();
    assert_eq!(draw(&app).pixel(marker), amber);
    quiet(&mut app, 11_000);
    assert_ne!(draw(&app).pixel(marker), amber);
    app.gnss(12_000, GGA);
    assert_eq!(draw(&app).pixel(marker), amber);
    app.gnss(901_000, GGA);
    assert_ne!(draw(&app).pixel(marker), amber);
}

#[test]
fn peer_image_recovers_missing_pass_and_uses_original_snapshot() {
    let mut a = online(1, Some(2), false);
    let mut b = online(2, Some(1), false);
    let source = core::array::from_fn(|n| (n ^ (n >> 4)) as u8);
    a.image(&source);
    keys(&mut a, 0, &[Tab, Tab, Enter]);
    assert_eq!(a.key(0, Enter), Err(Error::Busy));
    a.image(&[0; 576]);
    keys(&mut b, 0, &[Tab, Tab]);
    for (i, pass) in [0, 1, 2, 3, 1].into_iter().enumerate() {
        let now = i as u64 * 30_000;
        let packet = tx(&mut a, now);
        let mut scratch = [0; MAX_DATA];
        let p = channel().decode(packet.as_bytes(), &mut scratch).unwrap();
        assert_eq!(p.header.to, 2);
        assert!(!p.header.want_ack);
        let Message::Private(data) = p.message else {
            panic!()
        };
        assert_eq!(&data[..4], &[b'F', b'F', b'1', pass]);
        if i == 1 {
            continue;
        }
        b.receive(now, packet.as_bytes()).unwrap();
        if i == 0 {
            assert_eq!(draw(&b).pixel(Point::new(24, 19)), Some(Rgb565::BLACK));
            keys(&mut b, now, &[Enter]);
            quiet(&mut b, now);
        }
        if i >= 3 {
            let receipt = tx(&mut b, now);
            let r = channel().decode(receipt.as_bytes(), &mut scratch).unwrap();
            assert_eq!(r.header.to, 1);
            let Message::Private(reply) = r.message else {
                panic!()
            };
            assert_eq!(
                &reply[..4],
                &[b'F', b'F', b'A', if i == 3 { 13 } else { 15 }]
            );
            a.receive(now, receipt.as_bytes()).unwrap();
        }
    }
    assert!(matches!(a.poll(150_000), Ok(Some(Output::ImageDelivered))));
    let screen = draw(&b);
    for y in 0..48 {
        for x in 0..96 {
            let color = if source[y * 12 + x / 8] & (1 << (x % 8)) != 0 {
                Rgb565::WHITE
            } else {
                Rgb565::BLACK
            };
            assert_eq!(
                screen.pixel(Point::new((24 + x * 2) as i32, (19 + y * 2) as i32)),
                Some(color)
            );
        }
    }
}

#[test]
fn private_payload_requires_configured_source_and_local_destination() {
    let mut b = online(2, Some(1), false);
    keys(&mut b, 0, &[Tab, Tab]);
    let packet = finch_image::encode(&[255; 576], 3, 3).unwrap();
    for (from, to) in [(1, BROADCAST), (3, 2), (1, 4)] {
        let frame = channel()
            .encode(Header::new(from, to, to, 0), Message::Private(&packet))
            .unwrap();
        b.receive(0, frame.as_bytes()).unwrap();
        quiet(&mut b, 0);
    }
    let first = finch_image::encode(&[255; 576], 4, 0).unwrap();
    let frame = channel()
        .encode(Header::new(1, 2, 1, 0), Message::Private(&first))
        .unwrap();
    b.receive(0, frame.as_bytes()).unwrap();
    assert_eq!(draw(&b).pixel(Point::new(24, 19)), Some(Rgb565::WHITE));
}

#[test]
fn shutdown_discards_mixed_work_even_after_reconnect() {
    let mut app = online(1, Some(2), false);
    keys(&mut app, 0, &[Tab, Down, Right]);
    let save = apply(&mut app, 0);
    app.persisted(save, true);
    app.image(&[255; 576]);
    keys(&mut app, 0, &[Tab, Enter]);
    app.phone_text(2, "pending").unwrap();
    tx(&mut app, 0);
    app.phone_text(BROADCAST, "queued").unwrap();
    let mut header = Header::new(2, 1, 1, 1);
    header.want_ack = true;
    let incoming = channel().encode(header, Message::Text("ack me")).unwrap();
    app.receive(1, incoming.as_bytes()).unwrap();
    app.gnss(1, GGA);
    app.radio_off(false);
    quiet(&mut app, 2);
    app.connect(
        Region::Eu868,
        1,
        channel(),
        PacketIds::reserved(100, 100).unwrap(),
        Some(2),
        false,
    )
    .unwrap();
    for ms in [10_000, 30_000, 90_000, 310_000] {
        app.gnss(ms, GGA);
        quiet(&mut app, ms);
    }
    app.phone_text(BROADCAST, "back").unwrap();
    let frame = tx(&mut app, 310_000);
    assert_eq!(Header::parse(frame.as_bytes()).unwrap().0.id, 101);
}
