#![no_std]
#![forbid(unsafe_code)]
//! On-demand external ADS-B snapshots. Never use for navigation.

mod view;

use finch_geo::aircraft::{MAX_BYTES, Snapshot, TTL_S};
use finch_mesh::{BROADCAST, Error, Frame, Header, Message, Packet, PacketIds, Router};
use heapless::Vec;

pub const TIMEOUT_MS: u64 = 30_000;

#[derive(Clone, Copy)]
pub struct Time {
    pub ms: u64,
    pub unix_s: Option<u32>,
}

impl Time {
    fn utc(self) -> Option<u32> {
        self.unix_s.filter(|&s| s != 0)
    }
}

#[derive(Clone, Copy)]
enum State {
    Idle,
    Waiting { local: u32, id: u32, sent_ms: u64 },
    TimedOut,
    Ready { received_ms: u64, received_utc: u32 },
    Expired,
}

pub struct Aircraft {
    bridge: u32,
    state: State,
    bytes: Vec<u8, MAX_BYTES>,
}

impl Aircraft {
    /// Opt in for one channel session. Drop on disable or disconnect.
    pub fn new(bridge: u32) -> Option<Self> {
        (bridge >= 10 && bridge != BROADCAST).then_some(Self {
            bridge,
            state: State::Idle,
            bytes: Vec::new(),
        })
    }

    pub fn waiting(&self, now: Time) -> bool {
        matches!(self.state, State::Waiting { sent_ms, .. } if now.ms.wrapping_sub(sent_ms) < TIMEOUT_MS)
    }

    /// Call once per explicit request at the TX slot. Dispatch immediately.
    pub fn request<const H: usize, const P: usize>(
        &mut self,
        now: Time,
        router: &mut Router<H, P>,
        ids: &mut PacketIds,
    ) -> Result<Option<Frame>, Error> {
        self.tick(now);
        let Some(utc) = now.utc() else {
            return Ok(None);
        };
        if self.waiting(now) {
            return Ok(None);
        }
        let mut query = *b"AQ1____";
        query[3..].copy_from_slice(&utc.to_le_bytes());
        let frame = router.send(now.ms, ids, self.bridge, Message::Private(&query), false)?;
        let (header, _) = Header::parse(frame.as_bytes())?;
        if header.from < 10 {
            return Err(Error::InvalidHeader);
        }
        self.bytes.clear();
        self.state = State::Waiting {
            local: header.from,
            id: header.id,
            sent_ms: now.ms,
        };
        Ok(Some(frame))
    }

    /// Pass the router's decoded inbox packet. True consumes the pending request.
    pub fn receive(&mut self, now: Time, packet: &Packet<'_>) -> bool {
        self.tick(now);
        let State::Waiting { local, id, .. } = self.state else {
            return false;
        };
        let h = packet.header;
        if h.from != self.bridge || h.to != local || h.via_mqtt || h.want_ack {
            return false;
        }
        let Message::Private(payload) = packet.message else {
            return false;
        };
        let Some((prefix, body)) = payload.split_first_chunk::<7>() else {
            return false;
        };
        if &prefix[..3] != b"AR1" || prefix[3..] != id.to_le_bytes() {
            return false;
        }
        let Some(utc) = now.utc() else { return false };
        let age = Snapshot::decode(body).and_then(|s| s.age_s(utc.into()));
        if age.is_none_or(|s| s > TTL_S) {
            return false;
        }
        self.bytes = Vec::from_slice(body).unwrap();
        self.state = State::Ready {
            received_ms: now.ms,
            received_utc: utc,
        };
        true
    }

    /// Expire even while the view is hidden. Never generates traffic.
    pub fn tick(&mut self, now: Time) {
        match self.state {
            State::Waiting { .. } if !self.waiting(now) => {
                self.state = State::TimedOut;
            }
            State::Ready { .. } if self.feed(now).is_none() => {
                self.bytes.clear();
                self.state = State::Expired;
            }
            _ => {}
        }
    }

    fn feed(&self, now: Time) -> Option<(Snapshot<'_>, u64)> {
        let State::Ready {
            received_ms,
            received_utc,
        } = self.state
        else {
            return None;
        };
        // A stalled UTC source must not keep an aircraft on screen.
        let elapsed = now.ms.checked_sub(received_ms)? / 1000;
        let current = now.utc()?;
        if current < received_utc {
            return None;
        }
        let utc = u64::from(current).max(u64::from(received_utc) + elapsed);
        let snapshot = Snapshot::decode(&self.bytes)?;
        (snapshot.age_s(utc)? <= TTL_S).then_some((snapshot, utc))
    }
}
