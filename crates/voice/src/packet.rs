use crate::{CAPACITY, MAX_SAMPLES, Note, encoded_len};

const MAGIC: &[u8; 3] = b"FV1";
const HEADER: usize = 10;
const BODY: usize = 207; // 23 superframes fit a one-second note in one PRIVATE_APP packet.
const CRC: usize = 2;
pub const MAX_PACKET: usize = HEADER + BODY + CRC;

fn crc16(bytes: &[u8]) -> [u8; 2] {
    let mut crc = 0xffffu16;
    for &byte in bytes {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc.to_le_bytes()
}

impl Note {
    pub fn packet_count(&self) -> usize {
        self.encoded().len().div_ceil(BODY)
    }

    /// Generate one PRIVATE_APP payload. Use a fresh ID per note and reuse it on retry.
    pub fn packet<'a>(
        &self,
        id: u32,
        index: usize,
        buf: &'a mut [u8; MAX_PACKET],
    ) -> Option<&'a [u8]> {
        let body = self.encoded().chunks(BODY).nth(index)?;
        buf[..3].copy_from_slice(MAGIC);
        buf[3..7].copy_from_slice(&id.to_le_bytes());
        buf[7..9].copy_from_slice(&self.samples.to_le_bytes());
        buf[9] = index as u8;
        let end = HEADER + body.len();
        buf[HEADER..end].copy_from_slice(body);
        let crc = crc16(&buf[..end]);
        buf[end..end + CRC].copy_from_slice(&crc);
        Some(&buf[..end + CRC])
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReceiveError {
    Malformed,
    Corrupt,
    Busy,
    Conflict,
}

struct Transfer {
    sender: u32,
    id: u32,
    note: Note,
    missing: u8,
}

/// One inbound slot. Keep a completed note here to suppress late duplicates.
#[derive(Default)]
pub struct Receiver(Option<Transfer>);

impl Receiver {
    /// Return the source, note ID and missing packet bit mask. Bit zero means packet zero.
    pub fn pending(&self) -> Option<(u32, u32, u8)> {
        self.0.as_ref().map(|t| (t.sender, t.id, t.missing))
    }

    /// Move a complete note into the playback task. Leave incomplete transfers in place.
    pub fn take(&mut self) -> Option<Note> {
        self.0.take_if(|t| t.missing == 0).map(|t| t.note)
    }

    /// Release the slot on expiry or after consuming the note.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// Return a complete note exactly once per slot, regardless of arrival order.
    pub fn push(&mut self, sender: u32, packet: &[u8]) -> Result<Option<&Note>, ReceiveError> {
        use ReceiveError::*;
        if !(HEADER + 1 + CRC..=MAX_PACKET).contains(&packet.len()) || !packet.starts_with(MAGIC) {
            return Err(Malformed);
        }
        let (message, crc) = packet.split_at(packet.len() - CRC);
        if crc16(message) != crc {
            return Err(Corrupt);
        }
        let id = u32::from_le_bytes([message[3], message[4], message[5], message[6]]);
        let samples = u16::from_le_bytes([message[7], message[8]]);
        let index = usize::from(message[9]);
        let body = &message[HEADER..];
        let len = encoded_len(samples.into());
        let start = index * BODY;
        if !(1..=MAX_SAMPLES).contains(&usize::from(samples))
            || start >= len
            || body.len() != BODY.min(len - start)
        {
            return Err(Malformed);
        }

        let t = self.0.get_or_insert_with(|| Transfer {
            sender,
            id,
            note: Note {
                samples,
                data: [0; CAPACITY],
            },
            missing: (1 << len.div_ceil(BODY)) - 1,
        });
        if (t.sender, t.id) != (sender, id) {
            return Err(Busy);
        }
        if samples != t.note.samples {
            return Err(Conflict);
        }
        let slot = &mut t.note.data[start..start + body.len()];
        let bit = 1 << index;
        if t.missing & bit == 0 {
            return if slot == body {
                Ok(None)
            } else {
                Err(Conflict)
            };
        }
        slot.copy_from_slice(body);
        t.missing &= !bit;
        Ok((t.missing == 0).then_some(&t.note))
    }
}
