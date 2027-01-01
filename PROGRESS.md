# Progress

Work for LeanRows desktop 0.5.0, its 0.5.1 patch, 0.6.0, its 0.6.1 patch, 0.7.0, 0.8.0, 0.9.0, 0.10.0, its 0.10.1 patch, 0.11.0, 0.12.0, and 0.13.0. This file is updated with every merge.

## Goal for 0.5.0

- Faster whole-file sorting, without changing its limits: 16 MiB of managed
  memory, temporary files only in `%LOCALAPPDATA%\LeanRows\sort-cache`, and the
  free-space check before a sort starts.
- LeanMark's five themes (System, Light, Dark, Dim, Dusk) with LeanMark 0.6.0's
  colour values. Windows high contrast keeps system colours.
- A theme button with a coloured dot and a tooltip that names the theme.
- A settings button and panel with theme, zoom and every keyboard shortcut,
  sorting included. `Ctrl+/` or `F1` opens it and `Escape` closes it.
- Toolbar and tabs restyled to match LeanMark.

LeanRows stays Rust and Win32, with no web view.

## Efficiency review

Reviewed on 2026-11-05 at main `866667b` (0.4.0): open, scroll, find, theme
switch, sorting, what is allocated and kept, dead code, dependencies and the
executable.

How the numbers were measured:

- "Local" is this Linux machine (4 cores, shared with other jobs), release
  build, Rust 1.97.1. The sort numbers come from the core sort engine driven
  the way `leanrows-spike --sort` drives it, with a phase timer. Local times
  vary by about 10% between runs because the machine is shared.
- The fixture is the one `tools/Measure-LeanRowsSort.ps1` writes: each row is
  `D9((row*97+13)%N),row-D9(row)` with CRLF. 10,000,000 rows is 250,000,000
  bytes. Sorted by the first column in text order.
- Windows numbers come from the repository's CI on `windows-2022`. They are
  added below as the benchmark workflow produces them.

| Place | What it costs | Measured | Proposed fix |
| --- | --- | --- | --- |
| Sort merge (`sort/session.rs`, `merge_disk`) | Merges two runs at a time. 10M rows make 1,221 runs of 8,192 rows, so the merge makes 11 passes, each reading and writing 1.28 GB. | Local, 10M rows: merging 41.7 s of 65.5 s total. | Merge up to 64 runs at a time through a winner tree. 2 passes for any file up to the 33.5M-row limit. |
| Inverse map (`sort/session.rs`, `build_maps`) | Seeks and writes 8 bytes for every row, so 2 system calls per row. This is the file position set again for every row. | Local, 1M rows: 1,000,000 `lseek` and 1,000,000 `write` calls (strace). 10M rows: 5.9 s. | Collect (row, rank) pairs in buckets of 512 Ki rows, then place each bucket in memory and write it in one go. |
| Sort comparisons (`sort/key.rs`, `Comparison::new`) | Builds four 4 KiB read buffers (16 KiB zeroed) for every comparison, even when the 32-byte key prefix decides it, which is nearly always. | Local, 10M rows: sorting runs in memory takes 15.6 s of 65.5 s. A prototype without it took the 1M sort from 4.32 s to 2.37 s. | Decide from the stored prefix and number fields first. Build the read buffers only when the full keys must be read. |
| Sort steps in the app (`worker/sorting.rs`, `advance_sort`) | After every 64 KiB work step the worker checks the source path again, which opens the path several times. A 10M sort has about 300,000 steps. | Windows only. To be measured in CI with the worker benchmark. | If it measures as real: check the path at most every 100 ms while sorting, and always before the sorted view is shown. |
| Sorted rows (`sort/storage.rs`, `SortedOrder::record_at`) | Reads the 32-byte header and the file length for every row shown, so 3 reads per row instead of 1. | Local: 0.71 µs per row, 0.09 ms per 128-row view. | None for now. Too small to matter. |
| Sort extraction (`sort/session.rs`, `extract`) | Reads each record's bytes from the source again (to find the column, then the key) after the scanner read them. | Local, 10M rows: 2.3 s of 65.5 s. | None for now. Small. |
| Run sorting in memory (`sort/session.rs`, `sort_batch`) | Merges one element per state-machine call so a comparison can stop mid-key. | After the comparison fix, local 10M: about 5 s. | For the user to decide: use the standard stable sort for a batch whose keys all fit in the 32-byte prefix. |
| Release build (`Cargo.toml`) | No release profile: no link-time optimisation and 16 code units. | Executable 918,528 bytes (0.4.0 release). | To be measured in CI: link-time optimisation and one code unit. |
| Open | The first 128-row view is read before indexing finishes; the index is a fixed 4,096 checkpoints. | No cost found. | None. |
| Scroll | A view is rebuilt from the nearest checkpoint, at most a few thousand rows away. | No cost found. | None. |
| Find | Starts on Enter or F3, not on every keystroke, with fixed buffers. | No cost found. | None. |
| Theme switch | Builds one set of 4 fonts and 5 brushes and repaints once. | No cost found. | None. |
| Dependencies | Two: `windows` 0.62.2 (Win32 calls) and `miniz_oxide` 0.9.1 (`.xlsx`). Both used. | No unused dependency. | None. |
| Dead code | The Linux build warns only about code behind `cfg(windows)`. Clippy with `-D warnings` passes on Windows. | None found. | None. |

