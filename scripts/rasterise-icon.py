#!/usr/bin/env python3
"""Rasterises the brand mark into the app's icons: the window icons and the `.exe` icon.

The app adds no image crate (CLAUDE.md), so the icons are rasterised once, here, and committed:

- `assets/brand/icon-16.rgba`, `icon-24.rgba`, `icon-32.rgba` and `icon-64.rgba`, the window
  icon in four sizes, which the app loads with `include_bytes!`. The 16 is drawn from
  `mark-16.svg`, the 24 and 32 from `mark-24.svg` and the 64 from `mark.svg`. On Windows the
  engine gives the title bar the smallest that fills 16 pixels times the display's scale, and the
  taskbar the smallest that fills 32 times it, so the 64 covers both up to 200%. The pixels are
  raw 8-bit RGBA, row by row from the top left.
- `assets/brand/achart.ico`, the icon `build.rs` embeds in the Windows `.exe`, with images of
  16, 24, 32, 48, 64 and 256 pixels. Each size is drawn from the mark made for it, as
  DESIGN-SYSTEM §6 asks: 16 from `mark-16.svg`, 24 and 32 from `mark-24.svg`, and the rest
  from `mark.svg`. Each image is a PNG, which an icon file may hold since Windows Vista.

Each is a rounded tile in the brand teal with the mark in white, the one-colour mark
DESIGN-SYSTEM §6 allows, so it reads on light and dark title bars and taskbars alike. The mark's
outline keeps a sixth of the tile clear on each side.

A headless Edge or Chrome draws each tile and saves a PNG, and the standard library's zlib
decodes it. The script encodes the pixels again itself, so the same drawing always gives the
same file. The committed files were drawn with Microsoft Edge 159.0.4402.55 on Windows. Run the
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
# Each mark, and how much of its view box its outline spans: mark.svg draws from 2 to 30 of 32
# units, mark-24.svg from 2 to 22 of 24, and mark-16.svg from 1 to 15 of 16.
MARKS = {
    "mark.svg": 28 / 32,
    "mark-24.svg": 20 / 24,
    "mark-16.svg": 14 / 16,
}
# Each size the icon file holds, in pixels, and the mark it's drawn from.
SIZES = [
    (16, "mark-16.svg"),
    (24, "mark-24.svg"),
    (32, "mark-24.svg"),
    (48, "mark.svg"),
    (64, "mark.svg"),
    (256, "mark.svg"),
]
# The sizes also written as raw window icons.
RAW = [16, 24, 32, 64]
# The clear space on each side of the mark, as a share of the tile.
CLEAR = 1 / 6
# The corners' radius, as a share of the tile.
CORNER = 3 / 16
# The smallest window the browser draws in. Headless Edge never finishes a 16-pixel window, so
# smaller tiles are drawn in its top left corner and cut out.
WINDOW = 64
# How long the browser gets to draw a tile, in seconds, and how often it may try.
TIMEOUT = 15
TRIES = 3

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
    images = {}
    for size, mark in SIZES:
        svg = (BRAND / mark).read_text(encoding="utf-8")
        images[size] = draw(browser, size, svg, MARKS[mark])
    for size in RAW:
        write(BRAND / f"icon-{size}.rgba", images[size])
    write(BRAND / "achart.ico", encode_ico(images))


def write(path, data):
    path.write_bytes(data)
    print(f"wrote {path.relative_to(ROOT)}: {len(data)} bytes")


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
    window = max(size, WINDOW)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        html = Path(folder) / "icon.html"
        png = Path(folder) / "icon.png"
        html.write_text(tile(size, svg, outline), encoding="utf-8")
        command = [
            browser,
            "--headless",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            "--default-background-color=00000000",
            f"--window-size={window},{window}",
            f"--user-data-dir={Path(folder) / 'profile'}",
            f"--screenshot={png}",
            html.as_uri(),
        ]
        screenshot(command, png)
        width, height, rgba = decode_png(png.read_bytes())
    if (width, height) != (window, window):
        sys.exit(f"the browser drew {width} by {height} pixels, not {window} by {window}")
    stride = window * 4
    return b"".join(rgba[y * stride : y * stride + size * 4] for y in range(size))


def screenshot(command, png):
    """Runs the browser until it saves `png`, starting it again if it hangs.

    Headless Edge now and then never exits, so each run gets a time limit.
    """
    for _ in range(TRIES):
        try:
            subprocess.run(
                command,
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=TIMEOUT,
            )
            return
        except subprocess.TimeoutExpired:
            if png.exists():
                return
    sys.exit(f"the browser hung {TRIES} times")


def find_browser():
    for candidate in BROWSERS:
        found = shutil.which(candidate) or (candidate if os.path.isfile(candidate) else None)
        if found:
            return found
    sys.exit("no Edge, Chrome or Chromium found; pass the browser's path")


def encode_ico(images):
    """An icon file holding each of `images`, a map from size to RGBA pixels, as a PNG.

    The layout is a 6-byte header, a 16-byte entry per image and then the images. An entry
    stores 256 as 0, since its width and height have one byte each.
    """
    pngs = [(size, encode_png(size, images[size])) for size in sorted(images)]
    header = struct.pack("<HHH", 0, 1, len(pngs))
    entries = b""
    position = len(header) + 16 * len(pngs)
    for size, png in pngs:
        side = size % 256
        entries += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(png), position)
        position += len(png)
    return header + entries + b"".join(png for _, png in pngs)


def encode_png(size, rgba):
    """An 8-bit RGBA PNG of `size` by `size` pixels, with no filter and no extra chunks."""
    stride = size * 4
    raw = b"".join(b"\x00" + rgba[y * stride : (y + 1) * stride] for y in range(size))
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def chunk(kind, body):
    """A PNG chunk: its length, kind, body and the CRC of the kind and body."""
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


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
