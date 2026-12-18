use crate::Error::{self, Malformed, TooLarge, Unsupported};
use micropb::{PbDecoder, PbEncoder, Tag};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Message<'a> {
    Text(&'a str),
    Position(Position),
    Private(&'a [u8]),
    /// Routing.error_reason is zero for success.
    Ack {
        request_id: u32,
        error: u32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub latitude_i: i32,
    pub longitude_i: i32,
    pub altitude: Option<i32>,
    pub time: u32,
    pub precision_bits: u32,
}

impl Position {
    fn validate(self) -> Result<Self, Error> {
        if self.latitude_i.unsigned_abs() > 900_000_000
            || self.longitude_i.unsigned_abs() > 1_800_000_000
            || self.precision_bits > 32
        {
            return Err(Malformed);
        }
        Ok(self)
    }

    fn encode(self, buf: &mut [u8]) -> Result<usize, ()> {
        let len = buf.len();
        let mut out = PbEncoder::new(buf);
        out.encode_tag(Tag::from_parts(1, 5))?;
        out.encode_sfixed32(self.latitude_i)?;
        out.encode_tag(Tag::from_parts(2, 5))?;
        out.encode_sfixed32(self.longitude_i)?;
        if let Some(alt) = self.altitude {
            out.encode_tag(Tag::from_parts(3, 0))?;
            out.encode_int32(alt)?;
        }
        if self.time != 0 {
            out.encode_tag(Tag::from_parts(4, 5))?;
            out.encode_fixed32(self.time)?;
        }
        if self.precision_bits != 0 {
            out.encode_tag(Tag::from_parts(23, 0))?;
            out.encode_varint32(self.precision_bits)?;
        }
        Ok(len - out.into_writer().len())
    }

    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (mut lat, mut lon, mut altitude) = (None, None, None);
        let (mut time, mut precision_bits) = (0, 0);
        let mut fields = Fields::new(bytes);
        while let Some((tag, value)) = fields.next()? {
            match (tag, value) {
                (1, Fixed(v)) => lat = Some(v as i32),
                (2, Fixed(v)) => lon = Some(v as i32),
                (3, Var(v)) => altitude = Some(i32::try_from(v as i64).map_err(|_| Malformed)?),
                (4, Fixed(v)) => time = v,
                (23, Var(v)) => precision_bits = narrow(v)?,
                (1..=4 | 23, _) => return Err(Malformed),
                _ => {}
            }
        }
        Self {
            latitude_i: lat.ok_or(Malformed)?,
            longitude_i: lon.ok_or(Malformed)?,
            altitude,
            time,
            precision_bits,
        }
        .validate()
    }
}

pub(crate) fn encode(message: Message<'_>, buf: &mut [u8]) -> Result<usize, Error> {
    let mut nested = [0; 32];
    let (port, payload, request_id) = match message {
        Message::Text(text) => (1, text.as_bytes(), 0),
        Message::Private(bytes) => (256, bytes, 0),
        Message::Position(pos) => {
            let n = pos.validate()?.encode(&mut nested).map_err(|_| TooLarge)?;
            (3, &nested[..n], 0)
        }
        Message::Ack { request_id, error } => {
            if request_id == 0 {
                return Err(Malformed);
            }
            let mut out = PbEncoder::new(&mut nested[..]);
            out.encode_tag(Tag::from_parts(3, 0))
                .map_err(|_| TooLarge)?;
            out.encode_varint32(error).map_err(|_| TooLarge)?;
            let remaining = out.into_writer().len();
            (5, &nested[..nested.len() - remaining], request_id)
        }
    };
    if payload.is_empty() {
        return Err(Malformed);
    }
    if payload.len() > 233 {
        return Err(TooLarge);
    }
    encode_data(buf, port, payload, request_id).map_err(|_| TooLarge)
}

fn encode_data(buf: &mut [u8], port: u32, payload: &[u8], request_id: u32) -> Result<usize, ()> {
    let len = buf.len();
    let mut out = PbEncoder::new(buf);
    out.encode_tag(Tag::from_parts(1, 0))?;
    out.encode_varint32(port)?;
    out.encode_tag(Tag::from_parts(2, 2))?;
    out.encode_bytes(payload)?;
    if request_id != 0 {
        out.encode_tag(Tag::from_parts(6, 5))?;
        out.encode_fixed32(request_id)?;
    }
    // Stock firmware includes the optional bitfield even with MQTT and response flags clear.
    out.encode_tag(Tag::from_parts(9, 0))?;
    out.encode_varint32(0)?;
    Ok(len - out.into_writer().len())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Message<'_>, Error> {
    let mut fields = Fields::new(bytes);
    let (mut port, mut payload, mut request_id) = (None, None, 0);
    while let Some((tag, value)) = fields.next()? {
        match (tag, value) {
            (1, Var(v)) => port = Some(narrow(v)?),
            (2, Bytes(v)) if v.len() > 233 => return Err(TooLarge),
            (2, Bytes(v)) => payload = Some(v),
            (6, Fixed(v)) => request_id = v,
            (3, Var(0..=1)) | (4 | 5 | 7 | 8, Fixed(_)) | (9, Var(0..=255)) => {}
            (10, Bytes(_)) => return Err(Unsupported),
            (1..=10, _) => return Err(Malformed),
            _ => {}
        }
    }
    let payload = payload.filter(|p| !p.is_empty()).ok_or(Malformed)?;
    match port.ok_or(Malformed)? {
        1 => Ok(Message::Text(
            core::str::from_utf8(payload).map_err(|_| Malformed)?,
        )),
        3 => Ok(Message::Position(Position::decode(payload)?)),
        256 => Ok(Message::Private(payload)),
        5 if request_id != 0 => {
            let mut routing = Fields::new(payload);
            let Some((3, Var(error))) = routing.next()? else {
                return Err(Unsupported);
            };
            if routing.next()?.is_some() {
                return Err(Unsupported);
            }
            Ok(Message::Ack {
                request_id,
                error: narrow(error)?,
            })
        }
        5 => Err(Malformed),
        _ => Err(Unsupported),
    }
}

enum Value<'a> {
    Var(u64),
    Fixed(u32),
    Bytes(&'a [u8]),
    Fixed64,
}
use Value::*;

fn narrow(v: u64) -> Result<u32, Error> {
    u32::try_from(v).map_err(|_| Malformed)
}

struct Fields<'a> {
    decoder: PbDecoder<&'a [u8]>,
    seen: u32,
}

