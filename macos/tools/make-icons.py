#!/usr/bin/env python3
"""Rasterise the macOS clock's embedded artwork.

Three outputs, all next to the Rust crate:

  macos/rust/assets/deepseek-36.mask the DeepSeek whale menu bar icon, alpha mask
  macos/rust/assets/deepseek-36.mask (and 18) at logical 18 pt / Retina 36 px
  macos/rust/assets/github-dark.png  the octocat button, tinted for dark cards
  macos/rust/assets/github-light.png the octocat button, tinted for light cards

Pure standard library. Run it whenever the artwork changes:

    python macos/tools/make-icons.py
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
DEEPSEEK_SVG = ROOT / "assets" / "deepseek_logo.svg"
GITHUB_SVG = ROOT / "assets" / "github_logo.svg"
ASSETS = ROOT / "macos" / "rust" / "assets"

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

# Every tray size Windows asks for: 16 at 100 % scaling, 20 at 125 %, 24 at
# 150 %, 28 at 175 %, 32 at 200 %, 40 at 250 %, 48 at 300 %, 64 at 400 %. The
# app picks the largest frame that fits, so an in-between size is a small
# downscale rather than a blurry upscale.
TRAY_SIZES = (16, 20, 24, 28, 32, 40, 48, 64)

# Every icon size the card can ask for at a whole-number DPI scale: 16 at
# 100 %, 20 at 125 %, 24 at 150 %, 32 at 200 %, 48 at 300 %.
GITHUB_SIZES = (16, 20, 24, 32, 48)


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

NUMBER = re.compile(r"[+-]?(?:\d*\.\d+|\d+\.?)(?:[eE][+-]?\d+)?")
SEPARATORS = " \t\r\n,"


def parse_path(d: str):
    """Flatten the path into closed polygons of line segments.

    Handles `M`, `C`, `L`, `Z` and `A` in both absolute (upper case) and
    relative (lower case) form, plus the implicit repetition of every command
    and the moveto-then-lineto rule. Arcs matter because icon artwork from the
    web is not all curves — the GitHub mark is mostly cubics but carries two
    elliptical arcs, and their large-arc/sweep flags are single characters that
    may sit glued to the next coordinate ("0 0112" is two flags and a point).
    A plain token stream cannot see that boundary, so this walks the string
    with a command-aware reader and rewrites arcs as cubics on the way past.
    """
    subpaths: list[list[tuple[float, float]]] = []
    current: list[tuple[float, float]] = []
    pos = (0.0, 0.0)
    start = (0.0, 0.0)
    command = None
    i, n = 0, len(d)

    def skip_separators():
        nonlocal i
        while i < n and d[i] in SEPARATORS:
            i += 1

    def number():
        nonlocal i
        skip_separators()
        match = NUMBER.match(d, i)
        if not match:
            raise ValueError(f"expected a number at {d[i:i + 12]!r}")
        i = match.end()
        return float(match.group(0))

    def flag():
        nonlocal i
        skip_separators()
        if i < n and d[i] in "01":
            value = d[i] == "1"
            i += 1
            return value
        raise ValueError("expected a 0/1 arc flag")

    def pair(relative):
        x, y = number(), number()
        if relative:
            x, y = pos[0] + x, pos[1] + y
        return x, y

    while True:
        skip_separators()
        if i >= n:
            break
        ch = d[i]
        if ch.isalpha():
            i += 1
            command = ch
        elif command is None:
            raise ValueError(f"path starts with coordinates at {ch!r}")
        ch = command

        if ch in "Zz":
            if current:
                current.append(start)
                subpaths.append(current)
                current = []
            pos = start
            command = None  # Z never repeats implicitly

        elif ch in "Mm":
            relative = ch == "m"
            first = True
            while True:
                saved = i
                try:
                    x, y = pair(relative)
                except ValueError:
                    i = saved
                    break
                if first:
                    if current:
                        subpaths.append(current)
                    current = []
                    start = pos = (x, y)
                    current = [pos]
                    first = False
                else:
                    # Further pairs after a moveto are implicit linetos.
                    pos = (x, y)
                    current.append(pos)

        elif ch in "Ll":
            x, y = pair(ch == "l")
            pos = (x, y)
            current.append(pos)

        elif ch in "Cc":
            relative = ch == "c"
            x1, y1, x2, y2, x, y = (number() for _ in range(6))
            if relative:
                x1, y1 = pos[0] + x1, pos[1] + y1
                x2, y2 = pos[0] + x2, pos[1] + y2
                x, y = pos[0] + x, pos[1] + y
            current.extend(flatten_cubic(pos, (x1, y1), (x2, y2), (x, y)))
            pos = (x, y)

        elif ch in "Aa":
            relative = ch == "a"
            rx, ry, rotation = number(), number(), number()
            large, sweep = flag(), flag()
            x, y = number(), number()
            if relative:
                x, y = pos[0] + x, pos[1] + y
            for c1, c2, to in arc_cubics(pos, rx, ry, rotation, large, sweep, (x, y)):
                current.extend(flatten_cubic(pos, c1, c2, to))
                pos = to

        else:
            raise ValueError(f"unsupported path command {ch!r}")

    if current:
        current.append(start)
        subpaths.append(current)
    return subpaths


def arc_cubics(p0, rx, ry, rotation, large, sweep, p1):
    """Split one elliptical arc (endpoint parameterisation) into cubics.

    The standard conversion: recover the ellipse centre from the chord, scale
    the radii up if the arc does not otherwise fit, cut the sweep at
    90-degree boundaries, and place each pair of control points on the
    endpoints' tangents. At most four segments per arc, so a whole icon's
    worth of arcs stays a rounding error next to the supersampled fill.
    """
    x0, y0 = p0
    x1, y1 = p1
    if (x0, y0) == (x1, y1):
        return []
    rx, ry = abs(rx), abs(ry)
    if rx == 0.0 or ry == 0.0:
        # Degenerate arc: a straight line beats a divide-by-zero.
        return [((x0, y0), ((x0 + x1) / 2.0, (y0 + y1) / 2.0), (x1, y1))]

    phi = math.radians(rotation)
    cos_p, sin_p = math.cos(phi), math.sin(phi)
    dx, dy = (x0 - x1) / 2.0, (y0 - y1) / 2.0
    x1p = cos_p * dx + sin_p * dy
    y1p = -sin_p * dx + cos_p * dy

    # Radii too small to reach: scale them up to the unique ellipse that fits.
    lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
    if lam > 1.0:
        scale = math.sqrt(lam)
        rx, ry = scale * rx, scale * ry

    numerator = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p
    denominator = rx * rx * y1p * y1p + ry * ry * x1p * x1p
    factor = math.sqrt(max(0.0, numerator / denominator))
    if large == sweep:
        factor = -factor
    cxp = factor * rx * y1p / ry
    cyp = -factor * ry * x1p / rx
    cx = cos_p * cxp - sin_p * cyp + (x0 + x1) / 2.0
    cy = sin_p * cxp + cos_p * cyp + (y0 + y1) / 2.0

    def angle(ux, uy, vx, vy):
        # atan2 keeps the quadrant; acos alone cannot tell 90 from -90.
        return math.atan2(ux * vy - uy * vx, ux * vx + uy * vy)

    theta = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    sweep_angle = angle(
        (x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry
    )
    if not sweep and sweep_angle > 0.0:
        sweep_angle -= 2.0 * math.pi
    elif sweep and sweep_angle < 0.0:
        sweep_angle += 2.0 * math.pi

    segments = max(1, math.ceil(abs(sweep_angle) / (math.pi / 2.0)))
    delta = sweep_angle / segments
    k = 4.0 / 3.0 * math.tan(delta / 4.0)

    def point_at(t):
        cos_t, sin_t = math.cos(t), math.sin(t)
        return (
            cx + rx * cos_t * cos_p - ry * sin_t * sin_p,
            cy + rx * cos_t * sin_p + ry * sin_t * cos_p,
        )

    def tangent_at(t):
        cos_t, sin_t = math.cos(t), math.sin(t)
        return (
            -rx * sin_t * cos_p - ry * cos_t * sin_p,
            -rx * sin_t * sin_p + ry * cos_t * cos_p,
        )

    out = []
    for step in range(segments):
        t0 = theta + step * delta
        t1 = theta + (step + 1) * delta
        p_from = point_at(t0)
        p_to = point_at(t1)
        d0 = tangent_at(t0)
        d1 = tangent_at(t1)
        out.append((
            (p_from[0] + k * d0[0], p_from[1] + k * d0[1]),
            (p_to[0] - k * d1[0], p_to[1] - k * d1[1]),
            p_to,
        ))
    return out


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

    8 bits per pixel keeps the whole ladder near 11 KB. The whale is dilated a
    little at each size so its outline keeps the same optical weight in a
    16 px notification area as it has in the 400 % taskbar.
    """
    total = 0
    for size in TRAY_SIZES:
        pixels = rasterise(fitted, size, (1000.0, 1000.0), (255, 255, 255), 16)
        pixels = bolden(pixels, size, bolden_for(size))
        alpha = bytes(p[3] for p in pixels)
        out = ASSETS / f"deepseek-{size}.mask"
        out.write_bytes(alpha)
        total += len(alpha)
        print(f"{out.relative_to(ROOT)}  {size}x{size}, {len(alpha):,} bytes")
    print(f"tray masks total: {total:,} bytes")


