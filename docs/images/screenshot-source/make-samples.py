"""Write the sample files the README and site screenshots open.

Usage: python make-samples.py OUTPUT_DIRECTORY [--rows N]

Writes two files into OUTPUT_DIRECTORY:

- demo_events_20M.csv: a made-up service event log with a header row and
  N data rows (default 20,000,000, so 20,000,001 rows in all). Every value
  is computed from the row number, so the file is the same on every run.
- weather-stations-semicolon.csv: store/samples/weather-stations.csv
  rewritten with semicolons between fields and decimal commas, the way a
  European Excel export looks. LeanRows detects the semicolon.

Neither file holds real people, places or measurements.
"""

import argparse
import os
import sys

SERVICES = [b"auth", b"billing", b"ingest", b"search", b"notify", b"gateway", b"worker", b"cache"]
LEVELS = [b"INFO", b"INFO", b"INFO", b"WARN", b"ERROR", b"DEBUG", b"INFO", b"INFO"]
REGIONS = [b"us-east-1", b"us-east-2", b"us-west-2", b"eu-west-1", b"ap-south-1"]
STATUSES = [b"200", b"200", b"200", b"200", b"301", b"404", b"500"]
MESSAGES = [
    b"request completed",
    b"cache miss",
    b"retry scheduled",
    b"connection reused",
    b"token refreshed",
    b"batch flushed",
    b"threshold reached",
    b"payload accepted",
]
START_SECONDS = 1767225600  # 2026-01-01T00:00:00Z


def mix(value):
    """A small integer hash, so columns vary without the random module."""
    value = (value * 2654435761) & 0xFFFFFFFF
    value ^= value >> 15
    value = (value * 2246822519) & 0xFFFFFFFF
    value ^= value >> 13
    return value


def write_events(path, rows):
    header = b"event_id,timestamp,service,level,region,latency_ms,status,user_id,message\r\n"
    with open(path, "wb", buffering=1 << 20) as out:
        out.write(header)
        batch = []
        for row in range(1, rows + 1):
            h = mix(row)
            batch.append(
                b"%d,%d,%s,%s,%s,%d,%s,u%06d,%s\r\n"
                % (
                    row,
                    START_SECONDS + row * 2 + (h & 1),
                    SERVICES[row % 8],
                    LEVELS[(h >> 3) % 8],
                    REGIONS[(h >> 6) % 5],
                    100 + (h >> 9) % 4900,
                    STATUSES[(h >> 21) % 7],
                    (h >> 4) % 1000000,
                    MESSAGES[(h >> 24) % 8],
                )
            )
            if len(batch) == 200000:
                out.write(b"".join(batch))
                batch = []
        out.write(b"".join(batch))


def write_semicolon_weather(source, path):
    with open(source, "r", encoding="utf-8", newline="") as handle:
        lines = handle.read().splitlines()
    with open(path, "w", encoding="utf-8", newline="\r\n") as out:
        for index, line in enumerate(lines):
            fields = line.split(",")
            if index > 0:
                fields = [field.replace(".", ",") if is_decimal(field) else field for field in fields]
            out.write(";".join(fields) + "\n")


def is_decimal(field):
    text = field[1:] if field.startswith("-") else field
    whole, dot, fraction = text.partition(".")
    return bool(dot) and whole.isdigit() and fraction.isdigit()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output")
    parser.add_argument("--rows", type=int, default=20_000_000)
    arguments = parser.parse_args()
    os.makedirs(arguments.output, exist_ok=True)
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
    write_semicolon_weather(
        os.path.join(root, "store", "samples", "weather-stations.csv"),
        os.path.join(arguments.output, "weather-stations-semicolon.csv"),
    )
    write_events(os.path.join(arguments.output, "demo_events_20M.csv"), arguments.rows)
    for name in sorted(os.listdir(arguments.output)):
        print(f"{name}: {os.path.getsize(os.path.join(arguments.output, name))} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
