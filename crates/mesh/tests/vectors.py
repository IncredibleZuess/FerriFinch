"""Print synthetic radio fixtures using upstream protobufs and OpenSSL."""

from functools import reduce
from operator import xor
from pathlib import Path
from struct import pack
from subprocess import check_output
import sys

root = Path(sys.argv[1])
revision = check_output(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
assert revision == "baf8ce972e8d13d7ff39aa0549e2b7c86b1b4f48"


def proto(name, text):
    return check_output(
        ["protoc", "--encode=meshtastic." + name, "meshtastic/mesh.proto"],
        cwd=root, input=text.encode(),
    )


def radio(key, port, payload, number, flags, extra="", dest=0xffffffff):
    source = 0x12345678
    channel = reduce(xor, b"LongFast" + key)
    header = pack("<IIIBBBB", dest, source, number, flags, channel, 0, 0x78)
    escaped = "".join(f"\\x{b:02x}" for b in payload)
    data = proto("Data", f'portnum:{port} payload:"{escaped}" bitfield:0 {extra}')
    nonce = pack("<IIII", number, 0, source, 0)
    encrypted = check_output(
        ["openssl", "enc", f"-aes-{len(key)*8}-ctr", "-K", key.hex(), "-iv", nonce.hex()],
        input=data,
    )
    print((header + encrypted).hex())


# Public Meshtastic key index 1.
public = bytes.fromhex("d4f1bb3a20290759f0bcffabcf4e6901")
radio(public, "TEXT_MESSAGE_APP", "Finch 🐦".encode(), 0x89abcdef, 0x63)
position = proto("Position", "latitude_i:-12345678 longitude_i:98765432 altitude:-42 time:123456 precision_bits:16")
radio(bytes(range(32)), "POSITION_APP", position, 42, 0x52)
radio(public, "PRIVATE_APP", b"FF1\x02" + pack("<I", 99) + bytes(range(144)), 43, 0x6b, dest=123)
radio(public, "ROUTING_APP", proto("Routing", "error_reason:NONE"), 44, 0x21, "request_id:43", 123)
