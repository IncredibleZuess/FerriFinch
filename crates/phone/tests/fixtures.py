"""Regenerate synthetic golden protobufs with meshtastic==2.7.11."""
from pathlib import Path
from meshtastic.protobuf import mesh_pb2 as mesh

local, peer = 0x12345678, 0x11223344
pos = mesh.Position(latitude_i=-123, longitude_i=456, altitude=-5, time=42)
frames = {}


def add(name, message):
    frames[name] = message.SerializeToString().hex()


def node(num, name, short, position=None):
    user = mesh.User(id=f"!{num:08x}", long_name=name, short_name=short)
    return mesh.FromRadio(node_info=mesh.NodeInfo(num=num, user=user, position=position))


add("sync", mesh.ToRadio(want_config_id=12345))
add("my_info", mesh.FromRadio(my_info=mesh.MyNodeInfo(my_node_num=local, nodedb_count=2)))
add("local", node(local, "Finch", "FF"))
add("peer", node(peer, "Peer", "P", pos))
add("metadata", mesh.FromRadio(metadata=dict(firmware_version="2.7.0-test", hasBluetooth=True)))
add("channel", mesh.FromRadio(channel=dict(role=1, settings=dict(name="test"))))
add("config", mesh.FromRadio(config=dict(lora=dict(use_preset=True, region=1, hop_limit=3, tx_enabled=True))))
add("done", mesh.FromRadio(config_complete_id=12345))
for nonce in (0, 69420, 69421):
    add(f"sync{nonce}", mesh.ToRadio(want_config_id=nonce))
    add(f"done{nonce}", mesh.FromRadio(config_complete_id=nonce))
for name, port, payload in (
    ("text", 1, "hello 🐦".encode()),
    ("max", 1, b"x" * 233),
    ("long", 1, b"x" * 234),
    ("invalid", 1, b"\xff"),
    ("admin", 6, b"x"),
    ("position", 3, pos.SerializeToString()),
    ("badpos", 3, mesh.Position(latitude_i=900000001, longitude_i=0).SerializeToString()),
):
    packet = mesh.MeshPacket(to=0xffffffff, id=42, hop_limit=3, want_ack=True,
                           decoded=mesh.Data(portnum=port, payload=payload))
    add("to_" + name, mesh.ToRadio(packet=packet))
    if name in ("text", "max", "position"):
        setattr(packet, "from", peer)
        packet.rx_time = 99
        add("from_" + name, mesh.FromRadio(packet=packet))

Path(__file__).with_suffix(".txt").write_text("".join(f"{k} {v}\n" for k, v in frames.items()))
