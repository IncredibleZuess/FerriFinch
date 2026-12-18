//! Narrow protobuf projection of meshtastic/{mesh,config,channel}.proto.
use super::*;
use Error::{Malformed, TooLong, Unsupported};

#[allow(
    clippy::large_enum_variant,
    reason = "Keep packets inline without an allocator"
)]
pub(super) enum Request {
    Config(u32),
    Packet(Packet),
    Heartbeat,
    Disconnect,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn uint(&mut self) -> Result<u64, Error> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first().ok_or(Malformed)?;
            self.0 = rest;
            if shift == 63 && byte > 1 {
                return Err(Malformed);
            }
            value |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Ok(value);
            }
        }
        Err(Malformed)
    }

    fn u32(&mut self) -> Result<u32, Error> {
        self.uint()?.try_into().map_err(|_| Malformed)
    }

    fn small(&mut self) -> Result<u8, Error> {
        self.uint()?.try_into().map_err(|_| Malformed)
    }

    fn fixed(&mut self) -> Result<u32, Error> {
        let (bytes, rest) = self.0.split_first_chunk().ok_or(Malformed)?;
        self.0 = rest;
        Ok(u32::from_le_bytes(*bytes))
    }

    fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let len = self.u32()? as usize;
        let (bytes, rest) = self.0.split_at_checked(len).ok_or(Malformed)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn field(&mut self) -> Result<(u32, u32), Error> {
        let key = self.u32()?;
        if key < 8 {
            return Err(Malformed);
        }
        Ok((key >> 3, key & 7))
    }
}

pub(super) fn decode(data: &[u8]) -> Result<Request, Error> {
    if data.len() > 504 {
        return Err(TooLong);
    }
    let mut r = Reader(data);
    let request = match r.field()? {
        (1, 2) => Request::Packet(decode_packet(Reader(r.bytes()?))?),
        (3, 0) => Request::Config(r.u32()?),
        (4, 0) if r.uint()? == 1 => Request::Disconnect,
        (7, 2) => {
            let mut heartbeat = Reader(r.bytes()?);
            if !heartbeat.0.is_empty()
                && (heartbeat.field()? != (1, 0)
                    || heartbeat.u32()? != 0
                    || !heartbeat.0.is_empty())
            {
                return Err(Unsupported);
            }
            Request::Heartbeat
        }
        _ => return Err(Unsupported),
    };
    if !r.0.is_empty() {
        return Err(Malformed);
    }
    Ok(request)
}

fn decode_packet(mut r: Reader<'_>) -> Result<Packet, Error> {
    let (mut to, mut id, mut channel, mut hop_limit, mut want_ack) = (0, 0, 0, 0, false);
    let mut decoded = None;
    while !r.0.is_empty() {
        match r.field()? {
            (1, 5) => {
                r.fixed()?;
            } // The radio always chooses its own sender.
            (2, 5) => to = r.fixed()?,
            (3, 0) => channel = r.small()?,
            (4, 2) if decoded.is_none() => decoded = Some(r.bytes()?),
            (6, 5) => id = r.fixed()?,
            (9, 0) => hop_limit = r.small()?,
            (10, 0) => want_ack = r.uint()? != 0,
            (11, 0) => {
                r.u32()?;
            } // Local scheduler chooses priority.
            _ => return Err(Unsupported),
        }
    }
    let mut data = Reader(decoded.ok_or(Malformed)?);
    let (mut port, mut payload, mut want_response) = (0, &[][..], false);
    while !data.0.is_empty() {
        match data.field()? {
            (1, 0) => port = data.u32()?,
            (2, 2) => payload = data.bytes()?,
            (3, 0) => want_response = data.uint()? != 0,
            (9, 0) => {
                data.u32()?;
            }
            _ => return Err(Unsupported),
        }
    }
    if payload.len() > 233 {
        return Err(TooLong);
    }
    let payload = match port {
        1 => Payload::Text(
            Text::try_from(core::str::from_utf8(payload).map_err(|_| Malformed)?)
                .map_err(|_| TooLong)?,
        ),
        3 => Payload::Position(decode_position(Reader(payload))?),
        _ => return Err(Unsupported),
    };
    Ok(Packet {
        to,
        id,
        channel,
        hop_limit,
        want_ack,
        want_response,
        payload,
    })
}

fn decode_position(mut r: Reader<'_>) -> Result<Position, Error> {
    let (mut lat, mut lon, mut altitude, mut time) = (None, None, None, 0);
    while !r.0.is_empty() {
        match r.field()? {
            (1, 5) => lat = Some(r.fixed()? as i32),
            (2, 5) => lon = Some(r.fixed()? as i32),
            (3, 0) => {
                let value = r.uint()?;
                if value > u32::MAX as u64 && value < i32::MIN as u64 {
                    return Err(Malformed);
                }
                altitude = Some(value as i32);
            }
            (4, 5) => time = r.fixed()?,
            (7, 5) => {
                r.fixed()?;
            }
            (5 | 6 | 8..=23, 0) => {
                r.uint()?;
            }
            _ => return Err(Unsupported),
        }
    }
    Ok(Position {
        latitude_i: lat.ok_or(Malformed)?,
        longitude_i: lon.ok_or(Malformed)?,
        altitude,
        time,
    })
}

#[derive(Default)]
struct Writer(Frame);

impl Writer {
    fn varint(&mut self, mut value: u64) -> Result<(), Error> {
        while value >= 128 {
            self.0.push(value as u8 | 128).map_err(|_| TooLong)?;
            value >>= 7;
        }
        self.0.push(value as u8).map_err(|_| TooLong)
    }

