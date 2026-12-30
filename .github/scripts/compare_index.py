"""Times opening and indexing files with two builds of index_measure.

Usage: python3 compare_index.py BASE_NAME BASE_EXE HEAD_EXE ROUNDS FILE...

Each file is read once by each build first, unmeasured, so neither finds it
cold. Then the builds take turns, the order turned round in every round. The
table goes to the log and the run summary: medians, with ranges in brackets.
"""

import json
import os
import statistics
import subprocess
import sys

base_name, base_exe, head_exe, rounds = sys.argv[1:5]
files = sys.argv[5:]
rounds = int(rounds)


def run(exe, path):
    line = subprocess.run(
        [exe, path], check=True, capture_output=True, text=True
    ).stdout
    return json.loads(line)


def cell(values):
    middle, low, high = (
        value / 1000
        for value in (statistics.median(values), min(values), max(values))
    )
    return f"{middle:.2f} ms ({low:.2f} to {high:.2f})"


lines = [
    f"## Opening and indexing through the document worker, {rounds} rounds",
    "",
    f"| File | Measure | {base_name} | branch | Change of the median |",
    "| --- | --- | --- | --- | --- |",
]
for path in files:
    results = {base_exe: [], head_exe: []}
    rows = {run(exe, path)["rows"] for exe in (base_exe, head_exe)}
    for turn in range(rounds):
        order = (base_exe, head_exe) if turn % 2 == 0 else (head_exe, base_exe)
        for exe in order:
            result = run(exe, path)
            rows.add(result["rows"])
            results[exe].append(result)
    if len(rows) != 1:
        sys.exit(f"{path}: the builds count different rows: {sorted(rows)}")
    for key, name in (
        ("first_rows_us", "First rows ready"),
        ("indexed_us", "Whole file indexed"),
    ):
        base, head = (
            [result[key] for result in results[exe]] for exe in (base_exe, head_exe)
        )
        change = statistics.median(head) / statistics.median(base) - 1
        lines.append(
            f"| {os.path.basename(path)} | {name} | {cell(base)} | {cell(head)} "
            f"| {change:+.1%} |"
        )
text = "\n".join(lines) + "\n"
print(text)
if os.environ.get("GITHUB_STEP_SUMMARY"):
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        summary.write(text + "\n")
