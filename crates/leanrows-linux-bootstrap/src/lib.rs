#![deny(unsafe_code)]

//! Unix and Linux OS shims kept outside `#![forbid(unsafe_code)]` workspace crates:
//! free disk space, the network-mount check, the pre-GTK renderer choice and
//! heap trimming.

use std::io;
use std::path::Path;

mod heap;
mod renderer;

pub use heap::trim_heap;
pub use renderer::{
    GPU_FLAG, RendererDecision, RendererMode, RendererPolicy, configure_pre_gtk_env,
};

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

/// Validates that `path` resides on a local filesystem on Unix targets.
///
/// Missing leaf names walk ancestor directories so missing paths inside a
/// local directory pass volume checks and fail later during file inspection,
/// while paths inside remote mounts are refused upfront.
///
/// # Errors
/// Returns [`io::ErrorKind::Unsupported`] when `path` sits on a network or
/// non-local mount (or off Unix targets), [`io::ErrorKind::InvalidInput`] for
/// interior NUL bytes, or the underlying `statfs` error.
pub fn ensure_local_volume(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        unix_ensure_local_volume(path)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Unix statfs locality check is unavailable on this target",
        ))
    }
}

/// Returns whether a Linux kernel `statfs::f_type` magic number identifies a
/// network or cluster filesystem.
#[must_use]
pub const fn is_linux_network_fs_type(fs_type: u64) -> bool {
    matches!(
        fs_type,
        0x6969          // NFS_SUPER_MAGIC
        | 0x517B        // SMB_SUPER_MAGIC
        | 0xFE53_4D42   // SMB2_SUPER_MAGIC
        | 0xFF53_4D42   // CIFS_MAGIC_NUMBER
        | 0x7375_7245   // CODA_SUPER_MAGIC
        | 0x564C        // NCP_SUPER_MAGIC
        | 0x5346_414F   // AFS_SUPER_MAGIC
        | 0x6B41_4653   // OPENAFS_SUPER_MAGIC
        | 0x00C3_6400   // CEPH_SUPER_MAGIC
        | 0x0BD0_0BD0   // LUSTRE_SUPER_MAGIC
        | 0x4750_4653   // GPFS_SUPER_MAGIC
        | 0x2003_0528   // ORANGEFS_SUPER_MAGIC
        | 0xAAD7_AAEA // PANFS_SUPER_MAGIC
    )
}

/// Classifies a Linux `statfs::f_type` value into local (`Ok`) or remote
/// (`Err(Unsupported)`).
///
/// # Errors
/// Returns [`io::ErrorKind::Unsupported`] for network filesystem magic values.
pub fn classify_linux_fs_type(fs_type: u64) -> io::Result<()> {
    if is_linux_network_fs_type(fs_type) {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "network filesystems are unsupported on Linux",
        ))
    } else {
        Ok(())
    }
}

/// Classifies BSD/macOS `statfs::f_flags` against `MNT_LOCAL`.
///
/// # Errors
/// Returns [`io::ErrorKind::Unsupported`] when `mnt_local_flag` is absent.
pub fn classify_bsd_mount_flags(flags: u64, mnt_local_flag: u64) -> io::Result<()> {
    if flags & mnt_local_flag == 0 {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "non-local or network mounts are unsupported on Unix",
        ))
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn unix_ensure_local_volume(path: &Path) -> io::Result<()> {
    ensure_local_volume_with(path, statfs_path)
}

/// Runs `statfs(2)` on one NUL-terminated path.
#[cfg(unix)]
fn statfs_path(path: &std::ffi::CStr) -> io::Result<libc::statfs> {
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `path` is NUL-terminated and `stats` points to writable
    // `libc::statfs` storage for the synchronous syscall.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::statfs(path.as_ptr(), stats.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `libc::statfs` returned `0`, leaving `stats` initialized.
    #[allow(unsafe_code)]
    let stats = unsafe { stats.assume_init() };
    Ok(stats)
}

