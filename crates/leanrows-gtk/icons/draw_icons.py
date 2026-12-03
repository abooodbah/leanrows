"""Draws the bundled symbolic icons as PNG files.

Run from this directory with any Python 3 (standard library only):

    python3 draw_icons.py          write the files
    python3 draw_icons.py --check  fail if a committed file's pixels differ

Every icon is drawn from its shapes at each pixel size, so the larger
files are as sharp as the 1x file. The files are GTK symbolic PNGs: black
pixels whose alpha is the shape, which GTK recolors with the theme's text
color. They are written to hicolor/<size>x<size>/actions/<name>.symbolic.png,
the layout GtkIconTheme reads from a resource path.

To add an icon (the toolbar icons of later stories), add a function that
returns its shapes on the 16-unit grid and list it in ICONS, then run this
script and commit the PNG files; build.rs bundles every PNG it finds. The
shapes are stroked lines and filled or outlined rectangles.
"""

import os
import struct
import sys
import zlib

# The 16 px symbolic size at scales 1 to 4. GTK asks for 16 * scale pixels
# and reads the directory of that size.
SIZES = (16, 32, 48, 64)

# Samples per pixel along each axis for the edge coverage.
SUPERSAMPLE = 8

STROKE = 1.5


def line(x0, y0, x1, y1, width=STROKE):
    """A stroked segment with round caps, in 16-unit coordinates."""
    return ("line", x0, y0, x1, y1, width)


def rect(x0, y0, x1, y1):
    """A filled rectangle."""
    return ("rect", x0, y0, x1, y1)


def outline(x0, y0, x1, y1, width=STROKE):
    """A rectangle outline whose stroke lies inside the given edges."""
    return [
        rect(x0, y0, x1, y0 + width),
        rect(x0, y1 - width, x1, y1),
        rect(x0, y0, x0 + width, y1),
        rect(x1 - width, y0, x1, y1),
    ]


# The four title-bar shapes follow the GNOME window buttons: a cross, a
# bar at the bottom, a large square and a smaller square, in 2-unit
# strokes (the cross 1.5) inside the 4..12 box.


def window_close():
    return [line(4.5, 4.5, 11.5, 11.5), line(11.5, 4.5, 4.5, 11.5)]


def window_minimize():
    return [rect(4.0, 10.0, 12.0, 12.0)]


def window_maximize():
    return outline(4.0, 4.0, 12.0, 12.0, width=2.0)


def window_restore():
    return outline(5.0, 5.0, 11.0, 11.0, width=2.0)


ICONS = {
    "window-close-symbolic": window_close,
    "window-minimize-symbolic": window_minimize,
    "window-maximize-symbolic": window_maximize,
    "window-restore-symbolic": window_restore,
}


def inside(shape, x, y):
    if shape[0] == "rect":
        _, x0, y0, x1, y1 = shape
        return x0 <= x < x1 and y0 <= y < y1
    _, x0, y0, x1, y1, width = shape
    dx, dy = x1 - x0, y1 - y0
    t = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)
    t = max(0.0, min(1.0, t))
    px, py = x0 + t * dx - x, y0 + t * dy - y
    return px * px + py * py <= (width / 2) ** 2


def render(shapes, size):
    """Alpha values, row by row, for the shapes drawn at size x size px."""
    unit = 16.0 / size
    step = 1.0 / SUPERSAMPLE
    rows = []
    for py in range(size):
        row = []
        for px in range(size):
            hits = 0
            for sy in range(SUPERSAMPLE):
                y = (py + (sy + 0.5) * step) * unit
                for sx in range(SUPERSAMPLE):
                    x = (px + (sx + 0.5) * step) * unit
                    if any(inside(shape, x, y) for shape in shapes):
                        hits += 1
            row.append(round(255 * hits / (SUPERSAMPLE * SUPERSAMPLE)))
        rows.append(row)
    return rows


def png(alpha_rows):
    """An 8-bit RGBA PNG: black, with the given alpha."""
    height = len(alpha_rows)
    width = len(alpha_rows[0])
    raw = b"".join(
        b"\x00" + b"".join(bytes((0, 0, 0, a)) for a in row) for row in alpha_rows
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def pixels(data):
    """The raw scanlines of a PNG written by png(), or None."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    at = 8
    idat = b""
    while at + 8 <= len(data):
        length = struct.unpack(">I", data[at : at + 4])[0]
        kind = data[at + 4 : at + 8]
        if kind == b"IDAT":
            idat += data[at + 8 : at + 8 + length]
        at += 12 + length
    try:
        return zlib.decompress(idat)
    except zlib.error:
        return None


def main(argv):
    check = argv[1:] == ["--check"]
    root = os.path.dirname(os.path.abspath(__file__))
    differ = []
    for name, shapes in ICONS.items():
        for size in SIZES:
            directory = os.path.join(root, "hicolor", f"{size}x{size}", "actions")
            path = os.path.join(directory, f"{name}.symbolic.png")
            drawn = png(render(shapes(), size))
            relative = os.path.relpath(path, root)
            if check:
                try:
                    with open(path, "rb") as committed:
                        same = pixels(committed.read()) == pixels(drawn)
                except OSError:
                    same = False
                if not same:
                    differ.append(relative)
                continue
            os.makedirs(directory, exist_ok=True)
            with open(path, "wb") as out:
                out.write(drawn)
            print(relative)
    for relative in differ:
        print(f"{relative} differs from its drawing; run draw_icons.py", file=sys.stderr)
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
