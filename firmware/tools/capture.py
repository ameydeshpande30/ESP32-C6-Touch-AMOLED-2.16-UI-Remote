#!/usr/bin/env python3
"""Capture MCU-rendered RGB565 rows over USB; this is not a panel photograph."""
import argparse
import struct
import time
import zlib
import json
from pathlib import Path


def decode(lines):
    capture_id = None
    rows = []
    for raw in lines:
        if b"C6CAP " not in raw:
            continue
        fields = raw[raw.index(b"C6CAP "):].strip().split()
        if len(fields) < 2:
            raise ValueError("truncated capture record")
        if fields[1] == b"BEGIN":
            if capture_id is not None or len(fields) != 6 or fields[3:] != [b"480", b"480", b"RGB565_LE"]:
                raise ValueError("invalid or duplicate capture header")
            capture_id = fields[2]
        elif fields[1] == b"ROW":
            if len(fields) != 8 or capture_id is None or fields[2] != capture_id:
                raise ValueError("invalid capture row")
            sequence, x, y, width = map(int, fields[3:7])
            if sequence != len(rows) or x != 0 or y != len(rows) or width != 480:
                raise ValueError("missing, duplicate, or out-of-order row")
            data = bytes.fromhex(fields[7].decode("ascii"))
            if len(data) != 960 or len(rows) >= 480:
                raise ValueError("invalid RGB565 row length")
            rows.append(data)
        elif fields[1] == b"END":
            if len(fields) != 5 or fields[2] != capture_id or fields[3:] != [b"480", b"OK"] or len(rows) != 480:
                raise ValueError("incomplete or failed capture")
            return b"".join(rows)
        else:
            raise ValueError("unknown capture record")
    raise ValueError("capture timed out or ended without complete coverage")


def png565(pixels):
    if len(pixels) != 480 * 480 * 2:
        raise ValueError("expected exactly 480x480 RGB565 pixels")
    image = bytearray()
    for y in range(480):
        image.append(0)
        for (pixel,) in struct.iter_unpack("<H", pixels[y * 960:(y + 1) * 960]):
            image.extend(((pixel >> 11) * 255 // 31, ((pixel >> 5) & 63) * 255 // 63,
                          (pixel & 31) * 255 // 31))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 480, 480, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(image)) + chunk(b"IEND", b""))


def self_test():
    header = b"C6CAP BEGIN 7 480 480 RGB565_LE\n"
    rows = [f"C6CAP ROW 7 {y} 0 {y} 480 ".encode() + b"00f8" * 480 + b"\n" for y in range(480)]
    end = b"C6CAP END 7 480 OK\n"
    pixels = decode([b"unrelated log\n", header, *rows, end])
    assert pixels[:2] == b"\x00\xf8" and len(pixels) == 460800
    image = png565(pixels)
    assert image[:8] == b"\x89PNG\r\n\x1a\n"
    offset = 8
    while offset < len(image):
        size = struct.unpack(">I", image[offset:offset + 4])[0]
        kind = image[offset + 4:offset + 8]
        data = image[offset + 8:offset + 8 + size]
        if kind == b"IDAT":
            assert zlib.decompress(data)[:4] == b"\x00\xff\x00\x00"
        offset += size + 12
    for broken in [
        [header, *rows[:-1], end],
        [header, rows[1], end],
        [header, rows[0], rows[0], end],
        [header, *rows],
        [header, rows[0].replace(b"00f8", b"zzzz", 1), end],
        [header, *rows, b"C6CAP END 8 480 OK\n"],
        [b"C6CAP \n"],
    ]:
        try:
            decode(broken)
        except ValueError:
            pass
        else:
            raise AssertionError("invalid capture was accepted")
    print("Capture framing, coverage, corruption rejection and PNG RGB565 conversion passed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", default="/dev/cu.usbmodem1101")
    parser.add_argument("--output", type=Path, default=Path("firmware/build/attention-capture.png"))
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--from-rgb565", type=Path, help="Convert native-renderer RGB565_LE instead of using USB")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if args.from_rgb565:
        args.output.write_bytes(png565(args.from_rgb565.read_bytes()))
        print(f"Native-renderer PNG: {args.output.resolve()}")
        return
    import serial
    records = []
    with serial.Serial(args.port, 115200, timeout=0.25, write_timeout=2) as port:
        port.reset_input_buffer()
        port.write(b"capture\n")
        end = time.monotonic() + 25
        while time.monotonic() < end:
            line = port.readline()
            if not line:
                continue
            records.append(line)
            if b"C6CAP END " in line:
                break
    pixels = decode(records)
    args.output.write_bytes(png565(pixels))
    args.output.with_suffix(".rgb565").write_bytes(pixels)
    phases = [line.decode("ascii").strip() for line in records if line.startswith(b"C6MOTION ")]
    args.output.with_suffix(".json").write_text(json.dumps({"motion": phases}, indent=2))
    print(f"Validated 480/480 rows (460800 bytes): {args.output.resolve()}")
    for phase in phases:
        print(phase)


if __name__ == "__main__":
    main()
