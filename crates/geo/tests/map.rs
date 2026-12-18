use finch_geo::{FIX_TTL_S, Gnss, Map, NODE_TTL_S, Plot, Point};

fn observer(lon: &str, time: u64) -> Gnss {
    let mut gps = Gnss::default();
    let body = format!("GPGGA,123520,0000.000,N,{lon},E,1,10,1.2,0,M,0,M,,");
    let xor = body.bytes().fold(0, |x, b| x ^ b);
    gps.ingest(format!("${body}*{xor:02X}\n").as_bytes(), time);
    gps
}

#[test]
fn north_up_one_degree_and_zoom() {
    let gps = observer("00000.000", 0);
    let map = Map::new(&gps, 0, 120000).unwrap();
    assert_eq!(
        map.node(map.observer(), 0),
        Some(Plot {
            x: 120,
            y: 67,
            distance_m: 0
        })
    );
    for (lat, lon, x, y) in [
        (1, 0, 120, 11),
        (-1, 0, 120, 123),
        (0, 1, 176, 67),
        (0, -1, 64, 67),
    ] {
        let point = Point::new(lat * 10_000_000, lon * 10_000_000).unwrap();
        assert_eq!(
            map.node(point, 0),
            Some(Plot {
                x,
                y,
                distance_m: 111195
            })
        );
    }
    let east = Point::new(0, 5_000_000).unwrap();
    assert_eq!(map.node(east, 0).unwrap().x, 148);
    assert_eq!(
        Map::new(&gps, 0, 60000).unwrap().node(east, 0).unwrap().x,
        176
    );
    assert_eq!(Map::new(&gps, 0, 50000).unwrap().node(east, 0), None);
    assert!(!gps.sharing());
}

#[test]
fn date_line_and_expiry() {
    let now = NODE_TTL_S + 1;
    assert!(Map::new(&Gnss::default(), now, 5000).is_none());
    let gps = observer("17959.400", now);
    assert!(Map::new(&gps, now + FIX_TTL_S + 1, 5000).is_none());
    assert!(Map::new(&gps, now, 0).is_none());
    let map = Map::new(&gps, now, 5000).unwrap();
    let west = Point::new(0, -1_799_900_000).unwrap();
    assert_eq!(
        map.node(west, 1),
        Some(Plot {
            x: 147,
            y: 67,
            distance_m: 2224
        })
    );
    assert_eq!(map.node(west, 0), None);
    assert_eq!(map.node(west, now + 1), None);
}
