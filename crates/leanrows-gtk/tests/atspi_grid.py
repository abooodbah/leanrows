#!/usr/bin/env python3
"""Reads the LeanRows grid the way a screen reader does, over AT-SPI.

Usage: atspi_grid.py PID ROWS COLUMNS [--keys all|end]

Finds the application with process id PID on the accessibility bus and
reads the grid (role table), its visible rows and their cells. ROWS is the
file's row count and COLUMNS its data column count.

With --keys it listens for the events a screen reader acts on, then presses
keys in the window with xdotool and, after each, waits until the cell the
grid reports as selected is the one the key should reach:
  all  Down, Down, Right, Right, End, Home, Page_Down, Page_Up, Ctrl+End,
       Ctrl+Home, starting from the first cell of row 1;
  end  Ctrl+End only.
After the keys of "all" it makes the window shorter with xdotool and
records how many rows the grid then has, then scrolls down with the mouse
wheel and records the first row it then reads.

Prints the full tree it read to standard error, and one flat JSON line with
the values the test checks to standard output.

Needs python3-gi with the Atspi 2.0 typelib, at-spi2-core and, for --keys,
xdotool on an X display.
"""

import json
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

WAIT_SECONDS = 60
# With --keys all the window is made this size after the keys, so it shows
# fewer rows; the grid has this long to make its row objects again.
RESIZED_WIDTH = 1280
RESIZED_HEIGHT = 300
RESIZE_SETTLE_SECONDS = 5
# Then the mouse wheel scrolls it down by this many clicks.
WHEEL_CLICKS = 3
# What a screen reader listens to: the grid's name, the selected and focused
# cell, and the grid's children being replaced.
EVENT_KINDS = (
    "object:property-change:accessible-name",
    "object:state-changed:selected",
    "object:state-changed:focused",
    "object:children-changed",
)


def pump(seconds):
    """Runs the main context, which delivers AT-SPI events, for a while."""
    context = GLib.MainContext.default()
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        while context.iteration(False):
            pass
        time.sleep(0.02)


def application(pid):
    deadline = time.monotonic() + WAIT_SECONDS
    while time.monotonic() < deadline:
        desktop = Atspi.get_desktop(0)
        for index in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(index)
            if app is not None and app.get_process_id() == pid:
                return app
        time.sleep(0.2)
    return None


def find_role(node, role, depth=0):
    if node is None or depth > 16:
        return None
    if node.get_role() == role:
        return node
    for index in range(node.get_child_count()):
        found = find_role(node.get_child_at_index(index), role, depth + 1)
        if found is not None:
            return found
    return None


def states(node):
    return sorted(state.value_nick for state in node.get_state_set().get_states())


def attributes(node):
    return dict(node.get_attributes() or {})


def describe(node):
    return {
        "role": node.get_role_name(),
        "name": node.get_name(),
        "attributes": attributes(node),
        "interfaces": sorted(node.get_interfaces()),
        "states": states(node),
        "child_count": node.get_child_count(),
    }


def children(node):
    return [node.get_child_at_index(index) for index in range(node.get_child_count())]


def read_grid(app):
    app.clear_cache()
    grid = find_role(app, Atspi.Role.TABLE)
    if grid is None:
        return None, []
    return grid, [row for row in children(grid) if row is not None]


def selected_cell(rows):
    for row in rows:
        for cell in children(row):
            if cell is not None and "selected" in states(cell):
                return row, cell
    return None, None


def key_steps(mode, rows, columns):
    """(key, expected row text or None for "moved down", expected column text)."""
    last_column = f"Column {columns}"
    if mode == "end":
        return [("ctrl+End", str(rows), last_column)]
    return [
        ("Down", "2", "Row"),
        ("Down", "3", "Row"),
        ("Right", "3", "Column 1"),
        ("Right", "3", "Column 2"),
        ("End", "3", last_column),
        ("Home", "3", "Row"),
        ("Page_Down", None, "Row"),
        ("Page_Up", "3", "Row"),
        ("ctrl+End", str(rows), last_column),
        ("ctrl+Home", "1", "Row"),
    ]


def wait_for_cell(app, row_text, column_text):
    """Waits until the selected cell is at row_text (or below row 3 when
    None) and column_text; returns (row, cell) or (None, None)."""
    deadline = time.monotonic() + WAIT_SECONDS
    while time.monotonic() < deadline:
        pump(0.05)
        _, rows = read_grid(app)
        row, cell = selected_cell(rows)
        if row is not None and cell.get_name():
            seen_row = attributes(row).get("rowindextext", "")
            seen_column = attributes(cell).get("colindextext", "")
            row_ok = seen_row == row_text if row_text is not None else (
                seen_row.isdigit() and int(seen_row) > 3
            )
            if row_ok and seen_column == column_text:
                return row, cell
    return None, None


