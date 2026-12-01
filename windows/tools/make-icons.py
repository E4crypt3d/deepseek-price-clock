#!/usr/bin/env python3
"""Rasterise assets/whale_logo.svg into the assets the Windows clock embeds.

The tray is 16 px at 100 % scaling, so the icon has to be drawn at that size
rather than shrunk from a screenshot: the whale is a thick outline around a
hollow body, and a downscaled bitmap turns that hole into a ring. Rendering the
Bezier paths straight into the target pixel grid keeps the silhouette crisp.

Two kinds of output, both next to the Rust crate:

  windows/rust/assets/app.ico       the exe and window icon, in logo blue
  windows/rust/assets/whale-NN.mask one 8-bit alpha mask per tray size

The tray masks are stored as bare coverage, not colour: 6.9 KB for the whole
set instead of ~172 KB of four pre-coloured multi-size .ico files, and the app
tints them green or red at startup. That also means the tray can follow the
light/dark taskbar without shipping two more copies of the artwork.

Pure standard library. Run it whenever the artwork changes:

    python windows/tools/make-icons.py
"""

from __future__ import annotations

import math
import re
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SVG = ROOT / "assets" / "whale_logo.svg"
ASSETS = ROOT / "windows" / "rust" / "assets"

LOGO_BLUE = (0x1E, 0x46, 0xF5)

# The app icon is a real .ico because Explorer, Alt-Tab and the taskbar read it
# from the PE resources. Every size Windows asks for is present — a gap makes
# Explorer upscale a small frame and the result looks soft.
APP_SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)

# The tile behind the app icon. A bare blue glyph disappears against a dark
# Explorer background — #1E46F5 is dark and low-contrast at 16 px — so the mark
# sits on a filled rounded tile, the way most Windows app icons do.
PLATE_INSET = 0.0        # full bleed
PLATE_RADIUS = 220.0     # corner radius, in the fitted 1000-unit space
WHALE_SCALE = 0.78       # how much of the tile the mark covers

# Every size Windows asks a tray icon for: 16 at 100 % scaling, 20 at 125 %,
# 24 at 150 %, 32 at 200 %, 48 at 300 %.
TRAY_SIZES = (16, 20, 24, 32, 40, 48)

# The hollow body is the whale: it is roughly nine pixels across even at 16 px,
# so it survives the smallest frame and reads better than a solid blob. Kept as
# a knob because it is the one thing worth re-testing if the artwork changes.
SOLID_BELOW = 0

# A little breathing room inside the box, as a percentage of the viewBox, so
# the whale does not touch the edge of a 16 px cell.
PADDING_PERCENT = 6.0


# --------------------------------------------------------------------------
# Fitting the mark to an icon cell
#
# Two things decide whether the logo survives at 16 px. It has to fill the
# square — the artwork's ink is wider than it is tall, so scaling the viewBox
# leaves it floating with dead space and it reads as a small smudge. And its
# outline has to be thick enough to exist: at icon sizes the strokes land around
# two pixels, so they are dilated a little. Neither changes the drawing, which
# is why the real logo is used for the tray as well as the exe.

# Padding inside the icon cell, as a percentage of the mark's longest side.
FIT_PADDING = 5.0

# Dilate by this many pixels, so the outline keeps a consistent optical weight
# from the 16 px tray up to the 48 px taskbar at 300 % scaling.
def bolden_for(size: int) -> float:
    return round(0.18 + 0.0096 * size, 2)


def fit_to_box(subpaths, padding_pct: float = FIT_PADDING):
    """Centre and scale the drawing so its ink fills a 1000x1000 cell."""
    x0, y0, x1, y1 = ink_bounds(subpaths)
    side = max(x1 - x0, y1 - y0)
    pad = side * padding_pct / 100.0
    scale = 1000.0 / (side + 2.0 * pad)
    cx, cy = (x0 + x1) / 2.0, (y0 + y1) / 2.0
    return [
        [((p[0] - cx) * scale + 500.0, (p[1] - cy) * scale + 500.0) for p in poly]
        for poly in subpaths
    ]


# --------------------------------------------------------------------------
# SVG path -> polygons

TOKEN = re.compile(r"([MCLZmclz])|(-?\d*\.?\d+(?:[eE][-+]?\d+)?)")


