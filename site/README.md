# LeanRows project site

This directory is a dependency-free static site intended for GitHub Pages.

## Local preview

Serve `site/` as the web root with any static file server. For example:

```powershell
python -m http.server 8080 --directory site
```

Then open `http://localhost:8080/`.

## Validation

The validator uses only Node.js built-ins:

```powershell
node site/validate.mjs
```

It checks the primary semantic landmarks, the single release CTA, same-page
anchors, local assets, allowed external hosts, visible focus CSS, and the
mobile/tablet media-query contracts. It does not replace browser-based visual
or accessibility testing.

## Release-freeze checklist

- The canonical URL assumes the public project remains
  `abooodbah/leanrows`. Update the canonical and Open Graph URLs if the owner,
  repository name, or Pages domain changes.
- The checksum example must name the tagged workspace version. Update it when
  the workspace version changes.
- The structured-data version and visible release copy must name the same
  tagged workspace version.
- The four numeric values in the limits strip are implementation capacity
  constants, not performance results. Reconcile them with `document_engine.rs`
  if those limits change.
- The measured section near the top quotes the README's 20 million row run
  (20,000,001 rows, 1,511,717,002 bytes, 22.0 to 23.0 MiB peak working set in
  four runs of v0.8.0, about 8 s to a full index, on a `windows-latest` runner
  in Screenshots workflow run 47044005965; captured in
  `docs/images/leanrows-20m-rows.png`, shown as `assets/leanrows-20m-rows.webp`)
  and the 0.2.0 release notes' two runs on the developer's PC (18.15 to 18.18
  MiB), whose hardware is not recorded. Re-measure with
  `.github/workflows/screenshots.yml` and update both if memory behavior
  changes.
- `assets/social-preview.png` (1280x640) is rendered from
  `docs/images/social-preview-source/social-preview.html`; its README gives
  the command.
- Runtime measurements must identify the exact executable and stable QA
  receipt. The current local evidence is tied to executable SHA-256
  `D0D24FCA9730BE6C7A0E1385AAB5CB6F08C8D495A595FC32E4066F583BC88A8D`
  and `artifacts/qa/v0.2.0-final-frozen-pass/qa-receipt.json`. Do not present
  this pre-commit evidence as tagged or publicly verified.
- The download sizes under the download buttons (`download-size`) are the
  latest release's asset sizes from `gh release view <tag> --json assets`, in
  decimal units: whole KB below 1,000,000 bytes, otherwise MB to one decimal
  place. Update them, and the byte counts in `validate.mjs`, with each release.
- `assets/leanrows-macos.png` (1024x768, 171,848 bytes) is the unchanged
  `leanrows-macos-capture` artifact of the macOS job of the v0.9.0 tag run
  (macOS workflow run 47486534916): the whole runner screen, with the binary
  run outside its app bundle. The README's macOS section shows it too.
- `one-row-too-many/` makes its sample in the browser from
  `one-row-too-many/sample.mjs`; `scripts/make-one-row-too-many.mjs` writes
  the same file, and `validate.mjs` regenerates it and checks its line count,
  byte count and SHA-256 against the page.
- Every fact on `for-it/` comes from the README, `installer/README.md`,
  `docs/update-check.md`, `docs/VALIDATION_STATUS.md`, the release notes or
  the code they cite. Update it when any of those change.
- The architecture visual is intentionally labeled as an explanatory diagram.
  The separate application figure is a real 1180x720 capture of LeanRows built
  from `main` in the Light theme on a `windows-latest` runner (Screenshots
  workflow run 47044005965; the v0.8.0 build in the same run produced the same
  bytes), with `store/samples/weather-stations.csv` and a semicolon copy of it
  from `docs/images/screenshot-source/make-samples.py` open as two tabs. The
  image is 52,202 bytes with SHA-256
  `C108551345B5203DB92A843C78423EE17A3A408C786F0A42EEE4E1CCE9857B79`. It
  records `Separator: semicolon (detected) | Ready | 1441 rows | 115427 /
  115427 bytes | 100%`. Never substitute a fabricated screenshot; make new
  captures with `docs/images/screenshot-source/`.
- The v0.6.0 figures in the evidence section (16.4 MiB peak working set with
  a 10,000,000-row CSV open, a sort of it in 12 to 16 s) were measured on
  `windows-2022` GitHub Actions runners in runs 43641129690 and 43641690523 with the v0.6.0
  code (1,062,400 bytes). The 26/26 local QA receipt is
  `artifacts/qa/v0.6.0-post-commit/qa-receipt.json` on the maintainer's laptop.
- Current interface copy must retain the v0.6.0 boundaries: tabs in one window, a responsive top
  bar, inline search, the owner-data grid, the System/Light/Dark/Dim/Dusk themes, System
  resolution from the active Windows app theme, a flat two-DIP progress rule,
  and the Windows high-contrast system-color fallback.
- Companion-project copy must preserve the separate purposes of LeanRows and
  LeanMark, their shared read-only boundary, and the link to
  https://abooodbah.github.io/leanmark/.
- Local release-evidence copy may state the 25/25 final-frozen result, but it
  must distinguish that receipt from the tagged workflow's independent release
  commit, rebuild, quality-gate, checksum, and published-asset verification.
