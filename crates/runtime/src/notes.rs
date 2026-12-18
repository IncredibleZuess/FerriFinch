use crate::{Error, link::RETRY_MS};
use finch_mesh::PacketIds;
use finch_voice::{MAX_PACKET, Note, Receiver};

const TTL_MS: u64 = 180_000;

#[derive(Debug, PartialEq, Eq)]
pub enum NoteResult {
    Delivered,
    Incomplete { confirmed: u8 },
}

struct Sender {
    note: Note,
    id: u32,
    next: u64,
    deadline: u64,
    sent: u8,
    retried: u8,
    confirmed: u8,
}

impl Sender {
    fn all(&self) -> u8 {
        (1 << self.note.packet_count()) - 1
    }

    fn pending(&self) -> u8 {
        self.all() & !(self.confirmed | self.retried)
    }

    fn receipt(&mut self, seen: u8, id: &[u8]) {
        if id == self.id.to_le_bytes()
            && seen & !self.sent == 0
            && seen & self.confirmed == self.confirmed
        {
            self.confirmed = seen;
        }
    }
}

#[derive(Default)]
pub(super) struct Notes {
    tx: Option<Sender>,
    pub result: Option<NoteResult>,
    pub rx: Receiver,
    latest_id: u32,
    seen: u8,
    deadline: u64,
    reply: bool,
}

impl Notes {
    pub fn start(&mut self, now: u64, ids: &mut PacketIds, note: &Note) -> Result<(), Error> {
        self.expire(now);
        if self.tx.is_some() {
            return Err(Error::Busy);
        }
        self.tx = Some(Sender {
            id: ids.take()?,
            note: note.clone(),
            next: now,
            deadline: now.saturating_add(TTL_MS),
            sent: 0,
            retried: 0,
            confirmed: 0,
        });
        self.result = None;
        Ok(())
    }

    pub fn expire(&mut self, now: u64) {
        if now >= self.deadline {
            self.rx.clear();
            self.reply = false;
        }
        if let Some(tx) = &self.tx
            && (now >= tx.deadline || (now >= tx.next && tx.pending() == 0))
        {
            self.result = Some(NoteResult::Incomplete {
                confirmed: tx.confirmed,
            });
            self.tx = None;
        }
    }

    pub fn receive(&mut self, from: u32, now: u64, bytes: &[u8]) {
        if let [b'F', b'V', b'A', seen, id @ ..] = bytes {
            if let Some(tx) = &mut self.tx {
                tx.receipt(*seen, id);
                if tx.confirmed == tx.all() {
                    self.result = Some(NoteResult::Delivered);
                    self.tx = None;
                }
            }
            return;
        }

        let empty = self.rx.pending().is_none();
        if self.rx.push(from, bytes).is_err() {
            return;
        }
        let (_, id, _) = self.rx.pending().unwrap();
        if empty {
            // Note IDs come from the peer's monotonic PacketIds. A retry after
            // collection can replace a lost receipt but must not refill the inbox.
            if id <= self.latest_id {
                self.rx.clear();
                if id == self.latest_id && now < self.deadline {
                    self.reply = true;
                }
                return;
            }
            self.latest_id = id;
            self.deadline = now.saturating_add(TTL_MS);
            self.seen = 0;
        }
        // Receiver::push validated the FV1 fragment index and CRC.
        self.seen |= 1 << bytes[9];
        self.reply = true;
    }

    pub fn take_reply(&mut self) -> Option<[u8; 8]> {
        if !core::mem::take(&mut self.reply) {
            return None;
        }
        let mut bytes = [0; 8];
        bytes[..3].copy_from_slice(b"FVA");
        bytes[3] = self.seen;
        bytes[4..].copy_from_slice(&self.latest_id.to_le_bytes());
        Some(bytes)
    }

    pub fn poll<'a>(&mut self, now: u64, buf: &'a mut [u8; MAX_PACKET]) -> Option<&'a [u8]> {
        let tx = self.tx.as_mut()?;
        if now < tx.next {
            return None;
        }
        let unsent = tx.all() & !tx.sent;
        let mask = if unsent != 0 { unsent } else { tx.pending() };
        let index = mask.trailing_zeros();
        let packet = tx.note.packet(tx.id, index as usize, buf)?;
        if unsent != 0 {
            tx.sent |= 1 << index;
        } else {
            tx.retried |= 1 << index;
        }
        tx.next = now.saturating_add(RETRY_MS.into());
        Some(packet)
    }
}
