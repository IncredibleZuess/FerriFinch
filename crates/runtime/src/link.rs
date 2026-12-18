use crate::{Error, Output, location::Location, notes::Notes};
use core::num::NonZeroU32;
use finch_geo::Point;
use finch_image::{Bitmap, OwnedSender, Peer, Receiver, Step};
use finch_mesh::{
    self as mesh, BROADCAST, Channel, Frame, MAX_DATA, Message, PacketIds, Policy, Router,
};
use finch_ui::{Event, TEXT_LIMIT, Ui};
use heapless::{Deque, String, format};

pub(super) const RETRY_MS: u32 = 30_000;

/// LongFast SF11, 250 kHz, CR 4/5, explicit header, CRC, LDRO off.
/// Symbols last 8192 us. Include 16 + 4.25 preamble and 8 fixed payload symbols.
pub fn airtime_ms(frame: &Frame) -> u64 {
    let blocks = (8 * frame.as_bytes().len() as u64).div_ceil(44);
    ((28 + 5 * blocks) * 8192 + 2048).div_ceil(1000)
}

#[derive(Default)]
pub struct Reception {
    /// Present only for locally delivered text or remote position updates.
    pub header: Option<mesh::Header>,
    pub position: Option<mesh::Position>,
    /// One UTF-8 message for the phone. No forwarding backlog in the app.
    pub text: Option<(u32, String<233>)>,
    pub receipt: Option<mesh::Receipt>,
    /// An ACK or relay could not fit. Inbox delivery still stands.
    pub dropped_response: bool,
}

struct Media {
    node: u32,
    images: Images,
    notes: Notes,
}

struct Images {
    peer: Peer,
    rx: Receiver,
    tx: Option<OwnedSender>,
    reply: Option<finch_image::Receipt>,
}

pub(super) struct Link {
    pub local: u32,
    pub primary_hash: u8,
    pub aircraft: Option<crate::aircraft::Session>,
    router: Router<32, 2>,
    ids: PacketIds,
    pub destination: u32,
    texts: Deque<(u32, String<TEXT_LIMIT>), 3>,
    responses: Deque<(u64, Frame), 2>,
    media: Option<Media>,
}

impl Link {
    pub fn new(
        local: u32,
        channel: Channel,
        ids: PacketIds,
        image_peer: Option<u32>,
        relay: bool,
    ) -> Result<Self, Error> {
        let policy = Policy {
            hops: 2,
            relay,
            retry_ms: RETRY_MS,
            retries: 2,
            history_ms: 180_000,
        };
        let primary_hash = channel.hash();
        let router = Router::new(local, channel, policy)?;
        let media = if let Some(node) = image_peer {
            let peer = Peer::new(node)
                .filter(|_| node != local)
                .ok_or(Error::InvalidPeer)?;
            Some(Media {
                node,
                notes: Notes::default(),
                images: Images {
                    peer,
                    rx: Receiver::new(peer, 600_000),
                    tx: None,
                    reply: None,
                },
            })
        } else {
            None
        };
        Ok(Self {
            local,
            primary_hash,
            aircraft: None,
            router,
            ids,
            destination: BROADCAST,
            texts: Deque::new(),
            responses: Deque::new(),
            media,
        })
    }

    pub fn bridge(&self) -> Option<u32> {
        self.media.as_ref().map(|media| media.node)
    }

    pub fn validate_destination(&self, to: u32) -> Result<(), Error> {
        if to == 0 || to == self.local {
            return Err(Error::InvalidPeer);
        }
        Ok(())
    }

    pub fn enqueue(&mut self, to: u32, text: &str) -> Result<(), Error> {
        self.validate_destination(to)?;
        if text.trim().is_empty() {
            return Err(Error::InvalidText);
        }
        let text = String::try_from(text).map_err(|_| Error::InvalidText)?;
        self.texts.push_back((to, text)).map_err(|_| Error::Busy)
    }

    pub fn start_image(&mut self, pixels: &Bitmap) -> Result<(), Error> {
        let images = &mut self.media.as_mut().ok_or(Error::InvalidPeer)?.images;
        if images.tx.is_some() {
            return Err(Error::Busy);
        }
        images.tx = Some(OwnedSender::new(
            images.peer,
            self.ids.take()?,
            *pixels,
            NonZeroU32::new(RETRY_MS).unwrap(),
        ));
        Ok(())
    }

    pub fn start_note(&mut self, now: u64, note: &finch_voice::Note) -> Result<(), Error> {
        let media = self.media.as_mut().ok_or(Error::InvalidPeer)?;
        media.notes.start(now, &mut self.ids, note)
    }

    pub fn notes(&mut self) -> Option<&mut Notes> {
        Some(&mut self.media.as_mut()?.notes)
    }

    pub fn expire(&mut self, now: u64) {
        if let Some(media) = &mut self.media {
            media.images.rx.expire(now);
            media.notes.expire(now);
        }
        while self
            .responses
            .front()
            .is_some_and(|(deadline, _)| now >= *deadline)
        {
            self.responses.pop_front();
        }
    }

