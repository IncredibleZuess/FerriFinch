use finch_mesh::*;

const A: u32 = 0x101;
const B: u32 = 0x200;
const C: u32 = 0x303;

fn channel() -> Channel {
    Channel::new("LongFast", &[1]).unwrap()
}
fn ids() -> PacketIds {
    PacketIds::reserved(0, 100).unwrap()
}
fn policy(relay: bool) -> Policy {
    Policy {
        hops: 1,
        relay,
        retry_ms: 100,
        retries: 2,
        history_ms: 500,
    }
}

type Node = Router<8, 1>;
fn node(id: u32) -> Node {
    Node::new(id, channel(), policy(id == B)).unwrap()
}

#[test]
fn three_nodes_lost_ack_and_encrypted_retry() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let (mut ai, mut bi, mut ci) = (ids(), ids(), ids());
    let mut scratch = [0; MAX_DATA];
    let message = Message::Private(b"FF1\0");
    let sent = a.send(0, &mut ai, C, message, true).unwrap();
    let at_b = b
        .receive(1, &mut bi, sent.as_bytes(), &mut scratch)
        .unwrap();
    assert!(at_b.inbox.is_none());
    let via_b = at_b.transmit.unwrap();
    assert_eq!(
        &via_b.as_bytes()[HEADER_LEN..],
        &sent.as_bytes()[HEADER_LEN..]
    );
    let (h, _) = Header::parse(via_b.as_bytes()).unwrap();
    assert_eq!(
        (h.from, h.to, h.id, h.hop_limit, h.hop_start, h.relay_node),
        (A, C, 1, 0, 1, 0xff)
    );
    assert!(
        b.receive(2, &mut bi, sent.as_bytes(), &mut scratch)
            .unwrap()
            .transmit
            .is_none()
    );

    let at_c = c
        .receive(3, &mut ci, via_b.as_bytes(), &mut scratch)
        .unwrap();
    assert!(at_c.inbox.unwrap().message == message);
    let lost_ack = at_c.transmit.unwrap();
    assert!(a.poll(99).is_none());
    let retry = a.poll(100).unwrap().transmit.unwrap();
    assert_eq!(retry.as_bytes(), sent.as_bytes());
    let via_b = b
        .receive(101, &mut bi, retry.as_bytes(), &mut scratch)
        .unwrap()
        .transmit
        .unwrap();
    let dup = c
        .receive(103, &mut ci, via_b.as_bytes(), &mut scratch)
        .unwrap();
    assert!(dup.inbox.is_none());
    let ack = dup.transmit.unwrap();
    assert_ne!(lost_ack.as_bytes(), ack.as_bytes());
    let reply = b
        .receive(104, &mut bi, ack.as_bytes(), &mut scratch)
        .unwrap()
        .transmit
        .unwrap();
    let at_a = a
        .receive(105, &mut ai, reply.as_bytes(), &mut scratch)
        .unwrap();
    assert_eq!(
        at_a.receipt,
        Some(Receipt {
            request_id: 1,
            error: 0
        })
    );
    assert!(at_a.inbox.is_none() && at_a.transmit.is_none());
    assert!(a.poll(300).is_none());
}

#[test]
fn bounded_queue_loss_expiry_and_delayed_poll() {
    let mut a = node(A);
    let mut ai = ids();
    let message = Message::Text("test");
    let sent = a.send(1, &mut ai, C, message, true).unwrap();
    assert_eq!(
        a.send(2, &mut ai, B, message, true).err(),
        Some(Error::QueueFull)
    );
    for at in [101, 201] {
        let retry = a.poll(at).unwrap();
        assert_eq!(retry.id, 1);
        assert_eq!(retry.transmit.unwrap().as_bytes(), sent.as_bytes());
        assert!(a.poll(at).is_none());
    }
    let late = channel()
        .encode(
            Header::new(C, A, 42, 0),
            Message::Ack {
                request_id: 1,
                error: 0,
            },
        )
        .unwrap();
    assert!(
        a.receive(301, &mut ai, late.as_bytes(), &mut [0; MAX_DATA])
            .unwrap()
            .receipt
            .is_none()
    );
    let timeout = a.poll(301).unwrap();
    assert_eq!(timeout.id, 1);
    assert!(timeout.transmit.is_none());
    a.send(302, &mut ai, C, message, true).unwrap();
    assert!(a.poll(900).unwrap().transmit.is_none());
    assert!(a.poll(900).is_none());
}

#[test]
fn receipt_requires_destination_sender_and_request_id() {
    let mut a = node(A);
    let mut ai = ids();
    a.send(0, &mut ai, C, Message::Private(b"x"), true).unwrap();
    for (id, from, to, request_id) in [(1, B, A, 1), (2, C, B, 1), (3, C, A, 2), (4, C, A, 1)] {
        let ack = channel()
            .encode(
                Header::new(from, to, id, 0),
                Message::Ack {
                    request_id,
                    error: 6,
                },
            )
            .unwrap();
        let receipt = a
            .receive(1, &mut ai, ack.as_bytes(), &mut [0; MAX_DATA])
            .unwrap()
            .receipt;
        assert_eq!(
            receipt,
            (id == 4).then_some(Receipt {
                request_id: 1,
                error: 6
            })
        );
    }
    assert!(a.poll(100).is_none());
}

