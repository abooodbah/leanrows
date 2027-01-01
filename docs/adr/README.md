# Architecture decision records

These records define the constraints adopted by the LeanRows implementation:
0001 to 0003 since 0.1, and 0004 since 0.3.0.

- [0001 - Read-only external-memory pipeline](0001-read-only-external-memory-pipeline.md)
- [0002 - Managed-memory accounting](0002-managed-memory-accounting.md)
- [0003 - Malformed-input policy](0003-malformed-input-policy.md)
- [0004 - Read-only XLSX workbooks](0004-read-only-xlsx-workbooks.md)
- [0005 - Opt-in update check](0005-opt-in-update-check.md)
- [0006 - CSV separator detection and the byte order mark](0006-csv-separator-detection.md)
- [0007 - Source snapshots and network mounts on Unix](0007-unix-source-snapshot-and-mounts.md)
- [0008 - Remembered places](0008-remembered-places.md)
- [0009 - Following a growing file](0009-following-a-growing-file.md)

`Accepted` means that the decision governs the current implementation. It does
not turn an unrun benchmark or extended assurance campaign into passing
evidence. Runtime qualification remains in
[Acceptance and assurance](../ACCEPTANCE.md).

New decisions should use the same context, decision, consequences, and
validation structure. An accepted decision is superseded by a new record rather
than silently rewritten when the architectural constraint changes.
