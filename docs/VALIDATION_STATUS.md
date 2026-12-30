# Validation status

**Status date:** 2026-12-24<br>
**Scope:** LeanRows 0.11.0 published release (Windows x64, with the Linux and macOS previews), and the 0.10.1, 0.10.0, 0.9.0, 0.8.0, 0.7.0, 0.6.1 and 0.6.0 releases before it; tagged-CI,
public-package, CI-runner and maintainer-laptop measurements, and the local
QA receipt on the release commit.<br>
**Current public release:** LeanRows 0.11.0

## Published v0.12.0 verification

LeanRows 0.12.0 opens a file where the reader stopped and indexes CSV files in
less time (#152). It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.12.0).

The release is anchored to commit `203dc28482416d2196903d56d6e7b90e5a5703d6`
(the merge of #153) and tag `v0.12.0`. All four tag workflows passed.

| Workflow | Run |
| --- | --- |
| Windows quality and release | [52839355975](https://github.com/abooodbah/leanrows/actions/runs/52839355975) |
| Linux package | [52839356034](https://github.com/abooodbah/leanrows/actions/runs/52839356034) |
| macOS app | [52839355893](https://github.com/abooodbah/leanrows/actions/runs/52839355893) |
| Microsoft Store package | [52839356064](https://github.com/abooodbah/leanrows/actions/runs/52839356064) |

| Published evidence field | v0.12.0 result |
| --- | --- |
| Release | [LeanRows v0.12.0](https://github.com/abooodbah/leanrows/releases/tag/v0.12.0), published 2026-12-30, not a draft or pre-release, has 17 files. |
| Windows package | `LeanRows-v0.12.0-windows-x64-unsigned.zip`, 661,216 bytes, SHA-256 `7b60cb6a1b299b0031f4ab1dadd926730be889f4155823ee343683f56db7edff`. The ZIP holds `leanrows.exe` at 1,395,200 bytes. |
| Linux packages | `LeanRows-v0.12.0-linux-x86_64-preview.deb`, 663,460 bytes, SHA-256 `9d86b236a12f6b0ec784ad8de53f8a681d39b66517ed250adb72fbb4ed78a802`; `LeanRows-v0.12.0-linux-x86_64-preview.AppImage`, 1,726,968 bytes, SHA-256 `d147288826096d22b505e167e4865c84c9c4d6e89c1809fc0901757a75861ec5`. |
| macOS package | `LeanRows-v0.12.0-macos-universal-preview.zip`, 1,144,962 bytes, SHA-256 `8c519fb411d15c0bbea22f3323fea943a5d6bcc62103ed82c18d2b52dd496fac`. |
| Public package | The four packages were downloaded from the release and each matched its `.sha256` sidecar. |
| Build provenance | `gh attestation verify` passed for each of the four packages. |
| Store package | `LeanRows-v0.12.0-x64.msix`, SHA-256 `9955c93c2206c5e79c1924afd4a02d3c78af4acbbbbff27ff7fb8f0153467b9a`, from the `.sha256` file of the Store package run. |

The measurements in the release notes are from the pull request runs listed in
`PROGRESS.md`. Not checked for 0.12.0: the full local QA receipt, the live
installer cycle and checks by hand. The Linux preview has not run on a real
GNOME or KDE desktop or with Orca, and nothing in the macOS preview has been
checked on a real Mac. This status update is a post-release documentation
change on `main`; it is not part of the `v0.12.0` tag.

## Published v0.11.0 verification

LeanRows 0.11.0 makes columns resizable in the Linux preview (#145). It is
published on [GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.11.0).

The release is anchored to commit `3c4d392022e7270712ef33cd6bae2aee297de316`
(the merge of #146) and tag `v0.11.0`. All four tag workflows passed,
the Linux one on its second attempt: the first could not reach musl.libc.org
for the AppImage runtime's source.

| Workflow | Run | Jobs |
| --- | --- | --- |
| Windows quality and release | [51552385439](https://github.com/abooodbah/leanrows/actions/runs/51552385439) | quality gates and Windows x64 package, published the release, deployed the product page |
| Linux package | [51552385327](https://github.com/abooodbah/leanrows/actions/runs/51552385327) | `.deb` and AppImage built and checked, files attested and added to the release |
| macOS app | [51552385424](https://github.com/abooodbah/leanrows/actions/runs/51552385424) | window and grid tests, universal package, ZIP attested and added to the release |
| Microsoft Store package | [51552385325](https://github.com/abooodbah/leanrows/actions/runs/51552385325) | MSIX built from the published ZIP, installed test-signed, started and removed |

| Published evidence field | v0.11.0 result |
| --- | --- |
| Release | [LeanRows v0.11.0](https://github.com/abooodbah/leanrows/releases/tag/v0.11.0), published 2026-12-24, not a draft or pre-release, has 17 files: the four packages below, each with a `.sha256` sidecar, the macOS `.metadata.json`, and the eight `runtime-source-*` files of the AppImage runtime. |
| Windows package | `LeanRows-v0.11.0-windows-x64-unsigned.zip`, 626,331 bytes, SHA-256 `d653373b28e0c34dd45c4e8d2a8f33b3150b490879041295ed5446efdf7f9234`. The ZIP holds `leanrows.exe` at 1,322,496 bytes. |
| Linux packages | `LeanRows-v0.11.0-linux-x86_64-preview.deb`, 640,436 bytes, SHA-256 `b80c550b80c84f2878e9318efadff8d22558e1f342b8523b079d3d1d5a682adb`; `LeanRows-v0.11.0-linux-x86_64-preview.AppImage`, 1,698,296 bytes, SHA-256 `888848323885a5fda418f9c29ba59989f05da91310b017b73f8794ad00a54afb`. |
| macOS package | `LeanRows-v0.11.0-macos-universal-preview.zip`, 1,091,661 bytes, SHA-256 `2ffbb5774804c3d54889df48643e2839eebe52172baed1c6122b5763b8753609`. |
| Public package | The four packages were downloaded from the release and each matched its `.sha256` sidecar. |
| Build provenance | `gh attestation verify` passed for each of the four packages. Each attestation names `refs/tags/v0.11.0`, commit `3c4d392` and the workflow that built it (`windows.yml`, `linux.yml` or `macos.yml`). |
| Store package | `LeanRows-v0.11.0-x64.msix`, identity version `0.11.0.0`, SHA-256 `13fc0207229f11394eff5f9143a47b345e886788573d50b99279d22499247357`, from the `.sha256` file of the Store package run. |

The numbers come from `gh release view v0.11.0 --json assets`, the sidecars
and the tag runs. No new performance measurement was made for 0.11.0; the pull
request checks compared it with `main`. Not checked for 0.11.0: the full local
QA receipt, the live installer cycle, and checks by hand, dragging a column
with a real mouse included. A native Russian speaker has not read the Russian
text. The Linux preview has not run on a real GNOME or KDE desktop or with
Orca, and nothing in the macOS preview has been checked on a real Mac. This
status update is a post-release documentation change on `main`; it is not part
of the `v0.11.0` tag.

## Published v0.10.1 verification

LeanRows 0.10.1 makes Find and the row scanners faster (#137, #138, #140, #141)
and the release builds smaller (#139, #142). It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.10.1).

The release is anchored to commit `f66ed0bb27c3ce9c81bf2616ce329d6fde415d92`
(the merge of #143) and tag `v0.10.1`. All four tag workflows passed:

| Workflow | Run | Jobs |
| --- | --- | --- |
| Windows quality and release | [51500602499](https://github.com/abooodbah/leanrows/actions/runs/51500602499) | quality gates and Windows x64 package, published the release, deployed the product page |
| Linux package | [51500602442](https://github.com/abooodbah/leanrows/actions/runs/51500602442) | `.deb` and AppImage built and checked, files attested and added to the release |
| macOS app | [51500602554](https://github.com/abooodbah/leanrows/actions/runs/51500602554) | window and grid tests, universal package, ZIP attested and added to the release |
| Microsoft Store package | [51500602426](https://github.com/abooodbah/leanrows/actions/runs/51500602426) | MSIX built from the published ZIP, installed test-signed, started and removed |

| Published evidence field | v0.10.1 result |
| --- | --- |
| Release | [LeanRows v0.10.1](https://github.com/abooodbah/leanrows/releases/tag/v0.10.1), published 2026-12-24, not a draft or pre-release, has 17 files: the four packages below, each with a `.sha256` sidecar, the macOS `.metadata.json`, and the eight `runtime-source-*` files of the AppImage runtime. |
| Windows package | `LeanRows-v0.10.1-windows-x64-unsigned.zip`, 626,383 bytes, SHA-256 `f287a39fb1287858e979653d7e5edf335d39dd564d99e3a92ff602185e3510e2`. The ZIP holds `leanrows.exe` at 1,322,496 bytes. |
| Linux packages | `LeanRows-v0.10.1-linux-x86_64-preview.deb`, 635,844 bytes, SHA-256 `5b19591bc7fe0e7f705c4d2ec9be1f1cd36a29a80e8f7f6c412fc22222ac00dc`; `LeanRows-v0.10.1-linux-x86_64-preview.AppImage`, 1,694,200 bytes, SHA-256 `14290d0e478d24e18fb2cfc21e71f3fc451805f45d96620bc5e3ce90f8eab187`. |
| macOS package | `LeanRows-v0.10.1-macos-universal-preview.zip`, 1,091,708 bytes, SHA-256 `ea3b462ed4f2aa5d214ea9d6c09d4c55c5c63275cce3624315d680c2097fbda7`. |
| Public package | The four packages were downloaded from the release and each matched its `.sha256` sidecar. |
| Build provenance | `gh attestation verify` passed for each of the four packages. Each attestation names `refs/tags/v0.10.1`, commit `f66ed0b` and the workflow that built it (`windows.yml`, `linux.yml` or `macos.yml`). |
| Store package | `LeanRows-v0.10.1-x64.msix`, identity version `0.10.1.0`, SHA-256 `7584999d8a98b5c050c150ad80f87e055cbe9e55a2cc4a942b4a76935e674c8f`, from the `.sha256` file of the Store package run. |

The numbers come from `gh release view v0.10.1 --json assets`, the sidecars
and the tag runs. The Find and indexing times in the release notes were
measured on Linux; Windows and macOS were not timed. Not checked for 0.10.1: the full local QA receipt, the live installer cycle, and
checks by hand. A native Russian speaker has not read the Russian text. The
Linux preview has not run on a real GNOME or KDE desktop or with Orca, and
nothing in the macOS preview has been checked on a real Mac. This status update
is a post-release documentation change on `main`; it is not part of the
`v0.10.1` tag.

## Published v0.10.0 verification

LeanRows 0.10.0 adds a Russian interface on Windows, Linux and macOS (#133)
and updates the `windows` crate (#128). It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.10.0).

The release is anchored to commit `1f670dae758d9df1068a95dc0b239dae4fd77199`
(the merge of #134) and tag `v0.10.0`. All four tag workflows passed:

| Workflow | Run | Jobs |
| --- | --- | --- |
| Windows quality and release | [50767273874](https://github.com/abooodbah/leanrows/actions/runs/50767273874) | quality gates and Windows x64 package, published the release, deployed the product page |
| Linux package | [50767273920](https://github.com/abooodbah/leanrows/actions/runs/50767273920) | `.deb` and AppImage built and checked, files attested and added to the release |
| macOS app | [50767273761](https://github.com/abooodbah/leanrows/actions/runs/50767273761) | window and grid tests, universal package, ZIP attested and added to the release |
| Microsoft Store package | [50767273813](https://github.com/abooodbah/leanrows/actions/runs/50767273813) | MSIX built from the published ZIP, installed test-signed, started and removed |

| Published evidence field | v0.10.0 result |
| --- | --- |
| Release | [LeanRows v0.10.0](https://github.com/abooodbah/leanrows/releases/tag/v0.10.0), published 2026-12-21, not a draft or pre-release, has 17 files: the four packages below, each with a `.sha256` sidecar, the macOS `.metadata.json`, and the eight `runtime-source-*` files of the AppImage runtime. |
| Windows package | `LeanRows-v0.10.0-windows-x64-unsigned.zip`, 652,117 bytes, SHA-256 `3b2146c6932ecff4d566dc1b7ddeb16601346ddaa73f45fbfe94c9d218c85351`. The tag run reports `leanrows.exe` at 1,374,720 bytes. |
| Linux packages | `LeanRows-v0.10.0-linux-x86_64-preview.deb`, 760,844 bytes, SHA-256 `4cfc75f1dd31a97e330edd7134ead3da35b2816f128151ae6b163dff54f2bd1d`; `LeanRows-v0.10.0-linux-x86_64-preview.AppImage`, 1,866,232 bytes, SHA-256 `b4961485e6438479ebdd2c5a0db7c773f1c861ee7a0d56d6bf4c26a0d230e8d9`. |
| macOS package | `LeanRows-v0.10.0-macos-universal-preview.zip`, 1,362,542 bytes, SHA-256 `a0bf7816a76314be519b51fcc94f98fae5453e4e815f3af8be8b17db2da2919d`. |
| Public package | The four packages were downloaded from the release and each matched its `.sha256` sidecar. |
| Build provenance | `gh attestation verify` passed for each of the four packages. Each attestation names `refs/tags/v0.10.0`, commit `1f670da` and the workflow that built it (`windows.yml`, `linux.yml` or `macos.yml`). |
| Store package | `LeanRows-v0.10.0-x64.msix`, identity version `0.10.0.0`, SHA-256 `f83ba9fdda537961068ed253a4af72480f6b7b2efe2baf0ba1a444ef312f9f63`, as logged by the Store package run. |

The numbers come from `gh release view v0.10.0 --json assets`, the sidecars
and the tag runs. No new performance measurement was made for 0.10.0. Not
checked for 0.10.0: the full local QA receipt, the live installer cycle, and
checks by hand. A native Russian speaker has not read the Russian text. The
Linux preview has not run on a real GNOME or KDE desktop or with Orca, and
nothing in the macOS preview has been checked on a real Mac. This status update
is a post-release documentation change on `main`; it is not part of the
`v0.10.0` tag.

## Published v0.9.0 verification

LeanRows 0.9.0 is the first release with the Linux preview (`.deb` and
AppImage) and the macOS preview ZIP next to the Windows ZIP, and adds
Alt+Page Down and Alt+Page Up for sheets (#112), third-party notices in every
package (#119, #120) and re-runnable release uploads (#121). It is published
on [GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.9.0).

The release is anchored to commit `f3e5fa2b41c7a6c82ec661b2972cfbae57b7fe3c`
(the merge of #122) and tag `v0.9.0`. All four tag workflows passed:

| Workflow | Run | Jobs |
| --- | --- | --- |
| Windows quality and release | [47486534919](https://github.com/abooodbah/leanrows/actions/runs/47486534919) | quality gates and Windows x64 package, published the release, deployed the product page |
| Linux package | [47486534882](https://github.com/abooodbah/leanrows/actions/runs/47486534882) | `.deb` and AppImage built and checked, installed and purged in a clean `ubuntu:24.04`, AppImage run in clean `ubuntu:24.04`, `fedora:45` and `archlinux:base-20261129.0.632636`, files attested and added to the release |
| macOS app | [47486534916](https://github.com/abooodbah/leanrows/actions/runs/47486534916) | window and grid tests on `macos-15`, universal package, ZIP attested and added to the release |
| Microsoft Store package | [47486534892](https://github.com/abooodbah/leanrows/actions/runs/47486534892) | MSIX built from the published ZIP |

| Published evidence field | v0.9.0 result |
| --- | --- |
| Release | [LeanRows v0.9.0](https://github.com/abooodbah/leanrows/releases/tag/v0.9.0), published 2026-12-05, not a draft or pre-release, has 17 files: the four packages below, each with a `.sha256` sidecar, the macOS `.metadata.json`, and the eight `runtime-source-*` files of the AppImage runtime. |
| Windows package | `LeanRows-v0.9.0-windows-x64-unsigned.zip`, 645,569 bytes, SHA-256 `d523d07f3118ead35269180e7545ec3da38f8aead5ba7056a32367ebd1cd5da0`. The tag run reports `leanrows.exe` at 1,351,680 bytes. |
| Linux packages | `LeanRows-v0.9.0-linux-x86_64-preview.deb`, 753,640 bytes, SHA-256 `2905728b5bdf7a17c3f809bdb2b6ffc5c8546e75859e024114e503b285913a2b`; `LeanRows-v0.9.0-linux-x86_64-preview.AppImage`, 1,858,040 bytes, SHA-256 `8b3a52cc201ef3d7410932dfc6aeaf85a8953eef9b251c6908f4a97d26683509`. |
| macOS package | `LeanRows-v0.9.0-macos-universal-preview.zip`, 1,345,032 bytes, SHA-256 `e03dd8475126441cfccc236735709b159eadae59af43417ea58a29844c9bc912`. |
| Build provenance | For each of the four package digests, GitHub's attestation store holds a provenance attestation naming `refs/tags/v0.9.0`, commit `f3e5fa2` and the workflow that built it (`windows.yml`, `linux.yml` or `macos.yml`). |
| Store package | `LeanRows-v0.9.0-x64.msix`, identity version `0.9.0.0`, SHA-256 `1df746267174b1c53eaf785ebd643f2edddcbe5fabf04e1d05d3a293d3f700dd`. |
| Measurements | In #122: on `windows-2022`, against `v0.8.0`, ready for input after 68 ms against 67 ms with a 250 MB file open, peak working set 16.5 MiB against 16.5 MiB. The Linux and macOS numbers are in the release notes. |

Not checked for 0.9.0: the full local QA receipt, the live installer cycle,
and checks by hand. The Linux preview has not run on a real GNOME or KDE
desktop or with Orca, and the AppImage has not been launched from a real
desktop. Nothing in the macOS preview has been checked on a real Mac. This
status update is a post-release documentation change on `main`; it is not
part of the `v0.9.0` tag.

## Published v0.8.0 verification

LeanRows 0.8.0 adds the version line and an optional update check (#63), `.csv`
separators (#64), Windows-1252 text (#65) and sorting of `.xlsx` sheets (#66).
It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.8.0).

The release is anchored to commit `99d22609bdbabbb78cb5e4f2b890cdcadbaa5f1d`
(the merge of #67) and annotated tag `v0.8.0`. Tagged workflow
[run 46760213769](https://github.com/abooodbah/leanrows/actions/runs/46760213769)
passed its quality gates and Windows x64 package job, published the release,
and deployed the product page. The Store package workflow
([run 46760213710](https://github.com/abooodbah/leanrows/actions/runs/46760213710))
built the MSIX from the published ZIP.

| Published evidence field | v0.8.0 result |
| --- | --- |
| Release | [LeanRows v0.8.0](https://github.com/abooodbah/leanrows/releases/tag/v0.8.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `5991881CBD91D3CBAD3C9E0479DF7D552AB5B7EDFFD6136DEA2880B846A5EC20`, and the downloaded 632,674-byte ZIP matched it. |
| Build provenance | `gh attestation verify LeanRows-v0.8.0-windows-x64-unsigned.zip --repo abooodbah/leanrows` passed. The attestation names `refs/tags/v0.8.0`, commit `99d2260` and `.github/workflows/windows.yml`. |
| Public executable | The extracted `leanrows.exe` is 1,319,424 bytes, reports version `0.8.0.0`, and has SHA-256 `1A05EE84A6EB7762EB01F4EEE0C8D1CD123E8550D2A4250DD00062E2BAA872AB`. |
| Store package | `LeanRows-v0.8.0-x64.msix`, 755,052 bytes, SHA-256 `c5508c7dd3413a686e3fcb4160c460328634377d1989df3c6924c3baa09242fc`. Its only capability is `runFullTrust`. |
| Install | The public ZIP's `install.ps1` installed 0.8.0 over 0.7.0 for the current user on the maintainer's laptop; the installed `leanrows.exe` has the public executable's SHA-256 and reports `0.8.0.0`. |
| Windows checks by hand | On the package of the top of the stack before the merges: separators, Windows-1252 text, and `.xlsx` sorting with restore, cancel, sheet switch, reload and tab close; the sort cache was empty after each. Narrator was not checked by ear. |
| Measurements | In #66, on `windows-2022` runners with a 250 MB file open: peak working set 16.5 MiB against 16.5 MiB for main before the four changes, ready for input after 92 ms against 92 ms. |
| Distribution | Scoop moved to 0.8.0, winget pull request microsoft/winget-pkgs#494486 opened, Chocolatey 0.8.0 pushed (in moderation), Store submission 10 in certification. |

Not repeated for 0.8.0: the full local QA receipt, the maintainer-laptop
measurements and the live installer cycle. This status update is a
post-release documentation change on `main`; it is not part of the `v0.8.0`
tag.

## Linux and macOS (portable crates)

Since 0.9.0, LeanRows ships previews for Linux (`leanrows-gtk`, as a `.deb`
and an AppImage) and macOS (`leanrows-macos`, as a universal ZIP), built on
the same portable crates as the Windows app. `.github/workflows/linux.yml` and
`.github/workflows/macos.yml` build, check and package them; the 0.9.0 section
above lists their tag runs.

`.github/workflows/portable.yml` builds and tests the whole workspace on
`ubuntu-24.04` and `macos-15`, builds `leanrows-app` and `leanrows-spike` in
release mode, and checks that the Windows app's `leanrows
--document-smoke-test` exits non-zero with the `leanrows-win32` stub message
on stderr. Its other jobs run the GTK window's display tests under Xvfb, its
labels in Chinese and Japanese, and its memory and scroll budget under the
GNOME (mutter) and KDE (kwin) Wayland compositors.

From CI [run 47488746186](https://github.com/abooodbah/leanrows/actions/runs/47488746186)
(commit `109b6c2`, main after 0.9.0), `cargo test --workspace --all-targets`:

| Crate | `ubuntu-24.04` | `macos-15` | Notes |
| --- | --- | --- | --- |
| `leanrows-app` | 7 passed | 7 passed | Unit tests in `src/main.rs` |
| `leanrows-core` | 153 passed | 153 passed | 46 lib, 6 `adversarial_engine`, 6 `adversarial_scanning`, 9 `encoding_detection`, 16 `query_engine`, 13 `separator_detection`, 21 `sort_engine`, 24 `xlsx_fixtures`, 12 `xlsx_sort` |
| `leanrows-gtk` | 137 passed, 45 ignored | 136 passed | 136 lib on both; on `ubuntu-24.04` also 1 `gtk_settings` and 45 display tests ignored here |
| `leanrows-linux-bootstrap` | 13 passed | 12 passed | lib; the `pre_gtk_env` check (`harness = false`) also passes on both |
| `leanrows-macos` | 36 passed | 45 passed, 4 ignored | 29 lib on `ubuntu-24.04`, 34 lib on `macos-15`; 3 `row_names`, 3 `shared_shortcuts`, 1 `status_words`; on `macos-15` also 1 `macos_budget`, 1 `macos_features`, 2 `macos_network` |
| `leanrows-shell` | 205 passed, 2 ignored | 206 passed, 2 ignored | 169 lib on `ubuntu-24.04`, 170 on `macos-15`; 17 `localization`, 3 `mac_words`, 16 `update_check` |
| `leanrows-spike` | 7 passed | 7 passed | 7 lib |
| `leanrows-win32` | 0 | 0 | Its tests compile only on Windows |
| Workspace total | 558 passed, 47 ignored | 566 passed, 6 ignored | Strict Clippy (`-D warnings`) passes on both systems; `cargo fmt --check` passes on `ubuntu-24.04` |

Ignored in the workspace run, and where they run instead:

- 45 `leanrows-gtk` tests on `ubuntu-24.04` (4 `gtk_accessibility`, 1
  `gtk_benchmark`, 2 `gtk_budget`, 9 `gtk_find`, 8 `gtk_settings`, 3
  `gtk_smoke`, 5 `gtk_sort`, 7 `gtk_tabs`, 6 `gtk_update`): they need a
  display, and the GTK jobs of the same workflow run them under Xvfb or
  Wayland. On `macos-15` these test files hold no tests.
- 4 `leanrows-macos` tests on `macos-15` (2 `macos_budget`, 1
  `macos_features`, 1 `macos_network`): they need a macOS session, and
  `.github/workflows/macos.yml` runs them.
- 2 `leanrows-shell` benchmarks on both systems, also ignored on Windows:
  `worker::tests::sort_benchmark_from_environment` needs
  `LEANROWS_SORT_BENCHMARK_FILE`, and
  `worker::tests::xlsx_sorted_page_benchmark_from_environment` needs
  `LEANROWS_XLSX_PAGE_BENCHMARK_FILE`.

## Published v0.7.0 verification

LeanRows 0.7.0 adds a Simplified Chinese and Japanese interface (#59). It is
published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.7.0).

The release is anchored to commit `83eb5cff87431102dc2a5f76d3daa01cc7365575`
(the merge of #60) and annotated tag `v0.7.0`. Tagged workflow
[run 45636896813](https://github.com/abooodbah/leanrows/actions/runs/45636896813)
passed its quality gates and Windows x64 package job, including the window
check in English, Simplified Chinese and Japanese, published the release, and
deployed the product page. The Store package workflow
([run 45636896842](https://github.com/abooodbah/leanrows/actions/runs/45636896842))
built the MSIX from the published ZIP.

| Published evidence field | v0.7.0 result |
| --- | --- |
| Release | [LeanRows v0.7.0](https://github.com/abooodbah/leanrows/releases/tag/v0.7.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `884285FD7E23DBD667E7C29A4AD5DB3ECE856E5189E557ECF8679CF9141AB649`, and the downloaded 565,843-byte ZIP matched it. |
| Build provenance | `gh attestation verify LeanRows-v0.7.0-windows-x64-unsigned.zip --repo abooodbah/leanrows` passed. The attestation names `refs/tags/v0.7.0`, commit `83eb5cf` and `.github/workflows/windows.yml`. This is the first release with an attestation. |
| Public executable | The extracted `leanrows.exe` is 1,164,800 bytes, reports version `0.7.0.0`, and has SHA-256 `8E856138F581BD4EE72C5C014DAAD5CF9FF0C3779C658A4AB89D1B6B647F0811`. A local `cargo build --release --locked` of the version branch had the same size. |
| Store package | `LeanRows-v0.7.0-x64.msix`, 688,360 bytes, SHA-256 `096e52baa3fadac0f9b721c64e9e6c4eff2c33462757dd059d8c401f6826aa85`. Its manifest: Identity Name `LeanAppsStudio.LeanRows`, publisher `CN=458105B3-C316-480B-BF11-629FB6061AE2`, version `0.7.0.0`, display name `LeanRows CSV Viewer`, executable `leanrows.exe`. |
| Install | The public ZIP's `install.ps1` installed 0.7.0 over 0.6.1 for the current user on the maintainer's laptop; the installed `leanrows.exe` has the public executable's SHA-256 and reports `0.7.0.0`. |
| Measurements | From #59, on one `windows-2022` runner with a 250,000,000-byte file open ([run 45572305644](https://github.com/abooodbah/leanrows/actions/runs/45572305644)): peak working set 16.5 MiB against 16.4 MiB for 0.6.1, start time the same. |
| Distribution | Scoop moved to 0.7.0, winget pull request microsoft/winget-pkgs#489309 opened, Chocolatey 0.7.0 pushed (in moderation). The Store listing text for 0.7.0 is in `store/listing.md` (#61). The Store submission is pending. |

Not repeated for 0.7.0: the full local QA receipt, the maintainer-laptop
measurements and the live installer cycle. This status update is a
post-release documentation change on `main`; it is not part of the `v0.7.0`
tag.

## Published v0.6.1 verification

LeanRows 0.6.1 is a patch release: the Microsoft Store package shows the name
reserved in Partner Center, LeanRows CSV Viewer (#54). The code is the same as
0.6.0. It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.6.1).

The release is anchored to commit `e799a4fc736820e6cdcf8ad74186a5c8ead782c7`
(the merge of #55) and annotated tag `v0.6.1`. Tagged workflow
[run 43810946750](https://github.com/abooodbah/leanrows/actions/runs/43810946750)
passed its quality gates and Windows x64 package job, published the release,
and deployed the product page. The Store package workflow
([run 43810946817](https://github.com/abooodbah/leanrows/actions/runs/43810946817))
built the MSIX from the published ZIP.

| Published evidence field | v0.6.1 result |
| --- | --- |
| Release | [LeanRows v0.6.1](https://github.com/abooodbah/leanrows/releases/tag/v0.6.1) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `16CF817C94B50E9F362D38A1A7AB7223194EC18DF87CE1E46646A38380ECF384`, and the downloaded 522,452-byte ZIP matched it. |
| Public executable | The extracted `leanrows.exe` is 1,062,400 bytes, reports version `0.6.1.0`, and has SHA-256 `AA39621B283FD1ED888A881C6C4493FE5547B61783FF57C392F683D0FEB7146C`. |
| Store package | `LeanRows-v0.6.1-x64.msix`, 646,307 bytes, SHA-256 `60101dd8f1300d829268ad436dee5680a92a142d744c728660677bd9e2087570`. Its manifest: `Properties/DisplayName` and `VisualElements DisplayName` are `LeanRows CSV Viewer`; Identity Name `LeanAppsStudio.LeanRows` and the publisher are the same as in the 0.6.0 package; version `0.6.1.0`; executable `leanrows.exe`. |
| Install | The public ZIP's `install.ps1` installed 0.6.1 over 0.6.0 for the current user on the maintainer's laptop; the installed `leanrows.exe` has the public executable's SHA-256, reports `0.6.1.0`, keeps the appearance and zoom settings, and opened a window titled `LeanRows`. |
| Distribution | Scoop moved to 0.6.1, winget pull request microsoft/winget-pkgs#481308 opened (the 0.6.0 pull request #474256 is still open), Chocolatey 0.6.1 pushed. The Store submission is not made yet. |

Not repeated for 0.6.1: the local QA receipt, the measurements and the live
installer cycle; the code did not change. This status update is a
post-release documentation change on `main`; it is not part of the `v0.6.1`
tag.

## Published v0.6.0 verification

LeanRows 0.6.0 adds hiding columns from the view (#49, requested in #39). It
is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.6.0).

The release is anchored to commit `e7b6b6fca6f5be93ce11519c83937582170dabf4`
(the merge of #50) and annotated tag `v0.6.0`. Tagged workflow
[run 43642263330](https://github.com/abooodbah/leanrows/actions/runs/43642263330)
passed its quality gates and Windows x64 package job, published the release,
and deployed the product page. The Store package workflow
([run 43642263362](https://github.com/abooodbah/leanrows/actions/runs/43642263362))
built the MSIX from the published ZIP.

| Published evidence field | v0.6.0 result |
| --- | --- |
| Release | [LeanRows v0.6.0](https://github.com/abooodbah/leanrows/releases/tag/v0.6.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `72D9BB2BD927DBAF299990000ED875B0A5508F3B846997933B5674514ACF786B`, and the downloaded 522,482-byte ZIP matched it. |
| Public executable | The extracted `leanrows.exe` is 1,062,400 bytes, reports file version `0.6.0.0`, and has SHA-256 `E42B615E1D439B58AEE31AAC6456C4F6FBE64691B09EBD6D6A0636D6D4494B6E`. |
| Post-commit QA receipt | `tests/qa/Invoke-LeanRowsReleaseQa.ps1` on the merge commit `e7b6b6f`, with a local `cargo build --release --locked` of it: 26/26 checks passed, sparse-scale fixtures included. Receipt `artifacts/qa/v0.6.0-post-commit/qa-receipt.json` (not committed). |
| Install | The public ZIP's `install.ps1` installed 0.6.0 over 0.5.1 for the current user on the maintainer's laptop; the installed `leanrows.exe` has the public executable's SHA-256 and reports `0.6.0.0`, and it opened a window. |
| Measurements | On a `windows-2022` runner ([run 43641129690](https://github.com/abooodbah/leanrows/actions/runs/43641129690), 0.5.1 `main` against the #49 branch), with a 10,000,000-row CSV: peak working set 16.4 MiB open for both, sort 12.4 s in the app's worker (0.5.1: 11.5 s) and 10.6 s in the core engine (0.5.1: 11.9 s). A second runner run on #50 ([run 43641690523](https://github.com/abooodbah/leanrows/actions/runs/43641690523)) measured 16.4 MiB, 15.5 s and 17.1 s for the same build. On the maintainer's laptop, see the 20M-row row below. |
| Distribution | Scoop was moved to 0.6.0, the open winget submission was moved from 0.5.1 to 0.6.0, and the Chocolatey package was pushed. |

Not repeated for 0.6.0: the live installer cycle (upgrade, reinstall,
uninstall, install) and the installed-association checks. The tests and
mutation results are recorded in #49 and the
[0.6.0 release notes](releases/v0.6.0.md).

This status update is a post-release documentation change on `main`; it is
not part of the `v0.6.0` tag.

### Frozen v0.6.0 candidate before the tag

The candidate is commit `6e279d4f00db8b15f32d4ab9a955c7f46071b639` on the
`release/0.6.0` branch, built with `cargo build --release --locked`. The
commit that adds this section changes only this file.

| Candidate field | v0.6.0 result |
| --- | --- |
| Executable | 1,062,400 bytes; version `0.6.0.0` (checked by `scripts/Test-ReleaseEngineering.ps1 -BinaryPath`); SHA-256 `FD6E6A5AE437ADD5AF3A7E89CC091956C555986094B0B56BA3564A97001DFBAF`. |
| Local package | `LeanRows-v0.6.0-windows-x64-unsigned.zip`, 507,123 bytes, SHA-256 `C2C13ECE55134771844623CFFD046E7326487A59C950B61ABFAE99E4CE5D1825`. Two QA runs of the same build produced the same executable and ZIP digests. The release workflow builds its own package, so the public digests can differ. |
| Aggregate QA receipt | `artifacts/qa/v0.6.0-final-frozen-pass/qa-receipt.json` (not committed): 26/26 checks passed in 55,027 ms, sparse-scale fixtures included and 24 random seeks. |
| Idle memory in the receipt | No document: 16.94 MiB working set, 2.42 MiB private. One document open: 18.21 MiB working set, 3.32 MiB private. |
| 20M-row file | On a generated 20,000,001-row, 1,494,444,479-byte CSV, three runs: peak working set 18.40 to 18.45 MiB when indexing finished (0.5.1 code at `51c86d6`: 18.42 to 18.45 MiB), and 18.45 to 18.53 MiB with four of its seven columns hidden. |
| Native sort and column smoke | `tests/qa/Invoke-LeanRowsSortSmoke.ps1` passed, including the eight hidden-column checks. |
| Workspace gates | `cargo test --workspace --all-targets --locked`, `cargo clippy` with `-D warnings`, `cargo fmt --check`, both forms of `scripts/Test-ReleaseEngineering.ps1`, and `node site/validate.mjs` passed. |

The site capture was not regenerated; 0.6.0 does not change the toolbar, the
tabs or the rows it shows.

## Earlier release: v0.5.0

LeanRows 0.5.0 adds LeanMark's five themes, a settings panel with the
shortcut list, zoom, a restyled toolbar and tabs, and a faster sort. It is
published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.5.0).

The release is anchored to commit `830c7cabea5a96f8f5ff244ede33026d956be8f3`
(the merge of #40) and annotated tag `v0.5.0`. Tagged workflow
[run 42229632315](https://github.com/abooodbah/leanrows/actions/runs/42229632315)
published the release. The Store package workflow
([run 42229632710](https://github.com/abooodbah/leanrows/actions/runs/42229632710))
built the MSIX from the published ZIP.

| Published evidence field | v0.5.0 result |
| --- | --- |
| Release | [LeanRows v0.5.0](https://github.com/abooodbah/leanrows/releases/tag/v0.5.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `584101EEE1522C8B5C80327AA93853B4A8912940F58907673F896B0BCD2DA97E`, and the downloaded 487,192-byte ZIP matched it. |
| Public executable | The extracted `leanrows.exe` is 986,624 bytes, reports file version `0.5.0.0`, and has SHA-256 `681355FBE326563C61B42AE656A9222A434C8EE6587B344006B7C151F26274EF`. |
| Measurements | On a `windows-2022` runner ([run 42051703441](https://github.com/abooodbah/leanrows/actions/runs/42051703441)), with a 10,000,000-row CSV: peak working set 16.3 MiB open (0.4.0: 16.2), sort 14.1 s in the app's worker and 16.1 s in the core engine (0.4.0 engine: 102.1 s). Not measured on the maintainer's laptop. |
| Distribution | Scoop was moved to 0.5.0, the open winget submission was moved from 0.4.0 to 0.5.0, and the Chocolatey package was pushed and is in moderation. |

Not repeated for 0.5.0: the aggregate local QA receipt, the live installer
cycle, and the installed-association checks. The tests and mutation results
are recorded in the pull requests of this release and the
[0.5.0 release notes](releases/v0.5.0.md).

This status update is a post-release documentation change on `main`; it is
not part of the `v0.5.0` tag.

## Earlier release: v0.4.0

LeanRows 0.4.0 adds whole-file column sorting, contributed in pull request #9
with follow-ups in #24. It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.4.0).

The release is anchored to commit `f62a7d6fd0b1d380f07e4b55335a614ed084ad5d`
and annotated tag `v0.4.0`. Tagged workflow
[run 41521170792](https://github.com/abooodbah/leanrows/actions/runs/41521170792)
passed its quality gates and Windows x64 package job, published the release,
and deployed the product page. The Store package workflow
([run 41521170884](https://github.com/abooodbah/leanrows/actions/runs/41521170884))
built the MSIX from the published ZIP.

| Published evidence field | v0.4.0 result |
| --- | --- |
| Release | [LeanRows v0.4.0](https://github.com/abooodbah/leanrows/releases/tag/v0.4.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `3797CABB6129261DD3835B2E69CCEFED0E94499A9D29F078705CF2DDA39D8A52`, and the downloaded 454,649-byte ZIP matched it. |
| Public executable | The extracted `leanrows.exe` is 918,528 bytes, reports file version `0.4.0.0`, and has SHA-256 `3C391F029A6132BD87B96BE1E53E38907CF2AEE4F56468E0CCB15300DF509AF3`. |
| Working set, maintainer's laptop | With a local release build of the 0.4.0 code and a 1,000,000-row, 52.5 MB CSV, three runs: 18.0 to 18.9 MiB peak after opening, 20.6 MiB peak while sorting by the first column in text order, 27.5 to 27.8 s per sort. No QA receipt was recorded. |
| Distribution | Scoop and the winget submission were moved to 0.4.0, the Chocolatey package was pushed and is in moderation, and the Store update was in certification on 2026-11-02. The release ZIP's installer was run on the maintainer's PC and reports 0.4.0. |

Not repeated for 0.4.0: the aggregate local QA receipt, the live installer
cycle, and the installed-association checks. The sorting tests and mutation
results are recorded in pull requests #9 and #24 and the
[0.4.0 release notes](releases/v0.4.0.md).

This status update is a post-release documentation change on `main`; it is
not part of the `v0.4.0` tag.

## Earlier release: v0.3.0

LeanRows 0.3.0 adds read-only `.xlsx` workbooks (ADR 0004). It is published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.3.0).

The release is anchored to commit `eebaca7ab545eb54ab18730364edf9853022bcc2`
and annotated tag `v0.3.0`. Tagged workflow
[run 40987263766](https://github.com/abooodbah/leanrows/actions/runs/40987263766)
passed its quality gates and Windows x64 package job, published the release,
and deployed the product page. The Store package workflow
([run 40987263829](https://github.com/abooodbah/leanrows/actions/runs/40987263829))
built the MSIX from the published ZIP.

| Published evidence field | v0.3.0 result |
| --- | --- |
| Release | [LeanRows v0.3.0](https://github.com/abooodbah/leanrows/releases/tag/v0.3.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The sidecar records ZIP SHA-256 `F60BE25952095FA85AEE45ACD0A9F725A23A84A7DE93A675F7C1505E1CF44E53`, and the downloaded 385,800-byte ZIP matched it. |
| Public executable | The extracted `leanrows.exe` is 755,200 bytes, reports file version `0.3.0.0`, and has SHA-256 `742844F3051CE50FDD160E2FBA5E68A9184DE5C3B4D28DD6478B486DF2553C1A`. |
| Working set, maintainer's PC | With the release executable, the peak working set was 21 to 22 MiB with `tests/fixtures/xlsx/xlsxwriter-large.xlsx` (120,001 rows) open and about 17 MiB with a small CSV. These were measured by hand; no QA receipt was recorded, and the hardware is not recorded. |
| Distribution | Scoop and winget were updated by the maintainer. The Store package was in certification on 2026-10-30. |

Not repeated for 0.3.0: the aggregate local QA receipt, the live installer
cycle, and the installed-association checks. The `.xlsx` reader's own tests,
mutation results and Linux timings are recorded in pull request #19 and the
[0.3.0 release notes](releases/v0.3.0.md).

This status update is a post-release documentation change on `main`; it is
not part of the `v0.3.0` tag.

## Development column sorting: 2026-10-07

This section was recorded on the `codex/column-sort` branch, built on 0.2.0,
before it was rebased onto 0.3.0. It does not describe a published release. The native sort smoke passed
real header clicks, text/numeric ordering in both directions, exact large
integers, source-row navigation and invalid-row rejection, Find reveal, copy,
tab restoration and background selection reset, source-order
reset, pending cancellation, unchanged source hashes and scratch cleanup.
Receipt: `artifacts/qa/sort-smoke.json`. The aggregate release harness passed
25/25 checks including its 1 GiB/10 GiB sparse fixtures and package validation;
receipt: `artifacts/qa/20261007T185843Z/qa-receipt.json`.
After the final review correction pass, 177 workspace tests and strict Clippy
passed. Regressions cover blocked Windows deletion retaining disk quota,
cancellation/supersession during final viewport preparation, changed-source
publication and numeric exponent overflow followed by invalid grammar.

The following are actual nonsparse **core probe** observations on this local
Windows machine; they are not complete GUI memory measurements. Files contain
deterministically shuffled, zero-padded integers and a second text field.
Receipt: `artifacts/qa/sort-benchmark.json`.

| Rows | Mode | Time | Managed peak | Private peak | Scratch peak |
| --- | --- | --- | --- | --- | --- |
| 100,000 | Text | 973 ms | 2,752,512 B | 3,121,152 B | 25,600,000 B |
| 100,000 | Numeric | 921 ms | 2,752,512 B | 3,112,960 B | 25,600,000 B |
| 1,000,000 | Text | 15,094 ms | 2,752,512 B | 3,117,056 B | 256,000,000 B |
| 1,000,000 | Numeric | 14,132 ms | 2,752,512 B | 3,108,864 B | 256,000,000 B |

Managed storage stayed constant as row count grew tenfold. Times include full
ordering and inverse-map construction. Long common prefixes can require more
source reads than these fixtures. A 20-million-row nonsparse sort, a giant-key
performance campaign, and GUI resource sampling throughout a million-row sort
have not been run; do not infer their timing from these small-key observations.

## Earlier release: v0.2.0

LeanRows 0.2.0 opens every file in one window, each in its own tab, cuts memory
when several files are open, and fixes white file name, file details, and
Match case backgrounds in the Dark appearance. The frozen local candidate
passed the source, native-shell, document, packaging, aggregate QA, and live
installer checks. That local executable is 618,496 bytes with SHA-256
`D0D24FCA9730BE6C7A0E1385AAB5CB6F08C8D495A595FC32E4066F583BC88A8D`.
The release commit, post-commit rerun, tagged CI rebuild, public package,
installed executable, and product site have now been verified separately.

LeanRows 0.2.0 was published on
[GitHub Releases](https://github.com/abooodbah/leanrows/releases/tag/v0.2.0).

## v0.2.0 repository state

| Area | Current state | Evidence boundary |
| --- | --- | --- |
| Toolchain and quality policy | Passed locally | Formatting passed; workspace all-target locked tests passed 158/158; strict Clippy passed; release app and spike builds passed. |
| CSV and line boundaries | Passed locally | Workspace tests and document smokes passed. The document engine is unchanged from 0.1.3. |
| Source snapshot integrity | Passed within the recorded local scope | Document, seek, reload, source-integrity, and clean-close checks passed. Each tab owns its own snapshot handle. |
| Tabs and one window | Passed on the frozen executable | The shell smoke painted a two-tab strip and checked a second launch handing its file to the running window. Separate scripted checks switched, clicked, and closed tabs and restored scroll position and selection. |
| Native child rendering | Passed on the frozen executable | The shell smoke sampled the file name, file details, and Match case backgrounds on first presentation. The exact Light capture is recorded below. |
| Packaging and installer | Passed locally | Release engineering, deterministic packaging, checksum, installer static checks, `ValidateOnly`, and a live upgrade/reinstall/uninstall/final-install cycle passed. |
| Process memory, sparse scale, and network observation | Passed locally | The 25-check receipt records memory, 1 and 10 GiB sparse fixtures, 24 seeks, and a polling-bounded network observation. |
| Tagged release package and site | Published and verified | Tag `v0.2.0`, its two public release assets, the installed public executable, and the deployed Pages site passed the checks recorded below. |

## Native-shell verification result

The frozen v0.2.0 executable passed the extended shell smoke:

- It laid the shell out as it is with two open files, checked that the tab
  strip held both tabs with the second selected, and compared the rendered
  surface, selected-tab accent, and border pixels. It then restored the
  one-file layout and checked that the strip was hidden again.
- It sampled the file name, file details, and Match case backgrounds on first
  presentation. With the old brush conversion put back, this check failed in 3
  and 5 of two batches of 10 runs; with the fix it passed every run.
- A second ordinary launch exited 0 and its file became the active tab,
  reopening the first file selected its tab again, one process remained, and
  the two-tab window exited 0 on `WM_CLOSE`.
- It kept the existing checks: the System to Light to Dark to System cycle,
  the progress rule's class, value, and pixels, accessibility names and roles,
  focus behavior, responsive layout bands, and deterministic cleanup.

## Frozen v0.2.0 local evidence

The aggregate receipt is
`artifacts/qa/v0.2.0-final-frozen-pass/qa-receipt.json`. It passed 25/25
checks with 0 failures in 53,651 ms.

| Frozen evidence field | v0.2.0 local value |
| --- | --- |
| Source identity | This receipt applies to the pre-commit frozen worktree and local executable identified below. The release commit and tag are verified separately after publication. |
| Executable | 618,496 bytes; version `0.2.0.0`; SHA-256 `D0D24FCA9730BE6C7A0E1385AAB5CB6F08C8D495A595FC32E4066F583BC88A8D`. |
| Source and build gates | Formatting passed; workspace all-target locked tests passed 158/158; strict Clippy passed; release app and spike builds passed; shell smoke, document smokes, and release engineering passed. |
| Aggregate result | 25/25 checks passed, 0 failed, in 53,651 ms. |
| Cold process tree | Peak 2,445,312 private bytes and 17,625,088 working-set bytes across 3 samples; input-idle startup attestation took 122 ms. Commit bytes were not observed. |
| Document process tree | Peak 3,346,432 private bytes and 18,833,408 working-set bytes across 3 samples; startup attestation took 145 ms. Commit bytes were not observed. |
| Sparse logical scale | The 1 GiB and 10 GiB sparse fixtures each reported 131,072 allocated bytes and returned first viewports in 318 ms and 299 ms. These are sparse-file observations, not equivalent full-I/O measurements. |
| Deterministic seeks | 24/24 seeks passed across 3 fixtures with seed `20260809`. |
| Network observation | Six polling samples observed TCP = 0 and UDP = 0, with a maximum 1,288 ms sample-start gap and a maximum process-tree size of 1. Open, view, native seek, reload with a durable view reset, source integrity, clean close, and zero-residual-process checks passed. |
| Unsigned package | ZIP SHA-256 `912AB4ACF7BCBEC30EBAA593CEA19ED8C07DA343B3A2112A71BD1E88E556504E`; installer static, `ValidateOnly`, package, checksum, and release-engineering checks passed. The aggregate run did not change the persistent installation. |
| Live installer lifecycle | The baseline was an installed pre-release build of `main` labeled 0.1.3.0. Validation, upgrade, reinstall, uninstall, and final install all exited 0, and the reinstall state was identical. Uninstall removed the owned files, registry entries, shortcut, and **Open with** registrations and restored four direct defaults to absent. Final install left the frozen v0.2.0 executable installed, set four direct defaults to LeanRows, and registered five **Open with** entries. The protected Notepad `.log` choice and `.txt` were unchanged throughout. |
| Installer command contract | The installer intentionally creates no App Paths key. Absolute ProgID and Applications open commands and the Start menu shortcut were verified. |
| Application capture | `site/assets/leanrows-app.png` is 1,180 x 720, 63,395 bytes, and SHA-256 `90DE75F43C8DD66AC4AD11A1EF10749CB78BCF5DFF45CBBDE6B96DF72A582650`. It captures the frozen executable in Light appearance with the regenerated 120-row, six-field, 7,600-byte fixture active and a second synthetic file in another tab. The saved Dark preference was restored afterwards. |
| Cleanup | The aggregate fixture root was removed and residual process count was 0. The live installer cycle left the frozen v0.2.0 installation intentionally present. |

## Memory with several files open

These observations come from a separate harness that launches LeanRows once per
file, as Explorer does, waits 6 s, and sums every process started from the same
executable path. The 0.2.0 column is the frozen executable above; the 0.1.3
column is the published 0.1.3 executable. Five files were opened from the QA
fixtures, two rounds per build; the rounds agreed within 0.05 MiB private.

| Five files open | 0.1.3 | 0.2.0 |
| --- | --- | --- |
| Processes | 5 | 1 |
| Private memory | 14.74 to 14.75 MiB | 3.84 to 3.85 MiB |
| Working set | 88.02 to 88.10 MiB | 18.50 to 18.51 MiB |
| Working set 4 s after minimizing | 88.05 to 88.10 MiB | 0.77 to 0.78 MiB |

With one file open, 0.1.3 measured 3.23 to 3.28 MiB private and 17.98 to 18.03
MiB working set, and 0.2.0 measured 3.28 to 3.30 MiB private and 18.09 to 18.10
MiB working set. On a generated 20,000,001-row, 1,586,666,734-byte CSV indexed
to completion, peak working set was 18.10 to 18.12 MiB for 0.1.3 and 18.15 to
18.18 MiB for 0.2.0, two runs each. These are host-specific observations.

## Published v0.2.0 verification

The public release is anchored to commit
`f39275895d6c0965de0894bb8c5b8381165fd36a` and annotated tag `v0.2.0`.
The clean post-commit receipt at
`artifacts/qa/v0.2.0-post-commit/qa-receipt.json` passed 25/25 checks in
49,973 ms, against the same executable and package hashes as the frozen
candidate. Tagged workflow
[run 35997867462](https://github.com/abooodbah/leanrows/actions/runs/35997867462)
completed with every job green and published the release and Pages site.

| Published evidence field | v0.2.0 result |
| --- | --- |
| Release | [LeanRows v0.2.0](https://github.com/abooodbah/leanrows/releases/tag/v0.2.0) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The downloaded sidecar records ZIP SHA-256 `5F8786D6542B0B362E849D96AA3BF56D7178501A88DA6FA67F4BF253CB2F3BB4`, and the downloaded 311,367-byte ZIP matched it. |
| Public executable | The extracted and installed `leanrows.exe` is 618,496 bytes, reports version `0.2.0.0`, and has SHA-256 `9C187F629F63E92F62ADB81F1CC732A6DA39999773CF3DE9C36F1293085AE169`. |
| Downloaded-package checks | The public assets passed `Test-ReleaseEngineering.ps1`, installer `ValidateOnly`, installation over the frozen v0.2.0 installation, and the native shell smoke including the second-launch forwarding check. The smoke completed in 383 ms with zero residual processes. |
| Installed associations | Four direct per-user defaults point to LeanRows and all five **Open with** registrations are present. The protected Notepad `.log` choice and `.txt` remained unchanged. |
| Installed appearance | The saved Dark preference was retained. |
| Product site | GitHub Pages returned HTTP 200 with `softwareVersion` 0.2.0 and served the v0.2.0 capture with the recorded 63,395 bytes and SHA-256. |

The local frozen executable and package remain identified by
`D0D24FCA9730BE6C7A0E1385AAB5CB6F08C8D495A595FC32E4066F583BC88A8D`
and
`912AB4ACF7BCBEC30EBAA593CEA19ED8C07DA343B3A2112A71BD1E88E556504E`,
respectively. They are local evidence and are not the public download hashes.
The public executable and package identities are the values in the table
above.

This status update is a post-release documentation change on `main`; it is
not part of the `v0.2.0` tag.

## Historical v0.1.3 local evidence

The authoritative aggregate receipt is
`artifacts/qa/v0.1.3-final-frozen-pass/qa-receipt.json`. It passed 25/25
checks with 0 failures in 38,863 ms.

| Frozen evidence field | v0.1.3 local value |
| --- | --- |
| Source identity | This receipt applies to the pre-commit frozen worktree and local executable identified below. Release commit `9e4d99cc1760feed1882eaef8b56164b4a02274f` and tag `v0.1.3` are verified separately in the published-release section. |
| Executable | 546,816 bytes; SHA-256 `F8394AC84BFDD1E4857AF087B509088B5586172048A499E761DF0D5701F8A7A1`. |
| Source and build gates | Formatting passed; workspace all-target locked tests passed 143/143; strict Clippy passed; release app and spike builds passed; shell smoke, document smokes, and release engineering passed. |
| Aggregate result | 25/25 checks passed, 0 failed, in 38,863 ms. |
| Cold process tree | Peak 2,514,944 private bytes and 17,661,952 working-set bytes across 3 samples; input-idle startup attestation took 105 ms. Commit bytes were not observed. |
| Document process tree | Peak 3,321,856 private bytes and 18,702,336 working-set bytes across 3 samples; startup attestation took 163 ms. Commit bytes were not observed. |
| Sparse logical scale | The 1 GiB and 10 GiB sparse fixtures each reported 131,072 allocated bytes and returned 128-row first viewports in 340 ms and 262 ms. These are sparse-file observations, not equivalent full-I/O measurements. |
| Deterministic seeks | 24/24 seeks passed across 3 fixtures with seed `20260809`. |
| Network observation | Five polling samples observed TCP = 0 and UDP = 0, with a maximum 1,322 ms sample-start gap and maximum process-tree size of 1. A native seek moved the top index from 0 to 998 for target row 1,024. Reload produced durable reset evidence at top index 0 and repopulated 128 rows; source integrity, clean close, and zero-residual-process checks passed. |
| Unsigned package | ZIP SHA-256 `BCD32B49FEA25E4079782403AF03366AC1C38DB1DD907B6B9920503DD396A8A3`; installer static, `ValidateOnly`, package, checksum, and release-engineering checks passed. The aggregate run did not change the persistent installation. |
| Live installer lifecycle | An installed v0.1.2 baseline was upgraded. v0.1.3 install, reinstall, uninstall, and final install all exited 0; reinstall state was identical. Uninstall removed owned files, registry entries, shortcut, and **Open with** registrations, and restored four direct defaults to absent. Final install left the exact v0.1.3 executable installed, set four direct defaults to LeanRows, and registered five **Open with** entries. The protected Notepad `.log` choice was preserved throughout. |
| Installer command contract | The installer intentionally creates no App Paths key. Absolute ProgID and Applications open commands and the Start menu shortcut were verified. |
| Application capture | `site/assets/leanrows-app.png` is 1,180 x 720, 67,555 bytes, and SHA-256 `40B5C9B9358FAC0A0882005333876255F551997D8EBB84C8A050F3DE8284C011`. It captures the exact frozen executable in Light appearance with the synthetic 120-row, six-field fixture. |
| Cleanup | The aggregate fixture root was removed and residual process count was 0. The live installer cycle left the final v0.1.3 installation intentionally present, with no process or temporary residue. |

Two earlier fail-closed receipts remain preserved. They exposed a race in the
network observer's requirement to capture a transient empty viewport during
reload. The harness now checks durable reset evidence instead: the top index
returned to 0 and the viewport repopulated to 128 rows. The authoritative final
receipt passed that condition. This correction does not relabel either earlier
receipt as a pass.

The network result is polling-bounded rather than an ETW event trace or packet
capture. It cannot exclude activity between samples.

## Published v0.1.3 verification

The public release is anchored to commit
`9e4d99cc1760feed1882eaef8b56164b4a02274f` and annotated tag `v0.1.3`.
The clean post-commit receipt at
`artifacts/qa/v0.1.3-post-commit/qa-receipt.json` passed 25/25 checks. Tagged
workflow
[run 31355194118](https://github.com/abooodbah/leanrows/actions/runs/31355194118)
completed with every job green and published the release and Pages site.

| Published evidence field | v0.1.3 result |
| --- | --- |
| Release | [LeanRows v0.1.3](https://github.com/abooodbah/leanrows/releases/tag/v0.1.3) contains exactly the unsigned Windows x64 ZIP and its checksum sidecar. |
| Public package | The downloaded sidecar records ZIP SHA-256 `9BC275C6D4784637C5ED63174A580B1DA5401ABC5A024A4B76DED205AEFFB0B7`, and the downloaded ZIP matched it. |
| Public executable | The extracted and installed `leanrows.exe` is 546,816 bytes, reports version `0.1.3.0`, and has SHA-256 `79DD102A9A8BDC9A0A591893F1FC10BC1A7EF8BDBF33F453E5A6DBE2FE1ACB0B`. |
| Downloaded-package checks | The public assets passed `Test-ReleaseEngineering.ps1`, installer `ValidateOnly`, installation, and the native shell smoke. The smoke completed in 182 ms with zero residual processes. |
| Installed associations | Four direct per-user defaults point to LeanRows and all five **Open with** registrations are present. The protected Notepad `.log` choice remained unchanged. |
| Installed appearance | The installed application retained System appearance. |
| Product site | GitHub Pages deployed successfully and returned HTTP 200 with the v0.1.3 application capture. |

The local frozen executable and package remain identified by
`F8394AC84BFDD1E4857AF087B509088B5586172048A499E761DF0D5701F8A7A1`
and
`BCD32B49FEA25E4079782403AF03366AC1C38DB1DD907B6B9920503DD396A8A3`,
respectively. They are local evidence and are not the public download hashes.
The public executable and package identities are the values in the table
above.

This status update is a post-release documentation change on `main`; it is
not part of the `v0.1.3` tag.

## Historical v0.1.2 local qualification

The table below preserves the pre-tag v0.1.2 local observations already
recorded by the project. These values belong only to that candidate and do not
qualify v0.1.3. Public v0.1.2 artifact identity is established by the checksum
sidecar attached to its GitHub release.

| Historical evidence field | v0.1.2 local value |
| --- | --- |
| Aggregate gate result | 25/25 passed in `artifacts/qa/v0.1.2-final-local/qa-receipt.json`; the post-commit harness wrote `artifacts/qa/v0.1.2-post-commit/qa-receipt.json`. |
| Local frozen binary and unsigned package | `leanrows.exe`: 527,872 bytes, SHA-256 `8c8fd33435b1b8e6e443e4b3198382f90fe44f69ad0bb051104424dc3fd29c9f`. Local ZIP: SHA-256 `b0e4425793ba6bfbcaecba97763500c70d9dcf74a5a42610b17126e0d402d67f`. |
| Cold and document-open process-tree memory | Cold peak: 2,363,392 private bytes and 15,458,304 working-set bytes. Document-open peak: 3,137,536 private bytes and 16,457,728 working-set bytes. Commit bytes were not observed. |
| Deterministic seek and sparse logical scale | 24/24 seeks passed. First viewport: 170 ms for the 1 GiB sparse fixture and 182 ms for the 10 GiB sparse fixture; each reported 131,072 allocated bytes. These are host-specific sparse-file observations, not equivalent full-I/O measurements. |
| Disposable installer cycle | Install and reinstall hashes matched; uninstall removed the executable and LeanRows direct defaults; the final reinstall hash matched. `.csv`, `.tsv`, `.jsonl`, and `.ndjson` were direct defaults, while the protected `.log` `UserChoice` was preserved. |
| Local network observation | Six polling samples observed TCP = 0 and UDP = 0, with a maximum sample-start gap of 1,541 ms. Open, seek, reload, close, source-integrity, and cleanup checks passed. |
| Cleanup | Cleanup was `true`; residual process count was 0. |

Separate v0.1.2 source-quality commands also recorded formatting, 133 workspace
tests, strict Clippy, a release build, and product-site validation as passing.
These results were outside the 25-check aggregate receipt. The network result
was polling-bounded rather than an ETW trace or packet capture, so it could not
exclude activity between samples.

## Historical v0.1.1 local-candidate evidence

The earlier v0.1.1 aggregate run passed 25/25 checks. It completed 24/24
deterministic seeks and recorded first viewports of 172 ms and 173 ms for
structurally verified 1 GiB and 10 GiB sparse fixtures. Those host-specific
observations are not universal performance claims and are not evidence for
v0.1.3.

Its disposable installer cycle verified all five **Open with** registrations,
direct defaults for four unprotected extensions, restoration of a prior
`.csv` handler, preservation of later user choices, and zero LeanRows-owned
residue. Its six-sample polling-bounded network run observed no TCP or UDP
endpoints and left no residual process.

## Explicitly unclaimed extended evidence

The 0.3.0 repository does not claim completion of:

- a 24 CPU-hour fuzzing campaign;
- 100,000 oracle-backed random seeks;
- complete scans of real, non-sparse 10 GiB or 100 GiB corpora;
- third-party comparative performance leadership;
- Authenticode signing;
- comprehensive manual screen-reader certification; or
- macOS, Linux, ARM64, or x86 release support.

These items remain in the extended assurance program described in
[Acceptance](ACCEPTANCE.md). Their absence does not become a hidden pass.

## Claim discipline

Current descriptions may state the implemented mechanisms and verified results
above: progressive viewports, fixed-capacity indexing, bounded previews,
snapshot integrity, tabs in one window, the responsive native shell, inline
literal search, the owner-data grid, System/Light/Dark appearance, System
resolution from the active Windows app theme, high-contrast system colors,
the flat native progress rule, and read-only `.xlsx` workbooks shown one
worksheet at a time. Numeric performance, whole-process memory, package identity,
installer outcomes, network observations, and binary outcomes must remain tied
to their recorded receipts and exact artifact identities. In particular, the
local frozen hashes and tagged public hashes describe different artifacts and
must not be interchanged.
