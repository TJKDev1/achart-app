#!/usr/bin/env python3
"""Rasterises the brand mark into the window icons the app loads with `include_bytes!`.

The app adds no image crate (CLAUDE.md), so the icons are rasterised once, here, and committed as
raw pixels, 8-bit RGBA, row by row from the top left:

- `assets/brand/icon-64.rgba`, 64 by 64 pixels, from `mark.svg`, which the app uses. It covers
  the title bar and taskbar up to 200% scaling, where Windows asks for 32 and 48.
- `assets/brand/icon-32.rgba`, 32 by 32 pixels, from `mark-24.svg`, the mark drawn for small
  sizes, for when the engine takes an icon in several sizes.

Each is a rounded tile in the brand teal with the mark in white, the one-colour mark
DESIGN-SYSTEM §6 allows, so it reads on light and dark title bars and taskbars alike. The mark's
outline keeps a sixth of the tile clear on each side.

A headless Edge or Chrome draws each tile and saves a PNG, and the standard library's zlib
decodes it. The committed files were drawn with Microsoft Edge 159.0.4402.55 on Windows. Run the
script again after the mark changes, and commit the new files.

Usage: python scripts/rasterise-icon.py [browser]

Without an argument it looks for Edge, Chrome or Chromium in their usual places.
"""

import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

TEAL = "#0B7285"
ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
# Each icon's size in pixels, the mark it's drawn from, and how much of that mark's view box its
# outline spans: mark.svg draws from 2 to 30 of 32 units, mark-24.svg from 2 to 22 of 24.
ICONS = [
    (64, "mark.svg", 28 / 32),
    (32, "mark-24.svg", 20 / 24),
]
# The clear space on each side of the mark, as a share of the tile.
CLEAR = 1 / 6
# The corners' radius, as a share of the tile.
CORNER = 3 / 16

BROWSERS = [
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "microsoft-edge",
    "google-chrome",
    "chromium",
    "chromium-browser",
]


def main():
    browser = sys.argv[1] if len(sys.argv) > 1 else find_browser()
    for size, mark, outline in ICONS:
        rgba = draw(browser, size, (BRAND / mark).read_text(encoding="utf-8"), outline)
        output = BRAND / f"icon-{size}.rgba"
        output.write_bytes(rgba)
        print(f"wrote {output.relative_to(ROOT)}: {len(rgba)} bytes")


def tile(size, svg, outline):
    """A page of one teal tile of `size` pixels with `svg` in white in its middle."""
    box = size * (1 - 2 * CLEAR) / outline
    offset = (size - box) / 2
    mark = svg.replace("currentColor", "#FFFFFF").replace(
        "<svg ",
        f"<svg width='{box}' height='{box}' "
        f"style='position:absolute;left:{offset}px;top:{offset}px' ",
        1,
    )
    return (
        "<!doctype html><html><body style='margin:0;background:transparent'>"
        f"<div style='position:relative;width:{size}px;height:{size}px;"
        f"border-radius:{size * CORNER}px;background:{TEAL}'>{mark}</div>"
        "</body></html>"
    )


def draw(browser, size, svg, outline):
    """The RGBA pixels of the tile for `svg`, `size` pixels square, as `browser` draws it."""
    with tempfile.TemporaryDirectory() as folder:
        html = Path(folder) / "icon.html"
        png = Path(folder) / "icon.png"
        html.write_text(tile(size, svg, outline), encoding="utf-8")
        subprocess.run(
            [
                browser,
                "--headless",
                "--disable-gpu",
                "--hide-scrollbars",
                "--force-device-scale-factor=1",
                "--default-background-color=00000000",
                f"--window-size={size},{size}",
                f"--user-data-dir={Path(folder) / 'profile'}",
                f"--screenshot={png}",
                html.as_uri(),
            ],
            check=True,
            capture_output=True,
        )
        width, height, rgba = decode_png(png.read_bytes())
    if (width, height) != (size, size):
        sys.exit(f"the browser drew {width} by {height} pixels, not {size} by {size}")
    return rgba


def find_browser():
    for candidate in BROWSERS:
        found = shutil.which(candidate) or (candidate if os.path.isfile(candidate) else None)
        if found:
            return found
    sys.exit("no Edge, Chrome or Chromium found; pass the browser's path")


def decode_png(data):
    """The width, height and RGBA pixels of an 8-bit RGBA or RGB PNG without interlacing."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        sys.exit("the screenshot isn't a PNG")
    position = 8
    compressed = b""
    while position < len(data):
        (length,) = struct.unpack(">I", data[position : position + 4])
        kind = data[position + 4 : position + 8]
        body = data[position + 8 : position + 8 + length]
        position += 12 + length
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            compressed += body
        elif kind == b"IEND":
            break
    channels = {6: 4, 2: 3}.get(colour)
    if depth != 8 or channels is None or interlace != 0:
        sys.exit(f"can't decode a PNG of depth {depth}, colour type {colour}")
    rows = unfilter(zlib.decompress(compressed), width, height, channels)
    if channels == 3:
        rows = b"".join(rows[i : i + 3] + b"\xff" for i in range(0, len(rows), 3))
    return width, height, rows


def unfilter(raw, width, height, channels):
    """Undoes the filter PNG applies to each row (PNG specification §9)."""
    stride = width * channels
    out = bytearray()
    previous = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind = raw[start]
        row = bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            left = row[x - channels] if x >= channels else 0
            up = previous[x]
            upper_left = previous[x - channels] if x >= channels else 0
            if kind == 1:
                row[x] = (row[x] + left) & 0xFF
            elif kind == 2:
                row[x] = (row[x] + up) & 0xFF
            elif kind == 3:
                row[x] = (row[x] + (left + up) // 2) & 0xFF
            elif kind == 4:
                row[x] = (row[x] + nearest(left, up, upper_left)) & 0xFF
        out += row
        previous = row
    return bytes(out)


def nearest(a, b, c):
    """Whichever of a, b and c is nearest a + b - c: the predictor of PNG filter type 4."""
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


if __name__ == "__main__":
    main()