    pub fn receive(
        &mut self,
        now: u64,
        raw: &[u8],
        ui: &mut Ui,
        location: &mut Location,
    ) -> Result<Reception, Error> {
        let mut scratch = [0; MAX_DATA];
        if let Some(session) = &mut self.aircraft {
            let (header, hash) = mesh::Header::parse(raw)?;
            if hash == session.hash {
                // Router::receive can allocate an ACK before returning the inbox.
                if !header.want_ack
                    && !header.via_mqtt
                    && header.to == self.local
                    && self.media.as_ref().is_some_and(|m| m.node == header.from)
                    && let Some(packet) = session
                        .router
                        .receive(now, &mut self.ids, raw, &mut scratch)?
                        .inbox
                {
                    session.adapter.receive(location.time(now), &packet);
                }
                return Ok(Reception::default());
            }
        }
        let received = self.router.receive(now, &mut self.ids, raw, &mut scratch)?;
        self.expire(now);
        let mut result = Reception {
            receipt: received.receipt,
            ..Reception::default()
        };
        if let Some(frame) = received.transmit {
            let deadline = now.saturating_add(RETRY_MS.into());
            result.dropped_response = self.responses.push_back((deadline, frame)).is_err();
        }
        let Some(packet) = received.inbox else {
            return Ok(result);
        };
        let from = packet.header.from;
        match packet.message {
            Message::Text(text) => {
                let name = format!(9; "!{from:08x}").unwrap();
                ui.update(Event::Incoming { from: &name, text });
                result.header = Some(packet.header);
                result.text = Some((
                    from,
                    String::try_from(text).map_err(|_| Error::InvalidText)?,
                ));
            }
            Message::Position(pos) => {
                if let Some(point) = Point::new(pos.latitude_i, pos.longitude_i) {
                    location.observe(ui, now, from, point);
                    result.header = Some(packet.header);
                    result.position = Some(pos);
                }
            }
            Message::Private(bytes) if packet.header.to == self.local => {
                if let Some(media) = &mut self.media
                    && from == media.node
                {
                    if bytes.starts_with(b"FV") {
                        media.notes.receive(from, now, bytes);
                    } else {
                        media.images.receive(from, ui, now, bytes);
                    }
                }
            }
            _ => {}
        }
        Ok(result)
    }

    pub fn poll(
        &mut self,
        now: u64,
        location: &mut Location,
        sharing: bool,
    ) -> Result<Option<Output>, Error> {
        if let Some((_, frame)) = self.responses.pop_front() {
            return Ok(Some(Output::Transmit(frame)));
        }
        if let Some(media) = &mut self.media
            && let Some(receipt) = media
                .images
                .reply
                .take()
                .or_else(|| media.notes.take_reply())
        {
            let frame = self.router.send(
                now,
                &mut self.ids,
                media.node,
                Message::Private(&receipt),
                false,
            )?;
            return Ok(Some(Output::Transmit(frame)));
        }
        if let Some(retry) = self.router.poll(now) {
            return Ok(Some(match retry.transmit {
                Some(frame) => Output::Transmit(frame),
                None => Output::TimedOut(retry.id),
            }));
        }
        if let Some((to, text)) = self.texts.front() {
            match self.router.send(
                now,
                &mut self.ids,
                *to,
                Message::Text(text),
                *to != BROADCAST,
            ) {
                Ok(frame) => {
                    self.texts.pop_front();
                    return Ok(Some(Output::Transmit(frame)));
                }
                Err(mesh::Error::QueueFull) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if let Some(session) = &mut self.aircraft
            && let Some(frame) = session.poll(location.time(now), &mut self.ids)?
        {
            return Ok(Some(Output::Transmit(frame)));
        }
        if let Some(media) = &mut self.media
            && let Some(packet) = media.notes.poll(now, &mut [0; finch_voice::MAX_PACKET])
        {
            let frame = self.router.send(
                now,
                &mut self.ids,
                media.node,
                Message::Private(packet),
                false,
            )?;
            return Ok(Some(Output::Transmit(frame)));
        }
        if let Some(media) = &mut self.media
            && let Some(tx) = &mut media.images.tx
        {
            match tx.poll(now) {
                Step::Send(packet) => {
                    let frame = self.router.send(
                        now,
                        &mut self.ids,
                        media.node,
                        Message::Private(&packet),
                        false,
                    )?;
                    return Ok(Some(Output::Transmit(frame)));
                }
                Step::WaitUntil(_) => {}
                Step::Delivered => {
                    media.images.tx = None;
                    return Ok(Some(Output::ImageDelivered));
                }
                Step::Incomplete { confirmed } => {
                    media.images.tx = None;
                    return Ok(Some(Output::ImageIncomplete { confirmed }));
                }
            }
        }
        if sharing && let Some(position) = location.position(now) {
            let frame = self.router.send(
                now,
                &mut self.ids,
                BROADCAST,
                Message::Position(position),
                false,
            )?;
            return Ok(Some(Output::Transmit(frame)));
        }
        Ok(None)
    }
}

impl Images {
    fn receive(&mut self, from: u32, ui: &mut Ui, now: u64, bytes: &[u8]) {
        if let Some(tx) = &mut self.tx
            && tx.receipt(from, bytes)
        {
            return;
        }
        let Some(update) = self.rx.receive(from, now, bytes) else {
            return;
        };
        if update.changed
            && let Some(pixels) = self.rx.image()
        {
            ui.update(Event::Image {
                pixels,
                passes: update.seen.count_ones() as u8,
            });
        }
        if let Some(reply) = update.reply {
            self.reply = Some(reply);
        }
    }
}
