//! One requested snapshot from the local ADS-B receiver. Never use for navigation.

use crate::{Map, Plot, Point};

pub const MAX_TARGETS: usize = 24;
pub const MAX_BYTES: usize = 8 + MAX_TARGETS * 9;
pub const TTL_S: u64 = 60;

/// Borrows the transport buffer. No allocation or retained aircraft history.
pub struct Snapshot<'a> {
    timestamp: u32,
    records: &'a [[u8; 9]],
}

impl<'a> Snapshot<'a> {
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        let (header, records) = bytes.split_first_chunk::<8>()?;
        let (records, tail) = records.as_chunks::<9>();
        if !tail.is_empty()
            || &header[..3] != b"FA\x01"
            || bytes.len() > MAX_BYTES
            || records.len() != usize::from(header[3])
        {
            return None;
        }
        let timestamp = u32::from_le_bytes(header[4..].try_into().ok()?);
        (timestamp != 0).then_some(Self { timestamp, records })
    }

    /// Use UTC Unix seconds, including time spent in transit.
    pub fn age_s(&self, unix_s: u64) -> Option<u64> {
        unix_s.checked_sub(u64::from(self.timestamp))
    }

    pub fn plots(&self, map: &Map, unix_s: u64) -> impl Iterator<Item = Plot> {
        let remaining = self.age_s(unix_s).and_then(|age| TTL_S.checked_sub(age));
        self.records.iter().filter_map(move |record| {
            if u64::from(record[8]) > remaining? {
                return None;
            }
            let lat = i32::from_le_bytes(record[..4].try_into().ok()?);
            let lon = i32::from_le_bytes(record[4..8].try_into().ok()?);
            map.project(Point::new(lat, lon)?)
        })
    }
}
