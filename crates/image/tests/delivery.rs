use finch_image::{COMPLETE, Peer, Receiver, Sender, Step};

const SOURCE: [u8; 576] = [0x96; 576];

fn sender() -> Sender<'static> {
    Sender::new(
        Peer::new(2).unwrap(),
        42,
        &SOURCE,
        100u32.try_into().unwrap(),
    )
}

// Upstream RadioInterface::computeTimeOnAirMsec, before truncation.
// SF11, BW250, CR4/5, explicit header, CRC, 16-symbol preamble.
// Mesh header 16, PRIVATE_APP key + varint 3, payload key 1, length varint 1 or 2.
fn airtime_us(payload: usize) -> usize {
    let pl = 16 + 3 + 1 + if payload >= 128 { 2 } else { 1 } + payload;
    let blocks = (8 * pl + 28 + 16 - 4 * 11).div_ceil(4 * 11);
    (16 + 8 + 5 * blocks) * 8192 + 4 * 8192 + 2048
}

fn transfer(drop_first: u8, lose_ack: bool) -> (usize, usize, usize) {
    let mut tx = sender();
    let mut rx = Receiver::new(Peer::new(1).unwrap(), 2000);
    let (mut data, mut replies, mut airtime) = (0, 0, 0);
    for now in (0..=1200).step_by(100) {
        match tx.poll(now) {
            Step::Send(packet) => {
                data += 1;
                airtime += airtime_us(packet.len());
                if data <= 4 && drop_first & (1 << packet[3]) != 0 {
                    continue;
                }
                let update = rx.receive(1, now, &packet).unwrap();
                if let Some(reply) = update.reply {
                    replies += 1;
                    airtime += airtime_us(reply.len());
                    if !lose_ack || replies > 1 {
                        assert!(tx.receipt(2, &reply));
                    }
                }
            }
            Step::Delivered => {
                assert_eq!(rx.image().unwrap(), &SOURCE);
                return (data, replies, airtime);
            }
            other => panic!("{other:?}"),
        }
    }
    panic!("sender did not finish")
}

#[test]
fn recover_every_initial_loss_pattern_and_lost_receipts() {
    let baseline = 4 * airtime_us(152);
    println!("four FF1 packets: {baseline} us");
    for lost in 0..=COMPLETE {
        let (data, replies, airtime) = transfer(lost, false);
        assert_eq!(data, 4 + lost.count_ones() as usize);
        assert_eq!(replies, if lost & 7 == 0 { 1 } else { 2 });
        println!(
            "loss mask {lost:x}: {data} data, {replies} receipts, +{} us",
            airtime - baseline
        );
        let (data, _, _) = transfer(lost, true);
        assert!(data <= 9);
    }
    assert_eq!(transfer(0, true).0, 5);
}

#[test]
fn bounded_failure_and_late_receipt() {
    let mut tx = sender();
    let full = *b"FFA\x0f\x2a\0\0\0";
    for slot in 0..12 {
        assert!(matches!(tx.poll(slot * 100), Step::Send(_)));
        assert_eq!(tx.poll(slot * 100 + 99), Step::WaitUntil(slot * 100 + 100));
    }
    assert_eq!(tx.poll(1200), Step::Incomplete { confirmed: 0 });
    assert!(!tx.receipt(2, &full));
    assert_eq!(tx.poll(2000), Step::Incomplete { confirmed: 0 });
}

#[test]
fn reject_spoofed_stale_regressing_and_premature_confirmation() {
    let mut tx = sender();
    let full = *b"FFA\x0f\x2a\0\0\0";
    for now in [0, 100, 200, 300] {
        assert!(!tx.receipt(2, &full));
        assert!(matches!(tx.poll(now), Step::Send(_)));
    }
    assert!(!tx.receipt(1, &full));
    assert!(!tx.receipt(2, &full[..7]));
    for index in [0, 3, 4] {
        let mut bad = full;
        bad[index] ^= 0x80;
        assert!(!tx.receipt(2, &bad));
    }
    let mut partial = full;
    partial[3] = 13;
    assert!(tx.receipt(2, &partial));
    partial[3] = 11;
    assert!(!tx.receipt(2, &partial));
    for now in [400, 500] {
        let Step::Send(packet) = tx.poll(now) else {
            panic!()
        };
        assert_eq!(packet[3], 1);
    }
    assert_eq!(tx.poll(600), Step::Incomplete { confirmed: 13 });
}
