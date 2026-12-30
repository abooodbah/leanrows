# Screenshot source

These scripts make the application captures in the README and on the site:

| Image | Shown in | Content |
| --- | --- | --- |
| `docs/images/leanrows-20m-rows.png` (1400x792) | README | Dark theme, `demo_events_20M.csv`, fully indexed |
| `site/assets/leanrows-20m-rows.webp` (1400x792) | Site, measured section | The same capture, as lossless WebP |
| `site/assets/leanrows-app.png` (1180x720) | Site, interface section | Light theme, two tabs of weather data |

The social preview, `site/assets/social-preview.png`, is made from the README
capture; see `../social-preview-source/README.md`.

## Content

All data in the captures is generated or is a sample already in this
repository:

- `make-samples.py` writes `demo_events_20M.csv`, a made-up service event
  log of 20,000,001 rows (a header and 20,000,000 records) computed from the
  row number, and `weather-stations-semicolon.csv`, which is
  `store/samples/weather-stations.csv` with semicolons and decimal commas.
- `store/samples/weather-stations.csv` is the generated sample the Store
  screenshots use.

## Capture

The app is a Windows program, so the captures are taken on Windows by the
**Screenshots** workflow (`.github/workflows/screenshots.yml`). It runs on
`windows-latest` when started by hand, or when a branch other than `main`
changes these scripts. It builds `leanrows-app` from `main`, and also from the
latest release tag so the two can be compared, then:

1. sets the screen to 1920x1080 with `set-resolution.ps1` (the runner
   starts at 1024x768, and Windows will not size a window past the screen),
   and runs `make-samples.py`;
2. opens `demo_events_20M.csv` three times with `capture.ps1` to measure it;
3. captures the 20 million row file in the Dark theme at 1400x792;
4. captures `weather-stations.csv` and `weather-stations-semicolon.csv` as
   two tabs in the Light theme at 1180x720.

`capture.ps1` saves the theme where the settings panel does, starts
`leanrows.exe` with the files, sizes the window, waits until the status bar
reads `Ready | ... | 100%`, and saves the window with `PrintWindow`. Next to
each PNG it writes a JSON file with the status text, the file sizes, the
executable's size and SHA-256, the time to a full index and the process's peak
working set when indexing finished.

The workflow uploads the PNGs and JSON files as the `screenshots-<ref>`
artifact. For the `main` build it also prints both PNGs to the job log as
base64 between `BEGIN-PNG <name> <sha256>` and `END-PNG <name>`, for
environments that cannot download artifacts.

The same workflow captures the settings panel and a file opened a second time
on Windows, Linux and macOS, in the Light and the Dark theme, for the chosen
ref and the latest release tag, and prints them to the log. On Windows
`capture.ps1` does it with `-Settings`, `-PanelNotches` (how far to scroll the
panel) and `-LeaveAtRow`; `.github/scripts/` has the Linux and macOS scripts.

## Commit

Copy `leanrows-20m-rows.png` to `docs/images/` and `leanrows-app.png` to
`site/assets/`, then run:

```sh
python docs/images/screenshot-source/make-webp.py
node site/validate.mjs
```

`site/validate.mjs` checks the size, byte count and SHA-256 of
`site/assets/leanrows-app.png`; update them there, and the figures quoted in
the README, the site and `site/README.md`, from the capture's JSON file.
