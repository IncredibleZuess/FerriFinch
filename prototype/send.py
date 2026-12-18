"""Encode a thumbnail. Only transmit with explicit device, destination and interval."""
import argparse
import secrets
import time

from PIL import Image, ImageOps


def packets(image, transfer):
    bitmap = ImageOps.pad(image.convert("L"), (96, 48)).convert("1", dither=Image.Dither.NONE)
    for phase in range(4):
        payload = bytearray(144)
        for i in range(1152):
            xy = (2 * (i % 48) + phase % 2, 2 * (i // 48) + phase // 2)
            if bitmap.getpixel(xy):
                payload[i // 8] |= 1 << (i % 8)
        yield b"FF1" + bytes([phase]) + transfer.to_bytes(4, "little") + payload


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("image")
    parser.add_argument("--device")
    parser.add_argument("--dest", help="unicast node, e.g. !1234abcd")
    parser.add_argument("--interval", type=float, help="seconds between packets")
    args = parser.parse_args()
    with Image.open(args.image) as image:
        frames = list(packets(image, secrets.randbits(32)))
    if not any((args.device, args.dest, args.interval is not None)):
        print("Dry run. Packet lengths", [len(frame) for frame in frames])
        return
    import math
    import re
    if not (args.device and re.fullmatch(r"![0-9a-fA-F]{8}", args.dest or "")
            and args.dest.lower() != "!ffffffff" and args.interval
            and math.isfinite(args.interval) and args.interval > 0):
        parser.error("Set --device, a unicast --dest and a positive --interval")
    from meshtastic.serial_interface import SerialInterface
    from meshtastic.protobuf.portnums_pb2 import PRIVATE_APP
    with SerialInterface(devPath=args.device) as radio:
        for i, frame in enumerate(frames):
            if i:
                time.sleep(args.interval)
            radio.sendData(frame, destinationId=args.dest, portNum=PRIVATE_APP, wantAck=True)


if __name__ == "__main__":
    main()