def children_changed(events, kind=""):
    """The children-changed events the grid (role table) sent; kind "add"
    or "remove" keeps only those."""
    prefix = "object:children-changed" + (":" + kind if kind else "")
    return [
        event
        for event in events
        if event["type"].startswith(prefix) and event["role"] == "table"
    ]


def resize(report, app, window, events):
    """Makes the window shorter, so fewer rows show, and records how many
    row objects the grid has once it settles and how many children-changed
    events it sent meanwhile."""
    _, before = read_grid(app)
    seen = len(children_changed(events))
    added = len(children_changed(events, "add"))
    removed = len(children_changed(events, "remove"))
    subprocess.run(
        ["xdotool", "windowsize", "--sync", window, str(RESIZED_WIDTH), str(RESIZED_HEIGHT)],
        check=True,
        timeout=WAIT_SECONDS,
    )
    count = len(before)
    deadline = time.monotonic() + RESIZE_SETTLE_SECONDS
    while time.monotonic() < deadline:
        pump(0.1)
        _, rows = read_grid(app)
        count = len(rows)
        if count != len(before) and len(children_changed(events)) > seen:
            break
    pump(0.3)
    report["rows_after_resize"] = count
    report["children_added_after_resize"] = len(children_changed(events, "add")) - added
    report["children_removed_after_resize"] = len(children_changed(events, "remove")) - removed


def wheel(report, app, window):
    """Scrolls the grid down with the mouse wheel, which moves the view but
    not the active cell, and records the first row object's index text once
    it changes. Then Ctrl+Home brings the active cell back into view."""
    subprocess.run(
        ["xdotool", "mousemove", "--window", window, "300", "150",
         "click", "--repeat", str(WHEEL_CLICKS), "5"],
        check=True,
        timeout=WAIT_SECONDS,
    )
    first = ""
    deadline = time.monotonic() + RESIZE_SETTLE_SECONDS
    while time.monotonic() < deadline:
        pump(0.1)
        _, rows = read_grid(app)
        first = attributes(rows[0]).get("rowindextext", "") if rows else ""
        if first not in ("", "1"):
            break
    report["first_row_after_wheel"] = first
    # Back to the active cell, so the report after the client sees it.
    subprocess.run(
        ["xdotool", "windowfocus", "--sync", window, "key", "--clearmodifiers", "ctrl+Home"],
        check=True,
        timeout=WAIT_SECONDS,
    )
    row, _ = wait_for_cell(app, "1", "Row")
    if row is None:
        report["error"] = "after the wheel ctrl+Home did not show row 1"


def press_keys(report, app, pid, mode, rows, columns):
    window = subprocess.run(
        ["xdotool", "search", "--sync", "--onlyvisible", "--pid", str(pid)],
        capture_output=True,
        text=True,
        timeout=WAIT_SECONDS,
    ).stdout.split()
    if not window:
        report["error"] = "xdotool found no window"
        return

    events = []

    def on_event(event):
        source = event.source
        if source is None:
            return
        events.append(
            {
                "type": event.type,
                "role": source.get_role_name(),
                "name": source.get_name(),
            }
        )

    listener = Atspi.EventListener.new(on_event)
    for kind in EVENT_KINDS:
        listener.register(kind)
    pump(0.5)

    steps = []
    for key, row_text, column_text in key_steps(mode, rows, columns):
        subprocess.run(
            ["xdotool", "windowfocus", "--sync", window[0], "key", "--clearmodifiers", key],
            check=True,
            timeout=WAIT_SECONDS,
        )
        row, cell = wait_for_cell(app, row_text, column_text)
        if row is None:
            report["error"] = f"after {key} no selected cell at row {row_text}, {column_text}"
            break
        row_cells = children(row)
        steps.append(
            {
                "key": key,
                "row": describe(row),
                "cell": describe(cell),
                "first_cell": describe(row_cells[0]) if row_cells else {},
            }
        )
    if mode == "all" and not report.get("error"):
        resize(report, app, window[0], events)
        wheel(report, app, window[0])
    pump(0.5)
    for kind in EVENT_KINDS:
        listener.deregister(kind)
    report["steps"] = steps
    report["events"] = events
    grid, _ = read_grid(app)
    report["grid_after_keys"] = describe(grid) if grid is not None else None


