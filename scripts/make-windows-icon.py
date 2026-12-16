#!/usr/bin/env python3
"""Builds assets/AppIcon.ico from the PNG sizes in assets/icons."""

import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIZES = (16, 24, 32, 48, 64, 128)


def paeth(left, up, upper_left):
    value = left + up - upper_left
    a = abs(value - left)
    b = abs(value - up)
    c = abs(value - upper_left)
    if a <= b and a <= c:
        return left
    return up if b <= c else upper_left


def read_rgba(path):
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path} is not a PNG")
    pos = 8
    width = height = None
    idat = bytearray()
    while pos + 12 <= len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        kind = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, depth, color, compression, filtering, interlace = (
                struct.unpack(">IIBBBBB", chunk)
            )
            if (depth, color, compression, filtering, interlace) != (8, 6, 0, 0, 0):
                raise ValueError(f"{path} must be non-interlaced 8-bit RGBA")
        elif kind == b"IDAT":
            idat.extend(chunk)
        elif kind == b"IEND":
            break
    if not width:
        raise ValueError(f"{path} has no image header")
    raw = zlib.decompress(idat)
    stride = width * 4
    previous = bytearray(stride)
    rows = []
    pos = 0
    for _ in range(height):
        filter_type = raw[pos]
        pos += 1
        row = bytearray(raw[pos : pos + stride])
        pos += stride
        if filter_type == 1:
            for x in range(4, stride):
                row[x] = (row[x] + row[x - 4]) & 0xFF
        elif filter_type == 2:
            for x in range(stride):
                row[x] = (row[x] + previous[x]) & 0xFF
        elif filter_type == 3:
            for x in range(stride):
                left = row[x - 4] if x >= 4 else 0
                row[x] = (row[x] + ((left + previous[x]) >> 1)) & 0xFF
        elif filter_type == 4:
            for x in range(stride):
                left = row[x - 4] if x >= 4 else 0
                up = previous[x]
                upper_left = previous[x - 4] if x >= 4 else 0
                row[x] = (row[x] + paeth(left, up, upper_left)) & 0xFF
        elif filter_type != 0:
            raise ValueError(f"{path} uses unknown PNG filter {filter_type}")
        rows.append(row)
        previous = row
    return width, height, rows


def dib_image(rows, width, height):
    header = struct.pack(
        "<IiiHHIIiiII", 40, width, height * 2, 1, 32, 0, width * height * 4, 0, 0, 0, 0
    )
    pixels = bytearray()
    for row in reversed(rows):
        for x in range(0, len(row), 4):
            red, green, blue, alpha = row[x : x + 4]
            pixels.extend((blue, green, red, alpha))
    mask_stride = ((width + 31) // 32) * 4
    mask = bytearray()
    for row in reversed(rows):
        line = bytearray(mask_stride)
        for x in range(width):
            if row[x * 4 + 3] < 128:
                line[x // 8] |= 1 << (7 - (x % 8))
        mask.extend(line)
    return header + pixels + mask


def main():
    output = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "assets/AppIcon.ico"
    images = []
    for size in SIZES:
        width, height, rows = read_rgba(ROOT / "assets/icons" / f"tenca-{size}.png")
        if (width, height) != (size, size):
            raise ValueError(f"tenca-{size}.png is {width}x{height}")
        images.append((size, dib_image(rows, width, height)))
    large = ROOT / "assets/icons/tenca-256.png"
    width, height, _ = read_rgba(large)
    if (width, height) != (256, 256):
        raise ValueError(f"tenca-256.png is {width}x{height}")
    images.append((256, large.read_bytes()))

    header = struct.pack("<HHH", 0, 1, len(images))
    offset = len(header) + 16 * len(images)
    directory = bytearray()
    payload = bytearray()
    for size, data in images:
        dimension = 0 if size == 256 else size
        directory.extend(
            struct.pack("<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(data), offset)
        )
        payload.extend(data)
        offset += len(data)
    output.write_bytes(header + directory + payload)
    print(f"wrote {output.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
