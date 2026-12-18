//! The BLE task is the sole producer of COMMANDS and sole consumer of BLE.
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use finch_phone::{Error, Node, Profile, Session};
use sha2::{Digest, Sha256};

use crate::runtime::{BLE, COMMANDS};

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
            channels: &[""],
            region: 0,
            modem_preset: 0,
            hop_limit: 3,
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
        if !session.is_live() {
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
    fn stable_device_identity_and_receive_only_profile() {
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
