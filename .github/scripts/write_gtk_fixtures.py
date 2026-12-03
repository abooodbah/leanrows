"""Writes the two large CSV fixtures the GTK budget test reads.

Usage: python3 write_gtk_fixtures.py OUT_DIR
"""

import os
import sys

out_dir = sys.argv[1]

# The 10M-row fixture benchmark.yml writes:
# D9((row*97+13)%N),row-D9(row) with CRLF, 250,000,000 bytes.
n = 10_000_000
with open(os.path.join(out_dir, "shuffled-10000000.csv"), "wb", buffering=1 << 20) as out:
    rows = []
    for row in range(n):
        rows.append(b"%09d,row-%09d\r\n" % ((row * 97 + 13) % n, row))
        if len(rows) == 100_000:
            out.write(b"".join(rows))
            rows = []
    out.write(b"".join(rows))

# 1,000,000 rows of 63 fields, r<row>_c<column>, CRLF: 64 columns
# with the row number.
with open(os.path.join(out_dir, "wide_1m_64cols.csv"), "wb", buffering=1 << 20) as out:
    rows = []
    for row in range(1_000_000):
        prefix = b"r%d_c" % row
        rows.append(b",".join(prefix + b"%d" % column for column in range(63)) + b"\r\n")
        if len(rows) == 20_000:
            out.write(b"".join(rows))
            rows = []
    out.write(b"".join(rows))