## Plan

Each item is its own branch and pull request, merged when CI is green. Tests
are committed on their own before the change. Every pull request body has a
mutation table and before and after numbers from main and the branch,
measured the same way.

1. This file: review and plan.
2. A benchmark workflow on `windows-2022` that builds main and the branch on
   the same runner and reports executable size, start time, peak working set
   with a large file open, and the 10M-row sort time (core engine and the
   app's worker).
3. Sorting: merge up to 64 runs at a time.
4. Sorting: build the inverse map with sequential writes.
5. Sorting: decide comparisons from the stored prefix before reading keys.
6. Further efficiency changes only if the CI numbers show them: the worker's
   path check while sorting, and the release profile.
7. Dim and Dusk themes with LeanMark's values; the theme button cycles all
   five; the choice is saved as before.
8. Theme button with a coloured dot and a tooltip that names the theme.
9. Zoom for the rows (Ctrl+Plus, Ctrl+Minus, Ctrl+0), LeanMark's zoom steps,
   saved between runs. Only the grid zooms, as in LeanMark only the document
   zooms.
10. Settings button and panel: theme, zoom and the full shortcut list,
    sorting included. `Ctrl+/` or `F1` opens it, `Escape` closes it.
11. Toolbar and tabs restyled to match LeanMark. The pull request lists what
    cannot be identical in Win32.
12. Version 0.5.0: version files, CHANGELOG.md, README.md, CITATION.cff,
    `docs/releases/v0.5.0.md`.
13. Annotated tag `v0.5.0`, the release workflow and the Store package
    workflow for the tag.
14. Post-release: `site/`, `store/listing.md`, `docs/VALIDATION_STATUS.md`.

## Done

| Item | Pull request | Result |
| --- | --- | --- |
| 1. Review and plan | [#27](https://github.com/abooodbah/leanrows/pull/27) | This file. |
| 2. Benchmark workflow | [#28](https://github.com/abooodbah/leanrows/pull/28) | `.github/workflows/benchmark.yml` and `tools/Compare-LeanRowsBuilds.ps1`: main and the branch on one `windows-2022` runner. |
| 3. Merge up to 64 runs at a time | [#29](https://github.com/abooodbah/leanrows/pull/29) | 10M-row sort on Windows CI: core engine 95.6 s to 82.7 s, app worker 112.5 s to 91.4 s. |
| 4. Inverse map with sequential writes | [#31](https://github.com/abooodbah/leanrows/pull/31) | 10M-row sort on Windows CI: core engine 89.4 s to 50.1 s, app worker 107.9 s to 64.7 s. 1M rows: 2,084,481 system calls to 86,321. |
| 8. Theme button with dot and tooltip | [#32](https://github.com/abooodbah/leanrows/pull/32) | LeanMark's dot in a grey ring, the tooltip "Theme: System (Dark) (Ctrl+Shift+T)", Ctrl+Shift+T. |
| 5. Comparisons decided from stored fields | [#34](https://github.com/abooodbah/leanrows/pull/34) | 10M-row sort on Windows CI: core engine 42.8 s to 13.5 s, app worker 53.5 s to 23.6 s. |
| 9. Zoom for the rows | [#35](https://github.com/abooodbah/leanrows/pull/35) | LeanMark's steps from 50% to 300%, Ctrl+Plus, Ctrl+Minus, Ctrl+0 and Ctrl+wheel, saved as ZoomPercent. |
| 6. The sort's source check every 32 steps | [#36](https://github.com/abooodbah/leanrows/pull/36) | 10M-row sort through the app's worker on Windows CI: 65.1 s to 49.0 s; the core engine alone took 49.9 s. |
| 10. Settings panel | [#37](https://github.com/abooodbah/leanrows/pull/37) | LeanMark's settings button and 300 DIP panel: the five themes, the zoom, and 39 shortcuts in 7 groups, sorting included. Ctrl+/ or F1 opens it, Escape closes it. |
| 11. Toolbar and tabs restyle | [#38](https://github.com/abooodbah/leanrows/pull/38) | LeanMark's ghost, secondary and primary buttons with hover, the bordered search field with a focus ring, the "LR" wordmark, the bar's border, and tabs without separators. |
| 12. Version 0.5.0 | [#40](https://github.com/abooodbah/leanrows/pull/40) | Merged as `830c7ca`. |
| 7. Dim and Dusk themes | [#30](https://github.com/abooodbah/leanrows/pull/30) | Five themes with LeanMark 0.6.0's values; start time, memory and size unchanged. |
| 15. Fast zoom steps (0.5.1) | [#43](https://github.com/abooodbah/leanrows/pull/43) | A step sets the column widths with the list's redraw off and paints once. Maintainer's laptop, six-column 2 MB file: 264.5 ms to 25.8 ms per step (median). |
| 16. Thin scroll bars (0.5.1) | [#44](https://github.com/abooodbah/leanrows/pull/44) | Theme-coloured bars without arrows over the rows and the shortcut list, which now wraps to fit its width. High contrast keeps the system bars. |
| 17. Version 0.5.1 | [#45](https://github.com/abooodbah/leanrows/pull/45) | `docs/releases/v0.5.1.md`. |
| 19. Hide columns (0.6.0) | [#49](https://github.com/abooodbah/leanrows/pull/49) | Right-click a header for Hide column and Show all columns, also on the More menu. Requested in #39. |
| 20. Version 0.6.0 | [#50](https://github.com/abooodbah/leanrows/pull/50) | `docs/releases/v0.6.0.md`. |
| 22. Store name (0.6.1) | [#54](https://github.com/abooodbah/leanrows/pull/54) | The MSIX manifest display name is LeanRows CSV Viewer, the name reserved in Partner Center. |
| 23. Version 0.6.1 | [#55](https://github.com/abooodbah/leanrows/pull/55) | `docs/releases/v0.6.1.md`. |
| 25. Simplified Chinese and Japanese (0.7.0) | [#59](https://github.com/abooodbah/leanrows/pull/59) | The interface follows the Windows display language; Settings has a Language choice saved as `Language`. Peak working set with a large file 0.1 MiB higher, start time unchanged. |
| 26. Version 0.7.0 | [#60](https://github.com/abooodbah/leanrows/pull/60) | Merged as `83eb5cf`. `docs/releases/v0.7.0.md`. |
| 27. Tag `v0.7.0` | | Annotated, on `83eb5cf`. The tag run published the release with a provenance attestation, deployed the site, and built the Store MSIX. |
| 28. Store listing (0.7.0) | [#61](https://github.com/abooodbah/leanrows/pull/61) | Features, description and What's new in English, Japanese, Simplified and Traditional Chinese. |
| 29. Publication record (0.7.0) | [#62](https://github.com/abooodbah/leanrows/pull/62) | `docs/VALIDATION_STATUS.md` and the site's QA paragraph. |
| 30. Version line and update check (0.8.0) | [#63](https://github.com/abooodbah/leanrows/pull/63) | Settings show the version. The update check is off by default and absent from the Store edition. |
| 31. Separators (0.8.0) | [#64](https://github.com/abooodbah/leanrows/pull/64) | Semicolon, tab and pipe `.csv` files; More > Separator; the UTF-8 byte order mark. |
| 32. Windows-1252 (0.8.0) | [#65](https://github.com/abooodbah/leanrows/pull/65) | Detection and More > Encoding. |
| 33. Sorting `.xlsx` sheets (0.8.0) | [#66](https://github.com/abooodbah/leanrows/pull/66) | Through a temporary file of row text. Checked by hand on Windows. |
| 34. Version 0.8.0 | [#67](https://github.com/abooodbah/leanrows/pull/67) | Merged as `99d2260`. `docs/releases/v0.8.0.md`. |
| 35. Tag `v0.8.0` | | Annotated, on `99d2260`. The tag run published the release with a provenance attestation, deployed the site, and built the Store MSIX. |
| 36. Store listing and publication record (0.8.0) | this pull request | `store/`, `docs/VALIDATION_STATUS.md` and the site's QA paragraph. |
| 37. Linux and macOS CI for portable crates | [#69](https://github.com/abooodbah/leanrows/pull/69) | `.github/workflows/portable.yml` on `ubuntu-24.04` and `macos-15`: 298 passed, 2 ignored, release build, non-Windows stub smoke check, strict Clippy clean. |
| 38. Linux preview (0.9.0) | #74 to #80, #82, #84, #86 to #91, #99 to #101, #104, #109, #114 to #118 | The GTK 4 window on the shared worker, the `.deb` and the AppImage, and their release wiring. |
| 39. macOS preview (0.9.0) | #93 to #97, #102, #103, #105 to #107, #110, #111, #113 | The AppKit app and its ad-hoc signed universal ZIP, and its release wiring. |
| 40. Sheet keys (0.9.0) | [#112](https://github.com/abooodbah/leanrows/pull/112) | Alt+Page Down and Alt+Page Up on Windows and Linux; Option-Right and Option-Left on macOS (#113). |
| 41. Third-party notices (0.9.0) | [#119](https://github.com/abooodbah/leanrows/pull/119), [#120](https://github.com/abooodbah/leanrows/pull/120) | `THIRD_PARTY_NOTICES.md` in every package; the AppImage runtime's notices and source. |
| 42. Release re-runs | [#121](https://github.com/abooodbah/leanrows/pull/121) | `--clobber` on the Linux and macOS uploads; 30 s for the AppImage unmount. |
| 43. Version 0.9.0 | [#122](https://github.com/abooodbah/leanrows/pull/122) | `docs/releases/v0.9.0.md`. Supersedes #98 (the macOS README and site text). |
| 44. Russian interface (0.10.0) | [#133](https://github.com/abooodbah/leanrows/pull/133) | Russian on Windows, Linux and macOS, picked by the display language and by the Language group. |
| 45. Version 0.10.0 | [#134](https://github.com/abooodbah/leanrows/pull/134) | `docs/releases/v0.10.0.md`. Also carries the `windows` crate update ([#128](https://github.com/abooodbah/leanrows/pull/128)). |
| 46. Faster Find and opening (0.10.1) | [#137](https://github.com/abooodbah/leanrows/pull/137), [#138](https://github.com/abooodbah/leanrows/pull/138), [#139](https://github.com/abooodbah/leanrows/pull/139), [#140](https://github.com/abooodbah/leanrows/pull/140), [#141](https://github.com/abooodbah/leanrows/pull/141), [#142](https://github.com/abooodbah/leanrows/pull/142) | Find, the row scanners, the Excel reader, and smaller release builds. |
| 47. Version 0.10.1 | [#143](https://github.com/abooodbah/leanrows/pull/143) | `docs/releases/v0.10.1.md`. |
| 48. Column widths on Linux (0.11.0) | [#145](https://github.com/abooodbah/leanrows/pull/145) | Drag the line between two headers; each tab keeps its widths. |
| 49. Version 0.11.0 | [#146](https://github.com/abooodbah/leanrows/pull/146) | `docs/releases/v0.11.0.md`. |
| 50. Reopening where you stopped (0.12.0) | [#152](https://github.com/abooodbah/leanrows/pull/152) | Same row, column and sheet on all three systems; faster CSV indexing. |
| 51. Version 0.12.0 | [#153](https://github.com/abooodbah/leanrows/pull/153) | `docs/releases/v0.12.0.md`. |
| 52. Rows added while a file is open (0.13.0) | [#162](https://github.com/abooodbah/leanrows/pull/162) | Text files are followed on all three systems and can be written while open. |
| 53. Version 0.13.0 | this pull request | `docs/releases/v0.13.0.md`, `store/whats-new.json`. |

## In progress

- Nothing.

## Remaining

0.11.0 is published and its post-release changes are made (screenshots workflow on `v0.11.0`, `docs/VALIDATION_STATUS.md`, and the 0.11.0 download sizes on the site and README). A person still has to check the Linux preview on a real GNOME or KDE desktop and with Orca, the macOS preview on a real Mac, and the Russian text with a native speaker.

## Known gaps

- The tag could not be created here: this session's GitHub gateway refuses
  writes to git refs (`git push` of the tag and the REST tag and ref calls
  both returned 403). From a PC, on main at `830c7ca`: `git tag -a v0.5.0
  830c7ca -m "LeanRows 0.5.0"` and `git push origin v0.5.0`. The tag starts
  the release workflow (`windows.yml`, which publishes the GitHub release
  with `docs/releases/v0.5.0.md`) and the Store package workflow
  (`store-msix.yml`). The post-release update follows the published facts.
- This machine has no Windows. The app, its tests and every Windows number
  come from CI. Nothing is run by hand on a Windows desktop. The Windows code
  is type-checked and linted here with the `x86_64-pc-windows-msvc` standard
  library (`cargo clippy --target x86_64-pc-windows-msvc`), which needs no
  linker.
- Local Linux sort times are noisy: the machine is shared, and the same 10M
  sort of main took 60.7 s, 63.7 s and 99.4 s in three runs.
- Merging 64 runs at a time holds up to 4 MiB of read pages during a sort.
  The sort's managed peak went from 2.62 MiB to 6.64 MiB, still within its
  16 MiB limit, and the probe's working set during the sort from 5.5 MiB to
  9.4 MiB. Opening a file is unchanged.
- Mutation checks for Win32 code run through the Windows workflow on the
  branches `mutation/theme-1` to `mutation/theme-5`. This session cannot
  delete branches, so those five stay on GitHub for the user to delete.
- PR bodies: the GitHub gateway in this session adds a "Generated by" footer
  to every PR it creates or edits. The bodies of #27 and #28 were emptied on
  an earlier instruction, which removed that footer; #28's body was then
  written again and has the footer. Footers are left as the gateway sets
  them from #29 on. Squash commit messages carry the full text without it.

## Measured numbers

All Windows numbers are from `windows-2022` CI runners. Each benchmark run
builds main and the branch and measures both on the same runner, so compare
numbers within one run, not across runs.

Unreleased, remembered places and the faster scanner, medians, builds taking
turns. Every build had a store of 1,000 places. "Same code" is the branch
against itself, to show the noise.

| What | main | branch | Same code | Where |
| --- | --- | --- | --- | --- |
| 10M-row CSV indexed, Linux | 331.43 ms | 170.29 ms | 185.60, 186.11 ms | [run 52724627396](https://github.com/abooodbah/leanrows/actions/runs/52724627396), noise [run 52720956277](https://github.com/abooodbah/leanrows/actions/runs/52720956277) |
| 1M rows x 64 columns indexed, Linux | 873.14 ms | 213.91 ms | 231.38, 229.35 ms | same runs |
| First rows ready in the worker, 10M rows, Linux | 0.55 ms | 0.75 ms | 0.88, 0.89 ms | same runs; the 0.2 ms are the look into the store |
| First rows on screen, 10M rows, GTK | 42.20 ms | 41.15 ms | 42.50, 41.38 ms | same runs |
| First rows on screen, 64 columns, GTK | 61.13 ms | 60.99 ms | 59.65, 61.40 ms | same runs; 64.38 and 68.58 ms in [run 52721820506](https://github.com/abooodbah/leanrows/actions/runs/52721820506) |
| Memory (PSS), 10M rows, GTK | 20.90 MiB | 20.85 MiB | 21.00, 20.98 MiB | same runs |
| 10M-row CSV indexed, Windows | 576.39 ms | 380.75 ms | 414.46, 415.65 ms | [run 52723486404](https://github.com/abooodbah/leanrows/actions/runs/52723486404), noise [run 52720959503](https://github.com/abooodbah/leanrows/actions/runs/52720959503) |
| Start to input idle, 10M rows, Windows | 108 ms | 82 ms | see below | same run |
| Peak working set, 10M rows, Windows | 16.4 MiB | 16.5 MiB | 16.5, 16.5 MiB | same runs |
| Executable size, Windows | 1,322,496 bytes | 1,395,200 bytes | | same run |

The first version of the faster scanner made start to input idle on Windows
worse, 141 to 654 ms ([run 52718460438](https://github.com/abooodbah/leanrows/actions/runs/52718460438)):
it reported progress faster than the window drew it. Reports now keep 33 ms
between them. The noise run was made before that change, so its idle times
(531 and 523 ms) are not comparable.

| What | main | branch | Where |
| --- | --- | --- | --- |
| Executable size, #29 | 918,528 bytes | 917,504 bytes | [run 41983511717](https://github.com/abooodbah/leanrows/actions/runs/41983511717) |
| Start to input idle, 250 MB CSV, #29 | 67 ms | 66 ms | same run |
| Peak working set, 250 MB CSV open, #29 | 16.2 MiB | 16.2 MiB | same run |
| 10M-row sort, core engine, #29 | 95.6 s | 82.7 s | same run |
| 10M-row sort, app worker, #29 | 112.5 s | 91.4 s | same run |
| 10M-row sort, core engine, #31 | 89.4 s | 50.1 s | [run 41986835023](https://github.com/abooodbah/leanrows/actions/runs/41986835023) |
| 10M-row sort, app worker, #31 | 107.9 s | 64.7 s | same run |
| Sort managed memory peak, #31 | 6.64 MiB | 6.58 MiB | same run |
| Executable size, #31 | 917,504 bytes | 928,768 bytes | same run |
| System calls, 1M-row sort, #31 | 2,084,481 (1,006,231 `write`, 1,000,000 `lseek`) | 86,321 (6,231 `write`, 1,100 `pwrite64`, no `lseek`) | Local, `strace -c` |
| 10M-row sort, core engine, #34 | 42.8 s | 13.5 s | [run 41989731116](https://github.com/abooodbah/leanrows/actions/runs/41989731116) |
| 10M-row sort, app worker, #34 | 53.5 s | 23.6 s | same run |
| Sort managed memory peak, #34 | 6.58 MiB | 6.58 MiB | same run |
| Executable size, #34 | 929,280 bytes | 929,280 bytes | same run |
| 10M-row sort, app worker, #36 | 65.1 s | 49.0 s | [run 41990867569](https://github.com/abooodbah/leanrows/actions/runs/41990867569) |
| 10M-row sort, core engine, #36 | 49.9 s | 50.0 s | same run |
| Executable size, #35 | 941,568 bytes | 949,248 bytes | [run 41990328339](https://github.com/abooodbah/leanrows/actions/runs/41990328339) |
| Start to input idle, 250 MB CSV, #35 | 93 ms | 90 ms | same run |
| Peak working set, 250 MB CSV open, #35 | 16.3 MiB | 16.3 MiB | same run |
| Executable size, #37 | 948,224 bytes | 980,992 bytes | [run 41994079365](https://github.com/abooodbah/leanrows/actions/runs/41994079365) |
| Start to input idle, no file, #37 | 43 ms | 44 ms | same run |
| Start to input idle, 250 MB CSV, #37 | 64 ms | 66 ms | same run |
| Peak working set, 250 MB CSV open, #37 | 16.2 MiB | 16.3 MiB | same run |
| Executable size, #32 | 916,480 bytes | 929,280 bytes | [run 41987029313](https://github.com/abooodbah/leanrows/actions/runs/41987029313) |
| Start to input idle, no file, #32 | 59 ms | 60 ms | same run |
| Start to input idle, 250 MB CSV, #32 | 90 ms | 94 ms | same run |
| Peak working set, 250 MB CSV open, #32 | 16.2 MiB | 16.3 MiB | same run |
| Executable size, #30 | 917,504 bytes | 916,480 bytes | [run 41985452878](https://github.com/abooodbah/leanrows/actions/runs/41985452878) |
| Start to input idle, no file, #30 | 56 ms | 56 ms | same run |
| Start to input idle, 250 MB CSV, #30 | 86 ms | 88 ms | same run |
| Peak working set, 250 MB CSV open, #30 | 16.2 MiB | 16.2 MiB | same run |

Release against 0.4.0 on one runner ([run 42051703441](https://github.com/abooodbah/leanrows/actions/runs/42051703441)): 10M-row sort 102.1 s to 16.1 s (core engine) and 14.1 s (app worker); start to input idle 59 to 62 ms without a file and 91 to 104 ms with the 250 MB CSV; peak working set 16.2 to 16.3 MiB; executable 918,528 to 986,624 bytes.

Main before any change (0.4.0 code):

| What | Value | Where |
| --- | --- | --- |
| Executable size | 918,528 bytes | 0.4.0 release (`docs/VALIDATION_STATUS.md`) |
| Workspace tests on Windows CI | 223 (app 5, core 34 + 6 + 6 + 15 + 13 + 23, spike 7, win32 114) | [CI run 41524019415](https://github.com/abooodbah/leanrows/actions/runs/41524019415) |
| Workspace tests on Linux | 160 (win32 has 52 here; its Win32 tests do not build on Linux) | Local |
| 10M-row text sort, core engine | 60.7 s (`leanrows-spike --sort`), 65.5 s (phase timer) | Local |
| 1M-row text sort, core engine | 4.3 s to 4.5 s | Local |