def build_github_masks(fitted) -> None:
    """One bare alpha mask per card icon size; the card supplies the colour.

    8 bits per pixel is more than enough for a 16 px glyph and keeps the whole
    set under 5 KB, versus ~43 KB per pre-coloured .ico. No dilation here: the
    octocat is already solid, and thickening it would close the gaps between
    its tentacles and its body at the small sizes.
    """
    total = 0
    for size in GITHUB_SIZES:
        pixels = rasterise(fitted, size, (1000.0, 1000.0), (255, 255, 255), 16)
        alpha = bytes(p[3] for p in pixels)
        out = ASSETS / f"github-{size}.mask"
        out.write_bytes(alpha)
        total += len(alpha)
        print(f"{out.relative_to(ROOT)}  {size}x{size}, {len(alpha):,} bytes")
    print(f"github masks total: {total:,} bytes")


def load_svg(path: Path):
    """Flatten an SVG's single path into fitted subpaths."""
    source = path.read_text(encoding="utf-8")
    match = re.search(r'\sd="([^"]+)"', source, re.S)
    if not match:
        raise SystemExit(f"no path data in {path.name}")
    subpaths = parse_path(match.group(1))
    points = sum(len(p) for p in subpaths)
    x0, y0, x1, y1 = ink_bounds(subpaths)
    fitted = fit_to_box(subpaths)
    print(f"{path.name}  {len(subpaths)} subpaths, {points} points, "
          f"ink {x1 - x0:.0f}x{y1 - y0:.0f}, {FIT_PADDING:g}% padding")
    return fitted


