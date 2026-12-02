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

/// Default portable platform hooks without OS-specific FFI.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortablePlatform;

impl PlatformHooks for PortablePlatform {
    #[cfg(unix)]
    fn free_disk_bytes(&self, directory: &Path) -> io::Result<u64> {
        leanrows_linux_bootstrap::free_disk_bytes(directory)
    }
}

/// Returns a shared instance of [`PortablePlatform`].
#[must_use]
pub fn portable_platform() -> Arc<dyn PlatformHooks> {
    static PORTABLE: OnceLock<Arc<dyn PlatformHooks>> = OnceLock::new();
    Arc::clone(PORTABLE.get_or_init(|| Arc::new(PortablePlatform)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::portable_platform;

    #[test]
    fn unix_portable_platform_reports_bounded_free_disk_bytes()
    -> Result<(), Box<dyn std::error::Error>> {
        let free = portable_platform().free_disk_bytes(&std::env::temp_dir())?;
        assert!(free > 0 && free < u64::MAX, "unexpected free bytes: {free}");
        Ok(())
    }
}