#[test]
fn bidirectional_broadcast_stops_after_one_relay() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let (mut ai, mut bi, mut ci) = (ids(), ids(), ids());
    let mut scratch = [0; MAX_DATA];
    let sent = a
        .send(0, &mut ai, BROADCAST, Message::Text("hi"), false)
        .unwrap();
    let relay = b
        .receive(1, &mut bi, sent.as_bytes(), &mut scratch)
        .unwrap();
    assert!(relay.inbox.unwrap().message == Message::Text("hi"));
    let relayed = relay.transmit.unwrap();
    let rx = c
        .receive(2, &mut ci, relayed.as_bytes(), &mut scratch)
        .unwrap();
    assert!(rx.inbox.unwrap().message == Message::Text("hi"));
    assert!(rx.transmit.is_none());
    assert!(
        a.receive(2, &mut ai, relayed.as_bytes(), &mut scratch)
            .unwrap()
            .inbox
            .is_none()
    );
    let reply = c
        .send(3, &mut ci, BROADCAST, Message::Text("hello"), false)
        .unwrap();
    let back = b
        .receive(4, &mut bi, reply.as_bytes(), &mut scratch)
        .unwrap()
        .transmit
        .unwrap();
    let rx = a
        .receive(5, &mut ai, back.as_bytes(), &mut scratch)
        .unwrap();
    assert!(rx.inbox.unwrap().message == Message::Text("hello"));
    let mut other = Node::new(404, channel(), policy(true)).unwrap();
    assert!(
        other
            .receive(6, &mut ids(), back.as_bytes(), &mut scratch)
            .unwrap()
            .transmit
            .is_none()
    );
}

#[test]
fn history_expiry_and_fifo_eviction() {
    let mut b = Router::<2, 0>::new(B, channel(), policy(true)).unwrap();
    let mut bi = ids();
    let mut scratch = [0; MAX_DATA];
    for (time, id, new) in [
        (0, 1, true),
        (499, 1, false),
        (500, 1, true),
        (501, 2, true),
        (502, 3, true),
        (503, 1, true),
    ] {
        let frame = channel()
            .encode(Header::new(A, BROADCAST, id, 1), Message::Text("x"))
            .unwrap();
        let rx = b
            .receive(time, &mut bi, frame.as_bytes(), &mut scratch)
            .unwrap();
        assert_eq!(rx.inbox.is_some(), new);
        assert_eq!(rx.transmit.is_some(), new);
    }
}

#[test]
fn next_hop_and_relay_switch() {
    let mut scratch = [0; MAX_DATA];
    let mut bi = ids();
    let mut header = Header::new(A, C, 42, 3);
    header.next_hop = 7;
    let mut b = node(B);
    let frame = channel().encode(header, Message::Text("x")).unwrap();
    assert!(
        b.receive(0, &mut bi, frame.as_bytes(), &mut scratch)
            .unwrap()
            .transmit
            .is_none()
    );
    header.next_hop = 0xff;
    let frame = channel().encode(header, Message::Text("x")).unwrap();
    let mut quiet = Node::new(B, channel(), policy(false)).unwrap();
    assert!(
        quiet
            .receive(0, &mut bi, frame.as_bytes(), &mut scratch)
            .unwrap()
            .transmit
            .is_none()
    );
    let relayed = b
        .receive(1, &mut bi, frame.as_bytes(), &mut scratch)
        .unwrap()
        .transmit
        .unwrap();
    let (header, _) = Header::parse(relayed.as_bytes()).unwrap();
    assert_eq!((header.next_hop, header.hop_limit), (0, 2));
}

#[test]
fn rejected_frames_and_id_exhaustion_do_not_poison_history() {
    let mut receiver = node(C);
    let mut ai = ids();
    let mut ci = PacketIds::reserved(0, 1).unwrap();
    ci.take().unwrap();
    let mut scratch = [0; MAX_DATA];
    let sent = node(A)
        .send(0, &mut ai, C, Message::Private(b"x"), true)
        .unwrap();
    let raw = sent.as_bytes();
    assert!(
        receiver
            .receive(0, &mut ci, &raw[..17], &mut scratch)
            .is_err()
    );
    assert_eq!(
        receiver.receive(1, &mut ci, raw, &mut scratch).err(),
        Some(Error::IdsExhausted)
    );
    let mut fresh = PacketIds::reserved(1, 10).unwrap();
    let delivery = receiver.receive(2, &mut fresh, raw, &mut scratch).unwrap();
    assert!(delivery.inbox.is_some() && delivery.transmit.is_some());
    let repeated = receiver.receive(3, &mut fresh, raw, &mut scratch).unwrap();
    assert!(repeated.inbox.is_none() && repeated.transmit.is_none());
}