def parse_path(d: str):
    """Flatten the path into closed polygons of line segments.

    Handles `M`, `C`, `L` and `Z`, in both absolute (upper case) and relative
    (lower case) form — the full-size artwork uses absolute curves and the
    small-size one uses relative, and both are valid SVG.
    """
    tokens = TOKEN.findall(d)
    subpaths: list[list[tuple[float, float]]] = []
    current: list[tuple[float, float]] = []
    pos = (0.0, 0.0)
    start = (0.0, 0.0)
    numbers: list[float] = []
    command = None

    def take(n: int) -> list[float]:
        out = numbers[:n]
        del numbers[:n]
        return out

    i = 0
    while i < len(tokens):
        cmd, num = tokens[i]
        if cmd:
            command = cmd
            i += 1
            if cmd in "Zz":
                if current:
                    current.append(start)
                    subpaths.append(current)
                    current = []
                pos = start
            continue
        numbers.append(float(num))
        i += 1

        if command in "Mm" and len(numbers) >= 2:
            x, y = take(2)
            if command == "m":
                x, y = pos[0] + x, pos[1] + y
            if current:
                subpaths.append(current)
            pos = start = (x, y)
            current = [pos]
            # A second coordinate pair after a moveto is an implicit lineto.
            command = "L" if command == "M" else "l"
        elif command in "Ll" and len(numbers) >= 2:
            x, y = take(2)
            if command == "l":
                x, y = pos[0] + x, pos[1] + y
            pos = (x, y)
            current.append(pos)
        elif command in "Cc" and len(numbers) >= 6:
            x1, y1, x2, y2, x, y = take(6)
            if command == "c":
                x1, y1 = pos[0] + x1, pos[1] + y1
                x2, y2 = pos[0] + x2, pos[1] + y2
                x, y = pos[0] + x, pos[1] + y
            current.extend(flatten_cubic(pos, (x1, y1), (x2, y2), (x, y)))
            pos = (x, y)

    if current:
        current.append(start)
        subpaths.append(current)
    return subpaths


def flatten_cubic(p0, p1, p2, p3, tolerance: float = 0.35):
    """Adaptive subdivision: recurse until the curve is flat enough."""
    out: list[tuple[float, float]] = []

    def recurse(a, b, c, dd, depth):
        # Flatness: how far the control points stray from the chord.
        ux, uy = dd[0] - a[0], dd[1] - a[1]
        vx1, vy1 = b[0] - a[0], b[1] - a[1]
        vx2, vy2 = c[0] - a[0], c[1] - a[1]
        cross1 = abs(vx1 * uy - vy1 * ux)
        cross2 = abs(vx2 * uy - vy2 * ux)
        chord = math.hypot(ux, uy)
        if depth >= 12 or chord == 0 or (cross1 + cross2) / chord <= tolerance:
            out.append(dd)
            return
        ab = mid(a, b)
        bc = mid(b, c)
        cd = mid(c, dd)
        abc = mid(ab, bc)
        bcd = mid(bc, cd)
        abcd = mid(abc, bcd)
        recurse(a, ab, abc, abcd, depth + 1)
        recurse(abcd, bcd, cd, dd, depth + 1)

    recurse(p0, p1, p2, p3, 0)
    return out


def mid(a, b):
    return ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0)


def ink_bounds(subpaths):
    """The tight box around the drawing, ignoring the viewBox's slack."""
    xs = [p[0] for poly in subpaths for p in poly]
    ys = [p[1] for poly in subpaths for p in poly]
    return min(xs), min(ys), max(xs), max(ys)


def bolden(pixels, size: int, radius: float):
    """Thicken coverage by about `radius` pixels.

    The mark is a thin outline; at icon sizes its strokes land around two
    pixels, which reads as weak and wispy beside other taskbar icons. Dilating
    the antialiased coverage — rather than a thresholded bitmap — keeps the
    edges soft.
    """
    if radius <= 0.0:
        return pixels
    r = int(math.ceil(radius))
    alphas = [p[3] for p in pixels]
    out = list(pixels)
    limit = radius * radius + radius
    for y in range(size):
        for x in range(size):
            best = alphas[y * size + x]
            for dy in range(-r, r + 1):
                yy = y + dy
                if yy < 0 or yy >= size:
                    continue
                for dx in range(-r, r + 1):
                    if dx * dx + dy * dy > limit:
                        continue
                    xx = x + dx
                    if xx < 0 or xx >= size:
                        continue
                    v = alphas[yy * size + xx]
                    if v > best:
                        best = v
            if best > alphas[y * size + x]:
                r0, g0, b0, _ = pixels[y * size + x]
                out[y * size + x] = (r0, g0, b0, best)
    return out


# --------------------------------------------------------------------------
# Scanline fill (even-odd), supersampled

