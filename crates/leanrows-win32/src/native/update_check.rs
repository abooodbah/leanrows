//! The optional update check's Windows side: where the values are kept,
//! where this copy came from, and the one request, made with `WinHTTP` on a
//! worker thread. `crate::update` decides everything else
//! (docs/update-check.md).
//!
//! `winhttp.dll` is delay-loaded (`crates/leanrows-app/build.rs`), so a
//! launch that does not check never loads it.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, LPARAM, WIN32_ERROR, WPARAM,
};
use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_AUTOLOGON_POLICY,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_QWORD, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RRF_RT_REG_DWORD, RRF_RT_REG_QWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyW, RegGetValueW,
    RegSetValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{PCSTR, PCWSTR, w};

use crate::update::{
    self, InstallSource, LocalEndpoint, Session, Store, StoredValues, UpdateValues, Version,
    WindowsInstall,
};

/// The reader's own settings, beside the theme and the language.
const USER_KEY: &str = "Software\\LeanRows";
/// The test stores (`--update-check-store=NAME`), apart from the reader's.
const TEST_KEY: &str = "Software\\LeanRows-tests\\";

/// The update values in the registry: the reader's key, a test store's, or
/// none when a launch keeps them in memory. Each value is read and written
/// alone.
pub(super) struct RegistryStore {
    key: Option<Vec<u16>>,
}

impl RegistryStore {
    pub(super) fn new(values: UpdateValues, test_store: Option<&str>) -> Self {
        let path = match (values, test_store) {
            (UpdateValues::UserSettings, _) => Some(USER_KEY.to_owned()),
            (UpdateValues::TestStore, Some(name)) => Some(format!("{TEST_KEY}{name}")),
            _ => None,
        };
        Self {
            key: path.map(|path| path.encode_utf16().chain(Some(0)).collect()),
        }
    }

    /// One value into `data`; the status of the read.
    fn get(&self, name: PCWSTR, kind: REG_ROUTINE_FLAGS, data: &mut [u8]) -> (WIN32_ERROR, usize) {
        let Some(key) = &self.key else {
            return (ERROR_FILE_NOT_FOUND, 0);
        };
        let mut bytes = u32::try_from(data.len()).unwrap_or_default();
        // SAFETY: The key path and name are NUL-terminated; the buffer and its
        // length are valid writable storage for this bounded read.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                name,
                kind,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&raw mut bytes),
            )
        };
        (status, usize::try_from(bytes).unwrap_or_default())
    }

    fn set(&self, name: PCWSTR, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
        let Some(key) = &self.key else {
            return false;
        };
        let mut handle = HKEY::default();
        // SAFETY: The key path is NUL-terminated; `handle` is valid output.
        let created =
            unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), &raw mut handle) };
        if created != ERROR_SUCCESS {
            return false;
        }
        // SAFETY: The key is open for writing and `data` is a complete value.
        let saved =
            unsafe { RegSetValueExW(handle, name, None, kind, Some(data)) } == ERROR_SUCCESS;
        // SAFETY: The key was opened above and is closed once.
        let _ = unsafe { RegCloseKey(handle) };
        saved
    }
}

impl Store for RegistryStore {
    /// The check is off unless `UpdateCheck` is 1. A missing key or value
    /// reads as off; any other failure reads as no store, which is off too.
    fn read(&mut self) -> Option<StoredValues> {
        let mut enabled = [0_u8; 4];
        let (status, _) = self.get(w!("UpdateCheck"), RRF_RT_REG_DWORD, &mut enabled);
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return None;
        }
        let mut last = [0_u8; 8];
        let (last_status, _) = self.get(w!("UpdateCheckLast"), RRF_RT_REG_QWORD, &mut last);
        let mut text = [0_u8; 64];
        let (text_status, length) = self.get(w!("UpdateDismissed"), RRF_RT_REG_SZ, &mut text);
        let units: Vec<u16> = text[..length.min(text.len())]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(StoredValues {
            enabled: status == ERROR_SUCCESS && u32::from_le_bytes(enabled) == 1,
            last_check: if last_status == ERROR_SUCCESS {
                i64::try_from(u64::from_le_bytes(last)).unwrap_or_default()
            } else {
                0
            },
            dismissed: (text_status == ERROR_SUCCESS)
                .then(|| update::parse_version(&String::from_utf16_lossy(&units)))
                .flatten(),
        })
    }

    fn write_enabled(&mut self, enabled: bool) -> bool {
        self.set(
            w!("UpdateCheck"),
            REG_DWORD,
            &u32::from(enabled).to_le_bytes(),
        )
    }

    fn write_last_check(&mut self, seconds: i64) -> bool {
        let seconds = u64::try_from(seconds).unwrap_or_default();
        self.set(w!("UpdateCheckLast"), REG_QWORD, &seconds.to_le_bytes())
    }

    fn write_dismissed(&mut self, version: Version) -> bool {
        let data: Vec<u8> = version
            .to_string()
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set(w!("UpdateDismissed"), REG_SZ, &data)
    }
}

