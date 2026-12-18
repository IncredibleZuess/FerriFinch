use super::{Bitmap, COMPLETE, Packet, Peer, encode};
use core::{borrow::Borrow, num::NonZeroU32};

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Send(Packet),
    WaitUntil(u64),
    Delivered,
    Incomplete { confirmed: u8 },
}

pub type Sender<'a> = Transfer<&'a Bitmap>;
/// Snapshot the source so the display can change while the sender is active.
pub type OwnedSender = Transfer<Bitmap>;

/// One initial round plus two retry rounds. Keep the source stable throughout.
pub struct Transfer<I> {
    peer: Peer,
    id: u32,
    image: I,
    interval_ms: NonZeroU32,
    next_ms: u64,
    pending: u8,
    confirmed: u8,
    retries: u8,
    failed: bool,
}

impl<I: Borrow<Bitmap>> Transfer<I> {
    /// Choose a slot long enough for mesh pacing and a receipt round trip.
    pub fn new(peer: Peer, id: u32, image: I, interval_ms: NonZeroU32) -> Self {
        Self {
            peer,
            id,
            image,
            interval_ms,
            next_ms: 0,
            pending: COMPLETE,
            confirmed: 0,
            retries: 0,
            failed: false,
        }
    }

    /// Accept only cumulative reports for passes already sent to this peer.
    pub fn receipt(&mut self, sender: u32, bytes: &[u8]) -> bool {
        if self.failed
            || sender != self.peer.0
            || bytes.len() != 8
            || &bytes[..3] != b"FFA"
            || bytes[4..] != self.id.to_le_bytes()
        {
            return false;
        }
        let seen = bytes[3];
        if seen == 0
            || seen > COMPLETE
            || seen & self.confirmed != self.confirmed
            || (self.retries == 0 && seen & self.pending != 0)
        {
            return false;
        }
        self.confirmed = seen;
        self.pending &= !seen;
        true
    }

    /// Poll when the mesh can take a packet. Each Send consumes one slot.
    pub fn poll(&mut self, now_ms: u64) -> Step {
        if self.confirmed == COMPLETE {
            return Step::Delivered;
        }
        if now_ms < self.next_ms {
            return Step::WaitUntil(self.next_ms);
        }
        if self.pending == 0 {
            if self.retries == 2 {
                self.failed = true;
                return Step::Incomplete {
                    confirmed: self.confirmed,
                };
            }
            self.retries += 1;
            self.pending = COMPLETE & !self.confirmed;
        }
        // On silence, retry pass three first to solicit a fresh receipt.
        let pass = if self.retries > 0 && self.pending & 8 != 0 {
            3
        } else {
            self.pending.trailing_zeros() as u8
        };
        self.pending &= !(1 << pass);
        self.next_ms = now_ms.saturating_add(self.interval_ms.get().into());
        Step::Send(encode(self.image.borrow(), self.id, pass).unwrap())
    }
}

const _: () = assert!(size_of::<Sender>() <= 48);
