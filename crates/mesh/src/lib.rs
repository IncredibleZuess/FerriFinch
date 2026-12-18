#![no_std]
#![forbid(unsafe_code)]
//! Meshtastic 2.x channel packets. AES-CTR provides no authentication.
//! Keep packet IDs unique across boots for each sender and key.

mod data;
mod routing;
pub use data::{Message, Position};
pub use routing::{Policy, Receipt, Received, Retry, Router};

use aes::cipher::{KeyIvInit, StreamCipher};
use zeroize::Zeroize;

pub const BROADCAST: u32 = u32::MAX;
pub const HEADER_LEN: usize = 16;
pub const MAX_FRAME: usize = 255;
pub const MAX_DATA: usize = MAX_FRAME - HEADER_LEN;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidChannel,
    WrongChannel,
    InvalidHeader,
    TooLarge,
    Malformed,
    Unsupported,
    IdsExhausted,
    QueueFull,
    InvalidPolicy,
}

/// One durable allocation. Persist the inclusive high-water mark before use.
/// Discard the unused suffix on reboot. Never roll the mark back under the same key.
pub struct PacketIds(core::ops::RangeInclusive<u32>);

impl PacketIds {
    pub fn reserved(last_persisted: u32, count: u32) -> Result<Self, Error> {
        let end = last_persisted
            .checked_add(count)
            .filter(|_| count != 0)
            .ok_or(Error::IdsExhausted)?;
        Ok(Self(last_persisted + 1..=end))
    }

    pub fn high_water(&self) -> u32 {
        *self.0.end()
    }

    pub fn take(&mut self) -> Result<u32, Error> {
        self.0.next().ok_or(Error::IdsExhausted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub to: u32,
    pub from: u32,
    pub id: u32,
    pub hop_limit: u8,
    pub hop_start: u8,
    pub want_ack: bool,
    pub via_mqtt: bool,
    pub next_hop: u8,
    pub relay_node: u8,
}

impl Header {
    pub fn new(from: u32, to: u32, id: u32, hops: u8) -> Self {
        Self {
            to,
            from,
            id,
            hop_limit: hops,
            hop_start: hops,
            want_ack: false,
            via_mqtt: false,
            next_hop: 0,
            relay_node: relay_byte(from),
        }
    }

    fn validate(self) -> Result<Self, Error> {
        if matches!(self.from, 0 | BROADCAST)
            || self.to == 0
            || self.id == 0
            || self.hop_start > 7
            || self.hop_limit > 7
            || (self.hop_start != 0 && self.hop_limit > self.hop_start)
        {
            return Err(Error::InvalidHeader);
        }
        Ok(self)
    }

    /// Parse the unencrypted header and channel hash of a complete radio frame.
    pub fn parse(raw: &[u8]) -> Result<(Self, u8), Error> {
        if raw.len() > MAX_FRAME {
            return Err(Error::TooLarge);
        }
        if raw.len() <= HEADER_LEN {
            return Err(Error::InvalidHeader);
        }
        let word = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().unwrap());
        let flags = raw[12];
        let h = Self {
            to: word(0),
            from: word(4),
            id: word(8),
            hop_limit: flags & 7,
            hop_start: flags >> 5,
            want_ack: flags & 8 != 0,
            via_mqtt: flags & 16 != 0,
            next_hop: raw[14],
            relay_node: raw[15],
        };
        Ok((h.validate()?, raw[13]))
    }

    fn write(self, hash: u8, out: &mut [u8]) {
        out[..4].copy_from_slice(&self.to.to_le_bytes());
        out[4..8].copy_from_slice(&self.from.to_le_bytes());
        out[8..12].copy_from_slice(&self.id.to_le_bytes());
        let flags = self.hop_limit
            | (self.want_ack as u8) << 3
            | (self.via_mqtt as u8) << 4
            | self.hop_start << 5;
        out[12..16].copy_from_slice(&[flags, hash, self.next_hop, self.relay_node]);
    }
}

#[derive(Clone)]
pub struct Frame {
    bytes: [u8; MAX_FRAME],
    len: usize,
}

impl Frame {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(PartialEq, Eq)]
pub struct Packet<'a> {
    pub header: Header,
    pub message: Message<'a>,
}

pub struct Channel {
    key: [u8; 32],
    key_len: usize,
    hash: u8,
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

impl Channel {
    /// Pass the resolved channel name (e.g. LongFast) and key, or public index 1..=255.
    pub fn new(name: &str, psk: &[u8]) -> Result<Self, Error> {
        if name.is_empty() || name.as_bytes().contains(&0) {
            return Err(Error::InvalidChannel);
        }
        let mut key = [0; 32];
        let key_len = match psk {
            [index @ 1..=255] => {
                key[..16].copy_from_slice(&[
                    0xd4, 0xf1, 0xbb, 0x3a, 0x20, 0x29, 0x07, 0x59, 0xf0, 0xbc, 0xff, 0xab, 0xcf,
                    0x4e, 0x69, *index,
                ]);
                16
            }
            _ if matches!(psk.len(), 16 | 32) => {
                key[..psk.len()].copy_from_slice(psk);
                psk.len()
            }
            _ => return Err(Error::InvalidChannel),
        };
        let hash = name
            .as_bytes()
            .iter()
            .chain(&key[..key_len])
            .fold(0, |a, b| a ^ b);
        Ok(Self { key, key_len, hash })
    }

    pub fn hash(&self) -> u8 {
        self.hash
    }

    fn crypt(&self, h: Header, bytes: &mut [u8]) {
        let mut iv = [0; 16];
        iv[..4].copy_from_slice(&h.id.to_le_bytes());
        iv[8..12].copy_from_slice(&h.from.to_le_bytes());
        if self.key_len == 16 {
            ctr::Ctr32BE::<aes::Aes128>::new((&self.key[..16]).try_into().unwrap(), &iv.into())
                .apply_keystream(bytes);
        } else {
            ctr::Ctr32BE::<aes::Aes256>::new((&self.key).into(), &iv.into()).apply_keystream(bytes);
        }
    }

    /// Use a fresh ID for every new plaintext. Retry by sending the same Frame.
    pub fn encode(&self, header: Header, message: Message<'_>) -> Result<Frame, Error> {
        header.validate()?;
        let mut bytes = [0; MAX_FRAME];
        header.write(self.hash, &mut bytes);
        let len = HEADER_LEN + data::encode(message, &mut bytes[HEADER_LEN..])?;
        self.crypt(header, &mut bytes[HEADER_LEN..len]);
        Ok(Frame { bytes, len })
    }

    /// The returned payload borrows scratch. Treat scratch as sensitive even on error.
    pub fn decode<'a>(
        &self,
        raw: &[u8],
        scratch: &'a mut [u8; MAX_DATA],
    ) -> Result<Packet<'a>, Error> {
        let (header, hash) = Header::parse(raw)?;
        if hash != self.hash {
            return Err(Error::WrongChannel);
        }
        let data = &mut scratch[..raw.len() - HEADER_LEN];
        data.copy_from_slice(&raw[HEADER_LEN..]);
        self.crypt(header, data);
        Ok(Packet {
            header,
            message: data::decode(data)?,
        })
    }
}

// Meshtastic reserves zero for an unset relay or next hop.
fn relay_byte(node: u32) -> u8 {
    match node as u8 {
        0 => 0xff,
        byte => byte,
    }
}
