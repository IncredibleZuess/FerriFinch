use finch_mesh::*;

fn vector(i: usize) -> Vec<u8> {
    let line = include_str!("vectors.hex").lines().nth(i).unwrap();
    (0..line.len())
        .step_by(2)
        .map(|j| u8::from_str_radix(&line[j..j + 2], 16).unwrap())
        .collect()
}

fn check(i: usize, psk: &[u8], header: Header, message: Message<'_>) {
    let channel = Channel::new("LongFast", psk).unwrap();
    let raw = vector(i);
    assert_eq!(channel.encode(header, message).unwrap().as_bytes(), raw);
    let mut scratch = [0; MAX_DATA];
    let packet = channel.decode(&raw, &mut scratch).unwrap();
    assert_eq!(packet.header, header);
    assert!(packet.message == message);
}

const FROM: u32 = 0x12345678;

#[test]
fn upstream_protobuf_and_openssl() {
    check(
        0,
        &[1],
        Header::new(FROM, BROADCAST, 0x89abcdef, 3),
        Message::Text("Finch 🐦"),
    );
    let mut header = Header::new(FROM, BROADCAST, 42, 2);
    header.via_mqtt = true;
    check(
        1,
        &(0..32).collect::<Vec<_>>(),
        header,
        Message::Position(Position {
            latitude_i: -12345678,
            longitude_i: 98765432,
            altitude: Some(-42),
            time: 123456,
            precision_bits: 16,
        }),
    );
    let mut header = Header::new(FROM, 123, 43, 3);
    header.want_ack = true;
    let mut image = b"FF1\x02\x63\0\0\0".to_vec();
    image.extend(0..144);
    check(2, &[1], header, Message::Private(&image));
    check(
        3,
        &[1],
        Header::new(FROM, 123, 44, 1),
        Message::Ack {
            request_id: 43,
            error: 0,
        },
    );
}

#[test]
fn wrong_key_and_ctr_malleability() {
    let mut scratch = [0; MAX_DATA];
    let mut raw = vector(0);
    let wrong = Channel::new("LongFast", &[2]).unwrap();
    assert_eq!(
        wrong.decode(&raw, &mut scratch).err(),
        Some(Error::WrongChannel)
    );
    let mut key = [0; 16];
    key[0] = 2;
    let collision = Channel::new("LongFast", &key).unwrap();
    assert_eq!(collision.hash(), raw[13]);
    assert!(collision.decode(&raw, &mut scratch).is_err());

    raw[20] ^= b'F' ^ b'P';
    let public = Channel::new("LongFast", &[1]).unwrap();
    assert!(public.decode(&raw, &mut scratch).unwrap().message == Message::Text("Pinch 🐦"));
}

#[test]
fn reject_malformed_radio_and_protobuf() {
    let channel = Channel::new("LongFast", &[1]).unwrap();
    let mut scratch = [0; MAX_DATA];
    let raw = vector(0);
    for n in 0..raw.len() - 2 {
        assert!(channel.decode(&raw[..n], &mut scratch).is_err());
    }
    assert_eq!(
        channel.decode(&[0; 256], &mut scratch).err(),
        Some(Error::TooLarge)
    );
    for (at, delta) in [(12, 4), (16, 8), (18, 1), (19, 128), (20, 255), (30, 64)] {
        let mut corrupt = raw.clone();
        corrupt[at] ^= delta;
        assert!(channel.decode(&corrupt, &mut scratch).is_err(), "byte {at}");
    }
    for key in [&[][..], &[0], &[1; 15], &[1; 17], &[1; 33]] {
        assert!(matches!(
            Channel::new("LongFast", key),
            Err(Error::InvalidChannel)
        ));
    }
}

#[test]
fn bounded_radio_payload() {
    let channel = Channel::new("LongFast", &[1]).unwrap();
    let h = Header::new(FROM, 123, 1, 7);
    let frame = channel.encode(h, Message::Private(&[7; 231])).unwrap();
    assert_eq!(frame.as_bytes().len(), 255);
    assert_eq!(
        channel.encode(h, Message::Private(&[7; 232])).err(),
        Some(Error::TooLarge)
    );
    assert_eq!(
        channel.encode(h, Message::Text(&"a".repeat(65536))).err(),
        Some(Error::TooLarge)
    );
    assert_eq!(
        channel
            .encode(Header::new(FROM, 123, 2, 8), Message::Text("x"))
            .err(),
        Some(Error::InvalidHeader)
    );
    let bad = Position {
        latitude_i: i32::MIN,
        longitude_i: 0,
        altitude: None,
        time: 0,
        precision_bits: 0,
    };
    assert_eq!(
        channel.encode(h, Message::Position(bad)).err(),
        Some(Error::Malformed)
    );
}

#[test]
fn reboot_skips_unused_ids_and_exhaustion_never_wraps() {
    let mut first = PacketIds::reserved(0, 16).unwrap();
    let persisted = first.high_water();
    assert_eq!(first.take(), Ok(1));
    let mut reboot = PacketIds::reserved(persisted, 1).unwrap();
    assert_eq!(reboot.take(), Ok(17));
    assert_eq!(reboot.take(), Err(Error::IdsExhausted));
    assert!(PacketIds::reserved(u32::MAX, 1).is_err());
    assert!(PacketIds::reserved(0, 0).is_err());
}
