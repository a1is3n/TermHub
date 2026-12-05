"""Draws the app icon (an original design: a dark rounded tile with a green prompt ">_")
and writes assets/icon.ico (16..256 px, PNG entries) and assets/icon-256.png.
Standard library only."""
import math
import os
import struct
import sys
import zlib

OUT = sys.argv[1] if len(sys.argv) > 1 else "assets"
os.makedirs(OUT, exist_ok=True)


def mix(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(len(a)))


def sd_round_rect(x, y, cx, cy, hw, hh, r):
    qx = abs(x - cx) - (hw - r)
    qy = abs(y - cy) - (hh - r)
    ox, oy = max(qx, 0.0), max(qy, 0.0)
    return math.hypot(ox, oy) + min(max(qx, qy), 0.0) - r


def sd_segment(x, y, ax, ay, bx, by):
    px, py = x - ax, y - ay
    dx, dy = bx - ax, by - ay
    h = max(0.0, min(1.0, (px * dx + py * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - dx * h, py - dy * h)


TOP = (0x26, 0x2b, 0x48)
BOTTOM = (0x12, 0x14, 0x26)
GREEN = (0x21, 0xb5, 0x68)
GREEN_HI = (0x3e, 0xd7, 0xbe)
EDGE = (0x3a, 0x40, 0x66)


def shade(u, v):
    """Colour (r, g, b, a) at unit coordinates u, v in [0, 1]."""
    d_tile = sd_round_rect(u, v, 0.5, 0.5, 0.46, 0.46, 0.17)
    if d_tile > 0:
        return (0, 0, 0, 0)
    col = mix(TOP, BOTTOM, v)
    if d_tile > -0.018:
        col = mix(col, EDGE, 0.8)
    # chevron ">"
    w = 0.055
    d_chev = min(sd_segment(u, v, 0.27, 0.32, 0.47, 0.5), sd_segment(u, v, 0.47, 0.5, 0.27, 0.68))
    # underscore "_"
    d_bar = sd_segment(u, v, 0.53, 0.68, 0.73, 0.68)
    d = min(d_chev, d_bar) - w
    if d < 0:
        col = mix(GREEN_HI, GREEN, v)
    return (col[0], col[1], col[2], 255)


def render(size):
    ss = 4 if size <= 64 else 3
    rows = []
    for y in range(size):
        row = bytearray([0])
        for x in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sy in range(ss):
                for sx in range(ss):
                    u = (x + (sx + 0.5) / ss) / size
                    v = (y + (sy + 0.5) / ss) / size
                    r, g, b, a = shade(u, v)
                    acc[0] += r * a
                    acc[1] += g * a
                    acc[2] += b * a
                    acc[3] += a
            n = ss * ss
            a = acc[3] / n
            if a > 0:
                row += bytes([int(acc[0] / acc[3]), int(acc[1] / acc[3]), int(acc[2] / acc[3]), int(a)])
            else:
                row += bytes([0, 0, 0, 0])
        rows.append(bytes(row))
    return b"".join(rows)


def png(size, raw):
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pngs = [(s, png(s, render(s))) for s in sizes]
with open(os.path.join(OUT, "icon-256.png"), "wb") as f:
    f.write(pngs[-1][1])
header = struct.pack("<HHH", 0, 1, len(pngs))
offset = 6 + 16 * len(pngs)
entries = b""
data = b""
for s, p in pngs:
    entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(p), offset + len(data))
    data += p
with open(os.path.join(OUT, "icon.ico"), "wb") as f:
    f.write(header + entries + data)
print("wrote", OUT)
