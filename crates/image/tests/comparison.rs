use finch_image::{Bitmap, Peer, Receiver, Rendering, encode, pack};

fn errors(a: &Bitmap, b: &Bitmap) -> u32 {
    a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
}

// Average absolute error in the mean brightness of each 4x4 cell.
fn tone_error(luma: &[u8; 4608], frame: &Bitmap) -> f32 {
    let mut cells = [0i32; 288];
    for (i, value) in luma.iter().enumerate() {
        let on = (frame[i / 8] >> (i % 8)) & 1;
        cells[i / 384 * 24 + i % 96 / 4] += i32::from(*value) - 255 * i32::from(on);
    }
    cells.iter().map(|n| n.unsigned_abs()).sum::<u32>() as f32 / 4608.
}

fn decode(source: &Bitmap, passes: u8) -> Bitmap {
    let mut rx = Receiver::new(Peer::new(1).unwrap(), 100);
    for p in 0..passes {
        rx.receive(1, 0, &encode(source, 42, p).unwrap()).unwrap();
    }
    *rx.image().unwrap()
}

#[test]
fn photo_tones_and_missing_final_pass() {
    for (name, luma) in [
        ("cat", include_bytes!("data/Cat.gray")),
        ("owl", include_bytes!("data/Owl.gray")),
    ] {
        let results = [Rendering::Threshold, Rendering::Bayer4].map(|mode| {
            let source = pack(luma, mode);
            let preview = decode(&source, 1);
            let partial = decode(&source, 3);
            assert_eq!(decode(&source, 4), source);
            let error = tone_error(luma, &source);
            let missing = errors(&source, &partial);
            println!(
                "{name} {mode:?}: preview {:.2}, final {error:.2}, missing pass 3 {missing} pixels",
                tone_error(luma, &preview)
            );
            (error, missing)
        });
        assert!(results[1].0 < results[0].0);
        assert!(results[1].1 > results[0].1);
    }
}

// Test-only delta format. A 13-byte envelope reserves magic, base ID,
// frame ID, part number and part count. Each 8x8 tile costs 9 bytes.
fn delta(base: &Bitmap, next: &Bitmap) -> Vec<Vec<u8>> {
    let mut tiles = Vec::new();
    for id in 0..72 {
        let offset = id / 12 * 96 + id % 12;
        if (0..8).any(|y| base[offset + y * 12] != next[offset + y * 12]) {
            tiles.push(id);
        }
    }
    tiles
        .chunks(15)
        .map(|ids| {
            let mut packet = vec![0; 13];
            for &id in ids {
                packet.push(id as u8);
                for y in 0..8 {
                    packet.push(next[id / 12 * 96 + id % 12 + y * 12]);
                }
            }
            assert!(packet.len() <= 152);
            packet
        })
        .collect()
}

fn apply(frame: &mut Bitmap, packets: &[Vec<u8>]) {
    for packet in packets {
        for tile in packet[13..].as_chunks::<9>().0 {
            let id = usize::from(tile[0]);
            for y in 0..8 {
                frame[(id / 12 * 8 + y) * 12 + id % 12] = tile[1 + y];
            }
        }
    }
}

#[test]
fn repeated_maps_and_stale_base() {
    let [a, b, c] = [
        include_bytes!("data/map0.bits"),
        include_bytes!("data/map1.bits"),
        include_bytes!("data/map2.bits"),
    ];
    for map in [a, b, c] {
        let luma = core::array::from_fn(|i| ((map[i / 8] >> (i % 8)) & 1) * 255);
        for mode in [Rendering::Threshold, Rendering::Bayer4] {
            assert_eq!(&pack(&luma, mode), map);
        }
    }
    assert!(delta(a, a).is_empty());
    for (base, next) in [(a, b), (b, c)] {
        let packets = delta(base, next);
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].len(), 49);
        let mut frame = *base;
        apply(&mut frame, &packets);
        assert_eq!(&frame, next);
        println!(
            "map: {} bytes, dropped delta {} stale pixels, dropped pass 3 {} wrong pixels",
            packets[0].len(),
            errors(base, next),
            errors(&decode(next, 3), next)
        );
    }
    let mut stale = *a;
    apply(&mut stale, &delta(b, c));
    println!("stale base: {} wrong pixels", errors(&stale, c));
    assert_eq!(errors(&stale, c), 9);
    assert_eq!(&decode(c, 4), c);
    let all = delta(a, &a.map(|b| !b));
    assert_eq!(all.len(), 5);
    assert_eq!(all.iter().map(Vec::len).sum::<usize>(), 713);
}
