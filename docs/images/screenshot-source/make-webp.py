"""Convert the README capture to the WebP the site shows.

Usage: python make-webp.py

Reads docs/images/leanrows-20m-rows.png and writes
site/assets/leanrows-20m-rows.webp at the same size, lossless, so the site
shows exactly the pixels of the capture. Needs Pillow with WebP support.
"""

import os
import sys

from PIL import Image

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))


def main():
    source = os.path.join(ROOT, "docs", "images", "leanrows-20m-rows.png")
    target = os.path.join(ROOT, "site", "assets", "leanrows-20m-rows.webp")
    with Image.open(source) as image:
        image.convert("RGB").save(target, "WEBP", lossless=True, method=6)
        print(f"{target}: {image.width}x{image.height}, {os.path.getsize(target)} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