    fn uint(&mut self, field: u8, value: u32) -> Result<(), Error> {
        if value != 0 {
            self.varint(u64::from(field) << 3)?;
            self.varint(value.into())?;
        }
        Ok(())
    }

    fn fixed(&mut self, field: u8, value: u32) -> Result<(), Error> {
        self.varint(u64::from(field) << 3 | 5)?;
        self.0
            .extend_from_slice(&value.to_le_bytes())
            .map_err(|_| TooLong)
    }

    fn bytes(&mut self, field: u8, value: &[u8]) -> Result<(), Error> {
        self.varint(u64::from(field) << 3 | 2)?;
        self.varint(value.len() as u64)?;
        self.0.extend_from_slice(value).map_err(|_| TooLong)
    }

    fn message(
        &mut self,
        field: u8,
        encode: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.varint(u64::from(field) << 3 | 2)?;
        let start = self.0.len();
        self.0.push(0).map_err(|_| TooLong)?;
        encode(self)?;
        let len = self.0.len() - start - 1;
        if len >= 128 {
            self.0
                .insert(start + 1, (len >> 7) as u8)
                .map_err(|_| TooLong)?;
        }
        self.0[start] = if len >= 128 {
            len as u8 | 128
        } else {
            len as u8
        };
        Ok(())
    }

    fn position(&mut self, p: Position) -> Result<(), Error> {
        self.fixed(1, p.latitude_i as u32)?;
        self.fixed(2, p.longitude_i as u32)?;
        if let Some(altitude) = p.altitude {
            self.varint(3 << 3)?;
            self.varint(altitude as u64)?;
        }
        if p.time != 0 {
            self.fixed(4, p.time)?;
        }
        Ok(())
    }

    fn node(&mut self, node: Node<'_>) -> Result<(), Error> {
        self.message(4, |w| {
            w.uint(1, node.num)?;
            w.message(2, |w| {
                let id: String<9> = heapless::format!("!{:08x}", node.num).map_err(|_| TooLong)?;
                w.bytes(1, id.as_bytes())?;
                w.bytes(2, node.long_name.as_bytes())?;
                w.bytes(3, node.short_name.as_bytes())
            })?;
            if let Some(position) = node.position {
                w.message(3, |w| w.position(position))?;
            }
            Ok(())
        })
    }
}

pub(super) fn packet(incoming: &Incoming) -> Result<Frame, Error> {
    let mut out = Writer::default();
    let p = &incoming.packet;
    out.message(2, |w| {
        w.fixed(1, incoming.from)?;
        w.fixed(2, p.to)?;
        w.uint(3, p.channel.into())?;
        w.message(4, |w| {
            match &p.payload {
                Payload::Text(text) => {
                    w.uint(1, 1)?;
                    w.bytes(2, text.as_bytes())?;
                }
                Payload::Position(pos) => {
                    w.uint(1, 3)?;
                    w.message(2, |w| w.position(*pos))?;
                }
            }
            w.uint(3, p.want_response.into())
        })?;
        if p.id != 0 {
            w.fixed(6, p.id)?;
        }
        if incoming.rx_time != 0 {
            w.fixed(7, incoming.rx_time)?;
        }
        w.uint(9, p.hop_limit.into())?;
        w.uint(10, p.want_ack.into())
    })?;
    Ok(out.0)
}

pub(super) enum SyncItem {
    More,
    Radio,
    Complete,
}

pub(super) fn sync(
    profile: &Profile<'_>,
    nonce: u32,
    index: usize,
) -> Result<(Frame, SyncItem), Error> {
    const CONFIG_ONLY: u32 = 69420;
    const NODES_ONLY: u32 = 69421;
    let mut out = Writer::default();
    let peers_start = if nonce == NODES_ONLY {
        1
    } else {
        4 + profile.channels.len()
    };
    if index >= peers_start {
        if nonce != CONFIG_ONLY
            && let Some(peer) = profile.peers.get(index - peers_start)
        {
            out.node(*peer)?;
        } else {
            // A oneof needs explicit presence even for nonce zero.
            out.varint(7 << 3)?;
            out.varint(nonce.into())?;
            return Ok((out.0, SyncItem::Complete));
        }
    } else if nonce == NODES_ONLY || index == 1 {
        out.node(profile.local)?;
    } else if index == 0 {
        out.message(3, |w| {
            w.uint(1, profile.local.num)?;
            w.uint(15, profile.peers.len() as u32 + 1)
        })?;
    } else if index == 2 {
        out.message(13, |w| {
            w.bytes(1, profile.firmware_version.as_bytes())?;
            w.uint(5, 1)
        })?;
    } else if index == peers_start - 1 {
        return Ok((radio(profile)?, SyncItem::Radio));
    } else {
        let channel = index - 3;
        out.message(10, |w| {
            w.uint(1, channel as u32)?;
            w.message(2, |w| {
                let name = profile.channels[channel];
                if !name.is_empty() {
                    w.bytes(3, name.as_bytes())?;
                }
                Ok(())
            })?;
            w.uint(3, if channel == 0 { 1 } else { 2 })
        })?;
    }
    Ok((out.0, SyncItem::More))
}

pub(super) fn radio(profile: &Profile<'_>) -> Result<Frame, Error> {
    let mut out = Writer::default();
    out.message(5, |w| {
        w.message(6, |w| {
            w.uint(1, 1)?;
            w.uint(2, profile.modem_preset)?;
            w.uint(7, profile.region)?;
            w.uint(8, profile.hop_limit.into())?;
            w.uint(9, profile.tx_enabled.into())
        })
    })?;
    Ok(out.0)
}
