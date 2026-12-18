#![no_std]
#![forbid(unsafe_code)]

//! FF1 private unicast images. The mesh must verify the channel, destination,
//! port and sender identity before handing a payload to this crate.

mod luma;
pub use luma::{Rendering, pack};
mod sender;
pub use sender::{OwnedSender, Sender, Step};

pub type Receipt = [u8; 8];
pub const WIDTH: usize = 96;
pub const HEIGHT: usize = 48;
/// White is one. Rows run left to right, least significant bit first.
pub type Bitmap = [u8; WIDTH * HEIGHT / 8];
pub type Packet = [u8; 152];
pub const COMPLETE: u8 = 0b1111;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Peer(u32);

impl Peer {
    pub const fn new(node: u32) -> Option<Self> {
        match node {
            0 | u32::MAX => None,
            _ => Some(Self(node)),
        }
    }
}

pub fn encode(image: &Bitmap, id: u32, pass: u8) -> Option<Packet> {
    if pass > 3 {
        return None;
    }
    let mut packet = [0; 152];
    packet[..3].copy_from_slice(b"FF1");
    packet[3] = pass;
    packet[4..8].copy_from_slice(&id.to_le_bytes());
    for (i, byte) in packet[8..].iter_mut().enumerate() {
        for bit in 0..8 {
            let (index, mask) = pixel(i * 8 + bit, pass);
            if image[index] & mask != 0 {
                *byte |= 1 << bit;
            }
        }
    }
    Some(packet)
}

fn pixel(sample: usize, pass: u8) -> (usize, u8) {
    let x = 2 * (sample % (WIDTH / 2)) + usize::from(pass % 2);
    let y = 2 * (sample / (WIDTH / 2)) + usize::from(pass / 2);
    (y * (WIDTH / 8) + x / 8, 1 << (x % 8))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub id: u32,
    /// Bit n records receipt of pass n.
    pub seen: u8,
    pub changed: bool,
    /// Reply even on duplicates if the previous receipt may have been lost.
    pub reply: Option<Receipt>,
}

struct Transfer {
    id: u32,
    seen: u8,
    deadline: u64,
}

/// One authorized peer, one bitmap and eight retired IDs.
pub struct Receiver {
    peer: Peer,
    ttl_ms: u32,
    current: Option<Transfer>,
    retired: [u32; 8],
    count: usize,
    image: Bitmap,
}

impl Receiver {
    pub const fn new(peer: Peer, ttl_ms: u32) -> Self {
        Self {
            peer,
            ttl_ms,
            current: None,
            retired: [0; 8],
            count: 0,
            image: [0; 576],
        }
    }

    /// Hide the scratch bitmap until pass zero supplies the preview.
    pub fn image(&self) -> Option<&Bitmap> {
        (self.current.as_ref()?.seen & 1 != 0).then_some(&self.image)
    }

    fn retire(&mut self) {
        if let Some(old) = self.current.take() {
            self.retired.rotate_right(1);
            self.retired[0] = old.id;
            self.count = (self.count + 1).min(self.retired.len());
        }
    }

    /// Call on a monotonic timer even when the radio is quiet.
    /// A completed image stays visible until the next transfer starts.
    pub fn expire(&mut self, now_ms: u64) -> Option<u32> {
        let current = self.current.as_ref()?;
        if current.seen == COMPLETE || now_ms < current.deadline {
            return None;
        }
        let id = current.id;
        self.retire();
        Some(id)
    }

    pub fn receive(&mut self, sender: u32, now_ms: u64, packet: &[u8]) -> Option<Update> {
        if self.ttl_ms == 0
            || sender != self.peer.0
            || packet.len() != 152
            || &packet[..3] != b"FF1"
            || packet[3] > 3
        {
            return None;
        }
        let pass = packet[3];
        let id = u32::from_le_bytes(packet[4..8].try_into().unwrap());
        self.expire(now_ms);
        if self.retired[..self.count].contains(&id) {
            return None;
        }
        if let Some(current) = &self.current
            && current.id != id
        {
            if current.seen != COMPLETE {
                return None;
            }
            self.retire();
        }
        let current = self.current.get_or_insert_with(|| Transfer {
            id,
            seen: 0,
            deadline: now_ms.saturating_add(self.ttl_ms.into()),
        });
        let changed = current.seen & (1 << pass) == 0;
        if changed {
            apply(&mut self.image, &packet[8..], pass, current.seen);
            current.seen |= 1 << pass;
        }
        let reply = (pass == 3 || current.seen == COMPLETE).then(|| {
            let mut receipt = [0; 8];
            receipt[..3].copy_from_slice(b"FFA");
            receipt[3] = current.seen;
            receipt[4..].copy_from_slice(&id.to_le_bytes());
            receipt
        });
        Some(Update {
            id,
            seen: current.seen,
            changed,
            reply,
        })
    }
}

fn apply(image: &mut Bitmap, payload: &[u8], pass: u8, seen: u8) {
    // Seed only missing quadrants. Samples received before the preview survive.
    let write = if pass == 0 {
        COMPLETE & !seen
    } else {
        1 << pass
    };
    for quadrant in 0..4 {
        if write & (1 << quadrant) == 0 {
            continue;
        }
        for (i, byte) in payload.iter().enumerate() {
            for bit in 0..8 {
                let (index, mask) = pixel(i * 8 + bit, quadrant);
                let on = byte & (1 << bit) != 0;
                image[index] = (image[index] & !mask) | if on { mask } else { 0 };
            }
        }
    }
}

const _: () = assert!(size_of::<Receiver>() <= 656);
