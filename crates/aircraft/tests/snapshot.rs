use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_5X8},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Baseline, Text},
};
use finch_aircraft::{Aircraft, Time};
use finch_geo::Gnss;
use finch_mesh::{
    BROADCAST, Channel, Header, MAX_DATA, Message, Packet, PacketIds, Policy, Router,
};

const NOW: Time = Time {
    ms: 1000,
    unix_s: Some(105),
};

fn channel() -> Channel {
    Channel::new("test", &[1]).unwrap()
}

fn router() -> Router<4, 1> {
    router_for(17)
}

fn router_for(local: u32) -> Router<4, 1> {
    Router::new(
        local,
        channel(),
        Policy {
            hops: 2,
            relay: false,
            retry_ms: 1000,
            retries: 1,
            history_ms: 30000,
        },
    )
    .unwrap()
}

fn packet(body: &[u8]) -> Packet<'_> {
    Packet {
        header: Header::new(42, 17, 99, 2),
        message: Message::Private(body),
    }
}

#[test]
fn one_explicit_request_and_one_full_reply_fit_mesh() {
    let mut app = Aircraft::new(42).unwrap();
    let mut router = router();
    let mut ids = PacketIds::reserved(100, 1).unwrap();
    let no_utc = Time {
        unix_s: None,
        ..NOW
    };
    assert!(
        app.request(no_utc, &mut router, &mut ids)
            .unwrap()
            .is_none()
    );
    let frame = app.request(NOW, &mut router, &mut ids).unwrap().unwrap();
    let mut scratch = [0; MAX_DATA];
    let query = channel().decode(frame.as_bytes(), &mut scratch).unwrap();
    assert_eq!(query.header, Header::new(17, 42, 101, 2));
    assert!(query.message == Message::Private(b"AQ1i\0\0\0"));
    assert!(app.request(NOW, &mut router, &mut ids).unwrap().is_none());
    assert!(router.poll(30_000).is_none());

    let mut payload = b"AR1e\0\0\0FA\x01\x18d\0\0\0".to_vec();
    payload.resize(231, 0);
    let frame = channel()
        .encode(Header::new(42, 17, 99, 2), Message::Private(&payload))
        .unwrap();
    assert_eq!(frame.as_bytes().len(), 255);
    let result = router
        .receive(NOW.ms, &mut ids, frame.as_bytes(), &mut scratch)
        .unwrap();
    assert!(result.transmit.is_none());
    assert!(app.receive(NOW, &result.inbox.unwrap()));
}

#[test]
fn only_matching_fresh_unicast_before_timeout_is_accepted() {
    for node in (0..10).chain([BROADCAST]) {
        assert!(Aircraft::new(node).is_none());
        if (1..10).contains(&node) {
            let mut ids = PacketIds::reserved(0, 1).unwrap();
            assert!(
                Aircraft::new(10)
                    .unwrap()
                    .request(NOW, &mut router_for(node), &mut ids)
                    .is_err()
            );
        }
    }
    let mut app = Aircraft::new(42).unwrap();
    let mut router = router();
    let mut ids = PacketIds::reserved(100, 2).unwrap();
    let reply = b"AR1e\0\0\0FA\x01\0d\0\0\0";
    assert!(!app.receive(NOW, &packet(reply)));
    app.request(NOW, &mut router, &mut ids).unwrap().unwrap();
    for h in [
        Header::new(43, 17, 99, 2),
        Header::new(42, BROADCAST, 99, 2),
        Header::new(42, 8, 99, 2),
        Header {
            want_ack: true,
            ..packet(reply).header
        },
        Header {
            via_mqtt: true,
            ..packet(reply).header
        },
    ] {
        assert!(!app.receive(
            NOW,
            &Packet {
                header: h,
                ..packet(reply)
            }
        ));
    }
    for i in 0..reply.len() {
        assert!(!app.receive(NOW, &packet(&reply[..i])));
    }
    for (index, value) in [(0, b'X'), (3, 102), (10, 1), (11, 106), (11, 44)] {
        let mut bad = *reply;
        bad[index] = value;
        assert!(!app.receive(NOW, &packet(&bad)));
    }
    let later = Time {
        ms: 31_000,
        unix_s: Some(135),
    };
    assert!(!app.receive(later, &packet(reply)));
    app.request(later, &mut router, &mut ids).unwrap().unwrap();
    assert!(!app.receive(later, &packet(reply)));
    let mut next = *reply;
    next[3] = 102;
    assert!(app.receive(later, &packet(&next)));
    assert!(!app.receive(later, &packet(&next)));
}

