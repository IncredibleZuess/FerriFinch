"""Offline stock client, in-memory radio link, real geo encoder."""

import json
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

from meshtastic.mesh_interface import MeshInterface
from meshtastic.protobuf.mesh_pb2 import MeshPacket, MyNodeInfo
from pubsub import pub

from bridge import Bridge, PRIVATE_APP


class BridgeTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.feed = Path(directory.name) / "aircraft.json"
        self.radio = MeshInterface()
        self.radio.myInfo = MyNodeInfo(my_node_num=42)
        self.radio.isConnected.set()
        self.radio._sendToRadio = Mock()
        self.bridge = Bridge(self.radio, 17, 2, self.feed, Path("target/debug/examples/aircraft"))
        self.now = int(time.time())
        self.query = MeshPacket(to=42, channel=2, id=101, **{"from": 17})
        self.query.decoded.portnum = PRIVATE_APP
        self.query.decoded.payload = b"AQ1" + self.now.to_bytes(4, "little")

    def deliver(self, packet):
        self.bridge.on_receive({"raw": packet}, self.radio)

    def test_reserved_nodes(self):
        for reserved in [*range(10), 0xFFFFFFFF]:
            for local, peer in [(reserved, 17), (42, reserved)]:
                self.radio.myInfo.my_node_num = local
                with self.assertRaises(ValueError):
                    Bridge(self.radio, peer, 2, self.feed, None)

    def test_request_to_maximum_unicast_once(self):
        row = {"lat": 0, "lon": 0, "seen_pos": 0}
        self.feed.write_text(json.dumps({"now": self.now, "aircraft": [row] * 40}))
        self.radio._sendToRadio.assert_not_called()
        pub.subscribe(self.bridge.on_receive, "meshtastic.receive")
        self.addCleanup(pub.unsubscribe, self.bridge.on_receive, "meshtastic.receive")
        with patch("meshtastic.mesh_interface.publishingThread.queueWork", lambda f: f()):
            self.radio._handlePacketFromRadio(self.query)
            self.radio._handlePacketFromRadio(self.query)
        self.radio._sendToRadio.assert_called_once()
        sent = self.radio._sendToRadio.call_args.args[0].packet
        self.assertEqual((sent.to, sent.channel, sent.decoded.portnum), (17, 2, 256))
        self.assertFalse(sent.want_ack or sent.decoded.want_response)
        expected = b"AR1e\0\0\0FA\x01\x18" + self.now.to_bytes(4, "little") + bytes(216)
        self.assertEqual(sent.decoded.payload, expected)
        sent.decoded.bitfield = 0
        self.assertEqual(sent.decoded.ByteSize() + 16, 255)

    @patch("bridge.subprocess.run")
    def test_unrelated_or_expired_never_reads_feed(self, run):
        self.feed.touch()
        for field, value in [("from", 8), ("to", 0xFFFFFFFF), ("channel", 1),
                             ("want_ack", True), ("via_mqtt", True), ("pki_encrypted", True), ("id", 0)]:
            packet = MeshPacket()
            packet.CopyFrom(self.query)
            setattr(packet, field, value)
            self.deliver(packet)
        for data in (b"", b"AQ1", b"FF1abcd", b"AQ1" + bytes(5),
                     b"AQ1" + (self.now - 30).to_bytes(4, "little"), b"AQ1" + b"\xff" * 4):
            self.query.decoded.payload = data
            self.deliver(self.query)
        self.query.decoded.payload = b"AQ1" + self.now.to_bytes(4, "little")
        self.query.decoded.portnum = 1
        self.deliver(self.query)
        run.assert_not_called()
        self.radio._sendToRadio.assert_not_called()

    def test_stale_and_timed_out_encoder_are_silent(self):
        self.feed.write_text(json.dumps({"now": self.now - 61, "aircraft": []}))
        self.deliver(self.query)
        self.query.id += 1
        with patch("bridge.subprocess.run", side_effect=subprocess.TimeoutExpired("encoder", 2)):
            self.deliver(self.query)
        self.radio._sendToRadio.assert_not_called()
