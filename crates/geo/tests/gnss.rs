use finch_geo::{FIX_TTL_S, Gnss, Point, Quality};

const GGA: &[u8] = b"$GNGGA,123519,2612.0000,S,02802.4000,E,1,08,0.9,545.4,M,46.9,M,,*4D\r\n";
const RMC: &[u8] = b"$GPRMC,123519,A,4807.038,N,01131.000,W,022.4,084.4,230394,003.1,W*78\n";

#[test]
fn opt_in_is_volatile_and_expiry_is_independent() {
    let mut gps = Gnss::default();
    assert_eq!(gps.last_fix(), None);
    for chunk in GGA.chunks(3) {
        gps.ingest(chunk, 20);
    }
    let fix = gps.fresh_fix(20).unwrap();
    assert_eq!(fix.point, Point::new(-262000000, 280400000).unwrap());
    assert_eq!(fix.quality, Quality::Gps);
    assert_eq!(gps.position_payload(20), None);
    gps.set_sharing(true);
    // meshtastic.protobuf.mesh_pb2.Position(..., location_source=2).SerializeToString()
    assert_eq!(
        gps.position_payload(20 + FIX_TTL_S),
        Some(*b"\x0d\x80\x32\x62\xf0\x15\x80\x90\xb6\x10\x28\x02")
    );
    assert_eq!(gps.position_payload(19), None);
    assert_eq!(gps.position_payload(21 + FIX_TTL_S), None);
    assert_eq!(gps.last_fix(), Some(fix));
    gps.ingest(RMC, 50);
    assert_eq!(
        gps.fresh_fix(50).unwrap().point,
        Point::new(481173000, -115166667).unwrap()
    );
    assert!(gps.position_payload(50).is_some());
    gps.set_sharing(false);
    assert_eq!(gps.position_payload(50), None);
    gps.set_sharing(true);
    gps = Gnss::default();
    assert!(!gps.sharing());
    assert!(gps.last_fix().is_none());
}

#[test]
fn resync_and_loss_of_fix() {
    let mut gps = Gnss::default();
    gps.ingest(b"$", 0);
    gps.ingest(&[b'x'; 500], 0);
    gps.ingest(RMC, 1);
    assert!(gps.fresh_fix(1).is_some());
    gps.ingest(b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n", 2);
    assert!(gps.last_fix().is_none());
    gps.ingest(GGA, 3);
    let mut corrupt = RMC.to_vec();
    corrupt[18] = b'1';
    gps.ingest(&corrupt, 9);
    assert_eq!(gps.last_fix().unwrap().received_s, 3);
    gps.ingest(b"$GNGGA,123520,,,,,0,00,99.9,,,,,,*68\n", 10);
    assert!(gps.last_fix().is_none());
}

#[test]
fn reject_bad_coordinates_and_simulated_fixes() {
    for fields in [
        "9000.0001,N,00000.0,E,1",
        "1260.0,S,18000.0,E,1",
        "1234.0,S,18000.1,W,2",
        "1234.0,E,03000.0,S,1",
        "1234.0,N,01234.1,E,8",
    ] {
        let body = format!("GPGGA,123520,{fields},10,1.2,0,M,0,M,,");
        let xor = body.bytes().fold(0, |x, b| x ^ b);
        let mut gps = Gnss::default();
        gps.ingest(format!("${body}*{xor:02X}\n").as_bytes(), 1);
        assert!(gps.last_fix().is_none());
    }
}

#[test]
fn decode_node_position_with_other_meshtastic_fields() {
    let packet = b"\x0d\x80\x32\x62\xf0\x15\x80\x90\xb6\x10\x18\xec\xff\xff\xff\xff\xff\xff\xff\xff\x01\x25\xf4\x01\x00\x00\x28\x02\xb8\x01\x20";
    assert_eq!(Point::decode(packet), Point::new(-262000000, 280400000));
    for n in 0..10 {
        assert_eq!(Point::decode(&packet[..n]), None);
    }
    assert_eq!(Point::decode(&packet[..18]), None);
    assert_eq!(Point::decode(&[0xff; 100]), None);
    assert_eq!(Point::decode(b"\x0d\0\0\0\x7f\x15\0\0\0\0"), None);
}

fn rmc(time: &str, date: &str, mode: &str) -> Vec<u8> {
    let body = format!("GNRMC,{time},A,0000.0,N,00000.0,E,,,{date},,,{mode}");
    let xor = body.bytes().fold(0, |a, b| a ^ b);
    format!("${body}*{xor:02X}\r\n").into_bytes()
}

#[test]
fn only_checked_active_rmc_advances_utc() {
    let mut gps = Gnss::default();
    assert_eq!(gps.fresh_utc(0), None);
    gps.ingest(RMC, 1);
    assert_eq!(gps.fresh_utc(1), Some(764426119));
    let leap = rmc("235959.999", "290224", "A");
    for chunk in leap.chunks(2) {
        gps.ingest(chunk, 2);
    }
    assert_eq!(gps.fresh_utc(1), None);
    assert_eq!(gps.fresh_utc(2), Some(1709251199));
    let mut corrupt = leap.clone();
    corrupt[7] = b'0';
    gps.ingest(&corrupt, 4);
    gps.ingest(&leap, 6);
    gps.ingest(GGA, 10);
    assert_eq!(gps.fresh_utc(12), Some(1709251209));
    assert_eq!(gps.fresh_utc(13), None);
    assert!(gps.fresh_fix(13).is_some());
    for invalid in [
        rmc("240000", "010125", "A"),
        rmc("126000", "010125", "A"),
        rmc("235960", "010125", "A"),
        rmc("123456.", "010125", "A"),
        rmc("123456.0x", "010125", "A"),
        rmc("1", "010125", "A"),
        rmc("123456", "290223", "A"),
        rmc("123456", "310424", "A"),
        rmc("123456", "000024", "A"),
        rmc("123456", "011324", "A"),
        rmc("123456", "010125", "S"),
        rmc("123456", "010125", "E"),
        b"$GNRMC,123521,V,,,,,,,230394,,,N*44\r\n".to_vec(),
        b"$GNGGA,123520,,,,,0,00,99.9,,,,,,*68\n".to_vec(),
    ] {
        gps.ingest(RMC, 20);
        assert!(gps.fresh_utc(20).is_some());
        gps.ingest(&invalid, 21);
        assert_eq!(gps.fresh_utc(21), None);
    }
}
