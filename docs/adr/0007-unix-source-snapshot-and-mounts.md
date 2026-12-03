# ADR 0007: Source snapshots and network mounts on Unix

- **Status:** Accepted
- **Date:** 2026-12-02

## Context

On Windows, LeanRows opens every source file with share mode `FILE_SHARE_READ | FILE_SHARE_DELETE` and without `FILE_SHARE_WRITE`. Another program cannot append to, truncate, or overwrite an open file in place, and any atomic replacement or rename is detected through `GetFileInformationByHandle` and `GetFileInformationByHandleEx`. Windows also checks `GetVolumePathNameW` and `GetDriveTypeW` before opening a path and again after canonicalization so files on remote shares (`DRIVE_REMOTE`) are refused.

On Unix, POSIX read-only `open(2)` descriptors do not block concurrent writers: another process can append, truncate, overwrite bytes in place, or replace a directory entry atomically with `rename(2)` while LeanRows retains an open file descriptor. Meanwhile, `PortablePlatform::ensure_local_volume` defaulted to `Ok(())`, allowing paths on network mounts without refusal.

## Decision

1. **Fingerprint verification and reload-on-change on Unix:**
   LeanRows keeps a read-only open file descriptor (`leanrows_core::FileSource`) and captures a `SourceFingerprint` combining:
   - byte length (`len`);
   - device and inode identity (`st_dev`, `st_ino`);
   - modification and status-change timestamps at nanosecond resolution (`mtime`, `mtime_nsec`, `ctime`, `ctime_nsec`).

   Every bounded scan quantum, viewport read, sort verification step, and Find search quantum validates both the path currently named in the directory (`FileSource::fingerprint_path`) and the retained file descriptor (`SourceFingerprint::capture`). Checking the path entry before the retained handle's revision ensures POSIX `rename(2)` `st_nlink` `ctime` bumps on an unlinked inode never mask `IdentityChanged` as `RevisionChanged`. In-place appends, truncations, or writes change size or timestamps (`Grew` / `Shrank` / `RevisionChanged`); atomic replacement changes `(st_dev, st_ino)` (`IdentityChanged`). Whenever a mismatch or missing identity is observed, `DocumentEngine` marks integrity as failed (`SourceChanged` followed by `SourceIntegrityLost`), stops background indexing and search hit publication immediately, and asks the reader to reload the file instead of trying to block concurrent writers.

2. **Network-mount refusal on Unix:**
   Before resolving symlinks and again after canonicalization, `PortablePlatform::ensure_local_volume` calls `leanrows_linux_bootstrap::ensure_local_volume` (`libc::statfs`) and refuses remote filesystems with `DocumentEngineError::RemotePathUnsupported`:
   - If the target leaf path does not exist yet (`ENOENT`), ancestor directories are walked until an existing directory answers `statfs`, so missing paths inside remote mounts are refused while missing paths under local directories still report `NotFound` during file inspection.
   - On Linux (`target_os = "linux"` and `"android"`), `statfs.f_type` is checked against known kernel network and cluster filesystem magic constants (`NFS` `0x6969`, `SMB` `0x517b`, `SMB2` `0xfe534d42`, `CIFS` `0xff534d42`, `CODA` `0x73757245`, `NCP` `0x564c`, `AFS` `0x5346414f`, `OPENAFS` `0x6b414653`, `CEPH` `0x00c36400`, `LUSTRE` `0x0bd00bd0`, `GPFS` `0x47504653`, `ORANGEFS` `0x20030528`, `PANFS` `0xaad7aaea`). Generic `FUSE` is not blacklisted because local tools such as AppImage mounts, desktop portals, and local NTFS drivers use FUSE.
   - On macOS and BSD targets with `f_flags`, mounts without `MNT_LOCAL` (`0x1000`) are treated as remote (`RemotePathUnsupported`).
   - Unexpected non-missing `statfs` errors map to `DocumentEngineError::VolumeQueryFailed`.

## Consequences

- Windows share-mode guarantees and Win32 tests remain unchanged.
- On Unix, concurrent writers are not blocked by the OS; instead, LeanRows detects in-place modifications and atomic replacements fail-closed and prompts for a reload.
- Network filesystem reads remain disabled on Unix for the same predictability, latency, and snapshot-consistency reasons as on Windows.
- Safe wrappers isolate all `libc::statfs` calls inside `crates/leanrows-linux-bootstrap` (`#![deny(unsafe_code)]`), keeping `leanrows-core` and `leanrows-shell` under `#![forbid(unsafe_code)]`.

## Validation

- Unit tests inject filesystem type magic numbers and BSD mount flags to verify refusal without requiring a live remote mount on CI runners, and verify `statfs` accepts runner temporary directories and missing paths inside them.
- Unix twins in `crates/leanrows-shell/src/document_engine.rs` verify detection and handle poisoning across in-place append, truncate, same-size rewrite, mid-scan append, and atomic `rename(2)` replacement.
- `atomic_source_rotation_cannot_publish_a_match_from_stale_path_identity` in `crates/leanrows-shell/src/worker.rs` verifies search cancellation without hit publication on Unix as well as Windows.
