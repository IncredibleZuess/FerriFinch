use finch_image::{COMPLETE, Peer, Receiver, Rendering, encode, pack};

fn receiver() -> Receiver {
    Receiver::new(Peer::new(7).unwrap(), 100)
}

#[test]
#[ignore = "requires Python with prototype requirements"]
fn python_parity() {
    let out = std::process::Command::new("python")
        .args(["-B", "tests/reference.py"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    const CASE: usize = 4608 + 4 * (152 + 576);
    assert_eq!(out.stdout.len(), 3 * CASE);
    for case in out.stdout.as_chunks::<CASE>().0 {
        let (luma, frames) = case.split_at(4608);
        let source = &pack(luma.try_into().unwrap(), Rendering::Threshold);
        let mut rx = receiver();
        for (pass, frame) in [0, 3, 1, 2].into_iter().zip(frames.as_chunks::<728>().0) {
            let (packet, display) = frame.split_at(152);
            assert_eq!(encode(source, 0x89abcdef, pass).unwrap(), packet);
            assert!(rx.receive(7, 0, packet).unwrap().changed);
            assert_eq!(rx.image().unwrap(), display);
        }
        assert_eq!(rx.image().unwrap(), source);
    }
}

#[test]
fn every_order_and_duplicate_preserves_early_samples() {
    let source = core::array::from_fn(|i| (i * 73 + 9) as u8);
    let mut orders = 0;
    for n in 0..256 {
        let order = [0, 2, 4, 6].map(|shift| ((n >> shift) & 3) as u8);
        if order.iter().fold(0, |mask, p| mask | (1 << p)) != COMPLETE {
            continue;
        }
        orders += 1;
        let mut rx = receiver();
        let mut seen = 0;
        for p in order {
            let packet = encode(&source, 0, p).unwrap();
            let result = rx.receive(7, 1, &packet).unwrap();
            seen |= 1 << p;
            assert_eq!(result.seen, seen);
            assert!(result.changed);
            let duplicate = encode(&[0; 576], 0, p).unwrap();
            assert!(!rx.receive(7, 2, &duplicate).unwrap().changed);
            assert_eq!(rx.image().is_some(), seen & 1 != 0);
        }
        assert_eq!(rx.image().unwrap(), &source);
    }
    assert_eq!(orders, 24);
}

#[test]
fn invalid_foreign_and_competing_packets_leave_preview_intact() {
    assert!(Peer::new(0).is_none() && Peer::new(u32::MAX).is_none());
    assert!(encode(&[0; 576], 1, 4).is_none());
    let mut rx = receiver();
    let mut packet = encode(&[0; 576], 1, 0).unwrap();
    assert!(rx.receive(8, 0, &packet).is_none());
    let mut preview = encode(&[0x55; 576], 1, 0).unwrap();
    assert_eq!(preview[8..], [255; 144]);
    rx.receive(7, 0, &preview).unwrap();
    assert!(
        rx.receive(7, 1, &encode(&[0; 576], 2, 0).unwrap())
            .is_none()
    );
    packet[3] = 2;
    assert!(rx.receive(8, 1, &packet).is_none());
    for len in 0..152 {
        assert!(rx.receive(7, 1, &packet[..len]).is_none());
    }
    packet[0] = 0;
    assert!(rx.receive(7, 1, &packet).is_none());
    preview[3] = 4;
    assert!(rx.receive(7, 1, &preview).is_none());
    assert_eq!(rx.image().unwrap(), &[255; 576]);
}

#[test]
fn timeout_is_absolute_and_retired_ids_cannot_replace_a_new_frame() {
    let packet = |id, p| encode(&[id as u8; 576], id, p).unwrap();
    let mut rx = receiver();
    rx.receive(7, 0, &packet(0, 0)).unwrap();
    rx.receive(7, 99, &packet(0, 1)).unwrap();
    assert_eq!(rx.expire(100), Some(0));
    assert!(rx.image().is_none());
    assert!(rx.receive(7, 101, &packet(0, 0)).is_none());
    for id in 1..=9 {
        for p in 0..4 {
            rx.receive(7, 102, &packet(id, p)).unwrap();
        }
    }
    assert_eq!(rx.expire(300), None);
    for id in 1..=8 {
        assert!(rx.receive(7, 301, &packet(id, 0)).is_none());
    }
    assert_eq!(rx.image().unwrap(), &[9; 576]);
    assert!(rx.receive(7, 302, &packet(0, 3)).is_some());
    assert!(rx.image().is_none());
    assert!(rx.receive(7, 402, &packet(0, 0)).is_none());
}
