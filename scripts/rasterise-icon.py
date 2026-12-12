#!/usr/bin/env python3
"""Rasterises the brand mark into the window icon the app loads with `include_bytes!`.

The app adds no image crate (CLAUDE.md), so the icon is rasterised once, here, and committed as
raw pixels: `assets/brand/mark-64.rgba`, 64 by 64 pixels, 8-bit RGBA, row by row from the top
left. 64 pixels covers the title bar and taskbar icons up to 200% scaling, where Windows asks
for 32 and 48. The mark is drawn in the brand teal for light backgrounds (DESIGN-SYSTEM §6) on a
transparent background.

A headless Edge or Chrome draws `assets/brand/mark.svg` and saves a PNG, and the standard
library's zlib decodes it. Run it again after the mark changes, and commit the new file.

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

SIZE = 64
TEAL = "#0B7285"
ROOT = Path(__file__).resolve().parent.parent
MARK = ROOT / "assets" / "brand" / "mark.svg"
OUTPUT = ROOT / "assets" / "brand" / f"mark-{SIZE}.rgba"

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
    svg = MARK.read_text(encoding="utf-8").replace("currentColor", TEAL)
    page = (
        "<!doctype html><html><body style='margin:0;background:transparent'>"
        + svg.replace("<svg ", f"<svg width='{SIZE}' height='{SIZE}' style='display:block' ", 1)
        + "</body></html>"
    )
    with tempfile.TemporaryDirectory() as folder:
        html = Path(folder) / "mark.html"
        png = Path(folder) / "mark.png"
        html.write_text(page, encoding="utf-8")
        subprocess.run(
            [
                browser,
                "--headless",
                "--disable-gpu",
                "--hide-scrollbars",
                "--force-device-scale-factor=1",
                "--default-background-color=00000000",
                f"--window-size={SIZE},{SIZE}",
                f"--user-data-dir={Path(folder) / 'profile'}",
                f"--screenshot={png}",
                html.as_uri(),
            ],
            check=True,
            capture_output=True,
        )
        width, height, rgba = decode_png(png.read_bytes())
    if (width, height) != (SIZE, SIZE):
        sys.exit(f"the browser drew {width} by {height} pixels, not {SIZE} by {SIZE}")
    OUTPUT.write_bytes(rgba)
    print(f"wrote {OUTPUT.relative_to(ROOT)}: {len(rgba)} bytes")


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
