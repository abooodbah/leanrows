"""Writes a full store of remembered places: 1,000 files, none of them real.

Usage: python3 write_full_places.py FOLDER

The benchmarks run with it, so the numbers include reading the largest store
the app keeps.
"""

import hashlib
import os
import sys

folder = sys.argv[1]
os.makedirs(folder, exist_ok=True)


def word(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


with open(os.path.join(folder, "places.txt"), "w", newline="\n") as out:
    for index in range(1_000):
        out.write(
            f"v1 {word(f'content {index}')} {16384} {word(f'path {index}')} 0 "
            f"{9_000_000 + index} {index % 64} {8_999_000 + index} "
            f"{230_000_000 + index} {word(f'evidence {index}')}\n"
        )
