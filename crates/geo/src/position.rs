pub const POSITION_APP: u32 = 3;

/// Signed degrees times 10^7, matching Meshtastic Position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    lat: i32,
    lon: i32,
}

impl Point {
    pub fn new(lat: i32, lon: i32) -> Option<Self> {
        (lat.unsigned_abs() <= 900_000_000 && lon.unsigned_abs() <= 1_800_000_000)
            .then_some(Self { lat, lon })
    }

    pub fn latitude_i(self) -> i32 {
        self.lat
    }

    pub fn longitude_i(self) -> i32 {
        self.lon
    }

    pub(super) fn encode(self) -> [u8; 12] {
        // mesh.proto Position: sfixed32 fields 1 and 2, location_source = LOC_INTERNAL.
        let mut out = [0x0d, 0, 0, 0, 0, 0x15, 0, 0, 0, 0, 0x28, 2];
        out[1..5].copy_from_slice(&self.lat.to_le_bytes());
        out[6..10].copy_from_slice(&self.lon.to_le_bytes());
        out
    }

    /// Decode a POSITION_APP payload. Both optional coordinates must be present.
    pub fn decode(mut bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 233 {
            return None;
        }
        let (mut lat, mut lon) = (None, None);
        while !bytes.is_empty() {
            let key = u32::try_from(varint(&mut bytes)?).ok()?;
            match (key >> 3, key & 7) {
                (0, _) => return None,
                (field @ (1 | 2), 5) => {
                    let (value, rest) = bytes.split_first_chunk()?;
                    bytes = rest;
                    let value = i32::from_le_bytes(*value);
                    if field == 1 {
                        lat = Some(value);
                    } else {
                        lon = Some(value);
                    }
                }
                (1 | 2, _) => return None,
                (_, 0) => {
                    varint(&mut bytes)?;
                }
                (_, 1) => bytes = bytes.get(8..)?,
                (_, 2) => {
                    let len = usize::try_from(varint(&mut bytes)?).ok()?;
                    bytes = bytes.get(len..)?;
                }
                (_, 5) => bytes = bytes.get(4..)?,
                _ => return None,
            }
        }
        Self::new(lat?, lon?)
    }
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.split_off_first()?;
        if shift == 63 && byte > 1 {
            return None;
        }
        n |= u64::from(byte & 0x7f) << shift;
        if byte < 128 {
            return Some(n);
        }
    }
    None
}
