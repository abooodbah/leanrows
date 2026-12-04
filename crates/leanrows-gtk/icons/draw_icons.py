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

import math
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


def ring(cx, cy, r, width=STROKE):
    """A stroked circle."""
    return ("ring", cx, cy, r, width)


def dot(cx, cy, r):
    """A filled disc."""
    return ("dot", cx, cy, r)


def arc(cx, cy, r, start, end, width=STROKE):
    """A stroked arc with round caps; angles in degrees, clockwise from
    3 o'clock, as on the screen."""
    ends = []
    for angle in (start, end):
        a = math.radians(angle)
        ends.append(dot(cx + r * math.cos(a), cy + r * math.sin(a), width / 2))
    return [("arc", cx, cy, r, start, end, width)] + ends


def path(points, width=STROKE, closed=False):
    """Stroked segments through the points; round caps make round joins."""
    if closed:
        points = list(points) + [points[0]]
    return [line(*a, *b, width) for a, b in zip(points, points[1:])]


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


# The chrome's icons follow the toolbar icons of LeanMark, LeanDoc and
# LeanSlides: 1.6-unit round-capped strokes on the 16-unit grid. The tab
# close cross is their dismiss cross (M4 4l8 8M12 4l-8 8); the tab strip's
# scroll arrows are their chevron (M10 4L6 8l4 4) and its mirror.

CHROME_STROKE = 1.6


def tab_close():
    return [
        line(4.0, 4.0, 12.0, 12.0, CHROME_STROKE),
        line(12.0, 4.0, 4.0, 12.0, CHROME_STROKE),
    ]


def pan_start():
    return [
        line(10.0, 4.0, 6.0, 8.0, CHROME_STROKE),
        line(6.0, 8.0, 10.0, 12.0, CHROME_STROKE),
    ]


def pan_end():
    return [
        line(6.0, 4.0, 10.0, 8.0, CHROME_STROKE),
        line(10.0, 8.0, 6.0, 12.0, CHROME_STROKE),
    ]


# GTK's own Open dialog, which shows when no desktop portal answers, names
# these icons in its sidebar, path bar, search bar and file list. They are
# drawn in the same 1.6-unit strokes. The plus is the siblings' (M3 8h10
# M8 3v10); the down arrow is their up chevron (M4 10l4-4 4 4) turned over;
# the question and the clock use their ringed info sign's circle.
S = CHROME_STROKE


def pan_down():
    return path([(4.0, 6.0), (8.0, 10.0), (12.0, 6.0)], S)


def list_add():
    return [line(3.0, 8.0, 13.0, 8.0, S), line(8.0, 3.0, 8.0, 13.0, S)]


def object_select():
    return path([(3.5, 8.5), (6.5, 11.5), (12.5, 4.5)], S)


def settings():
    # LeanMark's settings icon, as the Windows toolbar paints it: three
    # sliders, each a line broken by a ring.
    return [
        line(2.0, 4.0, 8.0, 4.0, CHROME_STROKE),
        line(11.0, 4.0, 14.0, 4.0, CHROME_STROKE),
        line(2.0, 8.0, 4.0, 8.0, CHROME_STROKE),
        line(7.0, 8.0, 14.0, 8.0, CHROME_STROKE),
        line(2.0, 12.0, 9.0, 12.0, CHROME_STROKE),
        line(12.0, 12.0, 14.0, 12.0, CHROME_STROKE),
        ring(9.5, 4.0, 1.5, CHROME_STROKE),
        ring(5.5, 8.0, 1.5, CHROME_STROKE),
        ring(10.5, 12.0, 1.5, CHROME_STROKE),
    ]


def view_more():
    return [dot(3.5, 8.0, 1.3), dot(8.0, 8.0, 1.3), dot(12.5, 8.0, 1.3)]


def find():
    return [ring(6.8, 6.8, 4.2, S), line(9.9, 9.9, 13.2, 13.2, S)]


def edit_clear():
    return [line(5.0, 5.0, 11.0, 11.0, S), line(11.0, 5.0, 5.0, 11.0, S)]


def question():
    return (
        [ring(8.0, 8.0, 6.2, S)]
        + arc(8.0, 6.4, 1.9, 180.0, 45.0, S)
        + [line(9.34, 7.74, 8.0, 8.9, S), line(8.0, 8.9, 8.0, 9.4, S), dot(8.0, 11.6, 0.95)]
    )


def recent():
    return [ring(8.0, 8.0, 6.2, S)] + path([(8.0, 4.6), (8.0, 8.0), (10.6, 9.5)], S)