MAC_TRAY_SIZES = (18, 36)


def build_mac_tray_masks(fitted) -> None:
    for size in MAC_TRAY_SIZES:
        pixels = rasterise(fitted, size, (1000.0, 1000.0), (255, 255, 255), 16)
        pixels = bolden(pixels, size, bolden_for(size))
        alpha = bytes(p[3] for p in pixels)
        out = ASSETS / f"deepseek-{size}.mask"
        out.write_bytes(alpha)
        print(f"{out.relative_to(ROOT)}  {size}x{size}, {len(alpha):,} bytes")


def build_mac_github(fitted) -> None:
    # 32 px source is drawn into a 16 pt box, so it is sharp on Retina and
    # clean when downsampled on a 1x display.
    size = 32
    masks = rasterise(fitted, size, (1000.0, 1000.0), (255, 255, 255), 16)
    for name, colour in (("dark", (230, 230, 230)), ("light", (36, 41, 47))):
        pixels = [
            (colour[0], colour[1], colour[2], p[3]) for p in masks
        ]
        out = ASSETS / f"github-{name}.png"
        out.write_bytes(png_entry(pixels, size))
        print(f"{out.relative_to(ROOT)}  {size}x{size}, {out.stat().st_size:,} bytes")


def build_mac_app_icon(fitted) -> None:
    # Used by the .app bundle: clipboard/Finder at 2x and the .icns ladder.
    tile = [rounded_rect_polygon(1000.0, PLATE_RADIUS, PLATE_INSET)]
    mark = [
        [((p[0] - 500.0) * WHALE_SCALE + 500.0,
          (p[1] - 500.0) * WHALE_SCALE + 500.0) for p in poly]
        for poly in fitted
    ]
    size = 1024
    plate = rasterise(tile, size, (1000.0, 1000.0), LOGO_BLUE, 16)
    whale = rasterise(mark, size, (1000.0, 1000.0), (255, 255, 255), 16)
    whale = bolden(whale, size, bolden_for(size))
    pixels = compose_plate(plate, whale)
    out = ASSETS / "app-icon-1024.png"
    out.write_bytes(png_entry(pixels, size))
    print(f"{out.relative_to(ROOT)}  {size}x{size}, {out.stat().st_size:,} bytes")


def main() -> int:
    for path in (SVG, DEEPSEEK_SVG, GITHUB_SVG):
        if not path.exists():
            raise SystemExit(f"missing {path}")
    ASSETS.mkdir(parents=True, exist_ok=True)

    build_mac_tray_masks(load_svg(DEEPSEEK_SVG))
    build_mac_github(load_svg(GITHUB_SVG))
    build_mac_app_icon(load_svg(SVG))
    return 0


if __name__ == "__main__":
    sys.exit(main())
