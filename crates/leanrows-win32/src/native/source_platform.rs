use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use leanrows_core::SourceFingerprint;
use leanrows_shell::document_engine::DocumentEngineError;
use leanrows_shell::platform::PlatformHooks;

#[derive(Debug, Default)]
pub(super) struct WindowsPlatform;

impl PlatformHooks for WindowsPlatform {
    fn free_disk_bytes(&self, directory: &Path) -> io::Result<u64> {
        super::free_disk_bytes(directory)
    }

    fn ensure_local_volume(&self, path: &Path) -> Result<(), DocumentEngineError> {
        windows_volume::ensure_local(path)
    }

    fn capture_handle_fingerprint(&self, file: &File) -> io::Result<Option<SourceFingerprint>> {
        windows_integrity::capture(file).map(Some)
    }
}

pub(super) fn windows_platform() -> Arc<dyn PlatformHooks> {
    static WINDOWS: OnceLock<Arc<dyn PlatformHooks>> = OnceLock::new();
    Arc::clone(WINDOWS.get_or_init(|| Arc::new(WindowsPlatform)))
}

mod windows_integrity {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    use leanrows_core::{SourceFingerprint, SourceIdentity, SourceRevision};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };

    pub(super) fn capture(file: &File) -> io::Result<SourceFingerprint> {
        let handle = HANDLE(file.as_raw_handle());
        let mut legacy = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: handle is borrowed from a live File, and legacy is writable
        // for the exact structure expected by the synchronous API.
        unsafe { GetFileInformationByHandle(handle, &raw mut legacy) }.map_err(windows_error)?;

        let mut basic = FILE_BASIC_INFO::default();
        let basic_size =
            u32::try_from(std::mem::size_of::<FILE_BASIC_INFO>()).map_err(io::Error::other)?;
        // SAFETY: handle remains live; basic points to a correctly sized,
        // writable FILE_BASIC_INFO for the duration of the synchronous call.
        unsafe {
            GetFileInformationByHandleEx(handle, FileBasicInfo, (&raw mut basic).cast(), basic_size)
        }
        .map_err(windows_error)?;

        let volume = u128::from(legacy.dwVolumeSerialNumber);
        let file_index =
            (u128::from(legacy.nFileIndexHigh) << 32) | u128::from(legacy.nFileIndexLow);
        let size = (u64::from(legacy.nFileSizeHigh) << 32) | u64::from(legacy.nFileSizeLow);
        let creation_time = u128::from(basic.CreationTime.cast_unsigned());
        let last_write_time = u128::from(basic.LastWriteTime.cast_unsigned());
        let change_time = u128::from(basic.ChangeTime.cast_unsigned());
        let attributes = u128::from(basic.FileAttributes);

        Ok(SourceFingerprint::with_evidence(
            size,
            Some(SourceIdentity::new(volume, file_index)),
            Some(SourceRevision::new(
                (creation_time << 64) | last_write_time,
                (change_time << 32) | attributes,
            )),
        ))
    }

    fn windows_error(error: windows::core::Error) -> io::Error {
        io::Error::other(error)
    }
}

mod windows_volume {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use leanrows_shell::document_engine::DocumentEngineError;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
    use windows::Win32::System::WindowsProgramming::{
        DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_UNKNOWN,
    };
    use windows::core::PCWSTR;

    const MAX_WINDOWS_PATH_UNITS: usize = 32_767;

    pub(super) fn ensure_local(path: &Path) -> Result<(), DocumentEngineError> {
        let input_length = path.as_os_str().encode_wide().count();
        if input_length >= MAX_WINDOWS_PATH_UNITS {
            return Err(DocumentEngineError::PathTooLong);
        }
        let mut input = Vec::new();
        input
            .try_reserve_exact(input_length + 1)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        input.extend(path.as_os_str().encode_wide());
        input.push(0);

        let mut root = Vec::new();
        root.try_reserve_exact(MAX_WINDOWS_PATH_UNITS)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        root.resize(MAX_WINDOWS_PATH_UNITS, 0);
        // SAFETY: input is NUL-terminated, root is writable for its length, and
        // both buffers remain alive for the synchronous call.
        unsafe { GetVolumePathNameW(PCWSTR(input.as_ptr()), &mut root) }
            .map_err(|_| DocumentEngineError::VolumeQueryFailed)?;
        // SAFETY: success above writes a NUL-terminated root into root.
        let drive_type = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
        match drive_type {
            DRIVE_REMOTE => Err(DocumentEngineError::RemotePathUnsupported),
            DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => Err(DocumentEngineError::UnsupportedVolume),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::{self, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use leanrows_core::{CancellationToken, SourceChange};
    use leanrows_shell::document_engine::{
        CellEncoding, DocumentEngine, DocumentEngineError, OpenChoices, UiRowSnapshot,
    };

    use super::windows_platform;

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct TempFile {
        path: PathBuf,
    }

    impl TempFile {
        fn new(bytes: &[u8]) -> io::Result<Self> {
            let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "leanrows-win32-platform-{}-{seq}.log",
                std::process::id()
            ));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            file.write_all(bytes)?;
            Ok(Self { path })
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn cell_text(
        snapshot: &UiRowSnapshot,
        row: u64,
        col: usize,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let units = snapshot
            .cell(row, col)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing cell"))?;
        let payload = units
            .strip_suffix(&[0])
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing NUL"))?;
        Ok(String::from_utf16(payload)?)
    }

    #[test]
    fn atomic_replacement_is_detected_by_file_identity_and_poisoned()
    -> Result<(), Box<dyn std::error::Error>> {
        let original = TempFile::new(b"old-one\nold-two\n")?;
        let replacement = TempFile::new(b"new-one\nnew-two\n")?;
        let token = CancellationToken::new();
        let (engine, first) = DocumentEngine::open_sheet_with_options(
            &original.path,
            OpenChoices::default(),
            CellEncoding::Utf16,
            windows_platform(),
            &token,
            token.snapshot(),
        )?
        .into_parts();
        assert_eq!(cell_text(&first, 0, 1)?, "old-one");

        fs::remove_file(&original.path)?;
        fs::rename(&replacement.path, &original.path)?;

        match engine.snapshot(0, &token, token.snapshot()) {
            Err(DocumentEngineError::SourceChanged {
                change: SourceChange::IdentityChanged,
                ..
            }) => {}
            Err(error) => return Err(format!("unexpected replacement error: {error}").into()),
            Ok(_) => return Err("atomic replacement was not detected".into()),
        }
        assert!(matches!(
            engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceIntegrityLost)
        ));
        Ok(())
    }

    #[test]
    fn windows_platform_hooks_validate_temp_volume_and_free_space()
    -> Result<(), Box<dyn std::error::Error>> {
        let platform = windows_platform();
        let temp = std::env::temp_dir();
        platform.ensure_local_volume(&temp)?;
        let free = platform.free_disk_bytes(&temp)?;
        assert!(free > 0 && free < u64::MAX);
        Ok(())
    }
}
