"""Answer explicit FerriFinch aircraft queries on one private mesh channel."""

import argparse
from pathlib import Path
import subprocess
import sys
import threading
import time

from meshtastic.protobuf.channel_pb2 import Channel
from meshtastic.protobuf.portnums_pb2 import PRIVATE_APP
from meshtastic.serial_interface import SerialInterface
from meshtastic.util import DEFAULT_KEY, generate_channel_hash
from pubsub import pub


def private_channel(radio, index):
    channel = radio.localNode.getChannelByChannelIndex(index)
    primary = radio.localNode.getChannelByChannelIndex(0)
    if not channel or channel.role != Channel.SECONDARY or not primary:
        return False
    settings = channel.settings
    key = settings.psk
    public = primary.settings
    return (settings.name == "FinchAir" and len(key) == 16 and any(key)
            and not key.startswith(DEFAULT_KEY[:-1]) and key != public.psk
            and not settings.uplink_enabled and not settings.downlink_enabled
            and generate_channel_hash(settings.name, key)
            != generate_channel_hash(public.name or "LongFast", public.psk))


class Bridge:
    def __init__(self, radio, peer, channel, feed, encoder):
        self.radio = radio
        self.local = radio.myInfo.my_node_num
        if not (10 <= peer < 0xFFFFFFFF and 10 <= self.local < 0xFFFFFFFF
                and peer != self.local and 1 <= channel <= 7):
            raise ValueError("select distinct unicast nodes and a secondary channel")
        if not private_channel(radio, channel):
            raise ValueError("configure a private FinchAir secondary channel with MQTT off")
        self.peer = peer
        self.channel = channel
        self.feed = feed
        self.encoder = encoder
        self.last_id = 0

    def on_receive(self, packet, interface):
        if interface is not self.radio:
            return
        mesh = packet["raw"]
        data = mesh.decoded
        if (getattr(mesh, "from") != self.peer or mesh.to != self.local
                or mesh.channel != self.channel or mesh.via_mqtt or mesh.pki_encrypted
                or mesh.want_ack or data.want_response
                or mesh.id <= self.last_id or data.portnum != PRIVATE_APP
                or len(data.payload) != 7 or data.payload[:3] != b"AQ1"):
            return
        sent = int.from_bytes(data.payload[3:], "little")
        if not 0 <= int(time.time()) - sent < 30:
            return
        self.last_id = mesh.id
        try:
            if not self.feed.is_file():
                raise OSError("missing local aircraft file")
            with self.feed.open("rb") as source:
                result = subprocess.run(
                    [self.encoder], stdin=source, capture_output=True, timeout=2, check=True
                )
        except (OSError, subprocess.SubprocessError):
            print("No snapshot. Check the local feed, encoder and UTC.", file=sys.stderr)
            return
        if not 8 <= len(result.stdout) <= 224 or not 0 <= int(time.time()) - sent < 30:
            return
        reply = b"AR1" + mesh.id.to_bytes(4, "little") + result.stdout
        if not private_channel(self.radio, self.channel):
            return
        self.radio.sendData(
            reply, destinationId=self.peer, portNum=PRIVATE_APP,
            channelIndex=self.channel, wantAck=False, wantResponse=False, hopLimit=0,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--device", required=True, help="stock radio serial port")
    parser.add_argument("--peer", required=True, type=lambda value: int(value, 0),
                        help="allowed Cardputer node number in decimal or 0x hex")
    parser.add_argument("--channel", required=True, type=int, choices=range(1, 8))
    parser.add_argument("--feed", required=True, type=Path, help="local aircraft.json")
    parser.add_argument("--encoder", required=True, type=Path, help="finch-geo aircraft executable")
    args = parser.parse_args()
    with SerialInterface(devPath=args.device) as radio:
        bridge = Bridge(radio, args.peer, args.channel, args.feed, args.encoder.resolve())
        pub.subscribe(bridge.on_receive, "meshtastic.receive")
        try:
            threading.Event().wait()
        except KeyboardInterrupt:
            pass
        finally:
            pub.unsubscribe(bridge.on_receive, "meshtastic.receive")


if __name__ == "__main__":
    main()
