#![deny(unsafe_code)]

//! Unix and Linux OS shims kept outside `#![forbid(unsafe_code)]` workspace crates.

use std::io;
use std::path::Path;

/// Queries filesystem bytes available to unprivileged callers (`f_bavail`)
/// on Unix targets using `libc::statvfs`.
///
/// # Errors
/// Returns an I/O error if `path` contains an interior NUL byte or `statvfs` fails,
/// or `io::ErrorKind::Unsupported` off Unix targets.
pub fn free_disk_bytes(path: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    {
        unix_free_disk_bytes(path)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Unix statvfs free-space lookup is unavailable on this target",
        ))
    }
}

#[cfg(any(unix, test))]
const fn available_bytes(bavail: u64, frsize: u64, bsize: u64) -> u64 {
    let unit = if frsize > 0 { frsize } else { bsize };
    bavail.saturating_mul(unit)
}

#[cfg(unix)]
fn unix_free_disk_bytes(path: &Path) -> io::Result<u64> {
    use std::ffi::CString;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory path contains an interior NUL byte",
        )
    })?;
    let mut stats = MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c_path` is a valid NUL-terminated path and `stats` points to
    // writable `libc::statvfs` storage for the synchronous syscall.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), stats.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `libc::statvfs` returned `0`, leaving `stats` initialized.
    #[allow(unsafe_code)]
    let stats = unsafe { stats.assume_init() };
    #[allow(
        clippy::useless_conversion,
        reason = "statvfs integer widths differ across Unix targets (e.g., u32 vs u64)"
    )]
    Ok(available_bytes(
        u64::from(stats.f_bavail),
        u64::from(stats.f_frsize),
        u64::from(stats.f_bsize),
    ))
}

#[cfg(test)]
mod tests {
    use super::available_bytes;

    #[test]
    fn available_bytes_prefers_frsize_falls_back_to_bsize_and_saturates() {
        assert_eq!(available_bytes(1_024, 4_096, 8_192), 4_194_304);
        assert_eq!(available_bytes(500, 0, 4_096), 2_048_000);
        assert_eq!(available_bytes(u64::MAX, 4_096, 4_096), u64::MAX);
    }

    #[cfg(unix)]
    #[test]
    fn real_statvfs_returns_bounded_bytes_and_fails_on_invalid_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::ffi::OsStr;
        use std::io;
        use std::os::unix::ffi::OsStrExt;
        use std::path::Path;

        use super::free_disk_bytes;

        let temp = std::env::temp_dir();
        let free = free_disk_bytes(&temp)?;
        assert!(free > 0 && free < u64::MAX, "unexpected free bytes: {free}");

        let missing = temp.join(format!("leanrows-statvfs-missing-{}", std::process::id()));
        let missing_err = free_disk_bytes(&missing)
            .err()
            .ok_or("expected missing directory to fail statvfs")?;
        assert_eq!(missing_err.kind(), io::ErrorKind::NotFound);

        let nul_path = Path::new(OsStr::from_bytes(b"/tmp/leanrows\0bad"));
        let nul_err = free_disk_bytes(nul_path)
            .err()
            .ok_or("expected interior NUL path to fail")?;
        assert_eq!(nul_err.kind(), io::ErrorKind::InvalidInput);
        Ok(())
    }

    #[test]
    fn network_mount_classification_rejects_remote_fs_and_accepts_local_fs()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::io;

        for remote_magic in [
            0x6969_u64,      // NFS_SUPER_MAGIC
            0x517B_u64,      // SMB_SUPER_MAGIC
            0xFE53_4D42_u64, // SMB2_SUPER_MAGIC
            0xFF53_4D42_u64, // CIFS_MAGIC_NUMBER
            0x7375_7245_u64, // CODA_SUPER_MAGIC
            0x564C_u64,      // NCP_SUPER_MAGIC
            0x5346_414F_u64, // AFS_SUPER_MAGIC
            0x6B41_4653_u64, // OPENAFS_SUPER_MAGIC
            0x00C3_6400_u64, // CEPH_SUPER_MAGIC
            0x0BD0_0BD0_u64, // LUSTRE_SUPER_MAGIC
            0x4750_4653_u64, // GPFS_SUPER_MAGIC
            0x2003_0528_u64, // ORANGEFS_SUPER_MAGIC
            0xAAD7_AAEA_u64, // PANFS_SUPER_MAGIC
        ] {
            let err = super::classify_linux_fs_type(remote_magic)
                .err()
                .ok_or("expected remote Linux fs magic to be refused")?;
            assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        }

        for local_magic in [
            0xEF53_u64,      // EXT4_SUPER_MAGIC
            0x0102_1994_u64, // TMPFS_MAGIC
            0x5846_5342_u64, // XFS_SUPER_MAGIC
            0x9123_683E_u64, // BTRFS_SUPER_MAGIC
            0x794C_7630_u64, // OVERLAYFS_SUPER_MAGIC
            0x6573_5546_u64, // FUSE_SUPER_MAGIC (AppImage / local NTFS)
        ] {
            super::classify_linux_fs_type(local_magic)?;
        }

        const MNT_LOCAL_FLAG: u64 = 0x0000_1000;
        super::classify_bsd_mount_flags(MNT_LOCAL_FLAG, MNT_LOCAL_FLAG)?;
        let remote_bsd = super::classify_bsd_mount_flags(0, MNT_LOCAL_FLAG)
            .err()
            .ok_or("expected BSD mount without MNT_LOCAL to be refused")?;
        assert_eq!(remote_bsd.kind(), io::ErrorKind::Unsupported);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn real_statfs_accepts_temp_dir_and_missing_leaf_on_local_mount()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::ffi::OsStr;
        use std::io;
        use std::os::unix::ffi::OsStrExt;
        use std::path::Path;

        use super::ensure_local_volume;

        let temp = std::env::temp_dir();
        ensure_local_volume(&temp)?;
        ensure_local_volume(&temp.join(format!("leanrows-missing-leaf-{}", std::process::id())))?;

        let nul_path = Path::new(OsStr::from_bytes(b"/tmp/leanrows\0bad"));
        let nul_err = ensure_local_volume(nul_path)
            .err()
            .ok_or("expected interior NUL path to fail")?;
        assert_eq!(nul_err.kind(), io::ErrorKind::InvalidInput);
        Ok(())
    }
}
