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
}
