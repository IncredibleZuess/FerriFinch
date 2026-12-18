use crate::{
    BROADCAST, Channel, Error, Frame, Header, MAX_DATA, MAX_FRAME, Message, Packet, PacketIds,
    relay_byte,
};

pub struct Policy {
    pub hops: u8,
    pub relay: bool,
    pub retry_ms: u32,
    pub retries: u8,
    pub history_ms: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    pub request_id: u32,
    /// Meshtastic Routing.error_reason. Zero means success.
    pub error: u32,
}

#[derive(Default)]
pub struct Received<'a> {
    pub inbox: Option<Packet<'a>>,
    pub transmit: Option<Frame>,
    pub receipt: Option<Receipt>,
}

pub struct Retry {
    pub id: u32,
    /// None means the request timed out and the slot was freed.
    pub transmit: Option<Frame>,
}

#[derive(Clone, Copy)]
struct Seen {
    from: u32,
    id: u32,
    first_ms: u64,
    last_tx: Option<u64>,
}

struct Pending {
    to: u32,
    id: u32,
    frame: Frame,
    next_ms: u64,
    expires_ms: u64,
    left: u8,
}

/// A single channel. Supply monotonic milliseconds and one shared sender ID allocator.
pub struct Router<const HISTORY: usize, const PENDING: usize> {
    local: u32,
    channel: Channel,
    policy: Policy,
    seen: [Option<Seen>; HISTORY],
    cursor: usize,
    pending: [Option<Pending>; PENDING],
}

impl<const HISTORY: usize, const PENDING: usize> Router<HISTORY, PENDING> {
    pub fn new(local: u32, channel: Channel, policy: Policy) -> Result<Self, Error> {
        if matches!(local, 0 | BROADCAST)
            || HISTORY == 0
            || policy.hops > 7
            || policy.retry_ms == 0
            || u64::from(policy.history_ms) < policy.timeout_ms()
        {
            return Err(Error::InvalidPolicy);
        }
        Ok(Self {
            local,
            channel,
            policy,
            seen: [None; HISTORY],
            cursor: 0,
            pending: [const { None }; PENDING],
        })
    }

    /// Submit the returned frame immediately. Only unicast can request an explicit ACK.
    pub fn send(
        &mut self,
        now: u64,
        ids: &mut PacketIds,
        to: u32,
        message: Message<'_>,
        want_ack: bool,
    ) -> Result<Frame, Error> {
        if to == self.local
            || (to == BROADCAST && want_ack)
            || matches!(message, Message::Ack { .. })
        {
            return Err(Error::Unsupported);
        }
        let slot = if want_ack {
            Some(
                self.pending
                    .iter_mut()
                    .find(|p| p.is_none())
                    .ok_or(Error::QueueFull)?,
            )
        } else {
            None
        };
        let mut h = Header::new(self.local, to, ids.take()?, self.policy.hops);
        h.want_ack = want_ack;
        let frame = self.channel.encode(h, message)?;
        if let Some(slot) = slot {
            *slot = Some(Pending {
                to,
                id: h.id,
                frame: frame.clone(),
                next_ms: now.saturating_add(self.policy.retry_ms.into()),
                expires_ms: now.saturating_add(self.policy.timeout_ms()),
                left: self.policy.retries,
            });
        }
        Ok(frame)
    }

    /// Drain until None. Late polls never send a burst of missed retries.
    pub fn poll(&mut self, now: u64) -> Option<Retry> {
        for slot in &mut self.pending {
            let Some(p) = slot else { continue };
            if now >= p.expires_ms {
                let id = p.id;
                *slot = None;
                return Some(Retry { id, transmit: None });
            }
            if now >= p.next_ms && p.left > 0 {
                p.left -= 1;
                p.next_ms = now.saturating_add(self.policy.retry_ms.into());
                return Some(Retry {
                    id: p.id,
                    transmit: Some(p.frame.clone()),
                });
            }
        }
        None
    }

    pub fn receive<'a>(
        &mut self,
        now: u64,
        ids: &mut PacketIds,
        raw: &[u8],
        scratch: &'a mut [u8; MAX_DATA],
    ) -> Result<Received<'a>, Error> {
        let packet = self.channel.decode(raw, scratch)?;
        let h = packet.header;
        let mut result = Received::default();
        if h.from == self.local {
            return Ok(result);
        }
        let local = h.to == self.local;
        let broadcast = h.to == BROADCAST;
        let relay = self.policy.relay
            && !local
            && h.hop_limit > 0
            && (h.next_hop == 0 || h.next_hop == relay_byte(self.local));
        if !local && !broadcast && !relay {
            return Ok(result);
        }

        let found = self.seen.iter().position(|entry| {
            entry.is_some_and(|s| {
                s.from == h.from
                    && s.id == h.id
                    && now.saturating_sub(s.first_ms) < self.policy.history_ms.into()
            })
        });
        let index = found.unwrap_or(self.cursor);
        let mut seen = found.and_then(|i| self.seen[i]).unwrap_or(Seen {
            from: h.from,
            id: h.id,
            first_ms: now,
            last_tx: None,
        });
        // A lost ACK can cause the same unicast to cross the same relay again.
        let retry = h.want_ack
            && !broadcast
            && seen
                .last_tx
                .is_some_and(|t| now.saturating_sub(t) >= self.policy.retry_ms.into());
        if found.is_some() && !retry {
            return Ok(result);
        }

        if relay {
            result.transmit = Some(self.forward(raw, h));
        }
        match packet.message {
            Message::Ack { request_id, error } if local => {
                result.receipt = self.complete(now, h.from, request_id, error);
            }
            Message::Ack { .. } => {}
            _ if local || broadcast => {
                if local && h.want_ack {
                    let header = Header::new(self.local, h.from, ids.take()?, self.policy.hops);
                    result.transmit = Some(self.channel.encode(
                        header,
                        Message::Ack {
                            request_id: h.id,
                            error: 0,
                        },
                    )?);
                }
                if found.is_none() {
                    result.inbox = Some(packet);
                }
            }
            _ => {}
        }
        if result.transmit.is_some() {
            seen.last_tx = Some(now);
        }
        self.seen[index] = Some(seen);
        if found.is_none() {
            self.cursor = (index + 1) % HISTORY;
        }
        Ok(result)
    }

    fn forward(&self, raw: &[u8], h: Header) -> Frame {
        let mut frame = Frame {
            bytes: [0; MAX_FRAME],
            len: raw.len(),
        };
        frame.bytes[..raw.len()].copy_from_slice(raw);
        let forwarded = Header {
            hop_limit: h.hop_limit - 1,
            relay_node: relay_byte(self.local),
            next_hop: 0,
            ..h
        };
        forwarded.write(self.channel.hash(), &mut frame.bytes);
        frame
    }

    fn complete(&mut self, now: u64, from: u32, request_id: u32, error: u32) -> Option<Receipt> {
        let slot = self.pending.iter_mut().find(|p| {
            p.as_ref()
                .is_some_and(|p| p.id == request_id && p.to == from && now < p.expires_ms)
        })?;
        *slot = None;
        Some(Receipt { request_id, error })
    }
}

impl Policy {
    fn timeout_ms(&self) -> u64 {
        u64::from(self.retry_ms) * (u64::from(self.retries) + 1)
    }
}