/// The test hooks of this launch (`crate::UpdateTestOptions`).
pub(super) struct UpdateCheck {
    pub(super) session: Session,
    pub(super) store: RegistryStore,
    endpoint: Option<LocalEndpoint>,
    now: Option<i64>,
    source: InstallSource,
    probed: bool,
    /// The first table or screen was reported.
    pub(super) first_view: bool,
    /// The request's answer, handed from its thread to the window. The
    /// window message only says that it is ready.
    mailbox: Arc<Mutex<Option<Answer>>>,
}

/// The generation of a request and its body, if it had a 200 answer.
type Answer = (u32, Option<Vec<u8>>);

impl UpdateCheck {
    /// At start-up only the package identity is asked for, to know whether
    /// this is a Store install; the other sources are probed when a notice
    /// is about to show.
    pub(super) fn new(smoke_test: bool, options: &crate::UpdateTestOptions) -> Self {
        let rules = update::rules_for_launch(
            smoke_test,
            options.test_hook,
            options.endpoint.is_some(),
            options.store.is_some(),
        );
        let source = if packaged() {
            InstallSource::Store
        } else {
            InstallSource::Unknown
        };
        let mut store = RegistryStore::new(rules.values, options.store.as_deref());
        let session = Session::new(
            rules,
            update::check_available(source),
            update::current_version(),
            &mut store,
        );
        Self {
            session,
            store,
            endpoint: options.endpoint.clone(),
            now: options.now,
            source,
            probed: false,
            first_view: false,
            mailbox: Arc::new(Mutex::new(None)),
        }
    }

    /// Seconds since 1970, or the test's clock.
    pub(super) fn now(&self) -> i64 {
        self.now.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| {
                    i64::try_from(elapsed.as_secs()).unwrap_or_default()
                })
        })
    }

    /// Starts the request for `generation` on its own thread. The answer
    /// goes into the mailbox, and `message` tells the window.
    pub(super) fn start(&self, window: HWND, message: u32, generation: u32) {
        let mailbox = Arc::clone(&self.mailbox);
        let endpoint = self.endpoint.clone();
        let raw_window = window.0 as usize;
        let _ = std::thread::Builder::new()
            .name("update-check".to_owned())
            .spawn(move || {
                let body = request(endpoint.as_ref());
                if let Ok(mut slot) = mailbox.lock() {
                    *slot = Some((generation, body));
                }
                // SAFETY: A pointer-free message to this process's window;
                // failure after the window closed is ignored.
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(raw_window as *mut c_void)),
                        message,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            });
    }

    /// The answer, if the request has finished.
    pub(super) fn take_answer(&self) -> Option<Answer> {
        self.mailbox.lock().ok()?.take()
    }

    /// The command that updates this copy, when its source is certain.
    pub(super) fn upgrade_command(&mut self) -> Option<&'static str> {
        if !self.probed {
            self.probed = true;
            if self.source != InstallSource::Store {
                self.source = update::classify_windows_install(&windows_install());
            }
        }
        update::upgrade_command(self.source)
    }
}

/// Whether the process has a package identity (a Store install).
fn packaged() -> bool {
    let mut length = 0_u32;
    // SAFETY: A length query with no buffer.
    let result = unsafe { GetCurrentPackageFullName(&raw mut length, None) };
    update::is_packaged_result(result.0)
}