/// Asks `query` (a `statfs` call) about `path`, or about its nearest existing
/// ancestor when `path` does not exist yet, and classifies that file system.
/// The real caller passes [`statfs_path`]; tests answer with a type of their own.
#[cfg(unix)]
fn ensure_local_volume_with<F>(path: &Path, mut query: F) -> io::Result<()>
where
    F: FnMut(&std::ffi::CStr) -> io::Result<libc::statfs>,
{
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let mut probe = path;
    let mut tried_dot = false;
    loop {
        let c_path = CString::new(probe.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "path contains an interior NUL byte",
            )
        })?;
        let error = match query(&c_path) {
            Ok(stats) => return check_statfs_local(&stats),
            Err(error) => error,
        };
        if error.kind() != io::ErrorKind::NotFound {
            return Err(error);
        }
        if let Some(parent) = probe.parent() {
            if !parent.as_os_str().is_empty() {
                probe = parent;
                continue;
            }
            if !tried_dot {
                tried_dot = true;
                probe = Path::new(".");
                continue;
            }
        }
        return Err(error);
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
trait FsTypeBits {
    fn into_u64(self) -> u64;
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(dead_code)]
impl FsTypeBits for i32 {
    fn into_u64(self) -> u64 {
        u64::from(self.cast_unsigned())
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(dead_code)]
impl FsTypeBits for i64 {
    fn into_u64(self) -> u64 {
        self.cast_unsigned()
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(dead_code)]
impl FsTypeBits for u32 {
    fn into_u64(self) -> u64 {
        u64::from(self)
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(dead_code)]
impl FsTypeBits for u64 {
    fn into_u64(self) -> u64 {
        self
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn check_statfs_local(stats: &libc::statfs) -> io::Result<()> {
    classify_linux_fs_type(FsTypeBits::into_u64(stats.f_type))
}

#[cfg(any(target_vendor = "apple", target_os = "openbsd"))]
fn check_statfs_local(stats: &libc::statfs) -> io::Result<()> {
    classify_bsd_mount_flags(
        u64::from(stats.f_flags),
        u64::from(libc::MNT_LOCAL.cast_unsigned()),
    )
}

#[cfg(target_os = "freebsd")]
fn check_statfs_local(stats: &libc::statfs) -> io::Result<()> {
    classify_bsd_mount_flags(stats.f_flags, libc::MNT_LOCAL)
}

#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
    ))
))]
fn check_statfs_local(_stats: &libc::statfs) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "filesystem locality check is unavailable on this Unix target",
    ))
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

        const MNT_LOCAL_FLAG: u64 = 0x0000_1000;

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

    /// A `statfs` answer naming a network file system (`remote`) or a local one.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[allow(unsafe_code)]
    fn statfs_answer(remote: bool) -> libc::statfs {
        // SAFETY: `libc::statfs` holds only integers and integer arrays, so
        // all-zero bytes are a valid value.
        let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
        #[cfg(target_os = "linux")]
        {
            // NFS_SUPER_MAGIC, or EXT4_SUPER_MAGIC.
            stats.f_type = if remote { 0x6969 } else { 0xEF53 };
        }
        #[cfg(target_vendor = "apple")]
        {
            stats.f_flags = if remote {
                0
            } else {
                libc::MNT_LOCAL.cast_unsigned()
            };
        }
        stats
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[test]
    fn an_injected_network_file_system_is_refused_through_the_ancestor_walk() {
        use std::ffi::CStr;
        use std::io;
        use std::path::Path;

        let mut asked = Vec::new();
        let refused = super::ensure_local_volume_with(
            Path::new("/mnt/share/data/missing.csv"),
            |path: &CStr| {
                asked.push(path.to_bytes().to_vec());
                if path.to_bytes() == b"/mnt/share" {
                    Ok(statfs_answer(true))
                } else {
                    Err(io::Error::from(io::ErrorKind::NotFound))
                }
            },
        );
        assert_eq!(
            refused.err().map(|error| error.kind()),
            Some(io::ErrorKind::Unsupported)
        );
        assert_eq!(
            asked,
            [
                b"/mnt/share/data/missing.csv".to_vec(),
                b"/mnt/share/data".to_vec(),
                b"/mnt/share".to_vec(),
            ]
        );

        let local = super::ensure_local_volume_with(Path::new("/srv/local.csv"), |_: &CStr| {
            Ok(statfs_answer(false))
        });
        assert!(local.is_ok(), "{local:?}");

        let denied =
            super::ensure_local_volume_with(Path::new("/srv/denied/local.csv"), |_: &CStr| {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            });
        assert_eq!(
            denied.err().map(|error| error.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
    }
}