def flat(report):
    """The values the test checks, as one flat JSON object."""
    grid = report.get("grid") or {}
    first_row = report.get("first_row") or {}
    cells = report.get("first_row_cells") or []
    header = cells[0] if cells else {}
    cell = cells[1] if len(cells) > 1 else {}
    after = report.get("grid_after_keys") or {}
    steps = report.get("steps") or []
    end_steps = [step for step in steps if step["key"] == "ctrl+End"]
    end = end_steps[0] if end_steps else {"row": {}, "cell": {}}
    events = report.get("events") or []
    return {
        "schema": "leanrows.atspi-grid",
        "version": 1,
        "error": report.get("error", ""),
        "grid_role": grid.get("role", ""),
        "grid_table_interface": "Table" in grid.get("interfaces", []),
        "grid_rows": report.get("rows", 0),
        "row_roles": ",".join(report.get("row_roles", [])),
        "first_row_name": first_row.get("name", ""),
        "first_row_index_text": first_row.get("attributes", {}).get("rowindextext", ""),
        "first_row_cells": first_row.get("child_count", 0),
        "header_role": header.get("role", ""),
        "header_name": header.get("name", ""),
        "cell_role": cell.get("role", ""),
        "cell_name": cell.get("name", ""),
        "cell_column_text": cell.get("attributes", {}).get("colindextext", ""),
        "key_steps": "|".join(
            "{}={}/{}/{}".format(
                step["key"],
                step["row"].get("attributes", {}).get("rowindextext", ""),
                step["cell"].get("attributes", {}).get("colindextext", ""),
                step["cell"].get("name", ""),
            )
            for step in steps
        ),
        "last_row_name": end["row"].get("name", ""),
        "last_row_index_text": end["row"].get("attributes", {}).get("rowindextext", ""),
        "last_cell_name": end["cell"].get("name", ""),
        "last_cell_role": end["cell"].get("role", ""),
        "last_cell_column_text": end["cell"].get("attributes", {}).get("colindextext", ""),
        "last_cell_states": ",".join(end["cell"].get("states", [])),
        "last_row_first_cell_role": end.get("first_cell", {}).get("role", ""),
        "last_row_first_cell_column_text": end.get("first_cell", {})
        .get("attributes", {})
        .get("colindextext", ""),
        "rows_after_resize": report.get("rows_after_resize", 0),
        "children_added_after_resize": report.get("children_added_after_resize", 0),
        "children_removed_after_resize": report.get("children_removed_after_resize", 0),
        "children_added_events": len(children_changed(events, "add")),
        "children_removed_events": len(children_changed(events, "remove")),
        "first_row_after_wheel": int(report.get("first_row_after_wheel", "") or 0)
        if report.get("first_row_after_wheel", "").isdigit()
        else 0,
        "grid_name_events": "|".join(
            event["name"]
            for event in events
            if event["type"] == "object:property-change:accessible-name"
            and event["role"] == "table"
        ),
        "selected_events": sum(
            1 for event in events if event["type"].startswith("object:state-changed:selected")
        ),
        "grid_name_after_keys": after.get("name", ""),
        "grid_states_after_keys": ",".join(after.get("states", [])),
    }


def emit(report):
    print(json.dumps(report, indent=1), file=sys.stderr)
    print(json.dumps(flat(report), separators=(",", ":")))


def main():
    pid = int(sys.argv[1])
    rows = int(sys.argv[2])
    columns = int(sys.argv[3])
    mode = None
    if "--keys" in sys.argv[4:]:
        mode = sys.argv[sys.argv.index("--keys") + 1]
    report = {"schema": "leanrows.atspi-grid", "version": 1}

    app = application(pid)
    if app is None:
        report["error"] = f"no application with pid {pid} on the accessibility bus"
        emit(report)
        return 1
    report["application"] = app.get_name()

    grid, grid_rows = read_grid(app)
    if grid is None:
        report["error"] = "no table in the application"
        emit(report)
        return 1
    report["grid"] = describe(grid)
    report["rows"] = len(grid_rows)
    report["row_roles"] = sorted({row.get_role_name() for row in grid_rows})
    if grid_rows:
        report["first_row"] = describe(grid_rows[0])
        report["first_row_cells"] = [describe(cell) for cell in children(grid_rows[0])[:3]]

    if mode is not None:
        press_keys(report, app, pid, mode, rows, columns)

    emit(report)
    return 1 if report.get("error") else 0


if __name__ == "__main__":
    sys.exit(main())