def home():
    return (
        path([(2.2, 8.2), (8.0, 2.6), (13.8, 8.2)], S)
        + path([(4.0, 6.8), (4.0, 13.4), (12.0, 13.4), (12.0, 6.8)], S)
        + path([(6.8, 13.4), (6.8, 10.0), (9.2, 10.0), (9.2, 13.4)], S)
    )


def desktop():
    return (
        path([(2.0, 3.0), (14.0, 3.0), (14.0, 10.8), (2.0, 10.8)], S, closed=True)
        + [line(8.0, 10.8, 8.0, 13.4, S), line(5.0, 13.4, 11.0, 13.4, S)]
    )


def harddisk():
    return path([(2.0, 4.6), (14.0, 4.6), (14.0, 11.4), (2.0, 11.4)], S, closed=True) + [
        line(4.6, 8.0, 8.0, 8.0, S),
        dot(11.4, 8.0, 1.0),
    ]


def eject():
    return path([(3.4, 9.2), (8.0, 3.8), (12.6, 9.2)], S, closed=True) + [
        line(3.4, 12.4, 12.6, 12.4, S)
    ]


def server():
    return (
        path([(2.4, 2.4), (13.6, 2.4), (13.6, 6.8), (2.4, 6.8)], S, closed=True)
        + path([(2.4, 9.2), (13.6, 9.2), (13.6, 13.6), (2.4, 13.6)], S, closed=True)
        + [dot(5.0, 4.6, 0.9), dot(5.0, 11.4, 0.9)]
    )


def view_grid():
    shapes = []
    for x0, y0 in ((2.4, 2.4), (9.0, 2.4), (2.4, 9.0), (9.0, 9.0)):
        shapes += path(
            [(x0, y0), (x0 + 4.6, y0), (x0 + 4.6, y0 + 4.6), (x0, y0 + 4.6)], S, closed=True
        )
    return shapes


FOLDER = [(2.0, 3.6), (6.2, 3.6), (7.8, 5.4), (14.0, 5.4), (14.0, 12.8), (2.0, 12.8)]


def folder():
    return path(FOLDER, S, closed=True)


def folder_new():
    return folder() + [line(6.0, 9.1, 10.0, 9.1, S), line(8.0, 7.1, 8.0, 11.1, S)]


def bookmark_new():
    return path([(4.0, 2.4), (12.0, 2.4), (12.0, 13.6), (8.0, 10.6), (4.0, 13.6)], S, closed=True)


def text_file():
    return path([(3.4, 1.8), (9.4, 1.8), (12.6, 5.0), (12.6, 14.2), (3.4, 14.2)], S, closed=True) + path(
        [(9.4, 1.8), (9.4, 5.0), (12.6, 5.0)], S
    )


ICONS = {
    "window-close-symbolic": window_close,
    "window-minimize-symbolic": window_minimize,
    "window-maximize-symbolic": window_maximize,
    "window-restore-symbolic": window_restore,
    "leanrows-tab-close-symbolic": tab_close,
    "pan-start-symbolic": pan_start,
    "pan-end-symbolic": pan_end,
    "view-more-symbolic": view_more,
    "leanrows-settings-symbolic": settings,
    "pan-down-symbolic": pan_down,
    "list-add-symbolic": list_add,
    "object-select-symbolic": object_select,
    "edit-find-symbolic": find,
    "system-search-symbolic": find,
    "edit-clear-symbolic": edit_clear,
    "dialog-question-symbolic": question,
    "document-open-recent-symbolic": recent,
    "user-home-symbolic": home,
    "user-desktop-symbolic": desktop,
    "drive-harddisk-symbolic": harddisk,
    "media-eject-symbolic": eject,
    "network-server-symbolic": server,
    "view-grid-symbolic": view_grid,
    "folder-symbolic": folder,
    "folder-new-symbolic": folder_new,
    "bookmark-new-symbolic": bookmark_new,
    "text-x-generic-symbolic": text_file,
}


def inside(shape, x, y):
    if shape[0] == "rect":
        _, x0, y0, x1, y1 = shape
        return x0 <= x < x1 and y0 <= y < y1
    if shape[0] == "dot":
        _, cx, cy, r = shape
        return (x - cx) ** 2 + (y - cy) ** 2 <= r * r
    if shape[0] == "ring":
        _, cx, cy, r, width = shape
        return abs(math.hypot(x - cx, y - cy) - r) <= width / 2
    if shape[0] == "arc":
        _, cx, cy, r, start, end, width = shape
        if abs(math.hypot(x - cx, y - cy) - r) > width / 2:
            return False
        angle = math.degrees(math.atan2(y - cy, x - cx)) % 360
        return (angle - start) % 360 <= (end - start) % 360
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