fn environment(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Where this executable is, symbolic links resolved (winget starts a
/// portable app through a link), and the package managers' roots.
fn windows_install() -> WindowsInstall {
    let executable = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .unwrap_or_default();
    let folder = executable.parent().map(std::path::Path::to_path_buf);
    let path = executable.to_string_lossy();
    let path = path.strip_prefix("\\\\?\\").unwrap_or(&path).to_owned();
    let chocolatey_root = environment("ChocolateyInstall");
    let or_default = |name: &str, base: &str| {
        let value = environment(name);
        if value.is_empty() && !environment(base).is_empty() {
            format!("{}\\scoop", environment(base))
        } else {
            value
        }
    };
    WindowsInstall {
        packaged: false,
        chocolatey_package_file: !chocolatey_root.is_empty()
            && std::path::Path::new(&chocolatey_root)
                .join("lib\\leanrows\\leanrows.nupkg")
                .is_file(),
        executable: path,
        local_app_data: environment("LOCALAPPDATA"),
        program_files: environment("ProgramFiles"),
        chocolatey_root,
        scoop_root: or_default("SCOOP", "USERPROFILE"),
        scoop_global_root: or_default("SCOOP_GLOBAL", "ProgramData"),
        scoop_install_file: folder.is_some_and(|folder| folder.join("install.json").is_file()),
    }
}

/// Every `WinHTTP` function the request calls, NUL-terminated.
const WINHTTP_FUNCTIONS: [&[u8]; 11] = [
    b"WinHttpCloseHandle\0",
    b"WinHttpConnect\0",
    b"WinHttpOpen\0",
    b"WinHttpOpenRequest\0",
    b"WinHttpQueryDataAvailable\0",
    b"WinHttpQueryHeaders\0",
    b"WinHttpReadData\0",
    b"WinHttpReceiveResponse\0",
    b"WinHttpSendRequest\0",
    b"WinHttpSetOption\0",
    b"WinHttpSetTimeouts\0",
];

/// `winhttp.dll` is delay-loaded by name. It is loaded here from System32
/// only, so a copy beside the executable is never used, and every function
/// the request calls is looked up, so the delay-load helper finds them all
/// and never raises an exception on the request's thread. The module stays
/// loaded for the process. False means no request.
fn winhttp_loaded() -> bool {
    // SAFETY: A fixed system DLL name with the System32-only search flag.
    let Ok(module) =
        (unsafe { LoadLibraryExW(w!("winhttp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) })
    else {
        return false;
    };
    WINHTTP_FUNCTIONS.iter().all(|name| {
        // SAFETY: The module is loaded and each name is NUL-terminated ASCII.
        unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }.is_some()
    })
}

/// Closes a `WinHTTP` handle when it goes out of scope.
struct Internet(*mut c_void);

impl Drop for Internet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: The handle came from WinHTTP and is closed once.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// One GET: a fixed User-Agent and Accept header, no cookie, no redirect
/// followed, no automatic logon with the user's credentials, and the
/// system's proxy settings. Before each blocking step `WinHTTP`'s time-outs
/// are set to what is left of `update::TIMEOUT_SECONDS` from the start;
/// inside `WinHttpSendRequest`, resolving, connecting and sending each get
/// the time left then, so the thread can run past the deadline, but no
/// answer is read or returned after it. Returns the body of a 200 answer of
/// at most `update::MAXIMUM_RESPONSE_BYTES`, or nothing.
#[allow(
    clippy::too_many_lines,
    reason = "one request reads top to bottom, each step bounded by the deadline"
)]
fn request(endpoint: Option<&LocalEndpoint>) -> Option<Vec<u8>> {
    if !winhttp_loaded() {
        return None;
    }
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(u64::from(update::TIMEOUT_SECONDS));
    // What is left of the deadline for the next step, in milliseconds.
    let remaining = || {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        i32::try_from(left.as_millis()).unwrap_or(i32::MAX)
    };
    let (host, port, path, flags) = match endpoint {
        Some(local) => (
            "127.0.0.1",
            local.port,
            local.path.as_str(),
            WINHTTP_OPEN_REQUEST_FLAGS(0),
        ),
        None => (
            update::HOST,
            INTERNET_DEFAULT_HTTPS_PORT,
            update::PATH,
            WINHTTP_FLAG_SECURE,
        ),
    };
    let (agent, host, path) = (wide(update::USER_AGENT), wide(host), wide(path));
    let accept: Vec<u16> = format!("Accept: {}\r\n", update::ACCEPT)
        .encode_utf16()
        .collect();
    // SAFETY: Every string is NUL-terminated and outlives the calls that use
    // it; each handle is closed by its `Internet` guard, the request first.
    unsafe {
        let session = Internet(WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return None;
        }
        let connection = Internet(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0));
        if connection.0.is_null() {
            return None;
        }
        let request = Internet(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if request.0.is_null() {
            return None;
        }
        let option = |option: u32, value: u32| {
            WinHttpSetOption(
                Some(request.0.cast_const()),
                option,
                Some(&value.to_le_bytes()),
            )
            .is_ok()
        };
        // Before each blocking step, its time-outs shrink to what is left.
        let bound = || {
            let left = remaining();
            left > 0 && WinHttpSetTimeouts(request.0, left, left, left, left).is_ok()
        };
        let mut status = 0_u32;
        let mut status_bytes = 4_u32;
        let answered = option(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS,
        ) && option(
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        ) && bound()
            && WinHttpSendRequest(request.0, Some(&accept), None, 0, 0, 0).is_ok()
            && bound()
            && WinHttpReceiveResponse(request.0, std::ptr::null_mut()).is_ok()
            && WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &raw mut status_bytes,
                std::ptr::null_mut(),
            )
            .is_ok()
            && status == 200;
        if !answered {
            return None;
        }
        let mut body = Vec::new();
        loop {
            let mut available = 0_u32;
            if !bound() || WinHttpQueryDataAvailable(request.0, &raw mut available).is_err() {
                return None;
            }
            let available = usize::try_from(available).ok()?;
            if available == 0 {
                return Some(body);
            }
            if body.len() + available > update::MAXIMUM_RESPONSE_BYTES {
                return None;
            }
            let offset = body.len();
            body.resize(offset + available, 0);
            let mut read = 0_u32;
            WinHttpReadData(
                request.0,
                body[offset..].as_mut_ptr().cast(),
                u32::try_from(available).ok()?,
                &raw mut read,
            )
            .ok()?;
            body.truncate(offset + usize::try_from(read).ok()?);
        }
    }
}
