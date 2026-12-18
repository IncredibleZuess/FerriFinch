//! The BLE task is the sole producer of COMMANDS and sole consumer of BLE.
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use finch_phone::{Error, Incoming, Node, Packet, Payload, Profile, Session};
use finch_runtime::App;
use sha2::{Digest, Sha256};

use crate::runtime::{BLE, COMMANDS};

/// The local runtime assigns IDs, hops and acknowledgements. Never forward phone GPS.
pub fn outgoing(app: &mut App, packet: &Packet) -> Result<(), finch_runtime::Error> {
    match &packet.payload {
        Payload::Text(text) if packet.channel == 0 && !packet.want_response => {
            app.phone_text(packet.to, text)
        }
        _ => Err(finch_runtime::Error::InvalidText),
    }
}

/// Only locally accepted packets have a header. Never reparse raw RF input.
pub fn incoming(rx: finch_runtime::Reception) -> Option<Incoming> {
    let header = rx.header?;
    let payload = match (rx.text, rx.position) {
        (Some((from, text)), None) if from == header.from => Payload::Text(text),
        (None, Some(pos)) => Payload::Position(finch_phone::Position {
            latitude_i: pos.latitude_i,
            longitude_i: pos.longitude_i,
            altitude: pos.altitude,
            time: pos.time,
        }),
        _ => return None,
    };
    Some(Incoming {
        from: header.from,
        rx_time: 0,
        packet: Packet {
            to: header.to,
            id: header.id,
            hop_limit: header.hop_limit,
            want_ack: header.want_ack,
            channel: 0,
            want_response: false,
            payload,
        },
    })
}

pub struct Identity {
    pub node: u32,
    pub address: [u8; 6],
}

// Meshtastic NodeDB reserves 0 through 9 and the broadcast address.
// Try another digest word instead of mapping all reserved IDs to one node.
fn node_id(hash: &[u8; 32]) -> u32 {
    // Bytes 4..10 belong to the BLE address.
    let (words, _) = hash.as_chunks::<4>();
    core::iter::once(&words[0])
        .chain(&words[3..])
        .map(|word| u32::from_le_bytes(*word))
        .find(|id| (10..u32::MAX).contains(id))
        .unwrap_or(10)
}

impl Identity {
    pub fn from_mac(mac: &[u8]) -> Self {
        let hash = Sha256::new()
            .chain_update(b"FerriFinch v1")
            .chain_update(mac)
            .finalize();
        let node = node_id(hash.as_ref());
        let mut address: [u8; 6] = hash[4..10].try_into().unwrap();
        address[5] |= 0xc0;
        if address == [255; 6] || address == [0, 0, 0, 0, 0, 0xc0] {
            address[0] ^= 1;
        }
        Self { node, address }
    }

    pub fn profile(&self, build: &'static str) -> Profile<'static> {
        Profile {
            local: Node {
                num: self.node,
                long_name: "FerriFinch",
                short_name: "FF",
                position: None,
            },
            peers: &[],
            firmware_version: build,
            channels: &["LongFast"],
            region: 0,
            modem_preset: 0,
            hop_limit: 2,
            tx_enabled: false,
        }
    }
}

// No Debug or wire representation. The display task is the only reader.
#[derive(Clone, Copy)]
pub enum Link {
    Unavailable,
    Disconnected,
    Pairing(u32),
    Live,
}

static RADIO: Signal<CriticalSectionRawMutex, (u32, bool)> = Signal::new();

pub fn radio(region: Option<finch_radio::Region>, connected: bool) {
    let region = match region {
        None => 0,
        Some(finch_radio::Region::Us) => 1,
        Some(finch_radio::Region::Eu868) => 3,
    };
    RADIO.signal((region, connected));
}

pub static LINK: Signal<CriticalSectionRawMutex, Link> = Signal::new();

#[derive(Default)]
pub struct Bridge {
    live: bool,
}

impl Bridge {
    pub fn reset(&mut self, state: Link) {
        self.live = false;
        COMMANDS.cancel_pending();
        BLE.cancel_pending();
        LINK.signal(state);
    }

