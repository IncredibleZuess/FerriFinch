//! Request one binary snapshot on stdout. Input is local aircraft.json on stdin.
use finch_geo::{
    Point,
    aircraft::{MAX_TARGETS, TTL_S},
};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_INPUT: u64 = 1024 * 1024;

fn target(row: &Value, age: u64) -> Option<(u8, Point)> {
    let seen = row["seen_pos"].as_f64()?;
    if !(0.0..=(TTL_S - age) as f64).contains(&seen) {
        return None;
    }
    let lat = row["lat"].as_f64()?;
    let lon = row["lon"].as_f64()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let point = Point::new((lat * 1e7).round() as i32, (lon * 1e7).round() as i32)?;
    Some((seen.ceil() as u8, point))
}

fn snapshot(input: impl Read, unix_s: u64) -> io::Result<Vec<u8>> {
    let invalid = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
    let mut bytes = Vec::new();
    input.take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_INPUT as usize {
        return Err(invalid("aircraft.json exceeds 1 MiB"));
    }
    let feed: Value = serde_json::from_slice(&bytes)?;
    let timestamp = feed["now"]
        .as_f64()
        .filter(|t| (1.0..=u32::MAX as f64).contains(t))
        .ok_or_else(|| invalid("invalid feed timestamp"))? as u32;
    let age = unix_s
        .checked_sub(u64::from(timestamp))
        .filter(|a| *a <= TTL_S)
        .ok_or_else(|| invalid("stale feed or clock mismatch"))?;
    let aircraft = feed["aircraft"]
        .as_array()
        .ok_or_else(|| invalid("missing aircraft array"))?;
    let mut targets = Vec::with_capacity(MAX_TARGETS);
    for item in aircraft.iter().filter_map(|row| target(row, age)) {
        let index = targets.partition_point(|(seen, _)| *seen <= item.0);
        if index < MAX_TARGETS {
            targets.truncate(MAX_TARGETS - 1);
            targets.insert(index, item);
        }
    }
    let mut out = b"FA\x01".to_vec();
    out.push(targets.len() as u8);
    out.extend(timestamp.to_le_bytes());
    for (seen, point) in targets {
        out.extend(point.latitude_i().to_le_bytes());
        out.extend(point.longitude_i().to_le_bytes());
        out.push(seen);
    }
    Ok(out)
}

fn main() -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    io::stdout()
        .lock()
        .write_all(&snapshot(io::stdin().lock(), now.as_secs())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use finch_geo::{
        Gnss, Map,
        aircraft::{MAX_BYTES, Snapshot},
    };

    fn observer() -> Gnss {
        let mut gps = Gnss::default();
        gps.ingest(
            b"$GNGGA,123519,2612.0000,S,02802.4000,E,1,08,0.9,545.4,M,46.9,M,,*4D\r\n",
            10,
        );
        gps
    }

    #[test]
    fn readsb_to_display_with_transit_delay_and_zoom() {
        let json = br#"{"now":100.2,"aircraft":[
            {"lat":-26.19,"lon":28.04,"seen_pos":1.2,"seen":0.1},
            {"lat":-26.18,"lon":28.04,"seen_pos":55},
            {"lat":-26.15,"lon":28.04,"seen_pos":0},
            {"lat":-26.2,"lon":28.04,"seen_pos":55.1},
            {"lat":-26.2,"lon":28.04,"seen":0},
            {"lat":-26.2,"seen_pos":0},
            {"lat":91,"lon":0,"seen_pos":0},
            {"lat":-26.2,"lon":28.04,"seen_pos":-1}
        ]}"#;
        let frame = snapshot(&json[..], 105).unwrap();
        assert_eq!(frame.len(), 8 + 3 * 9);
        let feed = Snapshot::decode(&frame).unwrap();
        let map = Map::new(&observer(), 10, 3000).unwrap();
        assert_eq!(feed.age_s(105), Some(5));
        assert_eq!(feed.plots(&map, 105).count(), 2);
        let plots: Vec<_> = feed.plots(&map, 106).collect();
        assert_eq!(plots.len(), 1);
        assert_eq!((plots[0].x, plots[0].y), (120, 45));
        let wide = Map::new(&observer(), 10, 10000).unwrap();
        assert_eq!(feed.plots(&wide, 106).count(), 2);
        assert_eq!(feed.plots(&wide, 159).count(), 1);
        assert_eq!(feed.plots(&wide, 161).count(), 0);
        assert_eq!(feed.plots(&wide, 99).count(), 0);
    }

    #[test]
    fn freshest_dump1090_records_fit_one_frame() {
        let mut rows = vec![serde_json::json!({"lat":0,"lon":0,"seen_pos":5}); 100];
        rows.push(serde_json::json!({"lat":-26.2,"lon":28.04,"seen_pos":0}));
        let json = serde_json::json!({"now":100,"aircraft":rows}).to_string();
        let frame = snapshot(json.as_bytes(), 100).unwrap();
        assert_eq!(frame.len(), MAX_BYTES);
        let map = Map::new(&observer(), 10, 1000).unwrap();
        assert_eq!(
            Snapshot::decode(&frame).unwrap().plots(&map, 100).count(),
            1
        );
        for n in 0..frame.len() {
            assert!(Snapshot::decode(&frame[..n]).is_none());
        }
    }

    #[test]
    fn reject_bad_feeds_before_output() {
        let empty = br#"{"now":100,"aircraft":[]}"#;
        assert!(snapshot(&empty[..], 99).is_err());
        assert!(snapshot(&empty[..], 161).is_err());
        assert!(snapshot(&b"{}"[..], 100).is_err());
        assert!(snapshot(io::repeat(b' '), 100).is_err());
    }
}
