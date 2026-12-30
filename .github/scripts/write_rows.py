"""Writes the 60,000 made-up rows the interface captures show.

Usage: python3 write_rows.py OUT.csv
"""

import sys

NAMES = ["Oslo", "Lima", "Kyoto", "Accra", "Perth", "Quito", "Turin"]
with open(sys.argv[1], "w", newline="") as out:
    out.write("reading,station,temperature,humidity,wind\n")
    for row in range(1, 60_001):
        out.write(
            f"{row},{NAMES[row % 7]},{(row * 37 % 400) / 10 - 5:.1f},"
            f"{30 + row * 13 % 65},{row * 7 % 90 / 10:.1f}\n"
        )
