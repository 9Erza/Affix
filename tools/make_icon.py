# SPDX-License-Identifier: GPL-3.0-only
"""Draws assets/affix.ico and assets/affix.png, the README logo (standard library only).

A dark teal tile with four processor cores, two of them selected. Core edges
fall on whole pixels at every size, so small sizes stay sharp; only the rounded
corners are anti-aliased.
"""

import struct
import zlib
from pathlib import Path

SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
SAMPLES = 8
TOP, BOTTOM = (0x17, 0x7F, 0x76), (0x0A, 0x2F, 0x3A)
LIT = (0x74, 0xF2, 0xD8)
DIM = (0x4A, 0x82, 0x86)


def inside(x, y, box, radius):
    left, top, right, bottom = box
    if not (left <= x < right and top <= y < bottom):
        return False
    dx = max(left + radius - x, x - (right - radius), 0)
    dy = max(top + radius - y, y - (bottom - radius), 0)
    return dx * dx + dy * dy <= radius * radius


def cores(size):
    margin = max(2, round(size * 0.19))
    gap = max(2, round(size * 0.09))
    side = (size - 2 * margin - gap) // 2
    margin = (size - 2 * side - gap) // 2
    radius = 0 if side < 6 else side * 0.2
    for row in range(2):
        for column in range(2):
            x = margin + column * (side + gap)
            y = margin + row * (side + gap)
            yield (x, y, x + side, y + side), radius, row == column


def render(size):
    tile = (0, 0, size, size)
    corner = size * 0.22
    boxes = list(cores(size))
    pixels = []
    for py in range(size):
        row = []
        for px in range(size):
            total = [0, 0, 0]
            hits = 0
            for sy in range(SAMPLES):
                y = py + (sy + 0.5) / SAMPLES
                for sx in range(SAMPLES):
                    x = px + (sx + 0.5) / SAMPLES
                    if not inside(x, y, tile, corner):
                        continue
                    t = y / size
                    color = [a + (b - a) * t for a, b in zip(TOP, BOTTOM)]
                    for box, radius, lit in boxes:
                        if inside(x, y, box, radius):
                            color = LIT if lit else DIM
                    total = [s + c for s, c in zip(total, color)]
                    hits += 1
            if hits:
                r, g, b = (round(s / hits) for s in total)
                row.append((r, g, b, round(255 * hits / SAMPLES**2)))
            else:
                row.append((0, 0, 0, 0))
        pixels.append(row)
    return pixels


def png(pixels):
    size = len(pixels)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    raw = b"".join(b"\0" + bytes(v for p in row for v in p) for row in pixels)
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def bitmap(pixels):
    """32-bit icon image: header with doubled height, BGRA bottom-up, AND mask."""
    size = len(pixels)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    colors = b"".join(
        bytes((b, g, r, a)) for row in reversed(pixels) for r, g, b, a in row
    )
    stride = (size + 31) // 32 * 4
    mask = bytearray()
    for row in reversed(pixels):
        line = bytearray(stride)
        for x, pixel in enumerate(row):
            if pixel[3] == 0:
                line[x // 8] |= 0x80 >> (x % 8)
        mask += line
    return header + colors + bytes(mask)


def main():
    images = [(s, png(render(s)) if s >= 64 else bitmap(render(s))) for s in SIZES]
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in images:
        dim = size % 256
        out += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    out += b"".join(data for _, data in images)
    target = Path(__file__).resolve().parent.parent / "assets" / "affix.ico"
    target.write_bytes(out)
    print(f"{target}: {len(out)} bytes")
    logo = target.with_suffix(".png")
    logo.write_bytes(png(render(256)))
    print(f"{logo}: {logo.stat().st_size} bytes")


if __name__ == "__main__":
    main()
