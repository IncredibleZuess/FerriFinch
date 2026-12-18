use finch_phone::*;

const POSITION: Position = Position {
    latitude_i: -123,
    longitude_i: 456,
    altitude: Some(-5),
    time: 42,
};

fn fixture(name: &str) -> Vec<u8> {
    let hex = include_str!("fixtures.txt")
        .lines()
        .find_map(|l| {
            let (key, value) = l.split_once(' ')?;
            (key == name).then_some(value)
        })
        .unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn session() -> Session<'static> {
    Session::new(Profile {
        local: Node {
            num: 0x12345678,
            long_name: "Finch",
            short_name: "FF",
            position: None,
        },
        peers: &[Node {
            num: 0x11223344,
            long_name: "Peer",
            short_name: "P",
            position: Some(POSITION),
        }],
        firmware_version: "2.7.0-test",
        channels: &["test"],
        region: 1,
        modem_preset: 0,
        hop_limit: 3,
        tx_enabled: true,
    })
    .unwrap()
}

fn sync(s: &mut Session, nonce: &str, expected: &[&str]) {
    assert_eq!(s.write(&fixture(nonce)), Ok(Action::Sync));
    assert!(!s.is_live());
    for name in expected {
        assert_eq!(s.read().unwrap().as_slice(), fixture(name), "{name}");
    }
    assert!(s.is_live());
}

fn live() -> Session<'static> {
    let mut s = session();
    s.authenticated();
    sync(
        &mut s,
        "sync",
        &[
            "my_info", "local", "metadata", "channel", "config", "peer", "done",
        ],
    );
    s
}

fn incoming(packet: Packet) -> Incoming {
    Incoming {
        from: 0x11223344,
        rx_time: 99,
        packet,
    }
}

#[test]
fn upstream_packets_in_both_directions() {
    let mut s = live();
    for (name, payload) in [
        ("text", Payload::Text("hello 🐦".try_into().unwrap())),
        ("position", Payload::Position(POSITION)),
        (
            "max",
            Payload::Text("x".repeat(233).as_str().try_into().unwrap()),
        ),
    ] {
        let count = s.from_num().unwrap();
        assert_eq!(s.write(&fixture(&format!("to_{name}"))), Ok(Action::Queued));
        let packet = s.pop_command().unwrap();
        assert_eq!(
            packet,
            Packet {
                to: u32::MAX,
                channel: 0,
                id: 42,
                want_ack: true,
                want_response: false,
                hop_limit: 3,
                payload
            }
        );
        s.enqueue(&incoming(packet)).unwrap();
        assert_eq!(s.from_num(), Ok(count + 1));
        assert_eq!(
            s.read().unwrap().as_slice(),
            fixture(&format!("from_{name}"))
        );
        assert!(s.read().unwrap().is_empty());
    }
}

#[test]
fn disconnect_requires_authentication_and_fresh_sync() {
    let mut s = live();
    s.write(&fixture("to_text")).unwrap();
    let msg = incoming(s.pop_command().unwrap());
    s.enqueue(&msg).unwrap();
    s.write(&fixture("to_position")).unwrap();
    assert_eq!(s.write(&[32, 1]), Ok(Action::Disconnect));
    assert_eq!(s.write(&fixture("sync")), Err(Error::Unauthorized));
    assert_eq!(s.read(), Err(Error::Unauthorized));
    assert_eq!(s.from_num(), Err(Error::Unauthorized));
    assert_eq!(s.enqueue(&msg), Err(Error::Unauthorized));
    assert!(s.pop_command().is_none());
    s.authenticated();
    assert_eq!(s.write(&fixture("to_text")), Err(Error::NotSynced));
    sync(
        &mut s,
        "sync69420",
        &[
            "my_info",
            "local",
            "metadata",
            "channel",
            "config",
            "done69420",
        ],
    );
    sync(&mut s, "sync69421", &["local", "peer", "done69421"]);
    assert!(s.read().unwrap().is_empty());
    assert_eq!(s.write(&[58, 0]), Ok(Action::Heartbeat));
    s.write(&fixture("sync")).unwrap();
    s.read().unwrap();
    sync(
        &mut s,
        "sync0",
        &[
            "my_info", "local", "metadata", "channel", "config", "peer", "done0",
        ],
    );
}

#[test]
fn bad_input_cannot_dispatch_or_reset_sync() {
    let mut s = live();
    for (name, err) in [
        ("long", Error::TooLong),
        ("invalid", Error::Malformed),
        ("admin", Error::Unsupported),
        ("badpos", Error::Malformed),
    ] {
        assert_eq!(s.write(&fixture(&format!("to_{name}"))), Err(err));
    }
    let packet = fixture("to_max");
    for len in 0..packet.len() {
        assert!(s.write(&packet[..len]).is_err());
    }
    for bytes in [
        &[0xff; 10][..],
        &[24, 128, 128, 128, 128, 16],
        &[24, 1, 32, 1],
        &[10, 255, 255, 255, 255, 15],
        &[0; 505],
    ] {
        assert!(s.write(bytes).is_err());
    }
    assert!(s.pop_command().is_none());
    assert!(s.is_live());
}

#[test]
fn full_queues_preserve_accepted_packets() {
    let mut s = live();
    for _ in 0..4 {
        s.write(&fixture("to_text")).unwrap();
    }
    assert_eq!(s.write(&fixture("to_position")), Err(Error::Full));
    let msg = incoming(s.pop_command().unwrap());
    s.write(&fixture("sync69421")).unwrap();
    for _ in 0..4 {
        s.enqueue(&msg).unwrap();
    }
    let count = s.from_num();
    assert_eq!(s.enqueue(&msg), Err(Error::Full));
    assert_eq!(s.from_num(), count);
    for name in [
        "local",
        "peer",
        "done69421",
        "from_text",
        "from_text",
        "from_text",
        "from_text",
    ] {
        assert_eq!(s.read().unwrap().as_slice(), fixture(name));
    }
    assert!(s.read().unwrap().is_empty());
}

#[test]
fn radio_changes_coalesce_and_survive_resync() {
    let mut s = live();
    let before = s.from_num().unwrap();
    s.set_radio(1, false);
    s.set_radio(3, false);
    s.set_radio(3, false);
    assert_eq!(s.from_num(), Ok(before + 2));
    let config = s.read().unwrap();
    assert_eq!(&config[..], &[42, 8, 50, 6, 8, 1, 56, 3, 64, 3]);
    assert!(s.read().unwrap().is_empty());
    s.disconnect();
    s.authenticated();
    s.write(&fixture("sync")).unwrap();
    for _ in 0..4 {
        s.read().unwrap();
    }
    assert_eq!(s.read().unwrap(), config);
    s.set_radio(1, true);
    while !s.is_live() {
        s.read().unwrap();
    }
    assert_eq!(&s.read().unwrap()[..], fixture("config"));
}
