use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use leanrows_core::SourceFingerprint;

use crate::document_engine::DocumentEngineError;

/// Platform-specific free-space, local-volume, and file-handle integrity
/// hooks supplied by a native frontend.
pub trait PlatformHooks: Send + Sync {
    /// Returns free bytes available to an unprivileged caller on the volume
    /// containing `directory`.
    ///
    /// # Errors
    /// Returns an I/O error if querying volume capacity fails.
    fn free_disk_bytes(&self, directory: &Path) -> io::Result<u64> {
        let _ = directory;
        Ok(u64::MAX)
    }

    /// Validates that `path` lies on a supported local volume.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when the volume is remote, unknown, or
    /// cannot be queried.
    fn ensure_local_volume(&self, path: &Path) -> Result<(), DocumentEngineError> {
        let _ = path;
        Ok(())
    }

    /// Captures platform handle identity and revision evidence beyond what
    /// `leanrows-core` exposes portably.
    ///
    /// # Errors
    /// Returns an I/O error if inspecting the opened file handle fails.
    fn capture_handle_fingerprint(&self, file: &File) -> io::Result<Option<SourceFingerprint>> {
        let _ = file;
        Ok(None)
    }
}

#[cfg(any(unix, test))]
pub(crate) fn ensure_local_volume_with<F>(path: &Path, probe: F) -> Result<(), DocumentEngineError>
where
    F: FnOnce(&Path) -> io::Result<()>,
{
    match probe(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            Err(DocumentEngineError::RemotePathUnsupported)
        }
        Err(_) => Err(DocumentEngineError::VolumeQueryFailed),
    }
}

/// Default portable platform hooks without OS-specific FFI.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortablePlatform;

impl PlatformHooks for PortablePlatform {
    #[cfg(unix)]
    fn free_disk_bytes(&self, directory: &Path) -> io::Result<u64> {
        leanrows_linux_bootstrap::free_disk_bytes(directory)
    }

    #[cfg(unix)]
    fn ensure_local_volume(&self, path: &Path) -> Result<(), DocumentEngineError> {
        ensure_local_volume_with(path, leanrows_linux_bootstrap::ensure_local_volume)
    }
}

/// Returns a shared instance of [`PortablePlatform`].
#[must_use]
pub fn portable_platform() -> Arc<dyn PlatformHooks> {
    static PORTABLE: OnceLock<Arc<dyn PlatformHooks>> = OnceLock::new();
    Arc::clone(PORTABLE.get_or_init(|| Arc::new(PortablePlatform)))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use crate::document_engine::DocumentEngineError;

    #[test]
    fn volume_error_mapping_translates_remote_mount_and_query_failures() {
        assert!(super::ensure_local_volume_with(Path::new("any"), |_| Ok(())).is_ok());
        assert!(matches!(
            super::ensure_local_volume_with(Path::new("any"), |_| {
                Err(io::Error::new(io::ErrorKind::Unsupported, "remote mount"))
            }),
            Err(DocumentEngineError::RemotePathUnsupported)
        ));
        assert!(matches!(
            super::ensure_local_volume_with(Path::new("any"), |_| {
                Err(io::Error::other("statfs failed"))
            }),
            Err(DocumentEngineError::VolumeQueryFailed)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unix_portable_platform_reports_bounded_free_disk_bytes_and_validates_temp_volume()
    -> Result<(), Box<dyn std::error::Error>> {
        let platform = super::portable_platform();
        let temp = std::env::temp_dir();
        let free = platform.free_disk_bytes(&temp)?;
        assert!(free > 0 && free < u64::MAX, "unexpected free bytes: {free}");
        platform.ensure_local_volume(&temp)?;
        platform.ensure_local_volume(&temp.join("nonexistent-leaf.csv"))?;
        Ok(())
    }

    /// The portable hooks ask `statfs` on Unix instead of accepting every
    /// path: a path below a regular file fails with `ENOTDIR`, not `ENOENT`.
    #[cfg(unix)]
    #[test]
    fn unix_portable_platform_reports_a_failed_statfs_as_a_volume_query_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        let file =
            std::env::temp_dir().join(format!("leanrows-volume-probe-{}.csv", std::process::id()));
        std::fs::write(&file, b"a\n")?;
        let result = super::portable_platform().ensure_local_volume(&file.join("below.csv"));
        let _ = std::fs::remove_file(&file);
        assert!(
            matches!(result, Err(DocumentEngineError::VolumeQueryFailed)),
            "{result:?}"
        );
        Ok(())
    }
}