impl<'a> Fields<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            decoder: PbDecoder::new(bytes),
            seen: 0,
        }
    }

    fn varint(&mut self) -> Result<u64, Error> {
        let bytes = *self.decoder.as_reader();
        let v = self.decoder.decode_varint64().map_err(|_| Malformed)?;
        let consumed = bytes.len() - self.decoder.as_reader().len();
        if consumed == 10 && bytes[9] > 1 {
            return Err(Malformed);
        }
        Ok(v)
    }

    fn next(&mut self) -> Result<Option<(u32, Value<'a>)>, Error> {
        if self.decoder.as_reader().is_empty() {
            return Ok(None);
        }
        let tag = narrow(self.varint()?)?;
        let number = tag >> 3;
        // Supported messages have only singular fields.
        let bit = 1u32.checked_shl(number).unwrap_or(0);
        if number == 0 || self.seen & bit != 0 {
            return Err(Malformed);
        }
        self.seen |= bit;
        let value = match tag & 7 {
            0 => Var(self.varint()?),
            1 => {
                self.decoder.skip_bytes(8).map_err(|_| Malformed)?;
                Fixed64
            }
            2 => {
                let len = narrow(self.varint()?)? as usize;
                let bytes = *self.decoder.as_reader();
                self.decoder.skip_bytes(len).map_err(|_| Malformed)?;
                Bytes(&bytes[..len])
            }
            5 => Fixed(self.decoder.decode_fixed32().map_err(|_| Malformed)?),
            _ => return Err(Malformed),
        };
        Ok(Some((number, value)))
    }
}