    pub fn service(&mut self, session: &mut Session<'_>) {
        if let Some((region, connected)) = RADIO.try_take() {
            session.set_radio(region, connected);
        }
        if !session.is_live() {
            if self.live {
                self.reset(Link::Disconnected);
            }
            return;
        }
        if !self.live {
            // Never forward traffic accumulated while disconnected to a new client.
            BLE.cancel_pending();
            self.live = true;
            LINK.signal(Link::Live);
        }
        while !COMMANDS.is_full() {
            let Some(packet) = session.pop_command() else {
                break;
            };
            let _ = COMMANDS.try_send(packet);
        }
        while let Some(incoming) = BLE.peek() {
            if session.enqueue(&incoming) == Err(Error::Full) {
                break;
            }
            BLE.try_receive();
        }
    }
}

#[cfg(target_arch = "xtensa")]
impl finch_phone::ble::Bridge for Bridge {
    fn passkey(&mut self, value: Option<u32>) {
        self.reset(value.map_or(Link::Disconnected, Link::Pairing));
    }

    fn poll(&mut self, session: &mut Session<'_>) {
        BLE.sample_stack();
        self.service(session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finch_phone::{Action, Incoming, Payload};

    #[test]
    fn identity_skips_reserved_and_broadcast_ids() {
        let mut digest = [0; 32];
        digest[4..8].copy_from_slice(&4321u32.to_le_bytes());
        digest[12..16].copy_from_slice(&1234u32.to_le_bytes());
        for candidate in (0u32..10).chain([u32::MAX]) {
            digest[..4].copy_from_slice(&candidate.to_le_bytes());
            assert_eq!(node_id(&digest), 1234);
        }
        for candidate in [10u32, u32::MAX - 1] {
            digest[..4].copy_from_slice(&candidate.to_le_bytes());
            assert_eq!(node_id(&digest), candidate);
        }
        assert_eq!(node_id(&[0; 32]), 10);
    }

    #[test]
    fn phone_text_crosses_two_simulated_nodes_only_after_connect() {
        use finch_mesh::{Channel, PacketIds};
        use finch_radio::Region;
        use finch_runtime::{Error, Output};
        use finch_ui::Settings;

        let mut packet = Packet {
            to: 42,
            id: 123,
            channel: 0,
            hop_limit: 7,
            want_ack: false,
            want_response: false,
            payload: Payload::Text("hello".try_into().unwrap()),
        };
        assert_eq!(outgoing(&mut App::default(), &packet), Err(Error::Offline));
        let node = |local| {
            let mut app = App::new(Settings {
                region: Some("US"),
                ..Settings::default()
            });
            app.connect(
                Region::Us,
                local,
                Channel::new("fixture", &[42; 16]).unwrap(),
                PacketIds::reserved(0, 10).unwrap(),
                None,
                false,
            )
            .unwrap();
            app
        };
        let mut sender = node(17);
        let mut receiver = node(42);
        outgoing(&mut sender, &packet).unwrap();
        let Some(Output::Transmit(frame)) = sender.poll(0).unwrap() else {
            panic!()
        };
        let raw = frame.as_bytes();
        let rx = receiver.receive(0, raw).unwrap();
        let forwarded = incoming(rx).unwrap();
        assert!(incoming(receiver.receive(1, raw).unwrap()).is_none());
        assert_eq!(forwarded.from, 17);
        assert_eq!(forwarded.packet.to, 42);
        assert_eq!(forwarded.packet.id, 1);
        assert_eq!(forwarded.packet.payload, packet.payload);
        assert_eq!(receiver.ui().message(), Some(("!00000011", "hello")));
        let position = finch_mesh::Channel::new("fixture", &[42; 16])
            .unwrap()
            .encode(
                finch_mesh::Header::new(17, finch_mesh::BROADCAST, 2, 2),
                finch_mesh::Message::Position(finch_mesh::Position {
                    latitude_i: 100,
                    longitude_i: 200,
                    altitude: Some(15),
                    time: 33,
                    precision_bits: 32,
                }),
            )
            .unwrap();
        let received = incoming(receiver.receive(2, position.as_bytes()).unwrap()).unwrap();
        assert_eq!(received.packet.to, finch_mesh::BROADCAST);
        assert!(matches!(
            received.packet.payload,
            Payload::Position(finch_phone::Position {
                latitude_i: 100,
                longitude_i: 200,
                altitude: Some(15),
                time: 33
            })
        ));
        packet.channel = 1;
        assert!(outgoing(&mut sender, &packet).is_err());
        packet.channel = 0;
        packet.payload = Payload::Position(finch_phone::Position {
            latitude_i: 0,
            longitude_i: 0,
            altitude: None,
            time: 0,
        });
        assert!(outgoing(&mut sender, &packet).is_err());
    }

    #[test]
    fn stable_device_identity_and_radio_disabled_at_boot() {
        let mac = [0; 6];
        let id = Identity::from_mac(&mac);
        let other = Identity::from_mac(&[1; 6]);
        assert_eq!(id.node, Identity::from_mac(&mac).node);
        assert_eq!(id.address, Identity::from_mac(&mac).address);
        assert_ne!(id.node, other.node);
        assert_ne!(id.address, other.address);
        assert_eq!(id.address[5] >> 6, 3);
        assert!((10..u32::MAX).contains(&id.node));
        let profile = id.profile("test");
        assert_eq!(profile.local.num, id.node);
        assert!(profile.local.position.is_none());
        assert!(!profile.tx_enabled);
        assert_eq!(profile.hop_limit, 2);
        assert_eq!(profile.channels, &["LongFast"]);
    }

    #[test]
    fn synced_bridge_retries_both_directions_and_forgets_disconnected_traffic() {
        let mut session = Session::new(Identity::from_mac(&[0; 6]).profile("test")).unwrap();
        let mut bridge = Bridge::default();
        bridge.reset(Link::Pairing(42));
        bridge.reset(Link::Disconnected);
        assert!(matches!(LINK.try_take(), Some(Link::Disconnected)));

        let text = b"\x0a\x07\x22\x05\x08\x01\x12\x01x";
        assert_eq!(session.write(text), Err(Error::Unauthorized));
        session.authenticated();
        assert_eq!(session.write(text), Err(Error::NotSynced));
        session.write(&[0x18, 1]).unwrap();
        for _ in 0..10 {
            if session.is_live() {
                break;
            }
            session.read().unwrap();
        }
        for _ in 0..4 {
            assert_eq!(session.write(text), Ok(Action::Queued));
        }
        bridge.service(&mut session);
        assert!(matches!(LINK.try_take(), Some(Link::Live)));
        assert_eq!(COMMANDS.stats().depth, 4);
        radio(Some(finch_radio::Region::Eu868), true);
        bridge.service(&mut session);
        assert_eq!(
            &session.read().unwrap()[..],
            &[42, 10, 50, 8, 8, 1, 56, 3, 64, 2, 72, 1]
        );
        radio(Some(finch_radio::Region::Us), false);
        bridge.service(&mut session);
        assert_eq!(
            &session.read().unwrap()[..],
            &[42, 8, 50, 6, 8, 1, 56, 1, 64, 2]
        );
        session.write(text).unwrap();
        bridge.service(&mut session);
        let packet = COMMANDS.try_receive().unwrap();
        assert!(matches!(&packet.payload, Payload::Text(t) if t == "x"));
        bridge.service(&mut session);
        assert_eq!(COMMANDS.stats().depth, 4);

        let incoming = Incoming {
            from: 9,
            rx_time: 0,
            packet,
        };
        for _ in 0..4 {
            BLE.try_send(incoming.clone()).unwrap();
        }
        bridge.service(&mut session);
        BLE.try_send(incoming.clone()).unwrap();
        bridge.service(&mut session);
        assert_eq!(BLE.stats().depth, 1);
        let first = session.read().unwrap();
        assert!(!first.is_empty());
        bridge.service(&mut session);
        assert_eq!(BLE.stats().depth, 0);
        for _ in 0..4 {
            assert_eq!(session.read().unwrap(), first);
        }
        assert!(session.read().unwrap().is_empty());
        BLE.try_send(incoming.clone()).unwrap();
        bridge.reset(Link::Disconnected);
        assert_eq!(COMMANDS.stats().depth, 0);
        assert_eq!(BLE.stats().depth, 0);
        BLE.try_send(incoming).unwrap();
        bridge.service(&mut session);
        assert!(session.read().unwrap().is_empty());
    }
}