def rasterise(subpaths, size: int, vb: tuple[float, float], colour, samples: int):
    """Coverage-sample the polygons into a size x size RGBA image.

    Vertical resolution comes from `samples` sub-scanlines per pixel row, but
    each span is then accumulated with its *exact* horizontal overlap rather
    than being snapped to whole sub-pixels. Snapping was the difference between
    a smooth curve and the staircase it used to produce: `floor`/`ceil` on every
    span pushed edges outward by up to a whole sub-pixel and quantised them, so
    a 48 px icon came out in visible 2-3 px steps.
    """
    edges = []
    for poly in subpaths:
        for (x0, y0), (x1, y1) in zip(poly, poly[1:]):
            if y0 != y1:
                edges.append((x0, y0, x1, y1))

    vb_w, vb_h = vb
    scale = size / max(vb_w, vb_h)
    ox = (size - vb_w * scale) / 2.0
    oy = (size - vb_h * scale) / 2.0
    step = 1.0 / (scale * samples)
    inv_samples = 1.0 / samples

    coverage = [0.0] * (size * size)
    for sy in range(size * samples):
        y = (sy + 0.5) * step - oy / scale
        xs = []
        for x0, y0, x1, y1 in edges:
            if (y0 <= y < y1) or (y1 <= y < y0):
                xs.append(x0 + (y - y0) * (x1 - x0) / (y1 - y0))
        if len(xs) < 2:
            continue
        xs.sort()
        row = (sy // samples) * size
        for k in range(0, len(xs) - 1, 2):
            # Span ends in device pixels.
            a = (xs[k] * scale + ox)
            b = (xs[k + 1] * scale + ox)
            if b <= a:
                continue
            lo_px = max(0, int(math.floor(a)))
            hi_px = min(size - 1, int(math.floor(b)))
            for px in range(lo_px, hi_px + 1):
                overlap = min(b, px + 1.0) - max(a, float(px))
                if overlap > 0.0:
                    coverage[row + px] += overlap * inv_samples

    pixels = []
    for c in coverage:
        alpha = int(round(min(1.0, c) * 255.0))
        pixels.append((colour[0], colour[1], colour[2], alpha))
    return pixels


def solid_fill(pixels, size: int, colour):
    """Fill the enclosed holes, for frames too small to show them.

    Flood the background in from the border; whatever the flood cannot reach is
    inside the mark. At 16 px the whale's hollow body is under one pixel wide,
    so it fills in as noise — making it deliberately solid is cleaner and
    reads as a whale instead of a letter O.
    """
    inside = [p[3] > 96 for p in pixels]
    seen = [False] * (size * size)
    stack = []
    for i in range(size):
        for j in (0, size - 1):
            stack.append((i, j))
            stack.append((j, i))
    while stack:
        x, y = stack.pop()
        if x < 0 or y < 0 or x >= size or y >= size:
            continue
        i = y * size + x
        if seen[i] or inside[i]:
            continue
        seen[i] = True
        stack += [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]

    out = list(pixels)
    for y in range(size):
        for x in range(size):
            i = y * size + x
            if not inside[i] and not seen[i]:
                out[i] = (colour[0], colour[1], colour[2], 255)
    return out


# --------------------------------------------------------------------------
# ICO

def dib_entry(pixels, size: int) -> bytes:
    header = struct.pack(
        "<IiiHHIIiiII",
        40, size, size * 2, 1, 32, 0, size * size * 4, 0, 0, 0, 0,
    )
    xor = bytearray()
    for y in range(size - 1, -1, -1):
        for x in range(size):
            r, g, b, a = pixels[y * size + x]
            xor += bytes((b, g, r, a))
    # 1 bpp AND mask, rows padded to 4 bytes. All zero: alpha does the work.
    and_mask = bytes((((size + 31) // 32) * 4) * size)
    return header + bytes(xor) + and_mask


def png_entry(pixels, size: int) -> bytes:
    raw = bytearray()
    for y in range(size):
        raw.append(0)
        for x in range(size):
            raw += bytes(pixels[y * size + x])

    def chunk(kind: bytes, body: bytes) -> bytes:
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF))

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
            + chunk(b"IEND", b""))


def write_ico(path: Path, frames) -> None:
    count = len(frames)
    offset = 6 + 16 * count
    directory = bytearray(struct.pack("<HHH", 0, 1, count))
    blobs = []
    for size, payload in frames:
        dim = 0 if size >= 256 else size
        directory += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32,
                                 len(payload), offset)
        blobs.append(payload)
        offset += len(payload)
    path.write_bytes(bytes(directory) + b"".join(blobs))