struct Screen(Vec<Rgb565>);

impl OriginDimensions for Screen {
    fn size(&self) -> Size {
        Size::new(240, 135)
    }
}

impl DrawTarget for Screen {
    type Color = Rgb565;
    type Error = core::convert::Infallible;
    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Self::Error> {
        for Pixel(p, c) in pixels {
            assert!(self.bounding_box().contains(p));
            self.0[p.y as usize * 240 + p.x as usize] = c;
        }
        Ok(())
    }
}

impl Screen {
    fn label(&self, x: usize, y: usize, text: &str) {
        let mut expected = Screen(vec![Rgb565::BLACK; 240 * 135]);
        Text::with_baseline(
            text,
            Point::zero(),
            MonoTextStyle::new(&FONT_5X8, Rgb565::WHITE),
            Baseline::Top,
        )
        .draw(&mut expected)
        .unwrap();
        for j in 0..8 {
            let start = (j + y) * 240 + x;
            assert_eq!(
                &self.0[start..start + 50],
                &expected.0[j * 240..j * 240 + 50],
                "{text}"
            );
        }
    }

    fn targets(&self) -> usize {
        self.0
            .chunks(240)
            .map(|row| {
                row[55..185]
                    .iter()
                    .filter(|&&c| c == Rgb565::YELLOW)
                    .count()
            })
            .sum::<usize>()
            / 9
    }
}

#[test]
fn redraw_filters_range_target_age_lost_fix_and_stalled_clock() {
    let mut app = Aircraft::new(42).unwrap();
    let mut screen = Screen(vec![Rgb565::BLACK; 240 * 135]);
    let mut gnss = Gnss::default();
    let fix = b"$GNGGA,123519,2612.0000,S,02802.4000,E,1,08,0.9,545.4,M,46.9,M,,*4D\r\n";
    gnss.ingest(fix, 1);
    app.request(
        NOW,
        &mut router(),
        &mut PacketIds::reserved(100, 1).unwrap(),
    )
    .unwrap()
    .unwrap();
    let mut reply = b"AR1e\0\0\0FA\x01\x02d\0\0\0".to_vec();
    for (lat, seen) in [(-261900000_i32, 55), (-261500000, 0)] {
        reply.extend(lat.to_le_bytes());
        reply.extend(280400000_i32.to_le_bytes());
        reply.push(seen);
    }
    assert!(app.receive(NOW, &packet(&reply)));
    app.draw(&mut screen, NOW, &gnss, 10000).unwrap();
    screen.label(2, 30, "-26.2000");
    screen.label(2, 41, "+28.0400");
    screen.label(2, 74, "10000 m");
    screen.label(186, 30, "5 s");
    assert_eq!(screen.targets(), 2);
    app.draw(&mut screen, NOW, &gnss, 3000).unwrap();
    assert_eq!(screen.targets(), 1);
    app.draw(&mut screen, Time { ms: 2000, ..NOW }, &gnss, 3000)
        .unwrap();
    screen.label(186, 30, "6 s");
    assert_eq!(screen.targets(), 0);
    app.draw(&mut screen, Time { ms: 12000, ..NOW }, &gnss, 10000)
        .unwrap();
    assert_eq!(screen.targets(), 0);
    gnss.ingest(fix, 56);
    app.draw(&mut screen, Time { ms: 56000, ..NOW }, &gnss, 10000)
        .unwrap();
    assert_eq!(screen.targets(), 1);
    app.draw(&mut screen, Time { ms: 57000, ..NOW }, &gnss, 10000)
        .unwrap();
    assert_eq!(screen.targets(), 0);
    screen.label(186, 30, "Expired");
    assert!(!gnss.sharing());
}
