# SPDX-License-Identifier: GPL-3.0-only
"""Draws assets/affix.ico and assets/affix.png, the README logo (standard library only).

"Dok": a cream program block with a socket, one apricot core docked in it, on a
warm dark tile. Up to 32 px the geometry is fitted to whole pixels by hand;
larger sizes are scaled from the 256 px drawing. The tray draws the same mark
without the tile at run time (src/dok.rs).

    python tools/make_icon.py                  the two files in assets/
    python tools/make_icon.py SIZE FILE.png    one more PNG, e.g. for a website
"""

import struct
import sys
import zlib
from pathlib import Path

SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
SUBROWS = 8

TILE = ((0x3A, 0x30, 0x2A), (0x16, 0x12, 0x10))
BODY = ((0xFF, 0xF9, 0xEF), (0xEB, 0xDD, 0xC8))
CORE = ((0xFF, 0xBD, 0x85), (0xEC, 0x81, 0x48))
RIM = (0xFF, 0xFF, 0xFF)
RIM_ALPHA = 0x22 / 255

# size: tile radius, body box, core box, socket corner, body radius, core radius
FITTED = {
    16: (4, (2, 3, 12, 14), (9, 2, 14, 7), (8, 8), 2.5, 1.5),
    20: (5, (2, 4, 15, 18), (12, 2, 18, 8), (11, 9), 3, 2),
    24: (6, (3, 5, 18, 21), (14, 3, 21, 10), (12, 12), 4, 2.5),
    32: (8, (4, 6, 24, 28), (19, 4, 28, 13), (17, 15), 5, 3),
}


class Path2:
    """A closed outline built from lines and curves."""

    def __init__(self, x, y):
        self.points = [(x, y)]

    def line(self, x, y):
        self.points.append((x, y))

    def curve(self, *controls):
        """A Bezier from the last point through the control points."""
        nodes = [self.points[-1], *controls]
        for step in range(1, 17):
            t = step / 16
            level = nodes
            while len(level) > 1:
                level = [
                    (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
                    for a, b in zip(level, level[1:])
                ]
            self.points.append(level[0])


def rounded(box, r):
    left, top, right, bottom = box
    path = Path2(left, top + r)
    path.curve((left, top), (left + r, top))
    path.line(right - r, top)
    path.curve((right, top), (right, top + r))
    path.line(right, bottom - r)
    path.curve((right, bottom), (right - r, bottom))
    path.line(left + r, bottom)
    path.curve((left, bottom), (left, bottom - r))
    return path.points


def fitted_body(box, socket, r, cr):
    """The block with its top right corner cut out for the core."""
    left, top, right, bottom = box
    sx, sy = socket
    path = Path2(left, top + r)
    path.curve((left, top), (left + r, top))
    path.line(sx - cr, top)
    path.curve((sx, top), (sx, top + cr))
    path.line(sx, sy - cr)
    path.curve((sx, sy), (sx + cr, sy))
    path.line(right - cr, sy)
    path.curve((right, sy), (right, sy + cr))
    path.line(right, bottom - r)
    path.curve((right, bottom), (right - r, bottom))
    path.line(left + r, bottom)
    path.curve((left, bottom), (left, bottom - r))
    return path.points


def full_shapes():
    """Body and core of the 256 px drawing, without the tile."""
    path = Path2(20, 84)
    path.curve((20, 36), (68, 36))
    path.line(110, 36)
    path.curve((128, 36), (128, 54))
    path.line(128, 84)
    path.curve((128, 108), (148, 128), (172, 128))
    path.line(202, 128)
    path.curve((220, 128), (220, 146))
    path.line(220, 188)
    path.curve((220, 236), (172, 236))
    path.line(68, 236)
    path.curve((20, 236), (20, 188))
    return path.points, rounded((146, 20, 236, 110), 26)


def shapes(size):
    """(tile radius, body outline, core outline) in pixels of `size`."""
    if size in FITTED:
        tile, body, core, socket, r, cr = FITTED[size]
        return tile, fitted_body(body, socket, r, cr), rounded(core, cr)
    # On the tile the mark sits in a viewBox of -40 -40 336 336.
    scale = size / 336
    body, core = (
        [((x + 40) * scale, (y + 40) * scale) for x, y in outline]
        for outline in full_shapes()
    )
    return size * 0.22, body, core


def coverage(outline, size):
    """How much of each pixel `outline` covers, 0 to 1."""
    pixels = [[0.0] * size for _ in range(size)]
    edges = list(zip(outline, outline[1:] + outline[:1]))
    for row in range(size):
        for sub in range(SUBROWS):
            y = row + (sub + 0.5) / SUBROWS
            crossings = sorted(
                x0 + (y - y0) * (x1 - x0) / (y1 - y0)
                for (x0, y0), (x1, y1) in edges
                if (y0 <= y) != (y1 <= y)
            )
            for start, end in zip(crossings[::2], crossings[1::2]):
                for x in range(max(int(start), 0), min(int(end) + 1, size)):
                    part = min(end, x + 1) - max(start, x)
                    if part > 0:
                        pixels[row][x] += part / SUBROWS
    return pixels


def mix(colors, t):
    t = min(max(t, 0.0), 1.0)
    return [a + (b - a) * t for a, b in zip(*colors)]


def render(size):
    radius, body, core = shapes(size)
    edge = max(1.0, size / 256)
    tile = coverage(rounded((0, 0, size, size), radius), size)
    inner = coverage(
        rounded((edge, edge, size - edge, size - edge), max(radius - edge, 0)), size
    )
    parts = []
    for outline, colors in ((body, BODY), (core, CORE)):
        ys = [y for _, y in outline]
        parts.append((coverage(outline, size), colors, min(ys), max(ys)))
    pixels = []
    for y in range(size):
        row = []
        for x in range(size):
            alpha = min(tile[y][x], 1.0)
            if alpha <= 0:
                row.append((0, 0, 0, 0))
                continue
            color = mix(TILE, (x + y) / (2 * size))
            rim = max(alpha - inner[y][x], 0.0) / alpha * RIM_ALPHA
            color = [c + (r - c) * rim for c, r in zip(color, RIM)]
            for cover, colors, top, bottom in parts:
                part = min(cover[y][x], 1.0)
                if part > 0:
                    paint = mix(colors, (y + 0.5 - top) / (bottom - top))
                    color = [c + (p - c) * part for c, p in zip(color, paint)]
            row.append((*(round(c) for c in color), round(255 * alpha)))
        pixels.append(row)
    return pixels


def png(pixels):
    size = len(pixels)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    raw = bytearray()
    above = bytes(size * 4)
    for row in pixels:
        line = bytes(v for p in row for v in p)
        # The "up" filter: gradients compress far better with it.
        raw += b"\x02" + bytes((a - b) & 0xFF for a, b in zip(line, above))
        above = line
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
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
    if len(sys.argv) == 3:
        Path(sys.argv[2]).write_bytes(png(render(int(sys.argv[1]))))
        return
    # PNG entries from 40 px up keep the program small.
    images = [(s, png(render(s)) if s >= 40 else bitmap(render(s))) for s in SIZES]
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in images:
        dim = size % 256
        out += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    out += b"".join(data for _, data in images)
    target = Path(__file__).resolve().parent.parent / "assets" / "affix.ico"
    target.write_bytes(out)
    sizes = ", ".join(f"{s}: {len(d)}" for s, d in images)
    print(f"{target}: {len(out)} bytes ({sizes})")
    logo = target.with_suffix(".png")
    logo.write_bytes(png(render(256)))
    print(f"{logo}: {logo.stat().st_size} bytes")


if __name__ == "__main__":
    main()