def rounded_rect_polygon(size: float, radius: float, inset: float, steps: int = 48):
    """A rounded square as a polygon, for the icon tile."""
    lo, hi = inset, size - inset
    r = min(radius, (hi - lo) / 2.0)
    pts = []
    # Four corners, each an arc, walked clockwise.
    for cx, cy, start in (
        (hi - r, lo + r, -90.0),
        (hi - r, hi - r, 0.0),
        (lo + r, hi - r, 90.0),
        (lo + r, lo + r, 180.0),
    ):
        for k in range(steps):
            a = math.radians(start + 90.0 * k / steps)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def compose_plate(plate, whale):
    """White mark over the coloured tile, keeping both antialiased."""
    out = []
    for p, w in zip(plate, whale):
        wa = w[3] / 255.0
        pa = p[3] / 255.0
        a = wa + pa * (1.0 - wa)
        if a <= 0.0:
            out.append((0, 0, 0, 0))
            continue
        rgb = [
            (w[c] * wa + p[c] * pa * (1.0 - wa)) / a
            for c in range(3)
        ]
        out.append((int(round(rgb[0])), int(round(rgb[1])),
                    int(round(rgb[2])), int(round(a * 255.0))))
    return out


def build_app_icon(fitted) -> None:
    """The one icon that has to be a real file, for the PE resources."""
    tile = [rounded_rect_polygon(1000.0, PLATE_RADIUS, PLATE_INSET)]
    # The mark sits on the tile, scaled down so it has room to breathe.
    mark = [
        [((p[0] - 500.0) * WHALE_SCALE + 500.0,
          (p[1] - 500.0) * WHALE_SCALE + 500.0) for p in poly]
        for poly in fitted
    ]

    frames = []
    for size in APP_SIZES:
        # 16 sub-scanlines: plenty at these sizes, and cheap.
        plate = rasterise(tile, size, (1000.0, 1000.0), LOGO_BLUE, 16)
        whale = rasterise(mark, size, (1000.0, 1000.0), (255, 255, 255), 16)
        # Bolden in absolute pixels: the mark is smaller than the tile, so
        # scaling the radius down with it would leave the strokes thin again.
        whale = bolden(whale, size, bolden_for(size))
        pixels = compose_plate(plate, whale)
        payload = png_entry(pixels, size) if size >= 128 else dib_entry(pixels, size)
        frames.append((size, payload))

    out = ASSETS / "app.ico"
    write_ico(out, frames)
    print(f"{out.relative_to(ROOT)}  {len(APP_SIZES)} sizes, {out.stat().st_size:,} bytes")


def build_tray_masks(fitted) -> None:
    """One bare alpha mask per tray size; the app supplies the colour.

    8 bits per pixel is more than enough for a 16 px glyph and keeps the whole
    set under 7 KB, versus ~43 KB per pre-coloured .ico.
    """
    total = 0
    for size in TRAY_SIZES:
        pixels = rasterise(fitted, size, (1000.0, 1000.0), (255, 255, 255), 16)
        pixels = bolden(pixels, size, bolden_for(size))
        alpha = bytes(p[3] for p in pixels)
        out = ASSETS / f"whale-{size}.mask"
        out.write_bytes(alpha)
        total += len(alpha)
        print(f"{out.relative_to(ROOT)}  {size}x{size}, {len(alpha):,} bytes")
    print(f"tray masks total: {total:,} bytes")


def main() -> int:
    if not SVG.exists():
        raise SystemExit(f"missing {SVG}")
    ASSETS.mkdir(parents=True, exist_ok=True)

    source = SVG.read_text(encoding="utf-8")
    match = re.search(r'\sd="([^"]+)"', source, re.S)
    if not match:
        raise SystemExit("no path data in the SVG")
    view_box = re.search(r'viewBox="([^"]+)"', source)
    vb = (1000.0, 1000.0)
    if view_box:
        parts = [float(v) for v in view_box.group(1).replace(",", " ").split()]
        if len(parts) == 4:
            vb = (parts[2], parts[3])

    subpaths = parse_path(match.group(1))
    points = sum(len(p) for p in subpaths)
    x0, y0, x1, y1 = ink_bounds(subpaths)

    # Fit the ink, not the viewBox: the artwork is wider than it is tall, so
    # scaling the viewBox leaves the mark floating in dead space.
    fitted = fit_to_box(subpaths)
    print(f"whale_logo.svg  {len(subpaths)} subpaths, {points} points, "
          f"ink {x1 - x0:.0f}x{y1 - y0:.0f}, {FIT_PADDING:g}% padding")

    build_app_icon(fitted)
    build_tray_masks(fitted)
    return 0


if __name__ == "__main__":
    sys.exit(main())
